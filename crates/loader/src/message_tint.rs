//! The body builder reads a row-local text color. Borrow that slot for a deleted message, then give it back.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use endcord_common::HookStatus;
use endcord_hook::Hook;
use endcord_sigscan::Image;

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::native_map::{Builder, Find, holds};

const NAME: &str = "message_logger.tint";
const LIMIT: usize = 5000;
const MESSAGE_ID: usize = 0x1f8;
const BODY_COLOR: usize = 0x170;
const DELETED_RED: u32 = 0xf23f43ff;

// Linux Canary 2.0.102113. This is the caller of the "message-edited-" formatter. It loads the
// snowflake from the first argument and takes the address of the colors from the second.
const MEASURED: Builder = Builder {
    name: NAME,
    rva: 0x11490da7,
    len: 17524,
    hash: 0xeaf8ec4646e4ba3f,
    deep: 0,
    find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC 98 0A 00 00 44 89 8C 24 4C 02 00 00"),
};

// 2.0.102169 passes an extra argument to an internal helper. The row id and color slots are unchanged.
const BUILDERS: &[Builder] = &[
    MEASURED,
    Builder { rva: 0x1153894b, ..MEASURED },
    Builder { rva: 0x115f92cd, len: 17529, hash: 0x28aa01fd4f4a63ac, ..MEASURED },
    Builder { rva: 0x1181b1e6, len: 17529, hash: 0xfd3678066c7e1798, ..MEASURED },
    Builder { rva: 0x118242a6, len: 17529, hash: 0x8cec9dc7a0cd8d28, ..MEASURED },
    Builder { rva: 0x11ab2ccf, len: 17427, hash: 0x851e04b57b60b102, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC 38 0B 00 00"), ..MEASURED },
    // Stable and PTB use the same row fields but a different stack layout inside the builder.
    Builder { rva: 0x11331662, len: 17573, hash: 0x92b7988a26c9f8f4, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC 68 0A 00 00"), ..MEASURED },
    Builder { rva: 0x113319a2, len: 17573, hash: 0x92b7988a26c9f8f4, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC 68 0A 00 00"), ..MEASURED },
    Builder {
        rva: 0x11d7edad,
        len: 17427,
        hash: 0xa315cf5be5de8164,
        find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC 38 0B 00 00 44 89 8C 24 04 02 00 00"),
        ..MEASURED
    },
    // Windows Stable 2.0.102170 and PTB 2.0.102154. Win64 keeps the message id at +0x1f8 and the color at +0x170.
    Builder {
        rva: 0x07f7c7cd,
        len: 16724,
        hash: 0xf2fb6c24c5ec443f,
        find: Find::Start("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC 78 0B 00 00 48 8D AC 24 80 00 00 00"),
        ..MEASURED
    },
    // Windows Canary 2.0.102221
    Builder {
        rva: 0x08891091,
        len: 16985,
        hash: 0xc80b7056bb8d0b11,
        find: Find::Start("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC 88 0C 00 00 48 8D AC 24 80 00 00 00"),
        ..MEASURED
    },
];

type Draw = unsafe extern "C-unwind" fn(*const u8, *mut u8, usize, usize, usize, usize, usize, usize) -> usize;
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HAS_MARKS: AtomicBool = AtomicBool::new(false);
static MARKED: Mutex<Option<Marked>> = Mutex::new(None);

#[derive(Default)]
struct Marked {
    ids: HashSet<u64>,
    order: VecDeque<u64>,
}

pub(crate) fn clear() {
    if let Ok(mut marks) = MARKED.lock() {
        *marks = None;
        HAS_MARKS.store(false, Ordering::Release);
    }
}

pub(crate) fn mark(id: &str, on: bool) -> bool {
    if ORIGINAL.load(Ordering::Acquire) == 0 {
        return false;
    }
    let Ok(id) = id.parse::<u64>() else { return false };
    let Ok(mut marks) = MARKED.lock() else { return false };
    let marks = marks.get_or_insert_with(Marked::default);
    if !on {
        if marks.ids.remove(&id) {
            marks.order.retain(|&marked| marked != id);
        }
    } else if marks.ids.insert(id) {
        marks.order.push_back(id);
        if marks.order.len() > LIMIT
            && let Some(oldest) = marks.order.pop_front()
        {
            marks.ids.remove(&oldest);
        }
    }
    HAS_MARKS.store(!marks.ids.is_empty(), Ordering::Release);
    true
}

fn relocate(image: &Image<'_>) -> Result<Builder, &'static str> {
    let mut found = None;
    for (index, builder) in BUILDERS.iter().enumerate() {
        if BUILDERS[..index].iter().any(|other| other.hash == builder.hash) {
            continue;
        }
        for rva in crate::shape::matching_bodies(image, builder.len, builder.hash) {
            if found.is_some() {
                return Err("ambiguous message body layout");
            }
            found = Some(Builder { rva, ..*builder });
        }
    }
    found.ok_or("the message body layout hasn't been measured on this build")
}

fn measured(image: &Image<'_>) -> Result<Builder, &'static str> {
    if let Some(builder) = BUILDERS.iter().find(|builder| holds(image, builder, builder.rva)) {
        return Ok(*builder);
    }
    relocate(image)
}

pub(crate) fn check(image: &Image<'_>) -> Result<(), String> {
    let builder = measured(image)?;
    let bytes = image.read(builder.rva, builder.len).ok_or("the message body builder is outside the image")?;
    endcord_hook::plan(bytes, u64::from(builder.rva)).map(|_| ()).map_err(|error| error.to_string())
}

/// Installs before Discord starts rendering, after verifying the full measured builder.
/// # Safety
/// `base` is the mapped main executable described by `image` and Discord has yet to enter its main function.
pub(crate) unsafe fn install(image: &Image<'_>, base: usize, log: &Log, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    if guard::held_back(Feature::MessageTint, NAME, statuses) {
        return;
    }
    let result = (|| {
        let builder = measured(image)?;
        // SAFETY: the executable isn't running yet, and holds() verified the complete body and its bounds.
        let code =
            unsafe { crate::live_code(image, Some(base), builder.rva, builder.rva + builder.len as u32) }.ok_or("the message body builder isn't mapped")?;
        // SAFETY: the measured builder takes two pointers followed by six integer or pointer arguments.
        let hook = unsafe { Hook::install(code, draw as *const () as usize) }.map_err(|err| err.to_string())?;
        ORIGINAL.store(hook.original(), Ordering::Release);
        guard::trampoline(hook.original(), Feature::MessageTint);
        hooks.push(hook);
        Ok(())
    })();
    match &result {
        Ok(()) => log.info("message logger: native deleted-message color ready"),
        Err(problem) => log.info(&format!("message logger: using the deleted label ({problem})")),
    }
    statuses.push(HookStatus { name: NAME.into(), active: result.is_ok(), problem: result.err() });
}

/// Restores the row's color even if Discord unwinds through its builder.
struct RestoreColor {
    slot: *mut u32,
    before: u32,
}

impl Drop for RestoreColor {
    fn drop(&mut self) {
        // SAFETY: the slot is owned by the caller of draw and outlives that call.
        unsafe { self.slot.write_unaligned(self.before) };
    }
}

unsafe extern "C-unwind" fn draw(message: *const u8, config: *mut u8, a2: usize, a3: usize, a4: usize, a5: usize, a6: usize, a7: usize) -> usize {
    // SAFETY: installed before any calls; the trampoline has the exact signature of this detour.
    let original: Draw = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    // SAFETY: each argument is forwarded verbatim to the measured original.
    let render = || unsafe { original(message, config, a2, a3, a4, a5, a6, a7) };
    if !HAS_MARKS.load(Ordering::Acquire) || message.is_null() || config.is_null() {
        return render();
    }
    let _scope = guard::enter(Feature::MessageTint);
    // SAFETY: the measured builder reads the snowflake from this same non-null argument.
    let id = unsafe { message.add(MESSAGE_ID).cast::<u64>().read_unaligned() };
    if !MARKED.lock().is_ok_and(|marks| marks.as_ref().is_some_and(|marks| marks.ids.contains(&id))) {
        return render();
    }
    // SAFETY: this is one u32 in the renderer's row-local configuration, which it owns for the call.
    let _color = unsafe {
        let slot = config.add(BODY_COLOR).cast::<u32>();
        let before = slot.read_unaligned();
        slot.write_unaligned(DELETED_RED);
        RestoreColor { slot, before }
    };
    render()
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn test_relocation(image: &Image<'_>) -> Builder {
    let found = relocate(image).unwrap();
    assert_eq!(found.rva, measured(image).unwrap().rva);
    found
}
