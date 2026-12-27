//! Hooks where Phoenix serializes or parses JSON so plugins can change sent messages, voice state, attachment names and
//! opened profiles, plus the media loader for [`crate::images`]. Each site is found by code shape, cached per build with
//! its first bytes and offsets, and checked against the exception table. A build missing one just lacks that piece.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use endcord_common::{HookStatus, Paths, write_atomic};
use endcord_hook::{CallHook, Hook};
use endcord_runtime::Outcome;
use endcord_sigscan::{Format, Function, Image};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

use crate::guard::{self, Feature};
use crate::log::Log;
use crate::scan::LazyIndex;

const HEAD: usize = 24;
/// How long Discord's thread waits for the plugins
const WAIT: Duration = Duration::from_millis(250);
/// For a message when a plugin's request handler fetches something first (Translate)
const SLOW_WAIT: Duration = Duration::from_millis(3000);
/// Anything longer passes through untouched
const MOST: usize = 4 << 20;

/// The channel you last typed in, from the typing hook
static LAST_CHANNEL: AtomicU64 = AtomicU64::new(0);

// `install` stores each offset before its hook goes in and each trampoline right after, all before Discord's main thread
// runs, so a detour always finds its own pair set.
static MESSAGE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CONTENT_OFFSET: AtomicU32 = AtomicU32::new(0);
static STICKER_OFFSET: AtomicU32 = AtomicU32::new(0);
static MESSAGE_SELF_SECOND: AtomicBool = AtomicBool::new(false);
static VOICE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static SELF_MUTE_OFFSET: AtomicU32 = AtomicU32::new(0);
static VOICE_SELF_SECOND: AtomicBool = AtomicBool::new(false);
static PROFILE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static PROFILE_ADAPTER_VTABLE: AtomicUsize = AtomicUsize::new(0);
static ATTACHMENT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static FILENAME_OFFSET: AtomicU32 = AtomicU32::new(0);
static ATTACHMENT_SELF_SECOND: AtomicBool = AtomicBool::new(false);
static MEDIA_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static URL_OFFSET: AtomicU32 = AtomicU32::new(0);
static EDIT_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static EDIT_CONTENT_OFFSET: AtomicU32 = AtomicU32::new(0);

/// How a detour calls the original: six integer arguments in, one out. A site taking fewer gets the caller's spare
/// registers and stack slots passed along, which it ignores.
type Call = unsafe extern "C-unwind" fn(usize, usize, usize, usize, usize, usize) -> usize;

pub fn typed_in(channel: u64) {
    LAST_CHANNEL.store(channel, Ordering::Relaxed);
}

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
    /// Which argument holds the struct: 0 is the first, 1 the second (a hidden result pointer comes first on newer builds)
    #[serde(default)]
    pub arg: u8,
    /// The message serializer's `sticker_ids` Vec, 0 when the build has no such field
    #[serde(default)]
    pub sticker: u32,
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

/// In a serializer: the offset of the field written under `key`.
/// Win64 passes `(ser, key_ptr, key_len, &field)` in `(rcx, rdx, r8d, r9)`.
/// SysV x86-64 passes them in `(rdi, rsi, edx, rcx)`.
fn field_offset(image: &Image<'_>, code: &[Instruction], key: &str) -> Option<u32> {
    field_offset_base(image, code, key).map(|(offset, _)| offset)
}

fn field_offset_base(image: &Image<'_>, code: &[Instruction], key: &str) -> Option<(u32, Register)> {
    let sysv = image.format() != Format::Pe;
    let (key_reg, len_reg, field_reg) = if sysv { (Register::RSI, Register::EDX, Register::RCX) } else { (Register::RDX, Register::R8D, Register::R9) };
    (0..code.len()).find_map(|at| {
        let instruction = &code[at];
        let names_key = instruction.code() == Code::Lea_r64_m
            && instruction.op0_register() == key_reg
            && instruction.is_ip_rel_memory_operand()
            && text_starts(image, instruction.ip_rel_memory_address() as u32, key);
        let length_follows = code[at.saturating_sub(2)..code.len().min(at + 4)].iter().any(|instruction| {
            instruction.mnemonic() == Mnemonic::Mov
                && instruction.op0_register() == len_reg
                && instruction.op1_kind() == OpKind::Immediate32
                && instruction.immediate32() == key.len() as u32
        });
        if !names_key || !length_follows {
            return None;
        }
        let field_lea = |instruction: &Instruction| {
            (instruction.code() == Code::Lea_r64_m
                && instruction.op0_register() == field_reg
                && instruction.memory_index() == Register::None
                && instruction.memory_base() != Register::RIP)
                .then(|| (instruction.memory_displacement64() as u32, instruction.memory_base()))
                .filter(|&(offset, _)| offset < 0x1000)
        };
        code[at.saturating_sub(4)..at].iter().rev().find_map(field_lea).or_else(|| code[at + 1..code.len().min(at + 5)].iter().find_map(field_lea))
    })
}

/// Which of the first two integer arguments a field's base register came from.
fn argument_slot(format: Format, code: &[Instruction], base: Register) -> Option<u8> {
    let args: &[Register] = if format == Format::Pe {
        &[Register::RCX, Register::RDX, Register::R8, Register::R9]
    } else {
        &[Register::RDI, Register::RSI, Register::RDX, Register::RCX, Register::R8, Register::R9]
    };
    let mut origins: Vec<(Register, u8)> = args.iter().enumerate().map(|(index, &reg)| (reg, index as u8)).collect();
    for instruction in code {
        if matches!(instruction.mnemonic(), Mnemonic::Call | Mnemonic::Ret | Mnemonic::Jmp) {
            break;
        }
        if instruction.mnemonic() == Mnemonic::Mov
            && instruction.op_count() == 2
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Register
        {
            let (dst, src) = (instruction.op0_register(), instruction.op1_register());
            let slot = origins.iter().find(|(reg, _)| *reg == src).map(|&(_, slot)| slot);
            origins.retain(|(reg, _)| *reg != dst);
            if let Some(slot) = slot {
                origins.push((dst, slot));
            }
        }
    }
    origins.iter().find(|(reg, _)| *reg == base).map(|&(_, slot)| slot)
}

/// The create-message body's serializer (the one function that writes `enforce_nonce`) and its `content` offset
fn derive_message(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let [function] = xrefs.functions_using_str(image, "enforce_nonce")[..] else { return None };
    if function.guessed {
        return None;
    }
    let code = instructions(image, &function);
    let (offset, base) = field_offset_base(image, &code, "content")?;
    let arg = argument_slot(image.format(), &code, base)?;
    let sticker = field_offset(image, &code, "sticker_ids").unwrap_or(0);
    (arg < 2).then_some(Site { begin: function.begin, end: function.end, offset, arg, sticker })
}

/// The gateway's `VoiceStateUpdate` (op 4) serializer and its `self_mute` offset
fn derive_voice(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let mut named = xrefs.functions_using_string(image, "VoiceStateUpdate");
    let used_fallback = named.is_empty();
    if used_fallback {
        // Newer builds inline `serialize_struct` so the struct name string isn't loaded; match the serializer by its
        // four adjacent voice-state fields (`guild_id`, `channel_id`, `self_mute`, `self_deaf`).
        named = xrefs.functions_using_str(image, "self_mute");
    }
    let found: Vec<(Function, u32, u8)> = named
        .into_iter()
        .filter(|function| !function.guessed && (!used_fallback || function.end - function.begin < 0x400))
        .filter_map(|function| {
            let code = instructions(image, &function);
            if used_fallback {
                field_offset(image, &code, "channel_id")?;
            }
            let (mute, base) = field_offset_base(image, &code, "self_mute")?;
            let deaf = field_offset(image, &code, "self_deaf")?;
            let arg = argument_slot(image.format(), &code, base)?;
            (deaf == mute + 1 && arg < 2).then_some((function, mute, arg))
        })
        .collect();
    let [(function, offset, arg)] = found[..] else { return None };
    Some(Site { begin: function.begin, end: function.end, offset, arg, sticker: 0 })
}

