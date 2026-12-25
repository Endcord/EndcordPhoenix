//! Endcord's settings pages, drawn inside Discord's settings view with Discord's own components. Only enabled on the
//! build `native_map` was measured on, after every builder checks out, and off with `ENDCORD_NATIVE_PAGE=0`. Elsewhere
//! the rows open Endcord's folder.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use endcord_common::Paths;
#[cfg(any(windows, target_os = "linux"))]
use endcord_common::page::Key;
use endcord_common::page::{
    self, Action, Block, Button as PageButton, Card as PageCard, Catalog, Dropdown, Effect, Grid, Header, Item, Page, Picker, Popup, Search, Section, Tone,
    View,
};
use endcord_sigscan::Image;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, VirtualProtect};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, MSG, PM_REMOVE, SetWindowsHookExW, WH_GETMESSAGE};

use crate::guard::{self, Feature};
use crate::log::Log;
#[cfg(windows)]
use crate::native_map::ICON_EYEDROPPER;
use crate::native_map::{
    self, ANY_SIZE, BLOCK_MOUSE_EXCEPT_SCROLL, CARD_PADDED, CARD_SIZE, CLICKABLE_CALLBACK, CLICKABLE_DIV, CLICKABLE_SIZE, DIV_SIZE, DIVIDER_SIZE,
    HITBOX_BEHAVIOR, ICON_ARROWS_UP_DOWN, ICON_CHECK, ICON_CHEVRON_DOWN, ICON_CHEVRON_UP, ICON_CLOSE, ICON_COLOR, ICON_ID, ICON_SCALE, ICON_SEARCH,
    ICON_SETTINGS, ICON_SIZE, SHARED_STRING_SIZE, SWITCH_CALLBACK, SWITCH_SIZE, TEXT_LABEL, TEXT_NAME, TEXT_SECTION, TEXT_SIZE, TEXT_SMALL, TEXT_SMALL_STRONG,
    TEXT_STYLE, TEXT_TAG, TEXT_TITLE, TEXT_VALUE, THEME_ICON_COLOR, THEME_REF_ALT_OFFSET, icon_named, style,
};
#[cfg(not(windows))]
use crate::native_map::{SWITCH_FIELD_SIZE, TEXT_COLOR_INHERIT, TEXT_COLOR_MODE};

mod builders;
mod input;
mod overlays;
mod paint;
mod render;

use builders::*;
pub(crate) use input::install_key_hook_on;
use input::*;
use overlays::*;
use paint::*;

/// Warning (a triangle), by the restart card
const ICON_WARNING: u16 = 0x02a9;
use crate::settings::{ENTRIES, alloc_near, log_info, log_warn, open_target, patch_code, relaunch};
use crate::settings_map::SettingsMap;

/// Set once every builder is found and checked
static READY: AtomicBool = AtomicBool::new(false);
/// The open entry plus one, or 0
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// Our first sidebar id, so the highlight can name our row
static FIRST_ID: AtomicU8 = AtomicU8::new(0);
/// The settings view's entity, captured while drawing, so a switch can ask it to redraw
static ENTITY_INDEX: AtomicU32 = AtomicU32::new(0);
static ENTITY_VERSION: AtomicU32 = AtomicU32::new(0);
static ENTITY_SEEN: AtomicBool = AtomicBool::new(false);
/// The original selected-section mapping
static SELECTED_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

