//! Endcord's pages drawn inside Discord's own settings view, with Discord's own components. This is Endcord's only
//! settings screen (`ENDCORD_NATIVE_PAGE=0` turns it off). Written from reading the build's code, so it only turns on
//! for the build its functions were measured on (`native_map`), after every one checks out; on any other build the
//! rows open Endcord's folder instead.
//!
//! - **Opening.** A click on an Endcord row sets the selected section to 0 — a real section Discord draws as an empty
//!   page and that no sidebar row uses, so a click on any real row afterwards is always a change — and marks our page
//!   open. The sidebar's selected-section mapping is redirected so our row is the highlighted one while it is open, and
//!   the label lookup answers section 0 with our title.
//! - **Drawing.** While open, the section view builds a column: a heading, lines of text, and one Discord settings
//!   switch row per row of [`endcord_common::page`], in its order. If anything isn't ready, Discord's own (empty)
//!   section 0 draws.
//! - **Switches.** Each row's change callback is an `Rc<dyn Fn>` whose box is ours and never freed (its count starts
//!   high), and whose vtable calls [`on_switch`]: the change is written to the files the loader watches, and the
//!   settings view is asked to redraw.
//! - **Closing.** Any real section being loaded closes our page.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use endcord_common::Paths;
use endcord_common::page::{self, Block, Catalog, Effect, Page};
use endcord_sigscan::Image;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, VirtualProtect};

use crate::log::Log;
use crate::native_map::{self, ANY_SIZE, DIV_SIZE, SHARED_STRING_SIZE, SWITCH_CALLBACK, SWITCH_SIZE, TEXT_BODY, TEXT_HEADING, TEXT_SIZE};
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
/// The most rows a page shows; each has its own callback box and element id
const MAX_ROWS: usize = 256;
/// How long a built page is reused before the files are read again
const REFRESH: Duration = Duration::from_millis(1500);
/// Space between the page's blocks, in pixels
const GAP: f32 = 16.0;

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

/// The box an `Rc<dyn Fn>` points at: counts, then the value (the row index)
#[repr(C)]
struct RcBox {
    strong: usize,
    weak: usize,
    row: usize,
}

/// `[drop_in_place, size, align, call_once, call_mut, call]`
#[repr(C)]
struct FnVtable([usize; 6]);

static BOXES: OnceLock<&'static [RcBox]> = OnceLock::new();
static ROW_IDS: OnceLock<Vec<&'static str>> = OnceLock::new();
static VTABLE: OnceLock<FnVtable> = OnceLock::new();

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
        }
    };

    // The callback boxes, element ids and vtable live for the process.
    let boxes: Vec<RcBox> = (0..MAX_ROWS).map(|row| RcBox { strong: 1 << 48, weak: 1 << 48, row }).collect();
    _ = BOXES.set(Box::leak(boxes.into_boxed_slice()));
    _ = ROW_IDS.set((0..MAX_ROWS).map(|row| &*Box::leak(format!("endcord-row-{row}").into_boxed_str())).collect());
    let call = on_switch as *const () as usize;
    _ = VTABLE.set(FnVtable([0, std::mem::size_of::<usize>(), std::mem::align_of::<usize>(), call, call, call]));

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
    unsafe { build(builders, &page, out as *mut u8) };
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
        page.truncate_rows(MAX_ROWS);
        *cache = Some(Cached { entry: index, built: Instant::now(), page, catalog });
    }
    Some(cache.as_ref()?.page.clone())
}