/// The function that parses a profile's body: `deserialize_struct("UserProfile", …)` is called from a wrapper that sets
/// up the JSON reader, which is called from the one that takes the bytes
fn derive_profile(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, table) = index.get();
    let thunks: Vec<Function> = xrefs
        .functions_using_string(image, "UserProfile")
        .into_iter()
        .filter(|function| !function.guessed && function.end - function.begin < 0x80)
        .filter(|function| {
            // `lea r8,["UserProfile…"]; mov r9d,0Bh` on Win64; on SysV `(rdx, ecx)` with sret or `(rsi, edx)` without
            let code = instructions(image, function);
            let pairs: &[(Register, Register)] =
                if image.format() != Format::Pe { &[(Register::RDX, Register::ECX), (Register::RSI, Register::EDX)] } else { &[(Register::R8, Register::R9D)] };
            pairs.iter().any(|&(name_reg, len_reg)| {
                code.iter().any(|instruction| {
                    instruction.code() == Code::Lea_r64_m
                        && instruction.op0_register() == name_reg
                        && instruction.is_ip_rel_memory_operand()
                        && image
                            .read(instruction.ip_rel_memory_address() as u32, 12)
                            .is_some_and(|bytes| &bytes[..11] == b"UserProfile" && (image.format() != Format::Pe || bytes[11] == b'u'))
                }) && code.iter().any(|instruction| {
                    instruction.op0_register() == len_reg && instruction.op1_kind() == OpKind::Immediate32 && instruction.immediate32() == 11
                })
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
    if entries.is_empty() && image.format() == Format::Pe {
        // Phoenix 2.0 Windows names the struct in serde's error text rather than passing `"UserProfile"` to
        // `deserialize_struct`. Follow the deserializer that loads the struct description through its from-str reader
        // to the small entry that takes the body's bytes and length.
        for named in table.iter().filter(|entry| image.str_text(entry).is_some_and(|text| text.starts_with("struct UserProfile with"))) {
            for site in xrefs.references_to(named.pointer) {
                let Some(deserializer) = image.function_containing(site).filter(|function| !function.guessed) else { continue };
                for wrapper in
                    xrefs.callers_of(image, deserializer.begin).into_iter().filter(|function| !function.guessed && function.end - function.begin < 0x100)
                {
                    for entry in
                        xrefs.callers_of(image, wrapper.begin).into_iter().filter(|function| !function.guessed && function.end - function.begin < 0x100)
                    {
                        if xrefs.callers_of(image, entry.begin).len() <= 1 {
                            entries.push(entry);
                        }
                    }
                }
            }
        }
        entries.sort();
        entries.dedup();
    }
    if entries.is_empty() && image.format() != Format::Pe {
        // On Phoenix 2.0 Linux, `UserProfile`'s `visit_map` (which matches `"legacy_username"`) is called directly
        // from the small `from_str` wrapper, which is called from `from_slice(out, ptr, len)`.
        for visit in xrefs.functions_using_str(image, "legacy_username") {
            if visit.guessed || visit.end - visit.begin <= 0x1000 {
                continue;
            }
            for wrapper in xrefs.callers_of(image, visit.begin) {
                if wrapper.guessed || wrapper.end - wrapper.begin >= 0x100 {
                    continue;
                }
                for entry in xrefs.callers_of(image, wrapper.begin) {
                    if !entry.guessed && entry.end - entry.begin < 0x100 {
                        entries.push(entry);
                    }
                }
            }
        }
        if entries.is_empty() && image.format() == Format::Elf {
            // Newer Linux builds give the profile map an enum dispatcher. Follow the
            // profile-specific fields through that dispatcher to the existing from_slice ABI.
            let profile_maps = xrefs.functions_using_string(image, "guild_member_profile");
            for visit in xrefs.functions_using_string(image, "legacy_username") {
                if visit.guessed || visit.end - visit.begin < 0x1000 || !profile_maps.contains(&visit) {
                    continue;
                }
                for adapter in xrefs.callers_of(image, visit.begin).into_iter().filter(|f| !f.guessed && f.end - f.begin < 0x100) {
                    for dispatch in xrefs.callers_of(image, adapter.begin).into_iter().filter(|f| !f.guessed && f.end - f.begin >= 0x100) {
                        for reader in xrefs.callers_of(image, dispatch.begin).into_iter().filter(|f| !f.guessed && f.end - f.begin < 0x100) {
                            entries.extend(xrefs.callers_of(image, reader.begin).into_iter().filter(|entry| {
                                !entry.guessed
                                    && entry.end - entry.begin == 101
                                    && crate::shape::body(image, *entry).is_some_and(|body| crate::shape::hash(&body) == 0x3de4509642bec813)
                            }));
                        }
                    }
                }
            }
        }
        entries.sort();
        entries.dedup();
    }
    if let [entry] = entries[..] {
        return Some(Site { begin: entry.begin, end: entry.end, offset: 0, arg: 0, sticker: 0 });
    }
    if !entries.is_empty() {
        return None;
    }
    if image.format() == Format::Pe {
        return profile_adapter_windows_102221(image);
    }
    if image.format() != Format::Elf {
        return None;
    }

    measured_profile_adapter(image)
}

/// The measured Canary adapter is shared. Its caller carries the profile's vtable.
fn measured_profile_adapter(image: &Image<'_>) -> Option<Site> {
    if image.format() != Format::Elf {
        return None;
    }
    profile_adapter_102221(image).or_else(|| profile_adapter_102220(image)).or_else(|| profile_adapter_102203(image)).or_else(|| profile_adapter_102219(image))
}

fn profile_adapter_102221(image: &Image<'_>) -> Option<Site> {
    let witnesses = [
        (0x1a2325ca, 22, 0x43da005eff6ac155),
        (0x19fc537f, 185, 0xaba4d5d8de2b1c89),
        (0x1a3471eb, 243, 0xb19235ef02a956f5),
        (0x1a3665ed, 347, 0x978489f550fb3d67),
        (0x1a31ca83, 178, 0x6f3fe20bbd3f45e3),
        (0x1a325e0f, 212, 0x8749900a5d56a4d6),
        (0x1bd56690, 218, 0xc42cf3e1cf294a1a),
        (0x1a025eb7, 6847, 0xcb50771691d90be4),
    ];
    let valid = witnesses.into_iter().all(|(begin, len, hash)| {
        let Some(function) = crate::shape::extent(image, begin) else { return false };
        function.end - function.begin == len && crate::shape::body(image, function).is_some_and(|body| crate::shape::hash(&body) == hash)
    });
    let matches_pointer =
        |actual: Option<u64>, expected: u64| actual.is_some_and(|address| address == expected || address.checked_sub(image.image_base) == Some(expected));
    if valid
        && matches_pointer(image.pointer(0x1c692330), 0x1a3471eb)
        && matches_pointer(image.pointer(0x1c68afd0), 0x1a2325ca)
        && matches_pointer(image.pointer(0x1cbf0418), 0x1bd56690)
        && matches_pointer(image.pointer(0x1cbe6008), 0x19fc537f)
        && matches_pointer(image.pointer(0x1c91c920), 0x1a31ca83)
        && matches_pointer(image.pointer(0x1c8fd340), 0x1a325e0f)
    {
        return Some(Site { begin: 0x1a2325ca, end: 0x1a2325e0, offset: 0x1c692318, arg: 0, sticker: 0 });
    }
    None
}

fn profile_adapter_windows_102221(image: &Image<'_>) -> Option<Site> {
    let witnesses = [(0x0d76f270, 0xbc, 0xfaadcd2e544cd5e2), (0x0dea1bb0, 0xea, 0x0ea47910942b1868), (0x0dd15112, 0x1ba2, 0x94d7e9cfbd50d6de)];
    let valid = witnesses.into_iter().all(|(begin, len, hash)| {
        let Some(function) = crate::shape::extent(image, begin) else { return false };
        function.end - function.begin == len && crate::shape::body(image, function).is_some_and(|body| crate::shape::hash(&body) == hash)
    });
    let expected = u64::from(0x0dea1bb0u32).checked_add(image.image_base);
    if valid && expected.is_some_and(|address| image.pointer(0x19cc9960) == Some(address)) {
        return Some(Site { begin: 0x0d76f270, end: 0x0d76f32c, offset: 0x19cc9948, arg: 0, sticker: 0 });
    }
    None
}

fn profile_adapter_102220(image: &Image<'_>) -> Option<Site> {
    let witnesses = [
        (0x19f62812, 22, 0x43da005eff6ac155),
        (0x19d82358, 185, 0xaba4d5d8de2b1c89),
        (0x1a0733ff, 243, 0xb19235ef02a956f5),
        (0x1a091ff8, 347, 0x978489f550fb3d67),
        (0x1a049c97, 178, 0x6f3fe20bbd3f45e3),
        (0x1a0528b8, 212, 0x8749900a5d56a4d6),
        (0x1baecbe0, 218, 0xc42cf3e1cf294a1a),
        (0x1b799878, 6847, 0xcb50771691d90be4),
    ];
    let valid = witnesses.into_iter().all(|(begin, len, hash)| {
        let Some(function) = crate::shape::extent(image, begin) else { return false };
        function.end - function.begin == len && crate::shape::body(image, function).is_some_and(|body| crate::shape::hash(&body) == hash)
    });
    let visitor = image.pointer(0x1c428260);
    let adapter = image.pointer(0x1c420f00);
    let matches_pointer =
        |actual: Option<u64>, expected: u64| actual.is_some_and(|address| address == expected || address.checked_sub(image.image_base) == Some(expected));
    if valid
        && matches_pointer(visitor, 0x1a0733ff)
        && matches_pointer(adapter, 0x19f62812)
        && matches_pointer(image.pointer(0x1c97dac0), 0x1baecbe0)
        && matches_pointer(image.pointer(0x1c9755b0), 0x19d82358)
        && matches_pointer(image.pointer(0x1c6b37d0), 0x1a049c97)
        && matches_pointer(image.pointer(0x1c6943e0), 0x1a0528b8)
    {
        return Some(Site { begin: 0x19f62812, end: 0x19f62828, offset: 0x1c428248, arg: 0, sticker: 0 });
    }
    None
}

fn profile_adapter_102203(image: &Image<'_>) -> Option<Site> {
    let witnesses = [
        (0x199aea52, 22, 0x43da005eff6ac155),
        (0x197cf34e, 185, 0xaba4d5d8de2b1c89),
        (0x19abd1e0, 181, 0xbfd39c71b9d9bc53),
        (0x19ad18e8, 176, 0x246305d4d8bf92cb),
        (0x19a96ea7, 178, 0x6f3fe20bbd3f45e3),
        (0x19a9fad6, 212, 0x8749900a5d56a4d6),
        (0x1b510430, 215, 0x07834cbad61893c4),
        (0x1b1b7ee5, 6847, 0xcb50771691d90be4),
    ];
    let valid = witnesses.into_iter().all(|(begin, len, hash)| {
        let Some(function) = crate::shape::extent(image, begin) else { return false };
        function.end - function.begin == len && crate::shape::body(image, function).is_some_and(|body| crate::shape::hash(&body) == hash)
    });
    let visitor = image.pointer(0x1be538a8);
    let adapter = image.pointer(0x1be4c428);
    let matches_pointer =
        |actual: Option<u64>, expected: u64| actual.is_some_and(|address| address == expected || address.checked_sub(image.image_base) == Some(expected));
    if valid
        && matches_pointer(visitor, 0x19abd1e0)
        && matches_pointer(adapter, 0x199aea52)
        && matches_pointer(image.pointer(0x1c398d58), 0x1b510430)
        && matches_pointer(image.pointer(0x1c390810), 0x197cf34e)
        && matches_pointer(image.pointer(0x1c0dcbb0), 0x19a96ea7)
        && matches_pointer(image.pointer(0x1c0be4e8), 0x19a9fad6)
    {
        return Some(Site { begin: 0x199aea52, end: 0x199aea68, offset: 0x1be53890, arg: 0, sticker: 0 });
    }
    None
}

fn profile_adapter_102219(image: &Image<'_>) -> Option<Site> {
    let witnesses = [
        (0x19d787c2, 22, 0x43da005eff6ac155),
        (0x19b98c58, 185, 0xaba4d5d8de2b1c89),
        (0x19e89cef, 243, 0xb19235ef02a956f5),
        (0x19ea88e8, 347, 0x978489f550fb3d67),
        (0x19e60127, 178, 0x6f3fe20bbd3f45e3),
        (0x19e68d48, 212, 0x8749900a5d56a4d6),
        (0x1b903f60, 218, 0xc42cf3e1cf294a1a),
        (0x1b5aad18, 6847, 0xcb50771691d90be4),
    ];
    let valid = witnesses.into_iter().all(|(begin, len, hash)| {
        let Some(function) = crate::shape::extent(image, begin) else { return false };
        function.end - function.begin == len && crate::shape::body(image, function).is_some_and(|body| crate::shape::hash(&body) == hash)
    });
    let visitor = image.pointer(0x1c24d1a0);
    let adapter = image.pointer(0x1c245e40);
    let matches_pointer =
        |actual: Option<u64>, expected: u64| actual.is_some_and(|address| address == expected || address.checked_sub(image.image_base) == Some(expected));
    if valid
        && matches_pointer(visitor, 0x19e89cef)
        && matches_pointer(adapter, 0x19d787c2)
        && matches_pointer(image.pointer(0x1c799850), 0x1b903f60)
        && matches_pointer(image.pointer(0x1c791328), 0x19b98c58)
        && matches_pointer(image.pointer(0x1c4d7758), 0x19e60127)
        && matches_pointer(image.pointer(0x1c4b8ea0), 0x19e68d48)
    {
        return Some(Site { begin: 0x19d787c2, end: 0x19d787d8, offset: 0x1c24d188, arg: 0, sticker: 0 });
    }
    None
}

/// A message attachment's serializer, and where its `filename` is: the one function that writes `filename`,
/// `uploaded_filename` (the String right after it) and `is_spoiler`
fn derive_attachment(index: &LazyIndex<'_, '_>, message: Option<&Site>) -> Option<Site> {
    let image = index.image();
    let (xrefs, _) = index.get();
    let mut found: Vec<(Function, u32, u8)> = xrefs
        .functions_using_str(image, "uploaded_filename")
        .into_iter()
        .filter(|function| !function.guessed)
        .filter_map(|function| {
            let code = instructions(image, &function);
            let (filename, base) = field_offset_base(image, &code, "filename")?;
            let uploaded = field_offset(image, &code, "uploaded_filename")?;
            field_offset_base(image, &code, "is_spoiler")?;
            let arg = argument_slot(image.format(), &code, base)?;
            (uploaded == filename + 24 && arg < 2).then_some((function, filename, arg))
        })
        .collect();
    if found.len() > 1
        && let Some(message) = message
    {
        // The serializer the message uses is compiled just before CreateMessage's own, with at most alignment
        // padding between the two functions.
        let adjacent: Vec<_> = found.iter().copied().filter(|(function, ..)| function.end <= message.begin && message.begin - function.end <= 0x100).collect();
        if adjacent.len() == 1 {
            found = adjacent;
        }
    }
    if found.len() > 1 {
        // Older builds have a text serializer (&self first) beside a serde_json::Value one (out first).
        let text_style: Vec<_> = found.iter().copied().filter(|(_, _, arg)| *arg == 0).collect();
        if text_style.len() == 1 {
            found = text_style;
        }
    }
    let [(function, offset, arg)] = found[..] else { return None };
    Some(Site { begin: function.begin, end: function.end, offset, arg, sticker: 0 })
}
/// The media loader copies the request from arg3 (`r8` on Win64, `rdx` on SysV) to a register first, then reads its
/// URL as `(ptr, len)` at `X` and `X + 8`, so the `String` is at `X - 8`.
fn url_offset(image: &Image<'_>, code: &[Instruction]) -> Option<u32> {
    let sysv = image.format() != Format::Pe;
    let arg3 = if sysv { Register::RDX } else { Register::R8 };
    let mut aliases = vec![arg3];
    let mut previous: Option<(Register, u64)> = None;
    for instruction in code.iter().take(96) {
        if instruction.mnemonic() == Mnemonic::Mov
            && instruction.op_count() == 2
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Register
        {
            let (destination, source) = (instruction.op0_register(), instruction.op1_register());
            if aliases.contains(&source) && !aliases.contains(&destination) {
                aliases.push(destination);
            }
            previous = None;
            continue;
        }
        let load = instruction.mnemonic() == Mnemonic::Mov
            && instruction.op_count() == 2
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Memory
            && aliases.contains(&instruction.memory_base())
            && instruction.memory_index() == Register::None;
        if load {
            let register = instruction.op0_register();
            let at = instruction.memory_displacement64();
            if let Some((previous_register, previous_at)) = previous
                && previous_register != register
                && at == previous_at + 8
                && (8..0x400).contains(&previous_at)
            {
                return Some(previous_at as u32 - 8);
            }
            previous = Some((register, at));
        } else {
            previous = None;
        }
    }
    None
}

/// The media loader's entry, which every avatar, banner and badge icon goes through, and its URL offset. On older
/// builds it is found through the small wrapper around the `"badge-icons"` classifier. Phoenix 2.0 Windows keeps that
/// classifier inline, so the entry is found in `media/src/loader.rs` by its four arguments and request URL fields.
fn derive_media(index: &LazyIndex<'_, '_>) -> Option<Site> {
    let image = index.image();
    let (xrefs, table) = index.get();
    let loaders: Vec<Function> = xrefs.functions_in_file(image, table, "media/src/loader.rs").into_iter().filter(|function| !function.guessed).collect();
    let mut found: Vec<Function> = Vec::new();
    let mut fallback: Vec<Function> = Vec::new();
    let mut classifiers = xrefs.functions_using_str(image, "badge-icons");
    if classifiers.is_empty() {
        classifiers = xrefs.functions_using_string(image, "badge-icons");
    }
    for classifier in classifiers {
        for wrapper in xrefs.callers_of(image, classifier.begin) {
            if wrapper.end - wrapper.begin > 0x40 {
                continue;
            }
            for caller in xrefs.callers_of(image, wrapper.begin) {
                if caller.end - caller.begin > 0x400 {
                    if loaders.contains(&caller) {
                        found.push(caller);
                    } else {
                        fallback.push(caller);
                    }
                }
            }
        }
    }
    if found.is_empty() {
        found = fallback;
    }
    found.sort();
    found.dedup();
    let mut with_offset: Vec<(Function, u32)> =
        found.into_iter().filter_map(|loader| url_offset(image, &instructions(image, &loader)).map(|off| (loader, off))).collect();
    if with_offset.is_empty() && image.format() == Format::Pe {
        for loader in loaders.into_iter().filter(|loader| loader.end - loader.begin >= 0x400) {
            let code = instructions(image, &loader);
            let saves_flag = code.iter().take(24).any(|instruction| {
                instruction.mnemonic() == Mnemonic::Mov
                    && instruction.op0_kind() == OpKind::Memory
                    && instruction.op1_kind() == OpKind::Register
                    && matches!(instruction.op1_register(), Register::R9 | Register::R9D | Register::R9L)
            });
            if !saves_flag {
                continue;
            }
            if let Some(offset) = url_offset(image, &code) {
                with_offset.push((loader, offset));
            }
        }
    }
    let [(loader, offset)] = with_offset[..] else { return None };
    Some(Site { begin: loader.begin, end: loader.end, offset, arg: 0, sticker: 0 })
}

/// Every site this build has
pub fn derive(index: &LazyIndex<'_, '_>) -> Sites {
    let message = derive_message(index);
    Sites {
        message,
        voice: derive_voice(index),
        profile: derive_profile(index),
        attachment: derive_attachment(index, message.as_ref()),
        media: derive_media(index),
    }
}

#[derive(Serialize, Deserialize)]
struct Cached {
    #[serde(default)]
    version: u32,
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
        && cached.version == 3
        && heads(image, &cached.sites) == cached.heads
        && cached.sites.profile.is_none_or(|site| site.offset == 0 || measured_profile_adapter(image) == Some(site))
    {
        return cached.sites;
    }
    let sites = derive(index);
    if let Ok(json) = serde_json::to_vec(&Cached { version: 3, heads: heads(image, &sites), sites: sites.clone() }) {
        _ = write_atomic(&cache, &json);
    }
    sites
}

/// A miss is logged and listed in the status, never fatal.
///
/// # Safety
/// `index` is over Discord's live module (or file image with `base`), and this runs before Discord's main thread runs.
pub unsafe fn install(index: &LazyIndex<'_, '_>, fingerprint: &str, paths: &Paths, log: &Arc<Log>, hooks: &mut Vec<Hook>, statuses: &mut Vec<HookStatus>) {
    // SAFETY: forwarded from `install`.
    unsafe { install_at(index, fingerprint, paths, log, None, hooks, statuses) };
}

/// Like [`install`], patching at `base + rva` when `base` is `Some` (Unix file scan + mapped ELF base).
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
    let image = index.image();
    let started = Instant::now();
    let mut sites = locate(index, fingerprint, paths);
    // (status name, feature, site, detour, where the trampoline goes, where the offset goes)
    type Plan<'a> = (&'a str, Feature, Option<Site>, usize, &'a AtomicUsize, Option<&'a AtomicU32>);
    let profile_detour_address = if let Some(profile) = sites.profile.filter(|site| site.offset != 0) {
        if let Some(address) =
            base.or_else(|| usize::try_from(image.image_base).ok().filter(|base| *base != 0)).and_then(|base| base.checked_add(profile.offset as usize))
        {
            PROFILE_ADAPTER_VTABLE.store(address, Ordering::Relaxed);
        } else {
            log.warn("profile adapter needs a mapped module base");
            sites.profile = None;
        }
        profile_adapter_detour as *const () as usize
    } else {
        profile_detour as *const () as usize
    };
    if let Some(site) = sites.message {
        MESSAGE_SELF_SECOND.store(site.arg == 1, Ordering::Relaxed);
        STICKER_OFFSET.store(site.sticker, Ordering::Relaxed);
    }
    if let Some(site) = sites.voice {
        VOICE_SELF_SECOND.store(site.arg == 1, Ordering::Relaxed);
    }
    if let Some(site) = sites.attachment {
        ATTACHMENT_SELF_SECOND.store(site.arg == 1, Ordering::Relaxed);
    }
    let plan: [Plan<'_>; 5] = [
        ("client.send_message", Feature::Messages, sites.message, message_detour as *const () as usize, &MESSAGE_ORIGINAL, Some(&CONTENT_OFFSET)),
        ("gateway.voice_state", Feature::Voice, sites.voice, voice_detour as *const () as usize, &VOICE_ORIGINAL, Some(&SELF_MUTE_OFFSET)),
        ("http.user_profile", Feature::Profiles, sites.profile, profile_detour_address, &PROFILE_ORIGINAL, None),
        ("client.send_attachment", Feature::Messages, sites.attachment, attachment_detour as *const () as usize, &ATTACHMENT_ORIGINAL, Some(&FILENAME_OFFSET)),
        ("media.load", Feature::Pictures, sites.media, media_detour as *const () as usize, &MEDIA_ORIGINAL, Some(&URL_OFFSET)),
    ];
    for (name, feature, site, detour, original, offset) in plan {
        if guard::held_back(feature, name, statuses) {
            continue;
        }
        let Some(site) = site else {
            log.warn(&format!("{name}: not found on this build"));
            statuses.push(HookStatus { name: name.into(), active: false, problem: Some("not found on this build".into()) });
            continue;
        };
        let checked = image.function_containing(site.begin).filter(|function| function.begin == site.begin && function.end == site.end && !function.guessed);
        // SAFETY: forwarded from `install_at`.
        let Some(code) = checked.and_then(|function| unsafe { crate::live_code(image, base, function.begin, function.end) }) else {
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
                guard::trampoline(hook.original(), feature);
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
    install_edit(image, base, log, statuses);
    log.info(&format!("serde hooks ready in {} ms", started.elapsed().as_millis()));
}

/// rustc lays a `String` out as capacity, pointer, length
///
/// # Safety
/// `at` is a `String` of the call in progress, which nothing frees or changes while the result is used.
unsafe fn read_string<'a>(at: usize) -> Option<&'a str> {
    // SAFETY: `readable` only queries memory, and each read comes after it vouches for exactly those bytes.
    unsafe {
        if !crate::readable(at, 24) {
            return None;
        }
        let pointer = std::ptr::read_unaligned((at + 8) as *const usize);
        let length = std::ptr::read_unaligned((at + 16) as *const usize);
        if length == 0 || length > MOST || !crate::readable(pointer, length) {
            return None;
        }
        std::str::from_utf8(std::slice::from_raw_parts(pointer as *const u8, length)).ok()
    }
}

/// Like [`read_string`], but an empty message content is valid.
///
/// # Safety
/// `at` is a `String` of the call in progress, which nothing frees or changes while the result is used.
unsafe fn read_message_text<'a>(at: usize) -> Option<&'a str> {
    // SAFETY: readable checks the exact range before each read.
    unsafe {
        if !crate::readable(at, 24) {
            return None;
        }
        let capacity = std::ptr::read_unaligned(at as *const usize);
        let pointer = std::ptr::read_unaligned((at + 8) as *const usize);
        let length = std::ptr::read_unaligned((at + 16) as *const usize);
        if capacity > isize::MAX as usize || length > capacity || length > MOST {
            return None;
        }
        if length == 0 {
            return Some("");
        }
        if pointer == 0 || !crate::readable(pointer, length) {
            return None;
        }
        std::str::from_utf8(std::slice::from_raw_parts(pointer as *const u8, length)).ok()
    }
}

/// Lends `text` to the `String` at `field` for one call of Discord's. Its pointer and length point at `text` until this
/// drops and then get Discord's back, also if Discord's code unwinds. The capacity stays, so Discord never frees ours.
struct Lent<'a> {
    field: usize,
    saved: [usize; 2],
    _text: std::marker::PhantomData<&'a str>,
}

impl<'a> Lent<'a> {
    /// # Safety
    /// `read_string(field)` just succeeded, and the `String` lives, unshared, until the `Lent` drops.
    unsafe fn new(field: usize, text: &'a str) -> Self {
        // SAFETY: read_string found the String's 24 bytes readable, and as Discord's live value of this call it is writable.
        unsafe {
            let saved = [std::ptr::read_unaligned((field + 8) as *const usize), std::ptr::read_unaligned((field + 16) as *const usize)];
            std::ptr::write_unaligned((field + 8) as *mut usize, text.as_ptr() as usize);
            std::ptr::write_unaligned((field + 16) as *mut usize, text.len());
            Self { field, saved, _text: std::marker::PhantomData }
        }
    }
}

impl Drop for Lent<'_> {
    fn drop(&mut self) {
        // SAFETY: the same two words `new` wrote, in a String that outlives the `Lent`.
        unsafe {
            std::ptr::write_unaligned((self.field + 8) as *mut usize, self.saved[0]);
            std::ptr::write_unaligned((self.field + 16) as *mut usize, self.saved[1]);
        }
    }
}

/// A message body's `sticker_ids` Vec, lent replacement elements for one serializer call.
struct StickersPatch {
    field: usize,
    original: Vec<u64>,
    original_len: usize,
}

impl StickersPatch {
    /// # Safety
    /// `field` is a live `Vec<u64>` of the serializer call in progress.
    unsafe fn install(field: usize, replacement: &[u64]) -> Option<Self> {
        // SAFETY: every read below is preceded by a readable check of its range.
        unsafe {
            if replacement.len() > 64 || !crate::readable(field, 24) {
                return None;
            }
            let capacity = std::ptr::read_unaligned(field as *const usize);
            let pointer = std::ptr::read_unaligned((field + 8) as *const usize);
            let original_len = std::ptr::read_unaligned((field + 16) as *const usize);
            if capacity > 64 || original_len > capacity || replacement.len() > capacity {
                return None;
            }
            if !replacement.is_empty() && (pointer == 0 || !crate::readable(pointer, replacement.len() * 8)) {
                return None;
            }
            let original = if original_len == 0 {
                Vec::new()
            } else {
                if pointer == 0 || !crate::readable(pointer, original_len * 8) {
                    return None;
                }
                let mut ids = Vec::with_capacity(original_len);
                for index in 0..original_len {
                    ids.push(std::ptr::read_unaligned((pointer + index * 8) as *const u64));
                }
                ids
            };
            if pointer != 0 {
                for (index, &id) in replacement.iter().enumerate() {
                    std::ptr::write_unaligned((pointer + index * 8) as *mut u64, id);
                }
            }
            std::ptr::write_unaligned((field + 16) as *mut usize, replacement.len());
            Some(Self { field, original, original_len })
        }
    }
}

impl Drop for StickersPatch {
    fn drop(&mut self) {
        // SAFETY: `field` is the same Vec of the call in progress, and `original` came from its own buffer.
        unsafe {
            let pointer = std::ptr::read_unaligned((self.field + 8) as *const usize);
            if pointer != 0 {
                for (index, &id) in self.original.iter().enumerate() {
                    std::ptr::write_unaligned((pointer + index * 8) as *mut u64, id);
                }
            }
            std::ptr::write_unaligned((self.field + 16) as *mut usize, self.original_len);
        }
    }
}

/// `sticker_ids` of a create-message body, as the numbers Discord sends. None when the Vec isn't readable.
///
/// # Safety
/// `field` is a live `Vec<u64>` of the serializer call in progress.
unsafe fn read_stickers(field: usize) -> Option<Vec<u64>> {
    // SAFETY: every read is preceded by a readable check.
    unsafe {
        if !crate::readable(field, 24) {
            return None;
        }
        let capacity = std::ptr::read_unaligned(field as *const usize);
        let pointer = std::ptr::read_unaligned((field + 8) as *const usize);
        let length = std::ptr::read_unaligned((field + 16) as *const usize);
        if capacity > 64 || length > capacity {
            return None;
        }
        if length == 0 {
            return Some(Vec::new());
        }
        if pointer == 0 || !crate::readable(pointer, length * 8) {
            return None;
        }
        let mut ids = Vec::with_capacity(length);
        for index in 0..length {
            ids.push(std::ptr::read_unaligned((pointer + index * 8) as *const u64));
        }
        Some(ids)
    }
}

fn sticker_ids_from_json(value: &serde_json::Value) -> Option<Vec<u64>> {
    let items = value.as_array()?;
    if items.len() > 64 {
        return None;
    }
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        let id = match item {
            serde_json::Value::String(text) => text.parse::<u64>().ok(),
            serde_json::Value::Number(number) => number.as_u64(),
            _ => None,
        }?;
        if id == 0 {
            return None;
        }
        ids.push(id);
    }
    Some(ids)
}

