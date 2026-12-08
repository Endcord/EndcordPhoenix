//! Some of your own actions in Discord, told to the plugins as Endcord's own gateway event `ENDCORD_USER_ACTION`
//! (`{ kind, at }`), so a plugin can tell what you did from what others did to you. Relationship Notifier uses it the
//! way Endcord's version marks a friend, server or group you removed yourself.
//!
//! Kinds and where they are noticed:
//! - `relationships`: a function of `client/src\ops\relationships.rs` that one of Phoenix's commands
//!   (`commands/src\tables\*.rs`) calls: adding, removing, blocking, accepting or ignoring someone;
//! - `group_dms`: the same for `ops\group_dms.rs` and `ops\conversations.rs`: leaving or changing a group, closing a DM;
//! - `leave_guild`: a function that loads "You have left the server", the notice Phoenix shows once you left one.
//!
//! Each function found gets a small stub in front of it that notes the action and goes on into the function with every
//! register and the stack as they were, so the function itself runs unchanged. The functions are found by those shapes,
//! cached per build with their first bytes, and checked against the exception table before they are hooked. A build
//! where none is found just doesn't tell the plugins.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use endcord_common::{HookStatus, Paths, write_atomic};
use endcord_hook::Hook;
use endcord_sigscan::{Function, Image};
use serde::{Deserialize, Serialize};

use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, VirtualProtect};

use crate::log::{Log, unix_millis};
use crate::scan::LazyIndex;
use crate::settings::alloc_near;

/// The event plugins listen to
pub const EVENT: &str = "ENDCORD_USER_ACTION";

const KINDS: [&str; 3] = ["relationships", "group_dms", "leave_guild"];
const COMMANDS: &str = r"commands/src\tables\";
const LEFT_SERVER: &str = "You have left the server";
/// How many bytes of each function the cache keeps to check it against memory
const HEAD: usize = 24;
/// The most functions hooked; more means the shape matched something it shouldn't
const MOST: usize = 160;
/// An action is told at most this often per kind, in milliseconds, should a function run in a loop
const QUIET: u64 = 250;

static LAST_TOLD: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

