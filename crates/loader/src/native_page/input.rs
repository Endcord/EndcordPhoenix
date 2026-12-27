//! Keyboard, pointer, clipboard and redraw handling for the native settings surface.

use super::*;

/// Installs the message hook on Discord's UI thread once. It takes keys for the search box while that is in use, and
/// F8 for Hide Endcord. Any thread of the process may install it.
#[cfg(windows)]
pub(crate) fn install_key_hook_on(thread: u32) {
    if guard::tripped(Feature::Keys) {
        return;
    }
    // 1 while installing, so two callers can't both install
    if KEY_HOOK.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed).is_err() {
        return;
    }
    // SAFETY: `key_hook` has the hook procedure's signature and this DLL stays loaded, so a hook on a thread of this
    // process with no module handle stays valid.
    let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(key_hook), std::ptr::null_mut(), thread) };
    if hook.is_null() {
        KEY_HOOK.store(0, Ordering::Relaxed);
        stop_search(false);
        log_warn("settings page: no message hook on Discord's UI thread, so the search box and F8 take no keys");
        return;
    }
    KEY_HOOK.store(hook as usize, Ordering::Relaxed);
    log_info("settings page: the key hook is in (search box, F8)");
}

#[cfg(not(windows))]
pub(crate) fn install_key_hook_on(_thread: u32) {}

#[cfg(target_os = "linux")]
static WAYLAND_INPUT_ORIG: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "linux")]
static X11_INPUT_ORIG: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "linux")]
static PLATFORM_INPUT_DROP: AtomicUsize = AtomicUsize::new(0);
#[cfg(target_os = "linux")]
static PENDING_PASTE: Mutex<Option<String>> = Mutex::new(None);
#[cfg(target_os = "linux")]
static PASTE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Applies any clipboard text fetched off the UI thread while typing.
#[cfg(target_os = "linux")]
pub(super) fn drain_pending_paste() {
    let text = take(&PENDING_PASTE).and_then(|mut slot| slot.take());
    if let Some(text) = text
        && SEARCHING.load(Ordering::Relaxed)
    {
        type_text(&text, true);
    }
}

/// `WaylandWindow::handle_input(&self, input: PlatformInput)`: ends with `jmp drop_in_place<PlatformInput>` at +0x49.
#[cfg(target_os = "linux")]
const WAYLAND_INPUT_PAT: &str = "55 41 57 41 56 41 55 41 54 53 48 81 EC F8 01 00 00 \
    49 89 F6 49 BF FF FF FF FF FF FF FF 7F \
    4C 8B 2F 4D 39 7D 10 0F 83 ?? ?? ?? ?? \
    49 83 BD ?? ?? ?? ?? 00 74 19 4C 89 F7 48 81 C4 F8 01 00 00 5B 41 5C 41 5D 41 5E 41 5F 5D E9 ?? ?? ?? ??";
/// `X11Window::handle_input(&self, input: PlatformInput)`
#[cfg(target_os = "linux")]
const X11_INPUT_PAT: &str = "55 41 57 41 56 41 55 41 54 53 48 81 EC F8 01 00 00 \
    49 89 F6 4C 8B 2F 49 8B 45 10 48 B9 FF FF FF FF FF FF FF 7F \
    48 39 C8 0F 83 ?? ?? ?? ?? 48 8D 48 01 49 89 4D 10 49 8B 8D ?? ?? ?? ??";

/// Checks cached Wayland/X11 `handle_input` RVAs in place before falling back to a full `.text` scan.
#[cfg(target_os = "linux")]
pub(super) fn resolve_linux_input_rvas(image: &Image<'_>, cached_wl: Option<u32>, cached_x11: Option<u32>) -> (Option<u32>, Option<u32>) {
    use endcord_sigscan::Pattern;
    let (Ok(wl_pat), Ok(x11_pat)) = (Pattern::parse(WAYLAND_INPUT_PAT), Pattern::parse(X11_INPUT_PAT)) else {
        return (None, None);
    };
    let wl = cached_wl.filter(|&rva| image.read(rva, wl_pat.len()).is_some_and(|b| wl_pat.matches(b)));
    let x11 = cached_x11.filter(|&rva| image.read(rva, x11_pat.len()).is_some_and(|b| x11_pat.matches(b)));
    if wl.is_some() && x11.is_some() {
        return (wl, x11);
    }
    let found = image.find_code_all(&[wl_pat, x11_pat]);
    let wl = wl.or_else(|| (found[0].len() == 1).then(|| found[0][0]));
    let x11 = x11.or_else(|| (found[1].len() == 1).then(|| found[1][0]));
    (wl, x11)
}