/// Builds `page` and writes it to `out` as one element
///
/// # Safety
/// On Discord's UI thread, inside a render; `out` is a 0x20-byte element slot.
unsafe fn build(b: &Builders, page: &Page, out: *mut u8) {
    let loc = &LOCATION as *const Location;
    let mut steps = [Buf::<DIV_SIZE>::new(), Buf::<DIV_SIZE>::new(), Buf::<DIV_SIZE>::new(), Buf::<DIV_SIZE>::new()];
    let [a, bb, c, root] = &mut steps;
    unsafe {
        (b.div)(a.ptr(), loc);
        (b.flex)(bb.ptr(), a.ptr());
        (b.flex_col)(c.ptr(), bb.ptr());
        (b.gap)(root.ptr(), c.ptr(), GAP);
        push_text(b, root.ptr(), TEXT_HEADING, &page.title);
        let switches = (BOXES.get(), ROW_IDS.get(), VTABLE.get());
        let mut row_index = 0;
        for block in &page.blocks {
            let row = match block {
                Block::Text(line) => {
                    push_text(b, root.ptr(), TEXT_BODY, line);
                    continue;
                }
                // Only two text styles are measured; a section title is body text in capitals, as Discord's own
                // settings write theirs.
                Block::Heading(title) => {
                    push_text(b, root.ptr(), TEXT_BODY, &title.to_uppercase());
                    continue;
                }
                Block::Row(row) => row,
            };
            let (Some(boxes), Some(ids), Some(vtable)) = switches else { continue };
            if row_index >= MAX_ROWS {
                break;
            }
            let id = ids[row_index];
            let mut first = Buf::<SWITCH_SIZE>::new();
            let mut second = Buf::<SWITCH_SIZE>::new();
            let mut third = Buf::<SWITCH_SIZE>::new();
            (b.switch_new)(first.ptr(), id.as_ptr(), id.len(), row.on);
            let mut label = shared_string(b, &row.label);
            (b.switch_label)(second.ptr(), first.ptr(), label.ptr());
            let finished = if row.description.is_empty() {
                &mut second
            } else {
                let mut description = shared_string(b, &row.description);
                (b.switch_description)(third.ptr(), second.ptr(), description.ptr());
                &mut third
            };
            let callback = finished.ptr().add(SWITCH_CALLBACK);
            std::ptr::write_unaligned(callback as *mut usize, &boxes[row_index] as *const RcBox as usize);
            std::ptr::write_unaligned(callback.add(8) as *mut usize, vtable as *const FnVtable as usize);
            let mut element = Buf::<ANY_SIZE>::new();
            (b.switch_into_any)(element.ptr(), finished.ptr(), loc);
            (b.push_child)(root.ptr(), element.ptr());
            row_index += 1;
        }
        (b.div_into_any)(out, root.ptr(), loc);
    }
}

/// A SharedString holding a copy of `text`
///
/// # Safety
/// On Discord's UI thread.
unsafe fn shared_string(b: &Builders, text: &str) -> Box<Buf<SHARED_STRING_SIZE>> {
    let mut string = Buf::<SHARED_STRING_SIZE>::new();
    unsafe { (b.shared_string)(string.ptr(), text.as_ptr(), text.len()) };
    string
}

/// Appends a mana Text of `variant` to the column
///
/// # Safety
/// On Discord's UI thread, inside a render; `column` is a Div.
unsafe fn push_text(b: &Builders, column: *mut u8, variant: u16, text: &str) {
    let loc = &LOCATION as *const Location;
    let mut string = unsafe { shared_string(b, text) };
    let mut value = Buf::<TEXT_SIZE>::new();
    let mut element = Buf::<ANY_SIZE>::new();
    unsafe {
        (b.text_new)(value.ptr(), variant, string.ptr(), loc);
        (b.text_into_any)(element.ptr(), value.ptr(), loc);
        (b.push_child)(column, element.ptr());
    }
}

/// A switch on our page changed: `data` is our box's value (the row), `on` the new state, `app` Discord's `&mut App`
unsafe extern "win64" fn on_switch(data: *const usize, on: u8, _window: usize, app: usize) {
    let result = std::panic::catch_unwind(|| {
        let row = unsafe { data.as_ref() }.copied()?;
        let index = open_entry()?;
        let paths = PATHS.get()?;
        let action = {
            let cache = CACHE.try_lock().ok()?;
            let cached = cache.as_ref().filter(|cached| cached.entry == index)?;
            cached.page.row(row)?.action.clone()
        };
        Some((action.clone(), page::act(paths, &action, on != 0)))
    });
    match result {
        Ok(Some((_, Ok(Some(Effect::Open(target)))))) => open_target(target),
        Ok(Some((_, Ok(Some(Effect::Relaunch { plain }))))) => relaunch(plain),
        Ok(Some((action, Ok(None)))) => log_info(&format!("settings page: {action:?} set to {}", on != 0)),
        Ok(Some((action, Err(error)))) => log_warn(&format!("settings page: {action:?} not changed: {error}")),
        Ok(None) | Err(_) => {}
    }
    if let Ok(mut cache) = CACHE.try_lock() {
        *cache = None;
    }
    // Ask the settings view to draw again, so the switch shows the new state.
    if let Some(builders) = BUILDERS.get()
        && ENTITY_SEEN.load(Ordering::Relaxed)
        && app != 0
    {
        unsafe { (builders.app_notify)(app as *mut u8, ENTITY_INDEX.load(Ordering::Relaxed), ENTITY_VERSION.load(Ordering::Relaxed)) };
    }
}
