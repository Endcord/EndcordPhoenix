//! An "Endcord Settings" section in Discord's own user-settings sidebar, with the entries a normal client mod offers:
//! Endcord, Plugins, Themes, Updater.
//!
//! Off unless `ENDCORD_SIDEBAR_ENTRY` is set, so a normal start is unchanged. The addresses are fixed for the measured
//! Phoenix build, and every one is checked against the exception table or the instruction bytes before it is used, so a
//! different build is refused rather than patched blindly. None of this touches Discord's access checks.
//!
//! How it works:
//! - The sidebar reads its sections from a table of six groups (`0x13051fb0`), each 0x40 bytes: a heading at +0x08, and
//!   the group's id run at +0x30 (pointer) / +0x38 (length). The sidebar loops while its offset is below `0x180`.
//! - A seventh group is built in a fresh allocation near the image: the six real groups copied verbatim, then our own
//!   group with the heading "Endcord Settings" and a run of our entry ids. The loop bound is raised to `0x1C0`, and the
//!   two instructions that point at the table are repointed at the new one.
//! - The per-id filter (`0x810c6da`) is hooked to list our ids; the section lookup (`0x8300137`) is hooked to answer
//!   our ids with their labels; the section view (`0x2786fb`) is hooked so clicking an entry draws a safe placeholder
//!   until the real page content is built.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use endcord_common::HookStatus;
use endcord_hook::Hook;
use endcord_sigscan::Image;
use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS, FlushInstructionCache};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualAlloc,
    VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::log::Log;

/// Turns the sidebar section on
pub const ENTRY_VARIABLE: &str = "ENDCORD_SIDEBAR_ENTRY";
/// Turns the crash probe on: a vectored handler that logs where a fault happened, for debugging an experiment
pub const CRASH_VARIABLE: &str = "ENDCORD_CRASH_PROBE";

/// The heading of our group, as it reads in the sidebar
const HEADING: &str = "Endcord Settings";
/// The entries: a section id, the label it shows, and a per-id flag. The ids sit above every id Discord's own sidebar
/// uses (its run ids go up to 0x1d), so they can't collide with a real section. The flag is the one the sidebar reads to
/// pick the row's icon; each is copied from a real Discord section whose built-in icon fits (Phoenix is native, so
/// Endcord's own SVG icons can't be used directly — only Discord's icon set).
/// - Endcord  <- Developer (`</>`)      0x0007
/// - Plugins  <- Connected Apps         0x0177
/// - Themes   <- Appearance             0x01ae
/// - Updater  <- Registered Games       0x0137
const ENTRIES: [(u8, &str, u16); 4] =
    [(0x20, "Endcord", 0x0007), (0x21, "Plugins", 0x0177), (0x22, "Themes", 0x01ae), (0x23, "Updater", 0x0137)];

/// The per-id flag table the sidebar indexes by section id to pick a row's icon, and the one `lea` that loads it.
const FLAG_TABLE_RVA: usize = 0x1305_6a44;
const FLAG_LEA: (usize, usize) = (0x0028_2ae0, 7);
/// How many flag entries to carry into the relocated table (covers Discord's ids and ours, with room to spare)
const FLAG_COUNT: usize = 0x40;

// The sidebar's section-group table, and the two instructions that point at it.
const GROUP_TABLE_RVA: usize = 0x1305_1fb0;
const GROUP_STRIDE: usize = 0x40;
const GROUPS: usize = 6;
/// `cmp rsi,180h`: the loop runs while the group offset is below six groups. Raised to seven.
const LOOP_BOUND_RVA: usize = 0x0028_2809;
/// `lea rcx,[rip+disp]` and `lea rax,[rip+disp]`, each loading the table base. (rva, length) of each.
const TABLE_LEA: [(usize, usize); 2] = [(0x0028_281d, 7), (0x0028_28f1, 7)];

/// Where the section view reads the selected section id from its state argument
const SECTION_OFFSET: usize = 0x5d3;
/// The section drawn for our entries for now, until each has real content: Account, which is safe to draw.
const PLACEHOLDER_SECTION: u8 = 0x01;

/// Largest span that counts as inside the image
const IMAGE_LIMIT: usize = 0x4000_0000;
/// How far a near allocation may sit from the image, so a rip-relative displacement to it still fits in an i32
const REACH: usize = 0x7000_0000;

