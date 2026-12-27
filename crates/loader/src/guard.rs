//! The crash guard. Every detour, and every callback Discord or Windows makes into Endcord, runs in a [`Scope`] naming
//! its [`Feature`]. A vectored handler notes a fault inside one, or anywhere in this DLL, in `crash.json` before Windows
//! ends the process. The next start leaves that feature off on that Discord build (`endcord_common::guard`).
//! Windows uses this platform-specific handler; Linux also has native hooks and its own startup guard path.
#![cfg_attr(not(windows), allow(dead_code))]

use std::cell::Cell;
use std::fmt;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use endcord_common::HookStatus;
use endcord_common::guard::TURNED_OFF;

/// What a fault turns off. Each lists the code that runs in its scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    /// `windows::on_frame`
    Gateway,
    /// `settings::{filter_detour, sections_detour, section_view_detour, section_load_detour}`
    SettingsRows,
    /// `native_page::{selected_detour, draw, on_switch, on_button}`
    SettingsPage,
    /// `native_page::key_hook`
    Keys,
    /// `serde_hooks::{message_detour, attachment_detour}`
    Messages,
    /// `serde_hooks::voice_detour`
    Voice,
    /// `serde_hooks::profile_detour`
    Profiles,
    /// `member_since::format_detour`
    MemberSince,
    /// `serde_hooks::media_detour`
    Pictures,
    /// `typing::typing_detour`
    Typing,
    /// `actions::noticed`, called by the stubs in front of the watched functions
    Actions,
    /// The pets thread
    Pets,
    /// `telemetry::send_request_detour`
    Telemetry,
    /// Message Logger's body color override
    MessageTint,
    /// Message Logger context actions and their local event receiver
    MessageHistory,
}

impl Feature {
    pub const ALL: [Feature; 15] = [
        Feature::Gateway,
        Feature::SettingsRows,
        Feature::SettingsPage,
        Feature::Keys,
        Feature::Messages,
        Feature::Voice,
        Feature::Profiles,
        Feature::MemberSince,
        Feature::Pictures,
        Feature::Typing,
        Feature::Actions,
        Feature::Pets,
        Feature::Telemetry,
        Feature::MessageTint,
        Feature::MessageHistory,
    ];

    /// `guard.json` keeps strikes by it, so it never changes
    pub fn id(self) -> &'static str {
        match self {
            Feature::Gateway => "gateway",
            Feature::SettingsRows => "settings-rows",
            Feature::SettingsPage => "settings-page",
            Feature::Keys => "keys",
            Feature::Messages => "messages",
            Feature::Voice => "voice",
            Feature::Profiles => "profiles",
            Feature::MemberSince => "member-since",
            Feature::Pictures => "pictures",
            Feature::Typing => "typing",
            Feature::Actions => "actions",
            Feature::Pets => "pets",
            Feature::Telemetry => "telemetry",
            Feature::MessageTint => "message-tint",
            Feature::MessageHistory => "message-history",
        }
    }

    /// For the Endcord page
    pub fn name(self) -> &'static str {
        match self {
            Feature::Gateway => "Gateway events",
            Feature::SettingsRows => "Settings sidebar",
            Feature::SettingsPage => "Settings page",
            Feature::Keys => "Keyboard shortcuts",
            Feature::Messages => "Message hooks",
            Feature::Voice => "Voice state",
            Feature::Profiles => "Profile hooks",
            Feature::MemberSince => "Member Since date",
            Feature::Pictures => "Pictures",
            Feature::Typing => "Typing indicator",
            Feature::Actions => "Action notices",
            Feature::Pets => "Pets",
            Feature::Telemetry => "Telemetry blocker",
            Feature::MessageTint => "Deleted message color",
            Feature::MessageHistory => "Message Logger actions",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.id() == id)
    }

    fn bit(self) -> u32 {
        1 << self as u32
    }
}

/// Features off on this build, one bit each
static TRIPPED: AtomicU32 = AtomicU32::new(0);

/// Room for every hook the loader installs (the action notices take the most, a few dozen)
const MAX_TRAMPOLINES: usize = 256;
/// A trampoline is the moved instructions plus a jump back, well inside this, alone in its own allocation
const TRAMPOLINE_SPAN: usize = 256;
static TRAMPOLINES: [AtomicUsize; MAX_TRAMPOLINES] = [const { AtomicUsize::new(0) }; MAX_TRAMPOLINES];
static TRAMPOLINE_FEATURES: [AtomicU32; MAX_TRAMPOLINES] = [const { AtomicU32::new(0) }; MAX_TRAMPOLINES];
static TRAMPOLINE_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Notes where a hook put the instructions it moved out of Discord's function. Discord's call to the original runs
/// through them outside any scope, so a fault there is otherwise nobody's, though only a bad relocation causes one.
pub fn trampoline(start: usize, feature: Feature) {
    let index = TRAMPOLINE_COUNT.fetch_add(1, Ordering::AcqRel);
    if index < MAX_TRAMPOLINES {
        TRAMPOLINE_FEATURES[index].store(feature as u32, Ordering::Relaxed);
        TRAMPOLINES[index].store(start, Ordering::Release);
    }
}

