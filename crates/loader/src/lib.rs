//! The library the launcher injects into Discord Phoenix, which calls [`endcord_init`] before the main thread runs.
//! It hooks what it finds and starts the plugin engine. What a build moved is left out and named in `status.json`; if
//! nothing at all can be hooked, it stays out and Discord starts unmodified. Every entry point is wrapped so a failure
//! leaves Discord alone.
//! On Linux and macOS it is preloaded instead, and only reports and runs plugins: see `unix.rs`.

pub mod check;
pub mod gateway;
pub mod guard;
pub mod host;
pub mod log;
pub mod native_map;
mod net;
pub mod overrides;
pub mod plugins;
mod running;
pub mod scan;
pub mod settings_map;
pub mod shape;

// The gate is optional: `mod gate` only exists when its `src/gate` folder is present, which `build.rs` turns into
// `cfg(gate)`. Delete the folder and the loader builds and runs without the gate.
#[cfg(all(windows, gate))]
mod gate;

#[cfg(windows)]
pub mod actions;
#[cfg(windows)]
pub mod cached;
pub mod gif;
#[cfg(windows)]
mod native_page;
#[cfg(windows)]
mod notify;
#[cfg(windows)]
mod pets;
#[cfg(windows)]
pub mod serde_hooks;
#[cfg(windows)]
pub mod images;
#[cfg(windows)]
pub mod member_since;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod sound;
#[cfg(windows)]
pub mod typing;
#[cfg(windows)]
mod window;

#[cfg(windows)]
mod windows;

#[cfg(unix)]
mod unix;

#[cfg(windows)]
pub use windows::endcord_init;
