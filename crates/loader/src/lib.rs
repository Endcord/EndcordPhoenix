//! The library the launcher injects into Discord Phoenix, which calls [`endcord_init`] before the main thread runs.
//! It hooks what it finds and starts the plugin engine. What a build moved is left out and named in `status.json`; if
//! nothing at all can be hooked, it stays out and Discord starts unmodified. Every entry point is wrapped so a failure
//! leaves Discord alone.
//! On Linux it is preloaded, resolves and hooks the Linux sites, and runs plugins: see `unix.rs`. macOS builds are not
//! release targets.

mod api;
#[cfg(any(unix, windows))]
mod assets;
pub mod check;
pub mod gateway;
pub mod guard;
pub mod host;
pub mod log;
pub mod native_map;
mod net;
pub mod overrides;
#[cfg(any(windows, unix))]
#[cfg_attr(not(any(windows, all(target_os = "linux", target_arch = "x86_64"))), allow(dead_code))]
mod plugin_menu;
pub mod plugins;
mod running;
pub mod scan;
pub mod settings_map;
pub mod shape;

// The gate is optional: `mod gate` only exists when its `src/gate` folder is present, which `build.rs` turns into
// `cfg(gate)`. Delete the folder and the loader builds and runs without the gate.
#[cfg(all(windows, gate))]
#[rustfmt::skip]
mod gate;

#[cfg(any(windows, unix))]
pub mod actions;
#[cfg(any(windows, unix))]
pub mod cached;
pub mod gif;
#[cfg(any(windows, unix))]
pub mod images;
#[cfg(any(all(target_os = "linux", target_arch = "x86_64"), all(windows, target_arch = "x86_64")))]
mod local_messages;
#[cfg(any(windows, unix))]
pub mod member_since;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod message_history;
#[cfg(any(windows, unix))]
#[cfg_attr(not(windows), allow(dead_code))]
mod message_history_win;
#[cfg(any(all(target_os = "linux", target_arch = "x86_64"), all(windows, target_arch = "x86_64")))]
mod message_tint;
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
mod native_page;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod pets;
#[cfg(any(windows, unix))]
pub mod serde_hooks;
#[cfg(any(windows, unix))]
mod settings;
#[cfg(windows)]
mod sound;
#[cfg(any(windows, unix))]
pub mod telemetry;
#[cfg(any(windows, unix))]
pub mod typing;
#[cfg(windows)]
mod window;

#[cfg(windows)]
mod windows;

#[cfg(unix)]
mod unix;

#[cfg(windows)]
pub use windows::endcord_init;

#[cfg(windows)]
pub(crate) fn readable(address: usize, len: usize) -> bool {
    settings::readable(address, len)
}

#[cfg(unix)]
pub(crate) fn readable(address: usize, len: usize) -> bool {
    unix::readable(address, len)
}

/// Live code slice for hooking `begin..end`: on Windows `image` is mapped, on Unix `base` is the mapped ELF base.
///
/// # Safety
/// When `base` is `Some`, it must be the live main executable's mapped image base.
#[cfg(any(windows, unix))]
pub(crate) unsafe fn live_code<'a>(image: &'a endcord_sigscan::Image<'_>, base: Option<usize>, begin: u32, end: u32) -> Option<&'a [u8]> {
    let len = end.checked_sub(begin)? as usize;
    match base {
        None => image.read(begin, len),
        Some(base) => {
            let addr = base.checked_add(begin as usize)?;
            if !readable(addr, len) {
                return None;
            }
            // SAFETY: caller guarantees `base` is the live main executable, and `addr..addr+len` is mapped and readable.
            Some(unsafe { std::slice::from_raw_parts(addr as *const u8, len) })
        }
    }
}