/// The feature whose trampoline holds `address`
fn trampoline_feature(address: usize) -> Option<Feature> {
    let count = TRAMPOLINE_COUNT.load(Ordering::Acquire).min(MAX_TRAMPOLINES);
    (0..count).find_map(|index| {
        let start = TRAMPOLINES[index].load(Ordering::Acquire);
        let inside = start != 0 && address.wrapping_sub(start) < TRAMPOLINE_SPAN;
        inside.then(|| Feature::ALL.get(TRAMPOLINE_FEATURES[index].load(Ordering::Relaxed) as usize).copied()).flatten()
    })
}

pub fn tripped(feature: Feature) -> bool {
    TRIPPED.load(Ordering::Relaxed) & feature.bit() != 0
}

/// True when `feature` is off after a crash, once `hook` is listed as turned off
pub fn held_back(feature: Feature, hook: &str, statuses: &mut Vec<HookStatus>) -> bool {
    if !tripped(feature) {
        return false;
    }
    statuses.push(HookStatus { name: hook.into(), active: false, problem: Some(TURNED_OFF.into()) });
    true
}

/// Set on a thread once the handler noted a fault on it
const FAULTED: u8 = 0x80;

thread_local! {
    /// The running feature's place in [`Feature::ALL`] plus one, 0 for none, with [`FAULTED`]
    static CURRENT: Cell<u8> = const { Cell::new(0) };
}

/// Code runs as its feature until this drops, then as whatever ran before
#[must_use]
pub struct Scope(u8);

pub fn enter(feature: Feature) -> Scope {
    let prev = CURRENT.replace(feature as u8 + 1);
    #[cfg(target_os = "linux")]
    handler::scope_set(feature as u8 + 1);
    Scope(prev)
}

/// Runs Discord's own function from inside a detour, as no feature: a fault in Discord's code handed only plain data
/// (JSON, text, numbers) is Discord's, and shouldn't turn the feature off
pub fn discord<T>(call: impl FnOnce() -> T) -> T {
    let next = CURRENT.get() & FAULTED;
    let prev = CURRENT.replace(next);
    #[cfg(target_os = "linux")]
    handler::scope_set(next);
    let _restore = Scope(prev);
    call()
}

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.set(self.0);
        #[cfg(target_os = "linux")]
        handler::scope_set(self.0);
    }
}

/// The feature running on this thread
pub fn running() -> Option<Feature> {
    CURRENT.try_with(Cell::get).ok().and_then(feature_of)
}

fn feature_of(state: u8) -> Option<Feature> {
    Feature::ALL.get(usize::from(state & !FAULTED).checked_sub(1)?).copied()
}

/// A loaded module's address range, set once
struct Span {
    base: AtomicUsize,
    size: AtomicUsize,
}

impl Span {
    const fn new() -> Self {
        Self { base: AtomicUsize::new(0), size: AtomicUsize::new(0) }
    }

    fn set(&self, base: usize, size: usize) {
        self.size.store(size, Ordering::Relaxed);
        self.base.store(base, Ordering::Relaxed);
    }

    fn offset(&self, address: usize) -> Option<usize> {
        let base = self.base.load(Ordering::Relaxed);
        let offset = address.checked_sub(base)?;
        (base != 0 && offset < self.size.load(Ordering::Relaxed)).then_some(offset)
    }
}

static DISCORD: Span = Span::new();
static OURS: Span = Span::new();

/// Where an address is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Discord(usize),
    Endcord(usize),
    Elsewhere(usize),
}

impl Place {
    pub fn of(address: usize) -> Self {
        if let Some(offset) = DISCORD.offset(address) {
            Place::Discord(offset)
        } else if let Some(offset) = OURS.offset(address) {
            Place::Endcord(offset)
        } else {
            Place::Elsewhere(address)
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Discord(offset) => write!(f, "Discord.exe+{offset:#x}"),
            Place::Endcord(offset) => write!(f, "endcord.dll+{offset:#x}"),
            Place::Elsewhere(address) => write!(f, "{address:#x}"),
        }
    }
}

/// Formats into a fixed buffer, so the exception handler never allocates
struct Cursor<'a> {
    out: &'a mut [u8],
    at: usize,
}

impl fmt::Write for Cursor<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.at + text.len();
        self.out.get_mut(self.at..end).ok_or(fmt::Error)?.copy_from_slice(text.as_bytes());
        self.at = end;
        Ok(())
    }
}

