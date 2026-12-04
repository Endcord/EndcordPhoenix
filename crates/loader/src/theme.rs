//! Applies the active theme (`theme` in `config.json`) to Discord's own colours. Discord's four built-in themes are one
//! JSON text in read-only data that it parses on first use; before Discord's main thread runs, the colour strings in it
//! are rewritten in place (same length, so nothing moves). Every appearance in Discord's settings then shows the theme.
//! No theme selected: nothing is touched. Nothing here touches Discord's access checks.

use std::ffi::c_void;
use std::sync::Arc;

use endcord_common::theme_patch;
use endcord_common::{HookStatus, Paths, theme};
use windows_sys::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};

use crate::log::Log;
use crate::scan::LazyIndex;
use crate::theme_locate::{self, ThemeText};

const STATUS: &str = "theme.colors";

/// Writes the active theme into Discord's theme file. Logs and reports what it did; never fails Discord's start.
///
/// # Safety
/// `index.image()` must be Discord's live module, and this must run in init, before Discord's main thread runs.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, statuses: &mut Vec<HookStatus>) {
    let Some(entry) = theme::active(paths) else { return };
    let result = unsafe { apply(index, fingerprint, paths, &entry.theme) };
    match result {
        Ok((tokens, writes, skipped)) => {
            let mut line = format!("theme {:?}: {tokens} of Discord's colour tokens set, {writes} values written", entry.theme.name);
            if !skipped.is_empty() {
                line.push_str(&format!("; skipped {}", skipped.join("; ")));
            }
            log.info(&line);
            statuses.push(HookStatus { name: STATUS.into(), active: true, problem: (!skipped.is_empty()).then(|| format!("skipped: {}", skipped.join("; "))) });
        }
        Err(problem) => {
            log.warn(&format!("theme {:?} not applied: {problem}", entry.theme.name));
            statuses.push(HookStatus { name: STATUS.into(), active: false, problem: Some(problem) });
        }
    }
}

/// # Safety
/// As [`install`].
unsafe fn apply(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, theme: &theme::Theme) -> Result<(usize, usize, Vec<String>), String> {
    let image = index.image();
    let cache = paths.cache().join(format!("theme-{fingerprint}.json"));
    let cached =
        std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<ThemeText>(&bytes).ok()).filter(|text| theme_locate::read(image, *text).is_ok());
    let text = match cached {
        Some(text) => text,
        None => {
            let (xrefs, table) = index.get();
            let text = theme_locate::locate(image, xrefs, table)?;
            if let Ok(json) = serde_json::to_vec(&text) {
                _ = endcord_common::write_atomic(&cache, &json);
            }
            text
        }
    };
    let (bytes, file) = theme_locate::read(image, text)?;
    let plan = theme_patch::plan(bytes, &file, theme)?;
    // Check the result still reads as Discord's file before a byte of the real one changes: a theme file that doesn't
    // parse would stop Discord at start.
    let mut copy = bytes.to_vec();
    theme_patch::apply_to(&mut copy, &plan);
    let reread = std::str::from_utf8(&copy).map_err(|_| "the patched file isn't UTF-8".to_owned()).and_then(theme_patch::scan)?;
    if reread != file {
        return Err("the patched file doesn't have the same shape".into());
    }

    let start = bytes.as_ptr() as usize;
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    if unsafe { VirtualProtect(start as *const c_void, bytes.len(), PAGE_READWRITE, &mut old) } == 0 {
        return Err("Discord's theme file couldn't be made writable".into());
    }
    for (at, hex) in &plan.writes {
        unsafe { std::ptr::copy_nonoverlapping(hex.as_ptr(), (start + at) as *mut u8, hex.len()) };
    }
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    unsafe { VirtualProtect(start as *const c_void, bytes.len(), old, &mut ignored) };
    Ok((plan.tokens_set, plan.writes.len(), plan.skipped))
}
