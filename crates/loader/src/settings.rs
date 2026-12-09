//! An "Endcord Settings" section in Discord's own user-settings sidebar with Endcord's tabs: Endcord, Plugins and
//! Updater.
//!
//! On by default; `ENDCORD_SIDEBAR=0` leaves the sidebar untouched. Nothing here touches Discord's access checks.
//!
//! Where things are comes from [`crate::settings_map`], which maps a build by the shape of its code and caches the
//! answer per build; every address is checked again (exception-table bounds, instruction bytes) before it is written,
//! so a build that changed shape is left alone rather than patched blindly.
//!
//! How it works:
//! - **The rows.** The sidebar reads its sections from a table of groups, each 0x40 bytes with a heading and a run of
//!   section ids. A copy of the table with one more group (heading "Endcord Settings", our ids, where the config's
//!   `settings_location` says: above Billing unless moved) is placed near the image; the walk's loop bound is raised by
//!   one group and its table loads are repointed at the copy. Moving the group later rewrites the copy in place. The per-id
//!   filter is hooked to list our ids, and the label lookup answers them with our labels. Each row's icon is copied from
//!   a real section's (Developer, Connected Apps, Registered Games) through a relocated icon-flag table.
//! - **The click.** A click stores the row's id as the selected section and calls the load path. The load path is
//!   hooked: for our ids it puts the section that was showing back *before* Discord loads anything, so no code ever
//!   sees an id Discord doesn't know, and then opens our page. The page is drawn inside Discord by
//!   [`crate::native_page`]; on a build it doesn't know (or with `ENDCORD_NATIVE_PAGE=0`) a click opens Endcord's
//!   folder in Explorer instead, where `config.json` and the settings files are.
//! - **Safety net.** The section view is hooked too: should our id ever reach it, it draws the section that was showing.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use endcord_common::{Config, HookStatus, Paths, SettingsLocation};
use endcord_hook::Hook;
use endcord_sigscan::Image;
use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS, FlushInstructionCache};
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualAlloc,
    VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::log::Log;
use crate::scan::LazyIndex;
use crate::settings_map::{self, GROUP_STRIDE, SettingsMap};

/// `0` leaves Discord's sidebar as it is
pub const SIDEBAR_VARIABLE: &str = "ENDCORD_SIDEBAR";
/// `0` leaves the pages out of Discord: a click opens Endcord's folder instead
pub const NATIVE_VARIABLE: &str = "ENDCORD_NATIVE_PAGE";
/// Turns the crash probe on: a vectored handler that logs where a fault happened, for debugging
pub const CRASH_VARIABLE: &str = "ENDCORD_CRASH_PROBE";

/// The heading of our group, as it reads in the sidebar
const HEADING: &str = "Endcord Settings";

/// One sidebar row: its label, the title in the page's header bar, the real section whose icon it borrows, and the page
/// it shows (`common::page::build`).
pub struct Entry {
    pub label: &'static str,
    pub title: &'static str,
    /// A Discord section id whose icon fits. Phoenix is native, so only Discord's own icon set can be shown.
    pub icon_from: u8,
    /// The icon itself, by its number in Discord's icon set: used when the set numbers icons as measured (see
    /// [`ICONS_AS_MEASURED`]), else `icon_from`'s icon is borrowed
    pub icon: u16,
    pub page: &'static str,
}

pub const ENTRIES: [Entry; 4] = [
    // Developer `</>`
    Entry { label: "Endcord", title: "Endcord", icon_from: 0x10, icon: 0x0007, page: "overview" },
    // Connected Apps; PuzzlePiece
    Entry { label: "Plugins", title: "Plugins", icon_from: 0x12, icon: 0x01fa, page: "plugins" },
    // Developer's icon where the set isn't numbered as measured; Pencil
    Entry { label: "Custom Profile", title: "Custom Profile", icon_from: 0x10, icon: 0x01e5, page: "profile" },
    // Registered Games; Download
    Entry { label: "Updater", title: "Updater", icon_from: 0x13, icon: 0x00a6, page: "updates" },
];

/// Sections whose icons were measured with their numbers in Discord's icon set (the set is the icon names in
/// alphabetical order: AngleBrackets is 7, Link 0x177, Keyboard 0x170). When the build's flags still say so, the set is
/// numbered as measured and our own icons can be used.
const ICONS_AS_MEASURED: [(usize, u16); 3] = [(0x10, 0x0007), (0x12, 0x0177), (0x0e, 0x0170)];

/// Our ids start here unless Discord already uses ids this high; then they start just above Discord's highest
const PREFERRED_FIRST_ID: u8 = 0x20;
/// The icon-flag table copy covers ids below this
const FLAG_COUNT: usize = 0x40;

/// Largest span that counts as inside the image
const IMAGE_LIMIT: usize = 0x4000_0000;
/// How far a near allocation may sit from the image, so a rip-relative displacement to it still fits in an i32
const REACH: usize = 0x7000_0000;
/// A click opens the folder at most this often, in milliseconds
const OPEN_DEBOUNCE: u64 = 800;

