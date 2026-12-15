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
/// Space between the header card and the sections, in pixels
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
/// Space between the cards of a grid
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
    /// Discord's divider between each two items
    dividers: bool,
    /// Between the items, 12 px when None
    gap: Option<f32>,
    /// An equal share of its row (a grid cell), else it stretches across its column
    shared: bool,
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

type Div = unsafe extern "C" fn(*mut u8, *const Location) -> *mut u8;
type Step = unsafe extern "C" fn(*mut u8, *mut u8) -> *mut u8;
type Gap = unsafe extern "C" fn(*mut u8, *mut u8, f32) -> *mut u8;
type Push = unsafe extern "C" fn(*mut u8, *mut u8);
type IntoAny = unsafe extern "C" fn(*mut u8, *mut u8, *const Location) -> *mut u8;
type MakeString = unsafe extern "C" fn(*mut u8, *const u8, usize) -> *mut u8;
type TextNew = unsafe extern "C" fn(*mut u8, u16, *mut u8, *const Location) -> *mut u8;
type SwitchNew = unsafe extern "C" fn(*mut u8, *const u8, usize, bool) -> *mut u8;
type WithText = unsafe extern "C" fn(*mut u8, *mut u8, *mut u8) -> *mut u8;
type Notify = unsafe extern "C" fn(*mut u8, u32, u32);
type Selected = unsafe extern "C" fn(u32) -> u32;
type StyleOf = unsafe extern "C" fn(*mut u8) -> *mut u8;
type New = unsafe extern "C" fn(*mut u8) -> *mut u8;
type ClickableNew = unsafe extern "C" fn(*mut u8, *const u8, usize, *mut u8) -> *mut u8;
#[cfg(windows)]
type ButtonNew = unsafe extern "C" fn(*mut u8, *const u8, usize, *mut u8) -> *mut u8;
#[cfg(not(windows))]
type ButtonNew = unsafe extern "C" fn(*mut u8, *mut u8, *mut u8) -> *mut u8;
#[cfg(windows)]
type ButtonPrepare = Step;
#[cfg(not(windows))]
type ButtonPrepare = unsafe extern "C" fn(*mut u8, *mut u8, *const u8, usize, *const u8) -> *mut u8;
type ThemeOf = unsafe extern "C" fn(*mut u8) -> *const u8;

/// Discord's gpui builders. [`prepare`] only fills this in once each address holds the exact code measured
/// (`native_map::holds`), so the signature its type spells out and the sizes and offsets in `native_map` are the ones
/// it uses. They are UI code: call them on Discord's UI thread, inside a render or an event it dispatches.
struct Builders {
    div: Div,
    flex: Step,
    flex_col: Step,
    gap: Gap,
    push_child: Push,
    div_into_any: IntoAny,
    shared_string: MakeString,
    text_new: TextNew,
    text_into_any: IntoAny,
    switch_new: SwitchNew,
    switch_label: WithText,
    switch_description: WithText,
    switch_into_any: IntoAny,
    app_notify: Notify,
    style_of: StyleOf,
    card_new: New,
    card_push: Push,
    card_into_any: IntoAny,
    divider_new: New,
    divider_into_any: IntoAny,
    #[allow(dead_code)]
    button_new: ButtonNew,
    #[allow(dead_code)]
    button_prepare: ButtonPrepare,
    #[allow(dead_code)]
    button_into_any: IntoAny,
    clickable_new: ClickableNew,
    clickable_into_any: IntoAny,
    icon_into_any: IntoAny,
    theme_of: ThemeOf,
    interactivity_of: StyleOf,
}

/// A value a builder writes, with room to spare past its measured size so a mismeasured size can't run over the heap
#[repr(C, align(16))]
struct Buf<const N: usize> {
    bytes: [u8; N],
    _spare: [u8; SPARE],
}

const SPARE: usize = 0x100;

impl<const N: usize> Buf<N> {
    fn new() -> Box<Self> {
        Box::new(Self { bytes: [0; N], _spare: [0; SPARE] })
    }

    fn ptr(&mut self) -> *mut u8 {
        self.bytes.as_mut_ptr()
    }
}

/// A finished element, ready to be a child
type Element = Box<Buf<ANY_SIZE>>;

#[derive(Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Located {
    builders: Vec<u32>,
    layouts: Vec<u32>,
    hitbox: Option<u32>,
    #[serde(default)]
    icons: Option<Vec<Option<u16>>>,
    #[serde(default)]
    wayland_input: Option<u32>,
    #[serde(default)]
    x11_input: Option<u32>,
}

/// The builders on this build, and the code that shows the layouts they're used with are as measured: where they were
/// last found when they still check out, else searched for and cached
fn locate_builders(image: &Image<'_>, fingerprint: &str, paths: &Paths, log: &Log) -> Result<Located, String> {
    let cache = paths.cache().join(format!("native-{fingerprint}.json"));
    let known: Located = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let started = std::time::Instant::now();
    let builders = native_map::resolve(image, native_map::BUILDERS, &known.builders)
        .map_err(|problem| format!("the page's builders don't match this build: {problem}"))?;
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
            button_new: std::mem::transmute::<usize, ButtonNew>(at("button_new")?),
            button_prepare: std::mem::transmute::<usize, ButtonPrepare>(at("button_prepare")?),
            button_into_any: std::mem::transmute::<usize, IntoAny>(at("button_into_any")?),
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

/// # Safety
/// `style` is a live `StyleRefinement` and `offset` one of `native_map::style`'s fields, of `T`'s size.
unsafe fn set<T>(style: *mut u8, offset: usize, value: T) {
    // SAFETY: the caller's promise puts the write inside the refinement, and write_unaligned needs no alignment.
    unsafe { std::ptr::write_unaligned(style.add(offset) as *mut T, value) };
}

/// `Some(value)` for a `{tag u32, f32}` option
fn some(value: f32) -> u64 {
    (u64::from(value.to_bits()) << 32) | 1
}

/// A length in pixels for a `{tag u32, f32}` definite length
fn pixels(value: f32) -> u64 {
    u64::from(value.to_bits()) << 32
}

/// # Safety
/// As [`set`].
unsafe fn pad(style: *mut u8, value: f32) {
    for side in 0..4 {
        // SAFETY: PADDING holds four 8-byte lengths, one per side.
        unsafe { set(style, style::PADDING + side * 8, pixels(value)) };
    }
}

/// `flex_1().min_w_0()`: takes an equal share of its row's room, can shrink below its content, and wraps its text
///
/// # Safety
/// As [`set`].
unsafe fn share(style: *mut u8) {
    // SAFETY: each is a measured field written at its own size: two `{tag, f32}` options and two 8-byte lengths.
    unsafe {
        set(style, style::FLEX_GROW, some(1.0));
        set(style, style::FLEX_SHRINK, some(1.0));
        set(style, style::FLEX_BASIS, style::RELATIVE_ZERO);
        set(style, style::MIN_WIDTH, 0u64);
    }
}

/// [`share`], but never narrower than `min` pixels, so a long button next to it can't squeeze the text into a sliver
///
/// # Safety
/// As [`set`].
unsafe fn share_at_least(style: *mut u8, min: f32) {
    // SAFETY: the caller's style, and MIN_WIDTH is an 8-byte length.
    unsafe {
        share(style);
        set(style, style::MIN_WIDTH, pixels(min));
    }
}

/// Sets a text refinement's colour, `h s l` in 0..1
///
/// # Safety
/// As [`set`].
unsafe fn color(style: *mut u8, [h, s, l]: [f32; 3]) {
    // SAFETY: TEXT_COLOR is an option's u32 tag followed by four f32s.
    unsafe {
        set(style, style::TEXT_COLOR, 1u32);
        set(style, style::TEXT_COLOR + 4, [h, s, l, 1.0f32]);
    }
}

/// Discord's green, red and light brand colour (`#23a55a`, `#f23f43`, `#949cf7`)
const GOOD: [f32; 3] = [0.4038, 0.65, 0.3922];
const BAD: [f32; 3] = [0.9963, 0.8732, 0.598];
const BRAND: [f32; 3] = [0.6532, 0.8609, 0.7745];
/// Classic Discord blurple (`#5865f2`), for primary buttons
const BLURPLE: [f32; 3] = [0.6528, 0.8555, 0.6471];
/// Gold (`#f0b232`), for POPULAR
const GOLD: [f32; 3] = [0.1123, 0.8636, 0.5686];

/// The colour a tone shows in, if any
fn tone_color(tone: Tone) -> Option<[f32; 3]> {
    match tone {
        Tone::Plain | Tone::Muted => None,
        Tone::Good => Some(GOOD),
        Tone::Bad => Some(BAD),
        Tone::Brand => Some(BRAND),
        Tone::Warning => Some(GOLD),
    }
}

/// Builds one page. Controls (switches and buttons) are numbered in the order they are drawn, which is the order
/// [`Page::controls`] lists them, so a callback finds its action by that number.
///
/// # Safety
/// Every method calls the [`Builders`] and writes into what they make, so all of them may only run on Discord's UI
/// thread inside a render, as [`draw`] does. Each builder writes into a fresh [`Buf`] of at least its measured size, and
/// a style pointer always points into a value built here that is still alive, at a field `native_map::style` measured.
struct Ui<'b> {
    b: &'b Builders,
    next: usize,
    /// Discord's `&mut App`, for the theme, or 0 when it wasn't read
    app: usize,
    /// Open plugin-settings modal window (built in grid control order, mounted over the whole page)
    modal: Option<(Element, f32)>,
}