// The functions hooked, as (rva begin, rva end) measured on this build.
const SIDEBAR_FILTER: (u32, u32) = (0x0810_c6da, 0x0810_c732);
const SECTIONS_LOOKUP: (u32, u32) = (0x0830_0137, 0x0830_08ce);
const SECTION_VIEW: (u32, u32) = (0x0027_86fb, 0x0027_aacb);
/// The load path that runs when the selected section changes; it dispatches on the section id, so an id Discord doesn't
/// know crashes it. Hooked so our ids are dispatched as the placeholder.
const SECTION_LOAD: (u32, u32) = (0x0027_48c5, 0x0027_56a7);

/// A detour forwards these six argument words to the function it stands in for
type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static LOG: OnceLock<Arc<Log>> = OnceLock::new();
/// Set once the group is listed, so the per-id hooks only act then
static GROUP_ON: AtomicBool = AtomicBool::new(false);
/// The constant word a real section answer carries after its label; copied into our answers
static ANSWER_TAG: AtomicUsize = AtomicUsize::new(0);

static FILTER_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTIONS_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTION_VIEW_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTION_LOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

pub fn enabled() -> bool {
    std::env::var_os(ENTRY_VARIABLE).is_some() || std::env::var_os(CRASH_VARIABLE).is_some()
}

/// True when `id` is one of our entries
fn is_entry(id: u8) -> bool {
    ENTRIES.iter().any(|(entry, _, _)| *entry == id)
}

/// Installs everything the section needs. Each hook and patch is added to `hooks`/`statuses`; a failure of one is logged
/// and skipped, never fatal.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before Discord's main thread runs its code.
pub unsafe fn install(image: &Image<'_>, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    _ = LOG.set(log.clone());
    IMAGE_BASE.store(image.image_base as usize, Ordering::Relaxed);
    if std::env::var_os(CRASH_VARIABLE).is_some() {
        unsafe { AddVectoredExceptionHandler(1, Some(crash_probe)) };
    }
    if std::env::var_os(ENTRY_VARIABLE).is_none() {
        return;
    }

    // The per-id hooks go in first, so they are live before the sidebar is ever built.
    unsafe { hook(image, "sidebar.filter", SIDEBAR_FILTER, filter_detour, &FILTER_ORIGINAL, hooks, statuses) };
    unsafe { hook(image, "settings.sections", SECTIONS_LOOKUP, sections_detour, &SECTIONS_ORIGINAL, hooks, statuses) };
    unsafe { hook(image, "settings.section_view", SECTION_VIEW, section_view_detour, &SECTION_VIEW_ORIGINAL, hooks, statuses) };
    unsafe { hook(image, "settings.section_load", SECTION_LOAD, section_load_detour, &SECTION_LOAD_ORIGINAL, hooks, statuses) };

    let listed = unsafe { install_group(image, log) };
    GROUP_ON.store(listed, Ordering::Relaxed);
    if listed {
        unsafe { install_flags(image, log) };
    }
}

/// Relocates the per-id icon-flag table so our entry ids get a chosen icon. The real table is copied near the image with
/// our four flags appended at their ids, and the one instruction that loads it is repointed at the copy.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before the sidebar is built.
unsafe fn install_flags(image: &Image<'_>, log: &Log) {
    let base = image.image_base as usize;
    let (site, length) = FLAG_LEA;
    let site = base + site;
    let bytes = unsafe { std::slice::from_raw_parts(site as *const u8, 3) };
    if !(bytes[0] == 0x48 && bytes[1] == 0x8d && bytes[2] == 0x0d) {
        log.warn("settings: the flag-table reference is not the instruction measured, icons left as they are");
        return;
    }
    let Some(new_table) = (unsafe { alloc_near(base, FLAG_COUNT * 2) }) else {
        log.warn("settings: couldn't allocate the flag table near the image, icons left as they are");
        return;
    };
    unsafe {
        std::ptr::copy_nonoverlapping((base + FLAG_TABLE_RVA) as *const u8, new_table as *mut u8, FLAG_COUNT * 2);
        for (id, _, flag) in ENTRIES {
            std::ptr::write_unaligned((new_table + id as usize * 2) as *mut u16, flag);
        }
    }
    let next = site + length;
    let disp = (new_table as isize - next as isize) as i32;
    if unsafe { patch_code(site + 3, &disp.to_le_bytes()) }.is_err() {
        log.warn("settings: couldn't repoint the flag table, icons left as they are");
        return;
    }
    log.info(&format!("settings: entry icons set via a relocated flag table at {new_table:#x}"));
}