/// A detour forwards these six argument words to the function it stands in for
type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);
static LOG: OnceLock<Arc<Log>> = OnceLock::new();
static PATHS: OnceLock<Paths> = OnceLock::new();
/// Set once the group is listed, so the per-id hooks only act then
static GROUP_ON: AtomicBool = AtomicBool::new(false);
/// Our first entry id; the entries are consecutive from here
static FIRST_ID: AtomicU8 = AtomicU8::new(PREFERRED_FIRST_ID);
/// Where the selected section byte sits in the settings state
static SECTION_OFFSET: AtomicUsize = AtomicUsize::new(0);
/// The last real section seen selected: what a click on our row puts back. Account until one is seen.
static LAST_REAL: AtomicU8 = AtomicU8::new(0x01);
/// The constant word a real label answer carries after its label; copied into ours
static ANSWER_TAG: AtomicUsize = AtomicUsize::new(0);
/// Unix milliseconds of the last folder open, for the debounce
static LAST_OPEN: AtomicU64 = AtomicU64::new(0);
/// When the sidebar group was switched on. Discord restores a selected section of ours at start-up, and that load must not
/// open a window: only a click after this window does.
static STARTED_AT: AtomicU64 = AtomicU64::new(0);
const STARTUP_QUIET_MS: u64 = 45_000;

static FILTER_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTIONS_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTION_VIEW_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTION_LOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Discord's group table, our copy with one more group, how many groups Discord's has, and our group's 0x40 bytes: what
/// moving the group needs
static GROUPS: OnceLock<GroupTables> = OnceLock::new();

struct GroupTables {
    original: usize,
    copy: usize,
    count: usize,
    ours: [u8; GROUP_STRIDE as usize],
    /// The sidebar loop's bound (an instruction's immediate): `count + 1` groups while ours shows, `count` while hidden
    bound_at: usize,
}

/// Hide Endcord (F8) has taken the group out of the sidebar
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// Whether CustomProfile is on, kept current by the watch thread and the settings page: its row shows only then
static PROFILE_ON: AtomicBool = AtomicBool::new(false);
/// Whether the Hide Endcord plugin is on, kept current by the watch thread
static HIDE_ENDCORD: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    std::env::var_os(SIDEBAR_VARIABLE).is_none_or(|value| value != "0") || std::env::var_os(CRASH_VARIABLE).is_some()
}

fn native_requested() -> bool {
    std::env::var_os(NATIVE_VARIABLE).is_none_or(|value| value != "0")
}

/// The entry `id` stands for, when it is one of ours
fn entry_index(id: u8) -> Option<usize> {
    let first = FIRST_ID.load(Ordering::Relaxed);
    id.checked_sub(first).map(usize::from).filter(|index| *index < ENTRIES.len())
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

/// Installs everything the section needs. Each hook and patch is added to `hooks`/`statuses`; a failure of one is logged
/// and skipped, never fatal.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before Discord's main thread runs its code.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    let image = index.image();
    _ = LOG.set(log.clone());
    _ = PATHS.set(paths.clone());
    IMAGE_BASE.store(image.image_base as usize, Ordering::Relaxed);
    if std::env::var_os(CRASH_VARIABLE).is_some() || Config::load(paths).crash_probe {
        unsafe { AddVectoredExceptionHandler(1, Some(crash_probe)) };
        log.info("settings: the crash probe is on");
    }
    if std::env::var_os(SIDEBAR_VARIABLE).is_some_and(|value| value == "0") {
        return;
    }

    let map = match map_for(index, fingerprint, paths, log) {
        Ok(map) => map,
        Err(problem) => {
            log.warn(&format!("settings: the sidebar section is off on this build: {problem}"));
            statuses.push(HookStatus { name: "settings.sidebar".into(), active: false, problem: Some(problem) });
            return;
        }
    };
    let first = PREFERRED_FIRST_ID.max(map.max_section_id.saturating_add(1));
    if first as usize + ENTRIES.len() > FLAG_COUNT {
        statuses.push(HookStatus {
            name: "settings.sidebar".into(),
            active: false,
            problem: Some(format!("Discord's section ids reach {:#x}", map.max_section_id)),
        });
        return;
    }
    FIRST_ID.store(first, Ordering::Relaxed);
    SECTION_OFFSET.store(map.section_offset as usize, Ordering::Relaxed);

    // The per-id hooks go in first, so they are live before the sidebar is ever built. The group is only listed if
    // all four are in: a row whose click isn't caught would select an id Discord doesn't know.
    let mut all = true;
    all &= unsafe { hook(image, "settings.filter", map.filter, filter_detour, &FILTER_ORIGINAL, hooks, statuses) };
    all &= unsafe { hook(image, "settings.sections", map.sections, sections_detour, &SECTIONS_ORIGINAL, hooks, statuses) };
    all &= unsafe { hook(image, "settings.section_view", map.section_view, section_view_detour, &SECTION_VIEW_ORIGINAL, hooks, statuses) };
    all &= unsafe { hook(image, "settings.section_load", map.section_load, section_load_detour, &SECTION_LOAD_ORIGINAL, hooks, statuses) };
    if !all {
        log.warn("settings: a sidebar hook is missing, so the Endcord rows are not added");
        statuses.push(HookStatus { name: "settings.sidebar".into(), active: false, problem: Some("a hook it needs didn't install".into()) });
        return;
    }

    PROFILE_ON.store(Config::load(paths).enabled(endcord_common::page::PROFILE_PLUGIN), Ordering::Relaxed);
    let listed = unsafe { install_group(image, &map, Config::load(paths).settings_location, log) };
    STARTED_AT.store(now_millis(), Ordering::Relaxed);
    GROUP_ON.store(listed, Ordering::Relaxed);
    statuses.push(HookStatus {
        name: "settings.sidebar".into(),
        active: listed,
        problem: (!listed).then(|| "the group table couldn't be extended; see the log".into()),
    });
    if !listed {
        return;
    }
    unsafe { install_flags(image, &map, log) };

    if native_requested() {
        let ready = unsafe { crate::native_page::prepare(image, fingerprint, &map, first, paths, log) };
        if let Err(problem) = &ready {
            log.warn(&format!("settings: the in-Discord page is off, the rows open Endcord's folder: {problem}"));
        }
        statuses.push(HookStatus { name: "settings.native_page".into(), active: ready.is_ok(), problem: ready.err() });
    }
}

