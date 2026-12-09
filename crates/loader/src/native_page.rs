//! Endcord's settings pages, drawn inside Discord's settings view with Discord's own components. Only enabled on the
//! build `native_map` was measured on, after every builder checks out, and off with `ENDCORD_NATIVE_PAGE=0`. Elsewhere
//! the rows open Endcord's folder.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use endcord_common::Paths;
use endcord_common::page::{
    self, Action, Block, Button as PageButton, Card as PageCard, Catalog, Dropdown, Effect, Grid, Header, Item, Key, Page, Picker, Popup, Search, Section,
    Tone, View,
};
use endcord_sigscan::Image;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, VirtualProtect};
use windows_sys::Win32::UI::WindowsAndMessaging::{CallNextHookEx, MSG, PM_REMOVE, SetWindowsHookExW, WH_GETMESSAGE};

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::native_map::{
    self, ANY_SIZE, BLOCK_MOUSE_EXCEPT_SCROLL, BUTTON_CALLBACK, BUTTON_INNER, BUTTON_SIZE, BUTTON_VARIANT, CARD_PADDED, CARD_SIZE, CLICKABLE_CALLBACK,
    CLICKABLE_DIV, CLICKABLE_SIZE, DIV_SIZE, DIVIDER_SIZE, HITBOX_BEHAVIOR, ICON_ARROWS_UP_DOWN, ICON_CHECK, ICON_CHEVRON_DOWN, ICON_CHEVRON_UP, ICON_CLOSE,
    ICON_COLOR, ICON_EYEDROPPER, ICON_ID, ICON_SCALE, ICON_SEARCH, ICON_SETTINGS, ICON_SIZE, SHARED_STRING_SIZE, SWITCH_CALLBACK, SWITCH_SIZE, TEXT_LABEL,
    TEXT_NAME, TEXT_SECTION, TEXT_SIZE, TEXT_SMALL, TEXT_SMALL_STRONG, TEXT_STYLE, TEXT_TAG, TEXT_TITLE, TEXT_VALUE, THEME_ICON_COLOR, icon_named, style,
};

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
static SWALLOW_UP: AtomicBool = AtomicBool::new(false);
/// The message hook that takes keys for the search box, once it is in (an HHOOK)
static KEY_HOOK: AtomicUsize = AtomicUsize::new(0);
/// The first half of a character typed as a surrogate pair
static HIGH_SURROGATE: AtomicU32 = AtomicU32::new(0);
/// Discord's `&mut App`, as last seen while drawing
static APP: AtomicUsize = AtomicUsize::new(0);
/// Set once the borrow flag just before the App read -1 while drawing, which shows the App sits in a `RefCell`. Only
/// then is that flag trusted to say a key may ask for a redraw.
static APP_CELL_SEEN: AtomicBool = AtomicBool::new(false);
/// Switches and buttons per page, each with its own callback box and element id
const MAX_CONTROLS: usize = 1024;
/// How long a built page is reused before the files are read again
const REFRESH: Duration = Duration::from_millis(1500);
/// Space between the header card and the sections, in pixels
const PAGE_GAP: f32 = 24.0;
/// Space between a section's title and its card
const SECTION_GAP: f32 = 8.0;
/// The narrowest the header's title and subtitle get with buttons beside them
const HEADER_TEXT_MIN: f32 = 200.0;
/// The narrowest a row's label gets next to its button or drop-down (a popup leaves about 107 px beside a drop-down)
const ROW_TEXT_MIN: f32 = 100.0;
/// Space between the items in a card, either side of a divider
const ITEM_GAP: f32 = 12.0;
/// Space inside a card, on every side
const CARD_PADDING: f32 = 16.0;
/// Space between the cards of a grid
const GRID_GAP: f32 = 12.0;
/// How strongly the cards behind an open popup show
const DIMMED: f32 = 0.35;
/// The popup's width, and how far under the top of its card's row it starts (under the cards' title line)
const POPUP_WIDTH: f32 = 440.0;
const POPUP_TOP: f32 = 44.0;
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
#[repr(C)]
struct RcBox {
    strong: usize,
    weak: usize,
    control: usize,
}

/// `[drop_in_place, size, align, call_once, call_mut, call]`
#[repr(C)]
struct FnVtable([usize; 6]);

static BOXES: OnceLock<&'static [RcBox]> = OnceLock::new();
static CONTROL_IDS: OnceLock<Vec<&'static str>> = OnceLock::new();
static SWITCH_VTABLE: OnceLock<FnVtable> = OnceLock::new();
static BUTTON_VTABLE: OnceLock<FnVtable> = OnceLock::new();

