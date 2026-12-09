//! Four places where Phoenix turns data into JSON or JSON into data, hooked so plugins can change what goes out and
//! what comes in, the way Endcord's plugins change Discord's requests and answers:
//!
//! - **A message you send.** The `Serialize` impl of the create-message body (the one function that writes
//!   `enforce_nonce`). Its `content` is a `String` at an offset read from the code (`lea r9,[self+offset]` before the
//!   `"content"` key); the plugins see `POST /channels/{channel}/messages` with `{ content }` (the channel is the one you
//!   last typed in) and may return other content. The new text is lent to the body for that one call and put back
//!   after, so Discord's own allocation is never touched.
//! - **Your voice state.** The `Serialize` impl of the gateway's `VoiceStateUpdate` (op 4). Its `self_mute` is a byte
//!   at an offset read the same way; plugins see `@send:VOICE_STATE_UPDATE` (`ctx.gateway.onSend`) with
//!   `{ self_mute, self_deaf, self_video }`, and a changed `self_mute` goes out for that one call.
//! - **A file you send.** The `Serialize` impl of a message's attachment (`filename`, `uploaded_filename`, `is_spoiler`,
//!   …). Its `filename` is a `String` at an offset read the same way; plugins see `@send:ATTACHMENT` with
//!   `{ filename, uploaded_filename }`, and a changed `filename` is the name the file is posted under, lent for the call.
//! - **A profile you open.** The function that parses `GET /users/{id}/profile`'s body (`(out, bytes, len)`, found as
//!   the caller of the caller of `deserialize_struct("UserProfile", …)`). Plugins see it through `http.onResponse`, and
//!   a changed body is what Discord parses.
//!
//! - **A picture Phoenix loads.** Not serde, but found and hooked the same way: the entry of the media loader
//!   (`media/src\loader.rs`) that every avatar, banner and badge icon goes through, the caller of the small wrapper around
//!   the function that sorts addresses into avatars, banners and `badge-icons`. Its request's address is a `String` at an
//!   offset read from the code; one holding a plugin's stand-in hash gets the picture's address (see [`crate::images`]).
//!
//! Each is found by that shape, cached per build with its first bytes and offsets, and checked against the exception
//! table before it is hooked. A build where one isn't found just doesn't have that piece.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use endcord_common::{HookStatus, Paths, write_atomic};
use endcord_hook::Hook;
use endcord_runtime::Outcome;
use endcord_sigscan::{Function, Image};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

use crate::log::Log;
use crate::scan::LazyIndex;

const HEAD: usize = 24;
/// How long Discord's thread waits for the plugins
const WAIT: Duration = Duration::from_millis(250);
/// How long it waits for a message when a plugin's request handler fetches something first (Translate)
const SLOW_WAIT: Duration = Duration::from_millis(3000);
/// The longest text handed to the plugins; longer goes as it is
const MOST: usize = 4 << 20;

/// The channel you last typed in, from the typing hook
static LAST_CHANNEL: AtomicU64 = AtomicU64::new(0);

static MESSAGE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CONTENT_OFFSET: AtomicU32 = AtomicU32::new(0);
static VOICE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SELF_MUTE_OFFSET: AtomicU32 = AtomicU32::new(0);
static PROFILE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ATTACHMENT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static FILENAME_OFFSET: AtomicU32 = AtomicU32::new(0);
static MEDIA_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static URL_OFFSET: AtomicU32 = AtomicU32::new(0);

type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

/// The typing hook says where you are typing
pub fn typed_in(channel: u64) {
    LAST_CHANNEL.store(channel, Ordering::Relaxed);
}

/// The channel you last typed in, once you have
pub fn last_channel() -> Option<u64> {
    let channel = LAST_CHANNEL.load(Ordering::Relaxed);
    (channel != 0).then_some(channel)
}

/// What was found: the function, and the offset its hook needs
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub begin: u32,
    pub end: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sites {
    pub message: Option<Site>,
    pub voice: Option<Site>,
    pub profile: Option<Site>,
    pub attachment: Option<Site>,
    pub media: Option<Site>,
}

fn instructions(image: &Image<'_>, function: &Function) -> Vec<Instruction> {
    let Some(code) = image.read(function.begin, (function.end - function.begin) as usize) else { return Vec::new() };
    Decoder::with_ip(64, code, u64::from(function.begin), DecoderOptions::NONE).iter().collect()
}

