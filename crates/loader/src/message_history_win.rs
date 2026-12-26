//! Adds plugin rows to Phoenix's native message context menu on Windows.

use std::mem::{align_of, size_of};
use std::sync::OnceLock;

use endcord_common::HookStatus;
use endcord_hook::Hook;
use endcord_runtime::Host;
use endcord_sigscan::Image;

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::shape;

const NAME: &str = "message_logger.menu";
const MAX_ITEM_SIZE: usize = 0x280;
const MAX_PLUGIN_ITEMS: usize = 32;
const MAX_LABEL: usize = 80;
const MAX_PLUGIN: usize = 64;
const MAX_KEY: usize = 24;

#[derive(Clone, Copy)]
struct Code {
    rva: u32,
    len: u32,
    hash: u64,
}

impl Code {
    fn matches(self, image: &Image<'_>) -> bool {
        image.read(self.rva, self.len as usize).and_then(|code| shape::mask(code, self.rva)).is_some_and(|masked| shape::hash(&masked) == self.hash)
    }
}

#[derive(Clone, Copy)]
struct Build {
    menu: Code,
    alloc: Code,
    string: Code,
    props: Code,
    set_id: Code,
    grow: Code,
    size: usize,
}

// Every helper was measured on these builds, with the Win64 argument order.
const BUILDS: &[Build] = &[
    // Windows Stable 2.0.102170 and PTB 2.0.102154
    Build {
        menu: Code { rva: 0x060f0a8a, len: 0x3027, hash: 0xcb9578727717078c },
        alloc: Code { rva: 0x069901c0, len: 0x5d, hash: 0x22d2b8b6287d8e65 },
        string: Code { rva: 0x0dd06383, len: 0x71, hash: 0xf7c8bdf0ec7569f4 },
        props: Code { rva: 0x0a0c6b23, len: 0xe2, hash: 0x47db630cb43a258f },
        set_id: Code { rva: 0x08b5f315, len: 0x98, hash: 0x0cbc42fdad3784a3 },
        grow: Code { rva: 0x08a33990, len: 0x36, hash: 0x2dd3f4acc33e6089 },
        size: 0x220,
    },
    // Windows Canary 2.0.102221
    Build {
        menu: Code { rva: 0x05c47bd1, len: 0x2874, hash: 0xd028900b9be0551c },
        alloc: Code { rva: 0x05ec77c0, len: 0x5d, hash: 0x22d2b8b6287d8e65 },
        string: Code { rva: 0x0d1d71fb, len: 0x71, hash: 0xf7c8bdf0ec7569f4 },
        props: Code { rva: 0x0b1da625, len: 0xe4, hash: 0x6a2e5eecb42e8992 },
        set_id: Code { rva: 0x09597bf4, len: 0x98, hash: 0x462d68bb84b105e3 },
        grow: Code { rva: 0x09756db9, len: 0x36, hash: 0x0b4e5702b483fff9 },
        size: 0x270,
    },
];

#[repr(C)]
struct Menu {
    capacity: usize,
    items: *mut u8,
    length: usize,
}

type BuildMenu = unsafe extern "C-unwind" fn(*mut Menu, *const u8, usize, usize, f32, usize, usize) -> *mut Menu;
type Alloc = unsafe extern "C" fn(usize, usize) -> *mut u8;
type StringNew = unsafe extern "C" fn(*mut u8, *const u8, usize) -> *mut u8;
type PropsNew = unsafe extern "C" fn(*mut u8, *const u8, u8, u8) -> *mut u8;
type SetId = unsafe extern "C" fn(*mut u8, *const u8, *const u8, usize) -> *mut u8;
type Grow = unsafe extern "C" fn(*mut Menu);

struct Builders {
    original: BuildMenu,
    alloc: Alloc,
    string: StringNew,
    props: PropsNew,
    set_id: SetId,
    grow: Grow,
    size: usize,
}

static MENU: OnceLock<Builders> = OnceLock::new();