type Div = unsafe extern "win64" fn(*mut u8, *const Location) -> *mut u8;
type Step = unsafe extern "win64" fn(*mut u8, *mut u8) -> *mut u8;
type Gap = unsafe extern "win64" fn(*mut u8, *mut u8, f32) -> *mut u8;
type Push = unsafe extern "win64" fn(*mut u8, *mut u8);
type IntoAny = unsafe extern "win64" fn(*mut u8, *mut u8, *const Location) -> *mut u8;
type MakeString = unsafe extern "win64" fn(*mut u8, *const u8, usize) -> *mut u8;
type TextNew = unsafe extern "win64" fn(*mut u8, u16, *mut u8, *const Location) -> *mut u8;
type SwitchNew = unsafe extern "win64" fn(*mut u8, *const u8, usize, bool) -> *mut u8;
type WithText = unsafe extern "win64" fn(*mut u8, *mut u8, *mut u8) -> *mut u8;
type Notify = unsafe extern "win64" fn(*mut u8, u32, u32);
type Selected = unsafe extern "win64" fn(u32) -> u32;
type StyleOf = unsafe extern "win64" fn(*mut u8) -> *mut u8;
type New = unsafe extern "win64" fn(*mut u8) -> *mut u8;
type ButtonNew = unsafe extern "win64" fn(*mut u8, *const u8, usize, *mut u8) -> *mut u8;
type ThemeOf = unsafe extern "win64" fn(*mut u8) -> *const u8;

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
    button_new: ButtonNew,
    button_prepare: Step,
    button_into_any: IntoAny,
    clickable_new: ButtonNew,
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
}

/// The builders on this build, and the code that shows the layouts they're used with are as measured: where they were
/// last found when they still check out, else searched for and cached
fn locate_builders(image: &Image<'_>, fingerprint: &str, paths: &Paths, log: &Log) -> Result<Vec<u32>, String> {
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
    let now = Located { builders, layouts, hitbox };
    if now != known {
        log.info(&format!("native page: found its builders and layouts in {} ms", started.elapsed().as_millis()));
        if let Ok(json) = serde_json::to_vec(&now) {
            _ = endcord_common::write_atomic(&cache, &json);
        }
    }
    Ok(now.builders)
}

/// Checks the builders and redirects the sidebar's highlight. Err says what is off.
///
/// # Safety
/// `image` must be Discord's live module, in init, before Discord's main thread runs.
pub unsafe fn prepare(image: &Image<'_>, fingerprint: &str, map: &SettingsMap, first_id: u8, paths: &Paths, log: &Arc<Log>) -> Result<(), String> {
    READY.store(false, Ordering::Relaxed);
    let rvas = locate_builders(image, fingerprint, paths, log)?;
    match native_map::icon_numbers(image) {
        Ok(numbers) => native_map::set_icon_numbers(numbers),
        Err(problem) if fingerprint == native_map::MEASURED_BUILD => {
            log.warn(&format!("native page: {problem}, so the measured icon numbers are used"));
            native_map::set_icon_numbers(native_map::measured_icon_numbers());
        }
        // Better no icons than ones that may point past the end of Discord's set
        Err(problem) => log.warn(&format!("native page: {problem}, so it draws no icons")),
    }
    let (call_site, mapper) = map.selected_call.ok_or("the sidebar's selection call wasn't found on this build")?;
    let base = image.image_base as usize;
    let at = |index: usize| base + rvas[index] as usize;
    // SAFETY: each address was just checked to start the function measured, whose signature the type spells out.
    let builders = unsafe {
        Builders {
            div: std::mem::transmute::<usize, Div>(at(0)),
            flex: std::mem::transmute::<usize, Step>(at(1)),
            flex_col: std::mem::transmute::<usize, Step>(at(2)),
            gap: std::mem::transmute::<usize, Gap>(at(3)),
            push_child: std::mem::transmute::<usize, Push>(at(4)),
            div_into_any: std::mem::transmute::<usize, IntoAny>(at(5)),
            shared_string: std::mem::transmute::<usize, MakeString>(at(6)),
            text_new: std::mem::transmute::<usize, TextNew>(at(7)),
            text_into_any: std::mem::transmute::<usize, IntoAny>(at(8)),
            switch_new: std::mem::transmute::<usize, SwitchNew>(at(9)),
            switch_label: std::mem::transmute::<usize, WithText>(at(10)),
            switch_description: std::mem::transmute::<usize, WithText>(at(11)),
            switch_into_any: std::mem::transmute::<usize, IntoAny>(at(12)),
            app_notify: std::mem::transmute::<usize, Notify>(at(13)),
            style_of: std::mem::transmute::<usize, StyleOf>(at(14)),
            card_new: std::mem::transmute::<usize, New>(at(15)),
            card_push: std::mem::transmute::<usize, Push>(at(16)),
            card_into_any: std::mem::transmute::<usize, IntoAny>(at(17)),
            divider_new: std::mem::transmute::<usize, New>(at(18)),
            divider_into_any: std::mem::transmute::<usize, IntoAny>(at(19)),
            button_new: std::mem::transmute::<usize, ButtonNew>(at(20)),
            button_prepare: std::mem::transmute::<usize, Step>(at(21)),
            button_into_any: std::mem::transmute::<usize, IntoAny>(at(22)),
            clickable_new: std::mem::transmute::<usize, ButtonNew>(at(23)),
            clickable_into_any: std::mem::transmute::<usize, IntoAny>(at(24)),
            icon_into_any: std::mem::transmute::<usize, IntoAny>(at(25)),
            theme_of: std::mem::transmute::<usize, ThemeOf>(at(26)),
            interactivity_of: std::mem::transmute::<usize, StyleOf>(at(27)),
        }
    };

    // The callback boxes, element ids and vtables live for the process.
    let boxes: Vec<RcBox> = (0..MAX_CONTROLS).map(|control| RcBox { strong: 1 << 48, weak: 1 << 48, control }).collect();
    _ = BOXES.set(Box::leak(boxes.into_boxed_slice()));
    _ = CONTROL_IDS.set((0..MAX_CONTROLS).map(|control| &*Box::leak(format!("endcord-row-{control}").into_boxed_str())).collect());
    let vtable = |call: usize| FnVtable([0, std::mem::size_of::<usize>(), std::mem::align_of::<usize>(), call, call, call]);
    _ = SWITCH_VTABLE.set(vtable(on_switch as *const () as usize));
    _ = BUTTON_VTABLE.set(vtable(on_button as *const () as usize));

    // Redirect the sidebar's selection mapping through a stub near the image: `mov rax, imm64; jmp rax`.
    let stub = unsafe { alloc_near(base, 0x1000) }.ok_or("no room near the image for the highlight stub")?;
    let mut code = vec![0x48, 0xB8];
    code.extend_from_slice(&(selected_detour as *const () as usize).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xE0]);
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), stub as *mut u8, code.len()) };
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    if unsafe { VirtualProtect(stub as *const _, 0x1000, PAGE_EXECUTE_READ, &mut old) } == 0 {
        return Err("the highlight stub couldn't be made executable".into());
    }
    let site = base + call_site as usize;
    let current = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    let rel = i32::from_le_bytes([current[1], current[2], current[3], current[4]]);
    if current[0] != 0xE8 || (call_site as i64 + 5 + rel as i64) != mapper as i64 {
        return Err("the selection call isn't the instruction mapped".into());
    }
    SELECTED_ORIGINAL.store(base + mapper as usize, Ordering::SeqCst);
    let new_rel = crate::settings::displacement(stub, site + 5).ok_or("the highlight stub is out of the call's reach")?;
    unsafe { patch_code(site + 1, &new_rel.to_le_bytes()) }.map_err(|()| "couldn't redirect the selection call".to_owned())?;

    _ = BUILDERS.set(builders);
    _ = PATHS.set(paths.clone());
    FIRST_ID.store(first_id, Ordering::Relaxed);
    READY.store(true, Ordering::Relaxed);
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
unsafe extern "win64" fn selected_detour(section: u32) -> u32 {
    let _scope = guard::enter(Feature::SettingsPage);
    if let Some(index) = open_entry() {
        return FIRST_ID.load(Ordering::Relaxed) as u32 + index as u32;
    }
    let original: Selected = unsafe { std::mem::transmute(SELECTED_ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(section) }
}

/// The page title for the content header, while our page is open
pub fn title() -> Option<&'static str> {
    open_entry().map(|index| ENTRIES[index].title)
}

