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
