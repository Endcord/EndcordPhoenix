//! The panel's own window: a WebView2 control hosted in a plain Win32 frame, so Endcord opens as an app instead of a
//! tab in whatever browser happens to be installed. The page is still the same loopback server; only the frame is native.
//!
//! A tray icon and a global Ctrl+Shift+E keep the window one keystroke away while Discord is in front. Closing the window
//! hides it; quitting from the tray ends the process (and the local server with it).

#![cfg(windows)]

use std::cell::RefCell;
use std::ffi::OsStr;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::mpsc;

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler};
use windows::Win32::Foundation::{E_FAIL, E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{PROCESS_PER_MONITOR_DPI_AWARE, SetProcessDpiAwareness};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, SetFocus};
use windows::Win32::UI::Shell::{NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const HOTKEY: i32 = 1;
const TRAY: u32 = WM_APP + 1;
/// Sent by a second `endcord` to the window that is already open, so it comes forward instead of a second panel starting.
const SHOW: u32 = WM_APP + 2;
const TRAY_ID: u32 = 1;
const MENU_OPEN: usize = 1;
const MENU_QUIT: usize = 2;
const CLASS: &str = "EndcordPanel";

/// What the window procedure needs; COM interfaces are not Send, so this lives on the UI thread only
struct State {
    controller: Option<ICoreWebView2Controller>,
    tray: bool,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

fn error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn find() -> Option<HWND> {
    let class = wide(OsStr::new(CLASS));
    let hwnd = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok()?;
    (!hwnd.0.is_null()).then_some(hwnd)
}

/// True when a panel window already exists in this or another `endcord` process.
pub fn exists() -> bool {
    find().is_some()
}

/// Brings the panel that is already open to the front. False when there is no window to show.
pub fn show_existing() -> bool {
    match find() {
        Some(hwnd) => {
            unsafe { _ = PostMessageW(Some(hwnd), SHOW, WPARAM(0), LPARAM(0)) };
            true
        }
        None => false,
    }
}

/// Opens the window and keeps it until the tray's Quit. Returns an error only if the window or WebView2 could not be
/// created, so the caller can fall back to the browser. With `hidden`, the window starts in the tray instead of on
/// screen, which is how the launcher brings the panel up alongside Discord.
pub fn run(url: &str, home: &Path, hidden: bool) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(error)?;
        SetProcessDpiAwareness(PROCESS_PER_MONITOR_DPI_AWARE).map_err(error)?;
    }

    let instance = unsafe { GetModuleHandleW(None) }.map_err(error)?;
    let class = w!("EndcordPanel");
    let class_name = wide(OsStr::new(CLASS));
    let title = wide(OsStr::new("Endcord"));
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    let window_class = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(window_proc),
        hInstance: HINSTANCE(instance.0),
        hCursor: cursor,
        hIcon: icon,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&window_class) };

    let width = 1220;
    let height = 840;
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            (screen_w - width).max(0) / 2,
            (screen_h - height).max(0) / 2,
            width,
            height,
            None,
            None,
            Some(HINSTANCE(instance.0)),
            None,
        )
    }
    .map_err(error)?;

    STATE.with(|state| {
        *state.borrow_mut() = Some(State { controller: None, tray: false });
    });

    let data = home.join("webview");
    if let Err(problem) = std::fs::create_dir_all(&data) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return Err(format!("couldn't create {}: {problem}", data.display()));
    }
    let data = wide(data.as_os_str());

    let environment = {
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), PCWSTR(data.as_ptr()), None::<&ICoreWebView2EnvironmentOptions>, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |code, environment| {
                code?;
                tx.send(environment.ok_or_else(|| windows::core::Error::from(E_POINTER))).map_err(|_| windows::core::Error::from(E_FAIL))?;
                Ok(())
            }),
        )
        .map_err(error)?;
        rx.recv().map_err(|_| "the WebView2 environment callback never ran".to_owned())?.map_err(error)?
    };

    let controller = {
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe { environment.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError) }),
            Box::new(move |code, controller| {
                code?;
                tx.send(controller.ok_or_else(|| windows::core::Error::from(E_POINTER))).map_err(|_| windows::core::Error::from(E_FAIL))?;
                Ok(())
            }),
        )
        .map_err(error)?;
        rx.recv().map_err(|_| "the WebView2 controller callback never ran".to_owned())?.map_err(error)?
    };

    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) }.map_err(error)?;
    unsafe {
        controller.SetBounds(RECT { left: 0, top: 0, right: client.right, bottom: client.bottom }).map_err(error)?;
        controller.SetIsVisible(true).map_err(error)?;
    }
    let webview = unsafe { controller.CoreWebView2() }.map_err(error)?;
    unsafe {
        if let Ok(settings) = webview.Settings() {
            _ = settings.SetAreDefaultContextMenusEnabled(false);
            _ = settings.SetAreDevToolsEnabled(false);
            _ = settings.SetIsStatusBarEnabled(false);
        }
        let target = wide(OsStr::new(url));
        webview.Navigate(PCWSTR(target.as_ptr())).map_err(error)?;
    }

    STATE.with(|state| {
        if let Some(state) = state.borrow_mut().as_mut() {
            state.controller = Some(controller);
        }
    });

    add_tray(hwnd, icon);
    // Ctrl+Shift+E brings the panel up from anywhere; if another app owns it, the window still works.
    unsafe { _ = RegisterHotKey(Some(hwnd), HOTKEY, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, 'E' as u32) };

    unsafe {
        if !hidden {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
    }

    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) }.0;
        if result == -1 {
            return Err("the window message loop failed".into());
        }
        if result == 0 {
            return Ok(());
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn add_tray(hwnd: HWND, icon: HICON) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip: Vec<u16> = "Endcord - click to open".encode_utf16().collect();
    let length = tip.len().min(data.szTip.len());
    data.szTip[..length].copy_from_slice(&tip[..length]);
    if unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
        STATE.with(|state| {
            if let Some(state) = state.borrow_mut().as_mut() {
                state.tray = true;
            }
        });
    }
}