/// Draws our page into the section view's output while one is open, or None to let Discord draw its own. `cx` is the
/// view's `&mut Context<_>`: the app, then the entity's index and version.
///
/// # Safety
/// `out` must be the section view's output slot, on Discord's UI thread inside its render.
pub unsafe fn draw(out: usize, cx: usize) -> Option<usize> {
    let _scope = guard::enter(Feature::SettingsPage);
    // A panic must not unwind into Discord: Discord's own (empty) section draws instead
    std::panic::catch_unwind(|| unsafe { draw_page(out, cx) }).ok().flatten()
}

/// [`draw`]'s work
///
/// # Safety
/// As [`draw`].
unsafe fn draw_page(out: usize, cx: usize) -> Option<usize> {
    let index = open_entry()?;
    let builders = BUILDERS.get()?;
    if out == 0 {
        return None;
    }
    if cx != 0 && unsafe { crate::settings::readable(cx, 16) } {
        ENTITY_INDEX.store(unsafe { std::ptr::read_unaligned((cx + 8) as *const u32) }, Ordering::Relaxed);
        ENTITY_VERSION.store(unsafe { std::ptr::read_unaligned((cx + 12) as *const u32) }, Ordering::Relaxed);
        ENTITY_SEEN.store(true, Ordering::Relaxed);
    }
    let page = current_page(index)?;
    let app = if cx != 0 && unsafe { crate::settings::readable(cx, 8) } { unsafe { std::ptr::read_unaligned(cx as *const usize) } } else { 0 };
    if app != 0 {
        APP.store(app, Ordering::Relaxed);
        // Drawing happens with the App borrowed: a RefCell's flag, just before the App, reads -1 now.
        if !APP_CELL_SEEN.load(Ordering::Relaxed)
            && unsafe { crate::settings::readable(app - 8, 8) }
            && unsafe { std::ptr::read_unaligned((app - 8) as *const isize) } == -1
        {
            APP_CELL_SEEN.store(true, Ordering::Relaxed);
        }
    }
    let ui = Ui { b: builders, next: 0, app };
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
        let catalog = crate::windows::plugin_catalog().or_else(|| cache.as_ref().map(|cached| cached.catalog.clone())).unwrap_or_default();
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
        unsafe { set(style, style::PADDING + side * 8, pixels(value)) };
    }
}

