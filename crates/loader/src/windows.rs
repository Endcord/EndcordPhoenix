//! Inside Discord's process: the image in memory, the hook, and the threads that keep plugins and status current.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use endcord_common::{Config, DiscordBuild, HookStatus, Paths, Status};
use endcord_hook::Hook;
use endcord_runtime::{EngineThread, Options, Outcome};
use endcord_sigscan::{Image, Layout};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};

#[cfg(gate)]
use crate::gate;
use crate::gateway::{self, Plugins, Stats};
use crate::host::PhoenixHost;
use crate::log::{Log, unix_millis};
use crate::plugins::Plugins as PluginFolder;
use crate::scan;
use crate::settings;
use crate::typing;
use crate::{actions, native_page, pets, window};

/// Everything the hook and the watcher share, set once by init
struct Loader {
    paths: Paths,
    log: Arc<Log>,
    host: Arc<PhoenixHost>,
    engine: EngineThread,
    stats: Stats,
    status: Mutex<Status>,
    folder: Mutex<PluginFolder>,
    /// Kept so the hooks live as long as the process
    _hooks: Vec<Hook>,
}

static LOADER: OnceLock<Loader> = OnceLock::new();
static FRAME_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Set the first time the frame detour runs, so the log says plainly whether the hook is actually on the live path
static FRAME_SEEN: AtomicBool = AtomicBool::new(false);
/// How often the frame detour has been entered at all, whether or not the loader is up yet
static FRAME_ENTERED: AtomicUsize = AtomicUsize::new(0);
/// Set in init, so the detour can log its counter before `LOADER` exists
static FRAME_LOG: OnceLock<Arc<Log>> = OnceLock::new();

/// What the engine read from each plugin, for the in-Discord page, when the folder isn't busy (never blocks the UI
/// thread)
pub(crate) fn plugin_catalog() -> Option<endcord_common::page::Catalog> {
    let loader = LOADER.get()?;
    // A panic in the watch thread leaves the lock poisoned; the folder itself is still whole
    let folder = match loader.folder.try_lock() {
        Ok(folder) => folder,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(folder.catalog())
}

/// The signed-in user's id, from READY
static ME_ID: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// The signed-in user's id, once READY came
pub(crate) fn me_id() -> Option<String> {
    ME_ID.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// READY's payload as it last came, handed to a plugin started after it
static LAST_READY: Mutex<Option<Arc<str>>> = Mutex::new(None);

/// Hands the plugins an event of Endcord's own (not from Discord's gateway), without waiting for them; only when a
/// plugin listens to it
pub(crate) fn tell_plugins(event: &'static str, payload: String) {
    let Some(loader) = LOADER.get() else { return };
    if !loader.engine.wants().event(event) {
        return;
    }
    loader.engine.post(move |engine| _ = engine.gateway(event, &payload));
}

/// Asks the plugins about a request `{ method, path, query, body }`, when one listens to requests; None when none does or
/// they don't answer within `wait`
pub(crate) fn ask_request(request: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().requests() {
        return None;
    }
    let outcome = loader.engine.call(wait, move |engine| engine.request(&request));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        loader.log.info(&format!("debug: a request to the plugins: {}", outcome.as_ref().map_or("no answer in time", describe)));
    }
    outcome
}

/// Asks the plugins about an answer `{ status, body, request }`, as [`ask_request`]
pub(crate) fn ask_response(response: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().responses() {
        return None;
    }
    let outcome = loader.engine.call(wait, move |engine| engine.response(&response));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        loader.log.info(&format!("debug: an answer to the plugins: {}", outcome.as_ref().map_or("no answer in time", describe)));
    }
    outcome
}

/// `net.fetch` answers that came while Endcord was still starting (a plugin's start() may fetch), handed over once it
/// has started
static EARLY_ANSWERS: Mutex<Vec<(String, u32, crate::net::Answer)>> = Mutex::new(Vec::new());

/// Hands a `net.fetch` answer back to the plugin that asked
pub(crate) fn fetched(plugin: String, request: u32, answer: crate::net::Answer) {
    let Some(loader) = LOADER.get() else {
        EARLY_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, request, answer));
        // Started meanwhile: it may already have handed the early ones over
        if LOADER.get().is_some() {
            hand_over_early_answers();
        }
        return;
    };
    loader.engine.post(move |engine| match answer {
        crate::net::Answer::Done { status, body } => engine.fetched(&plugin, request, status, &body, ""),
        crate::net::Answer::Failed(error) => engine.fetched(&plugin, request, 0, "", &error),
    });
}

