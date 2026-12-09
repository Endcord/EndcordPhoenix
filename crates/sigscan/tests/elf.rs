//! ELF images built byte by byte: sections or segments, function bounds from the unwind tables, and the lookups that
//! sit on top of them.

mod build;

use build::{DATA, EM_AARCH64, EM_X86_64, Elf, RODATA, TEXT};
use endcord_sigscan::{Arch, Error, Format, Function, Image, Layout, StrRef, XrefIndex};

/// Two functions: `first` loads "hello" from rodata; `second` calls `first` and loads the `&str` pair in data.
fn x86() -> Elf {
    let mut elf = Elf::new(EM_X86_64);
    elf.rodata = b"hello world\0".to_vec();
    elf.text = build::x86_functions(TEXT, RODATA, DATA);
    elf.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    elf.functions = vec![(0, 0x20), (0x20, 0x20)];
    elf
}

const FIRST: Function = Function { begin: TEXT, end: TEXT + 0x20, guessed: false };
const SECOND: Function = Function { begin: TEXT + 0x20, end: TEXT + 0x40, guessed: false };

fn check_functions(image: &Image<'_>) {
    assert_eq!(image.function_count(), 2);
    assert_eq!(image.function_containing(TEXT + 5), Some(FIRST));
    assert_eq!(image.function_containing(TEXT + 0x3f), Some(SECOND));
    assert_eq!(image.functions_using_string("hello"), [FIRST]);
    assert_eq!(image.callers_of(TEXT), [SECOND]);
    let index = XrefIndex::build(image);
    assert_eq!(index.functions_using_string(image, "hello"), [FIRST]);
    assert_eq!(index.callers_of(image, TEXT), [SECOND]);
    assert_eq!(index.functions_referencing(image, DATA), [SECOND]);
}

#[test]
fn a_read_too_long_for_any_section_is_none_not_a_panic() {
    let bytes = x86().file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!(image.read(TEXT, usize::MAX), None);
    assert_eq!(image.read(TEXT + 1, usize::MAX - 1), None);
}

#[test]
fn a_pie_reads_from_its_section_headers() {
    let bytes = x86().file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!((image.format(), image.arch(), image.image_base), (Format::Elf, Arch::X86_64, 0));
    let names: Vec<&str> = image.sections.iter().map(|section| section.name.as_str()).collect();
    assert_eq!(names, [".rodata", ".eh_frame_hdr", ".eh_frame", ".text", ".data.rel.ro", ".dynamic", ".bss"]);
    let section = |name: &str| image.sections.iter().find(|section| section.name == name).unwrap();
    assert!(section(".text").is_code());
    assert!(section(".rodata").is_constant_data());
    assert!(!section(".data.rel.ro").is_code() && !section(".data.rel.ro").is_constant_data());
    assert!(section(".bss").data.is_empty(), "nothing of .bss is in the file");
    assert_eq!(image.find_string("world"), [RODATA + 6]);
    assert_eq!(image.read(TEXT, 3), Some(&[0x48, 0x8d, 0x05][..]));
    check_functions(&image);
}

#[test]
fn a_mapped_pie_reads_from_its_segments() {
    let mut elf = x86();
    elf.relative = vec![(0, RODATA)];
    let bytes = elf.mapped();
    let image = Image::parse(&bytes, Layout::Mapped).unwrap();
    assert_eq!(image.image_base, bytes.as_ptr() as u64);
    assert_eq!(image.sections.len(), 3);
    assert!(image.sections[0].is_constant_data() && image.sections[1].is_code());
    assert!(!image.sections[2].is_code() && !image.sections[2].is_constant_data());
    // 16 bytes of data, four dynamic entries and 0x100 of .bss
    assert_eq!(image.sections[2].data.len(), 16 + 64 + 0x100, "a mapped segment includes its .bss");
    check_functions(&image);
    let table = image.str_table();
    assert!(table.contains(&StrRef { text: RODATA, length: 5, pointer: DATA }), "{table:?}");
}

