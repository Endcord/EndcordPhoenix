//! AArch64 cross-references on hand-encoded instructions: `BL` calls, `ADRP` pairs, `ADR` and literal loads.

mod build;

use build::{DATA, EM_AARCH64, Elf, RODATA, TEXT};
use endcord_sigscan::{Function, Image, Layout, StrRef, XrefIndex};

const NOP: u32 = 0xd503_201f;
const RET: u32 = 0xd65f_03c0;

fn adrp(register: u32, pc: u32, target: u32) -> u32 {
    let pages = ((target as i64 >> 12) - (pc as i64 >> 12)) as u32;
    0x9000_0000 | ((pages & 3) << 29) | (((pages >> 2) & 0x7ffff) << 5) | register
}

fn adr(register: u32, pc: u32, target: u32) -> u32 {
    let offset = (target as i64 - pc as i64) as u32;
    0x1000_0000 | ((offset & 3) << 29) | (((offset >> 2) & 0x7ffff) << 5) | register
}

fn add(rd: u32, rn: u32, immediate: u32) -> u32 {
    0x9100_0000 | (immediate << 10) | (rn << 5) | rd
}

/// LDR Xt, [Xn, #offset]
fn ldr(rt: u32, rn: u32, offset: u32) -> u32 {
    0xf940_0000 | ((offset / 8) << 10) | (rn << 5) | rt
}

/// LDR Xt, label
fn ldr_literal(rt: u32, pc: u32, target: u32) -> u32 {
    0x5800_0000 | ((((target as i64 - pc as i64) / 4) as u32 & 0x7ffff) << 5) | rt
}

/// MOVZ Wd, #immediate
fn movz(rd: u32, immediate: u32) -> u32 {
    0x5280_0000 | (immediate << 5) | rd
}

fn bl(pc: u32, target: u32) -> u32 {
    0x9400_0000 | (((target as i64 - pc as i64) / 4) as u32 & 0x03ff_ffff)
}

fn b(pc: u32, target: u32) -> u32 {
    0x1400_0000 | (((target as i64 - pc as i64) / 4) as u32 & 0x03ff_ffff)
}

/// Words placed one after another from `TEXT + start`, each told its own address
struct Code(Vec<u32>);

impl Code {
    fn pc(&self) -> u32 {
        TEXT + 4 * self.0.len() as u32
    }

    fn push(&mut self, word: impl FnOnce(u32) -> u32) {
        let pc = self.pc();
        self.0.push(word(pc));
    }

    fn pad_to(&mut self, offset: u32) {
        while self.pc() < TEXT + offset {
            self.0.push(NOP);
        }
    }
}

const FIRST: Function = Function { begin: TEXT, end: TEXT + 0x20, guessed: false };
const SECOND: Function = Function { begin: TEXT + 0x20, end: TEXT + 0x40, guessed: false };
const FOURTH: Function = Function { begin: TEXT + 0x44, end: TEXT + 0x80, guessed: false };

/// first: the &str "hello" into x0 and x1. second: calls first, loads the pair at DATA + 16 with an instruction between.
/// third: a thunk to first. fourth: ADR, a literal load, and an ADRP whose register is overwritten before use.
fn elf() -> Elf {
    let mut code = Code(Vec::new());
    code.push(|pc| adrp(0, pc, RODATA));
    code.push(|_| add(0, 0, RODATA & 0xfff));
    code.push(|_| movz(1, 5));
    code.push(|_| RET);
    code.pad_to(0x20);
    code.push(|pc| bl(pc, TEXT));
    code.push(|pc| adrp(8, pc, DATA));
    code.push(|_| NOP);
    code.push(|_| ldr(9, 8, 16));
    code.push(|_| RET);
    code.pad_to(0x40);
    code.push(|pc| b(pc, TEXT));
    code.push(|pc| adr(2, pc, RODATA + 6));
    code.push(|pc| ldr_literal(3, pc, TEXT + 0x78));
    code.push(|pc| adrp(10, pc, DATA));
    code.push(|_| movz(10, 0));
    code.push(|_| ldr(11, 10, 8));
    code.push(|_| RET);
    code.pad_to(0x78);
    code.0.extend([0, 0]);

    let mut elf = Elf::new(EM_AARCH64);
    elf.rodata = b"hello world\0".to_vec();
    elf.text = code.0.iter().flat_map(|word| word.to_le_bytes()).collect();
    elf.data = vec![0; 32];
    elf.functions = vec![(0, 0x20), (0x20, 0x20), (0x40, 4), (0x44, 0x3c)];
    elf
}