/// Hooks GPUI's Wayland and X11 `handle_input` entry points so typing into the search box or a plugin setting,
/// and pressing F8 while Hide Endcord is on, work natively on Linux.
///
/// # Safety
/// `image` must be Discord's module at `base`, called in init before Discord's UI thread runs.
#[cfg(target_os = "linux")]
pub(super) unsafe fn install_linux_input_hooks(image: &Image<'_>, base: usize, wl_rva: Option<u32>, x11_rva: Option<u32>, log: &Log) {
    if guard::tripped(Feature::Keys) {
        log.warn("settings page: keyboard input hook held back by crash guard");
        return;
    }

    if let Some(rva) = wl_rva
        && let Some(jmp_bytes) = image.read(rva + 0x49, 5)
        && jmp_bytes[0] == 0xE9
    {
        let rel = i32::from_le_bytes([jmp_bytes[1], jmp_bytes[2], jmp_bytes[3], jmp_bytes[4]]);
        if let Some(drop_rva) = (rva + 0x49 + 5).checked_add_signed(rel) {
            PLATFORM_INPUT_DROP.store(base + drop_rva as usize, Ordering::SeqCst);
        }
    }

    let mut wl_ok = false;
    if let Some(rva) = wl_rva
        && let Some(func) = image.function_containing(rva)
    {
        let len = (func.end - func.begin) as usize;
        // SAFETY: `base + func.begin` is the live `WaylandWindow::handle_input` function, `len` bytes long, before UI starts.
        let bytes = unsafe { std::slice::from_raw_parts((base + func.begin as usize) as *const u8, len) };
        // SAFETY: `bytes` is one whole live function, no thread runs it during init, and `wayland_input_detour` matches its ABI.
        if let Ok(hook) = unsafe { endcord_hook::Hook::install(bytes, wayland_input_detour as *const () as usize) } {
            WAYLAND_INPUT_ORIG.store(hook.original(), Ordering::SeqCst);
            guard::trampoline(hook.original(), Feature::Keys);
            std::mem::forget(hook);
            wl_ok = true;
        }
    }
    let mut x11_ok = false;
    if let Some(rva) = x11_rva
        && let Some(func) = image.function_containing(rva)
    {
        let len = (func.end - func.begin) as usize;
        // SAFETY: `base + func.begin` is the live `X11Window::handle_input` function, `len` bytes long, before UI starts.
        let bytes = unsafe { std::slice::from_raw_parts((base + func.begin as usize) as *const u8, len) };
        // SAFETY: `bytes` is one whole live function, no thread runs it during init, and `x11_input_detour` matches its ABI.
        if let Ok(hook) = unsafe { endcord_hook::Hook::install(bytes, x11_input_detour as *const () as usize) } {
            X11_INPUT_ORIG.store(hook.original(), Ordering::SeqCst);
            guard::trampoline(hook.original(), Feature::Keys);
            std::mem::forget(hook);
            x11_ok = true;
        }
    }
    if wl_ok || x11_ok {
        log.info(&format!("settings page: keyboard input hook installed (wayland={wl_ok}, x11={x11_ok})"));
    } else {
        log.warn("settings page: neither Wayland nor X11 handle_input matched; keyboard input disabled");
    }
}

#[cfg(target_os = "linux")]
unsafe extern "C" fn wayland_input_detour(window: *mut u8, input: *mut u8) {
    let _scope = guard::enter(Feature::Keys);
    // SAFETY: forwarded from GPUI's `WaylandWindow::handle_input`.
    unsafe { linux_handle_input(window, input, WAYLAND_INPUT_ORIG.load(Ordering::Acquire)) };
}

#[cfg(target_os = "linux")]
unsafe extern "C" fn x11_input_detour(window: *mut u8, input: *mut u8) {
    let _scope = guard::enter(Feature::Keys);
    // SAFETY: forwarded from GPUI's `X11Window::handle_input`.
    unsafe { linux_handle_input(window, input, X11_INPUT_ORIG.load(Ordering::Acquire)) };
}