/// The text at an address, if it starts with `prefix`
fn text_starts(image: &Image<'_>, rva: u32, prefix: &str) -> bool {
    image.read(rva, prefix.len()).is_some_and(|bytes| bytes == prefix.as_bytes())
}

/// In a serializer: the offset of the field written under `key`. The key is loaded as `lea rdx,[key]` with its length in
/// `r8d`, and the field's address as `lea r9,[self+offset]` just before it.
fn field_offset(image: &Image<'_>, code: &[Instruction], key: &str) -> Option<u32> {
    (0..code.len()).find_map(|at| {
        let instruction = &code[at];
        let names_key = instruction.code() == Code::Lea_r64_m
            && instruction.op0_register() == Register::RDX
            && instruction.is_ip_rel_memory_operand()
            && text_starts(image, instruction.ip_rel_memory_address() as u32, key);
        let length_follows = code[at + 1..code.len().min(at + 4)].iter().any(|instruction| {
            instruction.mnemonic() == Mnemonic::Mov
                && instruction.op0_register() == Register::R8D
                && instruction.op1_kind() == OpKind::Immediate32
                && instruction.immediate32() == key.len() as u32
        });
        if !names_key || !length_follows {
            return None;
        }
        code[at.saturating_sub(4)..at].iter().rev().find_map(|instruction| {
            (instruction.code() == Code::Lea_r64_m
                && instruction.op0_register() == Register::R9
                && instruction.memory_index() == Register::None
                && instruction.memory_base() != Register::RIP)
                .then(|| instruction.memory_displacement64() as u32)
                .filter(|&offset| offset < 0x1000)
        })
    })
}

/// The create-message body's serializer, and where its `content` is
fn derive_message(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let [function] = xrefs.functions_using_str(image, "enforce_nonce")[..] else { return None };
    if function.guessed {
        return None;
    }
    let offset = field_offset(image, &instructions(image, &function), "content")?;
    Some(Site { begin: function.begin, end: function.end, offset })
}

/// The gateway's `VoiceStateUpdate` serializer, and where its `self_mute` is
fn derive_voice(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let named = xrefs.functions_using_string(image, "VoiceStateUpdate");
    let found: Vec<(Function, u32)> = named
        .into_iter()
        .filter(|function| !function.guessed)
        .filter_map(|function| {
            let code = instructions(image, &function);
            let mute = field_offset(image, &code, "self_mute")?;
            let deaf = field_offset(image, &code, "self_deaf")?;
            (deaf == mute + 1).then_some((function, mute))
        })
        .collect();
    let [(function, offset)] = found[..] else { return None };
    Some(Site { begin: function.begin, end: function.end, offset })
}

/// The function that parses a profile's body: `deserialize_struct("UserProfile", …)` is called from a wrapper that sets
/// up the JSON reader, which is called from the one that takes the bytes
fn derive_profile(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let thunks: Vec<Function> = xrefs
        .functions_using_string(image, "UserProfile")
        .into_iter()
        .filter(|function| !function.guessed && function.end - function.begin < 0x80)
        .filter(|function| {
            // `lea r8,["UserProfile…"]; mov r9d,0Bh`: the struct's name as serde passes it
            let code = instructions(image, function);
            code.iter().any(|instruction| {
                instruction.code() == Code::Lea_r64_m
                    && instruction.op0_register() == Register::R8
                    && instruction.is_ip_rel_memory_operand()
                    && image.read(instruction.ip_rel_memory_address() as u32, 12).is_some_and(|bytes| &bytes[..11] == b"UserProfile" && bytes[11] == b'u')
            }) && code.iter().any(|instruction| {
                instruction.op0_register() == Register::R9D && instruction.op1_kind() == OpKind::Immediate32 && instruction.immediate32() == 11
            })
        })
        .collect();
    let mut entries = Vec::new();
    for thunk in thunks {
        for wrapper in xrefs.callers_of(image, thunk.begin) {
            for entry in xrefs.callers_of(image, wrapper.begin) {
                if !entry.guessed && entry.end - entry.begin < 0x100 && xrefs.callers_of(image, entry.begin).len() == 1 {
                    entries.push(entry);
                }
            }
        }
    }
    entries.sort();
    entries.dedup();
    let [entry] = entries[..] else { return None };
    Some(Site { begin: entry.begin, end: entry.end, offset: 0 })
}