struct Rewrite {
    content: Option<String>,
    stickers: Option<Vec<u64>>,
}

fn held_command(stickers: Option<&[u64]>) -> Rewrite {
    Rewrite { content: Some(String::new()), stickers: stickers.filter(|ids| !ids.is_empty()).map(|_| Vec::new()) }
}

/// One measured build's update-message body builder. It writes `content` into a `serde_json::Value` through
/// `target` at `call`; the message's channel and message IDs sit 16 and 8 bytes before the borrowed content string.
#[derive(Clone, Copy)]
struct EditBuild {
    function: u32,
    len: u32,
    hash: u64,
    call: u32,
    call_len: u8,
    target: u32,
    /// Nonzero for a rip-relative call through this GOT slot (Linux PIE)
    slot: u32,
    content: u32,
}

const EDIT_BUILDS: &[EditBuild] = &[
    // Windows Stable 2.0.102170 and PTB 2.0.102154
    EditBuild { function: 0x5fed420, len: 0x28e6, hash: 0xddd5fa62eaee8fa9, call: 0x5fee72a, call_len: 5, target: 0x10c372cc, slot: 0, content: 0x418 },
    // Windows Canary 2.0.102221
    EditBuild { function: 0x575addb, len: 0x29ff, hash: 0x61037adf5bf4ecd5, call: 0x575c11d, call_len: 5, target: 0x11a02ef8, slot: 0, content: 0x440 },
    // Linux Stable 2.0.102204 and PTB 2.0.102199
    EditBuild {
        function: 0xe86d4ff,
        len: 0x277a,
        hash: 0x70c7ab037b4761de,
        call: 0xe86e3c7,
        call_len: 6,
        target: 0x13654379,
        slot: 0x1b585240,
        content: 0x418,
    },
    // Linux Canary 2.0.102221
    EditBuild {
        function: 0xe7972a5,
        len: 0x2976,
        hash: 0xf3a188d1c5c99962,
        call: 0xe798244,
        call_len: 6,
        target: 0x14440d07,
        slot: 0x1c8f9c70,
        content: 0x440,
    },
];

