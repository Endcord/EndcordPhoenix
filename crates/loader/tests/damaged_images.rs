//! Every lookup the loader makes in a Discord build (what `endcord-check` runs) gives an answer or a failure on a
//! damaged image, never a panic. The images are sigscan's test builds, damaged field by field.

#[path = "../../sigscan/tests/build/mod.rs"]
mod build;

use std::panic::{AssertUnwindSafe, catch_unwind};

use build::{CPU_ARM64, CPU_X86_64, DATA, EM_AARCH64, EM_X86_64, Elf, MCONST, MCSTRING, MTEXT, MachO, RODATA, TEXT};
use endcord_sigscan::{Image, Layout};

fn elf(machine: u16) -> Vec<u8> {
    let mut elf = Elf::new(machine);
    elf.rodata = b"hello world\0src\\lib.rs\0".to_vec();
    elf.text = build::x86_functions(TEXT, RODATA, DATA);
    elf.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    elf.functions = vec![(0, 0x20), (0x20, 0x20)];
    elf.relative = vec![(0, RODATA)];
    elf.file()
}

fn macho(cputype: u32) -> Vec<u8> {
    let mut macho = MachO::new(cputype);
    macho.cstring = b"hello world\0".to_vec();
    macho.text = build::x86_functions(MTEXT, MCSTRING, MCONST);
    macho.text.extend_from_slice(&[0x90, 0xc3]);
    macho.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    macho.starts = vec![0, 0x20, 0x40];
    macho.pointers = vec![(0, MCSTRING)];
    macho.chained = Some(2);
    macho.file()
}

fn run_checks(bytes: &[u8]) {
    if let Ok(image) = Image::parse(bytes, Layout::File) {
        let _ = endcord::check::run(&image);
    }
}

#[test]
fn the_loaders_lookups_survive_damaged_images() {
    for (name, valid) in
        [("ELF x86-64", elf(EM_X86_64)), ("ELF ARM64", elf(EM_AARCH64)), ("Mach-O x86-64", macho(CPU_X86_64)), ("Mach-O ARM64", macho(CPU_ARM64))]
    {
        assert!(Image::parse(&valid, Layout::File).is_ok(), "{name}: the undamaged image parses, or the sweep tests nothing");
        assert!(catch_unwind(AssertUnwindSafe(|| run_checks(&valid))).is_ok(), "{name}: the checks panicked on the undamaged image");
        for width in [4usize, 8] {
            for at in (0..valid.len().saturating_sub(width - 1)).step_by(width) {
                if valid[at..at + width].iter().all(|&byte| byte == 0) {
                    continue;
                }
                for edge in [u64::MAX, 0x8000_0000_0000_0000, 0xffff_ffff] {
                    let mut damaged = valid.clone();
                    damaged[at..at + width].copy_from_slice(&edge.to_le_bytes()[..width]);
                    let checked = catch_unwind(AssertUnwindSafe(|| run_checks(&damaged)));
                    assert!(checked.is_ok(), "{name}: {edge:#x} in the {width} bytes at {at:#x} made a lookup panic");
                }
            }
        }
    }
}