/// The build's settings map: from the cache when it is there and still checks out, else derived and cached
fn map_for(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Log) -> Result<SettingsMap, String> {
    let image = index.image();
    let cache = paths.cache().join(format!("settings-{fingerprint}.json"));
    if let Some(map) = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<SettingsMap>(&bytes).ok())
        && map.version == settings_map::MAP_VERSION
        && unsafe { map_still_fits(image, &map) }
    {
        return Ok(map);
    }
    let started = std::time::Instant::now();
    let (xrefs, table) = index.get();
    let map = settings_map::derive(image, xrefs, table)?;
    log.info(&format!(
        "settings: mapped the sidebar in {} ms (load {:#x}, section byte +{:#x})",
        started.elapsed().as_millis(),
        map.section_load.0,
        map.section_offset
    ));
    if let Ok(json) = serde_json::to_vec_pretty(&map) {
        _ = endcord_common::write_atomic(&cache, &json);
    }
    Ok(map)
}

/// The instruction checks `install_group` makes anyway, run on a cached map before it is trusted
///
/// # Safety
/// `image` must be Discord's live module.
unsafe fn map_still_fits(image: &Image<'_>, map: &SettingsMap) -> bool {
    let base = image.image_base as usize;
    let bound = unsafe { std::ptr::read_unaligned((base + map.loop_bound_imm as usize) as *const u32) };
    bound == map.groups * GROUP_STRIDE
        && map.table_leas.iter().all(|&(rva, length)| unsafe { lea_points_at(base, rva, length, map.group_table) })
        && unsafe { lea_points_at(base, map.flag_lea.0, map.flag_lea.1, map.flag_table) }
}

/// Whether the 7-byte `lea reg, [rip+disp]` at `rva` loads `target`
///
/// # Safety
/// `base + rva` must be readable code.
unsafe fn lea_points_at(base: usize, rva: u32, length: u32, target: u32) -> bool {
    if length != 7 {
        return false;
    }
    let bytes = unsafe { std::slice::from_raw_parts((base + rva as usize) as *const u8, 7) };
    let rex_w = bytes[0] & 0xf8 == 0x48;
    let rip_relative = bytes[2] & 0xc7 == 0x05;
    let disp = i32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
    rex_w && bytes[1] == 0x8d && rip_relative && (rva as i64 + 7 + disp as i64) == target as i64
}

/// Relocates the per-id icon-flag table so our entry ids get an icon: the real table is copied near the image, each of
/// our ids gets the flag of the real section it borrows from, and the one instruction that loads the table is repointed.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before the sidebar is built.
unsafe fn install_flags(image: &Image<'_>, map: &SettingsMap, log: &Log) {
    let base = image.image_base as usize;
    let (site, length) = map.flag_lea;
    if !unsafe { lea_points_at(base, site, length, map.flag_table) } {
        log.warn("settings: the flag-table reference is not the instruction mapped, icons left as they are");
        return;
    }
    let Some(new_table) = (unsafe { alloc_near(base, FLAG_COUNT * 2) }) else {
        log.warn("settings: couldn't allocate the flag table near the image, icons left as they are");
        return;
    };
    let first = FIRST_ID.load(Ordering::Relaxed) as usize;
    unsafe {
        std::ptr::copy_nonoverlapping((base + map.flag_table as usize) as *const u8, new_table as *mut u8, FLAG_COUNT * 2);
        let own = ICONS_AS_MEASURED.iter().all(|&(section, icon)| std::ptr::read_unaligned((new_table + section * 2) as *const u16) == icon);
        if !own {
            log.info("settings: Discord's icon set isn't numbered as measured, the rows borrow section icons");
        }
        for (index, entry) in ENTRIES.iter().enumerate() {
            let flag = if own { entry.icon } else { std::ptr::read_unaligned((new_table + entry.icon_from as usize * 2) as *const u16) };
            std::ptr::write_unaligned((new_table + (first + index) * 2) as *mut u16, flag);
        }
    }
    let site = base + site as usize;
    // A copy out of a rip-relative load's reach would wrap around to somewhere else entirely
    let Some(disp) = displacement(new_table, site + length as usize) else {
        log.warn("settings: the flag table's copy is out of the instruction's reach, icons left as they are");
        return;
    };
    if unsafe { patch_code(site + 3, &disp.to_le_bytes()) }.is_err() {
        log.warn("settings: couldn't repoint the flag table, icons left as they are");
        return;
    }
    log.info(&format!("settings: entry icons set via a relocated flag table at {new_table:#x}"));
}