static BUILDERS: OnceLock<Builders> = OnceLock::new();
static PATHS: OnceLock<Paths> = OnceLock::new();
static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
/// What the pages show beyond the files (the plugin filter, the plugin whose settings are open, the search box)
static VIEW: Mutex<View> = Mutex::new(View {
    filter: page::Filter::All,
    settings: None,
    query: String::new(),
    searching: false,
    dropdown: None,
    tags: Vec::new(),
    editing: None,
    draft: String::new(),
    changed: Vec::new(),
    unsaved: Vec::new(),
    saved: false,
    picker: None,
    find: String::new(),
    finding: false,
});
/// Mirrors `VIEW.searching` without the lock
static SEARCHING: AtomicBool = AtomicBool::new(false);
/// The eyedropper is out, so the next left click in Discord picks the colour under the mouse
static DROPPING: AtomicBool = AtomicBool::new(false);
/// That click's button-up is held back too, so nothing under the mouse sees half a click
#[cfg(windows)]
static SWALLOW_UP: AtomicBool = AtomicBool::new(false);
/// The message hook that takes keys for the search box, once it is in (an HHOOK)
#[cfg(windows)]
static KEY_HOOK: AtomicUsize = AtomicUsize::new(0);
/// The first half of a character typed as a surrogate pair
#[cfg(windows)]
static HIGH_SURROGATE: AtomicU32 = AtomicU32::new(0);
/// Discord's `&mut App`, as last seen while drawing
static APP: AtomicUsize = AtomicUsize::new(0);
/// `sizeof(gpui::StyleRefinement)` on x86-64 (shared layout across Windows and Linux)
const STYLE_REFINEMENT_SIZE: usize = 0x280;
/// `offset_of!(gpui::Interactivity, base_style)` as measured on each platform's build
#[cfg(windows)]
const BASE_STYLE_OFFSET: usize = 0x410;
#[cfg(not(windows))]
const BASE_STYLE_OFFSET: usize = 0x448;
/// `offset_of!(gpui::Interactivity, hover_style)`, resolved dynamically from `Interactivity::new` in `prepare()`
static HOVER_STYLE_OFFSET: AtomicUsize = AtomicUsize::new(0);
/// Discord's own `__rust_alloc(size, align) -> *mut u8`, resolved dynamically from `div` in `prepare()`
static DISCORD_ALLOC: AtomicUsize = AtomicUsize::new(0);
/// Clean byte snapshot of `gpui::StyleRefinement::default()` (pure scalar fields, zero heap pointers)
static DEFAULT_STYLE: OnceLock<[u8; STYLE_REFINEMENT_SIZE]> = OnceLock::new();
/// Set once the borrow flag just before the App read -1 while drawing, which shows the App sits in a `RefCell`. Only
/// then is that flag trusted to say a key may ask for a redraw.
static APP_CELL_SEEN: AtomicBool = AtomicBool::new(false);
/// Switches and buttons per page, each with its own callback box and element id
const MAX_CONTROLS: usize = 1024;
/// How long a built page is reused before the files are read again
const REFRESH: Duration = Duration::from_millis(1500);
/// Space between the heading and the sections, in pixels
const PAGE_GAP: f32 = 20.0;
/// Space between a section's title and its card
const SECTION_GAP: f32 = 8.0;
/// The narrowest the header's title and subtitle get with buttons beside them
const HEADER_TEXT_MIN: f32 = 200.0;
/// The narrowest a row's label gets next to its button or drop-down (a popup leaves about 107 px beside a drop-down)
const ROW_TEXT_MIN: f32 = 100.0;
/// Space between the items in a card, either side of a divider
const ITEM_GAP: f32 = 14.0;
/// Space inside a card, on every side
const CARD_PADDING: f32 = 18.0;
/// Uniform height and proportional minimum widths for buttons
const BUTTON_HEIGHT: f32 = 34.0;
const ROW_BUTTON_MIN: f32 = 92.0;
const HEADER_BUTTON_MIN: f32 = 112.0;
const CHIP_BUTTON_MIN: f32 = 72.0;
const LIST_GAP: f32 = 12.0;
/// Horizontal gap between search and filters
const GRID_GAP: f32 = 12.0;
/// How strongly the cards behind an open popup show
const DIMMED: f32 = 0.35;
/// The popup's width when shown as a centred modal window
const POPUP_WIDTH: f32 = 560.0;
/// A drop-down's width at the end of a row, as Endcord's own settings draw it
const DROPDOWN_WIDTH: f32 = 285.0;
const COLOR_FIELD_WIDTH: f32 = 200.0;
/// One cell of a colour picker's square, in pixels
const PICKER_CELL: f32 = 12.0;

/// How a card is drawn
#[derive(Default)]
struct Look {
    shared: bool,
    /// Discord's divider between each two items
    dividers: bool,
    /// Between the items, 12 px when None
    gap: Option<f32>,
    /// Shown faintly, behind a popup
    dim: bool,
    /// A fixed width
    width: Option<f32>,
    /// Reverse paint order (`COLUMN_REVERSE`) so an open floating dropdown paints over later items in this card
    reverse_paint: bool,
}
/// How strongly secondary text (descriptions, notes) shows
const MUTED: f32 = 0.7;

struct Cached {
    entry: usize,
    built: Instant,
    /// Built before the last change: drawn again from the files, but its controls still map clicks on what is on screen
    stale: bool,
    page: Page,
    catalog: Catalog,
}