#[test]
fn without_section_headers_the_segments_stand_in() {
    let mut elf = x86();
    elf.section_headers = false;
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    let names: Vec<&str> = image.sections.iter().map(|section| section.name.as_str()).collect();
    assert_eq!(names, ["segment 0", "segment 1", "segment 2"]);
    assert_eq!(image.sections[1].rva, TEXT);
    check_functions(&image);
}

#[test]
fn without_eh_frame_hdr_eh_frame_is_scanned() {
    let mut elf = x86();
    elf.eh_frame_hdr = false;
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    check_functions(&image);
}

#[test]
fn a_position_dependent_executable_holds_absolute_pointers() {
    let mut elf = x86();
    elf.base = 0x40_0000;
    elf.data[..8].copy_from_slice(&(0x40_0000u64 + u64::from(RODATA)).to_le_bytes());
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!(image.image_base, 0x40_0000);
    check_functions(&image);
    let table = image.str_table();
    assert_eq!(table, [StrRef { text: RODATA, length: 5, pointer: DATA }]);
    assert_eq!(image.str_text(&table[0]), Some("hello"));
}

#[test]
fn aarch64_is_read_too() {
    let mut elf = Elf::new(EM_AARCH64);
    elf.text = [0xd503201fu32.to_le_bytes(), 0xd65f03c0u32.to_le_bytes()].concat();
    elf.functions = vec![(0, 8)];
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();
    assert_eq!(image.arch(), Arch::Aarch64);
    assert_eq!(image.function_containing(TEXT + 4), Some(Function { begin: TEXT, end: TEXT + 8, guessed: false }));
    assert_eq!(image.function_containing(TEXT + 8), None, "no guessing outside the tables on AArch64");
}

#[test]
fn other_elves_are_refused() {
    let bytes = x86().file();
    let mut bad = bytes.clone();
    bad[4] = 1;
    assert_eq!(Image::parse(&bad, Layout::File).err(), Some(Error::Malformed("not a 64-bit ELF")));
    let mut bad = bytes.clone();
    bad[5] = 2;
    assert_eq!(Image::parse(&bad, Layout::File).err(), Some(Error::Malformed("not a little-endian ELF")));
    let mut bad = bytes.clone();
    bad[18] = 3;
    assert_eq!(Image::parse(&bad, Layout::File).err(), Some(Error::UnsupportedMachine(3)));
    assert_eq!(Image::parse(&bytes[..0x80], Layout::File).err(), Some(Error::Truncated("program headers")));
}

#[test]
fn a_pie_file_has_its_relative_relocations_applied() {
    let mut elf = x86();
    elf.relative = vec![(0, RODATA)];
    for headers in [true, false] {
        elf.section_headers = headers;
        let bytes = elf.file();
        let image = Image::parse(&bytes, Layout::File).unwrap();
        assert_eq!(&bytes[0x2000..0x2008], &[0; 8], "the file holds no address there");
        assert_eq!(image.pointer(DATA), Some(u64::from(RODATA)));
        assert_eq!(image.pointer(DATA + 8), Some(5), "the length isn't relocated");
        // The relocations and the dynamic table hold addresses too, each followed by a small number
        let table: Vec<StrRef> = image.str_table().into_iter().filter(|entry| (DATA..DATA + 16).contains(&entry.pointer)).collect();
        assert_eq!(table, [StrRef { text: RODATA, length: 5, pointer: DATA }]);
    }
}

#[test]
fn damaged_files_are_read_without_panicking() {
    let mut elf = x86();
    elf.relative = vec![(0, RODATA)];
    let bytes = elf.file();
    for cut in 0..bytes.len() {
        _ = Image::parse(&bytes[..cut], Layout::File);
    }
    // Headers, relocations and unwind tables, then the section headers at the end
    for at in (0..0x400).chain(bytes.len() - 0x300..bytes.len()) {
        for value in [0x00, 0x01, 0x7f, 0x80, 0xff] {
            let mut bad = bytes.clone();
            bad[at] = value;
            if let Ok(image) = Image::parse(&bad, Layout::File) {
                image.str_table();
                image.function_containing(TEXT + 0x10);
                XrefIndex::build(&image);
            }
        }
    }
}
