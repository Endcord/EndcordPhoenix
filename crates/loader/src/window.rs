//! Discord's main window: the biggest visible top-level window of this process that no other window owns. Pets walk
//! over it, and its thread is Discord's UI thread, where the key hook goes.

use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetWindow, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
};

/// The window found last, kept while it is still a window
static FOUND: AtomicUsize = AtomicUsize::new(0);

/// Class names of Endcord's own windows, which never count
const OURS: &[&str] = &["EndcordPet", "EndcordNotify"];

struct Search {
    process: u32,
    best: HWND,
    area: i64,
}

unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> i32 {
    let search = unsafe { &mut *(data as *mut Search) };
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, &mut process) };
    if process != search.process || unsafe { IsWindowVisible(window) } == 0 || !unsafe { GetWindow(window, GW_OWNER) }.is_null() {
        return 1;
    }
    let mut class = [0u16; 64];
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) }.max(0) as usize;
    let class = String::from_utf16_lossy(&class[..length]);
    if OURS.contains(&class.as_str()) {
        return 1;
    }
    let mut rect: RECT = unsafe { std::mem::zeroed() };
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

/// Discord's main window, once it has one
pub fn main_window() -> Option<HWND> {
    let kept = FOUND.load(Ordering::Relaxed) as HWND;
    if !kept.is_null() && unsafe { IsWindow(kept) } != 0 && unsafe { IsWindowVisible(kept) } != 0 {
        return Some(kept);
    }
    let mut search = Search { process: unsafe { GetCurrentProcessId() }, best: std::ptr::null_mut(), area: 0 };
    unsafe { EnumWindows(Some(visit), &mut search as *mut Search as LPARAM) };
    if search.best.is_null() && !kept.is_null() && unsafe { IsWindow(kept) } != 0 {
        // Hidden (in the tray) or minimised, but still Discord's
        return Some(kept);
    }
    (!search.best.is_null()).then(|| {
        FOUND.store(search.best as usize, Ordering::Relaxed);
        search.best
    })
}

/// The thread that owns Discord's main window: its UI thread
pub fn ui_thread() -> Option<u32> {
    let window = main_window()?;
    let thread = unsafe { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
    (thread != 0).then_some(thread)
}

/// Function keys plugins hold back from Discord (`ui.blockKey`): bit n is F(n+1), one count per plugin holding it
static HELD_KEYS: [std::sync::atomic::AtomicU32; 12] = [const { std::sync::atomic::AtomicU32::new(0) }; 12];

/// `F1` … `F12` as an index
fn function_key(name: &str) -> Option<usize> {
    let number: usize = name.strip_prefix('F')?.parse().ok()?;
    (1..=12).contains(&number).then(|| number - 1)
}

/// Holds a function key back while `on`, counted per call; false for a key that isn't F1 … F12
pub fn hold_key(name: &str, on: bool) -> bool {
    let Some(index) = function_key(name) else { return false };
    if on {
        HELD_KEYS[index].fetch_add(1, Ordering::Relaxed);
    } else {
        _ = HELD_KEYS[index].try_update(Ordering::Relaxed, Ordering::Relaxed, |count| count.checked_sub(1));
    }
    true
}

/// Whether a key message is for a key held back: the press, its repeat and its release
pub fn key_held_back(message: &windows_sys::Win32::UI::WindowsAndMessaging::MSG) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_F1;
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP};
    if ![WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP].contains(&message.message) {
        return false;
    }
    let key = message.wParam as u16;
    (VK_F1..VK_F1 + 12).contains(&key) && HELD_KEYS[(key - VK_F1) as usize].load(Ordering::Relaxed) > 0
}

/// The title Discord gave its window, kept while a plugin's title is up
static ORIGINAL_TITLE: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);
/// The title a plugin asked for, put back if Discord changes it
static WANTED_TITLE: std::sync::Mutex<Option<Vec<u16>>> = std::sync::Mutex::new(None);

fn window_title(window: HWND) -> Vec<u16> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) }.max(0) as usize;
    buffer[..length].to_vec()
}

/// Sets Discord's window title; empty gives Discord's back. Runs on a thread of its own: the window's thread answers.
pub fn set_title(title: &str) {
    let wanted: Option<Vec<u16>> = (!title.is_empty()).then(|| title.encode_utf16().take(500).collect());
    *WANTED_TITLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = wanted;
    _ = std::thread::Builder::new().name("endcord-title".into()).spawn(keep_title);
}

/// Puts the wanted title up, or Discord's back; the watch thread calls it too, should Discord change it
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
        unsafe { SetWindowTextW(window, text.as_ptr()) };
    }
}

/// Opens an http(s) address in the default browser; anything else is refused
pub fn open_link(url: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let lower = url.to_ascii_lowercase();
    let scheme = lower.split(':').next().unwrap_or_default();
    // An app's own link (HopOn opens a game launcher's); never a file, a script or a shell location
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
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    result as usize > 32
}