struct ResolvedEdit {
    build: EditBuild,
    call: usize,
    call_len: usize,
    target: usize,
}

fn edit_code<'a>(image: &'a Image<'_>, base: Option<usize>, rva: u32, len: usize) -> Option<&'a [u8]> {
    if let Some(base) = base {
        let end = rva.checked_add(u32::try_from(len).ok()?)?;
        // SAFETY: install_at only passes the live main image base, and `rva..end` was checked.
        unsafe { crate::live_code(image, Some(base), rva, end) }
    } else {
        image.read(rva, len)
    }
}

/// Finds the measured update-message body builder and the call that turns its content into a JSON string.
/// When `live` is true the call's resolved target is checked too, so a moved GOT entry or call target refuses the hook.
fn resolve_edit(image: &Image<'_>, base: Option<usize>, live: bool) -> Result<ResolvedEdit, String> {
    let module_base = base.unwrap_or(image.image_base as usize);
    for build in EDIT_BUILDS {
        let Some(bytes) = edit_code(image, base, build.function, build.len as usize) else { continue };
        let Some(masked) = crate::shape::mask(bytes, build.function) else { continue };
        if crate::shape::hash(&masked) != build.hash {
            continue;
        }
        let Some(offset) = build.call.checked_sub(build.function).map(|offset| offset as usize) else { continue };
        let Some(call) = bytes.get(offset..offset + build.call_len as usize) else { continue };
        if build.slot == 0 {
            if call.len() != 5 || call[0] != 0xE8 {
                continue;
            }
            let rel = i32::from_le_bytes(call[1..5].try_into().expect("four bytes"));
            let target_rva = i64::from(build.call) + 5 + i64::from(rel);
            if target_rva != i64::from(build.target) {
                continue;
            }
            let Some(target) = module_base.checked_add(build.target as usize) else { continue };
            if live && (target == 0 || !crate::readable(target, 16)) {
                continue;
            }
            return Ok(ResolvedEdit { build: *build, call: call.as_ptr() as usize, call_len: call.len(), target });
        }
        if call.len() != 6 || call[0] != 0xFF || call[1] != 0x15 {
            continue;
        }
        let disp = i32::from_le_bytes(call[2..6].try_into().expect("four bytes"));
        let slot_rva = i64::from(build.call) + 6 + i64::from(disp);
        if slot_rva != i64::from(build.slot) {
            continue;
        }
        let Some(target) = module_base.checked_add(build.target as usize) else { continue };
        if live {
            let Some(slot) = module_base.checked_add(build.slot as usize) else { continue };
            if !crate::readable(slot, 8) {
                continue;
            }
            // SAFETY: the GOT slot is readable for eight bytes and lives in the mapped image.
            let resolved = unsafe { std::ptr::read_unaligned(slot as *const usize) };
            if resolved != target || target == 0 || !crate::readable(target, 16) {
                continue;
            }
        }
        return Ok(ResolvedEdit { build: *build, call: call.as_ptr() as usize, call_len: call.len(), target });
    }
    Err("not found on this build".into())
}