/// None while someone holds the lock. A poisoned lock is used as is, since it guards plain data. Treating it as busy left
/// the page and keyboard dead until Discord restarted.
fn take<T>(mutex: &'static Mutex<T>) -> Option<std::sync::MutexGuard<'static, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// Rebuilds the page from the files next time. The last catalog is kept for when the plugins are busy.
fn invalidate() {
    if let Some(mut cache) = take(&CACHE)
        && let Some(cached) = cache.as_mut()
    {
        cached.stale = true;
    }
}

/// A track-caller location for the builders that take one
#[repr(C)]
struct Location {
    file: *const u8,
    length: usize,
    line: u32,
    column: u32,
}
// SAFETY: points at a static string only.
unsafe impl Sync for Location {}
static LOCATION: Location = Location { file: b"endcord/native_page.rs".as_ptr(), length: 22, line: 1, column: 1 };

/// The box an `Rc<dyn Fn>` points at: counts, then the value (the control's index). Each switch and button callback
/// gets one of ours, never freed because its counts start high, with a vtable calling [`on_switch`] or [`on_button`].
/// Discord's clones and drops write the counts through a shared pointer, so they are atomics: same layout as `usize`,
/// and writable behind `&`.
#[repr(C)]
struct RcBox {
    strong: AtomicUsize,
    weak: AtomicUsize,
    control: usize,
}

/// `[drop_in_place, size, align, call_once, call_mut, call]`
#[repr(C)]
struct FnVtable([usize; 6]);

static BOXES: OnceLock<&'static [RcBox]> = OnceLock::new();
static CONTROL_IDS: OnceLock<Vec<&'static str>> = OnceLock::new();
static SWITCH_VTABLE: OnceLock<FnVtable> = OnceLock::new();
static BUTTON_VTABLE: OnceLock<FnVtable> = OnceLock::new();
/// Sentinel control index for inside-overlay Clickables that absorb clicks so window-level outside-click dismiss
/// knows the click landed inside a modal or dropdown menu (outside `0..MAX_CONTROLS`).
const KEEP_OPEN_CONTROL: usize = usize::MAX;
static KEEP_OPEN_BOX: RcBox = RcBox { strong: AtomicUsize::new(1 << 48), weak: AtomicUsize::new(1 << 48), control: KEEP_OPEN_CONTROL };
/// Incremented synchronously whenever any Endcord switch, button, or inside-overlay surface handles a click.
static CONTROL_CLICKS: AtomicU64 = AtomicU64::new(0);

/// The builders on this build, and the code that shows the layouts they're used with are as measured: where they were
/// last found when they still check out, else searched for and cached
fn locate_builders(image: &Image<'_>, fingerprint: &str, paths: &Paths, log: &Log) -> Result<Located, String> {
    let cache = paths.cache().join(format!("native-{fingerprint}.json"));
    let known: Located = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let started = std::time::Instant::now();
    let builders =
        native_map::resolve_page_builders(image, &known.builders).map_err(|problem| format!("the page's builders don't match this build: {problem}"))?;
    let layouts =
        native_map::resolve(image, native_map::LAYOUTS, &known.layouts).map_err(|problem| format!("a layout the page writes into changed: {problem}"))?;
    let accessor =
        native_map::BUILDERS.iter().position(|builder| builder.name == "interactivity_of").map(|index| builders[index]).ok_or("no interactivity_of")?;
    let hitbox = Some(native_map::hitbox_site(image, accessor, known.hitbox)?);
    let expected_icons = native_map::measured_icon_numbers().len();
    let icons = match known.icons.as_ref().filter(|v| v.len() == expected_icons) {
        Some(cached) => Some(cached.clone()),
        None => native_map::icon_numbers(image).ok(),
    };
    #[cfg(target_os = "linux")]
    let (wayland_input, x11_input) = resolve_linux_input_rvas(image, known.wayland_input, known.x11_input);
    #[cfg(not(target_os = "linux"))]
    let (wayland_input, x11_input) = (known.wayland_input, known.x11_input);
    let now = Located { builders, layouts, hitbox, icons, wayland_input, x11_input };
    if now != known {
        log.info(&format!("native page: found its builders and layouts in {} ms", started.elapsed().as_millis()));
        if let Ok(json) = serde_json::to_vec(&now) {
            _ = endcord_common::write_atomic(&cache, &json);
        }
    }
    Ok(now)
}

/// Dynamically resolves Discord's `__rust_alloc` and `Interactivity::hover_style` offset from `gpui::div` and its
/// `Interactivity::new` callee, working across both Linux (SysV) and Windows (Win64) x86-64 builds.
fn resolve_hover_support(image: &Image<'_>, base: usize, div_rva: u32, log: &Log) {
    use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};

    let Some(div_bytes) = image.read(div_rva, 0x180) else { return };
    let mut decoder = Decoder::with_ip(64, div_bytes, image.image_base + u64::from(div_rva), DecoderOptions::NONE);
    let (mut arg1, mut arg2) = (0u64, 0u64);
    let mut alloc_fn = 0usize;
    let mut init_rva: Option<u32> = None;

    #[cfg(windows)]
    let (r1_32, r1_64, r2_32, r2_64) = (Register::ECX, Register::RCX, Register::EDX, Register::RDX);
    #[cfg(not(windows))]
    let (r1_32, r1_64, r2_32, r2_64) = (Register::EDI, Register::RDI, Register::ESI, Register::RSI);

    while decoder.can_decode() {
        let inst = decoder.decode();
        if inst.mnemonic() == Mnemonic::Mov && inst.op0_kind() == OpKind::Register {
            let imm = match inst.op1_kind() {
                OpKind::Immediate32 | OpKind::Immediate32to64 => Some(u64::from(inst.immediate32())),
                OpKind::Immediate64 => Some(inst.immediate64()),
                _ => None,
            };
            if let Some(val) = imm {
                let reg = inst.op0_register();
                if reg == r1_32 || reg == r1_64 {
                    arg1 = val;
                } else if reg == r2_32 || reg == r2_64 {
                    arg2 = val;
                }
            }
        }
        if inst.mnemonic() == Mnemonic::Call {
            if alloc_fn == 0 && (0x400..=0x600).contains(&arg1) && arg2 == 8 {
                alloc_fn = match inst.op0_kind() {
                    OpKind::NearBranch64 => {
                        inst.near_branch64().checked_sub(image.image_base).and_then(|rva| usize::try_from(rva).ok()).map_or(0, |rva| base.wrapping_add(rva))
                    }
                    OpKind::Memory if inst.is_ip_rel_memory_operand() => {
                        inst.ip_rel_memory_address().checked_sub(image.image_base).and_then(|rva| usize::try_from(rva).ok()).map_or(0, |rva| {
                            let slot = base.wrapping_add(rva);
                            if crate::settings::readable(slot, 8) {
                                // SAFETY: `slot` is the resolved GOT/IAT entry for Discord's `__rust_alloc`, checked readable.
                                unsafe { std::ptr::read_unaligned(slot as *const usize) }
                            } else {
                                0
                            }
                        })
                    }
                    _ => 0,
                };
            } else if alloc_fn != 0 && inst.op0_kind() == OpKind::NearBranch64 {
                init_rva = inst.near_branch64().checked_sub(image.image_base).and_then(|rva| u32::try_from(rva).ok());
                break;
            }
            arg1 = 0;
            arg2 = 0;
        }
    }

    let hover_offset = init_rva.and_then(|rva| find_hover_style_offset(image, rva));
    match (alloc_fn, hover_offset) {
        (alloc, Some(offset)) if alloc != 0 => {
            DISCORD_ALLOC.store(alloc, Ordering::Relaxed);
            HOVER_STYLE_OFFSET.store(offset, Ordering::Relaxed);
            log.info(&format!("native page: hover styles ready (alloc={alloc:#x}, hover_style=+{offset:#x})"));
        }
        _ => {
            log.warn(&format!("native page: hover styles unavailable on this build (alloc={alloc_fn:#x}, hover_style={hover_offset:?})"));
        }
    }
}

