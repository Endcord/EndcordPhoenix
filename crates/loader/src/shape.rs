//! Code compared across Discord builds. A function's bytes are kept except where the linker writes an address (call and
//! jump targets, rip-relative operands), so the same code at a new address still matches, while any change to its
//! instructions, immediates or field offsets doesn't.

use endcord_sigscan::{Function, Image};
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind};

/// A function's bytes, `None` where an address goes
pub type Masked = Vec<Option<u8>>;

/// `code` decoded at `rva` and masked. None when it isn't all instructions.
pub fn mask(code: &[u8], rva: u32) -> Option<Masked> {
    let mut decoder = Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE);
    let mut out: Masked = code.iter().copied().map(Some).collect();
    let mut instruction = Instruction::default();
    while decoder.can_decode() {
        let start = decoder.position();
        decoder.decode_out(&mut instruction);
        if instruction.is_invalid() {
            return None;
        }
        let offsets = decoder.get_constant_offsets(&instruction);
        let mut blank = |at: usize, size: usize| out[start + at..start + at + size].fill(None);
        if instruction.is_ip_rel_memory_operand() && offsets.has_displacement() {
            blank(offsets.displacement_offset(), offsets.displacement_size());
        }
        let near = (0..instruction.op_count()).any(|operand| matches!(instruction.op_kind(operand), OpKind::NearBranch64 | OpKind::NearBranch32));
        if near && offsets.has_immediate() && offsets.immediate_size() == 4 {
            blank(offsets.immediate_offset(), 4);
        }
    }
    Some(out)
}

