//! Lets CustomProfile change the Member Since date on profiles. Phoenix works that date out from the user id when it
//! builds the profile view and formats it with a small date helper. The helper gets only the seconds, so the detour
//! swaps them when they match the creation time of a user with an override.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use endcord_common::{HookStatus, Paths};
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image, Pattern};

use crate::guard::{self, Feature};
use crate::log::Log;

/// `(id >> 22) + 1420070400000`, divided by 1000, then the date helper's call
const WINDOWS_SITE: &str = "48 8B 85 ?? ?? ?? ?? 48 8B 08 48 C1 E9 16 48 B8 00 B0 CA A2 4A 01 00 00 48 01 C8 B9 E8 03 00 00 31 D2 48 F7 F1 \
                    48 8D 8D ?? ?? ?? ?? 48 8D 95 ?? ?? ?? ?? 49 89 C0 E8 ?? ?? ?? ??";
const WINDOWS_CALL: usize = 54;
/// The site from inside the epoch constant on, so the scan keys on 0xb0 rather than the very common 0x48
const WINDOWS_RARE: &str = "B0 CA A2 4A 01 00 00 48 01 C8 B9 E8 03 00 00 31 D2 48 F7 F1";
const WINDOWS_RARE_AT: u32 = 17;

/// Phoenix 2.0 Windows divides by 1000 with its reciprocal and sets up the call arguments before the two stack
/// addresses. The call is the same `(out, cx, unix seconds)` date helper.
const WINDOWS_2_SITE: &str = "48 8B 85 ?? ?? ?? ?? 48 8B 08 48 C1 E9 16 48 B8 00 B0 CA A2 4A 01 00 00 48 01 C8 48 B9 F0 A7 C6 4B 37 89 41 00 \
                    48 F7 E1 49 89 D0 48 8D 8D ?? ?? ?? ?? 48 8D 95 ?? ?? ?? ?? E8 ?? ?? ?? ??";
const WINDOWS_2_CALL: usize = 57;
const WINDOWS_2_RARE: &str = "48 01 C8 48 B9 F0 A7 C6 4B 37 89 41 00 48 F7 E1 49 89 D0";
const WINDOWS_2_RARE_AT: u32 = 24;

const LINUX_SITE: &str = "48 8B 08 48 C1 E9 16 48 B8 00 B0 CA A2 4A 01 00 00 48 01 C8 48 B9 F0 A7 C6 4B 37 89 41 00 48 F7 E1 \
                    48 8D BC 24 ?? ?? ?? ?? 48 8D 74 24 ?? FF 15 ?? ?? ?? ??";
const LINUX_CALL: usize = 46;
const LINUX_RARE: &str = "B0 CA A2 4A 01 00 00 48 01 C8 48 B9 F0 A7 C6 4B 37 89 41 00 48 F7 E1";
const LINUX_RARE_AT: u32 = 10;
const HEAD: usize = 16;