#[derive(Serialize, Deserialize)]
struct Cached {
    kind: usize,
    begin: u32,
    end: u32,
    head: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Every function to watch, with its kind
pub fn derive(index: &LazyIndex<'_, '_>) -> Vec<(usize, Function)> {
    let image = index.image();
    let (xrefs, table) = index.get();
    // Every function of every command table
    let commands: Vec<Function> = {
        let mut found: Vec<Function> = table
            .iter()
            .filter(|entry| image.str_text(entry).is_some_and(|text| text.contains(COMMANDS) && text.ends_with(".rs")))
            .flat_map(|entry| xrefs.references_to(entry.pointer))
            .filter_map(|site| image.function_containing(site))
            .collect();
        found.sort();
        found.dedup();
        found
    };
    let called_by_a_command =
        |function: &Function| xrefs.calls_to(function.begin).any(|site| commands.binary_search_by(|command| order(command, site)).is_ok());
    let mut out = Vec::new();
    for (kind, files) in [(0, &[r"client/src\ops\relationships.rs"][..]), (1, &[r"client/src\ops\group_dms.rs", r"client/src\ops\conversations.rs"][..])] {
        for file in files {
            out.extend(xrefs.functions_in_file(image, table, file).into_iter().filter(|op| !op.guessed && called_by_a_command(op)).map(|op| (kind, op)));
        }
    }
    out.extend(xrefs.functions_using_str(image, LEFT_SERVER).into_iter().filter(|function| !function.guessed).map(|function| (2, function)));
    out.sort_by_key(|(_, function)| function.begin);
    out.dedup_by_key(|(_, function)| function.begin);
    out
}

/// How a function's range sits against an address, for a binary search of sorted functions
fn order(function: &Function, site: u32) -> std::cmp::Ordering {
    if function.end <= site {
        std::cmp::Ordering::Less
    } else if function.begin > site {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

/// The functions from the cache when their bytes still match, else derived and cached
fn locate(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths) -> Vec<(usize, Function)> {
    let image = index.image();
    let cache = paths.cache().join(format!("actions-{fingerprint}.json"));
    if let Some(cached) = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice::<Vec<Cached>>(&bytes).ok()) {
        let found: Option<Vec<(usize, Function)>> = cached
            .iter()
            .map(|entry| {
                let function = image.function_containing(entry.begin).filter(|function| function.begin == entry.begin && function.end == entry.end)?;
                (image.read(entry.begin, HEAD).map(hex).as_deref() == Some(entry.head.as_str()) && entry.kind < KINDS.len()).then_some((entry.kind, function))
            })
            .collect();
        if let Some(found) = found {
            return found;
        }
    }
    let found = derive(index);
    let entries: Vec<Cached> = found
        .iter()
        .filter_map(|&(kind, function)| Some(Cached { kind, begin: function.begin, end: function.end, head: image.read(function.begin, HEAD).map(hex)? }))
        .collect();
    if let Ok(json) = serde_json::to_vec(&entries) {
        _ = write_atomic(&cache, &json);
    }
    found
}

/// The stub in front of a watched function: keeps the argument registers (and the first four float ones), calls
/// `noticed(kind)`, puts them back and jumps on to `on` through the 8 bytes after it, which the caller fills in.
pub fn stub(kind: u32, noticed: usize) -> Vec<u8> {
    let mut code = vec![
        0x51, // push rcx
        0x52, // push rdx
        0x41, 0x50, // push r8
        0x41, 0x51, // push r9
        0x48, 0x83, 0xEC, 0x68, // sub rsp, 0x68: shadow space and four xmm slots; rsp is 16-aligned again
        0xF3, 0x0F, 0x7F, 0x44, 0x24, 0x20, // movdqu [rsp+0x20], xmm0
        0xF3, 0x0F, 0x7F, 0x4C, 0x24, 0x30, // movdqu [rsp+0x30], xmm1
        0xF3, 0x0F, 0x7F, 0x54, 0x24, 0x40, // movdqu [rsp+0x40], xmm2
        0xF3, 0x0F, 0x7F, 0x5C, 0x24, 0x50, // movdqu [rsp+0x50], xmm3
        0xB9, // mov ecx, kind
    ];
    code.extend_from_slice(&kind.to_le_bytes());
    code.extend_from_slice(&[0x48, 0xB8]); // mov rax, noticed
    code.extend_from_slice(&(noticed as u64).to_le_bytes());
    code.extend_from_slice(&[
        0xFF, 0xD0, // call rax
        0xF3, 0x0F, 0x6F, 0x44, 0x24, 0x20, // movdqu xmm0, [rsp+0x20]
        0xF3, 0x0F, 0x6F, 0x4C, 0x24, 0x30, // movdqu xmm1, [rsp+0x30]
        0xF3, 0x0F, 0x6F, 0x54, 0x24, 0x40, // movdqu xmm2, [rsp+0x40]
        0xF3, 0x0F, 0x6F, 0x5C, 0x24, 0x50, // movdqu xmm3, [rsp+0x50]
        0x48, 0x83, 0xC4, 0x68, // add rsp, 0x68
        0x41, 0x59, // pop r9
        0x41, 0x58, // pop r8
        0x5A, // pop rdx
        0x59, // pop rcx
        0xFF, 0x25, 0x00, 0x00, 0x00, 0x00, // jmp [rip+0]
    ]);
    code.extend_from_slice(&[0; 8]);
    code
}

/// Called by a stub, on whatever thread Discord runs the function: tells the plugins, at most every `QUIET` ms a kind
extern "win64" fn noticed(kind: u32) {
    _ = std::panic::catch_unwind(|| {
        let Some(slot) = LAST_TOLD.get(kind as usize) else { return };
        let now = unix_millis(std::time::SystemTime::now());
        let last = slot.load(Ordering::Relaxed);
        if now.saturating_sub(last) < QUIET || slot.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
            return;
        }
        crate::windows::tell_plugins(EVENT, serde_json::json!({ "kind": KINDS[kind as usize], "at": now }).to_string());
    });
}

/// Puts a stub in front of every watched function. A miss is logged and listed in the status, never fatal.
///
/// # Safety
/// `index` is over Discord's live module, and this runs in init, before Discord's main thread runs.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    let image: &Image<'_> = index.image();
    let started = Instant::now();
    let found = locate(index, fingerprint, paths);
    let mut counts = [0usize; 3];
    for &(kind, _) in &found {
        counts[kind] += 1;
    }
    if found.is_empty() || found.len() > MOST {
        let problem = format!("{} functions found (relationships {}, group DMs {}, leaving a server {})", found.len(), counts[0], counts[1], counts[2]);
        log.warn(&format!("actions: not watched on this build: {problem}"));
        statuses.push(HookStatus { name: "client.actions".into(), active: false, problem: Some(problem) });
        return;
    }
    // Every stub in one block near the image, written while it is still writable and made executable at the end
    let base = image.image_base as usize;
    let noticed_at = noticed as *const () as usize;
    let stubs: Vec<Vec<u8>> = found.iter().map(|&(kind, _)| stub(kind as u32, noticed_at)).collect();
    let total: usize = stubs.iter().map(|code| code.len().next_multiple_of(16)).sum();
    // SAFETY: init, nothing else allocates near the image concurrently.
    let Some(block) = (unsafe { alloc_near(base, total.next_multiple_of(0x1000)) }) else {
        log.warn("actions: no room near the image for the stubs");
        statuses.push(HookStatus { name: "client.actions".into(), active: false, problem: Some("no room for the stubs".into()) });
        return;
    };
    let mut hooked = [0usize; 3];
    let mut at = block;
    for ((kind, function), code) in found.into_iter().zip(stubs) {
        let here = at;
        at += code.len().next_multiple_of(16);
        let Some(body) = image.read(function.begin, (function.end - function.begin) as usize) else { continue };
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), here as *mut u8, code.len()) };
        // SAFETY: the bounds come from the exception table, so `body` is the whole function, and no thread runs it yet.
        match unsafe { Hook::install(body, here) } {
            Ok(hook) => {
                unsafe { std::ptr::write_unaligned((here + code.len() - 8) as *mut u64, hook.original() as u64) };
                hooked[kind] += 1;
                hooks.push(hook);
            }
            Err(error) => log.warn(&format!("actions: couldn't watch {:#x}: {error}", function.begin)),
        }
    }
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    if unsafe { VirtualProtect(block as *const _, total.next_multiple_of(0x1000), PAGE_EXECUTE_READ, &mut old) } == 0 {
        // Nothing may run into a stub that can't execute: Discord's main thread hasn't started, so the patches are put
        // back before it does
        log.error("actions: the stubs couldn't be made executable, so nothing is watched");
        for _ in 0..hooked.iter().sum::<usize>() {
            if let Some(mut hook) = hooks.pop() {
                // SAFETY: as for installing: no thread runs Discord's code yet.
                _ = unsafe { hook.uninstall() };
            }
        }
        statuses.push(HookStatus { name: "client.actions".into(), active: false, problem: Some("the stubs couldn't be made executable".into()) });
        return;
    }
    log.info(&format!(
        "actions: watching relationships {}, group DMs {}, leaving a server {} in {} ms",
        hooked[0],
        hooked[1],
        hooked[2],
        started.elapsed().as_millis()
    ));
    let active = hooked.iter().sum::<usize>() > 0;
    statuses.push(HookStatus { name: "client.actions".into(), active, problem: (!active).then(|| "none of the functions could be hooked".into()) });
}