fn measured(image: &Image<'_>) -> Result<Build, String> {
    BUILDS
        .iter()
        .copied()
        .find(|build| [build.menu, build.alloc, build.string, build.props, build.set_id, build.grow].iter().all(|code| code.matches(image)))
        .ok_or_else(|| "the Windows message menu changed".into())
}

pub(crate) fn check(image: &Image<'_>) -> Result<String, String> {
    let build = measured(image)?;
    let code = image.read(build.menu.rva, build.menu.len as usize).ok_or("the message menu is outside the image")?;
    endcord_hook::plan(code, u64::from(build.menu.rva)).map_err(|error| error.to_string())?;
    Ok(format!("menu verified at {:#x}", build.menu.rva))
}

#[repr(C)]
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Target {
    id: u64,
    channel: u64,
}

#[derive(Clone)]
struct PluginMenuItem {
    plugin: String,
    key: String,
    label: String,
}

static PLUGIN_ITEMS: std::sync::Mutex<Vec<PluginMenuItem>> = std::sync::Mutex::new(Vec::new());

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

/// # Safety
/// The image is the live main module and Discord has not started its UI.
pub(crate) unsafe fn install(image: &Image<'_>, log: &Log, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    if guard::held_back(Feature::MessageHistory, NAME, statuses) {
        return;
    }
    let result = (|| {
        let build = measured(image)?;
        let code = image.read(build.menu.rva, build.menu.len as usize).ok_or("the message menu is not mapped")?;
        // SAFETY: the whole measured builder is in this slice and no thread runs it yet.
        let hook = unsafe { Hook::install(code, build_menu as *const () as usize) }.map_err(|error| error.to_string())?;
        let builders = Builders {
            // SAFETY: the trampoline has the builder's measured signature.
            original: unsafe { std::mem::transmute::<usize, BuildMenu>(hook.original()) },
            // SAFETY: the helpers were verified by whole-body hash.
            alloc: unsafe { std::mem::transmute::<usize, Alloc>(image.image_base as usize + build.alloc.rva as usize) },
            // SAFETY: as above.
            string: unsafe { std::mem::transmute::<usize, StringNew>(image.image_base as usize + build.string.rva as usize) },
            // SAFETY: as above.
            props: unsafe { std::mem::transmute::<usize, PropsNew>(image.image_base as usize + build.props.rva as usize) },
            // SAFETY: as above.
            set_id: unsafe { std::mem::transmute::<usize, SetId>(image.image_base as usize + build.set_id.rva as usize) },
            // SAFETY: as above.
            grow: unsafe { std::mem::transmute::<usize, Grow>(image.image_base as usize + build.grow.rva as usize) },
            size: build.size,
        };
        _ = MENU.set(builders);
        guard::trampoline(hook.original(), Feature::MessageHistory);
        hooks.push(hook);
        Ok(())
    })();
    match &result {
        Ok(()) => log.info("message logger: native Windows actions ready"),
        Err(problem) => log.info(&format!("message logger: native Windows actions unavailable ({problem})")),
    }
    statuses.push(HookStatus { name: NAME.into(), active: result.is_ok(), problem: result.err() });
}

unsafe extern "C-unwind" fn build_menu(out: *mut Menu, input: *const u8, a2: usize, a3: usize, width: f32, a4: usize, a5: usize) -> *mut Menu {
    let _scope = guard::enter(Feature::MessageHistory);
    let builders = MENU.get().expect("message menu hook installed during init");
    let target = if input.is_null() {
        None
    } else {
        // SAFETY: input is the live MessageContextMenuInput; the original builder reads the same two fields.
        let target = unsafe { Target { id: input.add(0x98).cast::<u64>().read_unaligned(), channel: input.add(0x90).cast::<u64>().read_unaligned() } };
        (target.id != 0 && target.channel != 0).then_some(target)
    };
    // SAFETY: passes all of Discord's arguments back to its own builder.
    let result = guard::discord(|| unsafe { (builders.original)(out, input, a2, a3, width, a4, a5) });
    if out.is_null() || !crate::readable(out as usize, size_of::<Menu>()) {
        return result;
    }
    let items = plugin_items();
    if items.is_empty() {
        return result;
    }
    // SAFETY: out is the Vec the original builder just initialized, and we are still on Discord's UI thread.
    unsafe {
        for item in &items {
            add_plugin_item(out, target, item, builders);
        }
    }
    result
}

