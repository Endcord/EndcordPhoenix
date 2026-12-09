//! Plugins' notifications (`ctx.ui.toast`) as Windows notifications. An icon with Discord's own picture goes into the
//! notification area while notifications show, and each one is a balloon from it, which Windows 10 and 11 show as a
//! notification in the corner and keep in the notification centre. The icon goes again a while after the last one.
//! Everything runs on a thread of its own with a hidden window, so no plugin waits on Windows.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    ExtractIconW, NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, HICON, HWND_MESSAGE, IDI_APPLICATION, LoadIconW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW,
    TranslateMessage, WNDCLASSW,
};

/// How long the icon stays after the last notification
const KEEP_ICON: Duration = Duration::from_secs(20);

static QUEUE: OnceLock<Mutex<Sender<(String, String)>>> = OnceLock::new();

/// Shows `text` under `title` as a Windows notification; never waits
pub fn show(title: &str, text: &str) {
    let queue = QUEUE.get_or_init(|| {
        let (sender, receiver) = channel();
        _ = std::thread::Builder::new().name("endcord-notify".into()).spawn(move || run(receiver));
        Mutex::new(sender)
    });
    if let Ok(queue) = queue.lock() {
        _ = queue.send((title.to_owned(), text.to_owned()));
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Copies `text` into a fixed field, cut to fit with its terminating zero
fn fill(field: &mut [u16], text: &str) {
    let units: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
    field[..units.len()].copy_from_slice(&units);
    field[units.len()] = 0;
}

/// Discord's own icon, or Windows' plain application icon
fn icon() -> HICON {
    let exe = std::env::current_exe().ok().map(|path| wide(&path.display().to_string()));
    if let Some(exe) = exe {
        let icon = unsafe { ExtractIconW(GetModuleHandleW(std::ptr::null()), exe.as_ptr(), 0) };
        if icon as usize > 1 {
            return icon;
        }
    }
    unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) }
}

fn window() -> Option<HWND> {
    let class = wide("EndcordNotify");
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let mut definition: WNDCLASSW = unsafe { std::mem::zeroed() };
    definition.lpfnWndProc = Some(DefWindowProcW);
    definition.hInstance = instance;
    definition.lpszClassName = class.as_ptr();
    unsafe { RegisterClassW(&definition) };
    let title = wide("Endcord Phoenix");
    // A message-only window: the tray icon works with it, and it gets none of the system's broadcasts, which this thread
    // only reads now and then
    let window = unsafe { CreateWindowExW(0, class.as_ptr(), title.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, std::ptr::null_mut(), instance, std::ptr::null()) };
    (!window.is_null()).then_some(window)
}

fn run(queue: Receiver<(String, String)>) {
    let Some(window) = window() else { return };
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data.hIcon = icon();
    fill(&mut data.szTip, "Endcord Phoenix");
    let mut shown_at: Option<Instant> = None;
    loop {
        let mut message: MSG = unsafe { std::mem::zeroed() };
        while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        match queue.recv_timeout(Duration::from_millis(500)) {
            Ok((title, text)) => {
                data.uFlags = NIF_ICON | NIF_TIP | NIF_INFO;
                data.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
                fill(&mut data.szInfoTitle, &title);
                fill(&mut data.szInfo, &text);
                let verb = if shown_at.is_some() { NIM_MODIFY } else { NIM_ADD };
                if unsafe { Shell_NotifyIconW(verb, &data) } != 0 || unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0 {
                    shown_at = Some(Instant::now());
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if shown_at.is_some_and(|at| at.elapsed() > KEEP_ICON) {
                    unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
                    shown_at = None;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if shown_at.is_some() {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    }
}