/// FNV-1a over a masked body, a blank hashing differently from any byte
pub fn hash(masked: &[Option<u8>]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in masked {
        let word = byte.map_or(0x100u16, u16::from);
        for part in word.to_le_bytes() {
            hash = (hash ^ u64::from(part)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// The masked body of `function`, its first chunk as the exception table bounds it
pub fn body(image: &Image<'_>, function: Function) -> Option<Masked> {
    let code = image.read(function.begin, (function.end - function.begin) as usize)?;
    mask(code, function.begin)
}

/// A function's bounds: the exception table's when it starts there, else (a leaf it doesn't list) up to its first jump
/// or return
pub fn extent(image: &Image<'_>, rva: u32) -> Option<Function> {
    if let Some(function) = image.function_containing(rva).filter(|function| !function.guessed) {
        return (function.begin == rva).then_some(function);
    }
    let code = image.read(rva, 64)?;
    let mut decoder = Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE);
    for instruction in &mut decoder {
        if instruction.is_invalid() {
            return None;
        }
        if matches!(instruction.flow_control(), FlowControl::UnconditionalBranch | FlowControl::Return | FlowControl::IndirectBranch) {
            return Some(Function { begin: rva, end: instruction.next_ip() as u32, guessed: true });
        }
    }
    None
}

/// Whether two functions do the same thing: the same masked code, calling and jumping to the same functions or to
/// ones that are themselves equivalent, `depth` calls down, and reading the same data or data with the same bytes.
/// How a generic gets compiled once per crate.
pub fn equivalent(image: &Image<'_>, a: u32, b: u32, depth: u32) -> bool {
    if a == b {
        return true;
    }
    let (Some(fa), Some(fb)) = (extent(image, a), extent(image, b)) else { return false };
    let len = (fa.end - fa.begin) as usize;
    if len != (fb.end - fb.begin) as usize {
        return false;
    }
    let (Some(ca), Some(cb)) = (image.read(a, len), image.read(b, len)) else { return false };
    if mask(ca, a) != mask(cb, b) {
        return false;
    }
    let (ta, tb) = (targets(image, ca, a), targets(image, cb, b));
    ta.len() == tb.len()
        && ta.iter().zip(&tb).all(|(&(code_a, x), &(_, y))| {
            x == y
                || if code_a {
                    depth > 0 && equivalent(image, x, y, depth - 1)
                } else {
                    matches!((image.read(x, 32), image.read(y, 32)), (Some(p), Some(q)) if p == q)
                }
        })
}

/// The masked body's hash folded with the hashes of every function it calls or jumps to, for telling apart copies of
/// one generic that differ only in what they call
pub fn deep_hash(image: &Image<'_>, rva: u32, len: usize) -> Option<u64> {
    let code = image.read(rva, len)?;
    let mut hash = self::hash(&mask(code, rva)?);
    for (branch, target) in targets(image, code, rva) {
        if !branch {
            continue;
        }
        let callee = extent(image, target)?;
        let callee = hash_of(image, callee)?;
        hash = (hash ^ callee).wrapping_mul(0x0100_0000_01b3);
    }
    Some(hash)
}

fn hash_of(image: &Image<'_>, function: Function) -> Option<u64> {
    body(image, function).map(|masked| hash(&masked))
}

/// Find measured bodies after a relink. Keep every candidate so callers can reject ambiguity.
#[cfg(any(all(target_os = "linux", target_arch = "x86_64"), all(windows, target_arch = "x86_64")))]
pub(crate) fn matching_bodies<'a>(image: &'a Image<'_>, len: usize, expected: u64) -> impl Iterator<Item = u32> + 'a {
    image.functions_of_size(len).filter_map(move |function| {
        let bytes = body(image, function)?;
        (hash(&bytes) == expected).then_some(function.begin)
    })
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn callees(image: &Image<'_>, rva: u32, len: usize) -> Option<Vec<u32>> {
    let code = image.read(rva, len)?;
    Some(targets(image, code, rva).into_iter().filter_map(|(branch, target)| branch.then_some(target)).collect())
}

/// What the code's masked parts point at, in order: (is a branch target, rva). Follows GOT-indirect calls and jumps
/// (`call/jmp [rip+disp32]`) to their resolved targets when the image holds a pointer there.
fn targets(image: &Image<'_>, code: &[u8], rva: u32) -> Vec<(bool, u32)> {
    let mut decoder = Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE);
    let mut out = Vec::new();
    let end = rva.saturating_add(code.len() as u32);
    for instruction in &mut decoder {
        if instruction.is_ip_rel_memory_operand() {
            let mem = instruction.ip_rel_memory_address() as u32;
            let indirect_branch = matches!(instruction.flow_control(), FlowControl::IndirectCall | FlowControl::IndirectBranch);
            if indirect_branch
                && let Some(va) = image.pointer(mem)
                && let Some(target) = va.checked_sub(image.image_base).and_then(|off| u32::try_from(off).ok())
                && target != 0
                && image.sections.iter().any(|section| section.is_code() && section.contains(target))
            {
                out.push((true, target));
            } else {
                out.push((false, mem));
            }
        }
        if (0..instruction.op_count()).any(|operand| matches!(instruction.op_kind(operand), OpKind::NearBranch64)) && instruction.len() >= 5 {
            let target = instruction.near_branch_target() as u32;
            let external = !(rva..end).contains(&target) && matches!(instruction.flow_control(), FlowControl::Call | FlowControl::UnconditionalBranch);
            if external {
                out.push((true, target));
            }
        }
    }
    out
}

/// Every memory displacement the code uses, rip-relative ones left out: the field offsets it reads and writes
pub fn displacements(code: &[u8], rva: u32) -> Vec<i64> {
    let mut decoder = Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE);
    let mut out = Vec::new();
    for instruction in &mut decoder {
        if instruction.is_invalid() {
            break;
        }
        let memory = (0..instruction.op_count()).any(|operand| instruction.op_kind(operand) == OpKind::Memory);
        if memory && !instruction.is_ip_rel_memory_operand() {
            out.push(instruction.memory_displacement64() as i64);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_masked_and_everything_else_kept() {
        // call rel32; lea rax,[rip+0x10]; mov [rcx+0x240],rax; jmp short +2; jmp rel32; ret
        let code = [0xE8, 1, 2, 3, 4, 0x48, 0x8D, 0x05, 0x10, 0, 0, 0, 0x48, 0x89, 0x81, 0x40, 0x02, 0, 0, 0xEB, 0x02, 0xE9, 9, 9, 9, 9, 0xC3];
        let masked = mask(&code, 0x1000).unwrap();
        let shown: Vec<String> = masked.iter().map(|byte| byte.map_or("??".into(), |b| format!("{b:02X}"))).collect();
        assert_eq!(shown.join(" "), "E8 ?? ?? ?? ?? 48 8D 05 ?? ?? ?? ?? 48 89 81 40 02 00 00 EB 02 E9 ?? ?? ?? ?? C3");
        let mut moved = code;
        moved[1..5].copy_from_slice(&[7, 7, 7, 7]);
        assert_eq!(hash(&mask(&moved, 0x2000).unwrap()), hash(&masked), "the same code elsewhere");
        let mut changed = code;
        changed[15] = 0x48;
        assert_ne!(hash(&mask(&changed, 0x1000).unwrap()), hash(&masked), "a field offset changed");
        assert_eq!(displacements(&code, 0x1000), vec![0x240]);
    }
}