/// What the checker reports for the update-message hook without changing the image.
pub fn check_edit(image: &Image<'_>) -> Result<String, String> {
    let site = resolve_edit(image, None, false)?;
    Ok(format!("{:#x}, field at {:#x}", site.build.call, site.build.content))
}

type EditValueString = unsafe extern "C-unwind" fn(usize, usize) -> usize;

/// The channel and message IDs are Snowflakes: positive, at most 20 decimal digits.
fn snowflake(id: u64) -> bool {
    id > 0 && id <= 9_999_999_999_999_999_999
}

/// # Safety
/// `source` must point at the content `&str` of the update-message future on Discord's thread, with its two ID fields
/// immediately before it, for the duration of this call.
unsafe fn edit_fields<'a>(source: usize) -> Option<(&'a str, u64, u64)> {
    let ids = source.checked_sub(16)?;
    if !crate::readable(source, 16) || !crate::readable(ids, 16) {
        return None;
    }
    // SAFETY: both ranges were checked readable and hold unaligned integers.
    let (channel, message) = unsafe { (std::ptr::read_unaligned(ids as *const u64), std::ptr::read_unaligned((ids + 8) as *const u64)) };
    if !snowflake(channel) || !snowflake(message) {
        return None;
    }
    // SAFETY: the `&str` is the live value at `source`, checked readable above.
    let (pointer, length) = unsafe { (std::ptr::read_unaligned(source as *const usize), std::ptr::read_unaligned((source + 8) as *const usize)) };
    if length == 0 || length > MOST || pointer == 0 || !crate::readable(pointer, length) {
        return None;
    }
    // SAFETY: the bytes at `pointer..pointer+length` were checked readable.
    let text = unsafe { std::str::from_utf8(std::slice::from_raw_parts(pointer as *const u8, length)).ok()? };
    Some((text, channel, message))
}

