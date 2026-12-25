//! Adds the two Message Logger commands to the native menu for the selected row.

use std::collections::HashMap;
use std::mem::{align_of, size_of};
use std::sync::{Mutex, OnceLock};

use endcord_common::HookStatus;
use endcord_hook::Hook;
use endcord_runtime::Host;
use endcord_sigscan::Image;

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::shape;

const NAME: &str = "message_logger.menu";
const PLUGIN: &str = "message-logger";
const ACTION: &str = "messageHistory";
const MAX_ITEM_SIZE: usize = 0x270;

#[derive(Clone, Copy)]
struct Code(u32, usize, u64);

impl Code {
    fn matches(self, image: &Image<'_>) -> bool {
        let Some(function) = shape::extent(image, self.0) else { return false };
        function.end - function.begin == self.1 as u32 && shape::body(image, function).is_some_and(|body| shape::hash(&body) == self.2)
    }

    fn bounds(self) -> (u32, u32) {
        (self.0, self.0 + self.1 as u32)
    }
}

#[derive(Clone, Copy)]
struct Build {
    menu: Code,
    alloc: Code,
    string: Code,
    props: Code,
    id: Code,
    color: Code,
    grow: Code,
    receive: [Code; 2],
    size: usize,
}

// These builds return the same Vec<MenuItem>, including its Action variant and Rc callback layout.
const BUILDS: &[Build] = &[
    Build {
        menu: Code(0x0e9b692a, 13616, 0x5c2cae1df5660266),
        alloc: Code(0x0fde4146, 95, 0xe1ee2824d0482b9a),
        string: Code(0x16764276, 121, 0x1dbac1d0670899a8),
        props: Code(0x1403dba6, 235, 0xec1157542e7097ad),
        id: Code(0x11ac6b76, 132, 0x6fa820cee387a4d7),
        color: Code(0x11d9f667, 69, 0x0976ab472a49930b),
        grow: Code(0x11da5fa0, 46, 0x4a37587574f55ba9),
        receive: [Code(0x18c711d0, 724, 0x04622352cc0dbcb1), Code(0x18c714b0, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e9b6c6a, 13616, 0x5c2cae1df5660266),
        alloc: Code(0x0fde4486, 95, 0xe1ee2824d0482b9a),
        string: Code(0x167645b6, 121, 0x1dbac1d0670899a8),
        props: Code(0x1403dee6, 235, 0xec1157542e7097ad),
        id: Code(0x11ac6eb6, 132, 0x6fa820cee387a4d7),
        color: Code(0x11d9f9a7, 69, 0x0976ab472a49930b),
        grow: Code(0x11da62e0, 46, 0x4a37587574f55ba9),
        receive: [Code(0x18c716f0, 724, 0x04622352cc0dbcb1), Code(0x18c719d0, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e76ce11, 10707, 0x5d0dc4c3dadd37e0),
        alloc: Code(0x0fa6925d, 95, 0xe1ee2824d0482b9a),
        string: Code(0x174af606, 121, 0x1dbac1d0670899a8),
        props: Code(0x14b65968, 235, 0xec1157542e7097ad),
        id: Code(0x124112bc, 132, 0x6fa820cee387a4d7),
        color: Code(0x126cc000, 69, 0x0976ab472a49930b),
        grow: Code(0x101d0b90, 46, 0x4a37587574f55ba9),
        receive: [Code(0x19ad5660, 724, 0x04622352cc0dbcb1), Code(0x19ad5940, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e591a60, 10705, 0x87b94afad808895b),
        alloc: Code(0x0f872402, 95, 0xe1ee2824d0482b9a),
        string: Code(0x17118c86, 121, 0x1dbac1d0670899a8),
        props: Code(0x1481dd12, 235, 0xec1157542e7097ad),
        id: Code(0x12164312, 132, 0x6fa820cee387a4d7),
        color: Code(0x124183b0, 69, 0x0976ab472a49930b),
        grow: Code(0x1241d3a0, 46, 0x4a37587574f55ba9),
        receive: [Code(0x196f5740, 724, 0x04622352cc0dbcb1), Code(0x196f5a20, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e437f2d, 13609, 0xa33c058c183a4972),
        alloc: Code(0x0f6fa00f, 95, 0xe1ee2824d0482b9a),
        string: Code(0x16e7d486, 121, 0x1dbac1d0670899a8),
        props: Code(0x145c3501, 235, 0xec1157542e7097ad),
        id: Code(0x11f38353, 132, 0x6fa820cee387a4d7),
        color: Code(0x121e5de8, 69, 0x0976ab472a49930b),
        grow: Code(0x121eadd0, 46, 0x4a37587574f55ba9),
        receive: [Code(0x194174b0, 724, 0x04622352cc0dbcb1), Code(0x19417790, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e3a0215, 13609, 0x9fed449fda46467c),
        alloc: Code(0x0f66ca01, 95, 0xe1ee2824d0482b9a),
        string: Code(0x16ca5a06, 121, 0x1dbac1d0670899a8),
        props: Code(0x14417ac7, 235, 0xec1157542e7097ad),
        id: Code(0x11dcca61, 132, 0x6fa820cee387a4d7),
        color: Code(0x1207a57d, 69, 0x0976ab472a49930b),
        grow: Code(0x1207f440, 46, 0x4a37587574f55ba9),
        receive: [Code(0x1923c6d0, 724, 0x04622352cc0dbcb1), Code(0x1923c9b0, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e3a94a5, 13609, 0xe2d7f2119bfdf7b3),
        alloc: Code(0x0f66e5cb, 95, 0xe1ee2824d0482b9a),
        string: Code(0x16d836b6, 121, 0x1dbac1d0670899a8),
        props: Code(0x144e27ad, 235, 0xec1157542e7097ad),
        id: Code(0x11e725df, 132, 0x6fa820cee387a4d7),
        color: Code(0x1211e218, 69, 0x0976ab472a49930b),
        grow: Code(0x121230e0, 46, 0x4a37587574f55ba9),
        receive: [Code(0x1932afe0, 724, 0x04622352cc0dbcb1), Code(0x1932b2c0, 518, 0x7ee8e264b0912d1c)],
        size: 0x220,
    },
    Build {
        menu: Code(0x0e8f036d, 10688, 0x755016119d632360),
        alloc: Code(0x0fc0a87d, 95, 0xe1ee2824d0482b9a),
        string: Code(0x17830b16, 121, 0x1dbac1d0670899a8),
        props: Code(0x14ec804f, 241, 0xfbb0053d3582d480),
        id: Code(0x1272923f, 132, 0x2e3b638495bd8b07),
        color: Code(0x129e2e76, 69, 0x5b2f43234cfd83ea),
        grow: Code(0x129e7eea, 46, 0x9a639a085a93cf99),
        receive: [Code(0x19ef5f70, 724, 0x04622352cc0dbcb1), Code(0x19ef6250, 518, 0x7ee8e264b0912d1c)],
        size: 0x270,
    },
];

#[repr(C)]
struct Menu {
    capacity: usize,
    items: *mut u8,
    length: usize,
}

type SharedString = [u64; 3];
// SysV passes the menu width in xmm0 independently of the integer arguments.
type BuildMenu = unsafe extern "C-unwind" fn(*mut Menu, *const u8, usize, usize, usize, usize, usize, usize, f32) -> *mut Menu;
type Alloc = unsafe extern "C" fn(usize, usize) -> *mut u8;
type StringNew = unsafe extern "C" fn(*mut SharedString, *const u8, usize) -> *mut SharedString;
type PropsNew = unsafe extern "C" fn(*mut u8, *const SharedString, u8, u8) -> *mut u8;
type WithId = unsafe extern "C" fn(*mut u8, *mut u8, *const u8, usize) -> *mut u8;
type WithColor = unsafe extern "C" fn(*mut u8, *mut u8, u8) -> *mut u8;
type Grow = unsafe extern "C" fn(*mut Menu);

struct Builders {
    original: BuildMenu,
    alloc: Alloc,
    string: StringNew,
    props: PropsNew,
    id: WithId,
    color: WithColor,
    grow: Grow,
    size: usize,
}

static MENU: OnceLock<Builders> = OnceLock::new();

fn unique_body(name: &str, code: Code, mut candidates: impl Iterator<Item = u32>) -> Result<Code, String> {
    let address = candidates.next().ok_or_else(|| format!("{name}: measured body missing"))?;
    if candidates.next().is_some() {
        return Err(format!("{name}: ambiguous measured body"));
    }
    Ok(Code(address, code.1, code.2))
}

impl Build {
    fn matches(self, image: &Image<'_>) -> bool {
        [self.menu, self.alloc, self.string, self.props, self.id, self.color, self.grow, self.receive[0], self.receive[1]]
            .iter()
            .all(|body| body.matches(image))
    }

    fn resolve_helpers(self, image: &Image<'_>, menu: Code) -> Result<Self, String> {
        let find = |name: &str, code: Code, callers: Option<&[u32]>| {
            let candidates = shape::matching_bodies(image, code.1, code.2).filter(|address| callers.is_none_or(|targets| targets.contains(address)));
            unique_body(name, code, candidates)
        };
        let targets = shape::callees(image, menu.0, menu.1).ok_or("cannot read menu calls")?;
        // These helpers have multiple identical copies in Phoenix. The menu's actual
        // call targets distinguish the appropriate allocator and ID builder.
        let result = Self {
            menu,
            alloc: find("allocator", self.alloc, Some(&targets))?,
            string: find("shared string", self.string, None)?,
            props: find("action props", self.props, None)?,
            id: find("action id", self.id, Some(&targets))?,
            color: find("action color", self.color, None)?,
            grow: find("menu growth", self.grow, Some(&targets))?,
            receive: [find("first receiver", self.receive[0], None)?, find("second receiver", self.receive[1], None)?],
            size: self.size,
        };
        if !result.matches(image) {
            return Err("message menu or receiver bounds changed".into());
        }
        Ok(result)
    }
}

fn relocate(image: &Image<'_>, templates: &[Build]) -> Result<Build, String> {
    let mut matched = None;
    for (index, build) in templates.iter().enumerate() {
        let menu = build.menu;
        if templates[..index].iter().any(|other| other.menu.2 == menu.2 && other.menu.1 == menu.1) {
            continue;
        }
        for rva in shape::matching_bodies(image, menu.1, menu.2) {
            if matched.is_some() {
                return Err("multiple measured menu bodies found".into());
            }
            matched = Some((build, Code(rva, menu.1, menu.2)));
        }
    }
    let (build, menu) = matched.ok_or("the message menu changed")?;
    build.resolve_helpers(image, menu)
}

fn measured(image: &Image<'_>) -> Result<Build, String> {
    if let Some(build) = BUILDS.iter().find(|build| build.matches(image)) {
        return Ok(*build);
    }
    relocate(image, BUILDS)
}

pub(crate) fn check(image: &Image<'_>) -> Result<String, String> {
    let build = measured(image)?;
    for witness in [build.menu, build.receive[0], build.receive[1]] {
        let code = image.read(witness.0, witness.1).ok_or("function is outside the image")?;
        endcord_hook::plan(code, u64::from(witness.0)).map_err(|error| error.to_string())?;
    }
    Ok(format!("menu and both receivers verified at {:#x}", build.menu.0))
}

/// # Safety
/// The executable is mapped at base and Discord has not started running its threads.
pub(crate) unsafe fn install(image: &Image<'_>, base: usize, log: &Log, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    if guard::held_back(Feature::MessageHistory, NAME, statuses) {
        return;
    }
    let result = (|| {
        let build = measured(image)?;
        // SAFETY: all the measured bodies matched and this is still init.
        unsafe { crate::local_messages::install(image, base, build.alloc.0 as usize, build.receive.map(Code::bounds), hooks) }?;
        let (begin, end) = build.menu.bounds();
        // SAFETY: the main image is live at base and the builder has the measured ABI.
        let code = unsafe { crate::live_code(image, Some(base), begin, end) }.ok_or("the message menu is not mapped")?;
        // SAFETY: the measured menu builder is wholly contained in this slice.
        let hook = unsafe { Hook::install(code, build_menu as *const () as usize) }.map_err(|error| error.to_string())?;
        let at = |code: Code| base + code.0 as usize;
        // SAFETY: each function was measured on this exact build and is called with its own signature.
        let builders = unsafe {
            Builders {
                original: std::mem::transmute::<usize, BuildMenu>(hook.original()),
                alloc: std::mem::transmute::<usize, Alloc>(at(build.alloc)),
                string: std::mem::transmute::<usize, StringNew>(at(build.string)),
                props: std::mem::transmute::<usize, PropsNew>(at(build.props)),
                id: std::mem::transmute::<usize, WithId>(at(build.id)),
                color: std::mem::transmute::<usize, WithColor>(at(build.color)),
                grow: std::mem::transmute::<usize, Grow>(at(build.grow)),
                size: build.size,
            }
        };
        _ = MENU.set(builders);
        guard::trampoline(hook.original(), Feature::MessageHistory);
        hooks.push(hook);
        crate::local_messages::enable();
        Ok(())
    })();
    match &result {
        Ok(()) => log.info("message logger: native actions ready"),
        Err(problem) => log.info(&format!("message logger: native actions unavailable ({problem})")),
    }
    statuses.push(HookStatus { name: NAME.into(), active: result.is_ok(), problem: result.err() });
}

#[repr(C)]
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Target {
    id: u64,
    channel: u64,
}

impl Target {
    fn request(self, action: &str) -> String {
        format!(r#"{{"action":"{action}","id":"{}","channelId":"{}"}}"#, self.id, self.channel)
    }

    fn view(self) -> String {
        format!(r#"{{"id":"{}","channelId":"{}"}}"#, self.id, self.channel)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Actions {
    gone: bool,
    edited: bool,
}

const MAX_ROWS: usize = 5000;
static ROWS: Mutex<Option<HashMap<Target, Actions>>> = Mutex::new(None);

const MAX_PLUGIN_ITEMS: usize = 32;
const MAX_LABEL: usize = 80;
const MAX_PLUGIN: usize = 64;
const MAX_KEY: usize = 24;

#[derive(Clone)]
struct PluginMenuItem {
    plugin: String,
    key: String,
    label: String,
}

static PLUGIN_ITEMS: Mutex<Vec<PluginMenuItem>> = Mutex::new(Vec::new());

/// Adds an item for a running plugin when the native menu hook is in place. Returns false elsewhere.
pub(crate) fn menu_item_add(plugin: &str, key: &str, label: &str) -> bool {
    if MENU.get().is_none() {
        return false;
    }
    remember_item(plugin, key, label)
}

fn remember_item(plugin: &str, key: &str, label: &str) -> bool {
    let label = label.trim();
    if label.is_empty() || label.len() > MAX_LABEL || plugin.is_empty() || plugin.len() > MAX_PLUGIN || key.is_empty() || key.len() > MAX_KEY {
        return false;
    }
    let Ok(mut items) = PLUGIN_ITEMS.lock() else { return false };
    if !items.iter().any(|item| item.plugin == plugin && item.key == key) && items.len() >= MAX_PLUGIN_ITEMS {
        return false;
    }
    items.retain(|item| !(item.plugin == plugin && item.key == key));
    items.push(PluginMenuItem { plugin: plugin.to_owned(), key: key.to_owned(), label: label.to_owned() });
    true
}

pub(crate) fn menu_item_remove(plugin: &str, key: &str) {
    if let Ok(mut items) = PLUGIN_ITEMS.lock() {
        items.retain(|item| !(item.plugin == plugin && item.key == key));
    }
}

fn plugin_items() -> Vec<PluginMenuItem> {
    PLUGIN_ITEMS.lock().map(|items| items.clone()).unwrap_or_default()
}

pub(crate) fn publish(id: &str, channel: &str, gone: bool, edited: bool) {
    let (Ok(id), Ok(channel)) = (id.parse::<u64>(), channel.parse::<u64>()) else { return };
    if id == 0 || channel == 0 {
        return;
    }
    let Ok(mut rows) = ROWS.lock() else { return };
    let rows = rows.get_or_insert_with(HashMap::new);
    let target = Target { id, channel };
    if !gone && !edited {
        rows.remove(&target);
    } else if rows.len() < MAX_ROWS || rows.contains_key(&target) {
        rows.insert(target, Actions { gone, edited });
    }
}

pub(crate) fn clear() {
    if let Ok(mut rows) = ROWS.lock() {
        *rows = None;
    }
}

fn actions_for(target: Target) -> Option<Actions> {
    ROWS.try_lock().ok()?.as_ref()?.get(&target).copied()
}

unsafe extern "C-unwind" fn build_menu(
    out: *mut Menu,
    input: *const u8,
    a2: usize,
    a3: usize,
    a4: usize,
    a5: usize,
    a6: usize,
    a7: usize,
    width: f32,
) -> *mut Menu {
    let _scope = guard::enter(Feature::MessageHistory);
    let builders = MENU.get().expect("message menu hook installed during init");
    let target = if input.is_null() {
        None
    } else {
        // SAFETY: input is a live MessageContextMenuInput. These two fields are read by the original too.
        let target = unsafe { Target { id: input.add(0x98).cast::<u64>().read_unaligned(), channel: input.add(0x90).cast::<u64>().read_unaligned() } };
        (target.id != 0 && target.channel != 0).then_some(target)
    };
    // SAFETY: passes Discord's own arguments back to its builder. It consumes input.
    let result = guard::discord(|| unsafe { (builders.original)(out, input, a2, a3, a4, a5, a6, a7, width) });
    if let Some(target) = target
        && !out.is_null()
    {
        if let Some(actions) = actions_for(target) {
            // SAFETY: out holds the Vec from the original builder, and we are still on Discord's UI thread.
            unsafe {
                if actions.gone {
                    add(out, target, "Toggle Deleted Highlight", "endcord-ml-highlight", &TOGGLE, false, builders);
                }
                if actions.gone || actions.edited {
                    add(out, target, "Remove Message History", "endcord-ml-history", &REMOVE, true, builders);
                }
            }
        }
        let items = plugin_items();
        if !items.is_empty() {
            // SAFETY: same menu builder, same UI thread; labels and captures are copied into Discord's allocations.
            unsafe {
                for item in &items {
                    add_plugin_item(out, target, item, builders);
                }
            }
        }
    }
    result
}

#[repr(C)]
struct Capture {
    strong: usize,
    weak: usize,
    target: Target,
}

#[repr(C)]
struct Vtable {
    drop_value: usize,
    size: usize,
    align: usize,
    call_once: Click,
    call_mut: Click,
    call: Click,
}

type Click = unsafe extern "C" fn(*const u8, usize, usize, usize);

const fn vtable(call: Click, size: usize, align: usize) -> Vtable {
    Vtable { drop_value: 0, size, align, call_once: call, call_mut: call, call }
}

static TOGGLE: Vtable = vtable(toggle, size_of::<Target>(), align_of::<Target>());
static REMOVE: Vtable = vtable(remove, size_of::<Target>(), align_of::<Target>());

unsafe extern "C" fn toggle(target: *const u8, _event: usize, _window: usize, _app: usize) {
    let _scope = guard::enter(Feature::MessageHistory);
    // SAFETY: the callback's capture was allocated and populated in add().
    click(unsafe { *target.cast::<Target>() }, "toggle");
}

unsafe extern "C" fn remove(target: *const u8, _event: usize, _window: usize, _app: usize) {
    let _scope = guard::enter(Feature::MessageHistory);
    // SAFETY: the callback's capture was allocated and populated in add().
    click(unsafe { *target.cast::<Target>() }, "remove");
}

#[repr(C)]
struct PluginValue {
    target: Target,
    plugin: [u8; MAX_PLUGIN],
    plugin_len: u16,
    key: [u8; MAX_KEY],
    key_len: u16,
}

#[repr(C)]
struct PluginCapture {
    strong: usize,
    weak: usize,
    value: PluginValue,
}

static PLUGIN_MENU: Vtable = vtable(plugin_click, size_of::<PluginValue>(), align_of::<PluginValue>());

unsafe extern "C" fn plugin_click(value: *const u8, _event: usize, _window: usize, _app: usize) {
    let _scope = guard::enter(Feature::MessageHistory);
    // SAFETY: the callback's capture was allocated and populated in add_plugin_item().
    let value = unsafe { &*value.cast::<PluginValue>() };
    let plugin = std::str::from_utf8(&value.plugin[..usize::from(value.plugin_len)]).unwrap_or("").to_owned();
    let key = std::str::from_utf8(&value.key[..usize::from(value.key_len)]).unwrap_or("").to_owned();
    if plugin.is_empty() || key.is_empty() {
        return;
    }
    let target = value.target.view();
    let Some(loader) = crate::running::loader() else { return };
    let post_plugin = plugin.clone();
    if !loader.engine.try_post(move |engine| {
        _ = engine.action_data(&post_plugin, &key, &target);
    }) {
        loader.host.toast(&plugin, "The message menu is busy. Please try again.");
    }
}

pub(crate) fn delivered(ticket: u64) {
    if let Some(loader) = crate::running::loader()
        && !loader.engine.try_post(move |engine| {
            let confirmation = format!(r#"{{"action":"delivered","ticket":"{ticket}"}}"#);
            _ = engine.action_data(PLUGIN, ACTION, &confirmation);
        })
    {
        loader.log.warn("Message Logger: delivery confirmation rejected by plugin queue");
    }
}

fn click(target: Target, action: &'static str) {
    if let Some(loader) = crate::running::loader()
        && !loader.engine.try_post(move |engine| {
            _ = engine.action_data(PLUGIN, ACTION, &target.request(action));
        })
    {
        loader.host.toast(PLUGIN, "Message Logger is busy. Please try again.");
    }
}

unsafe fn add(out: *mut Menu, target: Target, label: &str, id: &str, vtable: &'static Vtable, danger: bool, builders: &Builders) {
    // SAFETY: all buffers follow the verified Linux MenuItem layout. Discord owns and frees the Rc and Vec.
    unsafe {
        let capture = (builders.alloc)(size_of::<Capture>(), align_of::<Capture>()).cast::<Capture>();
        if capture.is_null() {
            return;
        }
        capture.write(Capture { strong: 1, weak: 1, target });
        let mut item = [0u8; MAX_ITEM_SIZE];
        let raw = item.as_mut_ptr();
        raw.cast::<u64>().write(2); // MenuItem::Action
        raw.add(0x10).cast::<*mut Capture>().write(capture);
        raw.add(0x18).cast::<*const Vtable>().write(vtable);
        let mut text = [0; 3];
        (builders.string)(&mut text, label.as_ptr(), label.len());
        (builders.props)(raw.add(0x20), &text, 0, 0);

        let mut built = [0u8; MAX_ITEM_SIZE];
        (builders.id)(built.as_mut_ptr(), item.as_mut_ptr(), id.as_ptr(), id.len());
        if danger {
            (builders.color)(item.as_mut_ptr(), built.as_mut_ptr(), 2);
            std::ptr::copy_nonoverlapping(item.as_ptr(), built.as_mut_ptr(), builders.size);
        }
        if (*out).length == (*out).capacity {
            (builders.grow)(out);
        }
        std::ptr::copy_nonoverlapping(built.as_ptr(), (*out).items.add((*out).length * builders.size), builders.size);
        (*out).length += 1;
    }
}

unsafe fn add_plugin_item(out: *mut Menu, target: Target, item: &PluginMenuItem, builders: &Builders) {
    let plugin = item.plugin.as_bytes();
    let key = item.key.as_bytes();
    if plugin.len() > MAX_PLUGIN || key.len() > MAX_KEY {
        return;
    }
    // SAFETY: same Item and Rc layouts as add(), with the value holding the plugin and key by value.
    unsafe {
        let capture = (builders.alloc)(size_of::<PluginCapture>(), align_of::<PluginCapture>()).cast::<PluginCapture>();
        if capture.is_null() {
            return;
        }
        let mut value = PluginValue { target, plugin: [0; MAX_PLUGIN], plugin_len: plugin.len() as u16, key: [0; MAX_KEY], key_len: key.len() as u16 };
        value.plugin[..plugin.len()].copy_from_slice(plugin);
        value.key[..key.len()].copy_from_slice(key);
        capture.write(PluginCapture { strong: 1, weak: 1, value });

        let mut entry = [0u8; MAX_ITEM_SIZE];
        let raw = entry.as_mut_ptr();
        raw.cast::<u64>().write(2);
        raw.add(0x10).cast::<*mut PluginCapture>().write(capture);
        raw.add(0x18).cast::<*const Vtable>().write(&PLUGIN_MENU);
        let mut text = [0; 3];
        (builders.string)(&mut text, item.label.as_ptr(), item.label.len());
        (builders.props)(raw.add(0x20), &text, 0, 0);

        let mut built = [0u8; MAX_ITEM_SIZE];
        let id = format!("endcord-menu-{}-{}", item.plugin, item.key);
        (builders.id)(built.as_mut_ptr(), entry.as_mut_ptr(), id.as_ptr(), id.len());
        if (*out).length == (*out).capacity {
            (builders.grow)(out);
        }
        std::ptr::copy_nonoverlapping(built.as_ptr(), (*out).items.add((*out).length * builders.size), builders.size);
        (*out).length += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use endcord_sigscan::Layout;

    #[test]
    fn plugin_menu_items_are_bounded_and_removed_by_key() {
        assert!(remember_item("menu", "menu:0", "Copy ID"));
        assert!(!remember_item("menu", "menu:1", ""));
        assert!(!remember_item("menu", "menu:2", " "));
        assert!(remember_item("menu", "menu:0", "Copy ID"));
        assert_eq!(plugin_items().len(), 1);
        for index in 0..MAX_PLUGIN_ITEMS + 4 {
            _ = remember_item("other", &format!("menu:{index}"), "Item");
        }
        assert_eq!(plugin_items().len(), MAX_PLUGIN_ITEMS);
        menu_item_remove("menu", "menu:0");
        assert!(plugin_items().iter().all(|item| item.plugin != "menu"));
        for item in plugin_items() {
            menu_item_remove(&item.plugin, &item.key);
        }
        assert!(plugin_items().is_empty());
    }

    #[test]
    fn menu_state_is_scoped_to_the_channel_and_removed_on_stop() {
        let target = Target { id: 11, channel: 22 };
        publish("11", "22", true, false);
        assert_eq!(actions_for(target), Some(Actions { gone: true, edited: false }));
        assert_eq!(actions_for(Target { channel: 33, ..target }), None);
        publish("11", "22", false, true);
        assert_eq!(actions_for(target), Some(Actions { gone: false, edited: true }));
        publish("11", "22", false, false);
        assert_eq!(actions_for(target), None);
        publish("11", "22", true, true);
        clear();
        assert_eq!(actions_for(target), None);
    }

    #[test]
    fn ambiguous_and_missing_bodies_are_rejected() {
        let template = Code(0, 95, 1);
        assert!(unique_body("allocator", template, std::iter::empty()).is_err());
        assert!(unique_body("allocator", template, [1, 2].into_iter()).is_err());
        assert_eq!(unique_body("allocator", template, [2].into_iter()).unwrap().0, 2);
    }

    fn field_change(image: &Image<'_>, file: &[u8], code: Code, register: iced_x86::Register, offset: u64) -> usize {
        use iced_x86::{Decoder, DecoderOptions};
        let body = image.read(code.0, code.1).unwrap();
        let mut decoder = Decoder::with_ip(64, body, u64::from(code.0), DecoderOptions::NONE);
        while decoder.can_decode() {
            let at = decoder.position();
            let instruction = decoder.decode();
            if instruction.memory_base() == register && instruction.memory_displacement64() == offset {
                let field = decoder.get_constant_offsets(&instruction);
                assert_eq!(field.displacement_size(), 4);
                return body.as_ptr() as usize - file.as_ptr() as usize + at + field.displacement_offset();
            }
        }
        panic!("missing layout witness for {register:?} + {offset:#x}");
    }

    #[test]
    #[ignore = "requires a measured Linux Phoenix executable"]
    fn relocate_menu_and_color_without_recorded_addresses() {
        let path = std::env::var_os("ENDCORD_PHOENIX_EXE").expect("set ENDCORD_PHOENIX_EXE");
        let mut bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes, Layout::File).unwrap();
        let known = measured(&image).unwrap();
        let mut template = known;
        for body in
            [&mut template.menu, &mut template.alloc, &mut template.string, &mut template.props, &mut template.id, &mut template.color, &mut template.grow]
        {
            body.0 = 0;
        }
        for receiver in &mut template.receive {
            receiver.0 = 0;
        }
        assert!(!template.matches(&image));
        let moved = relocate(&image, &[template]).unwrap();
        let mut incompatible = template;
        incompatible.menu.2 ^= 1;
        assert!(relocate(&image, &[incompatible]).is_err());
        assert_eq!(moved.menu.0, known.menu.0);
        assert_eq!(moved.receive.map(Code::bounds), known.receive.map(Code::bounds));
        assert!(moved.matches(&image));
        let tint = crate::message_tint::test_relocation(&image);
        let input_register = match known.menu.2 {
            0x87b94afad808895b | 0x5d0dc4c3dadd37e0 | 0x755016119d632360 => iced_x86::Register::RBX,
            _ => iced_x86::Register::R13,
        };
        let menu_field = field_change(&image, &bytes, known.menu, input_register, 0x98);
        let color_field = field_change(&image, &bytes, Code(tint.rva, tint.len, tint.hash), iced_x86::Register::R12, 0x1f8);
        drop(image);
        // Patch only the in-memory file copy. A changed field must disable just its own hook.
        bytes[menu_field] ^= 8;
        let changed = Image::parse(&bytes, Layout::File).unwrap();
        assert!(measured(&changed).is_err());
        assert!(crate::message_tint::check(&changed).is_ok());
        drop(changed);
        bytes[menu_field] ^= 8;
        bytes[color_field] ^= 8;
        let changed = Image::parse(&bytes, Layout::File).unwrap();
        assert!(measured(&changed).is_ok());
        assert!(crate::message_tint::check(&changed).is_err());
    }
}