/// The rip-relative displacement from the end of an instruction (`next`) to `target`, when it fits in an i32
pub(crate) fn displacement(target: usize, next: usize) -> Option<i32> {
    i32::try_from(target as i64 - next as i64).ok()
}

/// Hooks `name` at `(begin, end)` with `detour`, keeping the original in `original`. The bounds are checked against
/// the exception table first (bounds only guessed, for a function the table doesn't list, aren't enough). Returns whether
/// the hook is in.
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
) -> bool {
    let exact = image.function_containing(begin).is_some_and(|function| function.begin == begin && function.end == end && !function.guessed);
    let Some(code) = image.read(begin, (end - begin) as usize) else { return false };
    if !exact {
        log_warn(&format!("settings: {name} is not the function mapped at {begin:#x}, not hooked"));
        statuses.push(HookStatus { name: name.into(), active: false, problem: Some("bounds differ from the map".into()) });
        return false;
    }
    // SAFETY: the bounds were just checked against the exception table, so `code` is the whole function.
    match unsafe { Hook::install(code, detour as *const () as usize) } {
        Ok(installed) => {
            original.store(installed.original(), Ordering::SeqCst);
            log_info(&format!("settings: hooked {name} at {:#x}", installed.target()));
            statuses.push(HookStatus { name: name.into(), active: true, problem: None });
            hooks.push(installed);
            true
        }
        Err(error) => {
            log_warn(&format!("settings: couldn't hook {name}: {error}"));
            statuses.push(HookStatus { name: name.into(), active: false, problem: Some(error.to_string()) });
            false
        }
    }
}