/// Reads a Rust `String` (`{ cap, ptr, len }`) from GPUI's `Keystroke`, returning `None` if absent (`Option<String>::None`
/// niche `cap > isize::MAX`), empty, out of bounds, or unreadable.
#[cfg(target_os = "linux")]
unsafe fn read_gpui_string(addr: usize) -> Option<String> {
    if !crate::settings::readable(addr, 24) {
        return None;
    }
    // SAFETY: 24 bytes at `addr` were just checked readable.
    let (cap, ptr, len) = unsafe {
        (
            std::ptr::read_unaligned(addr as *const usize),
            std::ptr::read_unaligned((addr + 8) as *const usize),
            std::ptr::read_unaligned((addr + 16) as *const usize),
        )
    };
    if cap > isize::MAX as usize || len == 0 || len > 64 || len > cap || ptr == 0 || !crate::settings::readable(ptr, len) {
        return None;
    }
    // SAFETY: `ptr..ptr + len` was just checked readable.
    let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

#[cfg(target_os = "linux")]
unsafe fn linux_handle_input(window: *mut u8, input: *mut u8, orig: usize) {
    type HandleInput = unsafe extern "C" fn(*mut u8, *mut u8);
    type DropInput = unsafe extern "C" fn(*mut u8);

    drain_pending_paste();
    let mut consume = false;
    let mut is_mouse_up = false;
    if !input.is_null() && crate::settings::readable(input as usize, 0x40) {
        // SAFETY: `input` is a live `gpui::PlatformInput` (0x48 bytes), readable check passed.
        let tag = unsafe { std::ptr::read_unaligned(input as *const u32) };
        is_mouse_up = tag == 11;
        // `PlatformInput::MouseDown` has discriminant 10 (0xa): end typing/search without consuming the click.
        if tag == 10 && SEARCHING.load(Ordering::Relaxed) {
            _ = std::panic::catch_unwind(|| type_key(Key::Done));
        }
        // `PlatformInput::KeyDown` has discriminant 7; `Keystroke` sits at +0x08..+0x40.
        if tag == 7 {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                crate::settings::keep_visibility();
                let base = input as usize;
                // SAFETY: `base..base + 0x40` was checked readable above.
                let (control, alt, shift, platform) = unsafe {
                    (
                        std::ptr::read_unaligned((base + 0x38) as *const u8) != 0,
                        std::ptr::read_unaligned((base + 0x39) as *const u8) != 0,
                        std::ptr::read_unaligned((base + 0x3a) as *const u8) != 0,
                        std::ptr::read_unaligned((base + 0x3b) as *const u8) != 0,
                    )
                };
                // SAFETY: `read_gpui_string` validates every pointer before reading.
                let key = unsafe { read_gpui_string(base + 0x08) }.unwrap_or_default();
                if SEARCHING.load(Ordering::Relaxed) {
                    if alt || platform {
                        return false;
                    }
                    match key.as_str() {
                        "escape" => type_key(Key::Cancel),
                        "enter" if shift && !control => type_key(Key::LineBreak),
                        "enter" | "tab" => type_key(Key::Done),
                        "backspace" if control => type_key(Key::DeleteWord),
                        "backspace" => type_key(Key::Backspace),
                        "v" | "V" if control => paste(),
                        _ if control => {}
                        _ => {
                            // SAFETY: `read_gpui_string` validates every pointer before reading.
                            if let Some(text) = unsafe { read_gpui_string(base + 0x20) } {
                                let clean: String = text.chars().filter(|c| !c.is_control()).collect();
                                if !clean.is_empty() {
                                    type_text(&clean, false);
                                }
                            }
                        }
                    }
                    return true;
                }
                if crate::host::key_held(&key) {
                    return true;
                }
                if key == "escape" && !control && !alt && !shift && !platform && dismiss_open_overlays() {
                    return true;
                }
                if key == "f8" && !control && !alt && !shift && !platform && crate::settings::hide_endcord_on() {
                    crate::settings::toggle_hidden();
                    return true;
                }
                false
            }));
            match result {
                Ok(took) => consume = took,
                Err(_) => SEARCHING.store(false, Ordering::Relaxed),
            }
        }
    }
    if consume {
        let drop_fn = PLATFORM_INPUT_DROP.load(Ordering::Relaxed);
        if drop_fn != 0 {
            // SAFETY: `drop_fn` is `drop_in_place<PlatformInput>`, and we own `input` by not calling `orig`.
            unsafe {
                let drop_input: DropInput = std::mem::transmute(drop_fn);
                drop_input(input);
            }
            return;
        }
    }
    let clicks_before = if is_mouse_up { CONTROL_CLICKS.load(Ordering::Relaxed) } else { 0 };
    if orig != 0 {
        // SAFETY: `orig` is the trampoline for the hooked `handle_input`.
        unsafe {
            let original: HandleInput = std::mem::transmute(orig);
            original(window, input);
        }
    }
    // Any MouseUp in the Discord window that wasn't handled by an Endcord control or inside-overlay surface closes the
    // open dropdown or plugin modal (works even in the black margins outside the settings column).
    if is_mouse_up && CONTROL_CLICKS.load(Ordering::Relaxed) == clicks_before {
        _ = std::panic::catch_unwind(dismiss_open_overlays);
    }
}