/// A message attachment's serializer, and where its `filename` is: the one function that writes `filename`,
/// `uploaded_filename` (the String right after it) and `is_spoiler`
fn derive_attachment(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let found: Vec<(Function, u32)> = xrefs
        .functions_using_str(image, "uploaded_filename")
        .into_iter()
        .filter(|function| !function.guessed)
        .filter_map(|function| {
            let code = instructions(image, &function);
            let filename = field_offset(image, &code, "filename")?;
            let uploaded = field_offset(image, &code, "uploaded_filename")?;
            field_offset(image, &code, "is_spoiler")?;
            (uploaded == filename + 24).then_some((function, filename))
        })
        .collect();
    let [(function, offset)] = found[..] else { return None };
    Some(Site { begin: function.begin, end: function.end, offset })
}

/// In the media loader: the request comes in `r8` and is copied to a register (`mov R,r8`) first thing; its address is
/// read as `mov rdx,[R+X]` (pointer) and `mov r8,[R+X+8]` (length), so the `String` is at `X - 8`
fn url_offset(code: &[Instruction]) -> Option<u32> {
    let request = code.iter().take(24).find_map(|instruction| {
        (instruction.mnemonic() == Mnemonic::Mov
            && instruction.op_count() == 2
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Register
            && instruction.op1_register() == Register::R8)
            .then(|| instruction.op0_register())
    })?;
    let loads = |instruction: &Instruction, register: Register| {
        instruction.mnemonic() == Mnemonic::Mov
            && instruction.op0_kind() == OpKind::Register
            && instruction.op0_register() == register
            && instruction.op1_kind() == OpKind::Memory
            && instruction.memory_base() == request
            && instruction.memory_index() == Register::None
    };
    code.iter().take(64).collect::<Vec<_>>().windows(2).find_map(|pair| {
        let (pointer, length) = (pair[0], pair[1]);
        let at = pointer.memory_displacement64();
        (loads(pointer, Register::RDX) && loads(length, Register::R8) && length.memory_displacement64() == at + 8 && (8..0x400).contains(&at))
            .then(|| at as u32 - 8)
    })
}

/// The media loader's entry, and where its request's address is: the one function of `media/src\loader.rs` that calls
/// a small wrapper around a function using `"badge-icons"` (the one that sorts addresses into kinds)
fn derive_media(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, table) = index.get();
    let loaders: Vec<Function> = xrefs.functions_in_file(image, table, "media/src\\loader.rs").into_iter().filter(|function| !function.guessed).collect();
    let mut found: Vec<Function> = Vec::new();
    for classifier in xrefs.functions_using_str(image, "badge-icons") {
        for wrapper in xrefs.callers_of(image, classifier.begin) {
            if wrapper.end - wrapper.begin > 0x40 {
                continue;
            }
            for caller in xrefs.callers_of(image, wrapper.begin) {
                if caller.end - caller.begin > 0x400 && loaders.contains(&caller) {
                    found.push(caller);
                }
            }
        }
    }
    found.sort();
    found.dedup();
    let [loader] = found[..] else { return None };
    let offset = url_offset(&instructions(image, &loader))?;
    Some(Site { begin: loader.begin, end: loader.end, offset })
}

/// Every site this build has
pub fn derive(index: &LazyIndex<'_, '_>) -> Sites {
    Sites {
        message: derive_message(index),
        voice: derive_voice(index),
        profile: derive_profile(index),
        attachment: derive_attachment(index),
        media: derive_media(index),
    }
}

#[derive(Serialize, Deserialize)]
struct Cached {
    sites: Sites,
    heads: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn heads(image: &Image<'_>, sites: &Sites) -> Vec<String> {
    [sites.message, sites.voice, sites.profile, sites.attachment, sites.media]
        .iter()
        .map(|site| site.and_then(|site| image.read(site.begin, HEAD)).map(hex).unwrap_or_default())
        .collect()
}

fn locate(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths) -> Sites {
    let image = index.image();
    let cache = paths.cache().join(format!("serde-{fingerprint}.json"));
    if let Some(cached) = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<Cached>(&bytes).ok())
        && heads(image, &cached.sites) == cached.heads
    {
        return cached.sites;
    }
    let sites = derive(index);
    if let Ok(json) = serde_json::to_vec(&Cached { heads: heads(image, &sites), sites: sites.clone() }) {
        _ = write_atomic(&cache, &json);
    }
    sites
}

