//! Inside Discord's process: the image in memory, the hook, and the threads that keep plugins and status current.

use std::ffi::c_void;
use std::mem::size_of;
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
use crate::guard::{self, Feature};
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
/// Set on the first frame, so the log shows whether the hook is on the live path
static FRAME_SEEN: AtomicBool = AtomicBool::new(false);
/// Counts every entry, even before the loader is up
static FRAME_ENTERED: AtomicUsize = AtomicUsize::new(0);
/// Set in init, so the detour can log its counter before `LOADER` exists
static FRAME_LOG: OnceLock<Arc<Log>> = OnceLock::new();

/// For the in-Discord page. None while the folder is busy, so the UI thread never blocks.
pub(crate) fn plugin_catalog() -> Option<endcord_common::page::Catalog> {
    let loader = LOADER.get()?;
    // A watch thread panic poisons the lock but leaves the folder intact
    let folder = match loader.folder.try_lock() {
        Ok(folder) => folder,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(folder.catalog())
}

/// The signed-in user's id, from READY
static ME_ID: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

pub(crate) fn me_id() -> Option<String> {
    ME_ID.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

/// The last READY payload, for plugins started after it
static LAST_READY: Mutex<Option<Arc<str>>> = Mutex::new(None);

/// Sends plugins an Endcord event (not from Discord's gateway) without waiting. Skipped when no plugin listens.
pub(crate) fn tell_plugins(event: &'static str, payload: String) {
    let Some(loader) = LOADER.get() else { return };
    if !loader.engine.wants().event(event) {
        return;
    }
    loader.engine.post(move |engine| _ = engine.gateway(event, &payload));
}

/// Runs a request `{ method, path, query, body }` past the plugins. None when none listens or they don't answer within
/// `wait`.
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

/// [`ask_request`] for a response `{ status, body, request }`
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

/// `net.fetch` answers that arrive during startup (a plugin's start() may fetch), delivered once startup is done
static EARLY_ANSWERS: Mutex<Vec<(String, u32, crate::net::Answer)>> = Mutex::new(Vec::new());

/// Hands a `net.fetch` answer back to the plugin that asked
pub(crate) fn fetched(plugin: String, request: u32, answer: crate::net::Answer) {
    let Some(loader) = LOADER.get() else {
        EARLY_ANSWERS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, request, answer));
        // Startup may have finished meanwhile and delivered the early ones already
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

/// What the plugin owning `/name` turns a `/name …` message into, if any
pub(crate) fn ask_command(text: String, channel: u64, wait: Duration) -> Option<String> {
    let loader = LOADER.get()?;
    let place = serde_json::json!({ "channelId": channel.to_string() }).to_string();
    loader.engine.call(wait, move |engine| engine.command_text(&text, &place)).flatten()
}

/// [`ask_request`] for an Endcord event, through the plugins' intercepts
pub(crate) fn ask_event(event: &'static str, payload: String, wait: Duration) -> Option<Outcome> {
    let loader = LOADER.get()?;
    if !loader.engine.wants().event(event) {
        return None;
    }
    loader.engine.call(wait, move |engine| engine.gateway(event, &payload))
}

/// True when a running plugin's request handler fetches first, so requests deserve a longer wait
pub(crate) fn slow_requests() -> bool {
    LOADER.get().is_some_and(|loader| loader.engine.wants().slow_requests())
}

/// Delivers a press of a plugin's own button without waiting
pub(crate) fn plugin_action(plugin: String, key: String) {
    let Some(loader) = LOADER.get() else { return };
    loader.engine.post(move |engine| engine.action(&plugin, &key));
}

/// Button presses held until the watch thread has applied the saved settings, so the plugin acts on what was saved
static AFTER_SAVE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Once `plugin` has its newly saved settings it gets `then` (one of its buttons), or `saved`
pub(crate) fn after_save(plugin: String, then: Option<String>) {
    let key = then.unwrap_or_else(|| "saved".to_owned());
    AFTER_SAVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push((plugin, key));
}

fn take_after_save() -> Vec<(String, String)> {
    std::mem::take(&mut *AFTER_SAVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()))
}

/// Set by the settings page. The watch thread reloads every plugin on its next tick.
static RELOAD: AtomicBool = AtomicBool::new(false);
/// The config's Debug logging, kept current by the watch thread. Logs each event's name, size and outcome, never its
/// contents.
static DEBUG_LOG: AtomicBool = AtomicBool::new(false);

/// How long Discord's UI thread waits for the plugins to allow or block a request
const REQUEST_WAIT: Duration = Duration::from_millis(100);

/// Whether a plugin blocks the request (`http.onRequest` returning false). None when the engine is busy past
/// `REQUEST_WAIT`, so the caller can reuse its last answer.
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

/// Reloads every plugin from its file on the watch thread's next tick. Runs on Discord's UI thread, so it never waits
/// on the folder lock.
pub(crate) fn reload_plugins() {
    RELOAD.store(true, Ordering::Relaxed);
}

/// For the log: base, size, state, protection and type of the region at `address`
fn describe_region(address: usize) -> String {
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: VirtualQuery takes any address and writes only `info`, whose size it is given.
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

/// At a normal exit, drops the crash note a handled fault left. Nothing else runs under the loader lock.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(_module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32 {
    const DLL_PROCESS_DETACH: u32 = 0;
    // A null `reserved` is FreeLibrary, never an exit
    if reason == DLL_PROCESS_DETACH && !reserved.is_null() {
        guard::clean_exit();
    }
    1
}

/// Called by the launcher on its own thread while Discord's main thread is suspended. Returns 0 when running, 1 when
/// it refused the build or couldn't start, 2 on an unexpected failure. Nothing is hooked unless it returns 0.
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

    // SAFETY: the main module stays mapped for the life of the process. Hooks later patch a few of its bytes in place,
    // assuming nothing still reading this slice depends on them.
    let Some(bytes) = (unsafe { main_image() }) else {
        refuse(&mut status, "Discord's image isn't fully readable in memory".into());
        return Err(());
    };
    let fingerprint = scan::fingerprint(bytes).unwrap_or_default();
    status.discord =
        DiscordBuild { path: std::env::current_exe().map(|path| path.display().to_string()).unwrap_or_default(), fingerprint: fingerprint.clone() };
    status.tripped = guard::start(&paths, &fingerprint, &log);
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
    // Started before READY, so they see it live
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
        if guard::held_back(Feature::Gateway, name, &mut status.hooks) {
            continue;
        }
        let before = describe_region(code.as_ptr() as usize);
        // Taken before the write: `code` reads the patched bytes afterwards
        let was = hex16(code);
        // SAFETY: `code` is a whole function from the exception table (guessed bounds were skipped), Discord's main thread is
        // suspended so nothing runs it, and on_frame has the handler's signature.
        match unsafe { Hook::install(code, detour) } {
            Ok(hook) => {
                log.info(&format!("{name} region before the write: {before}; after: {}", describe_region(hook.target())));
                FRAME_ORIGINAL.store(hook.original(), Ordering::SeqCst);
                guard::trampoline(hook.original(), Feature::Gateway);
                // Read the patch back so the log proves the jump landed. A later "no frames" then means the function
                // isn't on the live path (inlined, or the wrong one).
                // SAFETY: the target is the start of `code`, mapped and at least this long.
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
                    was,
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
    unsafe { crate::member_since::install(&image, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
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

/// Applies folder changes every second, and every few seconds writes the status if anything changed
fn watch() {
    let Some(loader) = LOADER.get() else { return };
    let mut ticks = 0u64;
    // Point the Start with Windows entry at the install, in case it moved
    _ = catch_unwind(settings::apply_login);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        ticks += 1;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let config = Config::load(&loader.paths);
            DEBUG_LOG.store(config.debug_log, Ordering::Relaxed);
            // Saves made before this sync reach their plugins after it. One made during it waits for the next.
            let saved = take_after_save();
            // Hold the folder only for the sync. The settings page reads the catalog while drawing, and what follows
            // may wait on Discord's UI thread (the window title).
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
            // Read again, since a switch may have flipped during a slow sync
            let config = Config::load(&loader.paths);
            settings::set_hide_endcord(config.enabled("hide-endcord"));
            settings::set_profile_on(config.enabled(endcord_common::page::PROFILE_PLUGIN));
            // Button presses held for a save. The plugins have the saved settings now.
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
            let mut statuses = statuses;
            for plugin in &mut statuses {
                plugin.errors = loader.host.errors(&plugin.id);
            }
            let errors_changed = statuses.iter().zip(&status.plugins).any(|(now, was)| now.errors != was.errors);
            if changed || (ticks.is_multiple_of(5) && (counters_changed || errors_changed)) {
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

/// Largest frame examined. READY can be several megabytes.
const LARGEST_FRAME: usize = 256 << 20;

/// The frame's bytes, when the argument has one of the two shapes it is known to have and every byte is readable. A
/// fault reading Discord's memory isn't a panic, so nothing would catch it: each read is checked first.
///
/// # Safety
/// `data` may point anywhere. The slice is Discord's buffer: use it only during the frame call that passed `data`.
unsafe fn frame_bytes<'a>(data: *const FrameBytes) -> Option<&'a [u8]> {
    // SAFETY: `readable` only queries memory, and every read below comes after a check of its exact range.
    unsafe {
        if data.is_null() || !settings::readable(data as usize, size_of::<FrameBytes>()) {
            return None;
        }
        let data = std::ptr::read_unaligned(data);
        let (pointer, length) = if data.first != 0 {
            (data.first, data.second)
        } else {
            if data.second == 0 || !settings::readable(data.second, 24) {
                return None;
            }
            let vec = std::ptr::read_unaligned(data.second as *const [usize; 3]);
            (vec[1], vec[2])
        };
        if pointer == 0 || length == 0 || length > LARGEST_FRAME || !settings::readable(pointer, length) {
            return None;
        }
        Some(std::slice::from_raw_parts(pointer as *const u8, length))
    }
}

/// Detour for Phoenix's gateway frame handler `(out, session, frame bytes, …)`, the last three passed through
unsafe extern "C-unwind" fn on_frame(out: usize, session: usize, data: *const FrameBytes, a4: usize, a5: usize, a6: usize) -> usize {
    let _scope = guard::enter(Feature::Gateway);
    // SAFETY: init stores the trampoline before Discord's main thread resumes, so no frame gets here first. It runs the
    // original handler, whose signature FrameHandler spells out.
    let original: FrameHandler = unsafe { std::mem::transmute(FRAME_ORIGINAL.load(Ordering::Relaxed)) };
    let entered = FRAME_ENTERED.fetch_add(1, Ordering::Relaxed) + 1;
    if entered.is_power_of_two()
        && let Some(log) = FRAME_LOG.get()
    {
        log.info(&format!("gateway detour entered {entered} time(s), loader set: {}", LOADER.get().is_some()));
    }
    let replacement = catch_unwind(AssertUnwindSafe(|| {
        let loader = LOADER.get()?;
        // SAFETY: the bytes are used only inside this call, before the original handler runs.
        let bytes = unsafe { frame_bytes(data) };
        if !FRAME_SEEN.swap(true, Ordering::Relaxed) {
            // Once: log that the detour runs and which argument shape it got. Addresses and lengths only, never contents.
            let shape = match bytes {
                Some(b) => format!("frame_bytes read {} bytes, looks like json={}", b.len(), b.first() == Some(&b'{')),
                None => "frame_bytes could NOT read the third argument (the calling convention differs)".to_owned(),
            };
            // SAFETY: `readable` only queries memory, and the two words are read only once they check out.
            let (first, second) = unsafe {
                if !data.is_null() && settings::readable(data as usize, size_of::<FrameBytes>()) {
                    let raw = std::ptr::read_unaligned(data);
                    (raw.first, raw.second)
                } else {
                    (0, 0)
                }
            };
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
        // SAFETY: Discord's own arguments, passed on unchanged.
        None => guard::discord(|| unsafe { original(out, session, data, a4, a5, a6) }),
        Some(bytes) => {
            let view = FrameBytes { first: bytes.as_ptr() as usize, second: bytes.len() };
            // SAFETY: `view` has the direct shape and points at `bytes`, both kept alive until the handler returns.
            let result = guard::discord(|| unsafe { original(out, session, &view, a4, a5, a6) });
            drop(bytes);
            result
        }
    }
}

/// The main module, as one slice, if every page of it can be read
///
/// # Safety
/// The slice is Discord's live image, which hooks patch in place. Readers must not rely on patched bytes staying put.
unsafe fn main_image() -> Option<&'static [u8]> {
    // SAFETY: a null name asks for the main module, which is always loaded.
    let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    if base == 0 {
        return None;
    }
    // SAFETY: the Windows loader mapped this module from a valid PE, so e_lfanew and SizeOfImage lie in its header page.
    let size = unsafe {
        let pe = std::ptr::read_unaligned((base + 0x3c) as *const u32) as usize;
        std::ptr::read_unaligned((base + pe + 24 + 56) as *const u32) as usize
    };
    let mut at = base;
    while at < base + size {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: VirtualQuery takes any address and writes only `info`, whose size it is given.
        if unsafe { VirtualQuery(at as *const c_void, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            return None;
        }
        if info.State != MEM_COMMIT || info.Protect & (PAGE_NOACCESS | PAGE_GUARD) != 0 || info.Protect == 0 {
            return None;
        }
        at = info.BaseAddress as usize + info.RegionSize;
    }
    // SAFETY: every region from base to base + size was just found committed and readable, and the module is never unloaded.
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
        // SAFETY: `data` outlives the returned slice.
        assert_eq!(unsafe { frame_bytes(&direct) }, Some(data.as_slice()));
        // Borrowed: first == 0, second points at the owner's three words [ignored, pointer, length]
        let words: [usize; 3] = [0xdead, data.as_ptr() as usize, data.len()];
        let borrowed = FrameBytes { first: 0, second: words.as_ptr() as usize };
        // SAFETY: as above, and `words` lives through the call.
        assert_eq!(unsafe { frame_bytes(&borrowed) }, Some(data.as_slice()));
        // A null pointer in either shape yields nothing rather than a bad read
        let empty: [usize; 3] = [0, 0, 0];
        let null = FrameBytes { first: 0, second: empty.as_ptr() as usize };
        // SAFETY: frame_bytes takes any pointer, and this one leads to a null buffer.
        assert_eq!(unsafe { frame_bytes(&null) }, None);
    }

    #[test]
    fn hex16_stops_at_sixteen_bytes() {
        assert_eq!(hex16(&[0x00, 0xff, 0x25]), "00 ff 25");
        assert_eq!(hex16(&[0xab; 20]).split(' ').count(), 16);
    }
}