fn rewrite_edit(original: &str, channel: u64, message: u64) -> Option<String> {
    let request = serde_json::json!({
        "method": "PATCH",
        "path": format!("/channels/{channel}/messages/{message}"),
        "query": {},
        "body": { "content": original },
    });
    let wait = if crate::running::slow_requests() { SLOW_WAIT } else { WAIT };
    match crate::running::ask_request(request.to_string(), wait)? {
        Outcome::Replace(json) => {
            let changed: serde_json::Value = serde_json::from_str(&json).ok()?;
            let content = changed["body"]["content"].as_str()?;
            (content != original).then(|| content.to_owned())
        }
        _ => None,
    }
}

/// # Safety
/// See [`edit_fields`].
unsafe fn rewrite_edit_at(source: usize) -> Option<String> {
    // SAFETY: forwarded from this function's contract.
    let (original, channel, message) = unsafe { edit_fields(source)? };
    rewrite_edit(original, channel, message)
}

/// Detour at the update-message body's `Value::String` call. The replacement string is copied by the original call,
/// so only the local fat pointer changes and Discord's own string is never touched.
unsafe extern "C-unwind" fn edit_content_detour(dest: usize, source: usize) -> usize {
    let _scope = guard::enter(Feature::Messages);
    let original_address = EDIT_ORIGINAL.load(Ordering::Relaxed);
    if original_address == 0 {
        return 0;
    }
    // SAFETY: the call hook is installed only after EDIT_ORIGINAL holds the measured Value::String target.
    let original: EditValueString = unsafe { std::mem::transmute(original_address) };
    // SAFETY: `source` is the content `&str` argument of the update-message call on Discord's thread.
    let replacement = std::panic::catch_unwind(|| unsafe { rewrite_edit_at(source) }).ok().flatten();
    match replacement {
        Some(text) => {
            let slice: &str = text.as_str();
            let source = (&slice as *const &str) as usize;
            // SAFETY: `slice` lives through the call, and the original call only reads its pointer and length.
            guard::discord(|| unsafe { original(dest, source) })
        }
        // SAFETY: the original, with the arguments it came with.
        None => guard::discord(|| unsafe { original(dest, source) }),
    }
}

fn install_edit(image: &Image<'_>, base: Option<usize>, log: &Arc<Log>, statuses: &mut Vec<HookStatus>) {
    const NAME: &str = "client.edit_message";
    if guard::held_back(Feature::Messages, NAME, statuses) {
        return;
    }
    let result = (|| -> Result<String, String> {
        let site = resolve_edit(image, base, true)?;
        if site.call == 0 || !crate::readable(site.call, site.call_len) {
            return Err("the edit call site isn't readable".into());
        }
        // SAFETY: resolve_edit verified the whole build body and that this range is mapped call code.
        let call = unsafe { std::slice::from_raw_parts(site.call as *const u8, site.call_len) };
        EDIT_CONTENT_OFFSET.store(site.build.content, Ordering::Relaxed);
        // SAFETY: the call instruction was verified by the whole-function hash and its target was resolved above.
        let hook = match unsafe { CallHook::install(call, edit_content_detour as *const () as usize, site.target) } {
            Ok(hook) => hook,
            Err(error) => {
                EDIT_CONTENT_OFFSET.store(0, Ordering::Relaxed);
                return Err(error.to_string());
            }
        };
        EDIT_ORIGINAL.store(hook.original(), Ordering::SeqCst);
        Ok(format!("{:#x}, call at {:#x}, field at {:#x}", site.build.function, site.build.call, site.build.content))
    })();
    match &result {
        Ok(found) => {
            log.info(&format!("{NAME}: hooked {found}"));
            statuses.push(HookStatus { name: NAME.into(), active: true, problem: None });
        }
        Err(problem) => {
            log.warn(&format!("{NAME}: not found ({problem})"));
            statuses.push(HookStatus { name: NAME.into(), active: false, problem: Some(problem.clone()) });
        }
    }
}

/// The content and stickers the plugins want instead, if any. The channel is the one last typed in.
fn rewrite_message(original: &str, original_stickers: Option<Vec<u64>>) -> Option<Rewrite> {
    let channel = LAST_CHANNEL.load(Ordering::Relaxed);
    // A text command first ("/bold hi"), then what the plugins do to any message
    let mut content = original.to_owned();
    if content.starts_with('/')
        && let Some(made) = crate::running::ask_command(content.clone(), channel, WAIT)
    {
        if made.is_empty() {
            return Some(held_command(original_stickers.as_deref()));
        }
        content = made;
    }
    let mut body = serde_json::Map::new();
    body.insert("content".into(), serde_json::Value::String(content.clone()));
    if let Some(stickers) = original_stickers.as_ref().filter(|stickers| !stickers.is_empty()) {
        body.insert("sticker_ids".into(), serde_json::Value::Array(stickers.iter().map(|id| serde_json::Value::String(id.to_string())).collect()));
    }
    let request = serde_json::json!({
        "method": "POST", "path": format!("/channels/{channel}/messages"), "query": {}, "body": serde_json::Value::Object(body)
    });
    let wait = if crate::running::slow_requests() { SLOW_WAIT } else { WAIT };
    let mut stickers = None;
    match crate::running::ask_request(request.to_string(), wait) {
        Some(Outcome::Replace(json)) => {
            if let Ok(changed) = serde_json::from_str::<serde_json::Value>(&json) {
                if let Some(text) = changed["body"]["content"].as_str() {
                    content = text.to_owned();
                }
                if let Some(value) = changed["body"].get("sticker_ids")
                    && let Some(ids) = sticker_ids_from_json(value)
                    && original_stickers.as_deref() != Some(ids.as_slice())
                {
                    stickers = Some(ids);
                }
            }
        }
        // A handler returned false, so hold it back as an empty message
        Some(Outcome::Drop) => {
            content = String::new();
            if original_stickers.as_ref().is_some_and(|stickers| !stickers.is_empty()) {
                stickers = Some(Vec::new());
            }
        }
        _ => {}
    }
    let changed_content = (content != original).then_some(content);
    (changed_content.is_some() || stickers.is_some()).then_some(Rewrite { content: changed_content, stickers })
}

