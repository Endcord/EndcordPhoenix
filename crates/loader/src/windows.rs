//! Inside Discord's process: the image in memory, the hook, and the threads that keep plugins and status current.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use endcord_common::{DiscordBuild, HookStatus, Paths, Status};
use endcord_hook::Hook;
use endcord_runtime::{EngineThread, Options, Outcome};
use endcord_sigscan::{Image, Layout};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery};

use crate::gateway::{self, Plugins, Stats};
use crate::host::PhoenixHost;
use crate::log::{Log, unix_millis};
use crate::plugins::Plugins as PluginFolder;
use crate::scan;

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

impl Plugins for EngineThread {
    fn wants(&self, event: &str) -> bool {
        self.wants().event(event)
    }

    fn gateway(&self, event: &str, payload: &str) -> Outcome {
        EngineThread::gateway(self, event.to_owned(), payload.to_owned())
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
    let started = SystemTime::now();
    log.info(&format!("Endcord Native {} in Discord (pid {})", env!("CARGO_PKG_VERSION"), std::process::id()));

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
    status.scan_ms = located.millis;
    status.from_cache = located.from_cache;
    log.info(&format!("located {} function(s) in {} ms{}", located.functions.len(), located.millis, if located.from_cache { " (cached)" } else { "" }));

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
    status.plugins = folder.statuses();

    let mut hooks = Vec::new();
    for (name, function) in &located.functions {
        let Some(code) = image.read(function.begin, (function.end - function.begin) as usize) else { continue };
        let detour = match name.as_str() {
            "gateway.frame" => on_frame as *const () as usize,
            _ => continue,
        };
        match unsafe { Hook::install(code, detour) } {
            Ok(hook) => {
                FRAME_ORIGINAL.store(hook.original(), Ordering::SeqCst);
                status.hooks.push(HookStatus { name: name.clone(), active: true, problem: None });
                log.info(&format!("hooked {name}"));
                hooks.push(hook);
            }
            Err(error) => {
                status.hooks.push(HookStatus { name: name.clone(), active: false, problem: Some(error.to_string()) });
                log.error(&format!("couldn't hook {name}: {error}"));
            }
        }
    }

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
    std::thread::Builder::new().name("endcord-watch".into()).spawn(watch).map_err(|_| ())?;
    Ok(())
}

/// Every second: apply changes to the folder; every few, write the status if anything moved
fn watch() {
    let Some(loader) = LOADER.get() else { return };
    let mut ticks = 0u64;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        ticks += 1;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut folder = loader.folder.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = folder.sync(&loader.engine, &loader.log);
            let mut status = loader.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let counters = loader.stats.snapshot();
            if changed || ticks.is_multiple_of(5) && counters != status.counters {
                status.plugins = folder.statuses();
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

unsafe fn frame_bytes<'a>(data: *const FrameBytes) -> Option<&'a [u8]> {
    let data = unsafe { data.as_ref() }?;
    let (pointer, length) = if data.first != 0 {
        (data.first, data.second)
    } else {
        let vec = unsafe { (data.second as *const [usize; 3]).as_ref() }?;
        (vec[1], vec[2])
    };
    (pointer != 0).then(|| unsafe { std::slice::from_raw_parts(pointer as *const u8, length) })
}

/// Stands in for Phoenix's gateway frame handler: (out, session, frame bytes, and three more passed through)
unsafe extern "C-unwind" fn on_frame(out: usize, session: usize, data: *const FrameBytes, a4: usize, a5: usize, a6: usize) -> usize {
    let original: FrameHandler = unsafe { std::mem::transmute(FRAME_ORIGINAL.load(Ordering::Relaxed)) };
    let replacement = catch_unwind(AssertUnwindSafe(|| {
        let loader = LOADER.get()?;
        let bytes = unsafe { frame_bytes(data) }?;
        if matches!(gateway::peek(bytes), gateway::Peek::Event("READY"))
            && let Some(user) = gateway::ready_user(bytes)
        {
            loader.host.sign_in(user);
        }
        gateway::rewrite(bytes, &loader.engine, &loader.stats)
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
