//! Mach-O images built byte by byte: thin and universal, sections, and function bounds from LC_FUNCTION_STARTS.

mod build;

use build::{CPU_ARM64, CPU_X86_64, MCONST, MCSTRING, MTEXT, MachO, VMBASE};
use endcord_sigscan::{Arch, Error, Format, Function, Image, Layout, StrRef, XrefIndex};

/// `first` loads "hello" from __cstring, `second` calls it and loads the `&str` pair in __const, and `third` is the
/// last in __text, so it ends with the section.
fn x86() -> MachO {
    let mut macho = MachO::new(CPU_X86_64);
    macho.cstring = b"hello world\0".to_vec();
    macho.text = build::x86_functions(MTEXT, MCSTRING, MCONST);
    macho.text.extend_from_slice(&[0x90, 0xc3]);
    macho.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    macho.starts = vec![0, 0x20, 0x40];
    macho.pointers = vec![(0, MCSTRING)];
    macho
}

const FIRST: Function = Function { begin: MTEXT, end: MTEXT + 0x20, guessed: false };
const SECOND: Function = Function { begin: MTEXT + 0x20, end: MTEXT + 0x40, guessed: false };
const THIRD: Function = Function { begin: MTEXT + 0x40, end: MTEXT + 0x42, guessed: false };

fn check(image: &Image<'_>) {
    assert_eq!((image.format(), image.arch()), (Format::MachO, Arch::X86_64));
    let names: Vec<&str> = image.sections.iter().map(|section| section.name.as_str()).collect();
    assert_eq!(names, ["__TEXT,__text", "__TEXT,__cstring", "__DATA_CONST,__const"]);
    assert!(image.sections[0].is_code());
    assert!(image.sections[1].is_constant_data());
    assert!(!image.sections[2].is_code() && !image.sections[2].is_constant_data());
    assert_eq!(image.find_string("world"), [MCSTRING + 6]);

    assert_eq!(image.function_count(), 3);
    assert_eq!(image.function_containing(MTEXT + 0x1f), Some(FIRST));
    assert_eq!(image.function_containing(MTEXT + 0x20), Some(SECOND));
    assert_eq!(image.function_containing(MTEXT + 0x41), Some(THIRD));
    assert_eq!(image.functions_using_string("hello"), [FIRST]);
    let index = XrefIndex::build(image);
    assert_eq!(index.callers_of(image, MTEXT), [SECOND]);
    assert_eq!(index.functions_referencing(image, MCONST), [SECOND]);

    let table = image.str_table();
    assert_eq!(table, [StrRef { text: MCSTRING, length: 5, pointer: MCONST }]);
    assert_eq!(image.str_text(&table[0]), Some("hello"));
}

#[test]
fn a_thin_file_reads_its_sections_and_function_starts() {
    let bytes = x86().file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!(image.image_base, VMBASE);
    check(&image);
}

#[test]
fn a_mapped_image_reads_the_same() {
    let bytes = x86().mapped();
    let image = Image::parse(&bytes, Layout::Mapped).unwrap();
    assert_eq!(image.image_base, bytes.as_ptr() as u64);
    check(&image);
}

#[test]
fn a_universal_binary_gives_the_slice_asked_for() {
    let mut arm = MachO::new(CPU_ARM64);
    arm.text = [0xd503201fu32.to_le_bytes(), 0xd65f03c0u32.to_le_bytes()].concat();
    arm.starts = vec![0];
    let bytes = build::universal(&[(CPU_X86_64, x86().file()), (CPU_ARM64, arm.file())]);

    check(&Image::parse(&bytes, Layout::File).unwrap());
    check(&Image::parse_for(&bytes, Layout::File, Arch::X86_64).unwrap());
    let image = Image::parse_for(&bytes, Layout::File, Arch::Aarch64).unwrap();
    assert_eq!(image.arch(), Arch::Aarch64);
    assert_eq!(image.function_containing(MTEXT + 4), Some(Function { begin: MTEXT, end: MTEXT + 8, guessed: false }));

    let only_x86 = build::universal(&[(CPU_X86_64, x86().file())]);
    assert_eq!(Image::parse_for(&only_x86, Layout::File, Arch::Aarch64).err(), Some(Error::MissingArch(Arch::Aarch64)));
    let thin = x86().file();
    assert_eq!(Image::parse_for(&thin, Layout::File, Arch::Aarch64).err(), Some(Error::MissingArch(Arch::Aarch64)));
    assert!(Image::parse(&bytes, Layout::Mapped).is_err(), "a universal binary is never mapped");
}

#[test]
fn other_mach_os_are_refused() {
    let mut bytes = x86().file();
    bytes[4..8].copy_from_slice(&7u32.to_le_bytes());
    assert_eq!(Image::parse(&bytes, Layout::File).err(), Some(Error::UnsupportedMachine(7)));
    let bytes = x86().file();
    assert_eq!(Image::parse(&bytes[..0x40], Layout::File).err(), Some(Error::Truncated("load commands")));
}

#[test]
fn chained_fixups_are_decoded_in_the_file() {
    // DYLD_CHAINED_PTR_ARM64E, _64, _64_OFFSET and _ARM64E_USERLAND24
    for format in [1, 2, 6, 12] {
        let mut macho = x86();
        macho.data.extend_from_slice(&[0; 16]);
        macho.data[24] = 3;
        macho.binds = vec![16];
        macho.chained = Some(format);
        let bytes = macho.file();
        let image = Image::parse(&bytes, Layout::File).unwrap();
        assert_ne!(bytes[0x1000..0x1008], (VMBASE + u64::from(MCSTRING)).to_le_bytes(), "the file holds a chain entry");
        assert_eq!(image.pointer(MCONST), Some(VMBASE + u64::from(MCSTRING)), "format {format}");
        assert_eq!(image.pointer(MCONST + 16), Some(0), "a bind isn't an address");
        check(&image);

        let mapped = macho.mapped();
        check(&Image::parse(&mapped, Layout::Mapped).unwrap());
    }
}

#[test]
fn damaged_files_are_read_without_panicking() {
    let mut macho = x86();
    macho.chained = Some(2);
    let bytes = macho.file();
    for cut in 0..bytes.len() {
        _ = Image::parse(&bytes[..cut], Layout::File);
    }
    // The load commands, then the function starts and chained fixups
    for at in (0..0x300).chain(0x2000..bytes.len()) {
        for value in [0x00, 0x01, 0x7f, 0x80, 0xff] {
            let mut bad = bytes.clone();
            bad[at] = value;
            if let Ok(image) = Image::parse(&bad, Layout::File) {
                image.str_table();
                image.function_containing(MTEXT + 0x10);
                XrefIndex::build(&image);
            }
        }
    }
}