/// Detour for the create-message body's serializer `(body, serializer)`. The new text is lent to the body for this call
/// and Discord's put back, so its allocation is never touched.
unsafe extern "C-unwind" fn message_detour(first: usize, second: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let _scope = guard::enter(Feature::Messages);
    // SAFETY: MESSAGE_ORIGINAL holds this hook's trampoline, see the statics.
    let original: Call = unsafe { std::mem::transmute(MESSAGE_ORIGINAL.load(Ordering::Relaxed)) };
    let body = if MESSAGE_SELF_SECOND.load(Ordering::Relaxed) { second } else { first };
    let field = body.wrapping_add(CONTENT_OFFSET.load(Ordering::Relaxed) as usize);
    let sticker_offset = STICKER_OFFSET.load(Ordering::Relaxed) as usize;
    let sticker_field = (sticker_offset != 0).then(|| body.wrapping_add(sticker_offset));
    // SAFETY: `body` is the serializer's argument, held by Discord on this thread for the whole call.
    let replacement = std::panic::catch_unwind(|| unsafe {
        let text = read_message_text(field)?;
        let stickers = sticker_field.and_then(|field| read_stickers(field));
        rewrite_message(text, stickers)
    })
    .ok()
    .flatten();
    let Some(rewrite) = replacement else {
        // SAFETY: the original, with the arguments it came with.
        return guard::discord(|| unsafe { original(first, second, a, b, c, d) });
    };
    let _lent = rewrite.content.as_deref().map(|text| {
        // SAFETY: read_string just read this String, which `body` holds until the call returns.
        unsafe { Lent::new(field, text) }
    });
    let _stickers = rewrite.stickers.as_deref().zip(sticker_field).and_then(|(ids, field)| {
        // SAFETY: read_stickers just read this Vec, which `body` holds until the call returns.
        unsafe { StickersPatch::install(field, ids) }
    });
    // SAFETY: the original, with the content and stickers pointing at the replacements until they drop.
    guard::discord(|| unsafe { original(first, second, a, b, c, d) })
}

