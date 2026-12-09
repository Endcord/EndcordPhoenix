//! Lets CustomProfile change the Member Since date on profiles. Phoenix works that date out from the user id when it
//! builds the profile view and formats it with a small date helper. The helper gets only the seconds, so the detour
//! swaps them when they match the creation time of a user with an override.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use endcord_common::{HookStatus, Paths, write_atomic};
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image, Pattern};
use serde::{Deserialize, Serialize};

use crate::guard::{self, Feature};
use crate::log::Log;

/// `(id >> 22) + 1420070400000`, divided by 1000, then the date helper's call
const SITE: &str = "48 8B 85 ?? ?? ?? ?? 48 8B 08 48 C1 E9 16 48 B8 00 B0 CA A2 4A 01 00 00 48 01 C8 B9 E8 03 00 00 31 D2 48 F7 F1 \
                    48 8D 8D ?? ?? ?? ?? 48 8D 95 ?? ?? ?? ?? 49 89 C0 E8 ?? ?? ?? ??";
const CALL: usize = 54;
/// The site from inside the epoch constant on, so the scan keys on 0xb0 rather than the very common 0x48
const RARE: &str = "B0 CA A2 4A 01 00 00 48 01 C8 B9 E8 03 00 00 31 D2 48 F7 F1";
const RARE_AT: u32 = 17;
const HEAD: usize = 16;

type Format = unsafe extern "C-unwind" fn(usize, usize, i64) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

#[derive(Serialize, Deserialize)]
struct Cached {
    begin: u32,
    end: u32,
    head: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The date helper the Member Since call site uses, if the site is found exactly once
pub fn derive(image: &Image<'_>) -> Result<Function, String> {
    let pattern = Pattern::parse(SITE).map_err(|error| error.to_string())?;
    let rare = Pattern::parse(RARE).map_err(|error| error.to_string())?;
    let sites: Vec<u32> = image
        .find_code(&rare)
        .into_iter()
        .filter_map(|at| at.checked_sub(RARE_AT))
        .filter(|&site| image.read(site, pattern.len()).is_some_and(|bytes| pattern.find_in(bytes) == [0]))
        .collect();
    let [site] = sites.as_slice() else { return Err(format!("the Member Since call site matched {} times, want 1", sites.len())) };
    let call = site + CALL as u32;
    let rel = image.read(call + 1, 4).ok_or("the call isn't readable")?;
    let rel = i32::from_le_bytes([rel[0], rel[1], rel[2], rel[3]]);
    let target = (call + 5).checked_add_signed(rel).ok_or("the call points outside the image")?;
    match image.function_containing(target) {
        Some(function) if function.begin == target && !function.guessed && function.end - function.begin >= HEAD as u32 => Ok(function),
        Some(function) => Err(format!("the call lands at {target:#x}, inside {:#x}..{:#x}", function.begin, function.end)),
        None => Err(format!("no function at {target:#x}")),
    }
}

fn locate(image: &Image<'_>, fingerprint: &str, paths: &Paths) -> Result<Function, String> {
    let cache = paths.cache().join(format!("member-since-{fingerprint}.json"));
    if let Some(cached) = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<Cached>(&bytes).ok())
        && image.read(cached.begin, HEAD).is_some_and(|bytes| hex(bytes) == cached.head)
        && let Some(function) = image.function_containing(cached.begin).filter(|function| function.begin == cached.begin && function.end == cached.end)
    {
        return Ok(function);
    }
    let function = derive(image)?;
    let head = image.read(function.begin, HEAD).map(hex).ok_or("the date helper isn't readable")?;
    if let Ok(json) = serde_json::to_vec(&Cached { begin: function.begin, end: function.end, head }) {
        _ = write_atomic(&cache, &json);
    }
    Ok(function)
}

/// # Safety
/// `image` is Discord's live module, and this runs in init, before Discord's main thread does.
pub unsafe fn install(image: &Image<'_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    if guard::held_back(Feature::MemberSince, "profile.member_since", statuses) {
        return;
    }
    let started = Instant::now();
    let function = match locate(image, fingerprint, paths) {
        Ok(function) => function,
        Err(problem) => {
            log.warn(&format!("member since: not found on this build: {problem}"));
            statuses.push(HookStatus { name: "profile.member_since".into(), active: false, problem: Some(problem) });
            return;
        }
    };
    let Some(code) = image.read(function.begin, (function.end - function.begin) as usize) else { return };
    // SAFETY: the bounds come from the exception table, so `code` is the whole function, and no thread runs it yet.
    match unsafe { Hook::install(code, format_detour as *const () as usize) } {
        Ok(hook) => {
            ORIGINAL.store(hook.original(), Ordering::SeqCst);
            guard::trampoline(hook.original(), Feature::MemberSince);
            log.info(&format!("member since: hooked {:#x} in {} ms", function.begin, started.elapsed().as_millis()));
            statuses.push(HookStatus { name: "profile.member_since".into(), active: true, problem: None });
            hooks.push(hook);
        }
        Err(error) => {
            log.warn(&format!("member since: couldn't hook {:#x}: {error}", function.begin));
            statuses.push(HookStatus { name: "profile.member_since".into(), active: false, problem: Some(error.to_string()) });
        }
    }
}

/// `(out, cx, unix seconds) -> out`. A few other dates go through the same helper; they never equal a user's
/// creation second, so they pass through as they are.
unsafe extern "C-unwind" fn format_detour(out: usize, cx: usize, seconds: i64) -> usize {
    let _scope = guard::enter(Feature::MemberSince);
    let seconds = std::panic::catch_unwind(|| crate::overrides::member_since(seconds, crate::windows::me_id().as_deref())).ok().flatten().unwrap_or(seconds);
    // SAFETY: `install` stores the trampoline right after hooking, before Discord's main thread runs, so no call gets
    // here first. It runs the original helper, whose signature `Format` spells out.
    let original: Format = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    // SAFETY: Discord's own arguments, with only the date (a plain integer) maybe changed.
    guard::discord(|| unsafe { original(out, cx, seconds) })
}