/// `flex_1().min_w_0()`: takes an equal share of its row's room, can shrink below its content, and wraps its text
///
/// # Safety
/// As [`set`].
unsafe fn share(style: *mut u8) {
    unsafe {
        set(style, style::FLEX_GROW, some(1.0));
        set(style, style::FLEX_SHRINK, some(1.0));
        set(style, style::FLEX_BASIS, style::RELATIVE_ZERO);
        set(style, style::MIN_WIDTH, 0u64);
    }
}

/// [`share`], but never narrower than `min` pixels, so a long button next to it can't squeeze the text into a sliver
unsafe fn share_at_least(style: *mut u8, min: f32) {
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
    unsafe {
        set(style, style::TEXT_COLOR, 1u32);
        set(style, style::TEXT_COLOR + 4, [h, s, l, 1.0f32]);
    }
}

/// Discord's green, red and light brand colour (`#23a55a`, `#f23f43`, `#949cf7`)
const GOOD: [f32; 3] = [0.4038, 0.65, 0.3922];
const BAD: [f32; 3] = [0.9963, 0.8732, 0.598];
const BRAND: [f32; 3] = [0.6532, 0.8609, 0.7745];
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
struct Ui<'b> {
    b: &'b Builders,
    next: usize,
    /// Discord's `&mut App`, for the theme, or 0 when it wasn't read
    app: usize,
}

