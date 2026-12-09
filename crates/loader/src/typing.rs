//! The one outgoing request Endcord can stop so far: "I'm typing". Plugins block it the way they would block any
//! request, with `ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" }, () => false)`; Silent Typing does.
//!
//! Phoenix's composer runs the `typing` command (`commands/src\tables\typing.rs`, arguments `channel_id`, `text` and
//! `restored_draft`), which calls one function in `client/src\ops\typing.rs`: `(client, channel_id, text ptr, text len,
//! restored_draft)`, returning nothing. It keeps the "typing in this channel" state, throttles, and starts the task that
//! sends `POST /channels/{id}/typing`. When the plugins block that request, the function is skipped: nothing is sent,
//! no state is kept, and the stop that follows a sent message finds nothing to stop. The text is the caller's to drop.
//!
//! The function is found by that shape (the only `ops\typing.rs` function the `typing` command calls), cached per build
//! with its first bytes, and checked against the exception table before it is hooked. A build where it isn't found just
//! keeps sending typing.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use endcord_common::{HookStatus, Paths, write_atomic};
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image};
use serde::{Deserialize, Serialize};

use crate::log::Log;
use crate::scan::LazyIndex;

/// The panic locations that name the two sides
const OPS_FILE: &str = r"client/src\ops\typing.rs";
const COMMAND_FILE: &str = r"commands/src\tables\typing.rs";
/// How many bytes of the function the cache keeps to check it against memory
const HEAD: usize = 24;
/// How long the plugins' answer for a channel is reused: the composer calls on every key
const ANSWER_FOR: Duration = Duration::from_secs(2);

type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// The last answer: channel, when it was asked, whether the request is blocked
static ANSWER: Mutex<Option<(u64, Instant, bool)>> = Mutex::new(None);

#[derive(Serialize, Deserialize)]
struct Cached {
    begin: u32,
    end: u32,
    head: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The function the `typing` command calls in `ops\typing.rs`, if exactly one
pub fn derive(index: &LazyIndex<'_, '_>) -> Result<Function, String> {
    let image = index.image();
    let (xrefs, table) = index.get();
    let ops = xrefs.functions_in_file(image, table, OPS_FILE);
    let commands = xrefs.functions_in_file(image, table, COMMAND_FILE);
    if ops.is_empty() || commands.is_empty() {
        return Err(format!("{} functions in {OPS_FILE}, {} in {COMMAND_FILE}", ops.len(), commands.len()));
    }
    let called: Vec<Function> =
        ops.into_iter().filter(|op| xrefs.calls_to(op.begin).any(|site| commands.iter().any(|command| (command.begin..command.end).contains(&site)))).collect();
    match called.as_slice() {
        [one] if !one.guessed => Ok(*one),
        _ => Err(format!("the typing command calls {} functions of {OPS_FILE}, want 1", called.len())),
    }
}

/// The function from the cache when its bytes still match, else derived and cached
fn locate(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths) -> Result<Function, String> {
    let image = index.image();
    let cache = paths.cache().join(format!("typing-{fingerprint}.json"));
    if let Some(cached) = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<Cached>(&bytes).ok())
        && image.read(cached.begin, HEAD).is_some_and(|bytes| hex(bytes) == cached.head)
        && let Some(function) = image.function_containing(cached.begin).filter(|function| function.begin == cached.begin && function.end == cached.end)
    {
        return Ok(function);
    }
    let function = derive(index)?;
    let head = image.read(function.begin, HEAD).map(hex).ok_or("the typing function isn't readable")?;
    if let Ok(json) = serde_json::to_vec(&Cached { begin: function.begin, end: function.end, head }) {
        _ = write_atomic(&cache, &json);
    }
    Ok(function)
}

/// Hooks the typing function. A miss is logged and listed in the status, never fatal.
///
/// # Safety
/// `index` is over Discord's live module, and this runs in init, before Discord's main thread runs.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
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
    let Some(code) = image.read(function.begin, (function.end - function.begin) as usize) else { return };
    // SAFETY: the bounds come from the exception table, so `code` is the whole function.
    match unsafe { Hook::install(code, typing_detour as *const () as usize) } {
        Ok(hook) => {
            ORIGINAL.store(hook.original(), Ordering::SeqCst);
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
    match crate::windows::request_blocked("POST", &format!("/channels/{channel}/typing")) {
        Some(blocked) => {
            if let Ok(mut answer) = ANSWER.try_lock() {
                *answer = Some((channel, Instant::now(), blocked));
            }
            blocked
        }
        // The plugins were busy (a translation being fetched): the last answer for this channel stands, however old
        None => ANSWER.try_lock().ok().and_then(|answer| answer.filter(|(last, _, _)| *last == channel).map(|(_, _, blocked)| blocked)).unwrap_or(false),
    }
}

/// Stands in for the typing function: `(client, channel_id, text ptr, text len, restored_draft)`. Skipped when the
/// plugins block the request, so nothing is sent.
unsafe extern "C-unwind" fn typing_detour(client: usize, channel: usize, text: usize, length: usize, restored: usize, f: usize) -> usize {
    crate::serde_hooks::typed_in(channel as u64);
    let skip = std::panic::catch_unwind(|| blocked(channel as u64)).unwrap_or(false);
    if skip {
        return 0;
    }
    let original: Call = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    unsafe { original(client, channel, text, length, restored, f) }
}