/// Hooks `name` at the measured `(begin, end)` with `detour`, keeping the original in `original`. The bounds are checked
/// against the exception table first.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init.
unsafe fn hook(
    image: &Image<'_>,
    name: &str,
    (begin, end): (u32, u32),
    detour: Call,
    original: &AtomicUsize,
    hooks: &mut Vec<Hook>,
    statuses: &mut Vec<HookStatus>,
) {
    let exact = image.function_containing(begin).is_some_and(|function| function.begin == begin && function.end == end);
    let Some(code) = image.read(begin, (end - begin) as usize) else { return };
    if !exact {
        log_warn(&format!("settings: {name} is not the function measured at {begin:#x}, not hooked"));
        statuses.push(HookStatus { name: name.into(), active: false, problem: Some("bounds differ from the measured build".into()) });
        return;
    }
    // SAFETY: the bounds were just checked against the exception table, so `code` is the whole function.
    match unsafe { Hook::install(code, detour as *const () as usize) } {
        Ok(installed) => {
            original.store(installed.original(), Ordering::SeqCst);
            log_info(&format!("settings: hooked {name} at {:#x}", installed.target()));
            statuses.push(HookStatus { name: name.into(), active: true, problem: None });
            hooks.push(installed);
        }
        Err(error) => {
            log_warn(&format!("settings: couldn't hook {name}: {error}"));
            statuses.push(HookStatus { name: name.into(), active: false, problem: Some(error.to_string()) });
        }
    }
}