impl Ui<'_> {
    /// Builds `page` and writes it to `out` as one element
    ///
    /// # Safety
    /// On Discord's UI thread inside a render, with `out` a 0x20-byte element slot.
    unsafe fn page(mut self, page: &Page, out: *mut u8) {
        // SAFETY: as the caller promised. Every child pushed was built by this Ui, and the root moves into `out`.
        unsafe {
            let has_open_dropdown = page.blocks.iter().any(|block| match block {
                Block::Search { dropdowns, .. } => dropdowns.iter().any(|d| d.open),
                Block::Section(section) => section.items.iter().any(|item| matches!(item, Item::Dropdown { dropdown, .. } if dropdown.open)),
                _ => false,
            });
            // Build top-to-bottom so control indices always match `Page::controls`.
            let mut built = Vec::with_capacity(1 + page.blocks.len());
            built.push(self.header(&page.header));
            for block in &page.blocks {
                let element = match block {
                    Block::Section(section) => self.section(section),
                    Block::Search { search, dropdowns } => self.search_block(search, dropdowns),
                    Block::Grid(grid) => self.grid(grid),
                    Block::Actions { title, buttons } => self.actions(title, buttons),
                };
                built.push(element);
            }
            let modal = self.modal.take();
            let mut root = self.column(PAGE_GAP);
            if let Some((_, modal_height)) = &modal {
                // Ensure the page is tall enough to scroll through the entire modal window without clipping.
                set(self.style(&mut root), style::PADDING + 16, pixels(*modal_height));
            }
            if has_open_dropdown && modal.is_none() {
                // Reverse paint order so an open floating dropdown paints over later sections/grid without shifting them.
                set(self.style(&mut root), style::DIRECTION, style::COLUMN_REVERSE);
                built.reverse();
            }
            for mut child in built {
                (self.b.push_child)(root.ptr(), child.ptr());
            }
            if let Some((mut modal_layer, _)) = modal {
                // Added last so the modal window and its backdrop always paint on top of the entire page.
                (self.b.push_child)(root.ptr(), modal_layer.ptr());
            }
            (self.b.div_into_any)(out, root.ptr(), &LOCATION);
        }
    }

    /// The top card: title, the lines under it and its buttons, then the counts. One or two buttons sit on the right.
    /// More go on their own line under the title, since a long row would crush it.
    unsafe fn header(&mut self, header: &Header) -> Element {
        // SAFETY: per [`Ui`]; the one direct write is `share_at_least` on the left column built here.
        unsafe {
            let beside = !header.buttons.is_empty() && header.buttons.len() <= 2;
            let mut left = self.column(4.0);
            if beside {
                share_at_least(self.style(&mut left), HEADER_TEXT_MIN);
            }
            self.push(&mut left, self.text(TEXT_TITLE, &header.title, Tone::Plain));
            if !header.subtitle.is_empty() {
                self.push(&mut left, self.text(TEXT_SMALL, &header.subtitle, Tone::Muted));
            }
            if let Some(status) = &header.status {
                self.push(&mut left, self.text(TEXT_SMALL_STRONG, &status.text, status.tone));
            }
            let left = self.finish(&mut left);
            let mut children = Vec::new();
            if beside {
                let mut top = self.row(16.0, true);
                self.push(&mut top, left);
                let buttons = self.buttons_sized(&header.buttons, false, HEADER_BUTTON_MIN);
                self.push(&mut top, buttons);
                children.push(self.finish(&mut top));
            } else {
                children.push(left);
                if !header.buttons.is_empty() {
                    children.push(self.buttons_sized(&header.buttons, true, HEADER_BUTTON_MIN));
                }
            }
            if !header.filters.is_empty() {
                children.push(self.buttons_sized(&header.filters, true, CHIP_BUTTON_MIN));
            }
            self.card(children, Look::default())
        }
    }

    /// A row of buttons that keeps its width, or flows onto more lines with `wrap`, each at least `min_width` px wide
    unsafe fn buttons_sized(&mut self, buttons: &[PageButton], wrap: bool, min_width: f32) -> Element {
        // SAFETY: per [`Ui`]; WRAP is a byte and FLEX_SHRINK an option, both fields of the row's own style.
        unsafe {
            let mut row = self.row(8.0, true);
            let style = self.style(&mut row);
            if wrap {
                set(style, style::WRAP, 1u8);
            } else {
                set(style, style::FLEX_SHRINK, some(0.0));
            }
            for button in buttons {
                if let Some(element) = self.button_sized(&button.label, button.primary, min_width) {
                    self.push(&mut row, element);
                }
            }
            self.finish(&mut row)
        }
    }

    /// A small title over something, 8 px apart, slightly inset to align with rounded card corners
    unsafe fn titled(&mut self, title: &str, body: Element) -> Element {
        // SAFETY: per [`Ui`]; only builder calls and a 4 px left inset on the title wrapper.
        unsafe {
            let mut column = self.column(SECTION_GAP);
            if !title.is_empty() {
                let mut heading = self.row(0.0, true);
                set(self.style(&mut heading), style::PADDING + 24, pixels(4.0));
                self.push(&mut heading, self.text(TEXT_SECTION, title, Tone::Plain));
                let heading = self.finish(&mut heading);
                self.push(&mut column, heading);
            }
            self.push(&mut column, body);
            self.finish(&mut column)
        }
    }

    /// A section's small title over a card of its items, dividers between them
    unsafe fn section(&mut self, section: &Section) -> Element {
        // SAFETY: per [`Ui`]; only builder calls.
        unsafe {
            let reverse_paint = section.items.iter().any(|item| matches!(item, Item::Dropdown { dropdown, .. } if dropdown.open));
            let mut items = Vec::with_capacity(section.items.len());
            for item in &section.items {
                items.extend(self.item(item));
            }
            let card = self.card(items, Look { dividers: true, reverse_paint, ..Look::default() });
            self.titled(&section.title, card)
        }
    }

    /// Equal-width cards, `columns` to a row, with empty space filling a short last row. An open popup is built in its
    /// control order and stored on `self.modal` so [`Ui::page`] mounts it as a centred modal window over the whole page.
    unsafe fn grid(&mut self, grid: &Grid) -> Element {
        // SAFETY: per [`Ui`]; spacers get `share`.
        unsafe {
            let columns = grid.columns.max(1);
            let dim = grid.popup.is_some();
            // Built top to bottom, so the controls are numbered in the page's order
            let mut rows = self.column(GRID_GAP);
            for (row_index, (cards, popup)) in grid.rows().into_iter().enumerate() {
                let mut row = self.row(GRID_GAP, false);
                for card in cards {
                    let element = self.grid_card(card, dim);
                    self.push(&mut row, element);
                }
                for _ in cards.len()..columns {
                    let mut spacer = self.div();
                    share(self.style(&mut spacer));
                    let spacer = self.finish(&mut spacer);
                    self.push(&mut row, spacer);
                }
                if let Some(popup) = popup {
                    let height = estimated_height(popup);
                    let element = self.popup(popup, row_index);
                    self.modal = Some((element, height));
                }
                let row = self.finish(&mut row);
                self.push(&mut rows, row);
            }
            let rows = self.finish(&mut rows);
            self.titled(&grid.title, rows)
        }
    }

    /// A plugin's settings as a standalone centred modal window over a dark full-page click-to-dismiss backdrop,
    /// positioned vertically near `row_index` so opening a plugin further down the list doesn't force scrolling back up.
    unsafe fn popup(&mut self, popup: &Popup, row_index: usize) -> Element {
        // SAFETY: per [`Ui`]. HITBOX_BEHAVIOR is the byte Discord's layers set in what `interactivity_of` returns, checked at
        // HITBOX_SITE on this build. The other writes are fields of rows/columns built here.
        unsafe {
            let reverse_paint = popup.items.iter().any(|item| matches!(item, Item::Dropdown { dropdown, .. } if dropdown.open));
            let mut head = self.row(12.0, true);
            let mut titles = self.column(3.0);
            share(self.style(&mut titles));
            self.push(&mut titles, self.text(TEXT_TITLE, &popup.title, Tone::Plain));
            if !popup.description.is_empty() {
                self.push(&mut titles, self.text(TEXT_SMALL, &popup.description, Tone::Muted));
            }
            let titles = self.finish(&mut titles);
            self.push(&mut head, titles);
            if let Some(close) = self.icon_button(ICON_CLOSE, "Close") {
                self.push(&mut head, close);
            }
            let mut children = vec![self.finish(&mut head)];
            for item in &popup.items {
                children.extend(self.item(item));
            }
            let card = self.card(children, Look { dividers: true, width: Some(POPUP_WIDTH), reverse_paint, ..Look::default() });

            // Standalone window frame with crisp border over the darkened backdrop; blocks clicks from falling through
            // to the dismiss backdrop underneath.
            let mut window = self.row(0.0, false);
            let wstyle = self.style(&mut window);
            set(wstyle, style::FLEX_SHRINK, some(0.0));
            for corner in 0..4 {
                set(wstyle, style::CORNER_RADII + corner * 8, pixels(12.0));
            }
            for side in 0..4 {
                set(wstyle, style::BORDER_WIDTHS + side * 8, pixels(1.0));
            }
            set(wstyle, style::BORDER_COLOR, 1u32);
            set(wstyle, style::BORDER_COLOR + 4, [0.0f32, 0.0, 1.0, 0.14]);
            set(wstyle, style::BACKGROUND, 0u64);
            set(wstyle, style::BACKGROUND + 8, [0.63f32, 0.08, 0.11, 0.99]);
            std::ptr::write_bytes(wstyle.add(style::BACKGROUND + 0x18), 0, 0x30);
            *(self.b.interactivity_of)(window.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
            self.push(&mut window, card);
            let window = self.finish(&mut window);

            // Wrap the modal window in a `KEEP_OPEN_BOX` Clickable so clicking non-interactive text/padding inside
            // the modal registers as an inside click and doesn't trigger window-level outside-click dismiss.
            let window = self.keep_open_clickable("endcord-modal-keep", window);

            // Full-page darkened backdrop that blocks clicks to the underlying page while allowing wheel scroll.
            // Top padding aligns the modal vertically with the plugin row that opened it.
            let top_pad = 64.0 + row_index as f32 * 116.0;
            let mut overlay = self.column(0.0);
            let style = self.style(&mut overlay);
            set(style, style::POSITION, 1u8);
            set(style, style::INSET, pixels(0.0));
            set(style, style::INSET + 8, pixels(0.0));
            set(style, style::INSET + 16, pixels(0.0));
            set(style, style::INSET + 24, pixels(0.0));
            set(style, style::PADDING, pixels(top_pad));
            set(style, style::PADDING + 16, pixels(36.0));
            set(style, style::ALIGN_ITEMS, style::CENTER);
            set(style, style::BACKGROUND, 0u64);
            set(style, style::BACKGROUND + 8, [0.0f32, 0.0, 0.0, 0.72]);
            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
            *(self.b.interactivity_of)(overlay.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
            self.push(&mut overlay, window);
            self.finish(&mut overlay)
        }
    }

    /// Wraps `child` in a bare `Clickable` wired to `KEEP_OPEN_BOX` so clicks on non-interactive space inside a modal
    /// or dropdown menu increment `CONTROL_CLICKS` and aren't mistaken for an outside click.
    unsafe fn keep_open_clickable(&self, id: &'static str, mut child: Element) -> Element {
        let Some(vtable) = BUTTON_VTABLE.get() else { return child };
        // SAFETY: per [`Ui`]; uses the static never-freed `KEEP_OPEN_BOX` without consuming a `Page::controls` slot.
        unsafe {
            let mut label = self.shared_string("");
            let mut clickable = Buf::<CLICKABLE_SIZE>::new();
            (self.b.clickable_new)(clickable.ptr(), id.as_ptr(), id.len(), label.ptr());
            let div = clickable.ptr().add(CLICKABLE_DIV);
            let style = (self.b.style_of)(div);
            set(style, style::DISPLAY, 1u8);
            set(style, style::FLEX_SHRINK, some(0.0));
            (self.b.push_child)(div, child.ptr());
            let callback = clickable.ptr().add(CLICKABLE_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, (&raw const KEEP_OPEN_BOX) as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.clickable_into_any)(element.ptr(), clickable.ptr(), &LOCATION);
            element
        }
    }

    /// One grid card taking its share of the row, dimmed while a popup is open over the grid
    unsafe fn grid_card(&mut self, card: &PageCard, dim: bool) -> Element {
        // SAFETY: per [`Ui`]; the direct writes are `share`, WRAP and FLEX_SHRINK on rows built here.
        unsafe {
            match card {
                PageCard::Plugin { name, description, on, tags, settings, .. } => {
                    // The name and its tags (wrapping under it when they don't fit), the gear and switch at the end, and
                    // the description below
                    let mut top = self.row(8.0, true);
                    let mut title = self.row(6.0, true);
                    let style = self.style(&mut title);
                    share(style);
                    set(style, style::WRAP, 1u8);
                    self.push(&mut title, self.text(TEXT_NAME, name, Tone::Plain));
                    for tag in tags {
                        let pill = self.pill(&tag.text, tag.tone);
                        self.push(&mut title, pill);
                    }
                    let title = self.finish(&mut title);
                    self.push(&mut top, title);
                    if settings.is_some()
                        && let Some(gear) = self.icon_button(ICON_SETTINGS, "Settings")
                    {
                        self.push(&mut top, gear);
                    }
                    if let Some(switch) = self.bare_switch(*on) {
                        let mut end = self.row(0.0, true);
                        set(self.style(&mut end), style::FLEX_SHRINK, some(0.0));
                        self.push(&mut end, switch);
                        let end = self.finish(&mut end);
                        self.push(&mut top, end);
                    }
                    let mut children = vec![self.finish(&mut top)];
                    if !description.is_empty() {
                        children.push(self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    self.card(children, Look { gap: Some(8.0), shared: true, dim, ..Look::default() })
                }
                PageCard::Stat { label, value, detail } => {
                    let children = vec![
                        self.text(TEXT_SMALL_STRONG, label, Tone::Muted),
                        self.text(TEXT_VALUE, value, Tone::Plain),
                        self.text(TEXT_SMALL, &detail.text, detail.tone),
                    ];
                    self.card(children, Look { gap: Some(4.0), shared: true, dim, ..Look::default() })
                }
            }
        }
    }

    /// A small title over a card of buttons that wrap onto more lines
    unsafe fn actions(&mut self, title: &str, buttons: &[PageButton]) -> Element {
        // SAFETY: per [`Ui`]; only builder calls.
        unsafe {
            let row = self.buttons_sized(buttons, true, ROW_BUTTON_MIN);
            let card = self.card(vec![row], Look::default());
            self.titled(title, card)
        }
    }

    unsafe fn item(&mut self, item: &Item) -> Option<Element> {
        // SAFETY: per [`Ui`]; every direct write is a flex or size field of a row or column built in the same arm.
        unsafe {
            match item {
                Item::Switch { label, description, on, icon, .. } => {
                    let icon = icon.as_deref().and_then(icon_named);
                    let switch = self.switch(label, description, *on)?;
                    let Some(icon) = icon else { return Some(switch) };
                    // The icon, then Discord's switch row taking the rest
                    let mut row = self.row(12.0, true);
                    let icon = self.icon(icon);
                    self.push(&mut row, icon);
                    let switch = self.shared(switch);
                    self.push(&mut row, switch);
                    Some(self.finish(&mut row))
                }
                Item::Warning { title, text, button } => {
                    let mut row = self.row(16.0, true);
                    let style = self.style(&mut row);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    let icon = self.icon(ICON_WARNING);
                    self.push(&mut row, icon);
                    let mut left = self.column(2.0);
                    share_at_least(self.style(&mut left), ROW_TEXT_MIN);
                    self.push(&mut left, self.text(TEXT_NAME, title, Tone::Warning));
                    if !text.is_empty() {
                        self.push(&mut left, self.text(TEXT_SMALL, text, Tone::Muted));
                    }
                    let left = self.finish(&mut left);
                    self.push(&mut row, left);
                    let end = self.buttons_sized(std::slice::from_ref(button), false, ROW_BUTTON_MIN);
                    self.push(&mut row, end);
                    Some(self.finish(&mut row))
                }
                Item::Color { label, description, value, text, placeholder, clear, picker, .. } => {
                    // The label, then a field with the colour's square and its #rrggbb (a click shows the picker or hides
                    // it) and a cross that clears it, then the picker when it shows
                    let mut column = self.column(8.0);
                    let mut titles = self.column(2.0);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut column, titles);

                    let mut top = self.row(8.0, true);
                    let square = self.square(*value, 20.0, false);
                    let mut words = self.column(0.0);
                    share(self.style(&mut words));
                    self.push(&mut words, self.text(TEXT_SMALL_STRONG, text, if *placeholder { Tone::Muted } else { Tone::Plain }));
                    let words = self.finish(&mut words);
                    let chevron = self.icon(if picker.is_some() { ICON_CHEVRON_UP } else { ICON_CHEVRON_DOWN });
                    let field = match self.field_clickable(label, vec![square, words, chevron], picker.is_some()) {
                        Some(field) => field,
                        None => self.empty(),
                    };
                    let field = self.fixed(COLOR_FIELD_WIDTH, field);
                    self.push(&mut top, field);
                    if clear.is_some()
                        && let Some(cross) = self.icon_button(ICON_CLOSE, "Clear")
                    {
                        self.push(&mut top, cross);
                    }
                    let top = self.finish(&mut top);
                    self.push(&mut column, top);
                    if let Some(picker) = picker {
                        let panel = self.picker(picker, *value);
                        self.push(&mut column, panel);
                    }
                    Some(self.finish(&mut column))
                }
                Item::Button { label, description, button } => {
                    let mut row = self.row(16.0, true);
                    let style = self.style(&mut row);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    let mut left = self.column(3.0);
                    share_at_least(self.style(&mut left), ROW_TEXT_MIN);
                    self.push(&mut left, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut left, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let left = self.finish(&mut left);
                    self.push(&mut row, left);
                    let end = self.buttons_sized(std::slice::from_ref(button), false, ROW_BUTTON_MIN);
                    self.push(&mut row, end);
                    Some(self.finish(&mut row))
                }
                Item::Choices { label, description, choices } => {
                    let mut column = self.column(8.0);
                    let mut titles = self.column(3.0);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut column, titles);
                    let buttons = self.buttons_sized(choices, true, CHIP_BUTTON_MIN);
                    self.push(&mut column, buttons);
                    Some(self.finish(&mut column))
                }
                Item::Dropdown { label, description, dropdown } => {
                    // Label and description on the left, the field at the end, and the menu floating over items below when open
                    let mut top = self.row(16.0, true);
                    let style = self.style(&mut top);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    let mut titles = self.column(3.0);
                    share_at_least(self.style(&mut titles), ROW_TEXT_MIN);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut top, titles);
                    let field = self.dropdown_field(dropdown);
                    let field = self.fixed(DROPDOWN_WIDTH, field);
                    self.push(&mut top, field);
                    if dropdown.open {
                        let menu = self.dropdown_menu(dropdown);
                        let mut shield = self.row(0.0, false);
                        let sstyle = self.style(&mut shield);
                        set(sstyle, style::POSITION, 1u8);
                        set(sstyle, style::INSET, pixels(44.0));
                        set(sstyle, style::INSET + 8, pixels(0.0));
                        set(sstyle, style::SIZE, pixels(DROPDOWN_WIDTH));
                        set(sstyle, style::FLEX_SHRINK, some(0.0));
                        *(self.b.interactivity_of)(shield.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
                        self.push(&mut shield, menu);
                        let shield = self.finish(&mut shield);
                        self.push(&mut top, shield);
                    }
                    Some(self.finish(&mut top))
                }
                Item::Text { label, description, text, placeholder, active, .. } => {
                    // Label and description over the field (its text or a faint placeholder, a caret while typing)
                    let mut column = self.column(6.0);
                    self.push(&mut column, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut column, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let mut inside = Vec::new();
                    if !text.is_empty() {
                        let mut words = self.column(0.0);
                        let style = self.style(&mut words);
                        set(style, style::FLEX_SHRINK, some(1.0));
                        set(style, style::MIN_WIDTH, 0u64);
                        self.push(&mut words, self.text(TEXT_SMALL_STRONG, text, if *placeholder { Tone::Muted } else { Tone::Plain }));
                        let words = self.finish(&mut words);
                        inside.push(words);
                    }
                    if *active {
                        inside.push(self.caret());
                    }
                    let field = match self.field_clickable(label, inside, *active) {
                        Some(field) => field,
                        None => self.empty(),
                    };
                    self.push(&mut column, field);
                    Some(self.finish(&mut column))
                }
                Item::Note(text) => {
                    let mut column = self.column(0.0);
                    let style = self.style(&mut column);
                    set(style, style::PADDING, pixels(2.0));
                    set(style, style::PADDING + 16, pixels(2.0));
                    self.push(&mut column, self.text(TEXT_SMALL, text, Tone::Muted));
                    Some(self.finish(&mut column))
                }
            }
        }
    }

    /// Not in a card: the search box across the page, then its drop-downs in equal shares, each opening under its field
    unsafe fn search_block(&mut self, search: &Search, dropdowns: &[Dropdown]) -> Element {
        // SAFETY: per [`Ui`]; only builder calls and `share` on spacers built here.
        unsafe {
            let mut column = self.column(8.0);
            let field = self.search(search);
            self.push(&mut column, field);
            if !dropdowns.is_empty() {
                let mut fields = self.row(8.0, false);
                for dropdown in dropdowns {
                    let field = self.dropdown_field(dropdown);
                    let field = self.shared(field);
                    self.push(&mut fields, field);
                }
                if dropdowns.iter().any(|dropdown| dropdown.open) {
                    // Float the open menu absolutely below the filter row so the plugin grid never shifts down.
                    let mut menus = self.row(8.0, false);
                    let style = self.style(&mut menus);
                    set(style, style::POSITION, 1u8);
                    set(style, style::INSET, pixels(44.0));
                    set(style, style::INSET + 8, pixels(0.0));
                    set(style, style::INSET + 24, pixels(0.0));
                    for dropdown in dropdowns {
                        let cell = if dropdown.open {
                            let menu = self.dropdown_menu(dropdown);
                            let mut shield = self.row(0.0, false);
                            share(self.style(&mut shield));
                            *(self.b.interactivity_of)(shield.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
                            self.push(&mut shield, menu);
                            self.finish(&mut shield)
                        } else {
                            let mut spacer = self.div();
                            share(self.style(&mut spacer));
                            self.finish(&mut spacer)
                        };
                        self.push(&mut menus, cell);
                    }
                    let menus = self.finish(&mut menus);
                    self.push(&mut fields, menus);
                }
                let fields = self.finish(&mut fields);
                self.push(&mut column, fields);
            }
            self.finish(&mut column)
        }
    }

    /// `element` in a box `width` wide that keeps its width
    unsafe fn fixed(&self, width: f32, element: Element) -> Element {
        // SAFETY: per [`Ui`]; SIZE is the width and FLEX_SHRINK an option, both on the wrapper's own style.
        unsafe {
            let mut wrapper = self.row(0.0, false);
            let style = self.style(&mut wrapper);
            set(style, style::SIZE, pixels(width));
            set(style, style::FLEX_SHRINK, some(0.0));
            self.push(&mut wrapper, element);
            self.finish(&mut wrapper)
        }
    }

    /// `element` in a box taking an equal share of its row
    unsafe fn shared(&self, element: Element) -> Element {
        // SAFETY: per [`Ui`]; `share` writes the wrapper's own style.
        unsafe {
            let mut wrapper = self.row(0.0, false);
            share(self.style(&mut wrapper));
            self.push(&mut wrapper, element);
            self.finish(&mut wrapper)
        }
    }

    /// The pick (or a faint placeholder) and a chevron. A click toggles the choices. Fills its box.
    unsafe fn dropdown_field(&mut self, dropdown: &Dropdown) -> Element {
        // SAFETY: per [`Ui`]; `share` writes the text column's own style.
        unsafe {
            let mut text = self.column(0.0);
            share(self.style(&mut text));
            let tone = if dropdown.placeholder { Tone::Muted } else { Tone::Plain };
            self.push(&mut text, self.text(TEXT_LABEL, &dropdown.text, tone));
            let text = self.finish(&mut text);
            let chevron = self.icon(if dropdown.open { ICON_CHEVRON_UP } else { ICON_CHEVRON_DOWN });
            match self.field_clickable(&dropdown.text, vec![text, chevron], dropdown.open) {
                Some(field) => field,
                None => self.empty(),
            }
        }
    }

    /// The choices in a rounded list, picked ones tinted in the brand colour and checked. A searchable one has its search
    /// on top and a count of further matches at the bottom.
    unsafe fn dropdown_menu(&mut self, dropdown: &Dropdown) -> Element {
        // SAFETY: per [`Ui`]; the list's look goes on its own style, the search field's on its Clickable's.
        unsafe {
            let mut list = self.column(2.0);
            let style = self.style(&mut list);
            share(style);
            pad(style, 4.0);
            menu_look(style);
            if let Some((search, _)) = &dropdown.search {
                let mut inside = vec![self.icon(ICON_SEARCH)];
                if !search.query.is_empty() {
                    inside.push(self.text(TEXT_SMALL_STRONG, &search.query, Tone::Plain));
                }
                if search.active {
                    inside.push(self.caret());
                }
                if search.query.is_empty() {
                    inside.push(self.text(TEXT_SMALL_STRONG, &search.placeholder, Tone::Muted));
                }
                let active = search.active;
                if let Some(field) = self.clickable_with(&search.placeholder, inside, true, |style| {
                    for (side, value) in [7.0, 8.0, 7.0, 8.0].into_iter().enumerate() {
                        set(style, style::PADDING + side * 8, pixels(value));
                    }
                    field_look(style, active);
                }) {
                    self.push(&mut list, field);
                }
                if dropdown.options.is_empty() {
                    self.push(&mut list, self.text(TEXT_SMALL, "Nothing matches what is typed.", Tone::Muted));
                }
            }
            for option in &dropdown.options {
                let mut text = self.column(0.0);
                share(self.style(&mut text));
                self.push(&mut text, self.text(TEXT_SMALL_STRONG, &option.label, Tone::Plain));
                let mut children = vec![self.finish(&mut text)];
                if option.primary {
                    children.push(self.icon(ICON_CHECK));
                }
                if let Some(choice) = self.choice(&option.label, children, option.primary) {
                    self.push(&mut list, choice);
                }
            }
            if dropdown.more > 0 {
                let more = format!("{} more. Type to narrow them down.", dropdown.more);
                self.push(&mut list, self.text(TEXT_SMALL, &more, Tone::Muted));
            }
            self.finish(&mut list)
        }
    }

    /// An empty element, for a control that couldn't be made
    unsafe fn empty(&self) -> Element {
        // SAFETY: per [`Ui`]; a bare div moved straight into an element.
        unsafe {
            let mut div = self.div();
            self.finish(&mut div)
        }
    }

    unsafe fn div(&self) -> Box<Buf<DIV_SIZE>> {
        let mut div = Buf::<DIV_SIZE>::new();
        // SAFETY: per [`Ui`]; `div` writes DIV_SIZE bytes and only reads the static LOCATION.
        unsafe { (self.b.div)(div.ptr(), &LOCATION) };
        div
    }

    /// `div().flex().flex_col().gap(gap)`
    unsafe fn column(&self, gap: f32) -> Box<Buf<DIV_SIZE>> {
        // SAFETY: per [`Ui`]. Each step moves the div before it into a new DIV_SIZE buffer. A Buf has no drop, so the
        // moved-from ones are only freed as bytes, never used again.
        unsafe {
            let mut a = self.div();
            let mut b = Buf::<DIV_SIZE>::new();
            let mut c = Buf::<DIV_SIZE>::new();
            let mut d = Buf::<DIV_SIZE>::new();
            (self.b.flex)(b.ptr(), a.ptr());
            (self.b.flex_col)(c.ptr(), b.ptr());
            (self.b.gap)(d.ptr(), c.ptr(), gap);
            d
        }
    }

    /// `div().flex().gap(gap)`, its children centred across the row when `center`, else as tall as the row
    unsafe fn row(&self, gap: f32, center: bool) -> Box<Buf<DIV_SIZE>> {
        // SAFETY: per [`Ui`], as in [`Ui::column`]. ALIGN_ITEMS is a byte of the last div's style.
        unsafe {
            let mut a = self.div();
            let mut b = Buf::<DIV_SIZE>::new();
            let mut c = Buf::<DIV_SIZE>::new();
            (self.b.flex)(b.ptr(), a.ptr());
            (self.b.gap)(c.ptr(), b.ptr(), gap);
            if center {
                set(self.style(&mut c), style::ALIGN_ITEMS, style::CENTER);
            }
            c
        }
    }

    /// The div's style, which lives inside it: valid while `div` is
    unsafe fn style(&self, div: &mut Buf<DIV_SIZE>) -> *mut u8 {
        // SAFETY: per [`Ui`]; `div` is a live div built by this Ui.
        unsafe { (self.b.style_of)(div.ptr()) }
    }

    /// Moves `element` into `div`. Only its box is freed here.
    #[allow(clippy::boxed_local, reason = "elements are always built in a box, and this one is spent here")]
    unsafe fn push(&self, div: &mut Buf<DIV_SIZE>, mut element: Element) {
        // SAFETY: per [`Ui`]. The element moves into the div, and a Buf has no drop, so its box frees only bytes.
        unsafe { (self.b.push_child)(div.ptr(), element.ptr()) };
    }

    /// Moves `div` into an element. Callers never touch `div` again.
    unsafe fn finish(&self, div: &mut Buf<DIV_SIZE>) -> Element {
        let mut element = Buf::<ANY_SIZE>::new();
        // SAFETY: per [`Ui`]; writes ANY_SIZE bytes, and every caller drops `div` unused after this.
        unsafe { (self.b.div_into_any)(element.ptr(), div.ptr(), &LOCATION) };
        element
    }

    /// A themed card holding `items` in a column, as `look` says
    unsafe fn card(&self, items: Vec<Element>, look: Look) -> Element {
        // SAFETY: per [`Ui`]. The card's style starts at its base and CARD_PADDED is a flag byte inside CARD_SIZE. Each
        // item and divider is moved into the card.
        unsafe {
            let mut card = Buf::<CARD_SIZE>::new();
            (self.b.card_new)(card.ptr());
            let base = card.ptr();
            *base.add(CARD_PADDED) = 1;
            set(base, style::DISPLAY, 1u8);
            set(base, style::DIRECTION, if look.reverse_paint { style::COLUMN_REVERSE } else { 1u8 });
            let gap = look.gap.unwrap_or(ITEM_GAP);
            set(base, style::GAP, pixels(gap));
            set(base, style::GAP + 8, pixels(gap));
            pad(base, CARD_PADDING);
            if look.shared {
                share(base);
            }
            if look.dim {
                set(base, style::OPACITY, some(DIMMED));
            }
            if let Some(width) = look.width {
                set(base, style::SIZE, pixels(width));
                set(base, style::FLEX_SHRINK, some(0.0));
            }
            let mut entries = Vec::with_capacity(if look.dividers { items.len() * 2 } else { items.len() });
            for (index, item) in items.into_iter().enumerate() {
                if look.dividers && index > 0 {
                    let mut divider = Buf::<DIVIDER_SIZE>::new();
                    (self.b.divider_new)(divider.ptr());
                    let mut element = Buf::<ANY_SIZE>::new();
                    (self.b.divider_into_any)(element.ptr(), divider.ptr(), &LOCATION);
                    entries.push(element);
                }
                entries.push(item);
            }
            if look.reverse_paint {
                entries.reverse();
            }
            for mut entry in entries {
                (self.b.card_push)(card.ptr(), entry.ptr());
            }
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.card_into_any)(element.ptr(), card.ptr(), &LOCATION);
            element
        }
    }

    /// A SharedString holding a copy of `text`
    unsafe fn shared_string(&self, text: &str) -> Box<Buf<SHARED_STRING_SIZE>> {
        let mut string = Buf::<SHARED_STRING_SIZE>::new();
        // SAFETY: per [`Ui`]; the builder copies `text.len()` bytes out of `text`, which outlives the call.
        unsafe { (self.b.shared_string)(string.ptr(), text.as_ptr(), text.len()) };
        string
    }

    /// A mana Text of `variant` in `tone`
    unsafe fn text(&self, variant: u16, text: &str, tone: Tone) -> Element {
        // SAFETY: per [`Ui`]; the Text's style sits at TEXT_STYLE inside its TEXT_SIZE buffer.
        unsafe {
            let mut string = self.shared_string(text);
            let mut value = Buf::<TEXT_SIZE>::new();
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.text_new)(value.ptr(), variant, string.ptr(), &LOCATION);
            let style = value.ptr().add(TEXT_STYLE);
            match tone_color(tone) {
                Some(hsl) => {
                    #[cfg(not(windows))]
                    set(value.ptr(), TEXT_COLOR_MODE, TEXT_COLOR_INHERIT);
                    color(style, hsl);
                }
                None if tone == Tone::Muted => set(style, style::OPACITY, some(MUTED)),
                None => {}
            }
            (self.b.text_into_any)(element.ptr(), value.ptr(), &LOCATION);
            element
        }
    }

    /// The next control's number, id and callback box, or None once they run out
    fn control(&mut self) -> Option<(&'static str, &'static RcBox)> {
        let index = self.next;
        let (ids, boxes) = (CONTROL_IDS.get()?, BOXES.get()?);
        let found = (ids.get(index).copied()?, boxes.get(index)?);
        self.next += 1;
        Some(found)
    }

    /// A small rounded tag: `text` in its tone's colour on a faint wash of it
    unsafe fn pill(&self, text: &str, tone: Tone) -> Element {
        // SAFETY: per [`Ui`]; all fields of the pill's own style. The zeroed 0x30 bytes end where PADDING starts.
        unsafe {
            let mut pill = self.row(0.0, true);
            let style = self.style(&mut pill);
            set(style, style::PADDING, pixels(2.0));
            set(style, style::PADDING + 8, pixels(6.0));
            set(style, style::PADDING + 16, pixels(2.0));
            set(style, style::PADDING + 24, pixels(6.0));
            for corner in 0..4 {
                set(style, style::CORNER_RADII + corner * 8, pixels(4.0));
            }
            if let Some([h, s, l]) = tone_color(tone) {
                set(style, style::BACKGROUND, 0u64);
                set(style, style::BACKGROUND + 8, [h, s, l, 0.16f32]);
                std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
            }
            set(style, style::FLEX_SHRINK, some(0.0));
            self.push(&mut pill, self.text(TEXT_TAG, text, tone));
            self.finish(&mut pill)
        }
    }

    /// The theme's icon colour word, from the theme Discord is drawing with
    unsafe fn icon_color(&self) -> Option<u32> {
        if self.app == 0 {
            return None;
        }
        // SAFETY: per [`Ui`]; `app` is the App Discord is drawing with. theme_of returns its live theme, the tag and
        // pointer at 0x10 and 0x18 lie inside it as measured, and the colour word is checked readable before it is read.
        unsafe {
            let theme = (self.b.theme_of)(self.app as *mut u8);
            if theme.is_null() {
                return None;
            }
            let tag = std::ptr::read_unaligned(theme.add(0x10) as *const usize);
            let at = std::ptr::read_unaligned(theme.add(0x18) as *const usize);
            let colors = match tag {
                0 => at,
                1 => at + THEME_REF_ALT_OFFSET,
                _ => at + 0x10,
            };
            if colors == 0 || !crate::settings::readable(colors + THEME_ICON_COLOR, 4) {
                return None;
            }
            Some(std::ptr::read_unaligned((colors + THEME_ICON_COLOR) as *const u32))
        }
    }

    /// One of Discord's icons, in the theme's icon colour
    unsafe fn icon(&self, icon_id: u16) -> Element {
        // SAFETY: per [`Ui`]. The icon is plain data: its tag, scale, colour, id and a flag byte at 0x3b, all inside
        // ICON_SIZE. The id is this build's number for the icon, so it stays inside Discord's set.
        unsafe {
            let Some(icon_id) = native_map::icon_number(icon_id) else { return self.empty() };
            // Discord's light grey (`#b5bac1`) when the theme can't be read
            let color = self.icon_color().unwrap_or(0xb5ba_c1ff);
            let mut icon = Buf::<ICON_SIZE>::new();
            let base = icon.ptr();
            set(base, 0, 2u64);
            set(base, ICON_SCALE, 3u32);
            set(base, ICON_COLOR, color);
            set(base, ICON_ID, icon_id);
            *base.add(0x3b) = 1;
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.icon_into_any)(element.ptr(), icon.ptr(), &LOCATION);
            element
        }
    }

    /// Discord's bare clickable area, holding `children` in a row and using the next control. `grow` takes the rest of
    /// the row.
    unsafe fn clickable(&mut self, label: &str, children: Vec<Element>, grow: bool, padding: f32) -> Option<Element> {
        // SAFETY: per [`Ui`]; `pad` writes the Clickable's own style.
        unsafe { self.clickable_with(label, children, grow, |style| pad(style, padding)) }
    }

    /// A drop-down's field: a Clickable with the look of a field, `[top, right, bottom, left]` padding
    unsafe fn field_clickable(&mut self, label: &str, children: Vec<Element>, active: bool) -> Option<Element> {
        // SAFETY: per [`Ui`]; the closure writes padding and the field look on the Clickable's own style.
        unsafe {
            self.clickable_with_hover(label, children, true, Some([0.0, 0.0, 1.0, 0.05]), |style| {
                for (side, value) in [9.0, 10.0, 9.0, 12.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                field_look(style, active);
            })
        }
    }

    /// One of a drop-down's choices: a Clickable across the list, washed in the brand colour when `picked`
    unsafe fn choice(&mut self, label: &str, children: Vec<Element>, picked: bool) -> Option<Element> {
        let hover = if picked {
            let [h, s, l] = BRAND;
            [h, s, l, 0.24]
        } else {
            [0.0, 0.0, 1.0, 0.09]
        };
        // SAFETY: per [`Ui`]; the closure writes the Clickable's own style. The zeroed 0x30 bytes end where PADDING
        // starts.
        unsafe {
            self.clickable_with_hover(label, children, true, Some(hover), |style| {
                for (side, value) in [7.0, 8.0, 7.0, 10.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(4.0));
                }
                if picked {
                    let [h, s, l] = BRAND;
                    set(style, style::BACKGROUND, 0u64);
                    set(style, style::BACKGROUND + 8, [h, s, l, 0.16f32]);
                    std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
                }
            })
        }
    }

    /// Attaches a native GPUI `hover_style` background tint to `div`, allocated with Discord's `__rust_alloc`.
    unsafe fn set_hover_bg(&self, div: *mut u8, bg: [f32; 4]) {
        type DiscordAlloc = unsafe extern "C" fn(usize, usize) -> *mut u8;
        let alloc_addr = DISCORD_ALLOC.load(Ordering::Relaxed);
        let hover_offset = HOVER_STYLE_OFFSET.load(Ordering::Relaxed);
        if alloc_addr == 0 || hover_offset == 0 {
            return;
        }
        // SAFETY: per [`Ui`]. `DEFAULT_STYLE` snapshots a fresh `StyleRefinement::default()` (pure scalar fields, zero
        // owned heap pointers). `DISCORD_ALLOC` is Discord's own `__rust_alloc`, matching GPUI's drop deallocator, and
        // `hover_offset` is `Interactivity::hover_style` resolved from `Interactivity::new` during `prepare()`.
        unsafe {
            let template = DEFAULT_STYLE.get_or_init(|| {
                let mut fresh = self.div();
                let mut bytes = [0u8; STYLE_REFINEMENT_SIZE];
                std::ptr::copy_nonoverlapping((self.b.style_of)(fresh.ptr()), bytes.as_mut_ptr(), STYLE_REFINEMENT_SIZE);
                bytes
            });
            let interactivity = (self.b.interactivity_of)(div);
            let hover_slot = interactivity.add(hover_offset) as *mut *mut u8;
            let existing = std::ptr::read_unaligned(hover_slot);
            let target = if !existing.is_null() {
                existing
            } else {
                let alloc: DiscordAlloc = std::mem::transmute(alloc_addr);
                let slot = alloc(STYLE_REFINEMENT_SIZE, 8);
                if slot.is_null() {
                    return;
                }
                std::ptr::copy_nonoverlapping(template.as_ptr(), slot, STYLE_REFINEMENT_SIZE);
                std::ptr::write_unaligned(hover_slot, slot);
                slot
            };
            set(target, style::BACKGROUND, 0u64);
            set(target, style::BACKGROUND + 8, bg);
            std::ptr::write_bytes(target.add(style::BACKGROUND + 0x18), 0, 0x30);
        }
    }

    /// A Clickable using the next control, `children` centred in a row 8 px apart, styled by `look` (padding at least)
    unsafe fn clickable_with(&mut self, label: &str, children: Vec<Element>, grow: bool, look: impl FnOnce(*mut u8)) -> Option<Element> {
        // SAFETY: forwards to `clickable_with_hover` with no hover override.
        unsafe { self.clickable_with_hover(label, children, grow, None, look) }
    }

    /// Like [`Ui::clickable_with`], additionally applying a native GPUI `hover_style` background when `hover_bg` is set.
    unsafe fn clickable_with_hover(
        &mut self,
        label: &str,
        children: Vec<Element>,
        grow: bool,
        hover_bg: Option<[f32; 4]>,
        look: impl FnOnce(*mut u8),
    ) -> Option<Element> {
        let vtable = BUTTON_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. The Clickable's div and callback slot lie inside CLICKABLE_SIZE as measured, and the slot
        // takes an `Rc<dyn Fn>` made of one of our never-freed boxes and its vtable. `look` writes the div's style.
        unsafe {
            let mut label = self.shared_string(label);
            let mut clickable = Buf::<CLICKABLE_SIZE>::new();
            (self.b.clickable_new)(clickable.ptr(), id.as_ptr(), id.len(), label.ptr());
            let div = clickable.ptr().add(CLICKABLE_DIV);
            let style = (self.b.style_of)(div);
            set(style, style::DISPLAY, 1u8);
            set(style, style::ALIGN_ITEMS, style::CENTER);
            set(style, style::GAP, pixels(8.0));
            set(style, style::GAP + 8, pixels(8.0));
            if grow {
                share(style);
            } else {
                set(style, style::FLEX_SHRINK, some(0.0));
            }
            look(style);
            if let Some(bg) = hover_bg {
                self.set_hover_bg(div, bg);
            }
            for mut child in children {
                (self.b.push_child)(div, child.ptr());
            }
            let callback = clickable.ptr().add(CLICKABLE_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.clickable_into_any)(element.ptr(), clickable.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// One of Discord's icons as a button with no text (a plugin's settings gear, a close cross)
    unsafe fn icon_button(&mut self, icon_id: u16, label: &str) -> Option<Element> {
        // SAFETY: per [`Ui`]; padding and rounded corners go on the Clickable's own style.
        unsafe {
            let icon = self.icon(icon_id);
            self.clickable_with_hover(label, vec![icon], false, Some([0.0, 0.0, 1.0, 0.09]), |style| {
                pad(style, 6.0);
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
                }
            })
        }
    }

    /// A rounded `size`-pixel square of `rgb` (`0xRRGGBB`). None draws an empty outlined square.
    unsafe fn square(&self, rgb: Option<u32>, size: f32, picked: bool) -> Element {
        // SAFETY: per [`Ui`]; `paint_square` writes the square's own style.
        unsafe {
            let mut square = self.div();
            let style = self.style(&mut square);
            paint_square(style, rgb, size, picked);
            self.finish(&mut square)
        }
    }

    /// A colour to pick: a small square that is a control, outlined in white when it is the colour set
    unsafe fn swatch(&mut self, label: &str, rgb: u32, picked: bool) -> Option<Element> {
        // SAFETY: per [`Ui`]; `paint_square` writes the Clickable's own style.
        unsafe {
            self.clickable_with(label, Vec::new(), false, |style| {
                paint_square(style, Some(rgb), 24.0, picked);
            })
        }
    }

    /// Laid out like a browser's picker: the shade square, then eyedropper, colour and hue bar, then the numbers with the
    /// RGB/HSL/hex switch, then swatches. Controls go in that order, matching [`Page::controls`].
    unsafe fn picker(&mut self, picker: &Picker, value: Option<u32>) -> Element {
        // SAFETY: per [`Ui`]; each `set`, `gradient` and `paint_square` writes the style of a div or Clickable built here.
        // The zeroed 0x30 bytes end where PADDING starts.
        unsafe {
            let width = PICKER_CELL * picker.columns as f32;
            let mut panel = self.column(10.0);
            let style = self.style(&mut panel);
            pad(style, 12.0);
            field_look(style, false);
            set(style, style::SIZE, pixels(width + 24.0));
            set(style, style::FLEX_SHRINK, some(0.0));

            let square = self.picker_square(picker);
            self.push(&mut panel, square);

            // The eyedropper (Windows only; on Linux skip rendering while still claiming its catalog control slot)
            let mut middle = self.row(8.0, true);
            #[cfg(windows)]
            {
                let dropper = self.icon(ICON_EYEDROPPER);
                let dropping = picker.dropping;
                if let Some(button) = self.clickable_with("Pick a colour from the screen", vec![dropper], false, |style| {
                    pad(style, 4.0);
                    for corner in 0..4 {
                        set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
                    }
                    if dropping {
                        let [h, s, l] = BRAND;
                        set(style, style::BACKGROUND, 0u64);
                        set(style, style::BACKGROUND + 8, [h, s, l, 0.3f32]);
                        std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
                    }
                }) {
                    self.push(&mut middle, button);
                }
            }
            #[cfg(not(windows))]
            {
                let _ = self.control();
            }
            let mut circle = self.div();
            let style = self.style(&mut circle);
            paint_square(style, value, 28.0, false);
            for corner in 0..4 {
                set(style, style::CORNER_RADII + corner * 8, pixels(14.0));
            }
            let circle = self.finish(&mut circle);
            self.push(&mut middle, circle);
            let mut bar = self.row(0.0, false);
            set(self.style(&mut bar), style::FLEX_SHRINK, some(0.0));
            let count = picker.hues.len();
            let slice = (width - 76.0) / count.max(1) as f32;
            for (index, hue) in picker.hues.iter().enumerate() {
                let end = picker.hues.get(index + 1).map_or(picker.hues[0].rgb, |next| next.rgb);
                let (first, last, picked) = (index == 0, index + 1 == count, hue.picked);
                let name = format!("Hue {}", index * 360 / count.max(1));
                if let Some(cell) = self.clickable_with(&name, Vec::new(), false, |style| {
                    set(style, style::SIZE, pixels(slice));
                    set(style, style::SIZE + 8, pixels(14.0));
                    gradient(style, 90.0, hsla(hue.rgb), hsla(end));
                    // Rounded ends, like a slider's track
                    if first {
                        set(style, style::CORNER_RADII, pixels(7.0));
                        set(style, style::CORNER_RADII + 24, pixels(7.0));
                    }
                    if last {
                        set(style, style::CORNER_RADII + 8, pixels(7.0));
                        set(style, style::CORNER_RADII + 16, pixels(7.0));
                    }
                    if picked {
                        ring(style, 2.0, false);
                    }
                }) {
                    self.push(&mut bar, cell);
                }
            }
            let bar = self.finish(&mut bar);
            self.push(&mut middle, bar);
            let middle = self.finish(&mut middle);
            self.push(&mut panel, middle);

            // The numbers, each over its label, then the switch between RGB, HSL and hex
            let mut numbers = self.row(8.0, false);
            for field in &picker.fields {
                // The column stretches its children across, so the field is as wide as its share of the row
                let mut cell = self.column(4.0);
                share(self.style(&mut cell));
                let mut inside = vec![self.text(TEXT_SMALL_STRONG, &field.text, Tone::Plain)];
                if field.active {
                    inside.push(self.caret());
                }
                let active = field.active;
                if let Some(input) = self.clickable_with(&field.label, inside, false, |style| {
                    for (side, value) in [6.0, 8.0, 6.0, 8.0].into_iter().enumerate() {
                        set(style, style::PADDING + side * 8, pixels(value));
                    }
                    set(style, style::JUSTIFY, style::CENTER);
                    field_look(style, active);
                }) {
                    self.push(&mut cell, input);
                }
                let mut under = self.row(0.0, false);
                set(self.style(&mut under), style::JUSTIFY, style::CENTER);
                self.push(&mut under, self.text(TEXT_TAG, &field.label, Tone::Muted));
                let under = self.finish(&mut under);
                self.push(&mut cell, under);
                let cell = self.finish(&mut cell);
                self.push(&mut numbers, cell);
            }
            if let Some(mode) = self.icon_button(ICON_ARROWS_UP_DOWN, "Switch between RGB, HSL and hex") {
                self.push(&mut numbers, mode);
            }
            let numbers = self.finish(&mut numbers);
            self.push(&mut panel, numbers);
            if picker.dropping {
                self.push(&mut panel, self.text(TEXT_SMALL, "Click anywhere in Discord to take its colour. Esc puts the eyedropper away.", Tone::Brand));
            }

            let mut presets = self.row(6.0, false);
            set(self.style(&mut presets), style::WRAP, 1u8);
            for preset in &picker.presets {
                let name = format!("#{:06x}", preset.rgb);
                if let Some(square) = self.swatch(&name, preset.rgb, preset.picked) {
                    self.push(&mut presets, square);
                }
            }
            let presets = self.finish(&mut presets);
            self.push(&mut panel, presets);
            self.finish(&mut panel)
        }
    }

    /// The picker's square: white to the hue left to right, then clear to black top to bottom over it, and over both
    /// the cells, each a colour to pick (a ring marks the one nearest the colour set)
    unsafe fn picker_square(&mut self, picker: &Picker) -> Element {
        // SAFETY: per [`Ui`]; `sized` and `gradient` write the base row's and shade column's styles, and each cell's
        // closure its own Clickable's.
        unsafe {
            let columns = picker.columns.max(1);
            let rows = picker.cells.len().div_ceil(columns);
            let (width, height) = (PICKER_CELL * columns as f32, PICKER_CELL * rows as f32);
            let sized = |style: *mut u8| {
                set(style, style::SIZE, pixels(width));
                set(style, style::SIZE + 8, pixels(height));
                set(style, style::FLEX_SHRINK, some(0.0));
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
                }
            };
            let mut base = self.row(0.0, false);
            let style = self.style(&mut base);
            sized(style);
            gradient(style, 90.0, [0.0, 0.0, 1.0, 1.0], [f32::from(picker.hue) / 360.0, 1.0, 0.5, 1.0]);
            let mut shade = self.column(0.0);
            let style = self.style(&mut shade);
            sized(style);
            gradient(style, 180.0, [0.0, 0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
            for line in picker.cells.chunks(columns) {
                let mut row = self.row(0.0, false);
                for cell in line {
                    let (picked, light) = (cell.picked, hsl(cell.rgb)[2] > 0.6);
                    let name = format!("#{:06x}", cell.rgb);
                    if let Some(element) = self.clickable_with(&name, Vec::new(), false, |style| {
                        set(style, style::SIZE, pixels(PICKER_CELL));
                        set(style, style::SIZE + 8, pixels(PICKER_CELL));
                        if picked {
                            ring(style, PICKER_CELL / 2.0, light);
                        }
                    }) {
                        self.push(&mut row, element);
                    }
                }
                let row = self.finish(&mut row);
                self.push(&mut shade, row);
            }
            let shade = self.finish(&mut shade);
            self.push(&mut base, shade);
            self.finish(&mut base)
        }
    }

    /// A rounded field with a search icon, its text or a faint placeholder, a caret while it takes keys, and a cross
    /// that empties it. Clicking the field sends keys to it.
    unsafe fn search(&mut self, search: &Search) -> Element {
        // SAFETY: per [`Ui`]; padding and the field look go on the field row's own style.
        unsafe {
            let mut field = self.row(8.0, true);
            let style = self.style(&mut field);
            set(style, style::PADDING, pixels(5.0));
            set(style, style::PADDING + 8, pixels(8.0));
            set(style, style::PADDING + 16, pixels(5.0));
            set(style, style::PADDING + 24, pixels(12.0));
            field_look(style, search.active);

            let mut inside = vec![self.icon(ICON_SEARCH)];
            if !search.query.is_empty() {
                inside.push(self.text(TEXT_LABEL, &search.query, Tone::Plain));
            }
            if search.active {
                inside.push(self.caret());
            }
            if search.query.is_empty() {
                inside.push(self.text(TEXT_LABEL, &search.placeholder, Tone::Muted));
            }
            if let Some(clickable) = self.clickable(&search.placeholder, inside, true, 4.0) {
                self.push(&mut field, clickable);
            }
            if search.clear
                && let Some(clear) = self.icon_button(ICON_CLOSE, "Clear search")
            {
                self.push(&mut field, clear);
            }
            self.finish(&mut field)
        }
    }

    /// A thin upright bar in the brand colour where the next key goes
    unsafe fn caret(&self) -> Element {
        // SAFETY: per [`Ui`]; size and background go on the caret's own style. The zeroed 0x30 bytes end where PADDING
        // starts.
        unsafe {
            let mut caret = self.div();
            let style = self.style(&mut caret);
            set(style, style::SIZE, pixels(2.0));
            set(style, style::SIZE + 8, pixels(18.0));
            set(style, style::FLEX_SHRINK, some(0.0));
            let [h, s, l] = BRAND;
            set(style, style::BACKGROUND, 0u64);
            set(style, style::BACKGROUND + 8, [h, s, l, 1.0f32]);
            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
            self.finish(&mut caret)
        }
    }

    /// Discord's switch on its own, with no label
    unsafe fn bare_switch(&mut self, on: bool) -> Option<Element> {
        let vtable = SWITCH_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. The callback slot lies inside SWITCH_SIZE and takes one of our never-freed boxes and its
        // vtable. `id` is a leaked string, so it outlives the switch.
        unsafe {
            let mut switch = Buf::<SWITCH_SIZE>::new();
            (self.b.switch_new)(switch.ptr(), id.as_ptr(), id.len(), on);
            let callback = switch.ptr().add(SWITCH_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.switch_into_any)(element.ptr(), switch.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// Discord's settings switch row: label and description, with the switch at the end
    #[cfg(windows)]
    unsafe fn switch(&mut self, label: &str, description: &str, on: bool) -> Option<Element> {
        let vtable = SWITCH_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. Label and description each move the switch before them into a new SWITCH_SIZE buffer,
        // and the callback goes into the last one, as in [`Ui::bare_switch`].
        unsafe {
            let mut first = Buf::<SWITCH_SIZE>::new();
            let mut second = Buf::<SWITCH_SIZE>::new();
            let mut third = Buf::<SWITCH_SIZE>::new();
            (self.b.switch_new)(first.ptr(), id.as_ptr(), id.len(), on);
            let mut label = self.shared_string(label);
            (self.b.switch_label)(second.ptr(), first.ptr(), label.ptr());
            let finished = if description.is_empty() {
                &mut second
            } else {
                let mut description = self.shared_string(description);
                (self.b.switch_description)(third.ptr(), second.ptr(), description.ptr());
                &mut third
            };
            let callback = finished.ptr().add(SWITCH_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.switch_into_any)(element.ptr(), finished.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// Discord's settings switch row on Phoenix 2.0: `leyline::hosted::Switch` embeds a `SWITCH_FIELD_SIZE`-byte
    /// `Field` at offset 0, and `switch_label` / `switch_description` transform that inner `Field`.
    #[cfg(not(windows))]
    unsafe fn switch(&mut self, label: &str, description: &str, on: bool) -> Option<Element> {
        let vtable = SWITCH_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        // SAFETY: per [`Ui`]. `switch_new` initializes SWITCH_SIZE bytes with its inner Field in 0..SWITCH_FIELD_SIZE;
        // `switch_label` and `switch_description` move that Field into a new SWITCH_FIELD_SIZE buffer which is copied
        // back over the switch's start before writing the callback at SWITCH_CALLBACK.
        unsafe {
            let mut switch = Buf::<SWITCH_SIZE>::new();
            (self.b.switch_new)(switch.ptr(), id.as_ptr(), id.len(), on);
            let mut field_in = Buf::<SWITCH_FIELD_SIZE>::new();
            std::ptr::copy_nonoverlapping(switch.ptr(), field_in.ptr(), SWITCH_FIELD_SIZE);
            let mut field_labeled = Buf::<SWITCH_FIELD_SIZE>::new();
            let mut label = self.shared_string(label);
            (self.b.switch_label)(field_labeled.ptr(), field_in.ptr(), label.ptr());
            let mut field_described = Buf::<SWITCH_FIELD_SIZE>::new();
            let field_out = if description.is_empty() {
                field_labeled.ptr()
            } else {
                let mut description = self.shared_string(description);
                (self.b.switch_description)(field_described.ptr(), field_labeled.ptr(), description.ptr());
                field_described.ptr()
            };
            std::ptr::copy_nonoverlapping(field_out, switch.ptr(), SWITCH_FIELD_SIZE);
            let callback = switch.ptr().add(SWITCH_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.switch_into_any)(element.ptr(), switch.ptr(), &LOCATION);
            Some(element)
        }
    }

    /// Consistent, proportional button built on Discord's `Clickable`: uniform 34 px height, 8 px rounded corners,
    /// crisp border, centred label, and a minimum width that keeps every button across rows and headers aligned.
    unsafe fn button_sized(&mut self, label: &str, primary: bool, min_width: f32) -> Option<Element> {
        let hover = if primary {
            let [h, s, l] = BLURPLE;
            [h, s, (l - 0.07).max(0.0), 1.0f32]
        } else {
            [0.0f32, 0.0, 1.0, 0.13]
        };
        // SAFETY: per [`Ui`]; every field written lies inside the Clickable's `StyleRefinement` as measured.
        unsafe {
            let text = self.text(TEXT_SMALL_STRONG, label, Tone::Plain);
            self.clickable_with_hover(label, vec![text], false, Some(hover), |style| {
                set(style, style::SIZE + 8, pixels(BUTTON_HEIGHT));
                set(style, style::MIN_WIDTH, pixels(min_width));
                set(style, style::JUSTIFY, style::CENTER);
                for (side, value) in [0.0, 14.0, 0.0, 14.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                for corner in 0..4 {
                    set(style, style::CORNER_RADII + corner * 8, pixels(8.0));
                }
                for side in 0..4 {
                    set(style, style::BORDER_WIDTHS + side * 8, pixels(1.0));
                }
                let (bg, border) = if primary {
                    let [h, s, l] = BLURPLE;
                    ([h, s, l, 1.0f32], [h, s, (l + 0.06).min(1.0), 0.45f32])
                } else {
                    ([0.0f32, 0.0, 1.0, 0.07], [0.0f32, 0.0, 1.0, 0.14])
                };
                set(style, style::BACKGROUND, 0u64);
                set(style, style::BACKGROUND + 8, bg);
                std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
                set(style, style::BORDER_COLOR, 1u32);
                set(style, style::BORDER_COLOR + 4, border);
            })
        }
    }
}

/// The action of control `control` on the open page, from the cache the page was drawn from
fn control_action(control: usize) -> Option<Action> {
    let index = open_entry()?;
    let cache = take(&CACHE)?;
    let cached = cache.as_ref().filter(|cached| cached.entry == index)?;
    cached.page.control(control).map(|found| found.action())
}

/// The look of a field (the search box, a drop-down's field and its list): darker than the page, rounded, a thin
/// border, in the brand colour while it is in use
///
/// # Safety
/// As [`set`].
unsafe fn field_look(style: *mut u8, active: bool) {
    // SAFETY: radii, background and border are measured fields of the caller's style. The zeroed 0x30 bytes end
    // where PADDING starts.
    unsafe {
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(8.0));
        }
        set(style, style::BACKGROUND, 0u64);
        set(style, style::BACKGROUND + 8, [0.0f32, 0.0, 0.0, 0.22]);
        std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(1.0));
        }
        let [h, s, l] = BRAND;
        let border = if active { [h, s, l, 0.9f32] } else { [0.0f32, 0.0, 1.0, 0.08] };
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, border);
    }
}

/// Opaque dark surface for floating dropdown menus so underlying cards never bleed through
///
/// # Safety
/// As [`set`].
unsafe fn menu_look(style: *mut u8) {
    // SAFETY: radii, background and border are measured fields of the caller's style.
    unsafe {
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(8.0));
        }
        set(style, style::BACKGROUND, 0u64);
        set(style, style::BACKGROUND + 8, [0.63f32, 0.08, 0.11, 0.99]);
        std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(1.0));
        }
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, [0.0f32, 0.0, 1.0, 0.14]);
    }
}

/// `0xRRGGBB` as gpui's `h s l a`, opaque
fn hsla(rgb: u32) -> [f32; 4] {
    let [h, s, l] = hsl(rgb);
    [h, s, l, 1.0]
}

/// `angle` is in CSS degrees (90 runs left to right, 180 top to bottom), colours are `h s l a` in 0..1. gpui's
/// `Background` holds a tag (1 = linear gradient), colour space (0 = sRGB), an unused solid colour, the angle, then two
/// stops of colour and position (0 and 1), as the quad shader's reflection names them in this build.
///
/// # Safety
/// As [`set`].
unsafe fn gradient(style: *mut u8, angle: f32, from: [f32; 4], to: [f32; 4]) {
    // SAFETY: the Background field runs from BACKGROUND to PADDING, and every offset here lands inside it as
    // the quad shader's reflection lays it out.
    unsafe {
        set(style, style::BACKGROUND, style::LINEAR_GRADIENT);
        set(style, style::BACKGROUND + 4, 0u32);
        set(style, style::BACKGROUND + 8, [0.0f32; 4]);
        set(style, style::BACKGROUND + style::GRADIENT_ANGLE, angle);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS, from);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 16, 0.0f32);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 20, to);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 36, 1.0f32);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 40, 0u32);
    }
}