/// Scans `Interactivity::new` for the four consecutive zeroed `Option<Box<StyleRefinement>>` slots (`focus_style`,
/// `in_focus_style`, `focus_visible_style`, `hover_style`) written right after `base_style`, returning `hover_style`.
fn find_hover_style_offset(image: &Image<'_>, init_rva: u32) -> Option<usize> {
    use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};

    let bytes = image.read(init_rva, 0x450)?;
    let mut decoder = Decoder::with_ip(64, bytes, image.image_base + u64::from(init_rva), DecoderOptions::NONE);
    let mut base_reg: Option<Register> = None;
    let mut stores_16: Vec<usize> = Vec::new();
    let mut stores_8: Vec<usize> = Vec::new();
    let mut seen_after = 0usize;

    while decoder.can_decode() {
        let inst = decoder.decode();
        if inst.op0_kind() == OpKind::Memory {
            let reg = inst.memory_base();
            let disp = inst.memory_displacement64() as usize;
            if base_reg.is_none() {
                if inst.mnemonic() == Mnemonic::Mov && disp == BASE_STYLE_OFFSET && reg != Register::RSP {
                    base_reg = Some(reg);
                }
                continue;
            }
            if Some(reg) == base_reg && disp > BASE_STYLE_OFFSET && disp <= BASE_STYLE_OFFSET + 0x80 {
                match inst.mnemonic() {
                    Mnemonic::Movups | Mnemonic::Movaps | Mnemonic::Movdqu | Mnemonic::Movdqa | Mnemonic::Vmovups | Mnemonic::Vmovdqu => {
                        stores_16.push(disp);
                    }
                    Mnemonic::Mov => stores_8.push(disp),
                    _ => {}
                }
            }
        }
        if base_reg.is_some() {
            seen_after += 1;
            if seen_after >= 16 {
                break;
            }
        }
    }

    for &off in &stores_16 {
        if stores_16.contains(&(off + 0x10)) {
            return Some(off + 0x18);
        }
    }
    for &off in &stores_8 {
        if stores_8.contains(&(off + 8)) && stores_8.contains(&(off + 0x10)) && stores_8.contains(&(off + 0x18)) {
            return Some(off + 0x18);
        }
    }
    None
}