fn hand_over_early_answers() {
    let early = std::mem::take(&mut *EARLY_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for (plugin, request, answer) in early {
        fetched(plugin, request, answer);
    }
}

/// A message typed as `/name …`: what the plugin with that command makes of it, if one has it
pub(crate) fn ask_command(text: String, channel: u64, wait: Duration) -> Option<String> {
    let loader = LOADER.get()?;
    let place = serde_json::json!({ "channelId": channel.to_string() }).to_string();
    loader.engine.call(wait, move |engine| engine.command_text(&text, &place)).flatten()
}

/// Runs an event of Endcord's own through the plugins' intercepts and waits for what they made of it, as [`ask_request`]
pub(crate) fn ask_event(event: &'static str, payload: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().event(event) {
        return None;
    }
    loader.engine.call(wait, move |engine| engine.gateway(event, &payload))
}

/// Whether a running plugin's request handler fetches something first, so a request is worth waiting longer for
pub(crate) fn slow_requests() -> bool {
    LOADER.get().is_some_and(|loader| loader.engine.wants().slow_requests())
}

/// Hands a press of one of a plugin's own buttons to the plugin, without waiting for it
pub(crate) fn plugin_action(plugin: String, key: String) {
    let Some(loader) = LOADER.get() else { return };
    loader.engine.post(move |engine| engine.action(&plugin, &key));
}

/// Plugin buttons waiting for a save to reach their plugins: the watch thread hands them over right after it applied
/// the settings files, so the plugin acts on what was saved
static AFTER_SAVE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// A page saved `plugin`'s settings: once the plugin has them, it gets `then` (a button of its own), or `saved`
pub(crate) fn after_save(plugin: String, then: Option<String>) {
    let key = then.unwrap_or_else(|| "saved".to_owned());
    AFTER_SAVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, key));
}

