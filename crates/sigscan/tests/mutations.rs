//! Every parser must be total: a Discord binary that is damaged, truncated or hostile gives an error or nothing, never a
//! panic or a hang. Valid images built byte by byte are damaged at random and run through everything that reads them.
//! Debug builds check integer overflow, so an unchecked offset sum fails here.

mod build;

use std::panic::{AssertUnwindSafe, catch_unwind};

use build::{CPU_ARM64, CPU_X86_64, DATA, EM_AARCH64, EM_X86_64, Elf, MCONST, MCSTRING, MTEXT, MachO, RODATA, TEXT};
use endcord_sigscan::{Image, Layout, XrefIndex};

/// xorshift64*, so a failure names a seed that reproduces it
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }
}

/// A few edits of the kinds that break parsers: a flipped bit, a byte set to an edge value, a field filled with all
/// ones, or the end cut off
fn damage(bytes: &[u8], random: &mut Random) -> Vec<u8> {
    let mut out = bytes.to_vec();
    for _ in 0..1 + random.below(4) {
        if out.is_empty() {
            break;
        }
        let at = random.below(out.len());
        match random.below(5) {
            0 => out[at] ^= 1 << random.below(8),
            1 => out[at] = [0, 0x7f, 0x80, 0xff][random.below(4)],
            2 => {
                let end = (at + [2, 4, 8][random.below(3)]).min(out.len());
                out[at..end].fill(0xff);
            }
            3 => {
                let end = (at + 8).min(out.len());
                let value = random.next().to_le_bytes();
                out[at..end].copy_from_slice(&value[..end - at]);
            }
            _ => out.truncate(at),
        }
    }
    out
}

/// Everything the loader does with an image it parsed. False when it didn't parse.
fn read_all(bytes: &[u8], layout: Layout) -> bool {
    let Ok(image) = Image::parse(bytes, layout) else { return false };
    let _ = (image.format(), image.arch(), image.function_count());
    let index = XrefIndex::build(&image);
    let table = image.str_table();
    for section in &image.sections {
        let _ = image.read(section.rva, section.data.len());
        let _ = image.function_containing(section.rva);
        let _ = image.pointer(section.rva);
    }
    for text in ["hello", "world", "hello world"] {
        for at in image.find_string(text) {
            let _ = index.functions_referencing(&image, at);
        }
        let _ = index.functions_using_string(&image, text);
        let _ = index.functions_using_str(&image, text);
    }
    let _ = index.functions_in_file(&image, &table, "src\\lib.rs");
    true
}

fn survive(name: &str, valid: &[u8], layout: Layout, rounds: u64) {
    assert!(read_all(valid, layout), "{name}: the undamaged image parses");
    let mut parsed = 0;
    for seed in 1..=rounds {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let damaged = damage(valid, &mut random);
        match catch_unwind(AssertUnwindSafe(|| read_all(&damaged, layout))) {
            Ok(true) => parsed += 1,
            Ok(false) => {}
            Err(_) => panic!("{name}, seed {seed}: a damaged image made a parser panic"),
        }
    }
    // Damage that only ever broke the headers would test nothing past them
    assert!(parsed * 4 >= rounds, "{name}: only {parsed} of {rounds} damaged images parsed");
}

/// Sets every aligned 4- and 8-byte field that isn't zero (offsets, sizes, counts, addresses) to each edge value in
/// turn. Random damage rarely lands on the one size a parser adds to an offset; this lands on each of them.
fn sweep(name: &str, valid: &[u8], layout: Layout) {
    const EDGES: [u64; 4] = [u64::MAX, 0x8000_0000_0000_0000, 0xffff_ffff, 0x7fff_ffff];
    for width in [4usize, 8] {
        for at in (0..valid.len().saturating_sub(width - 1)).step_by(width) {
            if valid[at..at + width].iter().all(|&byte| byte == 0) {
                continue;
            }
            for edge in EDGES {
                let mut damaged = valid.to_vec();
                damaged[at..at + width].copy_from_slice(&edge.to_le_bytes()[..width]);
                if catch_unwind(AssertUnwindSafe(|| read_all(&damaged, layout))).is_err() {
                    panic!("{name}: {edge:#x} in the {width} bytes at {at:#x} made a parser panic");
                }
            }
        }
    }
}