type Format = unsafe extern "C-unwind" fn(usize, usize, i64, usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// The date helper the Member Since call site uses, if the site is found exactly once
pub fn derive(image: &Image<'_>) -> Result<Function, String> {
    let tables: &[(&str, &str, u32, usize)] = if image.format() == endcord_sigscan::Format::Pe {
        &[(WINDOWS_SITE, WINDOWS_RARE, WINDOWS_RARE_AT, WINDOWS_CALL), (WINDOWS_2_SITE, WINDOWS_2_RARE, WINDOWS_2_RARE_AT, WINDOWS_2_CALL)]
    } else {
        &[(LINUX_SITE, LINUX_RARE, LINUX_RARE_AT, LINUX_CALL)]
    };
    let mut sites = Vec::new();
    let mut call_offset = 0usize;
    for &(site_text, rare_text, rare_at, offset) in tables {
        let pattern = Pattern::parse(site_text).map_err(|error| error.to_string())?;
        let rare = Pattern::parse(rare_text).map_err(|error| error.to_string())?;
        let found: Vec<u32> = image
            .find_code(&rare)
            .into_iter()
            .filter_map(|at| at.checked_sub(rare_at))
            .filter(|&site| image.read(site, pattern.len()).is_some_and(|bytes| pattern.find_in(bytes) == [0]))
            .collect();
        if !found.is_empty() {
            call_offset = offset;
            sites.extend(found);
        }
    }
    sites.sort_unstable();
    sites.dedup();
    let [site] = sites.as_slice() else { return Err(format!("the Member Since call site matched {} times, want 1", sites.len())) };
    let call = site + call_offset as u32;
    let mut target = if image.read(call, 2) == Some(&[0xff, 0x15]) {
        let disp = image.read(call + 2, 4).ok_or("the call isn't readable")?;
        let got = (call + 6).checked_add_signed(i32::from_le_bytes([disp[0], disp[1], disp[2], disp[3]])).ok_or("the call points outside the image")?;
        let va = image.pointer(got).ok_or("the call's GOT slot isn't readable")?;
        va.checked_sub(image.image_base).and_then(|off| u32::try_from(off).ok()).ok_or("the call points outside the image")?
    } else {
        let rel = image.read(call + 1, 4).ok_or("the call isn't readable")?;
        let rel = i32::from_le_bytes([rel[0], rel[1], rel[2], rel[3]]);
        (call + 5).checked_add_signed(rel).ok_or("the call points outside the image")?
    };
    // On Phoenix 2.0 Linux, the call lands on a tiny wrapper (`mov ecx, 8; mov r8d, 2; jmp [rip+disp32]`) that
    // tail-calls the full formatter with `(out, cx, seconds, style, kind)`. Follow the tail-jump when it's too short.
    if let Some(function) = image.function_containing(target)
        && function.begin == target
        && (function.end - function.begin) < 0x20
        && let Some(bytes) = image.read(target, (function.end - function.begin) as usize)
        && let Some(at) = bytes.windows(2).position(|w| w == [0xff, 0x25])
        && at + 6 <= bytes.len()
    {
        let disp = i32::from_le_bytes([bytes[at + 2], bytes[at + 3], bytes[at + 4], bytes[at + 5]]);
        if let Some(got) = (target + at as u32 + 6).checked_add_signed(disp)
            && let Some(va) = image.pointer(got)
            && let Some(real) = va.checked_sub(image.image_base).and_then(|off| u32::try_from(off).ok())
        {
            target = real;
        }
    }
    match image.function_containing(target) {
        Some(function) if function.begin == target && !function.guessed && function.end - function.begin >= HEAD as u32 => Ok(function),
        Some(function) => Err(format!("the call lands at {target:#x}, inside {:#x}..{:#x}", function.begin, function.end)),
        None => Err(format!("no function at {target:#x}")),
    }
}

fn locate(image: &Image<'_>, fingerprint: &str, paths: &Paths) -> Result<Function, String> {
    crate::cached::function(image, paths, "member-since", fingerprint, || derive(image))
}

/// # Safety
/// `image` is Discord's live module, and this runs in init, before Discord's main thread does.
pub unsafe fn install(image: &Image<'_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    // SAFETY: forwarded from `install`.
    unsafe { install_at(image, fingerprint, paths, log, None, hooks, statuses) };
}

/// Like [`install`], patching at `base + rva` when `base` is `Some`.
///
/// # Safety
/// See [`install`] and [`crate::live_code`].
pub unsafe fn install_at(
    image: &Image<'_>,
    fingerprint: &str,
    paths: &Paths,
    log: &Arc<Log>,
    base: Option<usize>,
    hooks: &mut Vec<Hook>,
    statuses: &mut Vec<HookStatus>,
) {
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
    // SAFETY: forwarded from `install_at`.
    let Some(code) = (unsafe { crate::live_code(image, base, function.begin, function.end) }) else { return };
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
unsafe extern "C-unwind" fn format_detour(out: usize, cx: usize, seconds: i64, a4: usize, a5: usize) -> usize {
    let _scope = guard::enter(Feature::MemberSince);
    let seconds = std::panic::catch_unwind(|| crate::overrides::member_since(seconds, crate::running::me_id().as_deref())).ok().flatten().unwrap_or(seconds);
    // SAFETY: `install` stores the trampoline right after hooking, before Discord's main thread runs, so no call gets
    // here first. It runs the original helper, whose signature `Format` spells out.
    let original: Format = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    // SAFETY: Discord's own arguments, with only the date (a plain integer) maybe changed.
    guard::discord(|| unsafe { original(out, cx, seconds, a4, a5) })
}