/// Checks the builders and redirects the sidebar's highlight. Err says what is off.
///
/// # Safety
/// `image` must be Discord's live module (at `live_base` when scanned from disk), in init, before Discord's main thread runs.
pub unsafe fn prepare(
    image: &Image<'_>,
    live_base: Option<usize>,
    fingerprint: &str,
    map: &SettingsMap,
    first_id: u8,
    paths: &Paths,
    log: &Arc<Log>,
) -> Result<(), String> {
    READY.store(false, Ordering::Relaxed);
    let located = locate_builders(image, fingerprint, paths, log)?;
    let rvas = &located.builders;
    if let Some(numbers) = located.icons {
        native_map::set_icon_numbers(numbers);
    } else if fingerprint == native_map::MEASURED_BUILD {
        log.warn("native page: icon names weren't found, so the measured icon numbers are used");
        native_map::set_icon_numbers(native_map::measured_icon_numbers());
    } else {
        log.warn("native page: icon names weren't found, so it draws no icons");
    }
    let (call_site, mapper) = map.selected_call.ok_or("the sidebar's selection call wasn't found on this build")?;
    let base = live_base.unwrap_or(image.image_base as usize);
    if let Some(index) = native_map::BUILDERS.iter().position(|builder| builder.name == "div") {
        resolve_hover_support(image, base, rvas[index], log);
    }
    let at = |name: &str| match native_map::BUILDERS.iter().position(|builder| builder.name == name) {
        Some(index) => Ok(base + rvas[index] as usize),
        None => Err(format!("no builder named {name}")),
    };
    // SAFETY: each address is the builder of that name, just checked to hold the code measured, whose signature the
    // type spells out.
    let builders = unsafe {
        Builders {
            div: std::mem::transmute::<usize, Div>(at("div")?),
            flex: std::mem::transmute::<usize, Step>(at("flex")?),
            flex_col: std::mem::transmute::<usize, Step>(at("flex_col")?),
            gap: std::mem::transmute::<usize, Gap>(at("gap")?),
            push_child: std::mem::transmute::<usize, Push>(at("push_child")?),
            div_into_any: std::mem::transmute::<usize, IntoAny>(at("div_into_any")?),
            shared_string: std::mem::transmute::<usize, MakeString>(at("shared_string")?),
            text_new: std::mem::transmute::<usize, TextNew>(at("text_new")?),
            text_into_any: std::mem::transmute::<usize, IntoAny>(at("text_into_any")?),
            switch_new: std::mem::transmute::<usize, SwitchNew>(at("switch_new")?),
            switch_label: std::mem::transmute::<usize, WithText>(at("switch_label")?),
            switch_description: std::mem::transmute::<usize, WithText>(at("switch_description")?),
            switch_into_any: std::mem::transmute::<usize, IntoAny>(at("switch_into_any")?),
            app_notify: std::mem::transmute::<usize, Notify>(at("app_notify")?),
            style_of: std::mem::transmute::<usize, StyleOf>(at("style_of")?),
            card_new: std::mem::transmute::<usize, New>(at("card_new")?),
            card_push: std::mem::transmute::<usize, Push>(at("card_push")?),
            card_into_any: std::mem::transmute::<usize, IntoAny>(at("card_into_any")?),
            divider_new: std::mem::transmute::<usize, New>(at("divider_new")?),
            divider_into_any: std::mem::transmute::<usize, IntoAny>(at("divider_into_any")?),
            clickable_new: std::mem::transmute::<usize, ClickableNew>(at("clickable_new")?),
            clickable_into_any: std::mem::transmute::<usize, IntoAny>(at("clickable_into_any")?),
            icon_into_any: std::mem::transmute::<usize, IntoAny>(at("icon_into_any")?),
            theme_of: std::mem::transmute::<usize, ThemeOf>(at("theme_of")?),
            interactivity_of: std::mem::transmute::<usize, StyleOf>(at("interactivity_of")?),
        }
    };

    // The callback boxes, element ids and vtables live for the process.
    let boxes: Vec<RcBox> = (0..MAX_CONTROLS).map(|control| RcBox { strong: AtomicUsize::new(1 << 48), weak: AtomicUsize::new(1 << 48), control }).collect();
    _ = BOXES.set(Box::leak(boxes.into_boxed_slice()));
    _ = CONTROL_IDS.set((0..MAX_CONTROLS).map(|control| &*Box::leak(format!("endcord-row-{control}").into_boxed_str())).collect());
    let vtable = |call: usize| FnVtable([0, std::mem::size_of::<usize>(), std::mem::align_of::<usize>(), call, call, call]);
    _ = SWITCH_VTABLE.set(vtable(on_switch as *const () as usize));
    _ = BUTTON_VTABLE.set(vtable(on_button as *const () as usize));

    // Redirect the sidebar's selection mapping through a stub near the image: `mov rax, imm64; jmp rax`.
    let mut code = vec![0x48, 0xB8];
    code.extend_from_slice(&(selected_detour as *const () as usize).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xE0]);
    // SAFETY: alloc_near only reserves fresh memory. The 12-byte stub fits its 0x1000 read-write bytes, and nothing
    // runs in the page before the call below is redirected to it.
    let stub = unsafe {
        let stub = alloc_near(base, 0x1000).ok_or("no room near the image for the highlight stub")?;
        std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len());
        if !make_rx(stub, 0x1000) {
            return Err("the highlight stub couldn't be made executable".into());
        }
        stub
    };
    let site = base + call_site as usize;
    // Read through the image, so a call site past the end of its section is refused rather than read
    let current = image.read(call_site, 6).ok_or("the selection call is outside Discord's code")?;
    let is_direct = current[0] == 0xE8 && {
        let rel = i32::from_le_bytes([current[1], current[2], current[3], current[4]]);
        (call_site as i64 + 5 + rel as i64) == mapper as i64
    };
    let is_got = current[0] == 0xFF && current[1] == 0x15 && {
        let disp = i32::from_le_bytes([current[2], current[3], current[4], current[5]]);
        let got = (call_site + 6).checked_add_signed(disp);
        got.and_then(|slot| image.pointer(slot)) == Some(image.image_base + u64::from(mapper))
    };
    if !is_direct && !is_got {
        return Err("the selection call isn't the instruction mapped".into());
    }
    SELECTED_ORIGINAL.store(base + mapper as usize, Ordering::SeqCst);
    let new_rel = crate::settings::displacement(stub, site + 5).ok_or("the highlight stub is out of the call's reach")?;
    if is_direct {
        // SAFETY: `site` was just read back as the direct call measured, inside the image.
        unsafe { patch_code(site + 1, &new_rel.to_le_bytes()) }.map_err(|()| "couldn't redirect the selection call".to_owned())?;
    } else {
        let rel = new_rel.to_le_bytes();
        let patch = [0xE8, rel[0], rel[1], rel[2], rel[3], 0x90];
        // SAFETY: `site` was just read back as the 6-byte GOT-indirect call measured, inside the image.
        unsafe { patch_code(site, &patch) }.map_err(|()| "couldn't redirect the selection call".to_owned())?;
    }

    _ = BUILDERS.set(builders);
    _ = PATHS.set(paths.clone());
    FIRST_ID.store(first_id, Ordering::Relaxed);
    READY.store(true, Ordering::Relaxed);
    #[cfg(target_os = "linux")]
    // SAFETY: `image` is Discord's module at `base`, in init before Discord's main thread runs.
    unsafe {
        install_linux_input_hooks(image, base, located.wayland_input, located.x11_input, log);
    }
    log.info("settings: the in-Discord page is ready");
    Ok(())
}

pub fn ready() -> bool {
    READY.load(Ordering::Relaxed)
}

pub fn open_entry() -> Option<usize> {
    OPEN.load(Ordering::Relaxed).checked_sub(1)
}

/// False when the page isn't ready, and the caller opens Endcord's folder instead
pub fn open(index: usize) -> bool {
    if !ready() || index >= ENTRIES.len() {
        return false;
    }
    if OPEN.swap(index + 1, Ordering::Relaxed) != index + 1 {
        stop_search(true);
    }
    invalidate();
    true
}

/// Called when a real section is chosen
pub fn close() {
    if OPEN.swap(0, Ordering::Relaxed) != 0 {
        stop_search(true);
    }
}

/// Stops sending keys to the search box, a drop-down's search or the setting being typed into (which keeps its text),
/// and puts the eyedropper away. `clear` also empties the search box.
fn stop_search(clear: bool) {
    SEARCHING.store(false, Ordering::Relaxed);
    DROPPING.store(false, Ordering::Relaxed);
    if let Some(mut view) = take(&VIEW) {
        view.searching = false;
        view.finding = false;
        page::stop_dropping(&mut view);
        if let Some(paths) = PATHS.get() {
            _ = page::save_draft(paths, &mut view);
        }
        if clear {
            view.query.clear();
        }
    }
}