/// Hooks every site found. A miss is logged and listed in the status, never fatal.
///
/// # Safety
/// `index` is over Discord's live module, and this runs in init, before Discord's main thread runs.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    let image = index.image();
    let started = Instant::now();
    let sites = locate(index, fingerprint, paths);
    // (status name, site, detour, where the trampoline goes, where the offset goes)
    type Plan<'a> = (&'a str, Option<Site>, usize, &'a AtomicUsize, Option<&'a AtomicU32>);
    let plan: [Plan<'_>; 5] = [
        ("client.send_message", sites.message, message_detour as *const () as usize, &MESSAGE_ORIGINAL, Some(&CONTENT_OFFSET)),
        ("gateway.voice_state", sites.voice, voice_detour as *const () as usize, &VOICE_ORIGINAL, Some(&SELF_MUTE_OFFSET)),
        ("http.user_profile", sites.profile, profile_detour as *const () as usize, &PROFILE_ORIGINAL, None),
        ("client.send_attachment", sites.attachment, attachment_detour as *const () as usize, &ATTACHMENT_ORIGINAL, Some(&FILENAME_OFFSET)),
        ("media.load", sites.media, media_detour as *const () as usize, &MEDIA_ORIGINAL, Some(&URL_OFFSET)),
    ];
    for (name, site, detour, original, offset) in plan {
        let Some(site) = site else {
            log.warn(&format!("{name}: not found on this build"));
            statuses.push(HookStatus { name: name.into(), active: false, problem: Some("not found on this build".into()) });
            continue;
        };
        let checked = image.function_containing(site.begin).filter(|function| function.begin == site.begin && function.end == site.end && !function.guessed);
        let Some(code) = checked.and_then(|function| image.read(function.begin, (function.end - function.begin) as usize)) else {
            statuses.push(HookStatus { name: name.into(), active: false, problem: Some("the exception table disagrees".into()) });
            continue;
        };
        if let Some(offset) = offset {
            offset.store(site.offset, Ordering::Relaxed);
        }
        // SAFETY: the bounds come from the exception table, and no thread runs Discord's code yet.
        match unsafe { Hook::install(code, detour) } {
            Ok(hook) => {
                original.store(hook.original(), Ordering::SeqCst);
                log.info(&format!("{name}: hooked {:#x} (offset {:#x})", site.begin, site.offset));
                statuses.push(HookStatus { name: name.into(), active: true, problem: None });
                hooks.push(hook);
            }
            Err(error) => {
                log.warn(&format!("{name}: couldn't hook {:#x}: {error}", site.begin));
                statuses.push(HookStatus { name: name.into(), active: false, problem: Some(error.to_string()) });
            }
        }
    }
    log.info(&format!("serde hooks ready in {} ms", started.elapsed().as_millis()));
}

/// A `String`'s pointer and length, read where rustc puts them (capacity, pointer, length)
unsafe fn read_string<'a>(at: usize) -> Option<&'a str> {
    if !unsafe { crate::settings::readable(at, 24) } {
        return None;
    }
    let pointer = unsafe { std::ptr::read_unaligned((at + 8) as *const usize) };
    let length = unsafe { std::ptr::read_unaligned((at + 16) as *const usize) };
    if length == 0 || length > MOST || !unsafe { crate::settings::readable(pointer, length) } {
        return None;
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(pointer as *const u8, length) }).ok()
}

