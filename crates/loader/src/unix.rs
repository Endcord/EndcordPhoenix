//! Linux and macOS. The library is preloaded into Discord Phoenix (`LD_PRELOAD`, `DYLD_INSERT_LIBRARIES`) and its
//! constructor starts a thread that reads Discord's executable from disk, resolves and hooks the measured sites, and
//! runs the plugin engine. Linux x86-64 hooks all measured sites unless `ENDCORD_REPORT_ONLY` is set; macOS and AArch64
//! stay report-only and are not release targets.

use std::ffi::{CStr, OsString, c_char, c_int, c_void};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Instant, SystemTime};

use crate::guard::Feature;
use endcord_common::{DiscordBuild, HookStatus, LOADER_FILE, PRELOAD, Paths, REPORT_ONLY, Status};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image, Layout};

use crate::log::{Log, unix_millis};
use crate::running::{self, Chores};
use crate::{gateway, guard, scan};

const NOT_MEASURED: &str = "report only: hooks aren't measured on this platform yet";

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = ".init_array"))]
static CONSTRUCTOR: extern "C" fn() = constructor;

/// The environment as it was when the constructor ran, with this library out of the preload list. Discord may call C
/// `setenv` on other threads later, which Rust's own lock doesn't cover, so everything after the constructor reads this
/// copy instead of the live environment.
static ENVIRONMENT: OnceLock<Vec<(OsString, OsString)>> = OnceLock::new();

/// The environment curl is started with: see [`ENVIRONMENT`]
pub(crate) fn environment() -> Option<&'static [(OsString, OsString)]> {
    ENVIRONMENT.get().map(Vec::as_slice)
}