/// The sidebar's selected-section mapping: our row while our page is open, Discord's answer otherwise
unsafe extern "C" fn selected_detour(section: u32) -> u32 {
    let _scope = guard::enter(Feature::SettingsPage);
    if let Some(index) = open_entry() {
        return FIRST_ID.load(Ordering::Relaxed) as u32 + index as u32;
    }
    // SAFETY: `prepare` stores the mapper the call went to before redirecting the call here, and checked that call
    // targets it, so it is a `Selected`.
    unsafe {
        let original: Selected = std::mem::transmute(SELECTED_ORIGINAL.load(Ordering::Relaxed));
        original(section)
    }
}

/// The page title for the content header, while our page is open
pub fn title() -> Option<&'static str> {
    open_entry().map(crate::settings::label)
}

/// Draws our page into the section view's output while one is open, or None to let Discord draw its own. `cx` is the
/// view's `&mut Context<_>`: the app, then the entity's index and version.
///
/// # Safety
/// `out` must be the section view's output slot, on Discord's UI thread inside its render.
pub unsafe fn draw(out: usize, cx: usize) -> Option<usize> {
    let _scope = guard::enter(Feature::SettingsPage);
    // A panic must not unwind into Discord: Discord's own (empty) section draws instead
    // SAFETY: the caller's promise, passed on unchanged.
    std::panic::catch_unwind(|| unsafe { draw_page(out, cx) }).ok().flatten()
}

/// [`draw`]'s work
///
/// # Safety
/// As [`draw`].
unsafe fn draw_page(out: usize, cx: usize) -> Option<usize> {
    #[cfg(target_os = "linux")]
    drain_pending_paste();
    let index = open_entry()?;
    let builders = BUILDERS.get()?;
    if out == 0 {
        return None;
    }
    // SAFETY: every read follows a readable() check on the same bytes.
    let app = unsafe {
        if cx != 0 && crate::settings::readable(cx, 16) {
            ENTITY_INDEX.store(std::ptr::read_unaligned((cx + 8) as *const u32), Ordering::Relaxed);
            ENTITY_VERSION.store(std::ptr::read_unaligned((cx + 12) as *const u32), Ordering::Relaxed);
            ENTITY_SEEN.store(true, Ordering::Relaxed);
        }
        if cx != 0 && crate::settings::readable(cx, 8) { std::ptr::read_unaligned(cx as *const usize) } else { 0 }
    };
    let page = current_page(index)?;
    if app != 0 {
        APP.store(app, Ordering::Relaxed);
        // Drawing happens with the App borrowed: a RefCell's flag, just before the App, reads -1 now.
        if !APP_CELL_SEEN.load(Ordering::Relaxed) {
            // SAFETY: the flag is read only after readable() on its 8 bytes.
            let borrowed = unsafe { crate::settings::readable(app.wrapping_sub(8), 8) && std::ptr::read_unaligned((app - 8) as *const isize) == -1 };
            if borrowed {
                APP_CELL_SEEN.store(true, Ordering::Relaxed);
            }
        }
    }
    let ui = Ui { b: builders, next: 0, app, modal: None };
    // SAFETY: on the UI thread in a render, as the caller promised, and `out` is the view's element slot.
    unsafe { ui.page(&page, out as *mut u8) };
    Some(out)
}

/// The page for entry `index`, from the cache when it is fresh. None when the cache is busy.
fn current_page(index: usize) -> Option<Page> {
    let mut cache = take(&CACHE)?;
    let fresh = cache.as_ref().is_some_and(|cached| cached.entry == index && !cached.stale && cached.built.elapsed() < REFRESH);
    if !fresh {
        let paths = PATHS.get()?;
        // While the plugins are being synced their catalog is busy: the last one stands in
        let catalog = crate::running::plugin_catalog().or_else(|| cache.as_ref().map(|cached| cached.catalog.clone())).unwrap_or_default();
        let view = take(&VIEW)?.clone();
        let mut page = page::build(paths, ENTRIES[index].page, &catalog, env!("CARGO_PKG_VERSION"), &view);
        page.truncate_controls(MAX_CONTROLS);
        *cache = Some(Cached { entry: index, built: Instant::now(), stale: false, page, catalog });
    }
    Some(cache.as_ref()?.page.clone())
}

struct Ui<'b> {
    b: &'b Builders,
    next: usize,
    /// Discord's `&mut App`, for the theme, or 0 when it wasn't read
    app: usize,
    /// Open plugin-settings modal window (built in grid control order, mounted over the whole page)
    modal: Option<(Element, f32)>,
}

/// The action of control `control` on the open page, from the cache the page was drawn from
fn control_action(control: usize) -> Option<Action> {
    let index = open_entry()?;
    let cache = take(&CACHE)?;
    let cached = cache.as_ref().filter(|cached| cached.entry == index)?;
    cached.page.control(control).map(|found| found.action())
}