#[cfg(test)]
mod tests {
    use iced_x86::{Decoder, DecoderOptions, Mnemonic};

    use super::*;

    #[test]
    fn the_stub_keeps_the_arguments_and_jumps_on() {
        let code = stub(2, 0x1122_3344_5566_7788);
        // The eight bytes after the jump are its target, not code
        let body = &code[..code.len() - 8];
        let mut decoder = Decoder::with_ip(64, body, 0x1000, DecoderOptions::NONE);
        let mnemonics: Vec<Mnemonic> = decoder.iter().map(|instruction| instruction.mnemonic()).collect();
        use Mnemonic::*;
        assert_eq!(
            mnemonics,
            [Push, Push, Push, Push, Sub, Movdqu, Movdqu, Movdqu, Movdqu, Mov, Mov, Call, Movdqu, Movdqu, Movdqu, Movdqu, Add, Pop, Pop, Pop, Pop, Jmp]
        );
        let mut decoder = Decoder::with_ip(64, body, 0x1000, DecoderOptions::NONE);
        let instructions: Vec<_> = decoder.iter().collect();
        assert_eq!(instructions[9].immediate32(), 2, "mov ecx, kind");
        assert_eq!(instructions[10].immediate64(), 0x1122_3344_5566_7788, "mov rax, noticed");
        // Pushed and popped in mirror order
        let registers = |range: std::ops::Range<usize>| instructions[range].iter().map(|instruction| instruction.op0_register()).collect::<Vec<_>>();
        let mut pushed = registers(0..4);
        pushed.reverse();
        assert_eq!(pushed, registers(17..21));
        assert_eq!(code.len() - 8, instructions[21].next_ip() as usize - 0x1000, "the jump reads the slot right after it");
    }
}
