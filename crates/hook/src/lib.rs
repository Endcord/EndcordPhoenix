//! x86-64 inline hooks for Windows.
//!
//! A hook overwrites the first bytes of a function with `jmp [rip+0]` and the detour's address. The whole instructions
//! it covers move to a trampoline allocated within 2 GiB of the function, re-encoded for their new address (relative
//! branches and RIP-relative operands are fixed up), followed by a jump back to the first byte after them. Calling the
//! trampoline is calling the original function.
//!
//! The planning half ([`plan`], [`relocate`]) is plain decoding and works anywhere; installing needs Windows.
//! Install while no thread can be executing the target's first bytes: the launcher does it before Discord's main thread
//! first runs.

use std::fmt;

use iced_x86::{BlockEncoder, BlockEncoderOptions, Decoder, DecoderOptions, FlowControl, Instruction, InstructionBlock, OpKind};

/// `jmp qword ptr [rip+0]` and the 8-byte address after it: reaches anywhere, needs nothing near the target
pub const JUMP_LEN: usize = 14;

/// Enough bytes to hold the instructions a patch can cover: at most `JUMP_LEN - 1` plus one 15-byte instruction
pub const MAX_MOVED: usize = JUMP_LEN - 1 + 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The bytes this many bytes into the function aren't an x86-64 instruction
    Undecodable(usize),
    /// The function returns, jumps away or ends before the patch fits
    TooShort,
    /// Code in the function jumps this many bytes in, into what the patch would overwrite
    BranchIntoPatch(u64),
    /// The moved instructions can't be encoded at the trampoline
    Relocate(String),
    /// A memory operation failed
    Memory(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Undecodable(at) => write!(f, "no valid instruction {at} bytes into the function"),
            Error::TooShort => write!(f, "the function leaves before {JUMP_LEN} bytes, too short to patch"),
            Error::BranchIntoPatch(at) => write!(f, "the function jumps to its own byte {at}, inside the patch"),
            Error::Relocate(why) => write!(f, "the moved instructions don't fit the trampoline: {why}"),
            Error::Memory(what) => write!(f, "{what} failed"),
        }
    }
}

impl std::error::Error for Error {}

/// The whole instructions at the start of `function` (loaded at `ip`) that a patch covers, after checking that the
/// function doesn't leave before the patch ends and that nothing else in it jumps into the covered bytes.
/// `function` should be the whole function, so the check sees every branch.
pub fn plan(function: &[u8], ip: u64) -> Result<Vec<Instruction>, Error> {
    let mut decoder = Decoder::with_ip(64, function, ip, DecoderOptions::NONE);
    let mut moved = Vec::new();
    let mut covered = 0usize;
    while covered < JUMP_LEN {
        if !decoder.can_decode() {
            return Err(Error::TooShort);
        }
        let instruction = decoder.decode();
        if instruction.is_invalid() {
            return Err(Error::Undecodable(covered));
        }
        match instruction.flow_control() {
            FlowControl::Next | FlowControl::Call | FlowControl::IndirectCall | FlowControl::ConditionalBranch => {}
            _ => return Err(Error::TooShort),
        }
        covered += instruction.len();
        moved.push(instruction);
    }

    let end = ip + covered as u64;
    let rest = Decoder::with_ip(64, &function[covered..], end, DecoderOptions::NONE).into_iter().filter(|i| !i.is_invalid());
    let into_patch = |instruction: &Instruction| {
        let target = instruction.near_branch64();
        (instruction.op0_kind() == OpKind::NearBranch64 && target > ip && target < end).then(|| target - ip)
    };
    if let Some(at) = moved.iter().copied().chain(rest).find_map(|instruction| into_patch(&instruction)) {
        return Err(Error::BranchIntoPatch(at));
    }
    Ok(moved)
}

/// How many bytes `moved` covers
pub fn covered(moved: &[Instruction]) -> usize {
    moved.iter().map(Instruction::len).sum()
}

/// `moved` re-encoded to run at `at`, then a jump to `back`: the trampoline's code
pub fn relocate(moved: &[Instruction], at: u64, back: u64) -> Result<Vec<u8>, Error> {
    let block = InstructionBlock::new(moved, at);
    let encoded = BlockEncoder::encode(64, block, BlockEncoderOptions::NONE).map_err(|error| Error::Relocate(error.to_string()))?;
    let mut code = encoded.code_buffer;
    code.extend_from_slice(&jump(back));
    Ok(code)
}

/// `jmp qword ptr [rip+0]` to `to`
pub fn jump(to: u64) -> [u8; JUMP_LEN] {
    let mut bytes = [0u8; JUMP_LEN];
    bytes[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    bytes[6..].copy_from_slice(&to.to_le_bytes());
    bytes
}

#[cfg(windows)]
mod sys;

#[cfg(windows)]
pub use sys::Hook;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prologue_is_planned_whole() {
        // push rbp; push r15; push r14; push r13; push r12; push rsi; push rdi; push rbx; sub rsp,2A8h; ret
        let code = [0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa8, 0x02, 0, 0, 0xc3];
        let moved = plan(&code, 0x1000).unwrap();
        assert_eq!(moved.len(), 9);
        assert_eq!(covered(&moved), 19);
    }

    #[test]
    fn too_short_and_branches_into_the_patch_are_refused() {
        assert_eq!(plan(&[0x48, 0x89, 0xc8, 0xc3], 0x1000), Err(Error::TooShort));
        assert_eq!(plan(&[0xcc; 20], 0x1000), Err(Error::TooShort));
        // 16 bytes of nops, then jmp short back to byte 3
        let mut code = vec![0x90; 16];
        code.extend_from_slice(&[0xeb, (3i8 - 18) as u8, 0xc3]);
        assert_eq!(plan(&code, 0x1000), Err(Error::BranchIntoPatch(3)));
        // a jump to the very start is fine: it lands on the hook, which is what a recursive call would do anyway
        let mut code = vec![0x90; 16];
        code.extend_from_slice(&[0xeb, (0i8 - 18) as u8, 0xc3]);
        assert!(plan(&code, 0x1000).is_ok());
    }

    #[test]
    fn rip_relative_operands_are_re_encoded() {
        // mov rax,[rip+0x100]; nop x8; ret  — loads 0x1107 when run at 0x1000
        let mut code = vec![0x48, 0x8b, 0x05, 0x00, 0x01, 0, 0];
        code.extend_from_slice(&[0x90; 8]);
        code.push(0xc3);
        let moved = plan(&code, 0x1000).unwrap();
        let trampoline = relocate(&moved, 0x2000, 0x1000 + covered(&moved) as u64).unwrap();
        let slot = trampoline.len() - 8;
        let decoded: Vec<Instruction> = Decoder::with_ip(64, &trampoline[..slot], 0x2000, DecoderOptions::NONE).iter().collect();
        assert_eq!(decoded[0].ip_rel_memory_address(), 0x1107, "the operand still points where it did");
        assert_eq!(decoded.last().unwrap().ip_rel_memory_address(), 0x2000 + slot as u64, "the jump back reads the slot after it");
        assert_eq!(&trampoline[trampoline.len() - 8..], &(0x1000 + covered(&moved) as u64).to_le_bytes());
    }
}
