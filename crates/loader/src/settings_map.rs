//! Maps the settings sidebar in a Discord build by code shape, so a new Phoenix build is remapped instead of refused.
//! The manifest (`manifests/phoenix-settings.json`) finds the sidebar host, section label lookup and section view. The
//! rest is derived from those, each step failing with its own error. Read-only, `settings.rs` does the patching.

use endcord_sigscan::{Format, Function, Image, Manifest, Outcome, StrRef, XrefIndex};
use iced_x86::{Code, Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

pub const MANIFEST: &str = include_str!("../../../manifests/phoenix-settings.json");

/// Bump when the derivation changes, so a cached map from an older loader is redone
pub const MAP_VERSION: u32 = 4;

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
    /// Additional loop-bound immediates in the same walk (e.g. a `(groups + 1) * stride` check on an empty-group path),
    /// as `(imm_rva, base_groups)` so patching raises each by `+1` group
    #[serde(default)]
    pub extra_loop_bounds: Vec<(u32, u32)>,
    pub groups: u32,
    pub group_stride: u32,
    pub group_table: u32,
    /// Each `lea reg, [rip+table]` as (rva, length)
    pub table_leas: Vec<(u32, u32)>,
    pub flag_table: u32,
    pub flag_lea: (u32, u32),
    /// Where the selected section byte sits in the settings state
    pub section_offset: u32,
    /// True when `section_view` receives `state` indirectly at `*(arg3)` instead of directly in `arg2`
    #[serde(default)]
    pub section_view_indirect: bool,
    /// The largest section id any group lists, so ours can sit above it
    pub max_section_id: u8,
    /// In-Discord page only, which stays off without it. The sidebar's `call` that maps the selected section before rows
    /// compare against it, and its target.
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

type Span = (u32, u32);

/// Resolves the three manifest functions (`settings.section_view` may have a small helper in the same file on Linux,
/// disambiguated later against `section_offset`)
fn manifest_functions(image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<(Span, Span, Vec<Span>), String> {
    let manifest = Manifest::parse(MANIFEST).map_err(|error| format!("settings manifest: {error}"))?;
    let resolved = manifest.resolve(image, index, table);
    let get = |name: &str| -> Result<(u32, u32), String> {
        let entry = resolved.iter().find(|entry| entry.name == name).ok_or_else(|| format!("{name} isn't in the settings manifest"))?;
        match &entry.outcome {
            Outcome::Found(function) => Ok(bounds(*function)),
            other => Err(format!("{name} didn't resolve: {other:?}")),
        }
    };
    let views = {
        let entry = resolved.iter().find(|entry| entry.name == "settings.section_view").ok_or("settings.section_view isn't in the settings manifest")?;
        match &entry.outcome {
            Outcome::Found(function) => vec![bounds(*function)],
            Outcome::Many(functions) => functions.iter().copied().map(bounds).collect(),
            other => return Err(format!("settings.section_view didn't resolve: {other:?}")),
        }
    };
    Ok((get("settings.sidebar")?, get("settings.sections")?, views))
}

/// Maps the settings sidebar in `image`. `index` and `table` are the image's xref index and `&str` table.
pub fn derive(image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<SettingsMap, String> {
    let (sidebar, sections, section_views) = manifest_functions(image, index, table)?;
    let code = decode(image, sidebar)?;

    // The group walk is bounded by `cmp reg64, N*stride`. The first rip-relative `lea` after it loads the group table,
    // and every `lea` of that table in the sidebar is a site to repoint.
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
        .filter(|&at| {
            code[at + 1..code.len().min(at + 8)].iter().any(|next| lea_target(next).is_some())
                || code[at.saturating_sub(12)..at].iter().any(|prev| lea_target(prev).is_some())
        })
        .collect();
    let image_base = image.image_base;
    let check_table = |group_table: u32, groups: u32| -> Option<u8> {
        let mut max_id = 0u8;
        for group in 0..groups {
            let entry = group_table + group * GROUP_STRIDE;
            let bytes = image.read(entry, GROUP_STRIDE as usize)?;
            let word = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap_or([0; 8]));
            let (run, length) = (image.pointer(entry + 0x30).unwrap_or(0), word(0x38));
            if !(1..=32).contains(&length) || run < image_base {
                return None;
            }
            let ids = image.read((run - image_base) as u32, length as usize)?;
            max_id = max_id.max(ids.iter().copied().max().unwrap_or(0));
        }
        Some(max_id)
    };
    let mut verified = Vec::new();
    let mut extra_loop_bounds = Vec::new();
    for &at in &bounds_found {
        let bound = &code[at];
        let groups = bound.immediate32() / GROUP_STRIDE;
        let table =
            code[at + 1..code.len().min(at + 8)].iter().find_map(lea_target).or_else(|| code[at.saturating_sub(12)..at].iter().rev().find_map(lea_target));
        if let Some(group_table) = table
            && let Some(max_section_id) = check_table(group_table, groups)
        {
            verified.push((at, groups, group_table, max_section_id));
        }
    }
    let [(bound_at, groups, group_table, max_section_id)] = verified[..] else {
        return Err(format!("the sidebar's group walk bound: {} verified candidates, want 1", verified.len()));
    };
    // Empty-group loop paths on Linux check `next_offset == (groups + 1) * stride` right after loading `group_table`
    for &at in &bounds_found {
        if at == bound_at {
            continue;
        }
        let other = &code[at];
        let other_groups = other.immediate32() / GROUP_STRIDE;
        let same_table = code[at.saturating_sub(12)..at].iter().any(|prev| lea_target(prev) == Some(group_table))
            || code[at + 1..code.len().min(at + 8)].iter().any(|next| lea_target(next) == Some(group_table));
        if same_table && other_groups == groups + 1 {
            extra_loop_bounds.push((other.ip() as u32 + other.len() as u32 - 4, other_groups));
        }
    }
    let bound = &code[bound_at];
    // The imm32 is the instruction's last four bytes
    let loop_bound = bound.ip() as u32;
    let loop_bound_imm = loop_bound + bound.len() as u32 - 4;
    let table_leas: Vec<(u32, u32)> = code
        .iter()
        .filter(|instruction| lea_target(instruction) == Some(group_table))
        .map(|instruction| (instruction.ip() as u32, instruction.len() as u32))
        .collect();
    if table_leas.is_empty() || table_leas.len() > 4 {
        return Err(format!("the group table is loaded {} times in the sidebar, want 1..=4", table_leas.len()));
    }

    // The icon flags: `lea rcx, [rip+flags]` then a 16-bit load from `[rcx+reg*2]`, either inline in the sidebar or in
    // a tiny helper function the sidebar calls directly.
    let find_flag_in = |insns: &[Instruction]| -> Vec<(u32, u32, u32)> {
        insns
            .windows(2)
            .filter_map(|pair| {
                let target = lea_target(&pair[0])?;
                let load = &pair[1];
                (load.op_count() == 2
                    && load.op1_kind() == OpKind::Memory
                    && load.memory_base() == pair[0].op0_register()
                    && load.memory_index_scale() == 2
                    && load.memory_size().size() == 2)
                    .then(|| (pair[0].ip() as u32, pair[0].len() as u32, target))
            })
            .collect()
    };
    let mut flag_sites = find_flag_in(&code);
    if flag_sites.is_empty() {
        let mut seen_helpers = Vec::new();
        for instruction in &code {
            if instruction.mnemonic() == Mnemonic::Call
                && instruction.op0_kind() == OpKind::NearBranch64
                && let target = instruction.near_branch_target() as u32
                && !seen_helpers.contains(&target)
                && let Some(helper) = image.function_containing(target)
                && helper.begin == target
                && helper.end - helper.begin <= 0x20
            {
                seen_helpers.push(target);
                if let Ok(helper_code) = decode(image, bounds(helper)) {
                    flag_sites.extend(find_flag_in(&helper_code));
                }
            }
        }
    }
    let [(flag_rva, flag_len, flag_table)] = flag_sites[..] else {
        return Err(format!("the sidebar's icon-flag table: {} candidates, want 1", flag_sites.len()));
    };

    // The per-id filter tail-jumps to the function right after the label lookup (the section key lookup).
    let key_lookup = sections.1;
    let filter = find_tail_jumper(image, key_lookup)?;

    // The section view must read the same byte the page switches store.
    let (section_load, section_offset) = find_load_path(image, index, table)?;
    let mut matching_views = Vec::new();
    for candidate in section_views {
        let view = decode(image, candidate)?;
        let reads = view.iter().any(|instruction| {
            instruction.op_count() == 2
                && (0..2).any(|operand| instruction.op_kind(operand) == OpKind::Memory)
                && instruction.memory_displacement64() == section_offset as u64
                && instruction.memory_size().size() == 1
        });
        if reads {
            matching_views.push((candidate, view));
        }
    }
    let [(section_view, view_code)] = matching_views.as_slice() else {
        return Err(format!("the section view reading +{section_offset:#x}: {} candidates, want 1", matching_views.len()));
    };
    let section_view = *section_view;
    let section_view_indirect = image.format() != Format::Pe && view_takes_indirect_state(view_code, section_offset);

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
        extra_loop_bounds,
        groups,
        group_stride: GROUP_STRIDE,
        group_table,
        table_leas,
        flag_table,
        flag_lea: (flag_rva, flag_len),
        section_offset,
        section_view_indirect,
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

/// Target RVA of a direct `call rel32` or a GOT-indirect `call [rip+disp32]`, when it lies inside the image
fn call_target(image: &Image<'_>, call: &Instruction) -> Option<u32> {
    if call.mnemonic() != Mnemonic::Call {
        return None;
    }
    if call.op0_kind() == OpKind::NearBranch64 {
        return u32::try_from(call.near_branch_target()).ok();
    }
    if call.is_ip_rel_memory_operand() {
        let got = u32::try_from(call.ip_rel_memory_address()).ok()?;
        let va = image.pointer(got)?;
        return u32::try_from(va.checked_sub(image.image_base)?).ok();
    }
    None
}

/// The sidebar's `mov cl, [reg+offset]; …; call map` (Win64) or `mov edi/dil, [reg+offset]; …; call map` (SysV),
/// where the tiny `map` turns the selected section into the one rows compare against.
fn find_selected_call(image: &Image<'_>, code: &[Instruction], offset: u32) -> Option<(u32, u32)> {
    let sysv = image.format() != Format::Pe;
    let mut found = Vec::new();
    for (at, instruction) in code.iter().enumerate() {
        let loads_arg = if sysv {
            instruction.op_count() == 2
                && instruction.op1_kind() == OpKind::Memory
                && instruction.memory_displacement64() == offset as u64
                && instruction.memory_index() == Register::None
                && matches!(instruction.memory_size().size(), 1 | 4)
                && matches!(instruction.op0_register(), Register::EDI | Register::DIL)
        } else {
            reads_section_byte(instruction, offset) && instruction.op0_register() == Register::CL
        };
        if !loads_arg {
            continue;
        }
        let Some(call) = code[at + 1..code.len().min(at + 4)].iter().find(|next| next.mnemonic() == Mnemonic::Call) else { continue };
        let Some(target) = call_target(image, call) else { continue };
        let tiny = image.function_containing(target).is_some_and(|function| function.begin == target && function.end - function.begin < 0x40);
        if tiny && matches!(call.len(), 5 | 6) {
            found.push((call.ip() as u32, target));
        }
    }
    match found[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// The content header: the other `sidebar.rs` function that reads the selected section and calls the label lookup
fn find_title(image: &Image<'_>, index: &XrefIndex, table: &[StrRef], sidebar: (u32, u32), sections: (u32, u32), offset: u32) -> Option<(u32, u32)> {
    let found: Vec<(u32, u32)> = index
        .functions_in_file(image, table, r"user\host\sidebar.rs")
        .into_iter()
        .map(bounds)
        .filter(|&function| function != sidebar)
        .filter(|&function| {
            decode(image, function).is_ok_and(|code| {
                code.iter().any(|instruction| reads_section_byte(instruction, offset))
                    && code.iter().any(|instruction| call_target(image, instruction) == Some(sections.0))
            })
        })
        .collect();
    match found[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// Whether `section_view` saves SysV arg3 (`rdx`) and dereferences `[saved]` to reach the state holding `+offset`
fn view_takes_indirect_state(code: &[Instruction], offset: u32) -> bool {
    let saved_rdx = code.iter().take(24).find_map(|instruction| {
        (instruction.mnemonic() == Mnemonic::Mov
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Register
            && instruction.op1_register() == Register::RDX)
            .then(|| instruction.op0_register())
    });
    let Some(wrapper_reg) = saved_rdx else { return false };
    let state_reg = code.iter().take(80).find_map(|instruction| {
        (instruction.mnemonic() == Mnemonic::Mov
            && instruction.op0_kind() == OpKind::Register
            && instruction.op1_kind() == OpKind::Memory
            && instruction.memory_base() == wrapper_reg
            && instruction.memory_index() == Register::None
            && instruction.memory_displacement64() == 0)
            .then(|| instruction.op0_register())
    });
    let Some(state_reg) = state_reg else { return false };
    code.iter().any(|instruction| {
        instruction.op_count() == 2
            && (0..2).any(|operand| instruction.op_kind(operand) == OpKind::Memory)
            && instruction.memory_base() == state_reg
            && instruction.memory_displacement64() == offset as u64
            && instruction.memory_size().size() == 1
    })
}

/// The one function of under 0x100 bytes whose body ends in `jmp target` (direct or GOT-indirect) and reads a byte
/// through its second argument (`rdx` on Win64, `rsi` on SysV) first
fn find_tail_jumper(image: &Image<'_>, target: u32) -> Result<(u32, u32), String> {
    let arg2 = if image.format() != Format::Pe { Register::RSI } else { Register::RDX };
    let target_va = image.image_base + u64::from(target);
    let mut found = Vec::new();
    for section in image.sections.iter().filter(|section| section.is_code()) {
        let data = section.data;
        let mut at = 0usize;
        while at + 5 <= data.len() {
            let direct = data[at] == 0xE9 && {
                let rel = i32::from_le_bytes([data[at + 1], data[at + 2], data[at + 3], data[at + 4]]);
                let next = section.rva as i64 + at as i64 + 5;
                next + rel as i64 == target as i64
            };
            let indirect = at + 6 <= data.len() && data[at] == 0xFF && data[at + 1] == 0x25 && {
                let disp = i32::from_le_bytes([data[at + 2], data[at + 3], data[at + 4], data[at + 5]]);
                let next = section.rva as i64 + at as i64 + 6;
                u32::try_from(next + disp as i64).ok().and_then(|got| image.pointer(got)) == Some(target_va)
            };
            if (direct || indirect)
                && let Some(function) = image.function_containing(section.rva + at as u32)
                && function.end - function.begin < 0x100
                && !found.iter().any(|(begin, _)| *begin == function.begin)
            {
                let reads_id = decode(image, bounds(function))
                    .map(|code| {
                        code.iter().any(|instruction| {
                            matches!(instruction.mnemonic(), Mnemonic::Mov | Mnemonic::Movzx)
                                && instruction.op1_kind() == OpKind::Memory
                                && instruction.memory_base() == arg2
                                && instruction.memory_displacement64() == 0
                                && instruction.memory_size().size() == 1
                        })
                    })
                    .unwrap_or(false);
                if reads_id {
                    found.push(bounds(function));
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

/// Finds the offset where `code` stores the section byte (`val_reg`, or a callee-saved copy of it) into `self_reg`
/// (or a callee-saved copy of it), returning `(instruction_index, offset)`.
fn section_store(code: &[Instruction], self_reg: Register, val_reg32: Register, val_reg8: Register) -> Option<(usize, u32)> {
    let mut self_regs = vec![self_reg];
    let mut val_regs = vec![val_reg8];
    for inst in code.iter().take(12) {
        if inst.mnemonic() == Mnemonic::Mov && inst.op_count() == 2 && inst.op0_kind() == OpKind::Register && inst.op1_kind() == OpKind::Register {
            if inst.op1_register() == self_reg {
                self_regs.push(inst.op0_register());
            }
            if (inst.op1_register() == val_reg32 || inst.op1_register() == val_reg8)
                && let Some(low8) = low_byte_reg(inst.op0_register())
            {
                val_regs.push(low8);
            }
        }
    }
    if let Some(found) = code.iter().enumerate().find_map(|(at, instruction)| {
        (instruction.code() == Code::Mov_rm8_r8
            && instruction.op0_kind() == OpKind::Memory
            && self_regs.contains(&instruction.memory_base())
            && instruction.memory_index() == Register::None
            && val_regs.contains(&instruction.op1_register())
            && instruction.memory_displacement64() > 0x40)
            .then(|| (at, instruction.memory_displacement64() as u32))
    }) {
        return Some(found);
    }
    // Phoenix 2.0.101716+: the helper converts the section byte via a call returning `(rax, dl)` and stores `dl`/`al`.
    for (at, inst) in code.iter().enumerate() {
        if inst.mnemonic() == Mnemonic::Movzx
            && inst.op1_kind() == OpKind::Register
            && val_regs.contains(&inst.op1_register())
            && code.get(at + 1).is_some_and(|next| next.mnemonic() == Mnemonic::Call)
        {
            for (k, store) in code[at + 2..code.len().min(at + 6)].iter().enumerate() {
                if store.code() == Code::Mov_rm8_r8
                    && store.op0_kind() == OpKind::Memory
                    && self_regs.contains(&store.memory_base())
                    && store.memory_index() == Register::None
                    && matches!(store.op1_register(), Register::AL | Register::DL)
                    && store.memory_displacement64() > 0x40
                {
                    return Some((at + 2 + k, store.memory_displacement64() as u32));
                }
            }
        }
    }
    None
}

fn low_byte_reg(reg: Register) -> Option<Register> {
    Some(match reg {
        Register::EAX | Register::RAX | Register::AL => Register::AL,
        Register::EBX | Register::RBX | Register::BL => Register::BL,
        Register::ECX | Register::RCX | Register::CL => Register::CL,
        Register::EDX | Register::RDX | Register::DL => Register::DL,
        Register::ESI | Register::RSI | Register::SIL => Register::SIL,
        Register::EDI | Register::RDI | Register::DIL => Register::DIL,
        Register::EBP | Register::RBP | Register::BPL => Register::BPL,
        Register::R12D | Register::R12 | Register::R12L => Register::R12L,
        Register::R13D | Register::R13 | Register::R13L => Register::R13L,
        Register::R14D | Register::R14 | Register::R14L => Register::R14L,
        Register::R15D | Register::R15 | Register::R15L => Register::R15L,
        _ => return None,
    })
}

/// The load path is what the page switches call right after storing the new section byte. A switch is under 0x100
/// bytes, stores the byte (`mov [rcx+offset], dl` on Win64; `mov [rdi+offset], sil` on SysV, or calls a helper that
/// does) and calls a `host\load.rs` function. All switches must agree on `offset`.
fn find_load_path(image: &Image<'_>, index: &XrefIndex, table: &[StrRef]) -> Result<((u32, u32), u32), String> {
    let loads = index.functions_in_file(image, table, "user\\host\\load.rs");
    if loads.is_empty() {
        return Err("no function names user\\host\\load.rs".into());
    }
    let (self_reg, val_reg32, val_reg8) =
        if image.format() != Format::Pe { (Register::RDI, Register::ESI, Register::SIL) } else { (Register::RCX, Register::EDX, Register::DL) };
    let mut best: Option<((u32, u32), u32, usize)> = None;
    for load in loads {
        let mut offsets: Vec<u32> = Vec::new();
        for caller in index.callers_of(image, load.begin) {
            if caller.end - caller.begin >= 0x100 {
                continue;
            }
            let Ok(code) = decode(image, bounds(caller)) else { continue };
            let Some(load_at) = code.iter().position(|instruction| call_target(image, instruction) == Some(load.begin)) else {
                continue;
            };
            if let Some((_, offset)) = section_store(&code[..load_at], self_reg, val_reg32, val_reg8) {
                offsets.push(offset);
                continue;
            }
            for inst in &code[..load_at] {
                if let Some(helper) = call_target(image, inst)
                    && let Some(func) = image.function_containing(helper)
                    && func.begin == helper
                    && !func.guessed
                    && func.end - func.begin < 0x800
                    && let Ok(helper_code) = decode(image, bounds(func))
                    && let Some((_, offset)) = section_store(&helper_code, self_reg, val_reg32, val_reg8)
                {
                    offsets.push(offset);
                }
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