fn elf(machine: u16) -> Elf {
    let mut elf = Elf::new(machine);
    elf.rodata = b"hello world\0".to_vec();
    elf.text = build::x86_functions(TEXT, RODATA, DATA);
    elf.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    elf.functions = vec![(0, 0x20), (0x20, 0x20)];
    elf.relative = vec![(0, RODATA)];
    elf
}

fn macho(cputype: u32, chained: Option<u16>) -> MachO {
    let mut macho = MachO::new(cputype);
    macho.cstring = b"hello world\0".to_vec();
    macho.text = build::x86_functions(MTEXT, MCSTRING, MCONST);
    macho.text.extend_from_slice(&[0x90, 0xc3]);
    macho.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    macho.starts = vec![0, 0x20, 0x40];
    macho.pointers = vec![(0, MCSTRING)];
    macho.chained = chained;
    macho
}

const ROUNDS: u64 = 3000;

#[test]
fn damaged_elf_files_never_panic() {
    for machine in [EM_X86_64, EM_AARCH64] {
        let mut elf = elf(machine);
        survive("ELF with section headers", &elf.file(), Layout::File, ROUNDS);
        sweep("ELF with section headers", &elf.file(), Layout::File);
        survive("ELF mapped", &elf.mapped(), Layout::Mapped, ROUNDS);
        sweep("ELF mapped", &elf.mapped(), Layout::Mapped);
        elf.section_headers = false;
        survive("ELF from segments", &elf.file(), Layout::File, ROUNDS);
        sweep("ELF from segments", &elf.file(), Layout::File);
    }
}

#[test]
fn damaged_mach_o_files_never_panic() {
    for cputype in [CPU_X86_64, CPU_ARM64] {
        for chained in [None, Some(1), Some(2), Some(6)] {
            let macho = macho(cputype, chained);
            survive("Mach-O", &macho.file(), Layout::File, ROUNDS / 2);
            sweep("Mach-O", &macho.file(), Layout::File);
            survive("Mach-O mapped", &macho.mapped(), Layout::Mapped, ROUNDS / 4);
            sweep("Mach-O mapped", &macho.mapped(), Layout::Mapped);
        }
    }
    let fat = build::universal(&[(CPU_X86_64, macho(CPU_X86_64, None).file()), (CPU_ARM64, macho(CPU_ARM64, Some(1)).file())]);
    survive("universal Mach-O", &fat, Layout::File, ROUNDS);
    sweep("universal Mach-O", &fat, Layout::File);
}

/// This test's own executable, damaged only in its headers: the rest of a real PE is too big to run often
#[cfg(windows)]
#[test]
fn damaged_pe_headers_never_panic() {
    let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    for seed in 1..=300u64 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let head = damage(&exe[..0x1000.min(exe.len())], &mut random);
        let mut damaged = head.clone();
        if head.len() == 0x1000 {
            damaged.extend_from_slice(&exe[0x1000..]);
        }
        let parsed = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(image) = Image::parse(&damaged, Layout::File) {
                let _ = (image.format(), image.function_count(), image.str_table().len());
                for section in &image.sections {
                    let _ = image.read(section.rva, section.data.len());
                    let _ = image.function_containing(section.rva);
                }
            }
        }));
        assert!(parsed.is_ok(), "PE, seed {seed}: a damaged header made a parser panic");
    }
    // The DOS, NT and optional headers and the first sections' headers
    let headers = &exe[..0x400.min(exe.len())];
    for width in [4usize, 8] {
        for at in (0..headers.len() - width + 1).step_by(width) {
            for edge in [u64::MAX, 0x8000_0000_0000_0000, 0xffff_ffff, 0x7fff_ffff] {
                let mut damaged = exe.clone();
                damaged[at..at + width].copy_from_slice(&edge.to_le_bytes()[..width]);
                let parsed = catch_unwind(AssertUnwindSafe(|| {
                    if let Ok(image) = Image::parse(&damaged, Layout::File) {
                        let _ = (image.function_count(), image.str_table().len());
                    }
                }));
                assert!(parsed.is_ok(), "PE: {edge:#x} in the {width} bytes at {at:#x} made a parser panic");
            }
        }
    }
}