#[test]
fn references_and_calls_are_found() {
    let bytes = elf().file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!(image.references_to(RODATA), [TEXT], "ADRP + ADD, at the ADRP");
    assert_eq!(image.references_to(DATA + 16), [TEXT + 0x24], "ADRP + LDR with a NOP between");
    assert_eq!(image.references_to(RODATA + 6), [TEXT + 0x44], "ADR");
    assert_eq!(image.references_to(TEXT + 0x78), [TEXT + 0x48], "LDR literal");
    assert!(image.references_to(DATA + 8).is_empty(), "the ADRP's register was overwritten before the load");
    assert_eq!(image.calls_to(TEXT), [TEXT + 0x20]);
    assert_eq!(image.callers_of(TEXT), [SECOND]);
    assert_eq!(image.through_thunks(TEXT + 0x40), TEXT);
    assert_eq!(image.functions_using_string("hello"), [FIRST]);
    assert_eq!(image.functions_using_str("hello"), [FIRST], "MOVZ w1, #5 is next to it");
    assert!(image.functions_using_str("hell").is_empty(), "nothing moves 4 next to it");
    assert_eq!(image.functions_using_string("world"), [FOURTH]);
}

#[test]
fn the_index_agrees_with_the_scan() {
    let bytes = elf().file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    let index = XrefIndex::build(&image);
    for target in [RODATA, RODATA + 6, DATA + 8, DATA + 16, TEXT + 0x78] {
        assert_eq!(index.references_to(target).collect::<Vec<_>>(), image.references_to(target), "references to {target:#x}");
    }
    assert_eq!(index.calls_to(TEXT).collect::<Vec<_>>(), image.calls_to(TEXT));
    assert_eq!(index.reference_count(), 4);
    assert_eq!(index.call_count(), 1);
    assert_eq!(index.callers_of(&image, TEXT), [SECOND]);
    assert_eq!(index.functions_using_str(&image, "hello"), [FIRST]);
    assert!(index.functions_using_str(&image, "hell").is_empty());
    assert_eq!(index.functions_referencing(&image, DATA + 16), [SECOND]);
}

#[test]
fn a_relocated_str_leads_to_the_function_that_loads_it() {
    let mut elf = elf();
    elf.relative = vec![(16, RODATA)];
    elf.data[24] = 5;
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    let table: Vec<StrRef> = image.str_table().into_iter().filter(|entry| (DATA..DATA + 32).contains(&entry.pointer)).collect();
    assert_eq!(table, [StrRef { text: RODATA, length: 5, pointer: DATA + 16 }]);
    assert_eq!(image.functions_in_file(&table, "llo"), [SECOND]);
    assert_eq!(XrefIndex::build(&image).functions_in_file(&image, &table, "llo"), [SECOND]);
}

#[test]
fn one_adrp_used_twice_for_the_same_address_is_one_reference() {
    let mut code = Code(Vec::new());
    code.push(|pc| adrp(8, pc, DATA));
    code.push(|_| ldr(0, 8, 16));
    code.push(|_| ldr(1, 8, 16));
    code.push(|_| ldr(2, 8, 24));
    code.push(|_| RET);
    let mut elf = Elf::new(EM_AARCH64);
    elf.text = code.0.iter().flat_map(|word| word.to_le_bytes()).collect();
    elf.data = vec![0; 32];
    elf.functions = vec![(0, 20)];
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!(image.references_to(DATA + 16), [TEXT]);
    assert_eq!(image.references_to(DATA + 24), [TEXT]);
    assert_eq!(XrefIndex::build(&image).reference_count(), 2);
}