impl Ui<'_> {
    /// Builds `page` and writes it to `out` as one element
    ///
    /// # Safety
    /// On Discord's UI thread inside a render, with `out` a 0x20-byte element slot.
    unsafe fn page(mut self, page: &Page, out: *mut u8) {
        unsafe {
            let mut root = self.column(PAGE_GAP);
            let mut header = self.header(&page.header);
            (self.b.push_child)(root.ptr(), header.ptr());
            for block in &page.blocks {
                let mut element = match block {
                    Block::Section(section) => self.section(section),
                    Block::Search { search, dropdowns } => self.search_block(search, dropdowns),
                    Block::Grid(grid) => self.grid(grid),
                    Block::Actions { title, buttons } => self.actions(title, buttons),
                };
                (self.b.push_child)(root.ptr(), element.ptr());
            }
            (self.b.div_into_any)(out, root.ptr(), &LOCATION);
        }
    }

    /// The top card: title, the lines under it and its buttons, then the counts. One or two buttons sit on the right.
    /// More go on their own line under the title, since a long row would crush it.
    unsafe fn header(&mut self, header: &Header) -> Element {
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
                let buttons = self.buttons(&header.buttons, false);
                self.push(&mut top, buttons);
                children.push(self.finish(&mut top));
            } else {
                children.push(left);
                if !header.buttons.is_empty() {
                    children.push(self.buttons(&header.buttons, true));
                }
            }
            if !header.filters.is_empty() {
                children.push(self.buttons(&header.filters, true));
            }
            self.card(children, Look::default())
        }
    }

    /// A row of buttons that keeps its width, or flows onto more lines with `wrap`
    unsafe fn buttons(&mut self, buttons: &[PageButton], wrap: bool) -> Element {
        unsafe {
            let mut row = self.row(8.0, true);
            let style = self.style(&mut row);
            if wrap {
                set(style, style::WRAP, 1u8);
            } else {
                set(style, style::FLEX_SHRINK, some(0.0));
            }
            for button in buttons {
                if let Some(element) = self.button(&button.label, button.primary) {
                    self.push(&mut row, element);
                }
            }
            self.finish(&mut row)
        }
    }

    /// A small title over something, 8 px apart
    unsafe fn titled(&mut self, title: &str, body: Element) -> Element {
        unsafe {
            let mut column = self.column(SECTION_GAP);
            if !title.is_empty() {
                self.push(&mut column, self.text(TEXT_SECTION, title, Tone::Plain));
            }
            self.push(&mut column, body);
            self.finish(&mut column)
        }
    }

    /// A section's small title over a card of its items, dividers between them
    unsafe fn section(&mut self, section: &Section) -> Element {
        unsafe {
            let mut items = Vec::with_capacity(section.items.len());
            for item in &section.items {
                items.extend(self.item(item));
            }
            let card = self.card(items, Look { dividers: true, ..Look::default() });
            self.titled(&section.title, card)
        }
    }

    /// Equal-width cards, `columns` to a row, with empty space filling a short last row. An open popup draws in its
    /// card's row over the rows below, and the cards behind it are dimmed.
    unsafe fn grid(&mut self, grid: &Grid) -> Element {
        unsafe {
            let columns = grid.columns.max(1);
            let dim = grid.popup.is_some();
            // Built top to bottom, so the controls are numbered in the page's order
            let mut built = Vec::new();
            let mut popup_height = 0.0;
            for (cards, popup) in grid.rows() {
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
                    popup_height = estimated_height(popup);
                    let element = self.popup(popup);
                    self.push(&mut row, element);
                }
                built.push(self.finish(&mut row));
            }
            let mut rows = self.column(GRID_GAP);
            if dim {
                // Discord paints children in the order added. Rows go in bottom first and lay out bottom to top, so each
                // paints over the ones below and the popup covers them. Room under the last row keeps a low popup whole.
                let style = self.style(&mut rows);
                set(style, style::DIRECTION, style::COLUMN_REVERSE);
                set(style, style::PADDING + 16, pixels(popup_height));
                built.reverse();
            }
            for row in built {
                self.push(&mut rows, row);
            }
            let rows = self.finish(&mut rows);
            self.titled(&grid.title, rows)
        }
    }

    /// A plugin's settings as a panel over the cards, positioned absolutely under the cards' title line, centred, and
    /// blocking the mouse
    unsafe fn popup(&mut self, popup: &Popup) -> Element {
        unsafe {
            let mut head = self.row(12.0, true);
            let mut titles = self.column(2.0);
            share(self.style(&mut titles));
            self.push(&mut titles, self.text(TEXT_NAME, &popup.title, Tone::Plain));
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
            let card = self.card(children, Look { dividers: true, width: Some(POPUP_WIDTH), ..Look::default() });

            // Block clicks from reaching the cards underneath but let the wheel through, so a panel taller than the
            // window still scrolls with the page
            let mut shield = self.row(0.0, false);
            set(self.style(&mut shield), style::FLEX_SHRINK, some(0.0));
            *(self.b.interactivity_of)(shield.ptr()).add(HITBOX_BEHAVIOR) = BLOCK_MOUSE_EXCEPT_SCROLL;
            self.push(&mut shield, card);
            let shield = self.finish(&mut shield);

            let mut layer = self.row(0.0, false);
            let style = self.style(&mut layer);
            set(style, style::POSITION, 1u8);
            set(style, style::INSET, pixels(POPUP_TOP));
            set(style, style::INSET + 8, pixels(0.0));
            set(style, style::INSET + 24, pixels(0.0));
            set(style, style::JUSTIFY, style::CENTER);
            self.push(&mut layer, shield);
            self.finish(&mut layer)
        }
    }

    /// One grid card taking its share of the row, dimmed while a popup is open over the grid
    unsafe fn grid_card(&mut self, card: &PageCard, dim: bool) -> Element {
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
        unsafe {
            let row = self.buttons(buttons, true);
            let card = self.card(vec![row], Look::default());
            self.titled(title, card)
        }
    }

    unsafe fn item(&mut self, item: &Item) -> Option<Element> {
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
                    let end = self.buttons(std::slice::from_ref(button), false);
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
                    let mut left = self.column(2.0);
                    share_at_least(self.style(&mut left), ROW_TEXT_MIN);
                    self.push(&mut left, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut left, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let left = self.finish(&mut left);
                    self.push(&mut row, left);
                    let end = self.buttons(std::slice::from_ref(button), false);
                    self.push(&mut row, end);
                    Some(self.finish(&mut row))
                }
                Item::Choices { label, description, choices } => {
                    let mut column = self.column(8.0);
                    let mut titles = self.column(2.0);
                    self.push(&mut titles, self.text(TEXT_LABEL, label, Tone::Plain));
                    if !description.is_empty() {
                        self.push(&mut titles, self.text(TEXT_SMALL, description, Tone::Muted));
                    }
                    let titles = self.finish(&mut titles);
                    self.push(&mut column, titles);
                    let buttons = self.buttons(choices, true);
                    self.push(&mut column, buttons);
                    Some(self.finish(&mut column))
                }
                Item::Dropdown { label, description, dropdown } => {
                    // Label and description on the left, the field at the end, and the choices under it when open
                    let mut top = self.row(16.0, true);
                    let mut titles = self.column(2.0);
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
                    let top = self.finish(&mut top);
                    if !dropdown.open {
                        return Some(top);
                    }
                    let mut column = self.column(6.0);
                    self.push(&mut column, top);
                    let mut under = self.row(16.0, false);
                    let mut spacer = self.div();
                    share(self.style(&mut spacer));
                    let spacer = self.finish(&mut spacer);
                    self.push(&mut under, spacer);
                    let menu = self.dropdown_menu(dropdown);
                    let menu = self.fixed(DROPDOWN_WIDTH, menu);
                    self.push(&mut under, menu);
                    let under = self.finish(&mut under);
                    self.push(&mut column, under);
                    Some(self.finish(&mut column))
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
                Item::Note(text) => Some(self.text(TEXT_SMALL, text, Tone::Muted)),
            }
        }
    }

    /// Not in a card: the search box across the page, then its drop-downs in equal shares, each opening under its field
    unsafe fn search_block(&mut self, search: &Search, dropdowns: &[Dropdown]) -> Element {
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
                let fields = self.finish(&mut fields);
                self.push(&mut column, fields);
            }
            if dropdowns.iter().any(|dropdown| dropdown.open) {
                let mut menus = self.row(8.0, false);
                for dropdown in dropdowns {
                    let cell = if dropdown.open {
                        let menu = self.dropdown_menu(dropdown);
                        self.shared(menu)
                    } else {
                        let mut spacer = self.div();
                        share(self.style(&mut spacer));
                        self.finish(&mut spacer)
                    };
                    self.push(&mut menus, cell);
                }
                let menus = self.finish(&mut menus);
                self.push(&mut column, menus);
            }
            self.finish(&mut column)
        }
    }

    /// `element` in a box `width` wide that keeps its width
    unsafe fn fixed(&self, width: f32, element: Element) -> Element {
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
        unsafe {
            let mut wrapper = self.row(0.0, false);
            share(self.style(&mut wrapper));
            self.push(&mut wrapper, element);
            self.finish(&mut wrapper)
        }
    }

    /// The pick (or a faint placeholder) and a chevron. A click toggles the choices. Fills its box.
    unsafe fn dropdown_field(&mut self, dropdown: &Dropdown) -> Element {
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
        unsafe {
            let mut list = self.column(2.0);
            let style = self.style(&mut list);
            share(style);
            pad(style, 4.0);
            field_look(style, false);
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
        unsafe {
            let mut div = self.div();
            self.finish(&mut div)
        }
    }

    unsafe fn div(&self) -> Box<Buf<DIV_SIZE>> {
        let mut div = Buf::<DIV_SIZE>::new();
        unsafe { (self.b.div)(div.ptr(), &LOCATION) };
        div
    }

    /// `div().flex().flex_col().gap(gap)`
    unsafe fn column(&self, gap: f32) -> Box<Buf<DIV_SIZE>> {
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

    unsafe fn style(&self, div: &mut Buf<DIV_SIZE>) -> *mut u8 {
        unsafe { (self.b.style_of)(div.ptr()) }
    }

    /// Moves `element` into `div`. Only its box is freed here.
    #[allow(clippy::boxed_local, reason = "elements are always built in a box, and this one is spent here")]
    unsafe fn push(&self, div: &mut Buf<DIV_SIZE>, mut element: Element) {
        unsafe { (self.b.push_child)(div.ptr(), element.ptr()) };
    }

    unsafe fn finish(&self, div: &mut Buf<DIV_SIZE>) -> Element {
        let mut element = Buf::<ANY_SIZE>::new();
        unsafe { (self.b.div_into_any)(element.ptr(), div.ptr(), &LOCATION) };
        element
    }

    /// A themed card holding `items` in a column, as `look` says
    unsafe fn card(&self, items: Vec<Element>, look: Look) -> Element {
        unsafe {
            let mut card = Buf::<CARD_SIZE>::new();
            (self.b.card_new)(card.ptr());
            let base = card.ptr();
            *base.add(CARD_PADDED) = 1;
            set(base, style::DISPLAY, 1u8);
            set(base, style::DIRECTION, 1u8);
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
            for (index, mut item) in items.into_iter().enumerate() {
                if look.dividers && index > 0 {
                    let mut divider = Buf::<DIVIDER_SIZE>::new();
                    (self.b.divider_new)(divider.ptr());
                    let mut element = Buf::<ANY_SIZE>::new();
                    (self.b.divider_into_any)(element.ptr(), divider.ptr(), &LOCATION);
                    (self.b.card_push)(card.ptr(), element.ptr());
                }
                (self.b.card_push)(card.ptr(), item.ptr());
            }
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.card_into_any)(element.ptr(), card.ptr(), &LOCATION);
            element
        }
    }

    /// A SharedString holding a copy of `text`
    unsafe fn shared_string(&self, text: &str) -> Box<Buf<SHARED_STRING_SIZE>> {
        let mut string = Buf::<SHARED_STRING_SIZE>::new();
        unsafe { (self.b.shared_string)(string.ptr(), text.as_ptr(), text.len()) };
        string
    }

    /// A mana Text of `variant` in `tone`
    unsafe fn text(&self, variant: u16, text: &str, tone: Tone) -> Element {
        unsafe {
            let mut string = self.shared_string(text);
            let mut value = Buf::<TEXT_SIZE>::new();
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.text_new)(value.ptr(), variant, string.ptr(), &LOCATION);
            let style = value.ptr().add(TEXT_STYLE);
            match tone_color(tone) {
                Some(hsl) => color(style, hsl),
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
        unsafe {
            let theme = (self.b.theme_of)(self.app as *mut u8);
            if theme.is_null() {
                return None;
            }
            let tag = std::ptr::read_unaligned(theme.add(0x10) as *const usize);
            let at = std::ptr::read_unaligned(theme.add(0x18) as *const usize);
            let colors = match tag {
                0 => at,
                1 => at + 0x40,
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
        let Some(icon_id) = native_map::icon_number(icon_id) else { return unsafe { self.empty() } };
        // Discord's light grey (`#b5bac1`) when the theme can't be read
        let color = unsafe { self.icon_color() }.unwrap_or(0xb5ba_c1ff);
        unsafe {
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
        unsafe { self.clickable_with(label, children, grow, |style| pad(style, padding)) }
    }

    /// A drop-down's field: a Clickable with the look of a field, `[top, right, bottom, left]` padding
    unsafe fn field_clickable(&mut self, label: &str, children: Vec<Element>, active: bool) -> Option<Element> {
        unsafe {
            self.clickable_with(label, children, true, |style| {
                for (side, value) in [9.0, 10.0, 9.0, 12.0].into_iter().enumerate() {
                    set(style, style::PADDING + side * 8, pixels(value));
                }
                field_look(style, active);
            })
        }
    }

    /// One of a drop-down's choices: a Clickable across the list, washed in the brand colour when `picked`
    unsafe fn choice(&mut self, label: &str, children: Vec<Element>, picked: bool) -> Option<Element> {
        unsafe {
            self.clickable_with(label, children, true, |style| {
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

    /// A Clickable using the next control, `children` centred in a row 8 px apart, styled by `look` (padding at least)
    unsafe fn clickable_with(&mut self, label: &str, children: Vec<Element>, grow: bool, look: impl FnOnce(*mut u8)) -> Option<Element> {
        let vtable = BUTTON_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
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
        unsafe {
            let icon = self.icon(icon_id);
            self.clickable(label, vec![icon], false, 4.0)
        }
    }

    /// A rounded `size`-pixel square of `rgb` (`0xRRGGBB`). None draws an empty outlined square.
    unsafe fn square(&self, rgb: Option<u32>, size: f32, picked: bool) -> Element {
        unsafe {
            let mut square = self.div();
            let style = self.style(&mut square);
            paint_square(style, rgb, size, picked);
            self.finish(&mut square)
        }
    }

    /// A colour to pick: a small square that is a control, outlined in white when it is the colour set
    unsafe fn swatch(&mut self, label: &str, rgb: u32, picked: bool) -> Option<Element> {
        unsafe {
            self.clickable_with(label, Vec::new(), false, |style| {
                paint_square(style, Some(rgb), 24.0, picked);
            })
        }
    }

    /// Laid out like a browser's picker: the shade square, then eyedropper, colour and hue bar, then the numbers with the
    /// RGB/HSL/hex switch, then swatches. Controls go in that order, matching [`Page::controls`].
    unsafe fn picker(&mut self, picker: &Picker, value: Option<u32>) -> Element {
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

            // The eyedropper (washed in the brand colour while it waits for a click), the colour, the hue bar
            let mut middle = self.row(8.0, true);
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

    /// A rounded field with its text or a faint placeholder, a caret while it takes keys, and a cross that empties it.
    /// Clicking the field sends keys to it.
    unsafe fn search(&mut self, search: &Search) -> Element {
        unsafe {
            let mut field = self.row(4.0, true);
            let style = self.style(&mut field);
            set(style, style::PADDING, pixels(5.0));
            set(style, style::PADDING + 8, pixels(6.0));
            set(style, style::PADDING + 16, pixels(5.0));
            set(style, style::PADDING + 24, pixels(8.0));
            field_look(style, search.active);

            let mut inside = Vec::new();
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
    unsafe fn switch(&mut self, label: &str, description: &str, on: bool) -> Option<Element> {
        let vtable = SWITCH_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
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

    /// Discord's button, its secondary look unless `primary`
    unsafe fn button(&mut self, label: &str, primary: bool) -> Option<Element> {
        let vtable = BUTTON_VTABLE.get()?;
        let (id, callback_box) = self.control()?;
        unsafe {
            let mut label = self.shared_string(label);
            let mut button = Buf::<BUTTON_SIZE>::new();
            (self.b.button_new)(button.ptr(), id.as_ptr(), id.len(), label.ptr());
            *button.ptr().add(BUTTON_VARIANT) = u8::from(!primary);
            // Every Discord caller puts the inner element through this step before setting the click callback
            let mut inner = Buf::<BUTTON_INNER>::new();
            (self.b.button_prepare)(inner.ptr(), button.ptr());
            std::ptr::copy_nonoverlapping(inner.ptr(), button.ptr(), BUTTON_INNER);
            let callback = button.ptr().add(BUTTON_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, callback_box as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.button_into_any)(element.ptr(), button.ptr(), &LOCATION);
            Some(element)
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
    let result = std::panic::catch_unwind(|| {
        let paths = PATHS.get()?;
        let action = control_action(control)?;
        let mut view = VIEW.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let outcome = page::act(paths, &action, on, &mut view);
        SEARCHING.store(view.takes_keys(), Ordering::Relaxed);
        // Any control but the eyedropper puts it away
        DROPPING.store(view.picker.as_ref().is_some_and(|picker| picker.dropping), Ordering::Relaxed);
        Some((action.clone(), outcome))
    });
    match result {
        Ok(Some((_, Ok(Some(Effect::Open(target)))))) => open_target(target),
        Ok(Some((_, Ok(Some(Effect::Relaunch { plain }))))) => relaunch(plain),
        Ok(Some((_, Ok(Some(Effect::Reload))))) => {
            crate::windows::reload_plugins();
            log_info("settings page: reloading every plugin");
        }
        Ok(Some((_, Ok(Some(Effect::CheckUpdates))))) => crate::settings::check_updates(),
        Ok(Some((_, Ok(Some(Effect::Search))))) => install_key_hook_on(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }),
        Ok(Some((_, Ok(Some(Effect::Login))))) => crate::settings::apply_login(),
        Ok(Some((_, Ok(Some(Effect::Location(location)))))) => crate::settings::move_group(location),
        Ok(Some((_, Ok(Some(Effect::PluginAction { plugin, key }))))) => crate::windows::plugin_action(plugin, key),
        Ok(Some((_, Ok(Some(Effect::Page(page)))))) => {
            if let Some(index) = ENTRIES.iter().position(|entry| entry.page == page) {
                _ = open(index);
            }
        }
        Ok(Some((_, Ok(Some(Effect::Dropper))))) => {
            DROPPING.store(true, Ordering::Relaxed);
            install_key_hook_on(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
            log_info("settings page: the eyedropper waits for a click");
        }
        Ok(Some((_, Ok(Some(Effect::Saved { plugin, then }))))) => {
            crate::windows::after_save(plugin.clone(), then);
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
        unsafe { (builders.app_notify)(app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed)) };
    }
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
pub(crate) fn install_key_hook_on(thread: u32) {
    if guard::tripped(Feature::Keys) {
        return;
    }
    // 1 while installing, so two callers can't both install
    if KEY_HOOK.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Relaxed).is_err() {
        return;
    }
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

/// Sees every message Discord's UI thread takes from its queue. While the search box takes keys they go to it instead
/// of Discord, and any mouse click ends that (a click on the box starts it again). Otherwise a bare F8 toggles
/// Endcord's group while Hide Endcord is on, unseen by Discord.
unsafe extern "system" fn key_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let _scope = guard::enter(Feature::Keys);
    if code >= 0 && wparam == PM_REMOVE as WPARAM && lparam != 0 {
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
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// While the eyedropper is out, a left click in Discord takes the colour under the mouse (unseen by Discord), and Escape
/// or a right click puts it away. Returns whether the message was the eyedropper's.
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
fn screen_pixel(x: i32, y: i32) -> Option<u32> {
    use windows_sys::Win32::Graphics::Gdi::{CLR_INVALID, GetDC, GetPixel, ReleaseDC};

    let dc = unsafe { GetDC(std::ptr::null_mut()) };
    if dc.is_null() {
        return None;
    }
    let color = unsafe { GetPixel(dc, x, y) };
    unsafe { ReleaseDC(std::ptr::null_mut(), dc) };
    // A COLORREF is 0x00BBGGRR
    (color != CLR_INVALID).then_some(((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff))
}

/// Puts the taken colour, if any, into the open picker's setting and redraws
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
fn is_f8(message: &MSG) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F8, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN;
    message.message == WM_KEYDOWN
        && message.wParam as u16 == VK_F8
        // Held down, the key repeats: only the first press counts
        && (message.lParam >> 30) & 1 == 0
        && [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN].iter().all(|&key| unsafe { GetKeyState(i32::from(key)) } >= 0)
}

/// A message the search box uses becomes `WM_NULL`, so Discord sees nothing
fn take_message(message: &mut MSG) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RETURN, VK_RMENU,
        VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{TranslateMessage, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_NULL, WM_RBUTTONDOWN};

    match message.message {
        WM_KEYDOWN => {
            let key = message.wParam as u16;
            let held = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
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

/// Ctrl+V: the clipboard's text, up to its first line, goes into the search box
fn paste() {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
        return;
    }
    let mut text = String::new();
    let data = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
    if !data.is_null() {
        let units = unsafe { GlobalLock(data) } as *const u16;
        if !units.is_null() {
            // Never past the clipboard's memory, even without a terminator, and up to what a setting holds (a picture
            // link is longer than the search box's 64 characters)
            let most = (unsafe { GlobalSize(data) } / 2).min(page::MAX_DRAFT + 1);
            let mut length = 0;
            while length < most && unsafe { *units.add(length) } != 0 {
                length += 1;
            }
            text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(units, length) });
            unsafe { GlobalUnlock(data) };
        }
    }
    unsafe { CloseClipboard() };
    type_text(text.lines().next().unwrap_or_default());
}

/// Several characters at once (a paste): typed in one go, drawn once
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
    if !unsafe { crate::settings::readable(app - 8, 8) } || unsafe { std::ptr::read_unaligned((app - 8) as *const isize) } != 0 {
        return;
    }
    unsafe { (builders.app_notify)(app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed)) };
}

/// A switch on our page changed: `data` is our box's value (the control), `on` the new state, `app` Discord's `&mut App`
unsafe extern "win64" fn on_switch(data: *const usize, on: u8, _window: usize, app: usize) {
    let _scope = guard::enter(Feature::SettingsPage);
    if let Some(control) = unsafe { data.as_ref() }.copied() {
        run(control, on != 0, app);
    }
}

/// A button on our page was clicked: `data` is our box's value (the control), then the click event, the window and
/// Discord's `&mut App`
unsafe extern "win64" fn on_button(data: *const usize, _event: usize, _window: usize, app: usize) {
    let _scope = guard::enter(Feature::SettingsPage);
    if let Some(control) = unsafe { data.as_ref() }.copied() {
        run(control, true, app);
    }
}
