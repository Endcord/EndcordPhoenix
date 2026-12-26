//! Inside Discord's process: the image in memory, the hook, and the threads that keep plugins and status current.

use std::ffi::c_void;
use std::mem::size_of;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use endcord_common::{Config, DiscordBuild, HookStatus, Paths, Status};
use endcord_hook::Hook;
use endcord_sigscan::{Image, Layout};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};

#[cfg(gate)]
use crate::gate;
use crate::gateway;
use crate::guard::{self, Feature};
use crate::log::unix_millis;
use crate::running::{self, Chores};
use crate::scan;
use crate::settings;
use crate::typing;
use crate::{actions, native_page, pets, window};

/// Kept so the hooks live as long as the process
static HOOKS: OnceLock<Vec<Hook>> = OnceLock::new();
static FRAME_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Set on the first frame, so the log shows whether the hook is on the live path
static FRAME_SEEN: AtomicBool = AtomicBool::new(false);
/// Counts every entry, even before the loader is up
static FRAME_ENTERED: AtomicUsize = AtomicUsize::new(0);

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

/// `starting.json`, wide and zero-terminated, so a normal exit can remove it without allocating
static STARTING: OnceLock<Vec<u16>> = OnceLock::new();

/// At a normal exit, removes a handled fault's crash note and `starting.json` (see `endcord_common::boot`). Nothing else
/// runs under the loader lock.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(_module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32 {
    const DLL_PROCESS_DETACH: u32 = 0;
    // A null `reserved` is FreeLibrary, never an exit
    if reason == DLL_PROCESS_DETACH && !reserved.is_null() {
        guard::clean_exit();
        if let Some(path) = STARTING.get() {
            // SAFETY: `path` was built with a trailing zero, and deleting a file takes no lock the loader lock conflicts
            // with.
            unsafe { windows_sys::Win32::Storage::FileSystem::DeleteFileW(path.as_ptr()) };
        }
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
    if running::loader().is_some() {
        return Ok(());
    }
    let paths = Paths::discover();
    {
        use std::os::windows::ffi::OsStrExt;
        _ = STARTING.set(paths.starting().as_os_str().encode_wide().chain([0]).collect());
    }
    let log = running::open_log(&paths);
    let started = SystemTime::now();
    log.info(&format!("Endcord Phoenix {} in Discord (pid {})", env!("CARGO_PKG_VERSION"), std::process::id()));

    let mut status = running::starting_status(started);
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

    // What resolved is hooked and the rest of Endcord runs: the settings pages, the message hooks and the plugins don't
    // need the gateway, so a build that moved it loses only gateway events
    let located = scan::locate(&image, &paths.cache(), &fingerprint);
    let located = match located {
        Ok(located) => located,
        Err(mut located) => {
            // Gate locators stay out on a build whose manifest didn't fully resolve
            located.gates.clear();
            let failed: Vec<String> = located.statuses.iter().filter(|locator| locator.found.is_none()).map(|locator| locator.name.clone()).collect();
            let problem = format!("{} didn't resolve on this Discord build, so plugins get no gateway events", failed.join(", "));
            log.warn(&problem);
            status.problem = Some(problem);
            // Listed as hooks that are off, so the Endcord page's header names them
            for name in failed {
                status.hooks.push(HookStatus { name, active: false, problem: Some("not found on this Discord build".into()) });
            }
            located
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

    // The engine's thread is made before anything is patched, so a failure leaves Discord untouched. Plugins load only
    // once Endcord is staying in, below.
    let spawned = match running::spawn_engine(&paths, &log) {
        Ok(spawned) => spawned,
        Err(error) => {
            refuse(&mut status, format!("the plugin engine didn't start: {error}"));
            return Err(());
        }
    };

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

    // Apply privacy settings before any hook or network call runs
    let initial_config = Config::load(&paths);
    crate::telemetry::set_enabled(initial_config.block_telemetry);
    crate::net::set_offline(initial_config.offline_mode);
    window::set_strip_tracking(initial_config.clean_links);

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
    unsafe { crate::message_tint::install(&image, image.image_base as usize, &log, &mut hooks, &mut status.hooks) };
    // SAFETY: as above.
    unsafe { crate::message_history_win::install(&image, &log, &mut hooks, &mut status.hooks) };
    // SAFETY: as above.
    unsafe { crate::serde_hooks::install(&lazy, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
    // SAFETY: as above.
    unsafe { crate::telemetry::install(&lazy, &fingerprint, &paths, &log, &mut hooks, &mut status.hooks) };
    pets::set_cache(paths.cache());
    crate::sound::set_cache(paths.cache());

    // Nothing at all found: not a Discord build Endcord knows (or not Discord), so it stays out entirely
    if hooks.is_empty() {
        let problem =
            status.problem.take().map_or_else(|| "no hook could be installed".to_owned(), |problem| format!("{problem}, and nothing else could be hooked"));
        refuse(&mut status, problem);
        return Err(());
    }
    // Plugins start only once Endcord is staying in, so a refused Discord never runs any
    let start = endcord_common::boot::begin(&paths);
    let engine = running::start_plugins(&paths, &log, spawned, start, &mut status);
    status.state = "running".into();
    status.updated_at = unix_millis(SystemTime::now());
    _ = status.save(&paths);

    _ = HOOKS.set(hooks);
    running::run(paths, log, engine, status, CHORES)
}

const CHORES: Chores = Chores { start: apply_login, config: apply_switches, tick: keep_window };

/// Points the Start with Windows entry at the install, in case it moved
fn apply_login() {
    _ = catch_unwind(settings::apply_login);
}

fn apply_switches(config: &Config) {
    // A start with plugins held back keeps its card in sight
    settings::set_hide_endcord(config.enabled("hide-endcord") && !running::held());
    settings::set_profile_on(config.enabled(endcord_common::page::PROFILE_PLUGIN));
    crate::telemetry::set_enabled(config.block_telemetry);
    crate::net::set_offline(config.offline_mode);
    window::set_strip_tracking(config.clean_links);
}

fn keep_window() {
    window::keep_title();
    // The key hook goes on Discord's UI thread once its window is up: F8 for Hide Endcord, and the search box
    if let Some(thread) = window::ui_thread() {
        native_page::install_key_hook_on(thread);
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
        && let Some(log) = running::early_log()
    {
        log.info(&format!("gateway detour entered {entered} time(s), loader set: {}", running::loader().is_some()));
    }
    let mut delivery = None;
    let replacement = catch_unwind(AssertUnwindSafe(|| {
        let loader = running::loader()?;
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
        if let Some((event, ticket)) = crate::local_messages::take(bytes) {
            delivery = Some(ticket);
            return Some(event);
        }
        let ready = matches!(gateway::peek(bytes), gateway::Peek::Event("READY"));
        if ready && let Some(user) = gateway::ready_user(bytes) {
            if let Some(id) = serde_json::from_str::<serde_json::Value>(&user).ok().and_then(|user| user["id"].as_str().map(str::to_owned)) {
                running::set_me_id(id);
            }
            loader.host.sign_in(user);
        }
        // The plugins' overrides first, so their events carry the users as Discord will see them
        let overridden = crate::overrides::apply(bytes, running::me_id().as_deref());
        let bytes = overridden.as_deref().unwrap_or(bytes);
        if ready {
            running::set_last_ready(gateway::ready_payload(bytes).map(Arc::from));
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
            if let Some(ticket) = delivery {
                crate::message_history_win::delivered(ticket);
            }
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
