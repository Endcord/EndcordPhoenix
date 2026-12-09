//! AArch64 patch planning, not yet installed by any backend. A patch is `LDR X16, #8; BR X16` and the detour's
//! address: 16 bytes, the function's first four instructions. Those move to a trampoline, where B, BL, B.cond, CBZ,
//! CBNZ, TBZ, TBNZ, ADR, ADRP and literal loads are rewritten to reach the same addresses from anywhere, and a jump
//! back to the fifth follows them. X16 and X17 are the scratch registers, which calls may clobber anyway.

use crate::Error;

/// The patch: two instructions and an 8-byte address
pub const PATCH_LEN: usize = 16;

const LDR_X16_8: u32 = 0x5800_0050;
const LDR_X17_8: u32 = 0x5800_0051;
const BR_X16: u32 = 0xd61f_0200;
const BLR_X16: u32 = 0xd63f_0200;
/// `B #12`, over an 8-byte literal
const SKIP_LITERAL: u32 = 0x1400_0003;
const NOP: u32 = 0xd503_201f;

fn signed(value: u32, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((u64::from(value) << shift) as i64) >> shift
}

/// `LDR X16, #8; BR X16` and `to`
pub fn jump(to: u64) -> [u8; PATCH_LEN] {
    let mut bytes = [0u8; PATCH_LEN];
    bytes[..4].copy_from_slice(&LDR_X16_8.to_le_bytes());
    bytes[4..8].copy_from_slice(&BR_X16.to_le_bytes());
    bytes[8..].copy_from_slice(&to.to_le_bytes());
    bytes
}

/// A PC-relative branch's target, relative to the instruction: B, BL, B.cond, CBZ, CBNZ, TBZ, TBNZ
fn branch_offset(word: u32) -> Option<i64> {
    if word & 0x7c00_0000 == 0x1400_0000 {
        Some(signed(word & 0x03ff_ffff, 26) * 4)
    } else if word & 0xff00_0010 == 0x5400_0000 || word & 0x7e00_0000 == 0x3400_0000 {
        Some(signed((word >> 5) & 0x7ffff, 19) * 4)
    } else if word & 0x7e00_0000 == 0x3600_0000 {
        Some(signed((word >> 5) & 0x3fff, 14) * 4)
    } else {
        None
    }
}

/// Whether the instruction never falls through: B, and BR, RET and the like through a register
fn leaves(word: u32) -> bool {
    word & 0xfc00_0000 == 0x1400_0000 || (word & 0xfe00_0000 == 0xd600_0000 && word & 0x0020_0000 == 0)
}

/// The four instructions a patch at the start of `function` (loaded at `ip`) covers. Fails if the function leaves
/// before 16 bytes or anything in it branches into the covered bytes, so pass the whole function.
pub fn plan(function: &[u8], ip: u64) -> Result<[u32; 4], Error> {
    let words: Vec<u32> = function.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
    let Some(&[a, b, c, d]) = words.first_chunk::<4>() else { return Err(Error::TooShort) };
    if [a, b, c].into_iter().any(leaves) {
        return Err(Error::TooShort);
    }
    for (index, &word) in words.iter().enumerate() {
        let Some(offset) = branch_offset(word) else { continue };
        let target = (ip as i64 + 4 * index as i64 + offset) as u64;
        if target > ip && target < ip + PATCH_LEN as u64 {
            return Err(Error::BranchIntoPatch(target - ip));
        }
    }
    Ok([a, b, c, d])
}

/// Code being laid out
struct Out {
    words: Vec<u32>,
}

impl Out {
    fn push(&mut self, word: u32) {
        self.words.push(word);
    }

    fn literal(&mut self, value: u64) {
        self.words.push(value as u32);
        self.words.push((value >> 32) as u32);
    }

    /// `LDR Xt, #8; B #12; value`, leaving `value` in Xt
    fn load(&mut self, register: u32, value: u64) {
        self.push(0x5800_0040 | register);
        self.push(SKIP_LITERAL);
        self.literal(value);
    }

    /// `LDR X16, #8; BR X16; to`
    fn jump(&mut self, to: u64) {
        self.push(LDR_X16_8);
        self.push(BR_X16);
        self.literal(to);
    }

    fn bytes(&self) -> Vec<u8> {
        self.words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }
}

