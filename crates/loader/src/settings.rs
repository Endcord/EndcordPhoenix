//! Adds an "Endcord Settings" group to Discord's user-settings sidebar. Addresses come from [`crate::settings_map`] and
//! are re-checked (exception-table bounds, instruction bytes) before anything is written, so a build that changed shape
//! is left alone. Nothing here touches Discord's access checks.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use endcord_common::{Config, HookStatus, Paths, SettingsLocation};
use endcord_hook::Hook;
use endcord_sigscan::Image;
#[cfg(windows)]
use windows_sys::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS, FlushInstructionCache};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW,
};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_GUARD, PAGE_NOACCESS, PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualAlloc,
    VirtualProtect, VirtualQuery,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[cfg(windows)]
use crate::guard::Place;
use crate::guard::{self, Feature};
use crate::log::Log;
use crate::scan::LazyIndex;
use crate::settings_map::{self, GROUP_STRIDE, SettingsMap};

/// `0` leaves Discord's sidebar as it is
pub const SIDEBAR_VARIABLE: &str = "ENDCORD_SIDEBAR";
/// `0` keeps the pages out of Discord, so a click opens Endcord's folder instead
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub const NATIVE_VARIABLE: &str = "ENDCORD_NATIVE_PAGE";
/// Enables a vectored handler that logs where a fault happened, for debugging
#[cfg(windows)]
pub const CRASH_VARIABLE: &str = "ENDCORD_CRASH_PROBE";

const HEADING: &str = "Endcord Settings";

fn heading() -> &'static str {
    HEADING
}

pub(crate) fn label(index: usize) -> &'static str {
    ENTRIES[index].label
}

/// One sidebar row. `label` is also the page's title in the header bar, and `page` names a `common::page::build` page.
pub struct Entry {
    pub label: &'static str,
    /// A Discord section id whose icon fits. Phoenix is native, so only Discord's own icon set can be shown.
    pub icon_from: u8,
    /// Number in Discord's icon set, used when the set is numbered as measured ([`ICONS_AS_MEASURED`]), else
    /// `icon_from`'s icon is borrowed
    pub icon: u16,
    pub page: &'static str,
}

pub const ENTRIES: [Entry; 4] = [
    // Developer `</>`
    Entry { label: "Endcord", icon_from: 0x10, icon: 0x0007, page: "overview" },
    // Connected Apps, or PuzzlePiece
    Entry { label: "Plugins", icon_from: 0x12, icon: 0x01fa, page: "plugins" },
    // Developer, or Pencil
    Entry { label: "Custom Profile", icon_from: 0x10, icon: 0x01e5, page: "profile" },
    // Registered Games, or Download
    Entry { label: "Updater", icon_from: 0x13, icon: 0x00a6, page: "updates" },
];

/// Measured (section, icon number) pairs. The set is sorted by icon name: AngleBrackets 7, Link 0x177, Keyboard 0x170.
/// When the build's flags still match, the set is numbered as measured and our own icons can be used.
const ICONS_AS_MEASURED: [(usize, u16); 3] = [(0x10, 0x0007), (0x12, 0x0177), (0x0e, 0x0170)];

/// Our first id, unless Discord already uses ids this high and ours start just above its highest
const PREFERRED_FIRST_ID: u8 = 0x20;
/// The icon-flag table copy covers ids below this
const FLAG_COUNT: usize = 0x40;

/// How far a near allocation may sit from the image, so a rip-relative displacement to it still fits in an i32
const REACH: usize = 0x7000_0000;
/// A click opens the folder at most this often, in milliseconds
const OPEN_DEBOUNCE: u64 = 800;

/// Detours forward all six argument words to the original. The mapped functions take at most six, and on Win64 the
/// words past their own are stack slots in the caller's frame that they never look at.
type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

static LOG: OnceLock<Arc<Log>> = OnceLock::new();
static PATHS: OnceLock<Paths> = OnceLock::new();
/// Set once the group is listed, so the per-id hooks only act then
static GROUP_ON: AtomicBool = AtomicBool::new(false);
/// Our first entry id, the rest following consecutively
static FIRST_ID: AtomicU8 = AtomicU8::new(PREFERRED_FIRST_ID);
/// Where the selected section byte sits in the settings state
static SECTION_OFFSET: AtomicUsize = AtomicUsize::new(0);
/// True when `section_view` passes a pointer to `state` in arg3 instead of `state` in arg2
static SECTION_VIEW_INDIRECT: AtomicBool = AtomicBool::new(false);
/// The last real section seen selected: what a click on our row puts back. Account until one is seen.
static LAST_REAL: AtomicU8 = AtomicU8::new(0x01);
/// The constant word a real label answer carries after its label, copied into ours
#[cfg(windows)]
static ANSWER_TAG: AtomicUsize = AtomicUsize::new(0);
/// Unix milliseconds of the last folder open, for the debounce
static LAST_OPEN: AtomicU64 = AtomicU64::new(0);
/// When the group was switched on. Discord restores a selected section of ours at start-up, and that load must not open
/// a window.
static STARTED_AT: AtomicU64 = AtomicU64::new(0);
const STARTUP_QUIET_MS: u64 = 45_000;

static FILTER_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTIONS_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTION_VIEW_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SECTION_LOAD_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// What moving the group needs: Discord's table, our copy with one more group, Discord's group count and our 0x40 bytes
static GROUPS: OnceLock<GroupTables> = OnceLock::new();

struct GroupTables {
    original: usize,
    copy: usize,
    count: usize,
    ours: [u8; GROUP_STRIDE as usize],
    /// The sidebar loop's bound (an instruction's immediate): `count + 1` groups while ours shows, `count` while hidden
    #[cfg_attr(unix, allow(dead_code))]
    bound_at: usize,
    /// Additional loop-bound immediates as `(address, base_groups)`
    #[cfg_attr(unix, allow(dead_code))]
    extra_bounds: Vec<(usize, usize)>,
}

/// Hide Endcord (F8) has taken the group out of the sidebar
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// CustomProfile's row shows only while it's on. Kept current by the watch thread and the settings page.
static PROFILE_ON: AtomicBool = AtomicBool::new(false);
/// Whether the Hide Endcord plugin is on, kept current by the watch thread
static HIDE_ENDCORD: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
pub fn enabled() -> bool {
    std::env::var_os(SIDEBAR_VARIABLE).is_none_or(|value| value != "0") || std::env::var_os(CRASH_VARIABLE).is_some()
}

#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
fn env_var(name: &str) -> Option<std::ffi::OsString> {
    #[cfg(unix)]
    {
        crate::unix::env_var(name)
    }
    #[cfg(windows)]
    {
        std::env::var_os(name)
    }
}

#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
fn native_requested() -> bool {
    env_var(NATIVE_VARIABLE).is_none_or(|value| value != "0")
}