/// The per-id filter: for our ids, whether the sidebar lists the row (every row, but Custom Profile only while
/// CustomProfile is on); Discord's own answer for every other id. The id arrives as a pointer to its byte, the second
/// argument.
unsafe extern "C-unwind" fn filter_detour(context: usize, byte: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    if GROUP_ON.load(Ordering::Relaxed)
        && byte != 0
        && let Some(index) = entry_index(unsafe { *(byte as *const u8) })
    {
        return usize::from(listed(index));
    }
    let original: Call = unsafe { std::mem::transmute(FILTER_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(context, byte, c, d, e, f) }
}

/// The section lookup: for our ids, write the label answer into the return slot; for others, Discord's answer, and keep
/// the constant tag a real answer carries so ours can copy it.
unsafe extern "C-unwind" fn sections_detour(out: usize, id: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    if GROUP_ON.load(Ordering::Relaxed)
        && out != 0
        && let Some(index) = entry_index((id & 0xff) as u8)
    {
        unsafe { write_answer(out, ENTRIES[index].label) };
        return out;
    }
    // While our page is open in Discord the selected section is 0, which no row uses: its label is the page title.
    if out != 0
        && id & 0xff == 0
        && let Some(title) = crate::native_page::title()
    {
        unsafe { write_answer(out, title) };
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

/// Writes the label answer for `label` into `out`: the five words a real answer has, with our label as a static
/// SharedString (tag 0x18, pointer, length).
///
/// # Safety
/// `out` must be the return slot Discord passed to the section lookup.
unsafe fn write_answer(out: usize, label: &'static str) {
    let tag = ANSWER_TAG.load(Ordering::Relaxed);
    let words: [usize; 5] = [0x18, label.as_ptr() as usize, label.len(), tag, 0x18];
    unsafe { std::ptr::write_unaligned(out as *mut [usize; 5], words) };
}

/// The selected-section byte in a settings state, when the state pointer is usable
fn section_slot(state: usize) -> Option<*mut u8> {
    let offset = SECTION_OFFSET.load(Ordering::Relaxed);
    (state >= 0x1_0000 && offset != 0).then(|| (state + offset) as *mut u8)
}

/// The section view. While our page is open natively it draws that; should our id ever be the selected section, it
/// draws the section that was showing instead. Otherwise Discord's own view, untouched.
unsafe extern "C-unwind" fn section_view_detour(out: usize, state: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(SECTION_VIEW_ORIGINAL.load(Ordering::Relaxed)) };
    if !GROUP_ON.load(Ordering::Relaxed) {
        return unsafe { original(out, state, c, d, e, f) };
    }
    if let Some(slot) = section_slot(state) {
        let current = unsafe { *slot };
        if entry_index(current).is_some() {
            unsafe { *slot = LAST_REAL.load(Ordering::Relaxed) };
            let result = unsafe { original(out, state, c, d, e, f) };
            unsafe { *slot = current };
            return result;
        }
        if current != 0 {
            LAST_REAL.store(current, Ordering::Relaxed);
            // A real section is showing, however it got there: our page is no longer open.
            crate::native_page::close();
        } else if let Some(result) = unsafe { crate::native_page::draw(out, f) } {
            // Section 0 while our page is open: draw it. `f` is the view's `&mut Context`.
            return result;
        }
    }
    unsafe { original(out, state, c, d, e, f) }
}

/// The load path, which runs right after a click stored the new section. For our ids, the section that was showing is
/// put back before Discord loads anything, and then our page opens. A real section closes any page of ours.
unsafe extern "C-unwind" fn section_load_detour(state: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(SECTION_LOAD_ORIGINAL.load(Ordering::Relaxed)) };
    if !GROUP_ON.load(Ordering::Relaxed) {
        return unsafe { original(state, b, c, d, e, f) };
    }
    let Some(slot) = section_slot(state) else { return unsafe { original(state, b, c, d, e, f) } };
    let current = unsafe { *slot };
    match entry_index(current) {
        Some(index) if crate::native_page::open(index) => {
            // Drawn inside Discord: section 0 is selected (an empty page no row uses) and our page draws over it.
            unsafe { *slot = 0 };
            unsafe { original(state, b, c, d, e, f) }
        }
        Some(index) => {
            let previous = LAST_REAL.load(Ordering::Relaxed);
            unsafe { *slot = previous };
            let result = unsafe { original(state, b, c, d, e, f) };
            open_entry(index);
            result
        }
        None => {
            if current != 0 {
                LAST_REAL.store(current, Ordering::Relaxed);
            }
            crate::native_page::close();
            unsafe { original(state, b, c, d, e, f) }
        }
    }
}

/// Where a click goes when the page can't be drawn inside Discord: Endcord's folder, which holds `config.json` and
/// every settings file
fn open_entry(_index: usize) {
    let now = now_millis();
    if now.saturating_sub(STARTED_AT.load(Ordering::Relaxed)) < STARTUP_QUIET_MS {
        // Discord restores its selected section while it starts; that is not a click.
        return;
    }
    let last = LAST_OPEN.swap(now, Ordering::Relaxed);
    if now.saturating_sub(last) < OPEN_DEBOUNCE {
        return;
    }
    if let Some(paths) = PATHS.get() {
        _ = std::fs::create_dir_all(&paths.root);
        open_target(paths.root.display().to_string());
    }
}

/// Opens a folder or file in Explorer, or an `https://` address in the default browser, off Discord's UI thread
/// (starting a process can take a moment)
pub(crate) fn open_target(target: String) {
    let spawned = std::thread::Builder::new().name("endcord-open".into()).spawn(move || {
        // Explorer by full path, so an explorer.exe in Discord's working folder isn't the one run.
        let windows = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
        match std::process::Command::new(windows.join("explorer.exe")).arg(&target).spawn() {
            Ok(_) => log_info(&format!("settings: opened {target}")),
            Err(error) => log_warn(&format!("settings: couldn't open {target}: {error}")),
        }
    });
    if spawned.is_err() {
        log_warn("settings: couldn't start a thread to open something");
    }
}

/// Set once a relaunch has started, so a second click doesn't start a second one
static RELAUNCHING: AtomicBool = AtomicBool::new(false);

/// Closes Discord and starts it again through the `endcord-launch.exe` next to this DLL; `plain` starts it without
/// Endcord (safe mode). The launcher runs on its own, out of Discord's process group and job, so it outlives Discord.
pub(crate) fn relaunch(plain: bool) {
    if RELAUNCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut args: Vec<std::ffi::OsString> = vec!["--restart".into()];
    if let Ok(discord) = std::env::current_exe() {
        args.push("--exe".into());
        args.push(discord.into());
    }
    if plain {
        args.push("--plain".into());
    }
    let what = if plain { "relaunching Discord without Endcord" } else { "relaunching Discord" };
    if !spawn_launcher(args, what) {
        RELAUNCHING.store(false, Ordering::SeqCst);
    }
}

/// Set while a check started from the Updater page runs
static CHECKING: AtomicBool = AtomicBool::new(false);

/// Asks `endcord-launch --check-update` to look for a newer release now and download it; Discord keeps running
pub(crate) fn check_updates() {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    if !spawn_launcher(vec!["--check-update".into()], "checking for updates") {
        CHECKING.store(false, Ordering::SeqCst);
        return;
    }
    // The launcher is quick; let another check start after a short while either way.
    _ = std::thread::Builder::new().name("endcord-check".into()).spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(20));
        CHECKING.store(false, Ordering::SeqCst);
    });
}