#[repr(C)]
struct PluginValue {
    target: Option<Target>,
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

static PLUGIN_MENU: Vtable = vtable(plugin_click, size_of::<PluginValue>(), align_of::<PluginValue>());

unsafe extern "C" fn plugin_click(value: *const u8, _event: usize, _window: usize, _app: usize) {
    let _scope = guard::enter(Feature::MessageHistory);
    // SAFETY: the callback's capture was allocated and filled in add_plugin_item().
    let value = unsafe { &*value.cast::<PluginValue>() };
    let target = match value.target {
        Some(target) => target,
        None => return,
    };
    let plugin = std::str::from_utf8(&value.plugin[..usize::from(value.plugin_len)]).unwrap_or("").to_owned();
    let key = std::str::from_utf8(&value.key[..usize::from(value.key_len)]).unwrap_or("").to_owned();
    if plugin.is_empty() || key.is_empty() {
        return;
    }
    let target = format!(r#"{{"id":"{}","channelId":"{}"}}"#, target.id, target.channel);
    let Some(loader) = crate::running::loader() else { return };
    let post_plugin = plugin.clone();
    if !loader.engine.try_post(move |engine| {
        _ = engine.action_data(&post_plugin, &key, &target);
    }) {
        loader.host.toast(&plugin, "The message menu is busy. Please try again.");
    }
}

#[repr(C, align(16))]
struct RawItem([u8; MAX_ITEM_SIZE]);

unsafe fn add_plugin_item(out: *mut Menu, target: Option<Target>, item: &PluginMenuItem, builders: &Builders) {
    let plugin = item.plugin.as_bytes();
    let key = item.key.as_bytes();
    if plugin.len() > MAX_PLUGIN || key.len() > MAX_KEY {
        return;
    }
    // SAFETY: the helpers follow the measured Win64 signatures, and all temporary strings stay alive for the calls.
    unsafe {
        let capture = (builders.alloc)(size_of::<PluginCapture>(), align_of::<PluginCapture>()).cast::<PluginCapture>();
        if capture.is_null() {
            return;
        }
        let mut value = PluginValue { target, plugin: [0; MAX_PLUGIN], plugin_len: plugin.len() as u16, key: [0; MAX_KEY], key_len: key.len() as u16 };
        value.plugin[..plugin.len()].copy_from_slice(plugin);
        value.key[..key.len()].copy_from_slice(key);
        capture.write(PluginCapture { strong: 1, weak: 1, value });

        let mut label = [0u8; 24];
        (builders.string)(label.as_mut_ptr(), item.label.as_ptr(), item.label.len());
        let mut raw = RawItem([0u8; MAX_ITEM_SIZE]);
        let pointer = raw.0.as_mut_ptr();
        pointer.cast::<u64>().write(2);
        pointer.add(0x10).cast::<*mut PluginCapture>().write(capture);
        pointer.add(0x18).cast::<*const Vtable>().write(&PLUGIN_MENU);
        (builders.props)(pointer.add(0x20), label.as_ptr(), 0, 0);

        let id = format!("endcord-menu-{}-{}", item.plugin, item.key);
        let mut built = RawItem([0u8; MAX_ITEM_SIZE]);
        (builders.set_id)(built.0.as_mut_ptr(), raw.0.as_ptr(), id.as_ptr(), id.len());

        let menu = &mut *out;
        if menu.length == menu.capacity {
            (builders.grow)(out);
        }
        std::ptr::copy_nonoverlapping(built.0.as_ptr(), menu.items.add(menu.length * builders.size), builders.size);
        menu.length += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