/// The content the plugins want instead, if any
fn rewrite_content(original: &str) -> Option<String> {
    let channel = LAST_CHANNEL.load(Ordering::Relaxed);
    // A text command first ("/bold hi"), then what the plugins do to any message
    let mut content = original.to_owned();
    if content.starts_with('/')
        && let Some(made) = crate::windows::ask_command(content.clone(), channel, WAIT)
        && !made.is_empty()
    {
        content = made;
    }
    let request = serde_json::json!({ "method": "POST", "path": format!("/channels/{channel}/messages"), "query": {}, "body": { "content": content } });
    let wait = if crate::windows::slow_requests() { SLOW_WAIT } else { WAIT };
    match crate::windows::ask_request(request.to_string(), wait) {
        Some(Outcome::Replace(json)) => {
            if let Some(text) = serde_json::from_str::<serde_json::Value>(&json).ok().and_then(|changed| changed["body"]["content"].as_str().map(str::to_owned))
            {
                content = text;
            }
        }
        // A plugin blocked it (its handler returned false): held back the way an empty message is
        Some(Outcome::Drop) => content = String::new(),
        _ => {}
    }
    // Empty is a choice too: SecretGuard holds a message back that way, and Discord refuses an empty one
    (content != original).then_some(content)
}

/// Stands in for the create-message body's serializer `(body, serializer)`: lends the body the plugins' content for
/// the call
unsafe extern "C-unwind" fn message_detour(body: usize, serializer: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(MESSAGE_ORIGINAL.load(Ordering::Relaxed)) };
    let field = body + CONTENT_OFFSET.load(Ordering::Relaxed) as usize;
    let replacement = std::panic::catch_unwind(|| unsafe { read_string(field) }.and_then(rewrite_content)).ok().flatten();
    let Some(text) = replacement else {
        return unsafe { original(body, serializer, a, b, c, d) };
    };
    let saved = unsafe { [std::ptr::read_unaligned((field + 8) as *const usize), std::ptr::read_unaligned((field + 16) as *const usize)] };
    unsafe {
        std::ptr::write_unaligned((field + 8) as *mut usize, text.as_ptr() as usize);
        std::ptr::write_unaligned((field + 16) as *mut usize, text.len());
    }
    let result = unsafe { original(body, serializer, a, b, c, d) };
    unsafe {
        std::ptr::write_unaligned((field + 8) as *mut usize, saved[0]);
        std::ptr::write_unaligned((field + 16) as *mut usize, saved[1]);
    }
    drop(text);
    result
}

/// Stands in for `VoiceStateUpdate`'s serializer `(out, state)`: a `self_mute` the plugins change goes out for the call
unsafe extern "C-unwind" fn voice_detour(out: usize, state: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(VOICE_ORIGINAL.load(Ordering::Relaxed)) };
    let mute_at = state + SELF_MUTE_OFFSET.load(Ordering::Relaxed) as usize;
    let wanted = std::panic::catch_unwind(|| {
        if !unsafe { crate::settings::readable(mute_at, 3) } {
            return None;
        }
        let [mute, deaf, video] = unsafe { std::ptr::read_unaligned(mute_at as *const [u8; 3]) };
        if mute > 1 || deaf > 1 || video > 1 {
            return None;
        }
        let payload = serde_json::json!({ "self_mute": mute == 1, "self_deaf": deaf == 1, "self_video": video == 1 });
        match crate::windows::ask_event("@send:VOICE_STATE_UPDATE", payload.to_string(), WAIT)? {
            Outcome::Replace(json) => {
                let changed: serde_json::Value = serde_json::from_str(&json).ok()?;
                changed["self_mute"].as_bool().filter(|&now| now != (mute == 1)).map(|now| (mute, u8::from(now)))
            }
            _ => None,
        }
    })
    .ok()
    .flatten();
    let Some((was, now)) = wanted else {
        return unsafe { original(out, state, a, b, c, d) };
    };
    unsafe { std::ptr::write(mute_at as *mut u8, now) };
    let result = unsafe { original(out, state, a, b, c, d) };
    unsafe { std::ptr::write(mute_at as *mut u8, was) };
    result
}

/// The body the plugins want a profile to have, if any
fn rewrite_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    // The users' overrides go in first, as in the gateway
    let overridden = crate::overrides::apply(bytes, crate::windows::me_id().as_deref());
    let bytes = overridden.as_deref().unwrap_or(bytes);
    let changed = rewrite_profile_by_plugins(bytes);
    changed.or(overridden)
}

