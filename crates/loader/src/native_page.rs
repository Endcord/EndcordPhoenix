//! Endcord's pages drawn inside Discord's own settings view, with Discord's own components. This is Endcord's only
//! settings screen (`ENDCORD_NATIVE_PAGE=0` turns it off). Written from reading the build's code, so it only turns on
//! for the build its functions were measured on (`native_map`), after every one checks out; on any other build the
//! rows open Endcord's folder instead.
//!
//! - **Opening.** A click on an Endcord row sets the selected section to 0 — a real section Discord draws as an empty
//!   page and that no sidebar row uses, so a click on any real row afterwards is always a change — and marks our page
//!   open. The sidebar's selected-section mapping is redirected so our row is the highlighted one while it is open, and
//!   the label lookup answers section 0 with our title.
//! - **Drawing.** While open, the section view draws [`endcord_common::page`]'s page the way Discord draws its own
//!   settings: a header card (title, a line under it, buttons), then each section's small title over a card of items
//!   with dividers between them. Items are Discord's settings switch rows, rows with a button at the end, and lines of
//!   text. If anything isn't ready, Discord's own (empty) section 0 draws.
//! - **Callbacks.** Each switch's change callback and each button's click callback is an `Rc<dyn Fn>` whose box is ours
//!   and never freed (its count starts high), and whose vtable calls [`on_switch`] or [`on_button`]: the change is
//!   written to the files the loader watches (or the folder opens, or Discord relaunches), and the settings view is
//!   asked to redraw.
//! - **Closing.** Any real section being loaded closes our page.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use endcord_common::Paths;
use endcord_common::page::{self, Action, Catalog, Effect, Header, Item, Page, Section};
use endcord_sigscan::Image;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, VirtualProtect};

use crate::log::Log;
use crate::native_map::{
    self, ANY_SIZE, BUTTON_CALLBACK, BUTTON_INNER, BUTTON_SIZE, BUTTON_VARIANT, CARD_PADDED, CARD_SIZE, DIV_SIZE, DIVIDER_SIZE, SHARED_STRING_SIZE,
    SWITCH_CALLBACK, SWITCH_SIZE, TEXT_HEADING, TEXT_LABEL, TEXT_SECTION, TEXT_SIZE, TEXT_SMALL, TEXT_STYLE, style,
};
use crate::settings::{ENTRIES, alloc_near, log_info, log_warn, open_target, patch_code, relaunch};
use crate::settings_map::SettingsMap;

/// Set once every builder is found and checked
static READY: AtomicBool = AtomicBool::new(false);
/// The open entry plus one; 0 when none is open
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
/// The most switches and buttons a page holds; each has its own callback box and element id
const MAX_CONTROLS: usize = 256;
/// How long a built page is reused before the files are read again
const REFRESH: Duration = Duration::from_millis(1500);
/// Space between the header card and the sections, in pixels
const PAGE_GAP: f32 = 24.0;
/// Space between a section's title and its card
const SECTION_GAP: f32 = 8.0;
/// Space between the items in a card, either side of a divider
const ITEM_GAP: f32 = 12.0;
/// How strongly secondary text (descriptions, notes) shows
const MUTED: f32 = 0.7;

struct Cached {
    entry: usize,
    built: Instant,
    page: Page,
    catalog: Catalog,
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

/// The box an `Rc<dyn Fn>` points at: counts, then the value (the control's index)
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
}

#[repr(C, align(16))]
struct Buf<const N: usize>([u8; N]);

impl<const N: usize> Buf<N> {
    fn new() -> Box<Self> {
        Box::new(Self([0; N]))
    }

    fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr()
    }
}

/// A finished element, ready to be a child
type Element = Box<Buf<ANY_SIZE>>;

