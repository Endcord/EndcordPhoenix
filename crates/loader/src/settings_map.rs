//! Where the settings sidebar's pieces are in a Discord build, found by the shape of the code rather than fixed
//! addresses, so a new Phoenix build is mapped again instead of refused.
//!
//! Three functions are found by the manifest (`manifests/phoenix-settings.json`): the sidebar host, the section label
//! lookup and the section view. Everything else is derived from them, each step checked so a build that changed shape
//! gives an error naming the step rather than a wrong address:
//!
//! - **group table**: the sidebar walks a table of section groups with `cmp reg, N*0x40` as its loop bound; the first
//!   `lea reg, [rip+table]` after that compare loads the table, and every `lea` of the same table in the sidebar is a
//!   site to repoint. Each of the N entries must hold an id run (pointer into the image, length 1..=32).
//! - **icon flags**: a `lea rcx, [rip+flags]` the sidebar follows with a word load `[rcx+rax*2]`.
//! - **per-id filter**: the one small function that tail-jumps to the function right after the label lookup (the
//!   section key lookup) after reading the id byte from its second argument.
//! - **load path and section offset**: small functions that store a byte to `[rcx+offset]` and then call one function
//!   are the page switches; that function is the load path, and `offset` is where the selected section lives. Two
//!   switches must agree, and the section view must read the same offset.
//!
//! This module only reads; `settings.rs` patches and hooks with what it returns.

use endcord_sigscan::{Function, Image, Manifest, Outcome, StrRef, XrefIndex};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

pub const MANIFEST: &str = include_str!("../../../manifests/phoenix-settings.json");

/// Bump when the derivation changes, so a cached map from an older loader is redone
pub const MAP_VERSION: u32 = 2;

/// Every address the sidebar section needs, as RVAs
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsMap {
    pub version: u32,
    pub sidebar: (u32, u32),
    pub sections: (u32, u32),
    pub section_view: (u32, u32),
    pub filter: (u32, u32),
    pub section_load: (u32, u32),
    /// The `cmp reg, imm32` that bounds the group walk, and where its immediate sits
    pub loop_bound: u32,
    pub loop_bound_imm: u32,
    pub groups: u32,
    pub group_stride: u32,
    pub group_table: u32,
    /// Each `lea reg, [rip+table]` as (rva, length)
    pub table_leas: Vec<(u32, u32)>,
    pub flag_table: u32,
    pub flag_lea: (u32, u32),
    /// Where the selected section byte sits in the settings state
    pub section_offset: u32,
    /// The largest section id any group lists, so ours can sit above it
    pub max_section_id: u8,
    /// For the in-Discord page only (absent: that page stays off). The sidebar's `call` that maps the selected section
    /// before rows compare against it, and the function it calls.
    #[serde(default)]
    pub selected_call: Option<(u32, u32)>,
    /// The content header builder that titles the page from the selected section
    #[serde(default)]
    pub title: Option<(u32, u32)>,
}

pub const GROUP_STRIDE: u32 = 0x40;

fn decode(image: &Image<'_>, function: (u32, u32)) -> Result<Vec<Instruction>, String> {
    let (begin, end) = function;
    let bytes = image.read(begin, (end - begin) as usize).ok_or_else(|| format!("{begin:#x} isn't readable"))?;
    let mut decoder = Decoder::with_ip(64, bytes, begin as u64, DecoderOptions::NONE);
    let mut out = Vec::new();
    while decoder.can_decode() {
        out.push(decoder.decode());
    }
    Ok(out)
}

fn bounds(function: Function) -> (u32, u32) {
    (function.begin, function.end)
}

/// The rip-relative target of a `lea reg, [rip+x]`, when that is what `instruction` is
fn lea_target(instruction: &Instruction) -> Option<u32> {
    (instruction.mnemonic() == Mnemonic::Lea && instruction.memory_base() == Register::RIP).then(|| instruction.memory_displacement64() as u32)
}