fn take_after_save() -> Vec<(String, String)> {
    std::mem::take(&mut *AFTER_SAVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

/// Set by the settings page; the watch thread loads every plugin again on its next tick
static RELOAD: AtomicBool = AtomicBool::new(false);
/// The config's Debug logging, kept current by the watch thread: every event handed to the plugins is logged (its name,
/// size and what came of it, never its contents)
static DEBUG_LOG: AtomicBool = AtomicBool::new(false);

/// How long Discord's UI thread waits for the plugins to say whether a request goes
const REQUEST_WAIT: Duration = Duration::from_millis(100);

/// Whether the running plugins block a request (`http.onRequest` returning false). Asks the engine only when a plugin
/// listens to requests at all. None when the engine didn't answer within `REQUEST_WAIT` (busy with something else), so
/// Discord's UI never waits longer than that and the caller can go by its last answer.
pub(crate) fn request_blocked(method: &str, path: &str) -> Option<bool> {
    let Some(loader) = LOADER.get() else { return Some(false) };
    if !loader.engine.wants().requests() {
        return Some(false);
    }
    let request = serde_json::json!({ "method": method, "path": path, "query": {}, "body": null }).to_string();
    let outcome = loader.engine.call(REQUEST_WAIT, move |engine| engine.request(&request));
    if DEBUG_LOG.load(Ordering::Relaxed) {
        loader.log.info(&format!("debug: {method} {path}: {}", outcome.as_ref().map_or("no answer in time", describe)));
    }
    outcome.map(|outcome| matches!(outcome, Outcome::Drop))
}

fn describe(outcome: &Outcome) -> &'static str {
    match outcome {
        Outcome::Pass => "unchanged",
        Outcome::Replace(_) => "replaced",
        Outcome::Retype { .. } => "retyped",
        Outcome::Drop => "dropped",
    }
}

/// Asks for every plugin to be loaded again from its file, without waiting on the folder lock (this runs on Discord's
/// UI thread)
pub(crate) fn reload_plugins() {
    RELOAD.store(true, Ordering::Relaxed);
}

/// The memory region at `address`, for the log: where it starts, its size, state, protection and type
fn describe_region(address: usize) -> String {
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { zeroed() };
    if unsafe { VirtualQuery(address as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return "VirtualQuery failed".into();
    }
    format!(
        "base {:#x}, allocation {:#x}, region {:#x} bytes, state {:#x}, protect {:#x}, type {:#x}",
        info.BaseAddress as usize, info.AllocationBase as usize, info.RegionSize, info.State, info.Protect, info.Type
    )
}

/// Up to 16 bytes as space-separated hex, for the log
fn hex16(bytes: &[u8]) -> String {
    bytes.iter().take(16).map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

impl Plugins for EngineThread {
    fn wants(&self, event: &str) -> bool {
        self.wants().event(event)
    }

    fn gateway(&self, event: &str, payload: &str) -> Outcome {
        let outcome = EngineThread::gateway(self, event.to_owned(), payload.to_owned());
        if DEBUG_LOG.load(Ordering::Relaxed)
            && let Some(log) = FRAME_LOG.get()
        {
            log.info(&format!("debug: {event} ({} bytes): {}", payload.len(), describe(&outcome)));
        }
        outcome
    }
}

/// Called by the launcher in a thread of its own, while Discord's main thread is still suspended. 0: Endcord runs.
/// 1: it refused this build or couldn't start, and hooked nothing. 2: it failed unexpectedly, and hooked nothing.
#[unsafe(no_mangle)]
pub extern "system" fn endcord_init(_: *mut c_void) -> u32 {
    match catch_unwind(init) {
        Ok(Ok(())) => 0,
        Ok(Err(())) => 1,
        Err(_) => 2,
    }
}

fn init() -> Result<(), ()> {
    if LOADER.get().is_some() {
        return Ok(());
    }
    let paths = Paths::discover();
    let log = Arc::new(Log::open(&paths.log()));
    _ = FRAME_LOG.set(log.clone());
    let started = SystemTime::now();
    log.info(&format!("Endcord Phoenix {} in Discord (pid {})", env!("CARGO_PKG_VERSION"), std::process::id()));

    let mut status = Status {
        pid: std::process::id(),
        loader_version: env!("CARGO_PKG_VERSION").into(),
        started_at: unix_millis(started),
        updated_at: unix_millis(started),
        state: "starting".into(),
        ..Status::default()
    };
    let refuse = |status: &mut Status, problem: String| {
        log.error(&format!("hooking nothing: {problem}"));
        status.state = "refused".into();
        status.problem = Some(problem);
        status.updated_at = unix_millis(SystemTime::now());
        _ = status.save(&paths);
    };

    let Some(bytes) = (unsafe { main_image() }) else {
        refuse(&mut status, "Discord's image isn't fully readable in memory".into());
        return Err(());
    };
    let fingerprint = scan::fingerprint(bytes).unwrap_or_default();
    status.discord =
        DiscordBuild { path: std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default(), fingerprint: fingerprint.clone() };
    let image = match Image::parse(bytes, Layout::Mapped) {
        Ok(image) => image,
        Err(error) => {
            refuse(&mut status, format!("Discord's image doesn't parse: {error}"));
            return Err(());
        }
    };

    let located = scan::locate(&image, &paths.cache(), &fingerprint);
    let located = match located {
        Ok(located) => located,
        Err(located) => {
            status.locators = located.statuses;
            status.scan_ms = located.millis;
            let failed: Vec<String> = status.locators.iter().filter(|locator| locator.found.is_none()).map(|locator| locator.name.clone()).collect();
            refuse(&mut status, format!("this Discord build isn't one Endcord knows: {} didn't resolve", failed.join(", ")));
            return Err(());
        }
    };
    status.locators = located.statuses.clone();
    status.locators.extend(located.gate_statuses.iter().cloned());
    status.scan_ms = located.millis;
    status.from_cache = located.from_cache;
    log.info(&format!("located {} function(s) in {} ms{}", located.functions.len(), located.millis, if located.from_cache { " (cached)" } else { "" }));
    // The gate is its own folder (`src/gate`): present, it is opened here; delete the folder and this call — and the
    // gate — compile out, since `build.rs` only sets `cfg(gate)` when the folder is there.
    #[cfg(gate)]
    gate::open(bytes.as_ptr() as usize, &located, &log, &mut status);

    let host = Arc::new(PhoenixHost::new(paths.clone(), log.clone()));
    let engine = match EngineThread::spawn(host.clone(), Options::default()) {
        Ok(engine) => engine,
        Err(error) => {
            refuse(&mut status, format!("the plugin engine didn't start: {error}"));
            return Err(());
        }
    };
    let mut folder = PluginFolder::new(paths.clone());
    folder.sync(&engine, &log);
    // These start before READY and see it as it comes
    folder.take_started();
    host.set_names(folder.names());
    status.plugins = folder.statuses();

    let mut hooks = Vec::new();
    for (name, function) in &located.functions {
        // Guessed bounds (a function the exception table doesn't list) may start inside another function
        if function.guessed {
            log.warn(&format!("{name}: its bounds are only guessed, so it isn't hooked"));
            status.hooks.push(HookStatus { name: name.clone(), active: false, problem: Some("its bounds are only guessed".into()) });
            continue;
        }
        let Some(code) = image.read(function.begin, (function.end - function.begin) as usize) else { continue };
        let detour = match name.as_str() {
            "gateway.frame" => on_frame as *const () as usize,
            _ => continue,
        };
        let before = describe_region(code.as_ptr() as usize);
        match unsafe { Hook::install(code, detour) } {
            Ok(hook) => {
                log.info(&format!("{name} region before the write: {before}; after: {}", describe_region(hook.target())));
                FRAME_ORIGINAL.store(hook.original(), Ordering::SeqCst);
                // Read the patched bytes back from our own image: the log then shows the jump physically landed, so a
                // later "no frames" can only mean the function is never called on the live path (inlined or not the one).
                let now = unsafe { std::slice::from_raw_parts(hook.target() as *const u8, code.len().min(16)) };
                log.info(&format!(
                    "hooked {name} at {:#x} (image {:#x}, code slice {:#x}, function {:#x}..{:#x}, {} bytes), trampoline {:#x}; first bytes were [{}], now [{}]",
                    hook.target(),
                    bytes.as_ptr() as usize,
                    code.as_ptr() as usize,
                    function.begin,
                    function.end,
                    function.end - function.begin,
                    hook.original(),
                    hex16(code),
                    hex16(now)
                ));
                status.hooks.push(HookStatus { name: name.clone(), active: true, problem: None });
                hooks.push(hook);
            }
            Err(error) => {
                status.hooks.push(HookStatus { name: name.clone(), active: false, problem: Some(error.to_string()) });
                log.error(&format!("couldn't hook {name}: {error}"));
            }
        }
    }

    // The xref index is built only if the sidebar map misses its cache.
    let lazy = scan::LazyIndex::new(&image);
    if settings::enabled() {
        // SAFETY: `image` is the live module, and init runs before Discord's main thread executes any of it.
        unsafe { settings::install(&lazy, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
    }
    // SAFETY: as above.
    unsafe { typing::install(&lazy, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
    // SAFETY: as above.
    unsafe { actions::install(&lazy, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
    // SAFETY: as above.
    unsafe { crate::serde_hooks::install(&lazy, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
    pets::set_cache(paths.cache());
    crate::sound::set_cache(paths.cache());

    status.state = if hooks.is_empty() { "refused".into() } else { "running".into() };
    if hooks.is_empty() {
        status.problem = Some("no hook could be installed".into());
    }
    status.updated_at = unix_millis(SystemTime::now());
    _ = status.save(&paths);

    let loader = Loader { paths, log, host, engine, stats: Stats::default(), status: Mutex::new(status), folder: Mutex::new(folder), _hooks: hooks };
    if LOADER.set(loader).is_err() {
        return Ok(());
    }
    hand_over_early_answers();
    std::thread::Builder::new().name("endcord-watch".into()).spawn(watch).map_err(|_| ())?;
    Ok(())
}

/// Every second: apply changes to the folder; every few, write the status if anything moved
fn watch() {
    let Some(loader) = LOADER.get() else { return };
    let mut ticks = 0u64;
    // The Start with Windows entry follows the install, should it have moved since it was written
    _ = catch_unwind(settings::apply_login);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        ticks += 1;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let config = Config::load(&loader.paths);
            DEBUG_LOG.store(config.debug_log, Ordering::Relaxed);
            // Saves made before this sync reach their plugins after it; one made while it runs waits for the next
            let saved = take_after_save();
            // The folder is held only while it syncs: the settings page reads its catalog while drawing, and what
            // follows may wait on Discord's UI thread (the window title)
            let (changed, statuses) = {
                let mut folder = loader.folder.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                if RELOAD.swap(false, Ordering::Relaxed) {
                    folder.forget();
                    loader.log.info("reloading every plugin, as the settings page asked");
                }
                let changed = folder.sync(&loader.engine, &loader.log);
                if changed {
                    loader.host.set_names(folder.names());
                }
                // A plugin started after READY gets it, as if it had been running then
                let ready = LAST_READY.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
                for id in folder.take_started() {
                    if let Some(ready) = ready.clone() {
                        loader.engine.post(move |engine| engine.replay(&id, "READY", &ready));
                    }
                }
                (changed, folder.statuses())
            };
            // Read again: the sync can take a while, and a switch flipped meanwhile counts
            let config = Config::load(&loader.paths);
            settings::set_hide_endcord(config.enabled("hide-endcord"));
            settings::set_profile_on(config.enabled(endcord_common::page::PROFILE_PLUGIN));
            // Buttons pressed on a page that saved first: the plugins have the saved settings now
            for (plugin, key) in saved {
                loader.engine.post(move |engine| engine.action(&plugin, &key));
            }
            window::keep_title();
            // The key hook goes on Discord's UI thread once its window is up: F8 for Hide Endcord, and the search box
            if let Some(thread) = window::ui_thread() {
                native_page::install_key_hook_on(thread);
            }
            let mut status = loader.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let counters = loader.stats.snapshot();
            let counters_changed = counters != status.counters;
            if changed || (ticks.is_multiple_of(5) && counters_changed) {
                if counters_changed {
                    loader.log.info(&format!(
                        "gateway: {} frames, {} events to plugins, {} replaced, {} dropped",
                        counters.frames, counters.events, counters.replaced, counters.dropped
                    ));
                }
                status.plugins = statuses;
                status.counters = counters;
                status.updated_at = unix_millis(SystemTime::now());
                _ = status.save(&loader.paths);
            }
        }));
        if outcome.is_err() {
            loader.log.error("the watcher hit a bug and skipped a beat");
        }
    }
}

/// The frame handler's third argument
#[repr(C)]
struct FrameBytes {
    /// The bytes, or 0 when `second` points at a `Vec<u8>` (capacity, pointer, length)
    first: usize,
    second: usize,
}

type FrameHandler = unsafe extern "C-unwind" fn(usize, usize, *const FrameBytes, usize, usize, usize) -> usize;

/// The largest frame looked at; READY can be several megabytes
const LARGEST_FRAME: usize = 256 << 20;

/// The frame's bytes, when the argument has one of the two shapes it is known to have and every byte is readable. A
/// fault reading Discord's memory isn't a panic, so nothing would catch it: each read is checked first.
unsafe fn frame_bytes<'a>(data: *const FrameBytes) -> Option<&'a [u8]> {
    if data.is_null() || !unsafe { settings::readable(data as usize, size_of::<FrameBytes>()) } {
        return None;
    }
    let data = unsafe { &*data };
    let (pointer, length) = if data.first != 0 {
        (data.first, data.second)
    } else {
        if data.second == 0 || !unsafe { settings::readable(data.second, 24) } {
            return None;
        }
        let vec = unsafe { std::ptr::read_unaligned(data.second as *const [usize; 3]) };
        (vec[1], vec[2])
    };
    if pointer == 0 || length == 0 || length > LARGEST_FRAME || !unsafe { settings::readable(pointer, length) } {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(pointer as *const u8, length) })
}

/// Stands in for Phoenix's gateway frame handler: (out, session, frame bytes, and three more passed through)
unsafe extern "C-unwind" fn on_frame(out: usize, session: usize, data: *const FrameBytes, a4: usize, a5: usize, a6: usize) -> usize {
    let original: FrameHandler = unsafe { std::mem::transmute(FRAME_ORIGINAL.load(Ordering::Relaxed)) };
    let entered = FRAME_ENTERED.fetch_add(1, Ordering::Relaxed) + 1;
    if entered.is_power_of_two()
        && let Some(log) = FRAME_LOG.get()
    {
        log.info(&format!("gateway detour entered {entered} time(s), loader set: {}", LOADER.get().is_some()));
    }
    let replacement = catch_unwind(AssertUnwindSafe(|| {
        let loader = LOADER.get()?;
        let bytes = unsafe { frame_bytes(data) };
        if !FRAME_SEEN.swap(true, Ordering::Relaxed) {
            // One-shot: prove the detour runs and spell out the calling convention for the next live run. Addresses and
            // lengths only, never the frame's contents, so this keeps the loader's promise not to log what people say.
            let shape = match bytes {
                Some(b) => format!("frame_bytes read {} bytes, looks like json={}", b.len(), b.first() == Some(&b'{')),
                None => "frame_bytes could NOT read the third argument (the calling convention differs)".to_owned(),
            };
            let (first, second) = unsafe { data.as_ref() }.map_or((0, 0), |raw| (raw.first, raw.second));
            loader.log.info(&format!(
                "first gateway frame intercepted: the hook is live. {shape}; args out={out:#x} session={session:#x} data={:#x} first={first:#x} second={second:#x} a4={a4:#x} a5={a5:#x} a6={a6:#x}",
                data as usize
            ));
        }
        let bytes = bytes?;
        let ready = matches!(gateway::peek(bytes), gateway::Peek::Event("READY"));
        if ready && let Some(user) = gateway::ready_user(bytes) {
            if let Some(id) = serde_json::from_str::<serde_json::Value>(&user).ok().and_then(|user| user["id"].as_str().map(str::to_owned)) {
                *ME_ID.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(id);
            }
            loader.host.sign_in(user);
        }
        // The plugins' overrides first, so their events carry the users as Discord will see them
        let overridden = crate::overrides::apply(bytes, me_id().as_deref());
        let bytes = overridden.as_deref().unwrap_or(bytes);
        if ready {
            *LAST_READY.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = gateway::ready_payload(bytes).map(Arc::from);
        }
        gateway::rewrite(bytes, &loader.engine, &loader.stats).or(overridden)
    }))
    .ok()
    .flatten();
    match replacement {
        None => unsafe { original(out, session, data, a4, a5, a6) },
        Some(bytes) => {
            let view = FrameBytes { first: bytes.as_ptr() as usize, second: bytes.len() };
            let result = unsafe { original(out, session, &view, a4, a5, a6) };
            drop(bytes);
            result
        }
    }
}

/// The main module, as one slice, if every page of it can be read
unsafe fn main_image() -> Option<&'static [u8]> {
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 {
        return None;
    }
    let pe = unsafe { *((base + 0x3c) as *const u32) } as usize;
    let size = unsafe { *((base + pe + 24 + 56) as *const u32) } as usize;
    let mut at = base;
    while at < base + size {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { zeroed() };
        if unsafe { VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            return None;
        }
        if info.State != MEM_COMMIT || info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 || info.Protect == 0 {
            return None;
        }
        at = info.BaseAddress as usize + info.RegionSize;
    }
    Some(unsafe { std::slice::from_raw_parts(base as *const u8, size) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_bytes_reads_both_shapes() {
        let data = b"{\"t\":null}".to_vec();
        // Direct (pointer, length)
        let direct = FrameBytes { first: data.as_ptr() as usize, second: data.len() };
        assert_eq!(unsafe { frame_bytes(&direct) }, Some(data.as_slice()));
        // Borrowed: first == 0, second points at the owner's three words [ignored, pointer, length]
        let words: [usize; 3] = [0xdead, data.as_ptr() as usize, data.len()];
        let borrowed = FrameBytes { first: 0, second: words.as_ptr() as usize };
        assert_eq!(unsafe { frame_bytes(&borrowed) }, Some(data.as_slice()));
        // A null pointer in either shape yields nothing rather than a bad read
        let empty: [usize; 3] = [0, 0, 0];
        let null = FrameBytes { first: 0, second: empty.as_ptr() as usize };
        assert_eq!(unsafe { frame_bytes(&null) }, None);
    }

    #[test]
    fn hex16_stops_at_sixteen_bytes() {
        assert_eq!(hex16(&[0x00, 0xff, 0x25]), "00 ff 25");
        assert_eq!(hex16(&[0xab; 20]).split(' ').count(), 16);
    }
}