/// Sees every message Discord's UI thread takes from its queue. While the search box takes keys they go to it instead
/// of Discord, and any mouse click ends that (a click on the box starts it again). Otherwise a bare F8 toggles
/// Endcord's group while Hide Endcord is on, unseen by Discord.
#[cfg(windows)]
unsafe extern "system" fn key_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let _scope = guard::enter(Feature::Keys);
    if code >= 0 && wparam == PM_REMOVE as WPARAM && lparam != 0 {
        // SAFETY: for WH_GETMESSAGE, `lparam` is the MSG being taken from the queue, ours to change until we return.
        let message = unsafe { &mut *(lparam as *mut MSG) };
        let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::settings::keep_visibility();
            if (DROPPING.load(Ordering::Relaxed) || SWALLOW_UP.load(Ordering::Relaxed)) && take_drop(message) {
                return;
            }
            if SEARCHING.load(Ordering::Relaxed) {
                take_message(message);
            } else if is_f8(message) && crate::settings::hide_endcord_on() {
                message.message = windows_sys::Win32::UI::WindowsAndMessaging::WM_NULL;
                crate::settings::toggle_hidden();
            } else if crate::window::key_held_back(message) {
                message.message = windows_sys::Win32::UI::WindowsAndMessaging::WM_NULL;
            }
        }));
        if handled.is_err() {
            // A bug while taking a key: keys and clicks go back to Discord rather than into nothing
            SEARCHING.store(false, Ordering::Relaxed);
            DROPPING.store(false, Ordering::Relaxed);
            SWALLOW_UP.store(false, Ordering::Relaxed);
        }
    }
    // SAFETY: passes on the arguments this hook was called with, after our borrow of the MSG has ended.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// While the eyedropper is out, a left click in Discord takes the colour under the mouse (unseen by Discord), and Escape
/// or a right click puts it away. Returns whether the message was the eyedropper's.
#[cfg(windows)]
fn take_drop(message: &mut MSG) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    use windows_sys::Win32::UI::WindowsAndMessaging::{WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_NULL, WM_RBUTTONDOWN};

    match message.message {
        WM_LBUTTONUP if SWALLOW_UP.swap(false, Ordering::Relaxed) => {
            message.message = WM_NULL;
            true
        }
        // The held-back click was let go outside Discord, so its button-up never came: this click is a new one
        WM_LBUTTONDOWN if !DROPPING.load(Ordering::Relaxed) => {
            SWALLOW_UP.store(false, Ordering::Relaxed);
            false
        }
        WM_LBUTTONDOWN if DROPPING.swap(false, Ordering::Relaxed) => {
            message.message = WM_NULL;
            SWALLOW_UP.store(true, Ordering::Relaxed);
            let taken = screen_pixel(message.pt.x, message.pt.y);
            if taken.is_none() {
                log_warn("settings page: the eyedropper couldn't read the screen there");
            }
            finish_drop(taken);
            true
        }
        WM_KEYDOWN if message.wParam as u16 == VK_ESCAPE && DROPPING.swap(false, Ordering::Relaxed) => {
            message.message = WM_NULL;
            finish_drop(None);
            true
        }
        WM_RBUTTONDOWN if DROPPING.swap(false, Ordering::Relaxed) => {
            message.message = WM_NULL;
            finish_drop(None);
            true
        }
        _ => false,
    }
}

/// The colour of the screen's pixel at `x, y` (screen coordinates, as a message's point has them), as `0xRRGGBB`
#[cfg(windows)]
fn screen_pixel(x: i32, y: i32) -> Option<u32> {
    use windows_sys::Win32::Graphics::Gdi::{CLR_INVALID, GetDC, GetPixel, ReleaseDC};

    // SAFETY: the screen's DC is checked, read one pixel from and released on the same thread.
    let color = unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let color = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        color
    };
    // A COLORREF is 0x00BBGGRR
    (color != CLR_INVALID).then_some(((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff))
}