/// Resolves the three manifest functions
fn manifest_functions(image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<[(u32, u32); 3], String> {
    let manifest = Manifest::parse(MANIFEST).map_err(|error| format!("settings manifest: {error}"))?;
    let resolved = manifest.resolve(image, index, table);
    let get = |name: &str| -> Result<(u32, u32), String> {
        let entry = resolved.iter().find(|entry| entry.name == name).ok_or_else(|| format!("{name} isn't in the settings manifest"))?;
        match &entry.outcome {
            Outcome::Found(function) => Ok(bounds(*function)),
            other => Err(format!("{name} didn't resolve: {other:?}")),
        }
    };
    Ok([get("settings.sidebar")?, get("settings.sections")?, get("settings.section_view")?])
}

/// Maps the settings sidebar in `image`. `index` and `table` are the image's xref index and `&str` table.
pub fn derive(image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<SettingsMap, String> {
    let [sidebar, sections, section_view] = manifest_functions(image, index, table)?;
    let code = decode(image, sidebar)?;

    // The group walk: `cmp reg64, imm32` with a multiple of the stride, then the table load.
    let bounds_found: Vec<usize> = code
        .iter()
        .enumerate()
        .filter(|(_, instruction)| {
            instruction.mnemonic() == Mnemonic::Cmp
                && instruction.op0_kind() == OpKind::Register
                && instruction.op0_register().is_gpr64()
                && matches!(instruction.op1_kind(), OpKind::Immediate32to64 | OpKind::Immediate32)
                && {
                    let value = instruction.immediate32();
                    value % GROUP_STRIDE == 0 && (3..=16).contains(&(value / GROUP_STRIDE))
                }
        })
        .map(|(at, _)| at)
        .filter(|&at| code[at + 1..code.len().min(at + 8)].iter().any(|next| lea_target(next).is_some()))
        .collect();
    let [bound_at] = bounds_found[..] else {
        return Err(format!("the sidebar's group walk bound: {} candidates, want 1", bounds_found.len()));
    };
    let bound = &code[bound_at];
    let groups = bound.immediate32() / GROUP_STRIDE;
    // The imm32 is the instruction's last four bytes
    let loop_bound = bound.ip() as u32;
    let loop_bound_imm = loop_bound + bound.len() as u32 - 4;
    let group_table = code[bound_at + 1..].iter().find_map(lea_target).ok_or("no table load after the group walk bound")?;
    let table_leas: Vec<(u32, u32)> = code
        .iter()
        .filter(|instruction| lea_target(instruction) == Some(group_table))
        .map(|instruction| (instruction.ip() as u32, instruction.len() as u32))
        .collect();
    if table_leas.is_empty() || table_leas.len() > 4 {
        return Err(format!("the group table is loaded {} times in the sidebar, want 1..=4", table_leas.len()));
    }
    let image_base = image.image_base;
    let mut max_section_id = 0u8;
    for group in 0..groups {
        let entry = group_table + group * GROUP_STRIDE;
        let bytes = image.read(entry, GROUP_STRIDE as usize).ok_or_else(|| format!("group {group} at {entry:#x} isn't readable"))?;
        let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]));
        let (run, length) = (word(0x30), word(0x38));
        if !(1..=32).contains(&length) || run < image_base {
            return Err(format!("group {group} doesn't hold an id run (pointer {run:#x}, length {length})"));
        }
        let ids = image.read((run - image_base) as u32, length as usize).ok_or_else(|| format!("group {group}'s id run isn't in the image"))?;
        max_section_id = max_section_id.max(ids.iter().copied().max().unwrap_or(0));
    }

    // The icon flags: `lea rcx, [rip+flags]` then a word load from `[rcx+reg*2]`.
    let flag_sites: Vec<(u32, u32, u32)> = code
        .windows(2)
        .filter_map(|pair| {
            let target = lea_target(&pair[0])?;
            let load = &pair[1];
            (load.op_count() == 2
                && load.op1_kind() == OpKind::Memory
                && load.memory_base() == pair[0].op0_register()
                && load.memory_index_scale() == 2
                && load.op0_register().size() == 2)
                .then(|| (pair[0].ip() as u32, pair[0].len() as u32, target))
        })
        .collect();
    let [(flag_rva, flag_len, flag_table)] = flag_sites[..] else {
        return Err(format!("the sidebar's icon-flag table: {} candidates, want 1", flag_sites.len()));
    };

    // The per-id filter: a small function that tail-jumps to the function right after the label lookup.
    let key_lookup = sections.1;
    let filter = find_tail_jumper(image, key_lookup)?;

    // The page switches and the load path.
    let (section_load, section_offset) = find_load_path(image, index, table)?;
    let view = decode(image, section_view)?;
    let view_reads = view.iter().any(|instruction| {
        instruction.op_count() == 2
            && (0..2).any(|operand| instruction.op_kind(operand) == OpKind::Memory)
            && instruction.memory_displacement64() == section_offset as u64
            && instruction.memory_size().size() == 1
    });
    if !view_reads {
        return Err(format!("the section view doesn't read the section byte at +{section_offset:#x}"));
    }

    let selected_call = find_selected_call(image, &code, section_offset);
    let title = find_title(image, index, table, sidebar, sections, section_offset);

    Ok(SettingsMap {
        version: MAP_VERSION,
        sidebar,
        sections,
        section_view,
        filter,
        section_load,
        loop_bound,
        loop_bound_imm,
        groups,
        group_stride: GROUP_STRIDE,
        group_table,
        table_leas,
        flag_table,
        flag_lea: (flag_rva, flag_len),
        section_offset,
        max_section_id,
        selected_call,
        title,
    })
}

