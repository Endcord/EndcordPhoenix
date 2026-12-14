//! Linux and macOS. The library is preloaded into Discord Phoenix (`LD_PRELOAD`, `DYLD_INSERT_LIBRARIES`) and its
//! constructor starts a thread that reads Discord's executable from disk, reports what the lookups find there, and runs
//! the plugins that need no hooks. Nothing is hooked and nothing in Discord's memory is written: the calling conventions
//! and offsets of these builds haven't been measured.

use std::ffi::{CStr, OsString, c_char, c_int, c_void};
use std::io::Write;
use std::panic::catch_unwind;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime};

use endcord_common::{DiscordBuild, LOADER_FILE, LocatorStatus, PRELOAD, Paths, REPORT_ONLY, Status};
use endcord_sigscan::{Image, Layout};

use crate::log::{Log, unix_millis};
use crate::running::{self, Chores};
use crate::{check, scan};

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
            _ = std::thread::Builder::new().name("endcord-start".into()).spawn(move || _ = catch_unwind(|| start(paths, boot)));
        }
    });
}

/// `starting.json`, removed at a normal exit: see `endcord_common::boot`
static STARTING: OnceLock<PathBuf> = OnceLock::new();

/// Runs at `exit()`, never after a crash, an abort or a kill, so the start didn't end early
extern "C" fn normal_exit() {
    _ = catch_unwind(|| {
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

fn start(paths: Paths, boot: endcord_common::boot::Start) {
    if running::loader().is_some() {
        return;
    }
    let log = running::open_log(&paths);
    _ = SOUND_FOLDER.set(paths.cache().join("sounds"));
    log.info(&format!("Endcord Phoenix {} in Discord on {} (pid {})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::process::id()));
    log.warn(NOT_MEASURED);

    let mut status = running::starting_status(SystemTime::now());
    status.state = REPORT_ONLY.into();
    let mut problems = vec![NOT_MEASURED.to_owned()];
    if let Err(problem) = report(&log, &mut status) {
        log.error(&problem);
        problems.push(problem);
    }
    let engine = running::spawn_engine(&paths, &log).map(|spawned| running::start_plugins(&paths, &log, spawned, boot, &mut status));
    if let Err(error) = &engine {
        let problem = format!("the plugin engine didn't start: {error}");
        log.error(&problem);
        problems.push(problem);
    }
    status.problem = Some(problems.join("; "));
    status.updated_at = unix_millis(SystemTime::now());
    _ = status.save(&paths);
    if let Ok(engine) = engine {
        _ = running::run(paths, log, engine, status, CHORES);
    }
}

/// Nothing to keep up: no window, no hooks
const CHORES: Chores = Chores { start: || {}, config: |_| {}, tick: || {} };

/// Runs the lookups `endcord-check` runs against Discord's executable on disk, into the status
fn report(log: &Log, status: &mut Status) -> Result<(), String> {
    let (path, bytes) = executable()?;
    let fingerprint = scan::file_fingerprint(&bytes);
    status.discord = DiscordBuild { path: path.display().to_string(), fingerprint };
    let image = Image::parse(&bytes, Layout::File).map_err(|error| format!("Discord's executable doesn't parse: {error}"))?;
    let started = Instant::now();
    let checks = check::run(&image);
    status.scan_ms = started.elapsed().as_millis() as u64;
    let found = checks.iter().filter(|check| check.ok()).count();
    log.info(&format!("{found} of {} lookups found something in {} ms", checks.len(), status.scan_ms));
    status.locators = checks
        .into_iter()
        .map(|check| match check.result {
            Ok(found) => LocatorStatus { name: check.name, found: Some(found), problem: None },
            Err(problem) => {
                log.warn(&format!("{}: {problem}", check.name));
                LocatorStatus { name: check.name, found: None, problem: Some(problem) }
            }
        })
        .collect();
    Ok(())
}

/// The main executable's path and its bytes on disk
#[cfg(not(target_vendor = "apple"))]
fn executable() -> Result<(PathBuf, Vec<u8>), String> {
    let link = PathBuf::from("/proc/self/exe");
    // Read through the link, which still works when the file was replaced after Discord started
    let bytes = std::fs::read(&link).map_err(|error| format!("Discord's executable couldn't be read: {error}"))?;
    Ok((std::fs::read_link(&link).unwrap_or(link), bytes))
}

/// The main executable's path and its bytes on disk
#[cfg(target_vendor = "apple")]
fn executable() -> Result<(PathBuf, Vec<u8>), String> {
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
    let bytes = std::fs::read(&path).map_err(|error| format!("Discord's executable couldn't be read: {error}"))?;
    Ok((path, bytes))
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

/// Desktop notification through `notify-send` on Linux
pub(crate) fn notify(title: &str, text: &str) {
    #[cfg(not(target_vendor = "apple"))]
    {
        let (title, text) = (title.to_owned(), text.to_owned());
        _ = std::thread::Builder::new().name("endcord-notify".into()).spawn(move || {
            _ = tool("notify-send").args(["--app-name=Endcord", "--", &title, &text]).status();
        });
    }
    #[cfg(target_vendor = "apple")]
    let _ = (title, text);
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

/// Allowed URL check shared with Windows: web and app links, never local files or script schemes
fn link_allowed(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let scheme = lower.split(':').next().unwrap_or_default();
    let app_link = lower.contains(':')
        && scheme.len() > 1
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        && !scheme.starts_with("ms-")
        && !["file", "javascript", "vbscript", "data", "shell", "search-ms", "search", "res", "about", "mk", "its", "mhtml", "hcp", "help", "jar"]
            .contains(&scheme);
    app_link && url.len() <= 2000 && !url.chars().any(char::is_control)
}

/// Opens a web or app link in the user's handler (`xdg-open` on Linux, `open` on macOS)
pub(crate) fn open_link(url: &str) -> bool {
    if !link_allowed(url) {
        return false;
    }
    let program = if cfg!(target_vendor = "apple") { "open" } else { "xdg-open" };
    tool(program).arg(url).spawn().is_ok()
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

    #[test]
    fn only_safe_links_pass() {
        assert!(link_allowed("https://discord.com/channels/@me"));
        assert!(link_allowed("http://example.com"));
        assert!(link_allowed("steam://rungameid/730"));
        assert!(!link_allowed("file:///etc/passwd"));
        assert!(!link_allowed("javascript:alert(1)"));
        assert!(!link_allowed("data:text/html,hi"));
        assert!(!link_allowed("https://example.com/\n"));
    }
}
