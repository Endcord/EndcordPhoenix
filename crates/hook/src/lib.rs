//! Inline hooks: x86-64 on Windows, Linux, Android and macOS, and AArch64 on Linux, Android and macOS. On x86-64 a hook
//! writes `jmp [rip+0]` over a function's first instructions and moves them, re-encoded for their new address, to a
//! trampoline within 2 GiB that jumps back; [`aarch64`] does the same with `LDR X16; BR X16`. [`plan`] and [`relocate`]
//! work anywhere. [`CallHook`] patches one x86-64 call instruction through a near stub, leaving its arguments and return
//! address untouched. Install only while no thread is running the target's first bytes. Elsewhere (Windows on ARM,
//! other systems) `Hook::install` and `CallHook::install` return `Error::Unsupported`.

use std::fmt;

use iced_x86::{BlockEncoder, BlockEncoderOptions, Code, Decoder, DecoderOptions, FlowControl, Instruction, InstructionBlock, OpKind};

/// `jmp qword ptr [rip+0]` plus an 8-byte address, so it reaches anywhere
pub const JUMP_LEN: usize = 14;

/// The most a patch can cover: `JUMP_LEN - 1` bytes plus one 15-byte instruction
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
    /// This target has no hook backend
    Unsupported(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Undecodable(at) => write!(f, "no valid instruction {at} bytes into the function"),
            Error::TooShort => write!(f, "the function leaves before {JUMP_LEN} bytes, too short to patch"),
            Error::BranchIntoPatch(at) => write!(f, "the function jumps to its own byte {at}, inside the patch"),
            Error::Relocate(why) => write!(f, "the moved instructions don't fit the trampoline: {why}"),
            Error::Memory(what) => write!(f, "{what} failed"),
            Error::Unsupported(why) => write!(f, "can't hook here: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// The whole instructions at the start of `function` (loaded at `ip`) that a patch covers. Fails if the function leaves
/// before the patch ends or anything in it jumps into the covered bytes, so pass the whole function.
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

/// The trampoline's code: `moved` re-encoded to run at `at`, then a jump to `back`. The jump is encoded with them because
/// a branch that can't reach its target from `at` becomes indirect, with its address placed after the last instruction,
/// which must be the jump back.
pub fn relocate(moved: &[Instruction], at: u64, back: u64) -> Result<Vec<u8>, Error> {
    let mut instructions = moved.to_vec();
    instructions.push(Instruction::with_branch(Code::Jmp_rel32_64, back).map_err(|error| Error::Relocate(error.to_string()))?);
    let block = InstructionBlock::new(&instructions, at);
    let encoded = BlockEncoder::encode(64, block, BlockEncoderOptions::NONE).map_err(|error| Error::Relocate(error.to_string()))?;
    Ok(encoded.code_buffer)
}

/// `jmp qword ptr [rip+0]` to `to`
pub fn jump(to: u64) -> [u8; JUMP_LEN] {
    let mut bytes = [0u8; JUMP_LEN];
    bytes[..6].copy_from_slice(&[0xff, 0x25, 0, 0, 0, 0]);
    bytes[6..].copy_from_slice(&to.to_le_bytes());
    bytes
}

pub mod aarch64;

#[cfg(windows)]
mod sys;

#[cfg(windows)]
pub use sys::{CallHook, Hook};

#[cfg(all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))]
mod unix;

#[cfg(all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))]
pub use unix::{CallHook, Hook};

#[cfg(not(any(windows, all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))))]
mod unsupported;

#[cfg(not(any(windows, all(unix, any(target_arch = "x86_64", target_arch = "aarch64")))))]
pub use unsupported::{CallHook, Hook};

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
        // A jump to the very start is fine. It lands on the hook, as a recursive call would.
        let mut code = vec![0x90; 16];
        code.extend_from_slice(&[0xeb, (0i8 - 18) as u8, 0xc3]);
        assert!(plan(&code, 0x1000).is_ok());
    }

    #[test]
    fn rip_relative_operands_are_re_encoded() {
        // mov rax,[rip+0x100]; nop x8; ret. Loads 0x1107 when run at 0x1000.
        let mut code = vec![0x48, 0x8b, 0x05, 0x00, 0x01, 0, 0];
        code.extend_from_slice(&[0x90; 8]);
        code.push(0xc3);
        let moved = plan(&code, 0x1000).unwrap();
        let back = 0x1000 + covered(&moved) as u64;
        let trampoline = relocate(&moved, 0x2000, back).unwrap();
        let decoded: Vec<Instruction> = Decoder::with_ip(64, &trampoline, 0x2000, DecoderOptions::NONE).iter().collect();
        assert_eq!(decoded[0].ip_rel_memory_address(), 0x1107, "the operand still points where it did");
        let last = decoded.last().unwrap();
        assert_eq!((last.flow_control(), last.near_branch64()), (FlowControl::UnconditionalBranch, back), "then the jump back");
    }

    /// Decodes `trampoline` (placed at `at`) up to and including the first unconditional jump
    fn until_the_jump(trampoline: &[u8], at: u64) -> Vec<Instruction> {
        let mut seen = Vec::new();
        for instruction in Decoder::with_ip(64, trampoline, at, DecoderOptions::NONE) {
            seen.push(instruction);
            if matches!(instruction.flow_control(), FlowControl::UnconditionalBranch | FlowControl::IndirectBranch) {
                break;
            }
        }
        seen
    }

    #[test]
    fn a_call_too_far_for_the_trampoline_still_comes_back() {
        // push rbx; call +0x70000000; mov rbx,rcx; nop x6. With the trampoline 0x70000000 below the function, the call's
        // target is out of rel32 reach and goes through an address the encoder puts after the code.
        let mut code = vec![0x53, 0xe8, 0x00, 0x00, 0x00, 0x70, 0x48, 0x89, 0xcb];
        code.extend_from_slice(&[0x90; 6]);
        code.push(0xc3);
        let target = 0x7ff6_8000_0000;
        let at = target - 0x7000_0000;
        let moved = plan(&code, target).unwrap();
        let back = target + covered(&moved) as u64;
        let trampoline = relocate(&moved, at, back).unwrap();
        let run = until_the_jump(&trampoline, at);
        let jump = run.last().unwrap();
        assert!(run.len() > moved.len(), "every moved instruction runs before the jump: {run:?}");
        let goes_back = match jump.flow_control() {
            FlowControl::UnconditionalBranch => jump.near_branch64() == back,
            _ => {
                let slot = (jump.ip_rel_memory_address() - at) as usize;
                trampoline[slot..slot + 8] == back.to_le_bytes()
            }
        };
        assert!(goes_back, "the last thing it does is jump back: {jump:?}");
    }
}
