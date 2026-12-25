//! Discord's main window, the biggest visible unowned top-level window of this process. Pets walk on it, and its thread
//! is the UI thread the key hook goes on.
//!
//! The window functions here all check the handle they get and fail on a stale one, so any HWND value is safe to pass.

use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
};

/// The window found last, kept while it is still a window
static FOUND: AtomicUsize = AtomicUsize::new(0);

/// Endcord's own window classes, never counted
const OURS: &[&str] = &["EndcordPet", "EndcordNotify"];

struct Search {
    process: u32,
    best: HWND,
    area: i64,
}

/// EnumWindows callback. `data` is the `Search` that `main_window` passes.
unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> i32 {
    // SAFETY: main_window lends its `Search` for the EnumWindows call, which calls back on the same thread before returning.
    let search = unsafe { &mut *(data as *mut Search) };
    let mut process = 0;
    // SAFETY: handle checks only. `process` is the one thing written.
    let skip = unsafe {
        GetWindowThreadProcessId(window, &mut process);
        process != search.process || IsWindowVisible(window) == 0 || !GetWindow(window, GW_OWNER).is_null()
    };
    if skip {
        return 1;
    }
    let mut class = [0u16; 64];
    // SAFETY: the buffer's own length is passed, and the count returned is less than that.
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) }.max(0) as usize;
    let class = String::from_utf16_lossy(&class[..length]);
    if OURS.contains(&class.as_str()) {
        return 1;
    }
    let mut rect = RECT::default();
    // SAFETY: writes only `rect`.
    if unsafe { GetWindowRect(window, &mut rect) } == 0 {
        return 1;
    }
    let area = i64::from(rect.right - rect.left) * i64::from(rect.bottom - rect.top);
    if area > search.area {
        search.best = window;
        search.area = area;
    }
    1
}

pub fn main_window() -> Option<HWND> {
    let kept = FOUND.load(Ordering::Relaxed) as HWND;
    // SAFETY: handle checks only, and a window found earlier may be gone by now, which they report.
    if !kept.is_null() && unsafe { IsWindow(kept) != 0 && IsWindowVisible(kept) != 0 } {
        return Some(kept);
    }
    let mut search = Search { process: std::process::id(), best: std::ptr::null_mut(), area: 0 };
    // SAFETY: `visit` takes `search` back from the LPARAM and uses it only until EnumWindows returns.
    unsafe { EnumWindows(Some(visit), &mut search as *mut Search as LPARAM) };
    // SAFETY: as for the first check.
    if search.best.is_null() && !kept.is_null() && unsafe { IsWindow(kept) } != 0 {
        // Hidden (in the tray) or minimised, but still Discord's
        return Some(kept);
    }
    (!search.best.is_null()).then(|| {
        FOUND.store(search.best as usize, Ordering::Relaxed);
        search.best
    })
}

pub fn ui_thread() -> Option<u32> {
    let window = main_window()?;
    // SAFETY: a null process pointer is allowed, and a window gone meanwhile returns 0.
    let thread = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
    (thread != 0).then_some(thread)
}

/// `ui.blockKey` holds per function key, index n for F(n+1)
static HELD_KEYS: [std::sync::atomic::AtomicU32; 12] = [const { std::sync::atomic::AtomicU32::new(0) }; 12];

/// `F1` … `F12` as an index
fn function_key(name: &str) -> Option<usize> {
    let number: usize = name.strip_prefix('F')?.parse().ok()?;
    (1..=12).contains(&number).then(|| number - 1)
}

/// Counted per call. False for anything but F1 to F12.
pub fn hold_key(name: &str, on: bool) -> bool {
    let Some(index) = function_key(name) else { return false };
    if on {
        HELD_KEYS[index].fetch_add(1, Ordering::Relaxed);
    } else {
        _ = HELD_KEYS[index].try_update(Ordering::Relaxed, Ordering::Relaxed, |count| count.checked_sub(1));
    }
    true
}

/// True for the press, repeats and release of a held key
pub fn key_held_back(message: &windows_sys::Win32::UI::WindowsAndMessaging::MSG) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F1;
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};
    if ![WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP].contains(&message.message) {
        return false;
    }
    let key = message.wParam as u16;
    (VK_F1..VK_F1 + 12).contains(&key) && HELD_KEYS[(key - VK_F1) as usize].load(Ordering::Relaxed) > 0
}

/// Discord's own title, saved while a plugin's title is up
static ORIGINAL_TITLE: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);
/// Put back if Discord changes it
static WANTED_TITLE: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);

fn window_title(window: HWND) -> Vec<u16> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer's own length is passed, and the count returned is less than that.
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) }.max(0) as usize;
    buffer[..length].to_vec()
}

/// Empty restores Discord's title. Runs on its own thread because the window's thread has to answer.
pub fn set_title(title: &str) {
    let wanted: Option<Vec<u16>> = (!title.is_empty()).then(|| title.encode_utf16().take(500).collect());
    *WANTED_TITLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = wanted;
    _ = std::thread::Builder::new().name("endcord-title".into()).spawn(keep_title);
}

/// The watch thread calls this too, in case Discord changes the title
pub fn keep_title() {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW;
    let Some(window) = main_window() else { return };
    let wanted = WANTED_TITLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    let mut original = ORIGINAL_TITLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let current = window_title(window);
    let target = match &wanted {
        Some(wanted) => {
            if original.is_none() {
                *original = Some(current.clone());
            }
            wanted.clone()
        }
        None => match original.take() {
            Some(original) => original,
            None => return,
        },
    };
    if current != target {
        let text: Vec<u16> = target.iter().copied().chain(Some(0)).collect();
        // SAFETY: `text` ends in a zero and outlives the call, which waits for the window's thread to copy it.
        unsafe { SetWindowTextW(window, text.as_ptr()) };
    }
}

/// Strip tracking query parameters (utm_*, fbclid, si, etc.) from opened links
static STRIP_TRACKING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_strip_tracking(on: bool) {
    STRIP_TRACKING.store(on, Ordering::Relaxed);
}

/// Opens a web or app link through the shell. Files, scripts and shell locations are refused.
pub fn open_link(url: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let cleaned = if STRIP_TRACKING.load(Ordering::Relaxed) { endcord_common::strip_url_tracking(url) } else { url.to_owned() };
    let url = cleaned.as_str();
    let lower = url.to_ascii_lowercase();
    let scheme = lower.split(':').next().unwrap_or_default();
    // App links are allowed because HopOn opens game launchers
    let app_link = lower.contains(':')
        && scheme.len() > 1
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
        && !scheme.starts_with("ms-")
        && !["file", "javascript", "vbscript", "data", "shell", "search-ms", "search", "res", "about", "mk", "its", "mhtml", "hcp", "help", "jar"]
            .contains(&scheme);
    if !app_link || url.len() > 2000 || url.chars().any(char::is_control) {
        return false;
    }
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (verb, target) = (wide("open"), wide(url));
    // SAFETY: both strings end in a zero and outlive the call. The other pointers are optional and null.
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    result as usize > 32
}