/// The trampoline's code: `moved`, taken from `from`, rewritten to run at `at`, then a jump back to `from + 16`. Every
/// rewrite is absolute, so `at` only has to be 4-byte aligned.
pub fn relocate(moved: &[u32; 4], from: u64, at: u64) -> Result<Vec<u8>, Error> {
    if !at.is_multiple_of(4) {
        return Err(Error::Relocate("the trampoline isn't 4-byte aligned".into()));
    }
    let mut out = Out { words: Vec::new() };
    for (index, &word) in moved.iter().enumerate() {
        let pc = from + 4 * index as u64;
        let target = |offset: i64| (pc as i64 + offset) as u64;
        let register = word & 31;
        if word & 0x7c00_0000 == 0x1400_0000 {
            let to = target(signed(word & 0x03ff_ffff, 26) * 4);
            if word & 0x8000_0000 == 0 {
                out.jump(to);
            } else {
                // BL: LDR X16, #8; B #12; to; BLR X16, so the call returns past the literal
                out.load(16, to);
                out.push(BLR_X16);
            }
        } else if let Some(offset) = branch_offset(word) {
            // B.cond, CBZ, CBNZ, TBZ, TBNZ: the opposite test skips an absolute jump to the target
            let skip = if word & 0xff00_0010 == 0x5400_0000 {
                if (word & 0xf) >= 0xe {
                    out.jump(target(offset));
                    continue;
                }
                (word & !(0x7ffff << 5)) ^ 1
            } else if word & 0x7e00_0000 == 0x3400_0000 {
                (word & !(0x7ffff << 5)) ^ (1 << 24)
            } else {
                (word & !(0x3fff << 5)) ^ (1 << 24)
            };
            out.push(skip | (5 << 5));
            out.jump(target(offset));
        } else if word & 0x1f00_0000 == 0x1000_0000 {
            // ADR, or ADRP with bit 31
            let immediate = signed(((word >> 29) & 3) | (((word >> 5) & 0x7ffff) << 2), 21);
            let value = if word & 0x8000_0000 == 0 { target(immediate) } else { (pc & !0xfff).wrapping_add((immediate << 12) as u64) };
            out.load(register, value);
        } else if word & 0x3b00_0000 == 0x1800_0000 {
            let address = target(signed((word >> 5) & 0x7ffff, 19) * 4);
            let simd = word & (1 << 26) != 0;
            match (simd, word >> 30) {
                // PRFM: a hint, safe to drop
                (false, 3) => out.push(NOP),
                (false, opc) => {
                    out.load(register, address);
                    // LDR Wt / LDR Xt / LDRSW Xt, [Xt]
                    let load = [0xb940_0000, 0xf940_0000, 0xb980_0000][opc as usize];
                    out.push(load | (register << 5) | register);
                }
                (true, opc @ 0..=2) => {
                    out.push(LDR_X17_8);
                    out.push(SKIP_LITERAL);
                    out.literal(address);
                    // LDR St / Dt / Qt, [X17]
                    let load = [0xbd40_0000, 0xfd40_0000, 0x3dc0_0000][opc as usize];
                    out.push(load | (17 << 5) | register);
                }
                (true, _) => return Err(Error::Relocate(format!("unallocated literal load {word:#010x}"))),
            }
        } else {
            out.push(word);
        }
    }
    out.jump(from + PATCH_LEN as u64);
    Ok(out.bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const RET: u32 = 0xd65f_03c0;
    /// stp x29, x30, [sp, #-16]!; mov x29, sp; sub sp, sp, #0x20; str x19, [sp, #8]
    const PROLOGUE: [u32; 4] = [0xa9bf_7bfd, 0x9100_03fd, 0xd100_83ff, 0xf900_07f3];

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn words(bytes: &[u8]) -> Vec<u32> {
        bytes.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect()
    }

    fn quad(words: &[u32]) -> u64 {
        u64::from(words[0]) | (u64::from(words[1]) << 32)
    }

    #[test]
    fn the_patch_loads_and_branches() {
        let patch = jump(0x1122_3344_5566_7788);
        assert_eq!(words(&patch), [LDR_X16_8, BR_X16, 0x5566_7788, 0x1122_3344]);
    }

    #[test]
    fn a_plain_prologue_moves_as_it_is() {
        let mut code = PROLOGUE.to_vec();
        code.push(RET);
        let moved = plan(&bytes(&code), 0x1000).unwrap();
        assert_eq!(moved, PROLOGUE);
        let trampoline = words(&relocate(&moved, 0x1000, 0x9000_0000).unwrap());
        assert_eq!(trampoline[..4], PROLOGUE);
        assert_eq!(trampoline[4..6], [LDR_X16_8, BR_X16]);
        assert_eq!(quad(&trampoline[6..]), 0x1010, "then back to the fifth instruction");
    }

    #[test]
    fn short_functions_and_branches_into_the_patch_are_refused() {
        assert_eq!(plan(&bytes(&[NOP, RET]), 0x1000), Err(Error::TooShort));
        assert_eq!(plan(&bytes(&[NOP, RET, NOP, NOP, NOP]), 0x1000), Err(Error::TooShort));
        // b.ne back to the third instruction, from the sixth
        let mut code = PROLOGUE.to_vec();
        code.extend([NOP, 0x5400_0001 | (((-3i32 as u32) & 0x7ffff) << 5), RET]);
        assert_eq!(plan(&bytes(&code), 0x1000), Err(Error::BranchIntoPatch(8)));
        // A branch to the very start lands on the patch, which is fine
        let mut code = PROLOGUE.to_vec();
        code.extend([0x1400_0000 | ((-4i32 as u32) & 0x03ff_ffff), RET]);
        assert!(plan(&bytes(&code), 0x1000).is_ok());
        // A return as the fourth instruction still leaves 16 bytes to patch
        assert!(plan(&bytes(&[NOP, NOP, NOP, RET]), 0x1000).is_ok());
    }

    #[test]
    fn pc_relative_instructions_reach_the_same_addresses() {
        let from = 0x7f00_0000_1000;
        let at = 0x5500_0000_0000;
        // adrp x0, +2 pages; bl +0x100; b.eq +0x40; ldr w3, +0x80
        let moved = [0x9000_0000 | (2 << 29), 0x9400_0000 | (0x100 / 4), 0x5400_0000 | ((0x40 / 4) << 5), 0x1800_0000 | ((0x80 / 4) << 5) | 3];
        let code = words(&relocate(&moved, from, at).unwrap());

        // LDR X0, #8; B #12; the page
        assert_eq!(code[..2], [0x5800_0040, SKIP_LITERAL]);
        assert_eq!(quad(&code[2..]), from + 0x2000);
        // LDR X16, #8; B #12; the callee; BLR X16
        assert_eq!(code[4..6], [0x5800_0050, SKIP_LITERAL]);
        assert_eq!(quad(&code[6..]), from + 4 + 0x100);
        assert_eq!(code[8], BLR_X16);
        // B.NE over LDR X16, BR X16 and the target
        assert_eq!(code[9], 0x5400_0001 | (5 << 5));
        assert_eq!(code[10..12], [LDR_X16_8, BR_X16]);
        assert_eq!(quad(&code[12..]), from + 8 + 0x40);
        // LDR X3, #8; B #12; the address; LDR W3, [X3]
        assert_eq!(code[14..16], [0x5800_0043, SKIP_LITERAL]);
        assert_eq!(quad(&code[16..]), from + 12 + 0x80);
        assert_eq!(code[18], 0xb940_0063);
        // And back
        assert_eq!(code[19..21], [LDR_X16_8, BR_X16]);
        assert_eq!(quad(&code[21..]), from + 16);
        assert_eq!(code.len(), 23);
    }

    #[test]
    fn compare_and_test_branches_are_inverted() {
        // cbz x1, +8; tbnz w2, #3, +12; adr x5, -4; ldr q7, +16
        let moved = [0xb400_0041, 0x3718_0062, 0x10ff_ffe5, 0x9c00_0087];
        let code = words(&relocate(&moved, 0x1000, 0x8000).unwrap());
        assert_eq!(code[0], 0xb500_0001 | (5 << 5), "cbnz x1 over the jump");
        assert_eq!(quad(&code[3..]), 0x1008);
        assert_eq!(code[5], 0x3618_0002 | (5 << 5), "tbz w2, #3 over the jump");
        assert_eq!(quad(&code[8..]), 0x1010);
        assert_eq!(code[10..12], [0x5800_0045, SKIP_LITERAL]);
        assert_eq!(quad(&code[12..]), 0x1004, "adr's address, from its old place");
        assert_eq!(code[14..16], [LDR_X17_8, SKIP_LITERAL]);
        assert_eq!(quad(&code[16..]), 0x100c + 16);
        assert_eq!(code[18], 0x3dc0_0227, "ldr q7, [x17]");
    }
}