fn remove_tray(hwnd: HWND, tray: bool) {
    if !tray {
        return;
    }
    let data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: TRAY_ID, ..Default::default() };
    unsafe { _ = Shell_NotifyIconW(NIM_DELETE, &data) };
}

fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open Endcord"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN, point.x, point.y, Some(0), hwnd, None);
        let _ = DestroyMenu(menu);
        match chosen.0 as usize {
            MENU_OPEN => show(hwnd),
            MENU_QUIT => {
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

extern "system" fn window_proc(hwnd: HWND, message: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    match message {
        WM_SIZE => {
            let mut client = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut client) }.is_ok() {
                STATE.with(|state| {
                    if let Some(controller) = state.borrow().as_ref().and_then(|state| state.controller.as_ref()) {
                        unsafe { _ = controller.SetBounds(RECT { left: 0, top: 0, right: client.right, bottom: client.bottom }) };
                    }
                });
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // Hiding rather than exiting keeps the plugins and the panel one keystroke away.
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            };
            LRESULT(0)
        }
        WM_HOTKEY => {
            if w_param.0 as i32 == HOTKEY {
                let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
                unsafe {
                    let _ = ShowWindow(hwnd, if visible { SW_HIDE } else { SW_SHOW });
                };
                if !visible {
                    unsafe {
                        let _ = SetForegroundWindow(hwnd);
                    };
                }
            }
            LRESULT(0)
        }
        SHOW => {
            show(hwnd);
            LRESULT(0)
        }
        TRAY => {
            match l_param.0 as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => show(hwnd),
                WM_RBUTTONUP => tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            STATE.with(|state| {
                if let Some(state) = state.borrow_mut().take() {
                    remove_tray(hwnd, state.tray);
                }
            });
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, w_param, l_param) },
    }
}
