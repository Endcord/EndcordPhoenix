//! Endcord's pages drawn inside Discord's own settings view (experimental, `ENDCORD_NATIVE_PAGE=1`).
//!
//! Until [`prepare`] has found and checked every Discord function it draws with, nothing here acts: [`open`] answers
//! false so a click opens the control panel instead, and [`draw`] answers None so Discord draws its own view.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use endcord_common::Paths;
use endcord_sigscan::Image;

use crate::log::Log;

/// A detour's forwarded call, as `settings.rs` hands it over
pub type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

/// Set once every builder is found and checked
static READY: AtomicBool = AtomicBool::new(false);
/// The open entry plus one; 0 when none is open
static OPEN: AtomicUsize = AtomicUsize::new(0);

/// Finds what drawing needs. Returns why not when something is missing.
///
/// # Safety
/// `image` must be Discord's live module, in init.
pub unsafe fn prepare(_image: &Image<'_>, _fingerprint: &str, _paths: &Paths, _log: &Arc<Log>) -> Result<(), String> {
    READY.store(false, Ordering::Relaxed);
    Err("the native page isn't built for this Discord build yet".into())
}

/// Opens entry `index` inside Discord. False when the native page isn't ready, so the caller opens the panel.
pub fn open(index: usize) -> bool {
    if !READY.load(Ordering::Relaxed) {
        return false;
    }
    OPEN.store(index + 1, Ordering::Relaxed);
    true
}

/// Closes our page; a real section was chosen
pub fn close() {
    OPEN.store(0, Ordering::Relaxed);
}

/// Draws our page into the section view's output while one is open. None: Discord draws its own.
///
/// # Safety
/// The arguments must be the section view's own.
pub unsafe fn draw(_original: Call, _out: usize, _state: usize, _c: usize, _d: usize, _e: usize, _f: usize) -> Option<usize> {
    if !READY.load(Ordering::Relaxed) || OPEN.load(Ordering::Relaxed) == 0 {
        return None;
    }
    None
}