/// A ring around a picked cell: rounded to `radius`, white, or dark over a light colour
///
/// # Safety
/// As [`set`].
unsafe fn ring(style: *mut u8, radius: f32, dark: bool) {
    // SAFETY: radii, border widths and border colour are measured fields of the caller's style.
    unsafe {
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(radius));
        }
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(2.0));
        }
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, if dark { [0.0f32, 0.0, 0.0, 0.75] } else { [0.0f32, 0.0, 1.0, 1.0] });
    }
}

/// `0xRRGGBB` as gpui's `h s l` in 0..1
fn hsl(rgb: u32) -> [f32; 3] {
    let [r, g, b] = [(rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff].map(|channel| channel as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if (max - min).abs() < f32::EPSILON {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

/// Styles a square of colour: its size, rounded corners, the colour (or nothing) and a border, white when `picked`
///
/// # Safety
/// As [`set`].
unsafe fn paint_square(style: *mut u8, rgb: Option<u32>, size: f32, picked: bool) {
    // SAFETY: size, radii, background and border are measured fields of the caller's style. The zeroed 0x30
    // bytes end where PADDING starts.
    unsafe {
        set(style, style::SIZE, pixels(size));
        set(style, style::SIZE + 8, pixels(size));
        set(style, style::FLEX_SHRINK, some(0.0));
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
        }
        if let Some(rgb) = rgb {
            let [h, s, l] = hsl(rgb);
            set(style, style::BACKGROUND, 0u64);
            set(style, style::BACKGROUND + 8, [h, s, l, 1.0f32]);
            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
        }
        let width = if picked { 2.0 } else { 1.0 };
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(width));
        }
        let border = if picked { [0.0f32, 0.0, 1.0, 1.0] } else { [0.0f32, 0.0, 1.0, 0.16] };
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, border);
    }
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

/// How tall a popup is drawn, at most, so the grid can leave room for it under its last row
fn estimated_height(popup: &Popup) -> f32 {
    let item = |item: &Item| -> f32 {
        match item {
            Item::Switch { description, .. } if description.is_empty() => 40.0,
            Item::Switch { .. } | Item::Button { .. } | Item::Warning { .. } => 60.0,
            Item::Color { picker, .. } => 64.0 + picker.as_ref().map_or(0.0, |picker| 320.0 + 30.0 * (picker.presets.len() / 10) as f32),
            Item::Choices { choices, .. } => 64.0 + 40.0 * (choices.len().saturating_sub(1) / 3) as f32,
            Item::Dropdown { dropdown, .. } => {
                48.0 + if dropdown.open { 8.0 + 34.0 * (dropdown.options.len() + 2 * usize::from(dropdown.search.is_some())) as f32 } else { 0.0 }
            }
            Item::Text { text, .. } => 64.0 + 22.0 * (text.chars().count() / 50) as f32,
            Item::Note(text) => 20.0 * (1 + text.chars().count() / 60) as f32,
        }
    };
    let items: f32 = popup.items.iter().map(|entry| item(entry) + 2.0 * ITEM_GAP + 1.0).sum();
    // Generous: text wraps more than counted, and a panel cut off at the end of the page can't be scrolled to
    (2.0 * CARD_PADDING + 56.0 + items) * 1.25 + 48.0
}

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
fn drain_pending_paste() {
    let text = take(&PENDING_PASTE).and_then(|mut slot| slot.take());
    if let Some(text) = text
        && SEARCHING.load(Ordering::Relaxed)
    {
        type_text(text.lines().next().unwrap_or_default());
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
fn resolve_linux_input_rvas(image: &Image<'_>, cached_wl: Option<u32>, cached_x11: Option<u32>) -> (Option<u32>, Option<u32>) {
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
unsafe fn install_linux_input_hooks(image: &Image<'_>, base: usize, wl_rva: Option<u32>, x11_rva: Option<u32>, log: &Log) {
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
fn dismiss_open_overlays() -> bool {
    let changed = {
        let Some(mut view) = take(&VIEW) else { return false };
        if view.dropdown.is_some() {
            view.dropdown = None;
            view.finding = false;
            view.find.clear();
            SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
            true
        } else if view.settings.is_some() {
            view.settings = None;
            view.picker = None;
            view.editing = None;
            SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
            DROPPING.store(false, Ordering::Relaxed);
            true
        } else {
            false
        }
    };
    if changed {
        invalidate();
        redraw_outside_a_frame();
    }
    changed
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
                                    type_text(&clean);
                                }
                            }
                        }
                    }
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

/// Ctrl+V: the clipboard's text, up to its first line, goes into the search box.
/// On Linux, reading the clipboard runs off the UI thread so Discord's own clipboard selection never deadlocks.
#[cfg(windows)]
fn paste() {
    let text = clipboard_text();
    type_text(text.lines().next().unwrap_or_default());
}

#[cfg(target_os = "linux")]
fn paste() {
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
fn clipboard_text() -> String {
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
fn clipboard_text() -> String {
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

/// Several characters at once (a paste): typed in one go, drawn once
#[cfg(any(windows, target_os = "linux"))]
fn type_text(text: &str) {
    let Some(paths) = PATHS.get() else { return };
    let changed = {
        let Some(mut view) = take(&VIEW) else { return };
        let mut changed = false;
        for c in text.chars() {
            changed |= page::type_key(paths, &mut view, Key::Char(c));
        }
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
fn redraw_outside_a_frame() {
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
