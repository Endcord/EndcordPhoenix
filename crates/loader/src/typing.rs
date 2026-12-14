//! Lets plugins block the typing indicator with `ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" })`.
//! The `typing` command calls one `client/src\ops\typing.rs` function that keeps the typing state, throttles and sends
//! the request. Skipping it when blocked also leaves nothing for the stop after a sent message to clear.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use endcord_common::{HookStatus, Paths};
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image};

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::scan::LazyIndex;

/// The panic locations that name the two sides
const OPS_FILE: &str = r"client/src\ops\typing.rs";
const COMMAND_FILES: &[&str] = &[r"commands/src\tables\typing.rs", "discord-desktop-chat/src/chat/typing.rs", "discord-desktop-kit/src/typing.rs"];
/// The composer calls on every keystroke, so a channel's answer is reused this long
const ANSWER_FOR: Duration = Duration::from_secs(2);

type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// (channel, asked at, blocked)
static ANSWER: Mutex<Option<(u64, Instant, bool)>> = Mutex::new(None);

/// The function the `typing` command calls in `ops\typing.rs`, if exactly one
pub fn derive(index: &LazyIndex<'_, '_>) -> Result<Function, String> {
    let image = index.image();
    let (xrefs, table) = index.get();
    let ops = xrefs.functions_in_file(image, table, OPS_FILE);
    let commands: Vec<Function> = COMMAND_FILES.iter().flat_map(|file| xrefs.functions_in_file(image, table, file)).collect();
    if ops.is_empty() || commands.is_empty() {
        return Err(format!("{} functions in {OPS_FILE}, {} in typing commands", ops.len(), commands.len()));
    }
    let called: Vec<Function> = ops
        .iter()
        .copied()
        .filter(|op| xrefs.calls_to(op.begin).any(|site| commands.iter().any(|command| (command.begin..command.end).contains(&site))))
        .collect();
    if let [one] = called.as_slice()
        && !one.guessed
    {
        return Ok(*one);
    }
    // On Phoenix 2.0, the composer calls `ops/typing.rs`'s `send_typing(self, channel_id)` directly through GOT rather
    // than through `commands/src/tables/typing.rs`. It is the one small function in `ops/typing.rs` with callers.
    let direct: Vec<Function> = ops.into_iter().filter(|op| !op.guessed && op.end - op.begin < 0x400 && xrefs.calls_to(op.begin).next().is_some()).collect();
    match direct.as_slice() {
        [one] => Ok(*one),
        _ => Err(format!("the typing command calls {} functions of {OPS_FILE}, want 1", called.len())),
    }
}

/// The function from the cache when its bytes still match, else derived and cached
fn locate(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths) -> Result<Function, String> {
    crate::cached::function(index.image(), paths, "typing", fingerprint, || derive(index))
}

/// A miss is logged and listed in the status, never fatal. A build without it just keeps sending typing.
///
/// # Safety
/// `index` is over Discord's live module, and this runs in init, before Discord's main thread runs.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    // SAFETY: forwarded from `install`.
    unsafe { install_at(index, fingerprint, paths, log, None, hooks, statuses) };
}

/// Like [`install`], patching at `base + rva` when `base` is `Some`.
///
/// # Safety
/// See [`install`] and [`crate::live_code`].
pub unsafe fn install_at(
    index: &LazyIndex<'_, '_>,
    fingerprint: &str,
    paths: &Paths,
    log: &Arc<Log>,
    base: Option<usize>,
    hooks: &mut Vec<Hook>,
    statuses: &mut Vec<HookStatus>,
) {
    if guard::held_back(Feature::Typing, "client.typing", statuses) {
        return;
    }
    let image: &Image<'_> = index.image();
    let started = Instant::now();
    let function = match locate(index, fingerprint, paths) {
        Ok(function) => function,
        Err(problem) => {
            log.warn(&format!("typing: not found on this build, so typing can't be hidden: {problem}"));
            statuses.push(HookStatus { name: "client.typing".into(), active: false, problem: Some(problem) });
            return;
        }
    };
    // SAFETY: forwarded from `install_at`.
    let Some(code) = (unsafe { crate::live_code(image, base, function.begin, function.end) }) else { return };
    // SAFETY: the bounds come from the exception table, so `code` is the whole function, and no thread runs it yet.
    match unsafe { Hook::install(code, typing_detour as *const () as usize) } {
        Ok(hook) => {
            ORIGINAL.store(hook.original(), Ordering::SeqCst);
            guard::trampoline(hook.original(), Feature::Typing);
            log.info(&format!("typing: hooked {:#x} in {} ms", function.begin, started.elapsed().as_millis()));
            statuses.push(HookStatus { name: "client.typing".into(), active: true, problem: None });
            hooks.push(hook);
        }
        Err(error) => {
            log.warn(&format!("typing: couldn't hook {:#x}: {error}", function.begin));
            statuses.push(HookStatus { name: "client.typing".into(), active: false, problem: Some(error.to_string()) });
        }
    }
}

/// Whether the plugins block `POST /channels/{channel}/typing`, reusing the last answer for a moment
fn blocked(channel: u64) -> bool {
    if let Ok(answer) = ANSWER.try_lock()
        && let Some((last, at, blocked)) = *answer
        && last == channel
        && at.elapsed() < ANSWER_FOR
    {
        return blocked;
    }
    match crate::running::request_blocked("POST", &format!("/channels/{channel}/typing")) {
        Some(blocked) => {
            if let Ok(mut answer) = ANSWER.try_lock() {
                *answer = Some((channel, Instant::now(), blocked));
            }
            blocked
        }
        // Engine busy (say, fetching a translation): keep this channel's last answer, however old
        None => ANSWER.try_lock().ok().and_then(|answer| answer.filter(|(last, _, _)| *last == channel).map(|(_, _, blocked)| blocked)).unwrap_or(false),
    }
}

/// Detour for `(client, channel_id, text ptr, text len, restored_draft)`, which returns nothing. The caller drops the text.
unsafe extern "C-unwind" fn typing_detour(client: usize, channel: usize, text: usize, length: usize, restored: usize, f: usize) -> usize {
    let _scope = guard::enter(Feature::Typing);
    crate::serde_hooks::typed_in(channel as u64);
    let skip = std::panic::catch_unwind(|| blocked(channel as u64)).unwrap_or(false);
    if skip {
        return 0;
    }
    // SAFETY: `install` stores the trampoline right after hooking, before Discord's main thread runs, so no call gets
    // here first. It runs the original, which gets its own arguments back.
    let original: Call = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    // SAFETY: see `original` above.
    guard::discord(|| unsafe { original(client, channel, text, length, restored, f) })
}