/// Looks up an environment variable from the snapshot taken in [`constructor`], avoiding live `std::env::var_os`
/// calls after Discord starts (which could race with C `setenv`).
pub(crate) fn env_var(name: &str) -> Option<OsString> {
    environment()?.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

extern "C" fn constructor() {
    // A panic must not unwind into the dynamic loader
    _ = catch_unwind(|| {
        if taken_from_preload() {
            _ = ENVIRONMENT.set(std::env::vars_os().collect());
            let paths = Paths::discover();
            _ = STARTING.set(paths.starting());
            // Counted here, before Discord's main runs, so an exit can't come between it and the note it writes
            let boot = endcord_common::boot::begin(&paths);
            // SAFETY: `normal_exit` takes nothing, never unwinds, and stays loaded: a preloaded library isn't unloaded.
            unsafe { atexit(normal_exit) };
            // Scan and install all hooks synchronously while the process is still single-threaded (before `main`),
            // avoiding any live-patching race with Discord's UI/gateway/media threads.
            let prepared = prepare_hooks(&paths);
            _ = std::thread::Builder::new().name("endcord-start".into()).spawn(move || _ = catch_unwind(|| start(paths, boot, prepared)));
        }
    });
}

/// `starting.json`, removed at a normal exit: see `endcord_common::boot`
static STARTING: OnceLock<PathBuf> = OnceLock::new();

/// Runs at `exit()`, never after a crash, an abort or a kill, so the start didn't end early
extern "C" fn normal_exit() {
    _ = catch_unwind(|| {
        #[cfg(target_os = "linux")]
        crate::guard::clean_exit();
        if let Some(path) = STARTING.get() {
            _ = std::fs::remove_file(path);
        }
    });
}

#[repr(C)]
struct DlInfo {
    file: *const c_char,
    base: *mut c_void,
    symbol: *const c_char,
    address: *mut c_void,
}

#[cfg_attr(target_os = "linux", link(name = "dl"))]
unsafe extern "C" {
    fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int;
    fn atexit(function: extern "C" fn()) -> c_int;
}

/// This library's file name as the dynamic loader opened it, which the launcher's `--dll` may have changed
fn own_file_name() -> Option<String> {
    let mut info = DlInfo { file: std::ptr::null(), base: std::ptr::null_mut(), symbol: std::ptr::null(), address: std::ptr::null_mut() };
    // SAFETY: `constructor` is code in this library and `info` is a writable DlInfo with the C layout.
    if unsafe { dladdr(constructor as *const c_void, &mut info) } == 0 || info.file.is_null() {
        return None;
    }
    // SAFETY: dladdr gave a NUL-terminated path the loader keeps for as long as the library is loaded.
    let path = unsafe { CStr::from_ptr(info.file) }.to_str().ok()?;
    Some(path.rsplit('/').next()?.to_owned())
}

/// Whether this library was preloaded, taking it out of the list so Discord's child processes start without it. A test
/// binary that links the rlib wasn't preloaded, so nothing starts there.
fn taken_from_preload() -> bool {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let (variable, _) = PRELOAD;
    let Some(list) = std::env::var_os(variable) else { return false };
    let own = own_file_name().unwrap_or_else(|| LOADER_FILE.to_owned());
    let Some(rest) = endcord_common::preload_without(list.as_bytes(), &own) else { return false };
    // SAFETY: the dynamic loader runs a preloaded library's constructors before main, while the process has one thread.
    unsafe {
        if rest.is_empty() {
            std::env::remove_var(variable);
        } else {
            std::env::set_var(variable, std::ffi::OsString::from_vec(rest));
        }
    }
    true
}

struct Prepared {
    log: Arc<Log>,
    status: Status,
    problems: Vec<String>,
    hooked: bool,
    report_only: bool,
}

fn prepare_hooks(paths: &Paths) -> Prepared {
    endcord_common::restrict_dir(&paths.root);
    let config = endcord_common::Config::load(paths);
    crate::telemetry::set_enabled(config.block_telemetry);
    crate::net::set_offline(config.offline_mode);
    CLEAN_LINKS.store(config.clean_links, Ordering::Relaxed);

    let log = running::open_log(paths);
    _ = SOUND_FOLDER.set(paths.cache().join("sounds"));
    log.info(&format!("Endcord Phoenix {} in Discord on {} (pid {})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::process::id()));

    let mut status = running::starting_status(SystemTime::now());
    let mut problems = Vec::new();
    let report_only = env_var("ENDCORD_REPORT_ONLY").is_some_and(|v| !v.is_empty());
    let loaded = match load_executable(&log, paths, &mut status) {
        Ok(loaded) => Some(loaded),
        Err(problem) => {
            log.error(&problem);
            problems.push(problem);
            None
        }
    };

    let hooked = if !report_only && let Some((bytes, fingerprint, gateway_fn)) = loaded {
        #[cfg(target_os = "linux")]
        {
            status.tripped = crate::guard::start(paths, &fingerprint, &log);
        }
        install_linux_hooks(paths, &log, &bytes, &fingerprint, gateway_fn, &mut status)
    } else {
        false
    };

    Prepared { log, status, problems, hooked, report_only }
}

fn start(paths: Paths, boot: endcord_common::boot::Start, prepared: Prepared) {
    if running::loader().is_some() {
        return;
    }
    let Prepared { log, mut status, mut problems, hooked, report_only } = prepared;
    let engine = running::spawn_engine(&paths, &log).map(|spawned| running::start_plugins(&paths, &log, spawned, boot, &mut status));
    if let Err(error) = &engine {
        let problem = format!("the plugin engine didn't start: {error}");
        log.error(&problem);
        problems.push(problem);
    }

    if hooked && engine.is_ok() {
        status.state = "running".into();
    } else if report_only {
        log.info("report only: ENDCORD_REPORT_ONLY is set");
        status.state = REPORT_ONLY.into();
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        status.state = REPORT_ONLY.into();
        if problems.is_empty() {
            problems.push("no hooks installed on this build".to_owned());
        }
    } else {
        log.warn(NOT_MEASURED);
        status.state = REPORT_ONLY.into();
        problems.insert(0, NOT_MEASURED.to_owned());
    }
    if !problems.is_empty() {
        status.problem = Some(problems.join("; "));
    }
    status.updated_at = unix_millis(SystemTime::now());
    _ = status.save(&paths);
    if let Ok(engine) = engine {
        _ = running::run(paths, log, engine, status, CHORES);
    }
}

const CHORES: Chores = Chores {
    start: || {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        crate::settings::apply_login();
    },
    config: |config| {
        crate::settings::set_hide_endcord(config.enabled("hide-endcord") && !running::held());
        crate::settings::set_profile_on(config.enabled(endcord_common::page::PROFILE_PLUGIN));
        crate::telemetry::set_enabled(config.block_telemetry);
        crate::net::set_offline(config.offline_mode);
        CLEAN_LINKS.store(config.clean_links, Ordering::Relaxed);
    },
    tick: || {},
};

/// Reads Discord's executable and resolves the manifest (cached per build fingerprint so repeat starts take milliseconds).
fn load_executable(log: &Log, paths: &Paths, status: &mut Status) -> Result<(MappedFile, String, Option<Function>), String> {
    let (path, bytes) = executable()?;
    let fingerprint = scan::file_fingerprint(&bytes);
    status.discord = DiscordBuild { path: path.display().to_string(), fingerprint: fingerprint.clone() };
    let image = Image::parse(&bytes, Layout::File).map_err(|error| format!("Discord's executable doesn't parse: {error}"))?;
    let started = Instant::now();
    let located = match scan::locate(&image, &paths.cache(), &fingerprint) {
        Ok(located) | Err(located) => located,
    };
    status.scan_ms = started.elapsed().as_millis() as u64;
    status.from_cache = located.from_cache;
    let gateway_fn = located.functions.iter().find(|(name, _)| name == "gateway.frame").map(|(_, function)| *function).filter(|function| !function.guessed);
    status.locators = located.statuses;
    log.info(&format!(
        "located {} of {} manifest entries in {} ms{}",
        located.functions.len(),
        status.locators.len(),
        status.scan_ms,
        if located.from_cache { " (cached)" } else { "" }
    ));
    Ok((bytes, fingerprint, gateway_fn))
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
fn install_linux_hooks(_paths: &Paths, _log: &Arc<Log>, _bytes: &[u8], _fingerprint: &str, _gateway_fn: Option<Function>, _status: &mut Status) -> bool {
    false
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn install_linux_hooks(paths: &Paths, log: &Arc<Log>, bytes: &[u8], fingerprint: &str, gateway_fn: Option<Function>, status: &mut Status) -> bool {
    let Some(base) = main_image_base() else {
        log.warn("gateway.frame: couldn't find main executable base address");
        status.hooks.push(HookStatus { name: "gateway.frame".into(), active: false, problem: Some("couldn't find image base".into()) });
        return false;
    };
    let mut hooks: Vec<Hook> = Vec::new();
    let mut any_hook = false;
    let mut gateway_active = false;
    if let Some(gateway_fn) = gateway_fn
        && !guard::held_back(Feature::Gateway, "gateway.frame", &mut status.hooks)
    {
        let address = base.wrapping_add(gateway_fn.begin as usize);
        let len = (gateway_fn.end - gateway_fn.begin) as usize;
        if readable(address, len) {
            // SAFETY: `address..address+len` is a verified readable function in the main executable, which stays mapped
            // for the process lifetime, and `on_frame` matches the measured Linux SysV x86-64 signature.
            let code = unsafe { std::slice::from_raw_parts(address as *const u8, len) };
            // SAFETY: `code` is a whole function from `.eh_frame`, and `on_frame` has the handler's signature.
            match unsafe { Hook::install(code, on_frame as *const () as usize) } {
                Ok(hook) => {
                    FRAME_ORIGINAL.store(hook.original(), Ordering::SeqCst);
                    guard::trampoline(hook.original(), Feature::Gateway);
                    log.info(&format!("hooked gateway.frame at {:#x} (trampoline {:#x})", hook.target(), hook.original()));
                    status.hooks.push(HookStatus { name: "gateway.frame".into(), active: true, problem: None });
                    hooks.push(hook);
                    any_hook = true;
                    gateway_active = true;
                }
                Err(error) => {
                    log.error(&format!("gateway.frame hook failed: {error}"));
                    status.hooks.push(HookStatus { name: "gateway.frame".into(), active: false, problem: Some(error.to_string()) });
                }
            }
        } else {
            log.warn(&format!("gateway.frame: {address:#x} ({len} bytes) isn't readable"));
            status.hooks.push(HookStatus { name: "gateway.frame".into(), active: false, problem: Some("target code isn't readable".into()) });
        }
    }

    if let Ok(image) = Image::parse(bytes, Layout::File) {
        let index = scan::LazyIndex::new(&image);
        // SAFETY: `base` is the live main executable's mapped base from `dl_iterate_phdr`, and each installer verifies
        // function bounds and readable memory before patching.
        unsafe {
            crate::settings::install_at(&index, fingerprint, paths, log, Some(base), &mut hooks, &mut status.hooks);
            crate::serde_hooks::install_at(&index, fingerprint, paths, log, Some(base), &mut hooks, &mut status.hooks);
            crate::actions::install_at(&index, fingerprint, paths, log, Some(base), &mut hooks, &mut status.hooks);
            crate::typing::install_at(&index, fingerprint, paths, log, Some(base), &mut hooks, &mut status.hooks);
            crate::member_since::install_at(&image, fingerprint, paths, log, Some(base), &mut hooks, &mut status.hooks);
            crate::message_tint::install(&image, base, log, &mut hooks, &mut status.hooks);
            if gateway_active {
                crate::message_history::install(&image, base, log, &mut hooks, &mut status.hooks);
            }
            crate::telemetry::install_at(&index, fingerprint, paths, log, Some(base), &mut hooks, &mut status.hooks);
        }
    }
    if !hooks.is_empty() {
        any_hook = true;
        // Keep trampolines mapped for the process lifetime
        std::mem::forget(hooks);
    }
    any_hook
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static FRAME_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static FRAME_ENTERED: AtomicU64 = AtomicU64::new(0);
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static FRAME_SEEN: AtomicBool = AtomicBool::new(false);

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[repr(C)]
struct FrameBytes {
    first: usize,
    second: usize,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
type FrameHandler = unsafe extern "C-unwind" fn(usize, usize, *const FrameBytes, usize, usize, usize) -> usize;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const LARGEST_FRAME: usize = 256 << 20;

#[cfg(target_os = "linux")]
pub(crate) fn readable(address: usize, len: usize) -> bool {
    #[repr(C)]
    struct IoVec {
        base: *mut c_void,
        len: usize,
    }
    unsafe extern "C" {
        fn getpid() -> c_int;
        fn getpagesize() -> c_int;
        fn process_vm_readv(pid: c_int, local: *const IoVec, liovcnt: usize, remote: *const IoVec, riovcnt: usize, flags: usize) -> isize;
    }
    if address == 0 || len == 0 {
        return false;
    }
    let Some(end) = address.checked_add(len) else { return false };
    // SAFETY: `getpagesize` has no preconditions.
    let page = usize::try_from(unsafe { getpagesize() }).unwrap_or(4096).max(4096);
    // SAFETY: `getpid` has no preconditions.
    let pid = unsafe { getpid() };
    // Probe one byte on every page covered by `address..end` through the kernel, which checks actual VM_READ
    // permissions (unlike `msync(MS_ASYNC)`, which returns 0 on PROT_NONE guard pages).
    let mut probe = 0u8;
    let local = IoVec { base: (&raw mut probe).cast(), len: 1 };
    let mut cursor = address;
    while cursor < end {
        let remote = IoVec { base: cursor as *mut c_void, len: 1 };
        // SAFETY: `local` points to `probe` (1 writable byte); `process_vm_readv` returns EFAULT on unreadable pages.
        if unsafe { process_vm_readv(pid, &local, 1, &remote, 1, 0) } != 1 {
            return false;
        }
        let next_page = (cursor & !(page - 1)).saturating_add(page);
        if next_page <= cursor {
            break;
        }
        cursor = next_page;
    }
    true
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(crate) fn readable(address: usize, len: usize) -> bool {
    const MS_ASYNC: c_int = 1;
    unsafe extern "C" {
        fn msync(addr: *mut c_void, length: usize, flags: c_int) -> c_int;
        fn getpagesize() -> c_int;
    }
    if address == 0 || len == 0 {
        return false;
    }
    // SAFETY: `getpagesize` has no preconditions.
    let page = usize::try_from(unsafe { getpagesize() }).unwrap_or(4096).max(4096);
    let start = address & !(page - 1);
    let Some(end) = address.checked_add(len) else { return false };
    let span = end - start;
    // SAFETY: `msync` with MS_ASYNC checks whether the page range is mapped.
    unsafe { msync(start as *mut c_void, span, MS_ASYNC) == 0 }
}

/// The main executable's mapped image base (`dlpi_addr + lowest PT_LOAD p_vaddr`)
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn main_image_base() -> Option<usize> {
    const PT_LOAD: u32 = 1;
    #[repr(C)]
    struct Elf64Phdr {
        p_type: u32,
        p_flags: u32,
        p_offset: u64,
        p_vaddr: u64,
        p_paddr: u64,
        p_filesz: u64,
        p_memsz: u64,
        p_align: u64,
    }
    #[repr(C)]
    struct DlPhdrInfo {
        addr: usize,
        name: *const c_char,
        phdr: *const Elf64Phdr,
        phnum: u16,
    }
    type Callback = unsafe extern "C" fn(*mut c_void, usize, *mut c_void) -> c_int;
    unsafe extern "C" {
        fn dl_iterate_phdr(callback: Callback, data: *mut c_void) -> c_int;
    }
    unsafe extern "C" fn first_main(info: *mut c_void, _size: usize, data: *mut c_void) -> c_int {
        let _scope = guard::enter(Feature::Gateway);
        // SAFETY: `dl_iterate_phdr` passes a valid `DlPhdrInfo` and our `&mut Option<usize>` pointer.
        let info = unsafe { &*(info as *const DlPhdrInfo) };
        // SAFETY: `info.name` is a NUL-terminated string from the dynamic linker; empty means the main executable.
        if !info.name.is_null() && unsafe { *info.name } != 0 {
            return 0;
        }
        // SAFETY: `info.phdr` has `info.phnum` entries from the kernel/linker.
        let phdrs = unsafe { std::slice::from_raw_parts(info.phdr, usize::from(info.phnum)) };
        let min_vaddr = phdrs.iter().filter(|ph| ph.p_type == PT_LOAD).map(|ph| ph.p_vaddr).min().unwrap_or(0);
        // SAFETY: `data` points to `found: Option<usize>` on `main_image_base`'s stack.
        unsafe { *data.cast::<Option<usize>>() = Some(info.addr.wrapping_add(min_vaddr as usize)) };
        1
    }
    let mut found: Option<usize> = None;
    // SAFETY: `first_main` does not unwind and only writes to `found`.
    unsafe { dl_iterate_phdr(first_main, (&raw mut found).cast()) };
    found
}

/// # Safety
/// `data` may point anywhere; each memory range is checked with `readable` before reading.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
unsafe fn frame_bytes<'a>(data: *const FrameBytes) -> Option<&'a [u8]> {
    // SAFETY: every pointer read is preceded by a `readable` check of its exact range.
    unsafe {
        if data.is_null() || !readable(data as usize, size_of::<FrameBytes>()) {
            return None;
        }
        let raw = std::ptr::read_unaligned(data);
        let (pointer, length) = if raw.first != 0 {
            (raw.first, raw.second)
        } else {
            if raw.second == 0 || !readable(raw.second, 24) {
                return None;
            }
            let vec = std::ptr::read_unaligned(raw.second as *const [usize; 3]);
            (vec[1], vec[2])
        };
        if pointer == 0 || length == 0 || length > LARGEST_FRAME || !readable(pointer, length) {
            return None;
        }
        Some(std::slice::from_raw_parts(pointer as *const u8, length))
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
unsafe extern "C-unwind" fn on_frame(out: usize, session: usize, data: *const FrameBytes, a4: usize, a5: usize, a6: usize) -> usize {
    let _scope = guard::enter(Feature::Gateway);
    // SAFETY: `FRAME_ORIGINAL` is set when installing the hook and points to the valid trampoline.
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
        // SAFETY: the slice is only used inside this call before passing on to `original`.
        let bytes = unsafe { frame_bytes(data) };
        if !FRAME_SEEN.swap(true, Ordering::Relaxed) {
            let shape = match bytes {
                Some(b) => format!("frame_bytes read {} bytes, looks like json={}", b.len(), b.first() == Some(&b'{')),
                None => "frame_bytes could NOT read the third argument (the calling convention differs)".to_owned(),
            };
            loader.log.info(&format!("first gateway frame intercepted on Linux: {shape}; data={:#x}", data as usize));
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
            // SAFETY: `view` points to `bytes`, both kept alive until `original` returns.
            let result = guard::discord(|| unsafe { original(out, session, &view, a4, a5, a6) });
            // The original receiver returned normally. The queue alone is never an acknowledgement.
            if let Some(ticket) = delivery {
                crate::message_history::delivered(ticket);
            }
            drop(bytes);
            result
        }
    }
}

/// Read-only `mmap` of Discord's executable on disk, so cached startups only fault the pages they inspect instead of
/// copying a 400+ MB binary into heap memory.
struct MappedFile {
    ptr: *mut c_void,
    len: usize,
}

impl MappedFile {
    fn open(path: &std::path::Path) -> Result<Self, String> {
        use std::os::fd::AsRawFd;
        const PROT_READ: c_int = 1;
        const MAP_PRIVATE: c_int = 2;
        unsafe extern "C" {
            fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: isize) -> *mut c_void;
        }
        let file = std::fs::File::open(path).map_err(|error| format!("Discord's executable couldn't be opened: {error}"))?;
        let len = usize::try_from(file.metadata().map_err(|error| format!("Discord's executable metadata couldn't be read: {error}"))?.len())
            .map_err(|_| "Discord's executable is too large to map")?;
        if len == 0 {
            return Err("Discord's executable is empty".into());
        }
        // SAFETY: `file` is a valid open descriptor of length `len`; `MAP_PRIVATE | PROT_READ` creates an immutable
        // private view that outlives closing `file`.
        let ptr = unsafe { mmap(std::ptr::null_mut(), len, PROT_READ, MAP_PRIVATE, file.as_raw_fd(), 0) };
        if ptr == usize::MAX as *mut c_void || ptr.is_null() {
            return Err("Discord's executable couldn't be mapped".into());
        }
        Ok(Self { ptr, len })
    }
}

impl std::ops::Deref for MappedFile {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: `self.ptr..self.ptr + self.len` is a valid read-only mapping until `Drop` unmaps it.
        unsafe { std::slice::from_raw_parts(self.ptr as *const u8, self.len) }
    }
}

impl Drop for MappedFile {
    fn drop(&mut self) {
        unsafe extern "C" {
            fn munmap(addr: *mut c_void, len: usize) -> c_int;
        }
        // SAFETY: `self.ptr` and `self.len` came from `mmap` in `MappedFile::open`.
        unsafe {
            munmap(self.ptr, self.len);
        }
    }
}

/// The main executable's path and its read-only memory mapping on disk
#[cfg(not(target_vendor = "apple"))]
fn executable() -> Result<(PathBuf, MappedFile), String> {
    let link = PathBuf::from("/proc/self/exe");
    // Open through the link, which still works when the file was replaced after Discord started
    let mapped = MappedFile::open(&link)?;
    Ok((std::fs::read_link(&link).unwrap_or(link), mapped))
}

/// The main executable's path and its read-only memory mapping on disk
#[cfg(target_vendor = "apple")]
fn executable() -> Result<(PathBuf, MappedFile), String> {
    use std::ffi::{CStr, c_char, c_int};
    use std::os::unix::ffi::OsStrExt;

    unsafe extern "C" {
        fn _NSGetExecutablePath(buffer: *mut c_char, size: *mut u32) -> c_int;
    }
    let mut size: u32 = 0;
    // SAFETY: with a size of 0 dyld writes nothing to the buffer, only the size it needs into `size`.
    unsafe { _NSGetExecutablePath(std::ptr::null_mut(), &mut size) };
    let mut buffer = vec![0u8; size as usize + 1];
    size = buffer.len() as u32;
    // SAFETY: `buffer` holds `size` bytes, as dyld is told.
    if unsafe { _NSGetExecutablePath(buffer.as_mut_ptr().cast(), &mut size) } != 0 {
        return Err("dyld didn't say where Discord's executable is".into());
    }
    let path = CStr::from_bytes_until_nul(&buffer).map_err(|_| "dyld gave an unterminated path")?;
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(path.to_bytes()));
    let mapped = MappedFile::open(&path)?;
    Ok((path, mapped))
}

static SOUND_FOLDER: OnceLock<PathBuf> = OnceLock::new();
const SOUNDS_AT_ONCE: usize = 4;
static SOUNDS_PLAYING: AtomicUsize = AtomicUsize::new(0);

fn tool(program: &str) -> Command {
    let mut command = Command::new(program);
    if let Some(env) = environment() {
        command.env_clear().envs(env.iter().cloned());
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

/// Desktop notification through the session D-Bus, passing its content via stdin instead of process arguments.
/// Systems without PyGObject or a notification service receive at most a generic, non-private fallback.
pub(crate) fn notify(title: &str, text: &str) {
    #[cfg(not(target_vendor = "apple"))]
    {
        let payload = notification_payload(title, text);
        _ = std::thread::Builder::new().name("endcord-notify".into()).spawn(move || {
            if !notify_dbus(&payload) {
                _ = tool("/usr/bin/notify-send").args(["--app-name=Endcord", "--", "Endcord", "You have a notification in Discord."]).status();
            }
        });
    }
    #[cfg(target_vendor = "apple")]
    let _ = (title, text);
}

#[cfg(not(target_vendor = "apple"))]
fn notification_payload(title: &str, text: &str) -> Vec<u8> {
    let clean = |value: &str, limit| value.chars().filter(|&ch| ch != '\0').take(limit).collect::<String>();
    serde_json::to_vec(&(clean(title, 128), clean(text, 4096))).unwrap_or_default()
}

#[cfg(not(target_vendor = "apple"))]
fn notify_dbus(payload: &[u8]) -> bool {
    // Constant code and system interpreter; neither message nor plugin name appears in argv or an environment variable.
    // -I prevents PYTHONPATH and user-site modules from replacing the system's PyGObject.
    const SCRIPT: &str = r#"
import json, sys
from gi.repository import Gio, GLib
title, text = json.load(sys.stdin.buffer)
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
bus.call_sync('org.freedesktop.Notifications', '/org/freedesktop/Notifications',
              'org.freedesktop.Notifications', 'Notify',
              GLib.Variant('(susssasa{sv}i)', ('Endcord', 0, '', title, text, [], {}, -1)),
              GLib.VariantType.new('(u)'), Gio.DBusCallFlags.NONE, 3000, None)
"#;
    let Ok(mut child) = tool("/usr/bin/python3").args(["-I", "-c", SCRIPT]).stdin(Stdio::piped()).spawn() else { return false };
    let sent = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(payload).is_ok());
    if !sent {
        _ = child.kill();
    }
    child.wait().is_ok_and(|status| status.success()) && sent
}

/// Copies `text` to the system clipboard (Wayland `wl-copy`, then X11 `xclip`/`xsel`; `pbcopy` on macOS)
pub(crate) fn copy_to_clipboard(text: &str) -> bool {
    #[cfg(target_vendor = "apple")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(not(target_vendor = "apple"))]
    let candidates: &[(&str, &[&str])] = &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"]), ("xsel", &["--clipboard", "--input"])];

    for (program, args) in candidates {
        let mut command = tool(program);
        command.args(*args).stdin(Stdio::piped());
        let Ok(mut child) = command.spawn() else { continue };
        if let Some(mut stdin) = child.stdin.take()
            && stdin.write_all(text.as_bytes()).is_ok()
        {
            drop(stdin);
            if child.wait().is_ok_and(|status| status.success()) {
                return true;
            }
        } else {
            _ = child.kill();
            _ = child.wait();
        }
    }
    false
}

/// Allowed URL check shared with Windows.
fn link_allowed(url: &str) -> bool {
    endcord_common::link_allowed(url)
}

static CLEAN_LINKS: AtomicBool = AtomicBool::new(true);

/// Opens a web or app link in the user's handler (`xdg-open` on Linux, `open` on macOS)
pub(crate) fn open_link(url: &str) -> bool {
    if !link_allowed(url) {
        return false;
    }
    let cleaned = if CLEAN_LINKS.load(Ordering::Relaxed) { endcord_common::strip_url_tracking(url) } else { url.to_owned() };
    let program = if cfg!(target_vendor = "apple") { "open" } else { "xdg-open" };
    let Ok(mut child) = tool(program).arg(&cleaned).spawn() else { return false };
    _ = std::thread::Builder::new().name("endcord-reap".into()).spawn(move || _ = child.wait());
    true
}

fn sound_file_for(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let extension = url.split(['?', '#']).next().and_then(|path| path.rsplit('.').next()).filter(|ext| ["mp3", "wav", "ogg"].contains(ext)).unwrap_or("mp3");
    format!("{hash:016x}.{extension}")
}

/// Fetches an https sound into `cache/sounds` and plays it with the first installed player
pub(crate) fn play_sound(url: &str, volume: f64) -> bool {
    let Some(folder) = SOUND_FOLDER.get().cloned() else { return false };
    if SOUNDS_PLAYING.fetch_add(1, Ordering::Relaxed) >= SOUNDS_AT_ONCE {
        SOUNDS_PLAYING.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    let url = url.to_owned();
    let clamped = volume.clamp(0.0, 100.0);
    let started = std::thread::Builder::new().name("endcord-sound".into()).spawn(move || {
        let path = folder.join(sound_file_for(&url));
        if !path.is_file() {
            match crate::net::get_bytes(&url) {
                Ok((200, bytes)) if !bytes.is_empty() && bytes.len() < (16 << 20) => {
                    _ = endcord_common::write_atomic(&path, &bytes);
                }
                _ => {
                    SOUNDS_PLAYING.fetch_sub(1, Ordering::Relaxed);
                    return;
                }
            }
        }
        play_cached_sound(&path, clamped);
        SOUNDS_PLAYING.fetch_sub(1, Ordering::Relaxed);
    });
    if started.is_err() {
        SOUNDS_PLAYING.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    true
}

fn play_cached_sound(path: &std::path::Path, volume: f64) {
    #[cfg(target_vendor = "apple")]
    {
        let level = format!("{:.2}", volume / 100.0);
        _ = tool("afplay").args(["-v", &level]).arg(path).status();
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let pw = format!("{:.2}", volume / 100.0);
        let pa = ((volume / 100.0) * 65536.0).round() as u32;
        let pct = volume.round() as u32;
        if tool("pw-play").args(["--volume", &pw]).arg(path).status().is_ok_and(|s| s.success()) {
            return;
        }
        if tool("paplay").arg(format!("--volume={pa}")).arg(path).status().is_ok_and(|s| s.success()) {
            return;
        }
        if tool("ffplay").args(["-nodisp", "-autoexit", "-loglevel", "quiet", "-volume", &pct.to_string()]).arg(path).status().is_ok_and(|s| s.success()) {
            return;
        }
        _ = tool("mpv").args(["--no-video", "--really-quiet", &format!("--volume={pct}")]).arg(path).status();
    }
}

#[cfg(test)]
mod tests {
    use super::link_allowed;

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn notifications_use_bounded_unicode_payloads() {
        let payload = super::notification_payload("private\0title", &"é".repeat(5000));
        let (title, text): (String, String) = serde_json::from_slice(&payload).unwrap();
        assert_eq!(title, "privatetitle");
        assert_eq!(text.chars().count(), 4096);
    }

    #[test]
    fn only_safe_links_pass() {
        assert!(link_allowed("https://discord.com/channels/@me"));
        assert!(link_allowed("http://example.com"));
        assert!(link_allowed("steam://rungameid/730"));
        assert!(!link_allowed("file:///etc/passwd"));
        assert!(!link_allowed("javascript:alert(1)"));
        assert!(!link_allowed("data:text/html,hi"));
        assert!(!link_allowed("smb://server/share"));
        assert!(!link_allowed("ftp://server/file"));
        assert!(!link_allowed("mailto://a@example.com"));
        assert!(!link_allowed("unknown://anything"));
        assert!(!link_allowed("https://user@example.com/path"));
        assert!(link_allowed("com.epicgames.launcher://apps/foo?action=launch"));
        assert!(!link_allowed("https://example.com/\n"));
    }

    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn finds_own_image_base_and_checks_readable_memory() {
        let base = super::main_image_base().expect("main executable base");
        assert!(base > 0 && super::readable(base, 4));
        // SAFETY: `base` is the mapped ELF header checked readable right above.
        assert_eq!(unsafe { std::slice::from_raw_parts(base as *const u8, 4) }, b"\x7fELF");
        assert!(!super::readable(0, 4));
    }
}