fn rewrite_profile_by_plugins(bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(text).ok()?;
    let user = parsed["user"]["id"].as_str().unwrap_or("0");
    let response = format!(r#"{{"status":200,"body":{text},"request":{{"method":"GET","path":"/users/{user}/profile"}}}}"#);
    match crate::windows::ask_response(response, WAIT)? {
        Outcome::Replace(json) => {
            let changed: serde_json::Value = serde_json::from_str(&json).ok()?;
            serde_json::to_vec(&changed["body"]).ok()
        }
        _ => None,
    }
}

/// Stands in for the profile parser `(out, bytes, length)`: hands it the body the plugins made, for the call
unsafe extern "C-unwind" fn profile_detour(out: usize, bytes: usize, length: usize, a: usize, b: usize, c: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(PROFILE_ORIGINAL.load(Ordering::Relaxed)) };
    let replacement = std::panic::catch_unwind(|| {
        if bytes == 0 || length == 0 || length > MOST || !unsafe { crate::settings::readable(bytes, length) } {
            return None;
        }
        rewrite_profile(unsafe { std::slice::from_raw_parts(bytes as *const u8, length) })
    })
    .ok()
    .flatten();
    match replacement {
        Some(body) => {
            let result = unsafe { original(out, body.as_ptr() as usize, body.len(), a, b, c) };
            drop(body);
            result
        }
        None => unsafe { original(out, bytes, length, a, b, c) },
    }
}

/// The name the plugins want a file posted under, if any
fn rename_attachment(filename: &str, uploaded: Option<&str>) -> Option<String> {
    let payload = serde_json::json!({ "filename": filename, "uploaded_filename": uploaded });
    match crate::windows::ask_event("@send:ATTACHMENT", payload.to_string(), WAIT)? {
        Outcome::Replace(json) => {
            let changed: serde_json::Value = serde_json::from_str(&json).ok()?;
            let name = changed["filename"].as_str()?;
            // A name Discord can post: not empty, no path, no control characters, not absurdly long
            let fine = !name.is_empty() && name.len() <= 1024 && !name.contains(['/', '\\']) && !name.chars().any(char::is_control);
            (fine && name != filename).then(|| name.to_owned())
        }
        _ => None,
    }
}

/// Stands in for an attachment's serializer `(attachment, serializer)`: lends it the name the plugins chose, for the call
unsafe extern "C-unwind" fn attachment_detour(attachment: usize, serializer: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(ATTACHMENT_ORIGINAL.load(Ordering::Relaxed)) };
    let field = attachment + FILENAME_OFFSET.load(Ordering::Relaxed) as usize;
    let replacement = std::panic::catch_unwind(|| {
        let filename = unsafe { read_string(field) }?;
        rename_attachment(filename, unsafe { read_string(field + 24) })
    })
    .ok()
    .flatten();
    let Some(name) = replacement else {
        return unsafe { original(attachment, serializer, a, b, c, d) };
    };
    let saved = unsafe { [std::ptr::read_unaligned((field + 8) as *const usize), std::ptr::read_unaligned((field + 16) as *const usize)] };
    unsafe {
        std::ptr::write_unaligned((field + 8) as *mut usize, name.as_ptr() as usize);
        std::ptr::write_unaligned((field + 16) as *mut usize, name.len());
    }
    let result = unsafe { original(attachment, serializer, a, b, c, d) };
    unsafe {
        std::ptr::write_unaligned((field + 8) as *mut usize, saved[0]);
        std::ptr::write_unaligned((field + 16) as *mut usize, saved[1]);
    }
    drop(name);
    result
}

/// Stands in for the media loader's entry `(out, loader, request, flag)`: a picture a plugin chose goes in place of the
/// address Phoenix built around its stand-in hash, before the loader looks it up or fetches it
unsafe extern "C-unwind" fn media_detour(out: usize, loader: usize, request: usize, flag: usize, a: usize, b: usize) -> usize {
    let original: Call = unsafe { std::mem::transmute(MEDIA_ORIGINAL.load(Ordering::Relaxed)) };
    if crate::images::any() && request != 0 {
        let field = request + URL_OFFSET.load(Ordering::Relaxed) as usize;
        // SAFETY: the request is the loader's to own for this call; its address is checked before it is touched
        _ = std::panic::catch_unwind(|| unsafe { crate::images::rewrite_in_place(field) });
    }
    unsafe { original(out, loader, request, flag, a, b) }
}