/// The entry `id` stands for, when it is one of ours
fn entry_index(id: u8) -> Option<usize> {
    let first = FIRST_ID.load(Ordering::Relaxed);
    id.checked_sub(first).map(usize::from).filter(|index| *index < ENTRIES.len())
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_millis() as u64).unwrap_or(0)
}

/// A hook or patch that fails is logged and skipped, never fatal.
///
/// # Safety
/// `index` must be Discord's live module, and this must run in init, before Discord's main thread runs its code.
#[cfg_attr(unix, allow(dead_code))]
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    // SAFETY: forwarded from `install`.
    unsafe { install_at(index, fingerprint, paths, log, None, hooks, statuses) };
}

/// Like [`install`], patching at `live_base + rva` when `live_base` is `Some` (Unix file scan + mapped ELF base).
///
/// # Safety
/// See [`install`] and [`crate::live_code`].
pub unsafe fn install_at(
    index: &LazyIndex<'_, '_>,
    fingerprint: &str,
    paths: &Paths,
    log: &Arc<Log>,
    live_base: Option<usize>,
    hooks: &mut Vec<Hook>,
    statuses: &mut Vec<HookStatus>,
) {
    let image = index.image();
    _ = LOG.set(log.clone());
    _ = PATHS.set(paths.clone());
    #[cfg(windows)]
    if std::env::var_os(CRASH_VARIABLE).is_some() || Config::load(paths).crash_probe {
        // SAFETY: `crash_probe` only logs. It null-checks what it is handed and always lets the search go on.
        unsafe { AddVectoredExceptionHandler(1, Some(crash_probe)) };
        log.info("settings: the crash probe is on");
    }
    if env_var(SIDEBAR_VARIABLE).is_some_and(|value| value == "0") || guard::held_back(Feature::SettingsRows, "settings.sidebar", statuses) {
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
    SECTION_VIEW_INDIRECT.store(map.section_view_indirect, Ordering::Relaxed);

    // Per-id hooks go in first so they're live before the sidebar is built. The group is listed only if all four are
    // in, since an uncaught click would select an id Discord doesn't know.
    let mut all = true;
    // SAFETY: still in init, as this function's caller promises, and every detour takes the six words of `Call`.
    unsafe {
        all &= hook((image, live_base), "settings.filter", map.filter, filter_detour, &FILTER_ORIGINAL, hooks, statuses);
        all &= hook((image, live_base), "settings.sections", map.sections, sections_detour, &SECTIONS_ORIGINAL, hooks, statuses);
        all &= hook((image, live_base), "settings.section_view", map.section_view, section_view_detour, &SECTION_VIEW_ORIGINAL, hooks, statuses);
        all &= hook((image, live_base), "settings.section_load", map.section_load, section_load_detour, &SECTION_LOAD_ORIGINAL, hooks, statuses);
    }
    if !all {
        log.warn("settings: a sidebar hook is missing, so the Endcord rows are not added");
        statuses.push(HookStatus { name: "settings.sidebar".into(), active: false, problem: Some("a hook it needs didn't install".into()) });
        return;
    }

    PROFILE_ON.store(Config::load(paths).enabled(endcord_common::page::PROFILE_PLUGIN), Ordering::Relaxed);
    // SAFETY: init, before the sidebar is built, as this function's caller promises.
    let listed = unsafe { install_group(image, live_base, &map, Config::load(paths).settings_location, log) };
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
    // SAFETY: as above.
    unsafe { install_flags(image, live_base, &map, log) };

    #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
    if native_requested() && !guard::held_back(Feature::SettingsPage, "settings.native_page", statuses) {
        // SAFETY: `image` is Discord's live module (at `live_base` when scanned from disk) and Discord's main thread hasn't run yet.
        let ready = unsafe { crate::native_page::prepare(image, live_base, fingerprint, &map, first, paths, log) };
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
        && map_still_fits(image, &map)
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

/// The instruction checks `install_group` makes anyway, run on a cached map before it is trusted. The cache is a file
/// on disk, so its addresses are only read through the image, which refuses any outside it.
fn map_still_fits(image: &Image<'_>, map: &SettingsMap) -> bool {
    imm32_at(image, map.loop_bound_imm).is_some_and(|bound| Some(bound) == map.groups.checked_mul(GROUP_STRIDE))
        && map
            .extra_loop_bounds
            .iter()
            .all(|&(rva, base_groups)| imm32_at(image, rva).is_some_and(|bound| Some(bound) == base_groups.checked_mul(GROUP_STRIDE)))
        && map.table_leas.iter().all(|&(rva, length)| lea_points_at(image, rva, length, map.group_table))
        && lea_points_at(image, map.flag_lea.0, map.flag_lea.1, map.flag_table)
}

/// The little-endian u32 at `rva`, when the image holds it
fn imm32_at(image: &Image<'_>, rva: u32) -> Option<u32> {
    image.read(rva, 4).map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Whether the 7-byte `lea reg, [rip+disp]` at `rva` loads `target`
fn lea_points_at(image: &Image<'_>, rva: u32, length: u32, target: u32) -> bool {
    let Some(bytes) = image.read(rva, 7).filter(|_| length == 7) else { return false };
    let rex_w = bytes[0] & 0xf8 == 0x48;
    let rip_relative = bytes[2] & 0xc7 == 0x05;
    let disp = i32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
    rex_w && bytes[1] == 0x8d && rip_relative && (rva as i64 + 7 + disp as i64) == target as i64
}

/// Gives our ids icons: copies the icon-flag table near the image, gives each of our ids the flag of the section it
/// borrows from, and repoints the one instruction that loads the table.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before the sidebar is built.
unsafe fn install_flags(image: &Image<'_>, live_base: Option<usize>, map: &SettingsMap, log: &Log) {
    let base = live_base.unwrap_or(image.image_base as usize);
    let (site, length) = map.flag_lea;
    if !lea_points_at(image, site, length, map.flag_table) {
        log.warn("settings: the flag-table reference is not the instruction mapped, icons left as they are");
        return;
    }
    // Discord's table may hold fewer than FLAG_COUNT ids, so this reads on into whatever follows, but never past its section
    // SAFETY: forwarded from `install_at`.
    let Some(flags) = (unsafe { crate::live_code(image, live_base, map.flag_table, map.flag_table + (FLAG_COUNT * 2) as u32) }) else {
        log.warn("settings: the flag table runs past the image, icons left as they are");
        return;
    };
    let Some(new_table) = alloc_near(base, FLAG_COUNT * 2) else {
        log.warn("settings: couldn't allocate the flag table near the image, icons left as they are");
        return;
    };
    let mut flags = flags.to_vec();
    let flag_of = |flags: &[u8], section: usize| u16::from_le_bytes([flags[section * 2], flags[section * 2 + 1]]);
    let table_icons = crate::native_map::icon_numbers(image).ok();
    let own = table_icons.is_some() || ICONS_AS_MEASURED.iter().all(|&(section, icon)| flag_of(&flags, section) == icon);
    if !own {
        log.info("settings: Discord's icon set isn't numbered as measured, the rows borrow section icons");
    }
    // `install` keeps our ids below FLAG_COUNT
    let first = FIRST_ID.load(Ordering::Relaxed) as usize;
    for (index, entry) in ENTRIES.iter().enumerate() {
        let from_table = table_icons.as_ref().and_then(|numbers| {
            let pos = crate::native_map::ICON_NAMES.iter().position(|&(_, id)| id == entry.icon)?;
            *numbers.get(pos)?
        });
        let flag = from_table.unwrap_or_else(|| if own { entry.icon } else { flag_of(&flags, entry.icon_from as usize) });
        flags[(first + index) * 2..][..2].copy_from_slice(&flag.to_le_bytes());
    }
    // SAFETY: `new_table` is a fresh read-write allocation of FLAG_COUNT * 2 bytes, as many as `flags` holds.
    unsafe { std::ptr::copy_nonoverlapping(flags.as_ptr(), new_table as *mut u8, flags.len()) };
    let site = base + site as usize;
    // A copy out of a rip-relative load's reach would wrap around to somewhere else entirely
    let Some(disp) = displacement(new_table, site + length as usize) else {
        log.warn("settings: the flag table's copy is out of the instruction's reach, icons left as they are");
        return;
    };
    // SAFETY: `site` is the 7-byte rip-relative lea checked above, whose disp32 starts at +3, and Discord's code isn't running yet.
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

/// Checks `(begin, end)` against the exception table first, since guessed bounds aren't enough. Returns whether the
/// hook is in.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init.
unsafe fn hook(
    (image, live_base): (&Image<'_>, Option<usize>),
    name: &str,
    (begin, end): (u32, u32),
    detour: Call,
    original: &AtomicUsize,
    hooks: &mut Vec<Hook>,
    statuses: &mut Vec<HookStatus>,
) -> bool {
    let exact = image.function_containing(begin).is_some_and(|function| function.begin == begin && function.end == end && !function.guessed);
    // SAFETY: forwarded from `install_at`.
    let Some(code) = (unsafe { crate::live_code(image, live_base, begin, end) }) else { return false };
    if !exact {
        log_warn(&format!("settings: {name} is not the function mapped at {begin:#x}, not hooked"));
        statuses.push(HookStatus { name: name.into(), active: false, problem: Some("bounds differ from the map".into()) });
        return false;
    }
    // SAFETY: the bounds were just checked against the exception table, so `code` is the whole function. Discord's code
    // isn't running yet, and the detour forwards all of `Call`'s words.
    match unsafe { Hook::install(code, detour as *const () as usize) } {
        Ok(installed) => {
            original.store(installed.original(), Ordering::SeqCst);
            guard::trampoline(installed.original(), Feature::SettingsRows);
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

/// The per-id filter decides whether the sidebar lists an id. Ours go by [`listed`], the rest get Discord's answer. The
/// second argument points at the id byte.
unsafe extern "C-unwind" fn filter_detour(context: usize, byte: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    let _scope = guard::enter(Feature::SettingsRows);
    if GROUP_ON.load(Ordering::Relaxed)
        && byte != 0
        // SAFETY: the filter's second argument points at the id byte, and null is ruled out above.
        && let Some(index) = entry_index(unsafe { *(byte as *const u8) })
    {
        return usize::from(listed(index));
    }
    // SAFETY: FILTER_ORIGINAL is the filter's trampoline, stored by `hook` in init, and it gets its own arguments back.
    unsafe {
        let original: Call = std::mem::transmute(FILTER_ORIGINAL.load(Ordering::Relaxed));
        original(context, byte, c, d, e, f)
    }
}

/// The section label lookup. Ours get our label in the return slot. Discord's keep their answer, whose constant tag
/// is saved so ours can copy it.
unsafe extern "C-unwind" fn sections_detour(out: usize, id: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    let _scope = guard::enter(Feature::SettingsRows);
    if GROUP_ON.load(Ordering::Relaxed)
        && out != 0
        && let Some(index) = entry_index((id & 0xff) as u8)
    {
        // SAFETY: `out` is the lookup's own return slot, not null.
        unsafe { write_answer(out, label(index)) };
        return out;
    }
    // While our page is open the selected section is 0, which no row uses, and its label becomes the page title.
    #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
    if out != 0
        && id & 0xff == 0
        && let Some(title) = crate::native_page::title()
    {
        // SAFETY: as above.
        unsafe { write_answer(out, title) };
        return out;
    }
    // SAFETY: SECTIONS_ORIGINAL is the lookup's trampoline, stored by `hook` in init, and it gets its own arguments back.
    let result = unsafe {
        let original: Call = std::mem::transmute(SECTIONS_ORIGINAL.load(Ordering::Relaxed));
        original(out, id, c, d, e, f)
    };
    #[cfg(windows)]
    if out != 0 {
        // SAFETY: the lookup just wrote its five-word answer into `out`.
        let words: [usize; 5] = unsafe { std::ptr::read_unaligned(out as *const [usize; 5]) };
        ANSWER_TAG.store(words[3], Ordering::Relaxed);
    }
    result
}

/// Writes the label answer for `label` into `out`: five words on Windows Phoenix 0.1.0, or a 3-word static
/// `SharedString` (tag 0x18, pointer, length) on Linux Phoenix 2.0.
///
/// # Safety
/// `out` must be the return slot Discord passed to the section lookup.
unsafe fn write_answer(out: usize, label: &'static str) {
    #[cfg(windows)]
    {
        let tag = ANSWER_TAG.load(Ordering::Relaxed);
        let words: [usize; 5] = [0x18, label.as_ptr() as usize, label.len(), tag, 0x18];
        // SAFETY: the caller passes the lookup's return slot, which is five words long. The label is static, so it outlives it.
        unsafe { std::ptr::write_unaligned(out as *mut [usize; 5], words) };
    }
    #[cfg(not(windows))]
    {
        let words: [usize; 3] = [0x18, label.as_ptr() as usize, label.len()];
        // SAFETY: Phoenix 2.0's section label lookup returns a 24-byte `SharedString` in `out`; writing past 24 bytes
        // would overwrite saved registers in callers with a 24-byte stack slot.
        unsafe { std::ptr::write_unaligned(out as *mut [usize; 3], words) };
    }
}

/// The selected-section byte in a settings state, when the state pointer is usable
fn section_slot(state: usize) -> Option<*mut u8> {
    let offset = SECTION_OFFSET.load(Ordering::Relaxed);
    (state >= 0x1_0000 && offset != 0).then(|| (state + offset) as *mut u8)
}

/// Draws our page while it's open, and the previous section should one of our ids ever be selected. Discord's view
/// otherwise.
unsafe extern "C-unwind" fn section_view_detour(out: usize, a2: usize, a3: usize, d: usize, e: usize, f: usize) -> usize {
    let _scope = guard::enter(Feature::SettingsRows);
    // SAFETY: SECTION_VIEW_ORIGINAL is the view's trampoline, stored by `hook` in init. Every call below passes the
    // view's own arguments back, with `state` maybe holding a different section byte.
    let original: Call = unsafe { std::mem::transmute(SECTION_VIEW_ORIGINAL.load(Ordering::Relaxed)) };
    if !GROUP_ON.load(Ordering::Relaxed) {
        // SAFETY: see `original` above.
        return unsafe { original(out, a2, a3, d, e, f) };
    }
    let state = if SECTION_VIEW_INDIRECT.load(Ordering::Relaxed) {
        if a3 >= 0x1_0000 && readable(a3, 8) {
            // SAFETY: `a3` was checked readable and holds `*const State` in indirect `section_view` builds.
            unsafe { std::ptr::read_unaligned(a3 as *const usize) }
        } else {
            0
        }
    } else {
        a2
    };
    if let Some(slot) = section_slot(state) {
        // SAFETY: `state` is the settings state the view was handed, and its section byte is the one the view itself
        // reads (checked by `settings_map`). The view runs on Discord's UI thread, the only one that touches it.
        let current = unsafe { *slot };
        if entry_index(current).is_some() {
            // SAFETY: the same byte, put back before returning, and see `original` above.
            unsafe {
                *slot = LAST_REAL.load(Ordering::Relaxed);
                let result = original(out, a2, a3, d, e, f);
                *slot = current;
                return result;
            }
        }
        if current != 0 {
            LAST_REAL.store(current, Ordering::Relaxed);
            // A real section is showing, however it got there: our page is no longer open.
            #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
            crate::native_page::close();
        } else {
            // Section 0 while our page is open: draw it. Indirect `section_view` passes `&mut Context` at `wrapper + 0x20`.
            #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
            {
                let cx = if SECTION_VIEW_INDIRECT.load(Ordering::Relaxed) {
                    if a3 >= 0x1_0000 && readable(a3 + 0x20, 8) {
                        // SAFETY: `readable` confirmed 8 mapped bytes at `wrapper + 0x20`.
                        unsafe { std::ptr::read_unaligned((a3 + 0x20) as *const usize) }
                    } else {
                        0
                    }
                } else {
                    f
                };
                // SAFETY: this is the section view, so `out` is its output slot and this runs inside its render on the UI thread.
                if let Some(result) = unsafe { crate::native_page::draw(out, cx) } {
                    return result;
                }
            }
        }
    }
    // SAFETY: see `original` above.
    unsafe { original(out, a2, a3, d, e, f) }
}

/// The load path runs right after a click stores the new section. For our ids it puts the previous section back before
/// Discord loads anything, so no code sees an id it doesn't know, then opens our page. A real section closes ours.
unsafe extern "C-unwind" fn section_load_detour(state: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> usize {
    let _scope = guard::enter(Feature::SettingsRows);
    // SAFETY: SECTION_LOAD_ORIGINAL is the load path's trampoline, stored by `hook` in init. Every call below passes its
    // own arguments back, with `state` maybe holding a different section byte.
    let original: Call = unsafe { std::mem::transmute(SECTION_LOAD_ORIGINAL.load(Ordering::Relaxed)) };
    if !GROUP_ON.load(Ordering::Relaxed) {
        // SAFETY: see `original` above.
        return unsafe { original(state, b, c, d, e, f) };
    }
    let Some(slot) = section_slot(state) else {
        // SAFETY: see `original` above.
        return unsafe { original(state, b, c, d, e, f) };
    };
    // SAFETY: `state` is the settings state the load path was handed, and its section byte is the one a click stores
    // (checked by `settings_map`). The load runs on Discord's UI thread, the only one that touches it.
    let current = unsafe { *slot };
    match entry_index(current) {
        #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
        Some(index) if crate::native_page::open(index) => {
            // Section 0 is a real but empty page no row uses, so any real row clicked next is a change. Ours draws over it.
            // SAFETY: the same byte, and see `original` above.
            unsafe {
                *slot = 0;
                original(state, b, c, d, e, f)
            }
        }
        Some(index) => {
            let previous = LAST_REAL.load(Ordering::Relaxed);
            // SAFETY: the same byte, and see `original` above.
            let result = unsafe {
                *slot = previous;
                original(state, b, c, d, e, f)
            };
            open_entry(index);
            result
        }
        None => {
            if current != 0 {
                LAST_REAL.store(current, Ordering::Relaxed);
            }
            #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
            crate::native_page::close();
            // SAFETY: see `original` above.
            unsafe { original(state, b, c, d, e, f) }
        }
    }
}

/// When the page can't be drawn inside Discord, a click opens Endcord's folder (`config.json` and the settings files)
fn open_entry(_index: usize) {
    let now = now_millis();
    if now.saturating_sub(STARTED_AT.load(Ordering::Relaxed)) < STARTUP_QUIET_MS {
        // Discord restores its selected section at start-up, which isn't a click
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

/// Opens a folder or file in the desktop handler, or an `https://` URL in the browser. Off the UI thread.
pub(crate) fn open_target(target: String) {
    let spawned = std::thread::Builder::new().name("endcord-open".into()).spawn(move || {
        #[cfg(windows)]
        let result = {
            let windows = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
            std::process::Command::new(windows.join("explorer.exe")).arg(&target).spawn()
        };
        #[cfg(unix)]
        let result = {
            let program = if cfg!(target_vendor = "apple") { "open" } else { "xdg-open" };
            let mut command = std::process::Command::new(program);
            if let Some(env) = crate::unix::environment() {
                command.env_clear().envs(env.iter().cloned());
            }
            command.arg(&target).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status()
        };
        match result {
            Ok(_) => log_info(&format!("settings: opened {target}")),
            Err(error) => log_warn(&format!("settings: couldn't open {target}: {error}")),
        }
    });
    if spawned.is_err() {
        log_warn("settings: couldn't start a thread to open something");
    }
}

/// Set once a relaunch has started, so a second click doesn't start a second one
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
static RELAUNCHING: AtomicBool = AtomicBool::new(false);

/// Restarts Discord through `endcord-launch`. `plain` starts it without Endcord (safe mode).
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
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
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
static CHECKING: AtomicBool = AtomicBool::new(false);

/// Runs `endcord-launch --check-update`, which downloads a newer release if there is one. Discord keeps running.
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn check_updates() {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return;
    }
    if !spawn_launcher(vec!["--check-update".into()], "checking for updates") {
        CHECKING.store(false, Ordering::SeqCst);
        return;
    }
    // The launcher is quick, so allow another check after a short while either way
    _ = std::thread::Builder::new().name("endcord-check".into()).spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(20));
        CHECKING.store(false, Ordering::SeqCst);
    });
}

/// Goes back to the version the last update replaced: the launcher puts its files back and restarts Discord on it
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn roll_back() {
    if RELAUNCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut args: Vec<std::ffi::OsString> = vec!["--rollback".into(), "--restart".into()];
    if let Ok(discord) = std::env::current_exe() {
        args.push("--exe".into());
        args.push(discord.into());
    }
    if !spawn_launcher(args, "going back to the previous version") {
        RELAUNCHING.store(false, Ordering::SeqCst);
    }
}

/// Starts the `endcord-launch` beside the loader with `args` and `--home`, detached so it outlives Discord
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
fn spawn_launcher(args: Vec<std::ffi::OsString>, what: &'static str) -> bool {
    let spawned = std::thread::Builder::new().name("endcord-launch".into()).spawn(move || {
        let Some(paths) = PATHS.get() else { return };
        let name = if cfg!(windows) { "endcord-launch.exe" } else { "endcord-launch" };
        let Some(launcher) = module_dir().map(|dir| dir.join(name)).filter(|path| path.is_file()) else {
            log_warn(&format!("settings: {name} isn't next to the loader, so {what} can't start"));
            return;
        };
        let mut command = std::process::Command::new(&launcher);
        #[cfg(unix)]
        if let Some(env) = crate::unix::environment() {
            command.env_clear().envs(env.iter().cloned());
        }
        command.args(&args).arg("--home").arg(&paths.root);
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        let started = {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
            command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB);
            // A job that forbids breakaway refuses the flag, so start inside it instead
            command.spawn().or_else(|_| {
                command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
                command.spawn()
            })
        };
        #[cfg(unix)]
        let started = {
            use std::os::unix::process::CommandExt;
            unsafe extern "C" {
                fn setsid() -> i32;
            }
            // SAFETY: setsid is async-signal-safe and detaches the launcher into its own session so it outlives Discord.
            unsafe {
                command.pre_exec(|| {
                    _ = setsid();
                    Ok(())
                });
            }
            command.spawn()
        };
        match started {
            Ok(_) => log_info(&format!("settings: {what}")),
            Err(error) => log_warn(&format!("settings: couldn't start endcord-launch ({what}): {error}")),
        }
    });
    spawned.is_ok()
}

#[cfg(unix)]
#[cfg_attr(not(all(target_os = "linux", target_arch = "x86_64")), allow(dead_code))]
fn module_dir() -> Option<std::path::PathBuf> {
    use std::ffi::{CStr, c_char, c_int};
    #[repr(C)]
    struct DlInfo {
        dli_fname: *const c_char,
        dli_fbase: *mut c_void,
        dli_sname: *const c_char,
        dli_saddr: *mut c_void,
    }
    unsafe extern "C" {
        fn dladdr(addr: *const c_void, info: *mut DlInfo) -> c_int;
    }
    let mut info = DlInfo { dli_fname: std::ptr::null(), dli_fbase: std::ptr::null_mut(), dli_sname: std::ptr::null(), dli_saddr: std::ptr::null_mut() };
    // SAFETY: `module_dir` is a valid code address inside this shared library; `dladdr` writes only to `info`.
    if unsafe { dladdr(module_dir as *const c_void, &mut info) } == 0 || info.dli_fname.is_null() {
        return None;
    }
    // SAFETY: `dli_fname` is a NUL-terminated path returned by the dynamic linker.
    let path = std::path::PathBuf::from(unsafe { CStr::from_ptr(info.dli_fname) }.to_string_lossy().into_owned());
    path.parent().map(std::path::Path::to_path_buf)
}

#[cfg(windows)]
fn module_dir() -> Option<std::path::PathBuf> {
    let mut module = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: FROM_ADDRESS takes any address in a module, here a function of ours, and only writes the handle to `module`.
    if unsafe { GetModuleHandleExW(flags, module_dir as *const () as *const u16, &mut module) } == 0 {
        return None;
    }
    let mut buffer = vec![0u16; 1024];
    // SAFETY: writes at most `buffer.len()` units into `buffer`, and `module` is our own DLL, loaded while this runs.
    let length = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
    path.parent().map(std::path::Path::to_path_buf)
}

/// The sidebar walks a table of 0x40-byte groups (heading and id run). Copies it near the image with our group added,
/// raises the walk's loop bound by one group and repoints the table loads. Returns whether the group is now listed.
///
/// # Safety
/// `image` must be Discord's live module, and this must run in init, before the sidebar is built.
unsafe fn install_group(image: &Image<'_>, live_base: Option<usize>, map: &SettingsMap, location: SettingsLocation, log: &Log) -> bool {
    let base = live_base.unwrap_or(image.image_base as usize);
    let table = base + map.group_table as usize;
    let groups = map.groups as usize;
    let stride = GROUP_STRIDE as usize;

    // Confirm the instructions are the ones mapped, so a changed build is refused rather than mis-patched.
    let bound_at = base + map.loop_bound_imm as usize;
    if imm32_at(image, map.loop_bound_imm) != Some(map.groups * GROUP_STRIDE) {
        log.warn("settings: the sidebar loop bound is not the instruction mapped, group not added");
        return false;
    }
    for &(extra_rva, base_groups) in &map.extra_loop_bounds {
        if imm32_at(image, extra_rva) != Some(base_groups * GROUP_STRIDE) {
            log.warn("settings: an extra sidebar loop bound is not the instruction mapped, group not added");
            return false;
        }
    }
    if !map.table_leas.iter().all(|&(rva, length)| lea_points_at(image, rva, length, map.group_table)) {
        log.warn("settings: the sidebar table references are not the instructions mapped, group not added");
        return false;
    }
    // Read from live memory so relocated pointers in ELF PIE `.data.rel.ro` are already resolved by the dynamic linker.
    // SAFETY: forwarded from `install_at`.
    let Some(original) = (unsafe { crate::live_code(image, live_base, map.group_table, map.group_table + (groups * stride) as u32) }) else {
        log.warn("settings: the sidebar group table runs past the image, group not added");
        return false;
    };

    // The template is a real group with a visible heading (discriminant 0, 1 hides it), so ours gets a valid, shown one
    let word_at = |entry: &[u8], at: usize| usize::from_le_bytes(entry[at..at + 8].try_into().expect("8 bytes"));
    let Some(template) = original.chunks_exact(stride).position(|entry| {
        let disc = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]);
        let (ptr, len) = (word_at(entry, 0x08), word_at(entry, 0x10));
        disc == 0 && (1..=64).contains(&len) && readable(ptr, len)
    }) else {
        log.warn("settings: no sidebar group has a visible heading to use as a template, group not added");
        return false;
    };

    // The id run and heading live for the life of the process.
    let first = FIRST_ID.load(Ordering::Relaxed);
    let run: &'static [u8] = Box::leak((0..ENTRIES.len() as u8).map(|index| first + index).collect::<Vec<u8>>().into_boxed_slice());

    // A heading holds the i18n key (+0x08) and the resolved text (+0x18). Our key won't translate, so both get our heading.
    let mut ours = [0u8; GROUP_STRIDE as usize];
    ours.copy_from_slice(&original[template * stride..][..stride]);
    let mut word = |offset: usize, value: usize| ours[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    let heading = heading();
    word(0x08, heading.as_ptr() as usize);
    word(0x10, heading.len());
    word(0x18, heading.as_ptr() as usize);
    word(0x20, heading.len());
    word(0x28, 0); // a fresh hash, so no stale translation is cached
    word(0x30, run.as_ptr() as usize);
    word(0x38, run.len());

    // A table of one more group, near the image so the rip-relative loads can still reach it.
    let Some(new_table) = alloc_near(base, (groups + 1) * stride) else {
        log.warn("settings: couldn't allocate the new sidebar table near the image, group not added");
        return false;
    };
    let extra_bounds: Vec<(usize, usize)> = map.extra_loop_bounds.iter().map(|&(rva, base_groups)| (base + rva as usize, base_groups as usize)).collect();
    let tables = GroupTables { original: table, copy: new_table, count: groups, ours, bound_at, extra_bounds: extra_bounds.clone() };
    // SAFETY: `original` is the `groups` groups read above, `copy` was just sized for one more, and nothing reads it yet.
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

    // Repoint every table load at the new table first (with full rollback on error), then raise every loop bound.
    let mut patched_leas: Vec<(usize, i32)> = Vec::new();
    for (site, disp) in repoints {
        let Some(orig_bytes) = image.read((site - base) as u32 + 3, 4) else {
            log.warn("settings: sidebar table reference out of range, group not added");
            return false;
        };
        let orig_disp = i32::from_le_bytes([orig_bytes[0], orig_bytes[1], orig_bytes[2], orig_bytes[3]]);
        // SAFETY: each site is a 7-byte rip-relative lea checked above, whose disp32 starts at +3.
        if unsafe { patch_code(site + 3, &disp.to_le_bytes()) }.is_err() {
            // SAFETY: revert all table LEAs patched so far.
            unsafe {
                for (prev_site, prev_disp) in patched_leas {
                    _ = patch_code(prev_site + 3, &prev_disp.to_le_bytes());
                }
            }
            log.warn("settings: couldn't repoint a sidebar table reference, group not added");
            return false;
        }
        patched_leas.push((site, orig_disp));
    }
    let new_bound = (map.groups + 1) * GROUP_STRIDE;
    // SAFETY: `bound_at` is the imm32 checked above, and Discord's code isn't running yet.
    if unsafe { patch_code(bound_at, &new_bound.to_le_bytes()) }.is_err() {
        // SAFETY: revert all table LEAs patched above.
        unsafe {
            for (prev_site, prev_disp) in patched_leas {
                _ = patch_code(prev_site + 3, &prev_disp.to_le_bytes());
            }
        }
        log.warn("settings: couldn't raise the sidebar loop bound, group not added");
        return false;
    }
    let mut patched_extras: Vec<(usize, u32)> = Vec::new();
    for &(addr, base_groups) in &extra_bounds {
        let old_val = (base_groups as u32) * GROUP_STRIDE;
        let new_val = (base_groups as u32 + 1) * GROUP_STRIDE;
        // SAFETY: `addr` is an imm32 checked above.
        if unsafe { patch_code(addr, &new_val.to_le_bytes()) }.is_err() {
            // SAFETY: revert all bounds and table LEAs patched so far.
            unsafe {
                _ = patch_code(bound_at, &(map.groups * GROUP_STRIDE).to_le_bytes());
                for (prev_addr, prev_val) in patched_extras {
                    _ = patch_code(prev_addr, &prev_val.to_le_bytes());
                }
                for (prev_site, prev_disp) in patched_leas {
                    _ = patch_code(prev_site + 3, &prev_disp.to_le_bytes());
                }
            }
            log.warn("settings: couldn't raise an extra sidebar loop bound, group not added");
            return false;
        }
        patched_extras.push((addr, old_val));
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
                // SAFETY: `group` is below `count`, so the entry is inside the table the caller vouches for.
                let (run, len) =
                    unsafe { (std::ptr::read_unaligned((entry + 0x30) as *const usize), std::ptr::read_unaligned((entry + 0x38) as *const usize)) };
                // SAFETY: the id run is only read once `readable` has found all `len` bytes committed and readable.
                (1..=0x40).contains(&len)
                    && unsafe { readable(run, len) && std::slice::from_raw_parts(run as *const u8, len).iter().any(|id| wanted.contains(id)) }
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
        // SAFETY: the caller's promise about `original` is the one `place` needs.
        let place = unsafe { self.place(location) };
        // SAFETY: `place` is at most `count`, so the three copies write exactly `count + 1` groups into `copy` and read
        // `count` from `original`. The two tables are separate allocations.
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

#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
impl GroupTables {
    /// Takes our group out. The loop bound drops first, so the walk never reaches a slot being rewritten.
    ///
    /// # Safety
    /// On Discord's UI thread, between frames.
    unsafe fn hide(&self) -> bool {
        let stride = GROUP_STRIDE as usize;
        // SAFETY: `bound_at` is the imm32 `install_group` checked. The sidebar code runs only on this thread inside a
        // frame, and the caller is between frames.
        if unsafe { patch_code(self.bound_at, &((self.count * stride) as u32).to_le_bytes()) }.is_err() {
            return false;
        }
        for &(addr, base_groups) in &self.extra_bounds {
            // SAFETY: checked imm32 from `install_group`.
            _ = unsafe { patch_code(addr, &((base_groups * stride) as u32).to_le_bytes()) };
        }
        // SAFETY: both tables hold at least `count` groups, and nothing walks them between frames.
        unsafe { std::ptr::copy_nonoverlapping(self.original as *const u8, self.copy as *mut u8, self.count * stride) };
        true
    }

    /// Puts our group back at `location`, table first, then the bound
    ///
    /// # Safety
    /// As [`Self::hide`].
    unsafe fn show(&self, location: SettingsLocation) -> bool {
        let stride = GROUP_STRIDE as usize;
        // SAFETY: between frames on the UI thread nothing reads `copy`, and these are the tables `install_group` built.
        // The bound goes back up only once the table holds our group again.
        unsafe {
            self.fill(location);
            for &(addr, base_groups) in &self.extra_bounds {
                _ = patch_code(addr, &(((base_groups + 1) * stride) as u32).to_le_bytes());
            }
            patch_code(self.bound_at, &(((self.count + 1) * stride) as u32).to_le_bytes()).is_ok()
        }
    }
}

/// Runs on Discord's UI thread between frames (a button on our page), so the sidebar is never read mid-change. Does
/// nothing while Hide Endcord has the group out, and the saved place applies when it comes back.
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn move_group(location: SettingsLocation) {
    let Some(tables) = GROUPS.get() else { return };
    if HIDDEN.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: assumes the documented caller, a page button run on the UI thread between frames, so nothing reads the
    // copy while it changes. Its bound stays at `count + 1`, which the copy keeps holding.
    let place = unsafe { tables.fill(location) };
    log_info(&format!("settings: Endcord Settings group moved to {location:?} (group {place})"));
}

/// Custom Profile is listed while CustomProfile is on or its page is open. Its settings can open the page while it's
/// off, and the sidebar then shows that row as selected.
fn listed(index: usize) -> bool {
    #[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
    let open = crate::native_page::open_entry() == Some(index);
    #[cfg(not(any(windows, all(target_os = "linux", target_arch = "x86_64"))))]
    let open = false;
    ENTRIES[index].page != PROFILE_PAGE || PROFILE_ON.load(Ordering::Relaxed) || open
}

const PROFILE_PAGE: &str = "profile";

/// Called by the watch thread, and by the settings page when it's switched there
pub(crate) fn set_profile_on(on: bool) {
    PROFILE_ON.store(on, Ordering::Relaxed);
}

/// Called by the watch thread
pub(crate) fn set_hide_endcord(on: bool) {
    HIDE_ENDCORD.store(on, Ordering::Relaxed);
}

#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn hide_endcord_on() -> bool {
    HIDE_ENDCORD.load(Ordering::Relaxed)
}

/// F8 with Hide Endcord on. Runs on Discord's UI thread from the key hook, between frames.
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn toggle_hidden() {
    if !hide_endcord_on() {
        return;
    }
    set_hidden(!HIDDEN.load(Ordering::Relaxed));
}

/// Brings the group back when Hide Endcord is turned off while hidden. Runs on Discord's UI thread from the key hook.
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn keep_visibility() {
    if HIDDEN.load(Ordering::Relaxed) && !hide_endcord_on() {
        set_hidden(false);
    }
}

/// Only from the key hook, which runs on Discord's UI thread as it takes a message, between frames
#[cfg(any(windows, all(target_os = "linux", target_arch = "x86_64")))]
fn set_hidden(hidden: bool) {
    let Some(tables) = GROUPS.get() else { return };
    let done = if hidden {
        // SAFETY: on the UI thread between frames, as both callers are.
        unsafe { tables.hide() }
    } else {
        let location = PATHS.get().map(|paths| Config::load(paths).settings_location).unwrap_or_default();
        // SAFETY: as above.
        unsafe { tables.show(location) }
    };
    if done {
        HIDDEN.store(hidden, Ordering::Relaxed);
        log_info(if hidden { "settings: Endcord hidden (F8 brings it back)" } else { "settings: Endcord shown again" });
    } else {
        log_warn("settings: the sidebar's bound couldn't be changed, so Endcord's group stays as it was");
    }
}

/// Sign-in startup entries, and the name of ours
#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const RUN_VALUE: &str = "Endcord Phoenix";

/// Syncs the Run entry with Start with Windows: `endcord-start.exe` (beside this DLL) with this Discord and home, plus
/// `--minimized` when asked. Also runs at start so the entry follows a moved install.
#[cfg(windows)]
pub(crate) fn apply_login() {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW};

    let Some(paths) = PATHS.get() else { return };
    let config = Config::load(paths);
    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide(RUN_KEY), wide(RUN_VALUE));
    if !config.start_on_login {
        // SAFETY: both names are NUL-terminated UTF-16 that outlive the call.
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
    // SAFETY: the names and `data` are NUL-terminated UTF-16 that outlive the call, and the size given is `data`'s in bytes.
    let result = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), REG_SZ, data.as_ptr() as *const c_void, (data.len() * 2) as u32) };
    if result == 0 {
        log_info(&format!("settings: Start with Windows runs {command}"));
    } else {
        log_warn(&format!("settings: couldn't write the Start with Windows entry (error {result})"));
    }
}

/// Syncs the XDG autostart desktop entry on Linux (`~/.config/autostart/endcord-phoenix.desktop`).
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn apply_login() {
    let Some(paths) = PATHS.get() else { return };
    let config = Config::load(paths);
    let autostart = env_var("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env_var("HOME").map(|home| std::path::PathBuf::from(home).join(".config")))
        .map(|dir| dir.join("autostart").join("endcord-phoenix.desktop"));
    let Some(entry) = autostart else { return };
    if !config.start_on_login {
        _ = std::fs::remove_file(&entry);
        return;
    }
    let Some(launcher) = module_dir().map(|dir| dir.join("endcord-launch")).filter(|path| path.is_file()) else {
        log_warn("settings: endcord-launch isn't next to the loader, so autostart can't be set");
        return;
    };
    let mut exec = format!("\"{}\" --home \"{}\"", launcher.display(), paths.root.display());
    // Pin --exe only for custom non-auto-updating paths; official `phoenix-*` installs auto-discover the newest build.
    if let Ok(discord) = std::env::current_exe()
        && !discord.to_string_lossy().contains("/phoenix-")
    {
        exec.push_str(&format!(" --exe \"{}\"", discord.display()));
    }
    let desktop = format!("[Desktop Entry]\nType=Application\nName=Endcord Phoenix\nExec={exec}\nX-GNOME-Autostart-enabled=true\n");
    if let Some(parent) = entry.parent() {
        _ = std::fs::create_dir_all(parent);
    }
    match std::fs::write(&entry, desktop) {
        Ok(()) => log_info(&format!("settings: autostart written to {}", entry.display())),
        Err(error) => log_warn(&format!("settings: couldn't write {}: {error}", entry.display())),
    }
}

/// Reserves and commits read-write memory within `REACH` of `base`. Scans upward first, then down. Only allocates.
#[cfg(windows)]
pub(crate) fn alloc_near(base: usize, size: usize) -> Option<usize> {
    const GRANULARITY: usize = 0x1_0000;
    let aligned = |at: usize| (at + GRANULARITY - 1) & !(GRANULARITY - 1);
    let high = base.saturating_add(REACH);
    let mut at = aligned(base);
    while at < high {
        // SAFETY: MEM_RESERVE only maps free address space. If anything is already at `at`, the call fails.
        let page = unsafe { VirtualAlloc(at as *const c_void, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        if !page.is_null() {
            return Some(page as usize);
        }
        at += GRANULARITY;
    }
    let low = base.saturating_sub(REACH).max(GRANULARITY);
    let mut at = aligned(base).saturating_sub(GRANULARITY);
    while at > low {
        // SAFETY: as above.
        let page = unsafe { VirtualAlloc(at as *const c_void, size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) };
        if !page.is_null() {
            return Some(page as usize);
        }
        at = at.saturating_sub(GRANULARITY);
    }
    None
}

/// Maps read-write memory within `REACH` of `base` on Unix using `mmap` (`MAP_FIXED_NOREPLACE` on Linux).
#[cfg(unix)]
pub(crate) fn alloc_near(base: usize, size: usize) -> Option<usize> {
    use std::ffi::c_int;
    const PROT_READ: c_int = 1;
    const PROT_WRITE: c_int = 2;
    const MAP_PRIVATE: c_int = 0x02;
    #[cfg(target_os = "linux")]
    const MAP_ANON: c_int = 0x20;
    #[cfg(target_os = "linux")]
    const MAP_FIXED_NOREPLACE: c_int = 0x10_0000;
    #[cfg(not(target_os = "linux"))]
    const MAP_ANON: c_int = 0x1000;
    #[cfg(not(target_os = "linux"))]
    const MAP_FIXED_NOREPLACE: c_int = 0;
    const STEP: usize = 0x10_0000;
    unsafe extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, offset: isize) -> *mut c_void;
        fn munmap(addr: *mut c_void, len: usize) -> c_int;
    }
    let len = size.next_multiple_of(0x1000);
    let try_at = |at: usize| -> Option<usize> {
        // SAFETY: anonymous read-write mapping; MAP_FIXED_NOREPLACE never clobbers an existing mapping on Linux.
        let ptr = unsafe { mmap(at as *mut c_void, len, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON | MAP_FIXED_NOREPLACE, -1, 0) };
        if ptr == usize::MAX as *mut c_void || ptr.is_null() {
            return None;
        }
        let got = ptr as usize;
        if got.abs_diff(base) <= REACH {
            return Some(got);
        }
        // SAFETY: `ptr` was just returned by `mmap` with length `len`.
        unsafe { munmap(ptr, len) };
        None
    };
    let start = (base + STEP - 1) & !(STEP - 1);
    let high = base.saturating_add(REACH);
    let mut at = start;
    while at < high {
        if let Some(got) = try_at(at) {
            return Some(got);
        }
        at = at.saturating_add(STEP);
    }
    let low = base.saturating_sub(REACH).max(STEP);
    let mut at = start.saturating_sub(STEP);
    while at > low {
        if let Some(got) = try_at(at) {
            return Some(got);
        }
        at = at.saturating_sub(STEP);
    }
    None
}

/// Writes `bytes` over code at `at`, restoring the page's protection and flushing the instruction cache.
///
/// # Safety
/// `at` must be inside this process's executable image, and no thread may be running these bytes while they change.
#[cfg(windows)]
pub(crate) unsafe fn patch_code(at: usize, bytes: &[u8]) -> Result<(), ()> {
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: only loosens protection on the image range the caller vouches for.
    if unsafe { VirtualProtect(at as *const c_void, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Err(());
    }
    // SAFETY: the range is in the image and was just made writable, and the caller keeps threads out of it.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // SAFETY: the same range was just written, so it is mapped and readable.
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: restores the saved protection on the same range and flushes it. No memory is read or written.
    unsafe {
        VirtualProtect(at as *const c_void, bytes.len(), old, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, bytes.len());
    }
    if landed { Ok(()) } else { Err(()) }
}

/// Writes `bytes` over code at `at` through a temporary RWX window, then restores RX.
///
/// # Safety
/// `at` must be inside this process's executable image.
#[cfg(unix)]
pub(crate) unsafe fn patch_code(at: usize, bytes: &[u8]) -> Result<(), ()> {
    use std::ffi::c_int;
    const PROT_READ: c_int = 1;
    const PROT_WRITE: c_int = 2;
    const PROT_EXEC: c_int = 4;
    unsafe extern "C" {
        fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
        fn getpagesize() -> c_int;
    }
    // SAFETY: `getpagesize` has no preconditions.
    let page = usize::try_from(unsafe { getpagesize() }).unwrap_or(4096).max(4096);
    let start = at & !(page - 1);
    let end = (at + bytes.len() + page - 1) & !(page - 1);
    let span = end - start;
    // SAFETY: caller vouches `at..at+bytes.len()` lies in the mapped executable image.
    if unsafe { mprotect(start as *mut c_void, span, PROT_READ | PROT_WRITE | PROT_EXEC) } != 0 {
        return Err(());
    }
    // SAFETY: range was just made writable.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // SAFETY: range was just written and is mapped readable.
    let landed = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) } == bytes;
    // SAFETY: restores read-execute on the same page span.
    unsafe { mprotect(start as *mut c_void, span, PROT_READ | PROT_EXEC) };
    if landed { Ok(()) } else { Err(()) }
}

/// Whether `length` bytes at `address` are committed and readable. Only asks the OS, never reads `address`.
#[cfg(windows)]
pub(crate) fn readable(address: usize, length: usize) -> bool {
    if !(0x1_0000..=0x7fff_ffff_ffff).contains(&address) {
        return false;
    }
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: VirtualQuery takes any address and writes only `info`, at most the size given.
    if unsafe { VirtualQuery(address as *const c_void, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return false;
    }
    let end = info.BaseAddress as usize + info.RegionSize;
    info.State == MEM_COMMIT && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0 && address.saturating_add(length) <= end
}

#[cfg(unix)]
pub(crate) fn readable(address: usize, length: usize) -> bool {
    crate::unix::readable(address, length)
}

/// Logs where a fault happened and never handles the exception
#[cfg(windows)]
unsafe extern "system" fn crash_probe(pointers: *mut EXCEPTION_POINTERS) -> i32 {
    if let Some(log) = LOG.get()
        // SAFETY: Windows hands the handler valid exception pointers, or null, which `as_ref` turns into None.
        && let Some(pointers) = unsafe { pointers.as_ref() }
        // SAFETY: as above, for the record and context they point at.
        && let Some(record) = unsafe { pointers.ExceptionRecord.as_ref() }
        // SAFETY: as above.
        && let Some(context) = unsafe { pointers.ContextRecord.as_ref() }
    {
        // SAFETY: the word at the faulting thread's stack pointer is only read once `readable` has found it committed.
        let return_address = unsafe { if readable(context.Rsp as usize, 8) { std::ptr::read_unaligned(context.Rsp as *const u64) } else { 0 } };
        let access = if record.NumberParameters > 1 { record.ExceptionInformation[1] as u64 } else { 0 };
        log.error(&format!(
            "crash probe: exception {:#x} at {} in {}, access {access:#x}, return {}",
            record.ExceptionCode as u32,
            Place::of(context.Rip as usize),
            guard::running().map_or("no feature", Feature::id),
            Place::of(return_address as usize),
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
            assert!(page.header.title.starts_with(entry.label), "{} shows its own page", entry.label);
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