/// Starts the `endcord-launch.exe` next to the DLL with `args` and `--home`, on its own thread, out of Discord's process
/// group and job and with no window, so it outlives the Discord it may close. Returns false when it can't be started.
fn spawn_launcher(args: Vec<std::ffi::OsString>, what: &'static str) -> bool {
    let spawned = std::thread::Builder::new().name("endcord-launch".into()).spawn(move || {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

        let Some(paths) = PATHS.get() else { return };
        let Some(launcher) = module_dir().map(|dir| dir.join("endcord-launch.exe")).filter(|path| path.is_file()) else {
            log_warn(&format!("settings: endcord-launch.exe isn't next to the loader, so {what} can't start"));
            return;
        };
        let mut command = std::process::Command::new(&launcher);
        command.args(&args).arg("--home").arg(&paths.root);
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB);
        // A job that doesn't allow breaking away refuses the flag; then the launcher starts inside it.
        let started = command.spawn().or_else(|_| {
            command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
            command.spawn()
        });
        match started {
            Ok(_) => log_info(&format!("settings: {what}")),
            Err(error) => log_warn(&format!("settings: couldn't start endcord-launch ({what}): {error}")),
        }
    });
    spawned.is_ok()
}

fn module_dir() -> Option<std::path::PathBuf> {
    let mut module = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if unsafe { GetModuleHandleExW(flags, module_dir as *const () as *const u16, &mut module) } == 0 {
        return None;
    }
    let mut buffer = vec![0u16; 1024];
    let length = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
    path.parent().map(std::path::Path::to_path_buf)
}