/// The per-id filter: yes for our ids (so the sidebar lists them), Discord's own answer for every other id. The id
/// arrives as a pointer to its byte, the second argument.
unsafe extern "C-unwind" fn filter_detour(context: usize, byte: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    if GROUP_ON.load(Ordering::Relaxed) && byte != 0 && is_entry(unsafe { *(byte as *const u8) }) {
        return 1;
    }
    let original: Call = unsafe { std::mem::transmute(FILTER_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(context, byte, c, d, e, f) }
}

/// The section lookup: for our ids, write the label answer into the return slot; for others, Discord's answer, and keep
/// the constant tag a real answer carries so ours can copy it.
unsafe extern "C-unwind" fn sections_detour(out: usize, id: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    if GROUP_ON.load(Ordering::Relaxed) && is_entry((id & 0xff) as u8) {
        unsafe { write_answer(out, (id & 0xff) as u8) };
        return out;
    }
    let original: Call = unsafe { std::mem::transmute(SECTIONS_ORIGINAL.load(Ordering::Relaxed)) };
    let result = unsafe { original(out, id, c, d, e, f) };
    if out != 0 {
        let words: [usize; 5] = unsafe { std::ptr::read_unaligned(out as *const [usize; 5]) };
        ANSWER_TAG.store(words[3], Ordering::Relaxed);
    }
    result
}

/// Writes the label answer for our entry `id` into `out`: the five words a real answer has, with our label in place of
/// the label text.
///
/// # Safety
/// `out` must be the return slot Discord passed to the section lookup.
unsafe fn write_answer(out: usize, id: u8) {
    let label = ENTRIES.iter().find(|(entry, _, _)| *entry == id).map(|(_, label, _)| *label).unwrap_or("Endcord");
    let tag = ANSWER_TAG.load(Ordering::Relaxed);
    let words: [usize; 5] = [0x18, label.as_ptr() as usize, label.len(), tag, 0x18];
    unsafe { std::ptr::write_unaligned(out as *mut [usize; 5], words) };
}

/// The section view: for our ids, draw the placeholder section instead, then put our id back. Nothing else is changed.
unsafe extern "C-unwind" fn section_view_detour(out: usize, state: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    if GROUP_ON.load(Ordering::Relaxed) && state != 0 {
        let slot = (state + SECTION_OFFSET) as *mut u8;
        if is_entry(unsafe { *slot }) {
            let saved = unsafe { *slot };
            unsafe { *slot = PLACEHOLDER_SECTION };
            let original: Call = unsafe { std::mem::transmute(SECTION_VIEW_ORIGINAL.load(Ordering::Relaxed)) };
            let result = unsafe { original(out, state, c, d, e, f) };
            unsafe { *slot = saved };
            return result;
        }
    }
    let original: Call = unsafe { std::mem::transmute(SECTION_VIEW_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(out, state, c, d, e, f) }
}

/// The load path, which dispatches on the selected section id in its first argument's state. For our ids, dispatch the
/// placeholder instead, then put our id back so the sidebar keeps our entry highlighted.
unsafe extern "C-unwind" fn section_load_detour(state: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    if GROUP_ON.load(Ordering::Relaxed) && state != 0 {
        let slot = (state + SECTION_OFFSET) as *mut u8;
        if is_entry(unsafe { *slot }) {
            let saved = unsafe { *slot };
            unsafe { *slot = PLACEHOLDER_SECTION };
            let original: Call = unsafe { std::mem::transmute(SECTION_LOAD_ORIGINAL.load(Ordering::Relaxed)) };
            let result = unsafe { original(state, b, c, d, e, f) };
            unsafe { *slot = saved };
            return result;
        }
    }
    let original: Call = unsafe { std::mem::transmute(SECTION_LOAD_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(state, b, c, d, e, f) }
}

/// Builds the seventh group and points the sidebar at it. Returns whether the group is now listed.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before the sidebar is built.
unsafe fn install_group(image: &Image<'_>, log: &Log) -> bool {
    let base = image.image_base as usize;
    let table = base + GROUP_TABLE_RVA;

    // Confirm the three instructions are the ones measured, so a different build is refused rather than mis-patched.
    let loop_bound = base + LOOP_BOUND_RVA;
    if unsafe { std::slice::from_raw_parts(loop_bound as *const u8, 7) } != [0x48, 0x81, 0xfe, 0x80, 0x01, 0x00, 0x00] {
        log.warn("settings: the sidebar loop bound is not the instruction measured, group not added");
        return false;
    }
    let lea_ok = TABLE_LEA.iter().all(|&(rva, _)| {
        let bytes = unsafe { std::slice::from_raw_parts((base + rva) as *const u8, 3) };
        bytes[0] == 0x48 && bytes[1] == 0x8d && (bytes[2] == 0x0d || bytes[2] == 0x05)
    });
    if !lea_ok {
        log.warn("settings: the sidebar table references are not the instructions measured, group not added");
        return false;
    }

    // Pick a real group with a VISIBLE heading as the template (discriminant 0; discriminant 1 hides the heading), so
    // the new group's heading style and discriminant are valid and shown.
    let Some(template) = (0..GROUPS).find(|&group| {
        let entry = table + group * GROUP_STRIDE;
        let disc = unsafe { std::ptr::read_unaligned(entry as *const u32) };
        let ptr = unsafe { std::ptr::read_unaligned((entry + 0x08) as *const usize) };
        let len = unsafe { std::ptr::read_unaligned((entry + 0x10) as *const usize) };
        disc == 0 && (1..=64).contains(&len) && unsafe { readable(ptr, len) }
    }) else {
        log.warn("settings: no sidebar group has a visible heading to use as a template, group not added");
        return false;
    };

    // The id run and heading live for the life of the process.
    let run: &'static [u8] = Box::leak(ENTRIES.iter().map(|(id, _, _)| *id).collect::<Vec<u8>>().into_boxed_slice());
    let heading = HEADING;

    // A table of seven groups, near the image so the two rip-relative loads can still reach it.
    let Some(new_table) = (unsafe { alloc_near(base, (GROUPS + 1) * GROUP_STRIDE) }) else {
        log.warn("settings: couldn't allocate the new sidebar table near the image, group not added");
        return false;
    };
    unsafe {
        std::ptr::copy_nonoverlapping(table as *const u8, new_table as *mut u8, GROUPS * GROUP_STRIDE);
        let ours = new_table + GROUPS * GROUP_STRIDE;
        std::ptr::copy_nonoverlapping((table + template * GROUP_STRIDE) as *const u8, ours as *mut u8, GROUP_STRIDE);
        // A heading carries both the i18n key (+0x08) and the already-resolved display text (+0x18). The key won't
        // translate, so the display text at +0x18 is what shows; both are set to our heading.
        std::ptr::write_unaligned((ours + 0x08) as *mut usize, heading.as_ptr() as usize);
        std::ptr::write_unaligned((ours + 0x10) as *mut usize, heading.len());
        std::ptr::write_unaligned((ours + 0x18) as *mut usize, heading.as_ptr() as usize);
        std::ptr::write_unaligned((ours + 0x20) as *mut usize, heading.len());
        std::ptr::write_unaligned((ours + 0x28) as *mut usize, 0); // a fresh hash, so no stale translation is cached
        std::ptr::write_unaligned((ours + 0x30) as *mut usize, run.as_ptr() as usize);
        std::ptr::write_unaligned((ours + 0x38) as *mut usize, run.len());
    }

    // Raise the loop bound to seven groups, and repoint both table loads at the new table.
    if unsafe { patch_code(loop_bound + 3, &0x01c0u32.to_le_bytes()) }.is_err() {
        log.warn("settings: couldn't raise the sidebar loop bound, group not added");
        return false;
    }
    for &(rva, length) in &TABLE_LEA {
        let site = base + rva;
        let next = site + length;
        let disp = (new_table as isize - next as isize) as i32;
        if unsafe { patch_code(site + 3, &disp.to_le_bytes()) }.is_err() {
            log.warn("settings: couldn't repoint a sidebar table reference, group not added");
            return false;
        }
    }
    log.info(&format!("settings: Endcord Settings group added at {new_table:#x} ({} entries), template group {template}", ENTRIES.len()));
    true
}

/// Reserves and commits read-write memory within `REACH` of `base`, for the new table. Scans upward first, then down.
///
/// # Safety
/// Only allocates; writes nothing.
unsafe fn alloc_near(base: usize, size: usize) -> Option<usize> {
    const GRANULARITY: usize = 0x1_0000;
    let aligned = |at: usize| (at + GRANULARITY - 1) & !(GRANULARITY - 1);
    let high = base.saturating_add(REACH);
    let mut at = aligned(base);
    while at < high {
        let page = unsafe { VirtualAlloc(at as *const c_void, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        if !page.is_null() {
            return Some(page as usize);
        }
        at += GRANULARITY;
    }
    let low = base.saturating_sub(REACH).max(GRANULARITY);
    let mut at = aligned(base).saturating_sub(GRANULARITY);
    while at > low {
        let page = unsafe { VirtualAlloc(at as *const c_void, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        if !page.is_null() {
            return Some(page as usize);
        }
        at = at.saturating_sub(GRANULARITY);
    }
    None
}

/// Writes `bytes` over code at `at`, restoring the page's protection and flushing the instruction cache.
///
/// # Safety
/// `at` must be inside this process's executable image, and no thread may be running these bytes while they change.
unsafe fn patch_code(at: usize, bytes: &[u8]) -> Result<(), ()> {
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    if unsafe { VirtualProtect(at as *const c_void, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Err(());
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    unsafe {
        VirtualProtect(at as *const c_void, bytes.len(), old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, bytes.len());
    }
    if landed { Ok(()) } else { Err(()) }
}

/// Whether `length` bytes at `address` are committed and readable
///
/// # Safety
/// Only queries memory; reads nothing at `address`.
unsafe fn readable(address: usize, length: usize) -> bool {
    if address < 0x1_0000 || address > 0x7fff_ffff_ffff {
        return false;
    }
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { VirtualQuery(address as *const c_void, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return false;
    }
    let end = info.BaseAddress as usize + info.RegionSize;
    info.State == MEM_COMMIT && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && address.saturating_add(length) <= end
}

/// A vectored exception handler that logs where a fault happened. It never handles the exception; it only looks.
unsafe extern "system" fn crash_probe(pointers: *mut EXCEPTION_POINTERS) -> i32 {
    if let Some(log) = LOG.get()
        && let Some(pointers) = unsafe { pointers.as_ref() }
        && let Some(record) = unsafe { pointers.ExceptionRecord.as_ref() }
        && let Some(context) = unsafe { pointers.ContextRecord.as_ref() }
    {
        let base = IMAGE_BASE.load(Ordering::Relaxed) as u64;
        let inside = |address: u64| {
            if address >= base && address - base < IMAGE_LIMIT as u64 { format!("module+{:#x}", address - base) } else { "outside".to_owned() }
        };
        let return_address = unsafe { std::ptr::read_unaligned(context.Rsp as *const u64) };
        let access = if record.NumberParameters > 1 { record.ExceptionInformation[1] as u64 } else { 0 };
        log.error(&format!(
            "crash probe: exception {:#x} at {:#x} ({}), access {access:#x}, return {:#x} ({})",
            record.ExceptionCode as u32,
            context.Rip,
            inside(context.Rip),
            return_address,
            inside(return_address),
        ));
    }
    0
}

fn log_info(message: &str) {
    if let Some(log) = LOG.get() {
        log.info(message);
    }
}

fn log_warn(message: &str) {
    if let Some(log) = LOG.get() {
        log.warn(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_ids_are_distinct_and_above_discords_own() {
        // Every id in any of the six sidebar group runs on this build. Ours must avoid all of them.
        let runs = [
            0x01, 0x02, 0x03, 0x08, 0x19, 0x1a, 0x1b, 0x1c, 0x1d, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x13, 0x11, 0x09, 0x14, 0x12, 0x15, 0x16, 0x17, 0x10,
            0x18,
        ];
        for (index, (id, _, _)) in ENTRIES.iter().enumerate() {
            assert!(*id > 0x1d, "{id:#x} is within Discord's own section id range");
            assert!(!runs.contains(id), "{id:#x} is one a sidebar group already lists");
            assert!(ENTRIES[index + 1..].iter().all(|(other, _, _)| other != id), "{id:#x} is listed twice");
            assert!(is_entry(*id));
        }
        assert!(!is_entry(0x01));
    }
}