/// Puts the taken colour, if any, into the open picker's setting and redraws
#[cfg(windows)]
fn finish_drop(taken: Option<u32>) {
    let Some(paths) = PATHS.get() else { return };
    if let Some(mut view) = take(&VIEW) {
        match taken {
            Some(rgb) => {
                if let Err(error) = page::dropped(paths, &mut view, rgb) {
                    log_warn(&format!("settings page: the eyedropper's colour wasn't kept: {error}"));
                }
            }
            None => page::stop_dropping(&mut view),
        }
    }
    invalidate();
    redraw_outside_a_frame();
}

/// F8 pressed with no Ctrl, Alt, Shift or Windows key held
#[cfg(windows)]
fn is_f8(message: &MSG) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_CONTROL, VK_F8, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
    message.message == WM_KEYDOWN
        && message.wParam as u16 == VK_F8
        // Held down, the key repeats: only the first press counts
        && (message.lParam >> 30) & 1 == 0
        && [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().all(|&key| key_up(key))
}

/// Whether `key` is up, as of the message this thread is handling
#[cfg(windows)]
fn key_up(key: u16) -> bool {
    // SAFETY: GetKeyState takes any key code and only reads this thread's input state.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(key)) >= 0 }
}

/// A message the search box uses becomes `WM_NULL`, so Discord sees nothing
#[cfg(windows)]
fn take_message(message: &mut MSG) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_BACK, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RETURN, VK_RMENU, VK_RSHIFT, VK_RWIN,
        VK_SHIFT, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{TranslateMessage, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_NULL, WM_RBUTTONDOWN};

    match message.message {
        WM_KEYDOWN => {
            let key = message.wParam as u16;
            let held = |key: u16| !key_up(key);
            // Modifiers pass through so Discord's modifier state stays right. With Alt (AltGr too) the character still
            // arrives as WM_CHAR.
            if [VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN, VK_CAPITAL].contains(&key)
                || held(VK_MENU)
            {
                return;
            }
            let control = held(VK_CONTROL);
            let typed = match key {
                VK_ESCAPE => Some(Key::Cancel),
                VK_RETURN if held(VK_SHIFT) && !control => Some(Key::LineBreak),
                VK_RETURN | VK_TAB => Some(Key::Done),
                VK_BACK if control => Some(Key::DeleteWord),
                VK_BACK => Some(Key::Backspace),
                // Ctrl+V
                0x56 if control => {
                    paste();
                    None
                }
                _ if control => None,
                _ => {
                    // The character this key makes arrives as WM_CHAR, which comes here too
                    // SAFETY: `message` is the live MSG the hook was handed.
                    unsafe { TranslateMessage(message) };
                    None
                }
            };
            message.message = WM_NULL;
            if let Some(typed) = typed {
                type_key(typed);
            }
        }
        WM_CHAR => {
            let unit = message.wParam as u32;
            message.message = WM_NULL;
            match unit {
                0xd800..=0xdbff => HIGH_SURROGATE.store(unit, Ordering::Relaxed),
                0xdc00..=0xdfff => {
                    let high = HIGH_SURROGATE.swap(0, Ordering::Relaxed);
                    if high != 0
                        && let Some(c) = char::from_u32(0x10000 + ((high - 0xd800) << 10) + (unit - 0xdc00))
                    {
                        type_key(Key::Char(c));
                    }
                }
                _ => {
                    if let Some(c) = char::from_u32(unit) {
                        type_key(Key::Char(c));
                    }
                }
            }
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => type_key(Key::Done),
        _ => {}
    }
}

/// Ctrl+V: multiline fields take all lines; ordinary fields and searches take the first.
/// On Linux, reading the clipboard runs off the UI thread so Discord's own clipboard selection never deadlocks.
#[cfg(windows)]
pub(super) fn paste() {
    let text = clipboard_text();
    type_text(&text, true);
}

#[cfg(target_os = "linux")]
pub(super) fn paste() {
    if PASTE_IN_FLIGHT.swap(true, Ordering::AcqRel) {
        return;
    }
    if std::thread::Builder::new()
        .name("endcord-paste".into())
        .spawn(|| {
            let text = clipboard_text();
            if !text.is_empty()
                && let Some(mut slot) = take(&PENDING_PASTE)
            {
                *slot = Some(text);
            }
            PASTE_IN_FLIGHT.store(false, Ordering::Release);
        })
        .is_err()
    {
        PASTE_IN_FLIGHT.store(false, Ordering::Release);
    }
}