/// `crash.json`'s text in `out`, or None when it doesn't fit
fn write_note(out: &mut [u8], feature: &str, code: u32, place: Place, fingerprint: &str, time: u64, pid: u32) -> Option<usize> {
    let mut cursor = Cursor { out, at: 0 };
    fmt::Write::write_fmt(
        &mut cursor,
        format_args!(
            r#"{{"feature":"{feature}","code":"{code:#010x}","address":"{place}","fingerprint":"{fingerprint}","version":"{}","time":{time},"pid":{pid}}}"#,
            env!("CARGO_PKG_VERSION")
        ),
    )
    .ok()?;
    Some(cursor.at)
}

#[cfg(any(windows, target_os = "linux"))]
pub use handler::{clean_exit, start};

#[cfg(windows)]
mod handler {
    use std::cell::{Cell, UnsafeCell};
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use endcord_common::Paths;
    use endcord_common::guard::{ENDCORD, Tripped};
    use windows_sys::Win32::Foundation::{
        CloseHandle, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_INT_DIVIDE_BY_ZERO, EXCEPTION_PRIV_INSTRUCTION, GENERIC_WRITE,
        INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{CREATE_ALWAYS, CreateFileW, DeleteFileW, FILE_ATTRIBUTE_NORMAL, WriteFile};
    use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS};
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW, GetModuleHandleW,
    };

    use super::{CURRENT, DISCORD, FAULTED, Feature, OURS, Place, TRIPPED, feature_of, write_note};
    use crate::log::Log;

    /// `crash.json`, nul-terminated
    static PATH: OnceLock<Vec<u16>> = OnceLock::new();
    static FINGERPRINT: OnceLock<String> = OnceLock::new();
    static ARMED: AtomicBool = AtomicBool::new(false);
    /// Held while a note is written, so a fault inside the handler or on another thread can't interleave
    static BUSY: AtomicBool = AtomicBool::new(false);
    /// The last fault noted, so one that repeats at the same place is written once
    static LAST: AtomicU64 = AtomicU64::new(0);
    /// Unix seconds of this run's last note, 0 for none
    static NOTED_AT: AtomicU64 = AtomicU64::new(0);
    /// A crash handler may end the process with ExitProcess too, so a note this fresh is kept at exit
    const FRESH_SECONDS: u64 = 10;

    struct Note(UnsafeCell<[u8; 512]>);
    // SAFETY: only used while `BUSY` is held.
    unsafe impl Sync for Note {}
    static NOTE: Note = Note(UnsafeCell::new([0; 512]));

    fn unix_seconds() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
    }

    /// Folds the last run's crash into `guard.json`, keeps off what it lists for this build and arms the handler.
    /// Returns what stays off, for the status.
    pub fn start(paths: &Paths, fingerprint: &str, log: &Log) -> Vec<Tripped> {
        let (mut saved, crash) = endcord_common::guard::fold_crash(paths);
        if saved.forget_other_version(fingerprint, env!("CARGO_PKG_VERSION")) {
            _ = saved.save(paths);
            log.info("crash guard: this Endcord version retries what an older one turned off");
        }
        if let Some(crash) = crash {
            log.error(&format!(
                "crash guard: the last run crashed in {} at {} (exception {}, build {})",
                crash.feature, crash.address, crash.code, crash.fingerprint
            ));
        }
        let ours = saved.strikes(fingerprint, ENDCORD);
        if ours > 0 {
            log.warn(&format!("crash guard: Discord crashed in Endcord's own code {ours} time(s) on this build"));
        }
        let mut off = Vec::new();
        for id in saved.tripped(fingerprint) {
            let Some(feature) = Feature::from_id(&id) else { continue };
            TRIPPED.fetch_or(feature.bit(), Ordering::Relaxed);
            log.warn(&format!("crash guard: {id} stays off on this build after a crash, until the Endcord page turns it back on"));
            off.push(Tripped { id, name: feature.name().into() });
        }
        arm(paths, fingerprint);
        off
    }

    /// The size of the image loaded at `base`, from its PE header
    ///
    /// # Safety
    /// `base` is a loaded module.
    unsafe fn image_size(base: usize) -> usize {
        // SAFETY: Windows mapped the module from a valid PE, so e_lfanew and SizeOfImage lie in its header page.
        unsafe {
            let pe = std::ptr::read_unaligned((base + 0x3c) as *const u32) as usize;
            std::ptr::read_unaligned((base + pe + 0x50) as *const u32) as usize
        }
    }

    /// Notes where Discord and this DLL sit and registers the handler, once
    fn arm(paths: &Paths, fingerprint: &str) {
        if ARMED.swap(true, Ordering::Relaxed) {
            return;
        }
        // SAFETY: a null name asks for the main module, which is always loaded.
        let discord = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
        if discord != 0 {
            // SAFETY: `discord` is the main module's base.
            DISCORD.set(discord, unsafe { image_size(discord) });
        }
        let mut ours = std::ptr::null_mut();
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        // SAFETY: FROM_ADDRESS takes any address in a module, here a function of ours, and only writes the handle to `ours`.
        if unsafe { GetModuleHandleExW(flags, arm as *const () as *const u16, &mut ours) } != 0 {
            // SAFETY: `ours` is this DLL's base, and the DLL is running this code.
            OURS.set(ours as usize, unsafe { image_size(ours as usize) });
        }
        _ = PATH.set(paths.crash().as_os_str().encode_wide().chain(Some(0)).collect());
        // Written into the note's JSON as it is
        _ = FINGERPRINT.set(fingerprint.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect());
        // SAFETY: `on_exception` only reads the record it is handed and never handles it. This DLL is never unloaded
        // (Discord's hooked code jumps into it), so the handler can't dangle.
        unsafe { AddVectoredExceptionHandler(1, Some(on_exception)) };
    }

    /// Always on. Never handles anything.
    unsafe extern "system" fn on_exception(pointers: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: Windows passes the exception being dispatched.
        if let Some(record) = unsafe { pointers.as_ref().and_then(|pointers| pointers.ExceptionRecord.as_ref()) } {
            note(record.ExceptionCode, record.ExceptionAddress as usize);
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    /// Writes `crash.json` for a fault inside a feature or in this DLL, without allocating
    fn note(code: i32, address: usize) {
        if !matches!(code, EXCEPTION_ACCESS_VIOLATION | EXCEPTION_ILLEGAL_INSTRUCTION | EXCEPTION_PRIV_INSTRUCTION | EXCEPTION_INT_DIVIDE_BY_ZERO) {
            return;
        }
        let state = CURRENT.try_with(Cell::get).unwrap_or(0);
        let place = Place::of(address);
        let feature = match (super::trampoline_feature(address), feature_of(state), place) {
            (Some(feature), ..) | (None, Some(feature), _) => feature.id(),
            (None, None, Place::Endcord(_)) => ENDCORD,
            _ => return,
        };
        let Some(path) = PATH.get() else { return };
        if BUSY.swap(true, Ordering::Acquire) {
            return;
        }
        let key = [address as u64, u64::from(code as u32), u64::from(state & !FAULTED)].into_iter().fold(0u64, |key, part| key.wrapping_mul(31) ^ part);
        if LAST.swap(key, Ordering::Relaxed) != key {
            let time = unix_seconds();
            // SAFETY: `BUSY` is held.
            let out = unsafe { &mut *NOTE.0.get() };
            let fingerprint = FINGERPRINT.get().map_or("", String::as_str);
            if let Some(length) = write_note(out, feature, code as u32, place, fingerprint, time, std::process::id()) {
                write_file(path, &out[..length]);
                NOTED_AT.store(time.max(1), Ordering::Relaxed);
            }
        }
        _ = CURRENT.try_with(|current| current.set(current.get() | FAULTED));
        BUSY.store(false, Ordering::Release);
    }

    fn write_file(path: &[u16], bytes: &[u8]) {
        // SAFETY: `path` ends in a nul, and the handle is closed before returning.
        unsafe {
            let file = CreateFileW(path.as_ptr(), GENERIC_WRITE, 0, std::ptr::null(), CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut());
            if file == INVALID_HANDLE_VALUE {
                return;
            }
            let mut written = 0;
            WriteFile(file, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut());
            CloseHandle(file);
        }
    }

    /// At a normal exit a noted fault was handled, so its note goes. Kept when this thread is the one that faulted or
    /// the fault was moments ago.
    pub fn clean_exit() {
        let noted = NOTED_AT.load(Ordering::Relaxed);
        let faulted = CURRENT.try_with(Cell::get).is_ok_and(|state| state & FAULTED != 0);
        if noted == 0 || faulted || unix_seconds().saturating_sub(noted) < FRESH_SECONDS {
            return;
        }
        if let Some(path) = PATH.get() {
            // SAFETY: `arm` set `path` with a trailing zero.
            unsafe { DeleteFileW(path.as_ptr()) };
        }
    }
}

#[cfg(target_os = "linux")]
mod handler {
    use std::cell::{Cell, UnsafeCell};
    use std::ffi::{c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use endcord_common::Paths;
    use endcord_common::guard::{ENDCORD, Tripped};

    use super::{CURRENT, DISCORD, FAULTED, Feature, OURS, Place, TRIPPED, feature_of, write_note};
    use crate::log::Log;

    static PATH: OnceLock<Vec<u8>> = OnceLock::new();
    static FINGERPRINT: OnceLock<String> = OnceLock::new();
    static PID: OnceLock<u32> = OnceLock::new();
    static ARMED: AtomicBool = AtomicBool::new(false);
    static BUSY: AtomicBool = AtomicBool::new(false);
    static NOTED_AT: AtomicU64 = AtomicU64::new(0);
    const FRESH_SECONDS: u64 = 10;

    struct Note(UnsafeCell<[u8; 512]>);
    // SAFETY: only used while `BUSY` is held.
    unsafe impl Sync for Note {}
    static NOTE: Note = Note(UnsafeCell::new([0; 512]));

    #[derive(Clone, Copy)]
    #[repr(C)]
    struct SigAction {
        sa_sigaction: usize,
        sa_mask: [u64; 16],
        sa_flags: c_int,
        sa_restorer: usize,
    }

    #[repr(C)]
    struct DlPhdrInfo {
        dlpi_addr: usize,
        dlpi_name: *const c_char,
        dlpi_phdr: *const ElfPhdr,
        dlpi_phnum: u16,
    }

    #[repr(C)]
    struct ElfPhdr {
        p_type: u32,
        p_flags: u32,
        p_offset: u64,
        p_vaddr: u64,
        p_paddr: u64,
        p_filesz: u64,
        p_memsz: u64,
        p_align: u64,
    }

    const PT_LOAD: u32 = 1;
    const SIGILL: c_int = 4;
    const SIGBUS: c_int = 7;
    const SIGFPE: c_int = 8;
    const SIGSEGV: c_int = 11;
    const SA_SIGINFO: c_int = 0x4;
    const SA_RESETHAND: c_int = 0x8000_0000u32 as c_int;
    const O_WRONLY: c_int = 1;
    const O_CREAT: c_int = 0o100;
    const O_TRUNC: c_int = 0o1000;

    unsafe extern "C" {
        fn sigaction(sig: c_int, act: *const SigAction, old: *mut SigAction) -> c_int;
        fn raise(sig: c_int) -> c_int;
        fn open(path: *const c_char, flags: c_int, ...) -> c_int;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
        fn unlink(path: *const c_char) -> c_int;
        fn time(tloc: *mut i64) -> i64;
        fn dl_iterate_phdr(cb: unsafe extern "C" fn(*mut c_void, usize, *mut c_void) -> c_int, data: *mut c_void) -> c_int;
    }

    fn unix_seconds() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
    }

    /// Folds the last run's crash into `guard.json`, keeps off what it lists for this build and arms the signal handler.
    pub fn start(paths: &Paths, fingerprint: &str, log: &Log) -> Vec<Tripped> {
        let (mut saved, crash) = endcord_common::guard::fold_crash(paths);
        if saved.forget_other_version(fingerprint, env!("CARGO_PKG_VERSION")) {
            _ = saved.save(paths);
            log.info("crash guard: this Endcord version retries what an older one turned off");
        }
        if let Some(crash) = crash {
            log.error(&format!(
                "crash guard: the last run crashed in {} at {} (signal {}, build {})",
                crash.feature, crash.address, crash.code, crash.fingerprint
            ));
        }
        let ours = saved.strikes(fingerprint, ENDCORD);
        if ours > 0 {
            log.warn(&format!("crash guard: Discord crashed in Endcord's own code {ours} time(s) on this build"));
        }
        let mut off = Vec::new();
        for id in saved.tripped(fingerprint) {
            let Some(feature) = Feature::from_id(&id) else { continue };
            TRIPPED.fetch_or(feature.bit(), Ordering::Relaxed);
            log.warn(&format!("crash guard: {id} stays off on this build after a crash, until the Endcord page turns it back on"));
            off.push(Tripped { id, name: feature.name().into() });
        }
        arm(paths, fingerprint);
        off
    }

    struct Probe {
        ours_ip: usize,
    }

    unsafe extern "C" fn record_modules(info: *mut c_void, _size: usize, data: *mut c_void) -> c_int {
        // SAFETY: `dl_iterate_phdr` passes a valid `DlPhdrInfo` and our `&Probe` pointer.
        let (info, probe) = unsafe { (&*(info as *const DlPhdrInfo), &*(data as *const Probe)) };
        let mut lo = usize::MAX;
        let mut hi = 0usize;
        for idx in 0..usize::from(info.dlpi_phnum) {
            // SAFETY: `idx < dlpi_phnum`, all program headers are contiguous in memory.
            let phdr = unsafe { &*info.dlpi_phdr.add(idx) };
            if phdr.p_type != PT_LOAD {
                continue;
            }
            let start = info.dlpi_addr.wrapping_add(phdr.p_vaddr as usize);
            let end = start.saturating_add(phdr.p_memsz as usize);
            lo = lo.min(start);
            hi = hi.max(end);
        }
        if lo >= hi {
            return 0;
        }
        let size = hi - lo;
        // Main executable has an empty `dlpi_name`
        // SAFETY: `dlpi_name` is a NUL-terminated string when non-null.
        if !info.dlpi_name.is_null() && unsafe { *info.dlpi_name } == 0 {
            DISCORD.set(lo, size);
        } else if (lo..hi).contains(&probe.ours_ip) {
            OURS.set(lo, size);
        }
        0
    }

    const SIGNALS: [c_int; 4] = [SIGSEGV, SIGBUS, SIGILL, SIGFPE];
    /// Lock-free per-thread scope table: `((tid as u64) << 8) | state`, so `on_signal` never touches dynamic TLS.
    static SCOPE_SLOTS: [std::sync::atomic::AtomicU64; 64] = [const { std::sync::atomic::AtomicU64::new(0) }; 64];
    /// Previous `sigaction` dispositions saved during [`arm`] so non-default handlers (e.g. Crashpad) are chained.
    struct SavedActions(UnsafeCell<[SigAction; 4]>);
    // SAFETY: written once in `arm()` before any signal handler runs, read-only inside `on_signal`.
    unsafe impl Sync for SavedActions {}
    static OLD_ACTIONS: SavedActions = SavedActions(UnsafeCell::new([SigAction { sa_sigaction: 0, sa_mask: [0; 16], sa_flags: 0, sa_restorer: 0 }; 4]));

    #[cfg(target_arch = "x86_64")]
    const SYS_GETTID: std::ffi::c_long = 186;
    #[cfg(target_arch = "aarch64")]
    const SYS_GETTID: std::ffi::c_long = 178;

    fn current_tid() -> u32 {
        unsafe extern "C" {
            fn syscall(num: std::ffi::c_long, ...) -> std::ffi::c_long;
        }
        // SAFETY: `SYS_GETTID` takes no arguments and is async-signal-safe.
        unsafe { syscall(SYS_GETTID) }.max(0) as u32
    }

    pub(super) fn scope_set(state: u8) {
        let tid = current_tid();
        if tid == 0 {
            return;
        }
        let tag = u64::from(tid) << 8;
        let encoded = if state == 0 { 0 } else { tag | u64::from(state) };
        let start = (tid as usize) % SCOPE_SLOTS.len();
        // First update an existing slot for this tid
        for offset in 0..SCOPE_SLOTS.len() {
            let slot = &SCOPE_SLOTS[(start + offset) % SCOPE_SLOTS.len()];
            let cur = slot.load(Ordering::Relaxed);
            if (cur >> 8) == u64::from(tid) {
                slot.store(encoded, Ordering::Relaxed);
                return;
            }
        }
        if encoded == 0 {
            return;
        }
        // Claim an empty slot
        for offset in 0..SCOPE_SLOTS.len() {
            let slot = &SCOPE_SLOTS[(start + offset) % SCOPE_SLOTS.len()];
            if slot.compare_exchange(0, encoded, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
                return;
            }
        }
    }

    fn scope_get() -> u8 {
        let tid = current_tid();
        if tid == 0 {
            return 0;
        }
        let start = (tid as usize) % SCOPE_SLOTS.len();
        for offset in 0..SCOPE_SLOTS.len() {
            let cur = SCOPE_SLOTS[(start + offset) % SCOPE_SLOTS.len()].load(Ordering::Relaxed);
            if (cur >> 8) == u64::from(tid) {
                return (cur & 0xff) as u8;
            }
        }
        0
    }

    fn arm(paths: &Paths, fingerprint: &str) {
        if ARMED.swap(true, Ordering::Relaxed) {
            return;
        }
        let mut probe = Probe { ours_ip: arm as *const () as usize };
        // SAFETY: `record_modules` only reads `DlPhdrInfo` and `probe` during the callback.
        unsafe { dl_iterate_phdr(record_modules, (&raw mut probe).cast()) };
        let mut bytes = paths.crash().as_os_str().as_bytes().to_vec();
        bytes.push(0);
        _ = PATH.set(bytes);
        _ = FINGERPRINT.set(fingerprint.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect());
        _ = PID.set(std::process::id());
        let act = SigAction { sa_sigaction: on_signal as *const () as usize, sa_mask: [0; 16], sa_flags: SA_SIGINFO | SA_RESETHAND, sa_restorer: 0 };
        for (idx, sig) in SIGNALS.into_iter().enumerate() {
            // SAFETY: `ARMED` guarantees single initialization before `on_signal` can run; `old` receives the previous handler.
            let old = unsafe { &mut (*OLD_ACTIONS.0.get())[idx] };
            // SAFETY: `on_signal` is async-signal-safe and `SA_RESETHAND` restores the default disposition before re-raising.
            unsafe { sigaction(sig, &act, old) };
        }
    }

    extern "C" fn on_signal(sig: c_int, _info: *mut c_void, uctx: *mut c_void) {
        #[cfg(target_arch = "x86_64")]
        let ip = if uctx.is_null() {
            0
        } else {
            // SAFETY: on Linux x86-64, `ucontext_t.uc_mcontext.gregs[REG_RIP]` sits at byte offset 168 (0xa8).
            unsafe { std::ptr::read_unaligned((uctx as *const u8).add(168) as *const usize) }
        };
        #[cfg(not(target_arch = "x86_64"))]
        let ip = {
            let _ = uctx;
            0usize
        };
        if !BUSY.swap(true, Ordering::Acquire) {
            let state = scope_get();
            let place = Place::of(ip);
            let feature = match (super::trampoline_feature(ip), feature_of(state), place) {
                (Some(feature), ..) | (None, Some(feature), _) => Some(feature.id()),
                (None, None, Place::Endcord(_)) => Some(ENDCORD),
                _ => None,
            };
            if let Some(feature) = feature
                && let Some(path) = PATH.get()
                && let Some(fp) = FINGERPRINT.get()
            {
                // SAFETY: `time(NULL)` is async-signal-safe on Linux.
                let now = unsafe { time(std::ptr::null_mut()) }.max(0) as u64;
                let pid = PID.get().copied().unwrap_or(0);
                // SAFETY: `BUSY` is held so no other thread touches `NOTE`.
                let buf = unsafe { &mut *NOTE.0.get() };
                if let Some(len) = write_note(buf, feature, sig as u32, place, fp, now, pid) {
                    write_file(path, &buf[..len]);
                    NOTED_AT.store(now.max(1), Ordering::Relaxed);
                }
            }
            scope_set(state | FAULTED);
            BUSY.store(false, Ordering::Release);
        }
        // Restore any previous non-default handler (e.g. Crashpad or Rust's stack-overflow handler) before re-raising.
        if let Some(idx) = SIGNALS.iter().position(|&s| s == sig) {
            // SAFETY: `OLD_ACTIONS` is immutable after `arm()`.
            let old = unsafe { &(*OLD_ACTIONS.0.get())[idx] };
            if old.sa_sigaction > 1 {
                // SAFETY: restoring the previously installed signal disposition is async-signal-safe.
                unsafe { sigaction(sig, old, std::ptr::null_mut()) };
            }
        }
        // SAFETY: disposition is now either default (via `SA_RESETHAND`) or the previous handler restored above.
        unsafe { raise(sig) };
    }

    fn write_file(path: &[u8], bytes: &[u8]) {
        // SAFETY: `path` is NUL-terminated; `open`, `write`, `close` are async-signal-safe.
        unsafe {
            let fd = open(path.as_ptr().cast(), O_WRONLY | O_CREAT | O_TRUNC, 0o600 as c_int);
            if fd < 0 {
                return;
            }
            let _ = write(fd, bytes.as_ptr().cast(), bytes.len());
            close(fd);
        }
    }

    pub fn clean_exit() {
        let noted = NOTED_AT.load(Ordering::Relaxed);
        let faulted = CURRENT.try_with(Cell::get).is_ok_and(|state| state & FAULTED != 0);
        if noted == 0 || faulted || unix_seconds().saturating_sub(noted) < FRESH_SECONDS {
            return;
        }
        if let Some(path) = PATH.get() {
            // SAFETY: `arm` set `path` with a trailing zero.
            unsafe { unlink(path.as_ptr().cast()) };
        }
    }
}

#[cfg(test)]
mod tests {
    use endcord_common::guard::{Crash, ENDCORD};

    use super::*;

    /// Entry points, the exit handler and exception handlers, which belong to no feature
    const OUTSIDE: [&str; 6] = ["endcord_init", "DllMain", "crash_probe", "visit", "constructor", "normal_exit"];

    /// The name a line defines as an `extern "…" fn`, not a function pointer type
    fn extern_fn(line: &str) -> Option<&str> {
        let line = line.trim_start();
        if line.starts_with("type ") || line.starts_with("//") {
            return None;
        }
        let (_, after) = line.split_once("extern \"")?;
        let (_, name) = after.split_once("\" fn ")?;
        name.split(['(', '<']).next()
    }

    fn sources() -> Vec<(String, String)> {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut folders = vec![folder.clone()];
        while let Some(dir) = folders.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() && path != folder.join("bin") {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") && path != folder.join("guard.rs") {
                    let name = path.strip_prefix(&folder).unwrap().display().to_string();
                    found.push((name, std::fs::read_to_string(path).unwrap()));
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn every_detour_and_callback_runs_in_a_feature() {
        let mut seen = Vec::new();
        for (file, source) in sources() {
            let lines: Vec<&str> = source.lines().collect();
            for (at, line) in lines.iter().enumerate() {
                let Some(name) = extern_fn(line) else { continue };
                seen.push(name.to_owned());
                if OUTSIDE.contains(&name) {
                    continue;
                }
                let mut body = lines[at..].iter().take_while(|line| **line != "}");
                assert!(body.any(|line| line.contains("guard::enter(Feature::")), "{file}: {name} runs outside any feature");
            }
        }
        for name in ["on_frame", "section_view_detour", "selected_detour", "on_button", "key_hook", "message_detour", "format_detour", "noticed"] {
            assert!(seen.iter().any(|seen| seen == name), "the scan finds {name}: {seen:?}");
        }
    }

    #[test]
    fn every_feature_has_code_in_its_scope() {
        let all: String = sources().into_iter().map(|(_, source)| source).collect();
        for feature in Feature::ALL {
            assert!(all.contains(&format!("guard::enter(Feature::{feature:?})")), "nothing runs as {feature:?}");
        }
    }

    #[test]
    fn ids_are_distinct_and_read_back() {
        for (index, feature) in Feature::ALL.into_iter().enumerate() {
            assert_eq!(feature as usize, index, "ALL is in declaration order");
            assert_eq!(Feature::from_id(feature.id()), Some(feature));
            assert!(feature.id().bytes().all(|b| b.is_ascii_lowercase() || b == b'-') && feature.id() != ENDCORD);
            assert!(feature.name().starts_with(|c: char| c.is_ascii_uppercase()) && !feature.name().ends_with('.'));
        }
        assert_eq!(Feature::from_id(ENDCORD), None);
    }

    #[test]
    fn scopes_nest_and_put_back_what_ran_before() {
        assert_eq!(running(), None);
        {
            let _outer = enter(Feature::SettingsRows);
            {
                let _inner = enter(Feature::SettingsPage);
                assert_eq!(running(), Some(Feature::SettingsPage));
            }
            assert_eq!(running(), Some(Feature::SettingsRows));
        }
        assert_eq!(running(), None);
        assert_eq!(feature_of(FAULTED | (Feature::Pets as u8 + 1)), Some(Feature::Pets), "a noted fault keeps the feature");
    }

    #[test]
    fn a_fault_in_a_trampoline_is_its_hooks() {
        let start = 0x7ff6_1234_0000;
        trampoline(start, Feature::Typing);
        assert_eq!(trampoline_feature(start), Some(Feature::Typing));
        assert_eq!(trampoline_feature(start + 40), Some(Feature::Typing), "inside the moved instructions");
        assert_eq!(trampoline_feature(start + TRAMPOLINE_SPAN), None);
        assert_eq!(trampoline_feature(start - 1), None);
    }

    #[test]
    fn discords_own_code_runs_as_no_feature() {
        let _scope = enter(Feature::Gateway);
        assert_eq!(discord(running), None);
        assert_eq!(running(), Some(Feature::Gateway), "the feature is back once Discord's function returns");
    }

    #[test]
    fn the_note_is_the_json_the_next_start_reads() {
        let mut out = [0u8; 512];
        let length = write_note(&mut out, "pictures", 0xc000_0005, Place::Discord(0x1a2b), "6745b2c1-04d1e000-00000000", 1_765_300_000, 4242).unwrap();
        let crash: Crash = serde_json::from_slice(&out[..length]).unwrap();
        assert_eq!(
            crash,
            Crash {
                feature: "pictures".into(),
                code: "0xc0000005".into(),
                address: "Discord.exe+0x1a2b".into(),
                fingerprint: "6745b2c1-04d1e000-00000000".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                time: 1_765_300_000,
                pid: 4242,
            }
        );
        assert_eq!(write_note(&mut [0u8; 32], "pictures", 0, Place::Elsewhere(0), "", 0, 0), None, "too long for the buffer");
        assert_eq!(Place::Endcord(0x10).to_string(), "endcord.dll+0x10");
        assert_eq!(Place::Elsewhere(0x7ff6_0000_0000).to_string(), "0x7ff600000000");
    }

    #[test]
    fn a_tripped_feature_lists_its_hook_as_turned_off() {
        let mut statuses = Vec::new();
        assert!(!held_back(Feature::Voice, "gateway.voice_state", &mut statuses));
        assert!(statuses.is_empty());
        TRIPPED.fetch_or(Feature::Voice.bit(), Ordering::Relaxed);
        assert!(held_back(Feature::Voice, "gateway.voice_state", &mut statuses));
        assert_eq!(statuses[0].problem.as_deref(), Some(TURNED_OFF));
        TRIPPED.fetch_and(!Feature::Voice.bit(), Ordering::Relaxed);
    }
}