/// Whether `instruction` reads the byte at `[reg+offset]`
fn reads_section_byte(instruction: &Instruction, offset: u32) -> bool {
    instruction.op_count() == 2
        && instruction.op1_kind() == OpKind::Memory
        && instruction.memory_displacement64() == offset as u64
        && instruction.memory_index() == Register::None
        && instruction.memory_size().size() == 1
}

/// The sidebar's `mov cl, [reg+offset]; …; call map` where `map` is a tiny function: the call that turns the selected
/// section into the one rows compare against. As (call rva, map rva); None unless there is exactly one.
fn find_selected_call(image: &Image<'_>, code: &[Instruction], offset: u32) -> Option<(u32, u32)> {
    let mut found = Vec::new();
    for (at, instruction) in code.iter().enumerate() {
        if !(reads_section_byte(instruction, offset) && instruction.op0_register() == Register::CL) {
            continue;
        }
        let Some(call) = code[at + 1..code.len().min(at + 4)].iter().find(|next| next.mnemonic() == Mnemonic::Call) else { continue };
        let target = call.near_branch_target() as u32;
        let tiny = image.function_containing(target).is_some_and(|function| function.begin == target && function.end - function.begin < 0x40);
        if tiny && call.len() == 5 {
            found.push((call.ip() as u32, target));
        }
    }
    match found[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// The other `sidebar.rs` function that reads the selected section and asks the label lookup: the content header.
fn find_title(image: &Image<'_>, index: &XrefIndex, table: &[StrRef], sidebar: (u32, u32), sections: (u32, u32), offset: u32) -> Option<(u32, u32)> {
    let found: Vec<(u32, u32)> = index
        .functions_in_file(image, table, r"user\host\sidebar.rs")
        .into_iter()
        .map(bounds)
        .filter(|&function| function != sidebar)
        .filter(|&function| {
            decode(image, function).is_ok_and(|code| {
                code.iter().any(|instruction| reads_section_byte(instruction, offset))
                    && code.iter().any(|instruction| instruction.mnemonic() == Mnemonic::Call && instruction.near_branch_target() == sections.0 as u64)
            })
        })
        .collect();
    match found[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// The one function of under 0x100 bytes whose body ends in `jmp target` and reads a byte through its second
/// argument (`rdx`) first
fn find_tail_jumper(image: &Image<'_>, target: u32) -> Result<(u32, u32), String> {
    let mut found = Vec::new();
    for section in image.sections.iter().filter(|section| section.is_code()) {
        let data = section.data;
        let mut at = 0usize;
        while at + 5 <= data.len() {
            if data[at] == 0xE9 {
                let rel = i32::from_le_bytes([data[at + 1], data[at + 2], data[at + 3], data[at + 4]]);
                let next = section.rva as i64 + at as i64 + 5;
                if next + rel as i64 == target as i64
                    && let Some(function) = image.function_containing(section.rva + at as u32)
                    && function.end - function.begin < 0x100
                    && !found.iter().any(|(begin, _)| *begin == function.begin)
                {
                    let reads_id = decode(image, bounds(function))
                        .map(|code| {
                            code.iter().any(|instruction| {
                                instruction.mnemonic() == Mnemonic::Mov
                                    && instruction.op1_kind() == OpKind::Memory
                                    && instruction.memory_base() == Register::RDX
                                    && instruction.memory_displacement64() == 0
                                    && instruction.memory_size().size() == 1
                            })
                        })
                        .unwrap_or(false);
                    if reads_id {
                        found.push(bounds(function));
                    }
                }
            }
            at += 1;
        }
    }
    match found[..] {
        [one] => Ok(one),
        _ => Err(format!("the per-id filter: {} candidates, want 1", found.len())),
    }
}

/// The load path is the function the page switches call right after storing the new section byte. A switch is a
/// function of under 0x100 bytes that does `mov [rcx+offset], dl` and later calls a function from `host\load.rs`.
fn find_load_path(image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<((u32, u32), u32), String> {
    let loads = index.functions_in_file(image, table, "user\\host\\load.rs");
    if loads.is_empty() {
        return Err("no function names user\\host\\load.rs".into());
    }
    let mut best: Option<((u32, u32), u32, usize)> = None;
    for load in loads {
        let mut offsets: Vec<u32> = Vec::new();
        for caller in index.callers_of(image, load.begin) {
            if caller.end - caller.begin >= 0x100 {
                continue;
            }
            let Ok(code) = decode(image, bounds(caller)) else { continue };
            let store = code.iter().position(|instruction| {
                instruction.code() == Code::Mov_rm8_r8
                    && instruction.op0_kind() == OpKind::Memory
                    && instruction.memory_base() == Register::RCX
                    && instruction.memory_index() == Register::None
                    && instruction.op1_register() == Register::DL
                    && instruction.memory_displacement64() > 0x40
            });
            let Some(store) = store else { continue };
            let calls_load =
                code[store..].iter().any(|instruction| instruction.mnemonic() == Mnemonic::Call && instruction.near_branch_target() == load.begin as u64);
            if calls_load {
                offsets.push(code[store].memory_displacement64() as u32);
            }
        }
        offsets.sort_unstable();
        offsets.dedup();
        let switches = index.callers_of(image, load.begin).len();
        if let [offset] = offsets[..]
            && best.is_none_or(|(_, _, seen)| switches > seen)
        {
            best = Some((bounds(load), offset, switches));
        }
    }
    let (load, offset, _) = best.ok_or("no page switch stores a section byte and calls a load.rs function")?;
    // The load path itself reads the byte through its first argument.
    let code = decode(image, load)?;
    if !code.iter().any(|instruction| {
        instruction.memory_displacement64() == offset as u64 && instruction.memory_size().size() == 1 && instruction.op1_kind() == OpKind::Memory
    }) {
        return Err(format!("the load path at {:#x} doesn't read +{offset:#x}", load.0));
    }
    Ok((load, offset))
}
