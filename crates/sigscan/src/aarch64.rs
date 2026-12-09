//! AArch64 cross-references. Code reaches data outside its own megabyte with `ADRP` for the 4 KiB page and an `ADD`,
//! load or store for the offset in it, often with other instructions in between; nearer data with `ADR` or a literal
//! load. Calls are `BL`.

use crate::image::Section;

/// How far past an `ADRP` its completing instruction is looked for, in instructions
const PAIR_WINDOW: usize = 16;

fn signed(value: u32, bits: u32) -> i64 {
    let shift = 64 - bits;
    ((u64::from(value) << shift) as i64) >> shift
}

/// The target of `BL`, relative to the instruction
pub(crate) fn bl(word: u32) -> Option<i64> {
    (word & 0xfc00_0000 == 0x9400_0000).then(|| signed(word & 0x03ff_ffff, 26) * 4)
}

/// The target of `B`, relative to the instruction
pub(crate) fn b(word: u32) -> Option<i64> {
    (word & 0xfc00_0000 == 0x1400_0000).then(|| signed(word & 0x03ff_ffff, 26) * 4)
}

/// `ADR` and `ADRP`'s 21-bit immediate
fn adr_immediate(word: u32) -> i64 {
    signed(((word >> 29) & 3) | (((word >> 5) & 0x7ffff) << 2), 21)
}

/// ADD (immediate), 64-bit: (Rd, Rn, immediate)
fn add(word: u32) -> Option<(u32, u32, i64)> {
    if word & 0xff80_0000 != 0x9100_0000 {
        return None;
    }
    let shift = if word & (1 << 22) != 0 { 12 } else { 0 };
    Some((word & 31, (word >> 5) & 31, i64::from((word >> 10) & 0xfff) << shift))
}

/// A load or store with an unsigned scaled offset: (Rt, Rn, byte offset, whether it loads a general register)
fn load_store(word: u32) -> Option<(u32, u32, i64, bool)> {
    if word & 0x3b00_0000 != 0x3900_0000 {
        return None;
    }
    let size = word >> 30;
    let opc = (word >> 22) & 3;
    let simd = word & (1 << 26) != 0;
    let scale = if simd { size | ((opc >> 1) << 2) } else { size };
    Some((word & 31, (word >> 5) & 31, i64::from((word >> 10) & 0xfff) << scale, !simd && opc != 0))
}

/// B, BL, and branches to a register (BR, BLR, RET and their authenticated forms), after which a pairing search stops
fn branches(word: u32) -> bool {
    word & 0x7c00_0000 == 0x1400_0000 || word & 0xfe00_0000 == 0xd600_0000
}

/// Whether the instruction may write `register`: data processing with it as Rd, or a load with it as Rt
fn writes(word: u32, register: u32) -> bool {
    if word & 31 != register {
        return false;
    }
    match (word >> 25) & 0xf {
        0b1000 | 0b1001 | 0b0101 | 0b1101 => true,
        0b0100 | 0b0110 | 0b1100 | 0b1110 => word & (1 << 22) != 0 && word & (1 << 26) == 0,
        _ => false,
    }
}

/// Every reference and call in a code section. `reference` gets the first instruction's RVA, the RVA past the last
/// one and the target; `call` gets the `BL`'s RVA and its target.
pub(crate) fn scan(section: &Section<'_>, mut reference: impl FnMut(u32, u32, u32), mut call: impl FnMut(u32, u32)) {
    let words: Vec<u32> = section.data.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
    let rva = |index: usize| section.rva as i64 + 4 * index as i64;
    let target = |value: i64| u32::try_from(value).ok();
    for (index, &word) in words.iter().enumerate() {
        let pc = rva(index);
        if let Some(to) = bl(word).and_then(|offset| target(pc + offset)) {
            call(pc as u32, to);
        } else if word & 0x9f00_0000 == 0x1000_0000 {
            if let Some(to) = target(pc + adr_immediate(word)) {
                reference(pc as u32, pc as u32 + 4, to);
            }
        } else if word & 0x3b00_0000 == 0x1800_0000 {
            // A literal load: LDR, LDRSW or PRFM, general or SIMD
            if let Some(to) = target(pc + signed((word >> 5) & 0x7ffff, 19) * 4) {
                reference(pc as u32, pc as u32 + 4, to);
            }
        } else if word & 0x9f00_0000 == 0x9000_0000 {
            let register = word & 31;
            let page = (pc & !0xfff) + (adr_immediate(word) << 12);
            // Each address once, however many loads use it
            let mut seen = Vec::new();
            for (next, &later) in words.iter().enumerate().skip(index + 1).take(PAIR_WINDOW) {
                // The offset into the page, and whether the instruction also overwrites the register
                let completes = match (add(later), load_store(later)) {
                    (Some((rd, rn, offset)), _) if rn == register => Some((offset, rd == register)),
                    (_, Some((rt, rn, offset, load))) if rn == register => Some((offset, load && rt == register)),
                    _ => None,
                };
                match completes {
                    Some((offset, overwrites)) => {
                        if let Some(to) = target(page + offset)
                            && !seen.contains(&to)
                        {
                            seen.push(to);
                            reference(pc as u32, rva(next) as u32 + 4, to);
                        }
                        if overwrites {
                            break;
                        }
                    }
                    None if branches(later) || writes(later, register) => break,
                    None => {}
                }
            }
        }
    }
}

/// Whether `value` is moved into a register with `MOVZ` within six instructions of `start..end` (offsets in `data`)
pub(crate) fn moves_immediate_near(data: &[u8], start: usize, end: usize, value: u32) -> bool {
    let from = start.saturating_sub(24) & !3;
    let to = (end + 24).min(data.len());
    data[from..to].as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).any(|word| {
        // MOVZ, 32 or 64-bit, unshifted
        word & 0x7f80_0000 == 0x5280_0000 && (word >> 21) & 3 == 0 && (word >> 5) & 0xffff == value
    })
}