/// Builds the extra group and points the sidebar at it. Returns whether the group is now listed.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before the sidebar is built.
unsafe fn install_group(image: &Image<'_>, map: &SettingsMap, location: SettingsLocation, log: &Log) -> bool {
    let base = image.image_base as usize;
    let table = base + map.group_table as usize;
    let groups = map.groups as usize;
    let stride = GROUP_STRIDE as usize;

    // Confirm the instructions are the ones mapped, so a changed build is refused rather than mis-patched.
    let bound_at = base + map.loop_bound_imm as usize;
    if unsafe { std::ptr::read_unaligned(bound_at as *const u32) } != map.groups * GROUP_STRIDE {
        log.warn("settings: the sidebar loop bound is not the instruction mapped, group not added");
        return false;
    }
    if !map.table_leas.iter().all(|&(rva, length)| unsafe { lea_points_at(base, rva, length, map.group_table) }) {
        log.warn("settings: the sidebar table references are not the instructions mapped, group not added");
        return false;
    }

    // A real group with a VISIBLE heading is the template (discriminant 0; 1 hides the heading), so the new group's
    // heading style and discriminant are valid and shown.
    let Some(template) = (0..groups).find(|&group| {
        let entry = table + group * stride;
        let disc = unsafe { std::ptr::read_unaligned(entry as *const u32) };
        let ptr = unsafe { std::ptr::read_unaligned((entry + 0x08) as *const usize) };
        let len = unsafe { std::ptr::read_unaligned((entry + 0x10) as *const usize) };
        disc == 0 && (1..=64).contains(&len) && unsafe { readable(ptr, len) }
    }) else {
        log.warn("settings: no sidebar group has a visible heading to use as a template, group not added");
        return false;
    };

    // The id run and heading live for the life of the process.
    let first = FIRST_ID.load(Ordering::Relaxed);
    let run: &'static [u8] = Box::leak((0..ENTRIES.len() as u8).map(|index| first + index).collect::<Vec<u8>>().into_boxed_slice());

    // Our group, made from the template: a heading carries both the i18n key (+0x08) and the resolved display text
    // (+0x18). Our key won't translate, so the display text is what shows; both are set to our heading.
    let mut ours = [0u8; GROUP_STRIDE as usize];
    unsafe { std::ptr::copy_nonoverlapping((table + template * stride) as *const u8, ours.as_mut_ptr(), stride) };
    let mut word = |offset: usize, value: usize| ours[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    word(0x08, HEADING.as_ptr() as usize);
    word(0x10, HEADING.len());
    word(0x18, HEADING.as_ptr() as usize);
    word(0x20, HEADING.len());
    word(0x28, 0); // a fresh hash, so no stale translation is cached
    word(0x30, run.as_ptr() as usize);
    word(0x38, run.len());

    // A table of one more group, near the image so the rip-relative loads can still reach it.
    let Some(new_table) = (unsafe { alloc_near(base, (groups + 1) * stride) }) else {
        log.warn("settings: couldn't allocate the new sidebar table near the image, group not added");
        return false;
    };
    let tables = GroupTables { original: table, copy: new_table, count: groups, ours, bound_at };
    let place = unsafe { tables.fill(location) };

    // Every table load must reach the new table: checked before anything is written, so a failure changes nothing
    let Some(repoints) = map
        .table_leas
        .iter()
        .map(|&(rva, length)| {
            let site = base + rva as usize;
            displacement(new_table, site + length as usize).map(|disp| (site, disp))
        })
        .collect::<Option<Vec<(usize, i32)>>>()
    else {
        log.warn("settings: the new sidebar table is out of a table reference's reach, group not added");
        return false;
    };

    // Raise the loop bound by one group, and repoint every table load at the new table.
    let new_bound = (map.groups + 1) * GROUP_STRIDE;
    if unsafe { patch_code(bound_at, &new_bound.to_le_bytes()) }.is_err() {
        log.warn("settings: couldn't raise the sidebar loop bound, group not added");
        return false;
    }
    for (site, disp) in repoints {
        if unsafe { patch_code(site + 3, &disp.to_le_bytes()) }.is_err() {
            // Put the bound back so the walk never reads past the old table through an unpatched load.
            _ = unsafe { patch_code(bound_at, &(map.groups * GROUP_STRIDE).to_le_bytes()) };
            log.warn("settings: couldn't repoint a sidebar table reference, group not added");
            return false;
        }
    }
    log.info(&format!("settings: Endcord Settings group added at {new_table:#x} as group {place} (ids {first:#x}..), template group {template}"));
    _ = GROUPS.set(tables);
    true
}

impl GroupTables {
    /// Where our group goes for `location`: next to the first group listing one of its ids (before it, or after it for
    /// a "below" place), last when none does
    ///
    /// # Safety
    /// `original` is Discord's live group table of `count` groups.
    unsafe fn place(&self, location: SettingsLocation) -> usize {
        let (wanted, below) = location.anchor();
        if wanted.is_empty() {
            return 0;
        }
        (0..self.count)
            .find(|&group| {
                let entry = self.original + group * GROUP_STRIDE as usize;
                let run = unsafe { std::ptr::read_unaligned((entry + 0x30) as *const usize) };
                let len = unsafe { std::ptr::read_unaligned((entry + 0x38) as *const usize) };
                (1..=0x40).contains(&len)
                    && unsafe { readable(run, len) }
                    && unsafe { std::slice::from_raw_parts(run as *const u8, len) }.iter().any(|id| wanted.contains(id))
            })
            .map_or(self.count, |group| if below { group + 1 } else { group })
    }

    /// Writes the copy: Discord's groups with ours at `location`. Returns where ours went.
    ///
    /// # Safety
    /// As [`Self::place`], and `copy` holds `count + 1` groups that nothing reads while this runs (init, or Discord's UI
    /// thread between frames).
    unsafe fn fill(&self, location: SettingsLocation) -> usize {
        let stride = GROUP_STRIDE as usize;
        let place = unsafe { self.place(location) };
        unsafe {
            std::ptr::copy_nonoverlapping(self.original as *const u8, self.copy as *mut u8, place * stride);
            std::ptr::copy_nonoverlapping(self.ours.as_ptr(), (self.copy + place * stride) as *mut u8, stride);
            std::ptr::copy_nonoverlapping(
                (self.original + place * stride) as *const u8,
                (self.copy + (place + 1) * stride) as *mut u8,
                (self.count - place) * stride,
            );
        }
        place
    }
}

impl GroupTables {
    /// Takes our group out: Discord's own groups, and the loop's bound back to their count. The bound goes first, so
    /// the walk never reaches a slot being rewritten.
    ///
    /// # Safety
    /// On Discord's UI thread, between frames.
    unsafe fn hide(&self) -> bool {
        let stride = GROUP_STRIDE as usize;
        if unsafe { patch_code(self.bound_at, &((self.count * stride) as u32).to_le_bytes()) }.is_err() {
            return false;
        }
        unsafe { std::ptr::copy_nonoverlapping(self.original as *const u8, self.copy as *mut u8, self.count * stride) };
        true
    }

    /// Puts our group back at `location`; the table first, then the bound
    ///
    /// # Safety
    /// As [`Self::hide`].
    unsafe fn show(&self, location: SettingsLocation) -> bool {
        unsafe { self.fill(location) };
        unsafe { patch_code(self.bound_at, &(((self.count + 1) * GROUP_STRIDE as usize) as u32).to_le_bytes()) }.is_ok()
    }
}

/// Moves the Endcord Settings group to `location`. Runs on Discord's UI thread (a button on our page), between frames,
/// so the sidebar is never read halfway through; it shows the new place when it draws next. While Hide Endcord keeps
/// it out, the place is only kept for when it comes back.
pub(crate) fn move_group(location: SettingsLocation) {
    let Some(tables) = GROUPS.get() else { return };
    if HIDDEN.load(Ordering::Relaxed) {
        return;
    }
    let place = unsafe { tables.fill(location) };
    log_info(&format!("settings: Endcord Settings group moved to {location:?} (group {place})"));
}

/// Whether entry `index` is listed in the sidebar now: Custom Profile while CustomProfile is on, or while its page is open
/// (CustomProfile's settings open it even while it is off, and the sidebar is then told that row is the selected one)
fn listed(index: usize) -> bool {
    ENTRIES[index].page != PROFILE_PAGE || PROFILE_ON.load(Ordering::Relaxed) || crate::native_page::open_entry() == Some(index)
}

/// The page that edits CustomProfile's profile
const PROFILE_PAGE: &str = "profile";

/// Whether CustomProfile is on: the watch thread's word, and the settings page's when it is switched there
pub(crate) fn set_profile_on(on: bool) {
    PROFILE_ON.store(on, Ordering::Relaxed);
}

/// The watch thread's word on whether Hide Endcord is on
pub(crate) fn set_hide_endcord(on: bool) {
    HIDE_ENDCORD.store(on, Ordering::Relaxed);
}

pub(crate) fn hide_endcord_on() -> bool {
    HIDE_ENDCORD.load(Ordering::Relaxed)
}

/// F8 with Hide Endcord on: the Endcord Settings group leaves the sidebar, or comes back. On Discord's UI thread (the
/// key hook), between frames.
pub(crate) fn toggle_hidden() {
    if !hide_endcord_on() {
        return;
    }
    set_hidden(!HIDDEN.load(Ordering::Relaxed));
}

/// Brings the group back once Hide Endcord is turned off while it is hidden, as the plugin does when it stops. On
/// Discord's UI thread (the key hook sees every message there).
pub(crate) fn keep_visibility() {
    if HIDDEN.load(Ordering::Relaxed) && !hide_endcord_on() {
        set_hidden(false);
    }
}

fn set_hidden(hidden: bool) {
    let Some(tables) = GROUPS.get() else { return };
    let done = if hidden {
        unsafe { tables.hide() }
    } else {
        let location = PATHS.get().map(|paths| Config::load(paths).settings_location).unwrap_or_default();
        unsafe { tables.show(location) }
    };
    if done {
        HIDDEN.store(hidden, Ordering::Relaxed);
        log_info(if hidden { "settings: Endcord hidden (F8 brings it back)" } else { "settings: Endcord shown again" });
    } else {
        log_warn("settings: the sidebar's bound couldn't be changed, so Endcord's group stays as it was");
    }
}

/// Where Windows keeps what starts when the user signs in, and our entry's name there
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Endcord Phoenix";

/// Makes the Run entry match the config: when Start with Windows is on, it starts `endcord-start.exe` (next to this
/// DLL, no window) with this Discord and this home, `--minimized` when asked; when it's off, the entry goes. Run at
/// start too, so the entry follows the install if it moved.
pub(crate) fn apply_login() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};

    let Some(paths) = PATHS.get() else { return };
    let config = Config::load(paths);
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
    if !config.start_on_login {
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr()) };
        // 2: there was none
        if result != 0 && result != 2 {
            log_warn(&format!("settings: couldn't remove the Start with Windows entry (error {result})"));
        }
        return;
    }
    let Some(starter) = module_dir().map(|dir| dir.join("endcord-start.exe")).filter(|path| path.is_file()) else {
        log_warn("settings: endcord-start.exe isn't next to the loader, so Start with Windows can't be set");
        return;
    };
    let mut command = format!("\"{}\" --home \"{}\"", starter.display(), paths.root.display());
    if let Ok(discord) = std::env::current_exe() {
        command.push_str(&format!(" --exe \"{}\"", discord.display()));
    }
    if config.start_minimized {
        command.push_str(" --minimized");
    }
    let data = wide(&command);
    let result = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, data.as_ptr() as *const c_void, (data.len() * 2) as u32) };
    if result == 0 {
        log_info(&format!("settings: Start with Windows runs {command}"));
    } else {
        log_warn(&format!("settings: couldn't write the Start with Windows entry (error {result})"));
    }
}