/// Carries out a control and asks the settings view to draw again
fn run(control: usize, on: bool, app: usize) {
    CONTROL_CLICKS.fetch_add(1, Ordering::Relaxed);
    if control == KEEP_OPEN_CONTROL {
        return;
    }
    let result = std::panic::catch_unwind(|| {
        let paths = PATHS.get()?;
        let action = control_action(control)?;
        // While the plugins are being synced their catalog is busy: the page's last one stands in. Read before the view
        // is locked, since drawing locks the cache first.
        let catalog = crate::running::plugin_catalog()
            .or_else(|| CACHE.lock().ok().and_then(|cache| cache.as_ref().map(|cached| cached.catalog.clone())))
            .unwrap_or_default();
        let mut view = VIEW.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let outcome = page::act_in(paths, &catalog, &action, on, &mut view);
        SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
        // Any control but the eyedropper puts it away
        DROPPING.store(view.picker.as_ref().is_some_and(|picker| picker.dropping), Ordering::Relaxed);
        Some((action.clone(), outcome))
    });
    match result {
        Ok(Some((_, Ok(Some(Effect::Open(target)))))) => open_target(target),
        Ok(Some((_, Ok(Some(Effect::Relaunch { plain }))))) => relaunch(plain),
        Ok(Some((_, Ok(Some(Effect::Reload))))) => {
            crate::running::reload_plugins();
            log_info("settings page: reloading every plugin");
        }
        Ok(Some((_, Ok(Some(Effect::CheckUpdates))))) => crate::settings::check_updates(),
        Ok(Some((_, Ok(Some(Effect::Search))))) => install_key_hook_on(this_thread()),
        Ok(Some((_, Ok(Some(Effect::Login))))) => crate::settings::apply_login(),
        Ok(Some((_, Ok(Some(Effect::Location(location)))))) => crate::settings::move_group(location),
        Ok(Some((_, Ok(Some(Effect::PluginAction { plugin, key }))))) => crate::running::plugin_action(plugin, key),
        Ok(Some((_, Ok(Some(Effect::Page(page)))))) => {
            if let Some(index) = ENTRIES.iter().position(|entry| entry.page == page) {
                _ = open(index);
            }
        }
        Ok(Some((_, Ok(Some(Effect::InstallFromLink))))) => install_from_link(),
        Ok(Some((_, Ok(Some(Effect::UpdateLinked))))) => update_linked(),
        Ok(Some((_, Ok(Some(Effect::RollBack))))) => crate::settings::roll_back(),
        Ok(Some((_, Ok(Some(Effect::Copy(text)))))) => {
            #[cfg(windows)]
            let copied = crate::host::copy_to_clipboard(&text);
            #[cfg(unix)]
            let copied = crate::unix::copy_to_clipboard(&text);
            if copied {
                notify_user("Endcord", "Copied. Paste it into your bug report.");
            }
        }
        Ok(Some((_, Ok(Some(Effect::Dropper))))) => {
            DROPPING.store(true, Ordering::Relaxed);
            install_key_hook_on(this_thread());
            log_info("settings page: the eyedropper waits for a click");
        }
        Ok(Some((_, Ok(Some(Effect::Saved { plugin, then }))))) => {
            crate::running::after_save(plugin.clone(), then);
            log_info(&format!("settings page: {plugin}'s changes saved"));
        }
        Ok(Some((action, Ok(None)))) => {
            if matches!(&action, Action::Settings(Some(_))) {
                overlays::start_transition();
            }
            if let Action::Plugin(id) = &action
                && id == page::PROFILE_PLUGIN
            {
                // Its sidebar row shows only while it is on
                crate::settings::set_profile_on(on);
            }
            log_info(&format!("settings page: {} set to {on}", brief(&action)));
        }
        Ok(Some((action, Err(error)))) => log_warn(&format!("settings page: {} not changed: {error}", brief(&action))),
        Ok(None) | Err(_) => {}
    }
    invalidate();
    // Ask the settings view to draw again, so the page shows the new state.
    if let Some(builders) = BUILDERS.get()
        && ENTITY_SEEN.load(Ordering::Relaxed)
        && app != 0
    {
        // SAFETY: `app` is the `&mut App` Discord handed the callback, on its UI thread, and the entity was read from
        // the view's context while drawing. Discord's own callbacks notify the same way.
        unsafe { (builders.app_notify)(app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed)) };
    }
}

/// Marks `size` bytes at `addr` read-execute.
///
/// # Safety
/// `addr..addr+size` must be a page-aligned allocation owned by this loader.
#[cfg(windows)]
unsafe fn make_rx(addr: usize, size: usize) -> bool {
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    // SAFETY: caller vouches for the allocation.
    unsafe { VirtualProtect(addr as *const _, size, PAGE_EXECUTE_READ, &mut old) != 0 }
}

/// Marks `size` bytes at `addr` read-execute on Unix.
///
/// # Safety
/// `addr..addr+size` must be a page-aligned allocation owned by this loader.
#[cfg(unix)]
unsafe fn make_rx(addr: usize, size: usize) -> bool {
    use std::ffi::{c_int, c_void};
    const PROT_READ: c_int = 1;
    const PROT_EXEC: c_int = 4;
    unsafe extern "C" {
        fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    }
    // SAFETY: caller vouches for the page-aligned allocation.
    unsafe { mprotect(addr as *mut c_void, size, PROT_READ | PROT_EXEC) == 0 }
}

fn notify_user(title: &str, body: &str) {
    #[cfg(windows)]
    crate::notify::show(title, body);
    #[cfg(unix)]
    crate::unix::notify(title, body);
}