/// Detour for `VoiceStateUpdate`'s serializer `(out, state)`. A changed `self_mute` applies to this call only.
unsafe extern "C-unwind" fn voice_detour(first: usize, second: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let _scope = guard::enter(Feature::Voice);
    // SAFETY: VOICE_ORIGINAL holds this hook's trampoline, see the statics.
    let original: Call = unsafe { std::mem::transmute(VOICE_ORIGINAL.load(Ordering::Relaxed)) };
    let state = if VOICE_SELF_SECOND.load(Ordering::Relaxed) { second } else { first };
    let mute_at = state + SELF_MUTE_OFFSET.load(Ordering::Relaxed) as usize;
    let wanted = std::panic::catch_unwind(|| {
        // SAFETY: reads the three flags of the state Discord passed, only once `readable` vouches for them.
        let [mute, deaf, video] = unsafe {
            if !crate::readable(mute_at, 3) {
                return None;
            }
            std::ptr::read_unaligned(mute_at as *const [u8; 3])
        };
        if mute > 1 || deaf > 1 || video > 1 {
            return None;
        }
        let payload = serde_json::json!({ "self_mute": mute == 1, "self_deaf": deaf == 1, "self_video": video == 1 });
        match crate::running::ask_event("@send:VOICE_STATE_UPDATE", payload.to_string(), WAIT)? {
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
        // SAFETY: the original, with the arguments it came with.
        return guard::discord(|| unsafe { original(first, second, a, b, c, d) });
    };
    // SAFETY: the byte was just read from the state Discord holds on this thread for the call, so it is live and writable.
    // It gets its value back before returning.
    unsafe {
        std::ptr::write(mute_at as *mut u8, now);
        let result = guard::discord(|| original(first, second, a, b, c, d));
        std::ptr::write(mute_at as *mut u8, was);
        result
    }
}

/// The body the plugins want a profile to have, if any
fn rewrite_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    // The users' overrides go in first, as in the gateway
    let overridden = crate::overrides::apply(bytes, crate::running::me_id().as_deref());
    let bytes = overridden.as_deref().unwrap_or(bytes);
    let changed = rewrite_profile_by_plugins(bytes);
    changed.or(overridden)
}

fn rewrite_profile_by_plugins(bytes: &[u8]) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(text).ok()?;
    let user = parsed["user"]["id"].as_str().unwrap_or("0");
    let response = format!(r#"{{"status":200,"body":{text},"request":{{"method":"GET","path":"/users/{user}/profile"}}}}"#);
    match crate::running::ask_response(response, WAIT)? {
        Outcome::Replace(json) => {
            let changed: serde_json::Value = serde_json::from_str(&json).ok()?;
            serde_json::to_vec(&changed["body"]).ok()
        }
        _ => None,
    }
}

/// Canary's synchronous adapter receives a trait-object pair followed by the borrowed JSON bytes.
#[cfg(not(windows))]
unsafe extern "C-unwind" fn profile_adapter_detour(context: usize, bytes: usize, length: usize, a: usize, b: usize, c: usize) -> usize {
    // SAFETY: installed before any calls and the adapter uses this calling convention.
    let original: Call = unsafe { std::mem::transmute(PROFILE_ORIGINAL.load(Ordering::Acquire)) };
    let expected = PROFILE_ADAPTER_VTABLE.load(Ordering::Relaxed);
    if context == 0 || !crate::readable(context, 2 * std::mem::size_of::<usize>()) {
        // SAFETY: all arguments are forwarded exactly as Discord provided them.
        return guard::discord(|| unsafe { original(context, bytes, length, a, b, c) });
    }
    // SAFETY: the trait-object pair was checked readable, and the adapter itself reads the same field.
    let vtable = unsafe { std::ptr::read_unaligned((context + std::mem::size_of::<usize>()) as *const usize) };
    if vtable != expected {
        // SAFETY: all arguments are forwarded exactly as Discord provided them.
        return guard::discord(|| unsafe { original(context, bytes, length, a, b, c) });
    }
    let _scope = guard::enter(Feature::Profiles);
    let replacement = std::panic::catch_unwind(|| {
        if bytes == 0 || length == 0 || length > MOST || !crate::readable(bytes, length) {
            return None;
        }
        // SAFETY: Discord holds these bytes for this synchronous adapter call.
        rewrite_profile(unsafe { std::slice::from_raw_parts(bytes as *const u8, length) })
    })
    .ok()
    .flatten();
    match replacement {
        Some(body) => {
            // SAFETY: the adapter borrows this buffer synchronously and it stays alive until the call returns.
            guard::discord(|| unsafe { original(context, body.as_ptr() as usize, body.len(), a, b, c) })
        }
        None => {
            // SAFETY: all arguments are forwarded exactly as Discord provided them.
            guard::discord(|| unsafe { original(context, bytes, length, a, b, c) })
        }
    }
}

/// Phoenix 2.0 Canary on Windows passes the body first, then the output buffer and the response's parser vtable.
#[cfg(windows)]
unsafe extern "C-unwind" fn profile_adapter_detour(bytes: usize, length: usize, out: usize, vtable: usize, a: usize, b: usize) -> usize {
    // SAFETY: installed before any calls and the adapter uses this calling convention.
    let original: Call = unsafe { std::mem::transmute(PROFILE_ORIGINAL.load(Ordering::Acquire)) };
    let expected = PROFILE_ADAPTER_VTABLE.load(Ordering::Relaxed);
    if vtable != expected || bytes == 0 || length == 0 || length > MOST || !crate::readable(bytes, length) {
        // SAFETY: all arguments are forwarded exactly as Discord provided them.
        return guard::discord(|| unsafe { original(bytes, length, out, vtable, a, b) });
    }
    let _scope = guard::enter(Feature::Profiles);
    let replacement = std::panic::catch_unwind(|| {
        // SAFETY: Discord holds these bytes for this synchronous adapter call.
        rewrite_profile(unsafe { std::slice::from_raw_parts(bytes as *const u8, length) })
    })
    .ok()
    .flatten();
    match replacement {
        Some(body) => {
            // SAFETY: the adapter borrows this buffer synchronously and it stays alive until the call returns.
            guard::discord(|| unsafe { original(body.as_ptr() as usize, body.len(), out, vtable, a, b) })
        }
        None => {
            // SAFETY: all arguments are forwarded exactly as Discord provided them.
            guard::discord(|| unsafe { original(bytes, length, out, vtable, a, b) })
        }
    }
}

/// Detour for the profile parser `(out, bytes, length)`. Plugins see the body through `http.onResponse`.
unsafe extern "C-unwind" fn profile_detour(out: usize, bytes: usize, length: usize, a: usize, b: usize, c: usize) -> usize {
    let _scope = guard::enter(Feature::Profiles);
    // SAFETY: PROFILE_ORIGINAL holds this hook's trampoline, see the statics.
    let original: Call = unsafe { std::mem::transmute(PROFILE_ORIGINAL.load(Ordering::Relaxed)) };
    let replacement = std::panic::catch_unwind(|| {
        // SAFETY: the bytes Discord passed for this call, viewed only once `readable` vouches for all of them.
        let body = unsafe {
            if bytes == 0 || length == 0 || length > MOST || !crate::readable(bytes, length) {
                return None;
            }
            std::slice::from_raw_parts(bytes as *const u8, length)
        };
        rewrite_profile(body)
    })
    .ok()
    .flatten();
    match replacement {
        Some(body) => {
            // SAFETY: our bytes in place of Discord's, alive for the call. Assumes the parsed profile owns its strings
            // rather than borrowing from the input, as Discord frees its own input after the call too.
            let result = unsafe { original(out, body.as_ptr() as usize, body.len(), a, b, c) };
            drop(body);
            result
        }
        // SAFETY: the original, with the arguments it came with.
        None => guard::discord(|| unsafe { original(out, bytes, length, a, b, c) }),
    }
}

/// The name the plugins want a file posted under, if any
fn rename_attachment(filename: &str, uploaded: Option<&str>) -> Option<String> {
    let payload = serde_json::json!({ "filename": filename, "uploaded_filename": uploaded });
    match crate::running::ask_event("@send:ATTACHMENT", payload.to_string(), WAIT)? {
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

/// Detour for an attachment's serializer `(attachment, serializer)`. The new name is lent for this call.
unsafe extern "C-unwind" fn attachment_detour(first: usize, second: usize, a: usize, b: usize, c: usize, d: usize) -> usize {
    let _scope = guard::enter(Feature::Messages);
    // SAFETY: ATTACHMENT_ORIGINAL holds this hook's trampoline, see the statics.
    let original: Call = unsafe { std::mem::transmute(ATTACHMENT_ORIGINAL.load(Ordering::Relaxed)) };
    let attachment = if ATTACHMENT_SELF_SECOND.load(Ordering::Relaxed) { second } else { first };
    let field = attachment + FILENAME_OFFSET.load(Ordering::Relaxed) as usize;
    let replacement = std::panic::catch_unwind(|| {
        // SAFETY: `filename` and, 24 bytes on as derive_attachment checked, `uploaded_filename`, both in the attachment
        // Discord holds on this thread for the call.
        let (filename, uploaded) = unsafe { (read_string(field)?, read_string(field + 24)) };
        rename_attachment(filename, uploaded)
    })
    .ok()
    .flatten();
    let Some(name) = replacement else {
        // SAFETY: the original, with the arguments it came with.
        return guard::discord(|| unsafe { original(first, second, a, b, c, d) });
    };
    // SAFETY: read_string just read this String, which `attachment` holds until the call returns.
    let _lent = unsafe { Lent::new(field, &name) };
    // SAFETY: the original, with the filename pointing at `name` until `_lent` drops.
    guard::discord(|| unsafe { original(first, second, a, b, c, d) })
}

/// Detour for the media loader's entry `(out, loader, request, flag)`. Swaps in a plugin's picture URL before the loader
/// looks it up or fetches it.
unsafe extern "C-unwind" fn media_detour(out: usize, loader: usize, request: usize, flag: usize, a: usize, b: usize) -> usize {
    let _scope = guard::enter(Feature::Pictures);
    // SAFETY: MEDIA_ORIGINAL holds this hook's trampoline, see the statics.
    let original: Call = unsafe { std::mem::transmute(MEDIA_ORIGINAL.load(Ordering::Relaxed)) };
    if crate::images::any() && request != 0 {
        let field = request + URL_OFFSET.load(Ordering::Relaxed) as usize;
        // SAFETY: the loader owns the request for this call, and rewrite_in_place checks the URL before touching it.
        _ = std::panic::catch_unwind(|| unsafe { crate::images::rewrite_in_place(field) });
    }
    // SAFETY: the original, with the arguments it came with.
    guard::discord(|| unsafe { original(out, loader, request, flag, a, b) })
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod profile_adapter_tests {
    use super::*;
    use endcord_sigscan::Layout;

    unsafe extern "C-unwind" fn test_adapter(context: usize, bytes: usize, length: usize, a: usize, b: usize, c: usize) -> usize {
        let _scope = guard::enter(Feature::Profiles);
        context ^ bytes ^ length ^ a ^ b ^ c
    }

    #[test]
    fn unrelated_adapter_calls_are_forwarded_unchanged() {
        let original: Call = test_adapter;
        let previous_original = PROFILE_ORIGINAL.swap(original as *const () as usize, Ordering::SeqCst);
        let previous_vtable = PROFILE_ADAPTER_VTABLE.swap(42, Ordering::SeqCst);
        let context = [7usize, 43];
        let address = context.as_ptr() as usize;
        // SAFETY: the pair is live and the stub accepts these unchanged arguments.
        let result = unsafe { profile_adapter_detour(address, 100, 8, 3, 5, 6) };
        PROFILE_ORIGINAL.store(previous_original, Ordering::SeqCst);
        PROFILE_ADAPTER_VTABLE.store(previous_vtable, Ordering::SeqCst);
        assert_eq!(result, address ^ 100 ^ 8 ^ 3 ^ 5 ^ 6);
    }

    #[test]
    #[ignore = "requires the measured Canary executable"]
    fn changed_profile_visitor_disables_the_adapter() {
        let path = std::env::var_os("ENDCORD_PHOENIX_EXE").expect("set ENDCORD_PHOENIX_EXE");
        let mut bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes, Layout::File).unwrap();
        assert!(measured_profile_adapter(&image).is_some());
        let visitor_rva = match measured_profile_adapter(&image).unwrap().begin {
            0x1a2325ca => 0x1a025eb7,
            0x19f62812 => 0x1b799878,
            0x199aea52 => 0x1b1b7ee5,
            0x19d787c2 => 0x1b5aad18,
            _ => panic!("unknown profile adapter"),
        };
        let visitor = image.read(visitor_rva, 1).unwrap();
        let offset = visitor.as_ptr() as usize - bytes.as_ptr() as usize;
        drop(image);
        bytes[offset] ^= 1;
        let changed = Image::parse(&bytes, Layout::File).unwrap();
        assert!(measured_profile_adapter(&changed).is_none());
    }
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    fn decode(bytes: &[u8]) -> Vec<Instruction> {
        Decoder::with_ip(64, bytes, 0x1000, DecoderOptions::NONE).iter().collect()
    }

    #[test]
    fn the_struct_argument_follows_a_register_copy() {
        // mov rbx, rdi; mov r14, rsi
        let sysv = decode(&[0x48, 0x89, 0xFB, 0x49, 0x89, 0xF6]);
        assert_eq!(argument_slot(Format::Elf, &sysv, Register::RBX), Some(0));
        assert_eq!(argument_slot(Format::Elf, &sysv, Register::R14), Some(1));
        // mov rbx, rcx; mov rsi, rdx
        let win = decode(&[0x48, 0x89, 0xCB, 0x48, 0x89, 0xD6]);
        assert_eq!(argument_slot(Format::Pe, &win, Register::RBX), Some(0));
        assert_eq!(argument_slot(Format::Pe, &win, Register::RSI), Some(1));
    }
}

#[cfg(test)]
#[test]
fn a_command_returning_empty_text_does_not_send_its_name_or_stickers() {
    let held = held_command(Some(&[1, 2]));
    assert_eq!(held.content.as_deref(), Some(""));
    assert_eq!(held.stickers.as_deref(), Some(&[][..]));
    assert!(held_command(None).stickers.is_none());
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    #[repr(C)]
    struct EditState {
        channel: u64,
        message: u64,
        pointer: usize,
        length: usize,
    }

    #[test]
    fn edit_fields_read_the_state_layout_and_reject_zero_ids() {
        let text = "edit me";
        let state = EditState { channel: 123456789012345678, message: 987654321098765432, pointer: text.as_ptr() as usize, length: text.len() };
        let source = (&state.pointer as *const usize) as usize;
        // SAFETY: state and text outlive the call and follow the layout edit_fields reads.
        let (content, channel, message) = unsafe { edit_fields(source) }.expect("valid state");
        assert_eq!((content, channel, message), (text, 123456789012345678, 987654321098765432));
        let zero = EditState { channel: 0, ..state };
        let source = (&zero.pointer as *const usize) as usize;
        // SAFETY: zero and text outlive the call and have the same layout.
        assert!(unsafe { edit_fields(source) }.is_none(), "a zero channel id is refused");
    }

    #[test]
    fn snowflakes_are_positive_and_at_most_twenty_digits() {
        assert!(snowflake(1));
        assert!(snowflake(9_999_999_999_999_999_999));
        assert!(!snowflake(0));
        assert!(!snowflake(10_000_000_000_000_000_000));
    }
}