/// Reserves and commits read-write memory within `REACH` of `base`. Scans upward first, then down.
///
/// # Safety
/// Only allocates; writes nothing.
pub(crate) unsafe fn alloc_near(base: usize, size: usize) -> Option<usize> {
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
pub(crate) unsafe fn patch_code(at: usize, bytes: &[u8]) -> Result<(), ()> {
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
pub(crate) unsafe fn readable(address: usize, length: usize) -> bool {
    if !(0x1_0000..=0x7fff_ffff_ffff).contains(&address) {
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
        let return_address = if unsafe { readable(context.Rsp as usize, 8) } { unsafe { std::ptr::read_unaligned(context.Rsp as *const u64) } } else { 0 };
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

pub(crate) fn log_info(message: &str) {
    if let Some(log) = LOG.get() {
        log.info(message);
    }
}

pub(crate) fn log_warn(message: &str) {
    if let Some(log) = LOG.get() {
        log.warn(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_have_distinct_labels_pages_and_icons_from_real_sections() {
        for (index, entry) in ENTRIES.iter().enumerate() {
            assert!(ENTRIES[index + 1..].iter().all(|other| other.label != entry.label));
            let page = endcord_common::page::build(
                &Paths::at(std::env::temp_dir().join("endcord-entries-none")),
                entry.page,
                &Default::default(),
                "0",
                &Default::default(),
            );
            assert!(page.header.title.starts_with(entry.title), "{} shows its own page", entry.label);
            assert!(entry.icon_from <= 0x1d, "borrows from a real section");
        }
    }

    #[test]
    fn entry_ids_follow_the_first_id() {
        FIRST_ID.store(0x20, Ordering::Relaxed);
        assert_eq!(entry_index(0x20), Some(0));
        assert_eq!(entry_index(0x22), Some(2));
        assert_eq!(entry_index(0x23), Some(3));
        assert_eq!(entry_index(0x24), None);
        assert_eq!(entry_index(0x1f), None);
        assert_eq!(entry_index(0x01), None);
    }
}