/// The Win32 id of the calling thread
#[cfg(windows)]
fn this_thread() -> u32 {
    // SAFETY: no arguments and no preconditions.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

#[cfg(not(windows))]
fn this_thread() -> u32 {
    0
}

/// An action for the log: its kind and setting, never the value (it may be an email or a link)
fn brief(action: &Action) -> String {
    match action {
        Action::Draft(inner) => format!("{} (unsaved)", brief(inner)),
        Action::Choice { plugin, key, .. } => format!("{plugin}.{key}"),
        Action::Edit { plugin, key, .. } | Action::Part { plugin, key, .. } => format!("typing into {plugin}.{key}"),
        Action::Pick { plugin, key, .. } | Action::Hue { plugin, key, .. } | Action::Picker { plugin, key } => format!("{plugin}.{key}'s picker"),
        Action::Reset { plugin, .. } => format!("reset of {plugin}"),
        other => format!("{other:?}"),
    }
}

/// Downloads the plugin whose link is on the clipboard, on its own thread, and says how it went
fn install_from_link() {
    let Some(paths) = PATHS.get().cloned() else { return };
    _ = std::thread::Builder::new().name("endcord-install".into()).spawn(move || {
        // Read the clipboard off Discord's UI thread so Wayland/X11 selection IPC cannot deadlock when Discord owns it.
        let link = endcord_common::tab::raw_link(clipboard_text().lines().next().unwrap_or_default());
        let result = endcord_common::tab::plugin_id_from_link(&link).and_then(|_| {
            let (status, bytes) = crate::net::get_bytes(&link)?;
            if !(200..300).contains(&status) {
                return Err(format!("the link answered {status}"));
            }
            endcord_common::tab::install_plugin(&paths, &link, &bytes)
        });
        match result {
            Ok((id, replaced)) => {
                log_info(&format!("settings page: installed {id} from {}", endcord_common::tab::shown_link(&link)));
                let text = if replaced {
                    format!("Updated {id}.")
                } else {
                    format!("Installed {id}. It's in Plugins, turned off, with what it may reach in its settings.")
                };
                notify_user("Endcord", &text);
            }
            Err(problem) => {
                log_warn(&format!("settings page: couldn't install from the clipboard: {problem}"));
                notify_user("Endcord", &format!("Couldn't install the plugin: {problem}"));
            }
        }
    });
}

/// Downloads every plugin installed from a link again, on its own thread. A copy asking for permissions the installed
/// one didn't have is left out: installing it from its link again accepts them.
fn update_linked() {
    let Some(paths) = PATHS.get().cloned() else { return };
    _ = std::thread::Builder::new().name("endcord-update-plugins".into()).spawn(move || {
        let Some(loader) = crate::running::loader() else { return };
        // A background thread can wait for a sync in progress, rather than see no catalog and refuse every plugin
        let catalog = loader.folder.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).catalog();
        let (mut updated, mut refused, mut failed) = (Vec::new(), Vec::new(), Vec::new());
        for (id, link) in endcord_common::tab::linked_plugins(&paths) {
            let fetched = crate::net::get_bytes(&link)
                .and_then(|(status, bytes)| if (200..300).contains(&status) { Ok(bytes) } else { Err(format!("the link answered {status}")) });
            let bytes = match fetched {
                Ok(bytes) => bytes,
                Err(problem) => {
                    failed.push(format!("{id} ({problem})"));
                    continue;
                }
            };
            if std::fs::read(paths.plugins().join(format!("{id}.js"))).is_ok_and(|current| current == bytes) {
                continue;
            }
            // Read the new copy's definition in a runtime of its own, never started
            let probe = format!("{id}-update-check");
            let source = String::from_utf8_lossy(&bytes).into_owned();
            let info = loader.engine.load(probe.clone(), source);
            _ = loader.engine.unload(probe);
            let wanted: Vec<String> = match info {
                Ok(info) => info.permissions.iter().map(|permission| permission.name().to_owned()).collect(),
                Err(error) => {
                    failed.push(format!("{id} ({error})"));
                    continue;
                }
            };
            let had = catalog.get(&id).map(|meta| meta.permissions.clone()).unwrap_or_default();
            let more = endcord_common::tab::more_permissions(&had, &wanted);
            if !more.is_empty() {
                refused.push(format!("{id} (now asks for {})", more.join(", ")));
                continue;
            }
            match endcord_common::tab::install_plugin(&paths, &link, &bytes) {
                Ok(_) => updated.push(id),
                Err(problem) => failed.push(format!("{id} ({problem})")),
            }
        }
        let mut lines = Vec::new();
        lines.push(if updated.is_empty() { "No plugin had an update.".to_owned() } else { format!("Updated {}.", updated.join(", ")) });
        if !refused.is_empty() {
            lines.push(format!("Not updated, install again from the link to allow it: {}.", refused.join(", ")));
        }
        if !failed.is_empty() {
            lines.push(format!("Couldn't update {}.", failed.join(", ")));
        }
        log_info(&format!("settings page: plugin updates: {}", lines.join(" ")));
        notify_user("Endcord", &lines.join(" "));
    });
}

/// A switch on our page changed: `data` is our box's value (the control), `on` the new state, `app` Discord's `&mut App`
unsafe extern "C" fn on_switch(data: *const usize, on: u8, _window: usize, app: usize) {
    let _scope = guard::enter(Feature::SettingsPage);
    // SAFETY: Discord calls this through one of our Rc boxes, so `data` is that box's `control`, alive for the process.
    if let Some(control) = unsafe { data.as_ref() }.copied() {
        run(control, on != 0, app);
    }
}

/// A button on our page was clicked: `data` is our box's value (the control), then the click event, the window and
/// Discord's `&mut App`
unsafe extern "C" fn on_button(data: *const usize, _event: usize, _window: usize, app: usize) {
    let _scope = guard::enter(Feature::SettingsPage);
    // SAFETY: as in [`on_switch`].
    if let Some(control) = unsafe { data.as_ref() }.copied() {
        run(control, true, app);
    }
}