/// Finds and checks what drawing needs, and redirects the sidebar's highlight. Returns why not when something is off.
///
/// # Safety
/// `image` must be Discord's live module, in init, before Discord's main thread runs.
pub unsafe fn prepare(image: &Image<'_>, fingerprint: &str, map: &SettingsMap, first_id: u8, paths: &Paths, log: &Arc<Log>) -> Result<(), String> {
    READY.store(false, Ordering::Relaxed);
    if fingerprint != native_map::MEASURED_BUILD {
        return Err(format!("the page's builders were measured on build {}, this is {fingerprint}", native_map::MEASURED_BUILD));
    }
    let rvas = native_map::verify(image)?;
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
    let new_rel = (stub as i64 - (site as i64 + 5)) as i32;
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

/// The open entry, if any
pub fn open_entry() -> Option<usize> {
    OPEN.load(Ordering::Relaxed).checked_sub(1)
}

/// Opens entry `index` inside Discord. False when the page isn't ready, so the caller opens Endcord's folder instead.
pub fn open(index: usize) -> bool {
    if !ready() || index >= ENTRIES.len() {
        return false;
    }
    OPEN.store(index + 1, Ordering::Relaxed);
    if let Ok(mut cache) = CACHE.try_lock() {
        *cache = None;
    }
    true
}

/// Closes our page; a real section was chosen
pub fn close() {
    OPEN.store(0, Ordering::Relaxed);
}

/// The sidebar's selected-section mapping: our row while our page is open, Discord's answer otherwise
unsafe extern "win64" fn selected_detour(section: u32) -> u32 {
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

/// Draws our page into the section view's output while one is open. None: Discord draws its own. `cx` is the view's
/// `&mut Context<_>`: the app, then the entity's index and version.
///
/// # Safety
/// `out` must be the section view's output slot, on Discord's UI thread inside its render.
pub unsafe fn draw(out: usize, cx: usize) -> Option<usize> {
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
    let ui = Ui { b: builders, next: 0 };
    unsafe { ui.page(&page, out as *mut u8) };
    Some(out)
}

/// The page for entry `index`, from the cache when it is fresh. None when the cache is busy.
fn current_page(index: usize) -> Option<Page> {
    let mut cache = CACHE.try_lock().ok()?;
    let fresh = cache.as_ref().is_some_and(|cached| cached.entry == index && cached.built.elapsed() < REFRESH);
    if !fresh {
        let paths = PATHS.get()?;
        let catalog = crate::windows::plugin_catalog().or_else(|| cache.as_ref().map(|cached| cached.catalog.clone())).unwrap_or_default();
        let mut page = page::build(paths, ENTRIES[index].page, &catalog, env!("CARGO_PKG_VERSION"));
        page.truncate_controls(MAX_CONTROLS);
        *cache = Some(Cached { entry: index, built: Instant::now(), page, catalog });
    }
    Some(cache.as_ref()?.page.clone())
}

/// Writes `value` at `offset` in a style
///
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

/// Builds one page. Controls (switches and buttons) are numbered in the order they are drawn, which is the order
/// [`Page::controls`] lists them, so a callback finds its action by that number.
struct Ui<'b> {
    b: &'b Builders,
    next: usize,
}

impl Ui<'_> {
    /// Builds `page` and writes it to `out` as one element
    ///
    /// # Safety
    /// On Discord's UI thread, inside a render; `out` is a 0x20-byte element slot.
    unsafe fn page(mut self, page: &Page, out: *mut u8) {
        unsafe {
            let mut root = self.column(PAGE_GAP);
            let mut header = self.header(&page.header);
            (self.b.push_child)(root.ptr(), header.ptr());
            for section in &page.sections {
                let mut element = self.section(section);
                (self.b.push_child)(root.ptr(), element.ptr());
            }
            (self.b.div_into_any)(out, root.ptr(), &LOCATION);
        }
    }

    /// The card at the top: title and the line under it on the left, the buttons on the right
    unsafe fn header(&mut self, header: &Header) -> Element {
        unsafe {
            let mut row = self.row(16.0);
            let mut left = self.column(4.0);
            self.grow(&mut left);
            let mut title = self.text(TEXT_HEADING, &header.title, false);
            (self.b.push_child)(left.ptr(), title.ptr());
            if !header.subtitle.is_empty() {
                let mut subtitle = self.text(TEXT_SMALL, &header.subtitle, true);
                (self.b.push_child)(left.ptr(), subtitle.ptr());
            }
            let mut left = self.finish(&mut left);
            (self.b.push_child)(row.ptr(), left.ptr());
            if !header.buttons.is_empty() {
                let mut buttons = self.row(8.0);
                self.keep_width(&mut buttons);
                for button in &header.buttons {
                    if let Some(mut element) = self.button(&button.label, button.primary) {
                        (self.b.push_child)(buttons.ptr(), element.ptr());
                    }
                }
                let mut buttons = self.finish(&mut buttons);
                (self.b.push_child)(row.ptr(), buttons.ptr());
            }
            let row = self.finish(&mut row);
            self.card(vec![row])
        }
    }

    /// A section's small title over a card of its items, dividers between them
    unsafe fn section(&mut self, section: &Section) -> Element {
        unsafe {
            let mut column = self.column(SECTION_GAP);
            if !section.title.is_empty() {
                let mut title = self.text(TEXT_SECTION, &section.title, false);
                (self.b.push_child)(column.ptr(), title.ptr());
            }
            let mut items = Vec::with_capacity(section.items.len());
            for item in &section.items {
                items.extend(self.item(item));
            }
            let mut card = self.card(items);
            (self.b.push_child)(column.ptr(), card.ptr());
            self.finish(&mut column)
        }
    }

    unsafe fn item(&mut self, item: &Item) -> Option<Element> {
        unsafe {
            match item {
                Item::Switch { label, description, on, .. } => self.switch(label, description, *on),
                Item::Button { label, description, button } => {
                    let mut row = self.row(16.0);
                    let mut left = self.column(2.0);
                    self.grow(&mut left);
                    let mut text = self.text(TEXT_LABEL, label, false);
                    (self.b.push_child)(left.ptr(), text.ptr());
                    if !description.is_empty() {
                        let mut text = self.text(TEXT_SMALL, description, true);
                        (self.b.push_child)(left.ptr(), text.ptr());
                    }
                    let mut left = self.finish(&mut left);
                    (self.b.push_child)(row.ptr(), left.ptr());
                    let mut end = self.row(0.0);
                    self.keep_width(&mut end);
                    if let Some(mut element) = self.button(&button.label, button.primary) {
                        (self.b.push_child)(end.ptr(), element.ptr());
                    }
                    let mut end = self.finish(&mut end);
                    (self.b.push_child)(row.ptr(), end.ptr());
                    Some(self.finish(&mut row))
                }
                Item::Note(text) => Some(self.text(TEXT_SMALL, text, true)),
            }
        }
    }

    /// `div().flex().flex_col().gap(gap)`
    unsafe fn column(&self, gap: f32) -> Box<Buf<DIV_SIZE>> {
        unsafe {
            let mut a = Buf::<DIV_SIZE>::new();
            let mut b = Buf::<DIV_SIZE>::new();
            let mut c = Buf::<DIV_SIZE>::new();
            let mut d = Buf::<DIV_SIZE>::new();
            (self.b.div)(a.ptr(), &LOCATION);
            (self.b.flex)(b.ptr(), a.ptr());
            (self.b.flex_col)(c.ptr(), b.ptr());
            (self.b.gap)(d.ptr(), c.ptr(), gap);
            d
        }
    }

    /// `div().flex().items_center().gap(gap)`
    unsafe fn row(&self, gap: f32) -> Box<Buf<DIV_SIZE>> {
        unsafe {
            let mut a = Buf::<DIV_SIZE>::new();
            let mut b = Buf::<DIV_SIZE>::new();
            let mut c = Buf::<DIV_SIZE>::new();
            (self.b.div)(a.ptr(), &LOCATION);
            (self.b.flex)(b.ptr(), a.ptr());
            (self.b.gap)(c.ptr(), b.ptr(), gap);
            set(self.style(&mut c), style::ALIGN_ITEMS, style::CENTER);
            c
        }
    }

    /// Takes the room left in its row, and gives it up first
    unsafe fn grow(&self, div: &mut Buf<DIV_SIZE>) {
        unsafe {
            let style = self.style(div);
            set(style, style::FLEX_GROW, some(1.0));
            set(style, style::FLEX_SHRINK, some(1.0));
        }
    }

    /// Never shrinks below what it holds
    unsafe fn keep_width(&self, div: &mut Buf<DIV_SIZE>) {
        unsafe { set(self.style(div), style::FLEX_SHRINK, some(0.0)) };
    }

    unsafe fn style(&self, div: &mut Buf<DIV_SIZE>) -> *mut u8 {
        unsafe { (self.b.style_of)(div.ptr()) }
    }

    unsafe fn finish(&self, div: &mut Buf<DIV_SIZE>) -> Element {
        let mut element = Buf::<ANY_SIZE>::new();
        unsafe { (self.b.div_into_any)(element.ptr(), div.ptr(), &LOCATION) };
        element
    }

    /// A themed card with its padding, holding `items` in a column with a divider between each two
    unsafe fn card(&self, items: Vec<Element>) -> Element {
        unsafe {
            let mut card = Buf::<CARD_SIZE>::new();
            (self.b.card_new)(card.ptr());
            let base = card.ptr();
            *base.add(CARD_PADDED) = 1;
            set(base, style::DISPLAY, 1u8);
            set(base, style::DIRECTION, 1u8);
            set(base, style::GAP, pixels(ITEM_GAP));
            set(base, style::GAP + 8, pixels(ITEM_GAP));
            for (index, mut item) in items.into_iter().enumerate() {
                if index > 0 {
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

    /// A mana Text of `variant`; `muted` text shows less strongly, for descriptions
    unsafe fn text(&self, variant: u16, text: &str, muted: bool) -> Element {
        unsafe {
            let mut string = self.shared_string(text);
            let mut value = Buf::<TEXT_SIZE>::new();
            let mut element = Buf::<ANY_SIZE>::new();
            (self.b.text_new)(value.ptr(), variant, string.ptr(), &LOCATION);
            if muted {
                set(value.ptr().add(TEXT_STYLE), style::OPACITY, some(MUTED));
            }
            (self.b.text_into_any)(element.ptr(), value.ptr(), &LOCATION);
            element
        }
    }

    /// The next control's number, id and callback box; None once they run out
    fn control(&mut self) -> Option<(&'static str, &'static RcBox)> {
        let index = self.next;
        let (ids, boxes) = (CONTROL_IDS.get()?, BOXES.get()?);
        let found = (ids.get(index).copied()?, boxes.get(index)?);
        self.next += 1;
        Some(found)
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
            // What every Discord caller does before setting the click callback: its inner element goes through one
            // step and is copied back.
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
    let cache = CACHE.try_lock().ok()?;
    let cached = cache.as_ref().filter(|cached| cached.entry == index)?;
    cached.page.control(control).map(|found| found.action().clone())
}

/// Carries out a control and asks the settings view to draw again
fn run(control: usize, on: bool, app: usize) {
    let result = std::panic::catch_unwind(|| {
        let paths = PATHS.get()?;
        let action = control_action(control)?;
        Some((action.clone(), page::act(paths, &action, on)))
    });
    match result {
        Ok(Some((_, Ok(Some(Effect::Open(target)))))) => open_target(target),
        Ok(Some((_, Ok(Some(Effect::Relaunch { plain }))))) => relaunch(plain),
        Ok(Some((action, Ok(None)))) => log_info(&format!("settings page: {action:?} set to {on}")),
        Ok(Some((action, Err(error)))) => log_warn(&format!("settings page: {action:?} not changed: {error}")),
        Ok(None) | Err(_) => {}
    }
    if let Ok(mut cache) = CACHE.try_lock() {
        *cache = None;
    }
    // Ask the settings view to draw again, so the page shows the new state.
    if let Some(builders) = BUILDERS.get()
        && ENTITY_SEEN.load(Ordering::Relaxed)
        && app != 0
    {
        unsafe { (builders.app_notify)(app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed)) };
    }
}

/// A switch on our page changed: `data` is our box's value (the control), `on` the new state, `app` Discord's `&mut App`
unsafe extern "win64" fn on_switch(data: *const usize, on: u8, _window: usize, app: usize) {
    if let Some(control) = unsafe { data.as_ref() }.copied() {
        run(control, on != 0, app);
    }
}

/// A button on our page was clicked: `data` is our box's value (the control), then the click event, the window and
/// Discord's `&mut App`
unsafe extern "win64" fn on_button(data: *const usize, _event: usize, _window: usize, app: usize) {
    if let Some(control) = unsafe { data.as_ref() }.copied() {
        run(control, true, app);
    }
}