/// The clipboard's text, at most what a setting holds
#[cfg(windows)]
pub(super) fn clipboard_text() -> String {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    // SAFETY: the clipboard's handle stays valid while it is open, and its text is read only while locked, never past
    // GlobalSize whether or not it ends in a terminator.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return String::new();
        }
        let mut text = String::new();
        let data = GetClipboardData(u32::from(CF_UNICODETEXT));
        if !data.is_null() {
            let units = GlobalLock(data) as *const u16;
            if !units.is_null() {
                // Never past the clipboard's memory, even without a terminator, and up to what a setting holds (a picture
                // link is longer than the search box's 64 characters)
                let most = (GlobalSize(data) / 2).min(page::MAX_DRAFT + 1);
                let mut length = 0;
                while length < most && *units.add(length) != 0 {
                    length += 1;
                }
                text = String::from_utf16_lossy(std::slice::from_raw_parts(units, length));
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        text
    }
}

/// The clipboard's text on Unix via wl-paste, xclip, xsel or pbpaste
#[cfg(unix)]
pub(super) fn clipboard_text() -> String {
    let candidates: &[(&str, &[&str])] = if cfg!(target_vendor = "apple") {
        &[("pbpaste", &[])]
    } else {
        &[("wl-paste", &["--no-newline"]), ("xclip", &["-o", "-selection", "clipboard"]), ("xsel", &["-ob"])]
    };
    for &(program, args) in candidates {
        let mut command = std::process::Command::new(program);
        if let Some(env) = crate::unix::environment() {
            command.env_clear().envs(env.iter().cloned());
        }
        if let Ok(output) = command.args(args).output()
            && output.status.success()
        {
            return String::from_utf8_lossy(&output.stdout).chars().take(page::MAX_DRAFT + 1).collect();
        }
    }
    String::new()
}

/// Several characters at once (a paste): typed in one go, drawn once
#[cfg(any(windows, target_os = "linux"))]
fn type_text(text: &str, pasted: bool) {
    let Some(paths) = PATHS.get() else { return };
    let changed = {
        let Some(mut view) = take(&VIEW) else { return };
        let changed = if pasted {
            page::paste_text(paths, &mut view, text)
        } else {
            let mut changed = false;
            for c in text.chars() {
                changed |= page::type_key(paths, &mut view, Key::Char(c));
            }
            changed
        };
        SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
        changed
    };
    if changed {
        invalidate();
        redraw_outside_a_frame();
    }
}

/// Sends a key to the search box or the setting being typed into, and redraws if it changed anything
#[cfg(any(windows, target_os = "linux"))]
fn type_key(key: Key) {
    let Some(paths) = PATHS.get() else { return };
    let changed = {
        let Some(mut view) = take(&VIEW) else { return };
        let changed = page::type_key(paths, &mut view, key);
        SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
        changed
    };
    if !changed {
        return;
    }
    invalidate();
    redraw_outside_a_frame();
}

/// Asks for a redraw from outside Discord's handlers (a key taken from the queue), only when the App's `RefCell` flag
/// just before it reads 0 and [`APP_CELL_SEEN`] confirmed that layout. Otherwise the key shows at Discord's next draw.
#[cfg(any(windows, target_os = "linux"))]
pub(super) fn redraw_outside_a_frame() {
    static SAID: AtomicBool = AtomicBool::new(false);
    let app = APP.load(Ordering::Relaxed);
    let Some(builders) = BUILDERS.get() else { return };
    if app == 0 || !APP_CELL_SEEN.load(Ordering::Relaxed) || !ENTITY_SEEN.load(Ordering::Relaxed) {
        if !SAID.swap(true, Ordering::Relaxed) {
            log_warn("settings page: the App's cell wasn't confirmed while drawing, so typed keys show on Discord's next redraw");
        }
        return;
    }
    // SAFETY: only the key hook gets here, on Discord's UI thread. The flag is read after readable() on its bytes, and
    // 0 there means nothing holds the App, so lending it to app_notify aliases nothing.
    unsafe {
        if crate::settings::readable(app.wrapping_sub(8), 8) && std::ptr::read_unaligned((app - 8) as *const isize) == 0 {
            (builders.app_notify)(app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed));
        }
    }
}
