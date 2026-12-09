//! Images built byte by byte for the format tests. Each test file uses part of this.
#![allow(dead_code)]

pub const EM_X86_64: u16 = 62;
pub const EM_AARCH64: u16 = 183;

/// Where an `Elf` puts its parts, as RVAs. The file keeps them a page apart, so file offsets differ from RVAs past
/// the first page.
pub const RODATA: u32 = 0x200;
pub const TEXT: u32 = 0x11000;
pub const DATA: u32 = 0x22000;
const BSS: u32 = 0x100;

fn align(bytes: &mut Vec<u8>, to: usize) {
    bytes.resize(bytes.len().next_multiple_of(to), 0);
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

/// A three-segment ELF (R with headers and rodata, R-X text, RW data) with unwind tables for `functions`
pub struct Elf {
    pub machine: u16,
    /// 0 makes a PIE (ET_DYN); anything else an ET_EXEC linked there
    pub base: u64,
    pub rodata: Vec<u8>,
    pub text: Vec<u8>,
    pub data: Vec<u8>,
    /// (offset in text, length) of each function the unwind tables describe
    pub functions: Vec<(u32, u32)>,
    /// (offset in data, RVA): a pointer to the RVA that a RELATIVE relocation writes at load time
    pub relative: Vec<(u32, u32)>,
    pub section_headers: bool,
    pub eh_frame_hdr: bool,
}

/// The parts of the first segment past the rodata, as RVAs
struct Parts {
    rela: usize,
    hdr: usize,
    eh_frame: usize,
    end: usize,
}

impl Elf {
    pub fn new(machine: u16) -> Self {
        Elf {
            machine,
            base: 0,
            rodata: Vec::new(),
            text: Vec::new(),
            data: Vec::new(),
            functions: Vec::new(),
            relative: Vec::new(),
            section_headers: true,
            eh_frame_hdr: true,
        }
    }

    fn relocation_type(&self) -> u64 {
        if self.machine == EM_AARCH64 { 1027 } else { 8 }
    }

    /// The first segment: headers, rodata, relocations and unwind tables
    fn first(&self) -> (Vec<u8>, Parts) {
        let mut out = vec![0u8; RODATA as usize];
        out.extend_from_slice(&self.rodata);
        align(&mut out, 8);
        let rela = out.len();
        for &(offset, rva) in &self.relative {
            out.extend_from_slice(&(self.base + u64::from(DATA + offset)).to_le_bytes());
            out.extend_from_slice(&self.relocation_type().to_le_bytes());
            out.extend_from_slice(&(self.base + u64::from(rva)).to_le_bytes());
        }

        let mut functions = self.functions.clone();
        functions.sort();
        let hdr = out.len().next_multiple_of(4);
        let hdr_size = if self.eh_frame_hdr { 12 + 8 * functions.len() } else { 0 };
        let eh_frame = (hdr + hdr_size).next_multiple_of(8);
        out.resize(eh_frame, 0);

        // CIE: version 1, "zR", code align 1, data align -8, return address register, FDE addresses pc-relative sdata4
        let return_register = if self.machine == EM_AARCH64 { 30 } else { 16 };
        let cie_body = [0, 0, 0, 0, 1, b'z', b'R', 0, 1, 0x78, return_register, 1, 0x1b, 0, 0, 0];
        out.extend_from_slice(&(cie_body.len() as u32).to_le_bytes());
        out.extend_from_slice(&cie_body);
        let mut fdes = Vec::new();
        for &(offset, length) in &functions {
            let fde = out.len();
            fdes.push(fde);
            out.extend_from_slice(&16u32.to_le_bytes());
            out.extend_from_slice(&((fde + 4 - eh_frame) as u32).to_le_bytes());
            out.extend_from_slice(&((TEXT + offset) as i32 - (fde + 8) as i32).to_le_bytes());
            out.extend_from_slice(&length.to_le_bytes());
            out.extend_from_slice(&[0, 0, 0, 0]);
        }
        out.extend_from_slice(&0u32.to_le_bytes());

        if self.eh_frame_hdr {
            let mut table = vec![1, 0x1b, 0x03, 0x3b];
            table.extend_from_slice(&((eh_frame as i32) - (hdr as i32 + 4)).to_le_bytes());
            table.extend_from_slice(&(functions.len() as u32).to_le_bytes());
            for (&(offset, _), &fde) in functions.iter().zip(&fdes) {
                table.extend_from_slice(&((TEXT + offset) as i32 - hdr as i32).to_le_bytes());
                table.extend_from_slice(&(fde as i32 - hdr as i32).to_le_bytes());
            }
            put(&mut out, hdr, &table);
        }
        let end = out.len();
        assert!(end <= 0x1000, "the first segment outgrew its page");
        (out, Parts { rela, hdr, eh_frame, end })
    }

    /// The data segment: `data`, then the dynamic table
    fn third(&self, rela: usize) -> (Vec<u8>, usize) {
        let mut out = self.data.clone();
        align(&mut out, 8);
        let dynamic = out.len();
        if !self.relative.is_empty() {
            for (tag, value) in [(7u64, self.base + rela as u64), (8, 24 * self.relative.len() as u64), (9, 24)] {
                out.extend_from_slice(&tag.to_le_bytes());
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.extend_from_slice(&[0; 16]);
        assert!(out.len() <= 0x1000, "the data segment outgrew its page");
        (out, dynamic)
    }

    pub fn file(&self) -> Vec<u8> {
        let (first, parts) = self.first();
        let (third, dynamic) = self.third(parts.rela);
        assert!(self.text.len() <= 0x1000, "the text outgrew its page");

        let mut out = first;
        out.resize(0x1000, 0);
        out.extend_from_slice(&self.text);
        out.resize(0x2000, 0);
        out.extend_from_slice(&third);

        let mut sections: Vec<(&str, u32, u64, usize, usize, usize)> = Vec::new();
        if self.section_headers {
            // name, type, flags, RVA, file offset, size
            sections.push((".rodata", 1, 2, RODATA as usize, RODATA as usize, self.rodata.len()));
            if !self.relative.is_empty() {
                sections.push((".rela.dyn", 4, 2, parts.rela, parts.rela, 24 * self.relative.len()));
            }
            if self.eh_frame_hdr {
                sections.push((".eh_frame_hdr", 1, 2, parts.hdr, parts.hdr, parts.eh_frame - parts.hdr));
            }
            sections.push((".eh_frame", 1, 2, parts.eh_frame, parts.eh_frame, parts.end - parts.eh_frame));
            sections.push((".text", 1, 6, TEXT as usize, 0x1000, self.text.len()));
            sections.push((".data.rel.ro", 1, 3, DATA as usize, 0x2000, self.data.len()));
            sections.push((".dynamic", 6, 3, DATA as usize + dynamic, 0x2000 + dynamic, third.len() - dynamic));
            sections.push((".bss", 8, 3, DATA as usize + third.len(), 0, BSS as usize));
            sections.push((".comment", 1, 0, 0, 0, 0));
        }
        let mut names = vec![0u8];
        let mut name_at = Vec::new();
        for name in sections.iter().map(|section| section.0).chain([".shstrtab"]) {
            name_at.push(names.len() as u32);
            names.extend_from_slice(name.as_bytes());
            names.push(0);
        }
        let names_offset = out.len();
        out.extend_from_slice(&names);
        align(&mut out, 8);
        let shoff = out.len();
        if self.section_headers {
            out.extend_from_slice(&[0; 64]);
            for (index, &(_, kind, flags, rva, offset, size)) in sections.iter().enumerate() {
                let address = if flags & 2 != 0 { self.base + rva as u64 } else { 0 };
                out.extend_from_slice(&section_header(name_at[index], kind, flags, address, offset as u64, size as u64));
            }
            out.extend_from_slice(&section_header(name_at[sections.len()], 3, 0, 0, names_offset as u64, names.len() as u64));
        }

        let kind: u16 = if self.base == 0 { 3 } else { 2 };
        let mut header = Vec::new();
        header.extend_from_slice(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0");
        header.extend_from_slice(&kind.to_le_bytes());
        header.extend_from_slice(&self.machine.to_le_bytes());
        header.extend_from_slice(&1u32.to_le_bytes());
        header.extend_from_slice(&(self.base + TEXT as u64).to_le_bytes());
        header.extend_from_slice(&64u64.to_le_bytes());
        header.extend_from_slice(&(if self.section_headers { shoff as u64 } else { 0 }).to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes());
        let section_count = if self.section_headers { sections.len() as u16 + 2 } else { 0 };
        let names_index = if self.section_headers { sections.len() as u16 + 1 } else { 0 };
        for value in [64u16, 56, 5, 64, section_count, names_index] {
            header.extend_from_slice(&value.to_le_bytes());
        }
        put(&mut out, 0, &header);

        let (hdr_type, hdr_size) = if self.eh_frame_hdr { (0x6474_e550, parts.eh_frame - parts.hdr) } else { (0, 0) };
        let segments = [
            (1, 4, 0, 0, parts.end, parts.end),
            (1, 5, 0x1000, TEXT as usize, self.text.len(), self.text.len()),
            (1, 6, 0x2000, DATA as usize, third.len(), third.len() + BSS as usize),
            (2, 6, 0x2000 + dynamic, DATA as usize + dynamic, third.len() - dynamic, third.len() - dynamic),
            (hdr_type, 4, parts.hdr, parts.hdr, hdr_size, hdr_size),
        ];
        for (index, (kind, flags, offset, rva, filesz, memsz)) in segments.into_iter().enumerate() {
            let mut entry = Vec::new();
            entry.extend_from_slice(&(kind as u32).to_le_bytes());
            entry.extend_from_slice(&(flags as u32).to_le_bytes());
            entry.extend_from_slice(&(offset as u64).to_le_bytes());
            entry.extend_from_slice(&(self.base + rva as u64).to_le_bytes());
            entry.extend_from_slice(&(self.base + rva as u64).to_le_bytes());
            entry.extend_from_slice(&(filesz as u64).to_le_bytes());
            entry.extend_from_slice(&(memsz as u64).to_le_bytes());
            entry.extend_from_slice(&0x1000u64.to_le_bytes());
            put(&mut out, 64 + 56 * index, &entry);
        }
        out
    }

    /// The image as a loader maps it, relocated for wherever the returned buffer sits
    pub fn mapped(&self) -> Vec<u8> {
        let file = self.file();
        let (first, parts) = self.first();
        let (third, _) = self.third(parts.rela);
        let mut out = vec![0u8; DATA as usize + third.len() + BSS as usize];
        put(&mut out, 0, &file[..first.len()]);
        put(&mut out, TEXT as usize, &self.text);
        put(&mut out, DATA as usize, &third);
        let base = out.as_ptr() as u64;
        for &(offset, rva) in &self.relative {
            put(&mut out, (DATA + offset) as usize, &(base + u64::from(rva)).to_le_bytes());
        }
        out
    }
}

fn section_header(name: u32, kind: u32, flags: u64, address: u64, offset: u64, size: u64) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    for value in [flags, address, offset, size] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&1u64.to_le_bytes());
    out.extend_from_slice(&0u64.to_le_bytes());
    out
}

/// Two x86-64 functions, 0x20 bytes each, for code placed at `text`: the first loads the address of `string`, the
/// second calls the first and loads the address of `pair`.
pub fn x86_functions(text: u32, string: u32, pair: u32) -> Vec<u8> {
    let mut code = vec![0x48, 0x8d, 0x05];
    code.extend_from_slice(&((string as i32) - (text as i32 + 7)).to_le_bytes());
    code.push(0xc3);
    code.resize(0x20, 0xcc);
    code.push(0xe8);
    code.extend_from_slice(&(-0x25i32).to_le_bytes());
    code.extend_from_slice(&[0x48, 0x8d, 0x05]);
    code.extend_from_slice(&((pair as i32) - (text as i32 + 0x2c)).to_le_bytes());
    code.push(0xc3);
    code.resize(0x40, 0xcc);
    code
}

pub const CPU_X86_64: u32 = 0x0100_0007;
pub const CPU_ARM64: u32 = 0x0100_000c;
/// An executable's __TEXT vmaddr
pub const VMBASE: u64 = 0x1_0000_0000;
/// Where a `MachO` puts its sections, as RVAs. __DATA_CONST is at file offset 0x1000, so the file and the mapped
/// image differ there.
pub const MTEXT: u32 = 0x400;
pub const MCSTRING: u32 = 0x800;
pub const MCONST: u32 = 0x4000;
const LINKEDIT: u32 = 0x8000;

/// An executable with __text, __cstring and __DATA_CONST,__const, and LC_FUNCTION_STARTS for `starts`
pub struct MachO {
    pub cputype: u32,
    pub text: Vec<u8>,
    pub cstring: Vec<u8>,
    pub data: Vec<u8>,
    /// Offsets in `text` where functions start
    pub starts: Vec<u32>,
    /// (offset in data, RVA): a pointer to the RVA, written as its vmaddr unless `chained` says otherwise
    pub pointers: Vec<(u32, u32)>,
    /// Offsets in data of imports bound at load time, which only chained fixups write
    pub binds: Vec<u32>,
    /// The DYLD_CHAINED_PTR format to write `pointers` and `binds` in, with LC_DYLD_CHAINED_FIXUPS
    pub chained: Option<u16>,
}

/// A chained rebase or bind in `format`, `next` strides before the next one
fn chained(format: u16, rva: Option<u32>, next: u64) -> u64 {
    match (format, rva) {
        (2 | 6, None) => (1 << 63) | (next << 51),
        (2, Some(rva)) => (VMBASE + u64::from(rva)) | (next << 51),
        (6, Some(rva)) => u64::from(rva) | (next << 51),
        (_, None) => (1 << 62) | (next << 51),
        (1, Some(rva)) => (VMBASE + u64::from(rva)) | (next << 51),
        // Authenticated, key IA, no diversity: a 32-bit offset from the image
        (_, Some(rva)) => (1 << 63) | u64::from(rva) | (next << 51),
    }
}

impl MachO {
    pub fn new(cputype: u32) -> Self {
        MachO { cputype, text: Vec::new(), cstring: Vec::new(), data: Vec::new(), starts: Vec::new(), pointers: Vec::new(), binds: Vec::new(), chained: None }
    }

    fn function_starts(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut previous = 0;
        for &start in &self.starts {
            let mut delta = MTEXT + start - previous;
            previous = MTEXT + start;
            loop {
                let byte = (delta & 0x7f) as u8;
                delta >>= 7;
                out.push(if delta == 0 { byte } else { byte | 0x80 });
                if delta == 0 {
                    break;
                }
            }
        }
        out.push(0);
        align(&mut out, 8);
        out
    }

    /// LC_DYLD_CHAINED_FIXUPS' data: one chain through __DATA_CONST's first page
    fn fixups(&self, format: u16, first: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for value in [0u32, 32, 80, 80, 0, 1, 0, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        // Four segments, only __DATA_CONST (the third) with fixups, its starts 24 bytes in
        for value in [4u32, 0, 0, 24, 0, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&24u32.to_le_bytes());
        out.extend_from_slice(&0x1000u16.to_le_bytes());
        out.extend_from_slice(&format.to_le_bytes());
        out.extend_from_slice(&u64::from(MCONST).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(first as u16).to_le_bytes());
        align(&mut out, 8);
        out
    }

    /// __DATA_CONST,__const as it is in the file
    fn data_in_file(&self) -> Vec<u8> {
        let mut data = self.data.clone();
        let Some(format) = self.chained else {
            for &(offset, rva) in &self.pointers {
                put(&mut data, offset as usize, &(VMBASE + u64::from(rva)).to_le_bytes());
            }
            return data;
        };
        let stride = if matches!(format, 2 | 6) { 4 } else { 8 };
        let mut slots: Vec<(u32, Option<u32>)> = self.pointers.iter().map(|&(offset, rva)| (offset, Some(rva))).collect();
        slots.extend(self.binds.iter().map(|&offset| (offset, None)));
        slots.sort();
        for (index, &(offset, rva)) in slots.iter().enumerate() {
            let next = slots.get(index + 1).map_or(0, |&(next, _)| u64::from(next - offset) / stride);
            put(&mut data, offset as usize, &chained(format, rva, next).to_le_bytes());
        }
        data
    }

    pub fn file(&self) -> Vec<u8> {
        let mut linkedit = self.function_starts();
        let starts_size = linkedit.len();
        let first = self.pointers.iter().map(|&(offset, _)| offset).chain(self.binds.iter().copied()).min().unwrap_or(0);
        if let Some(format) = self.chained {
            linkedit.extend_from_slice(&self.fixups(format, first));
        }

        let mut commands = Vec::new();
        commands.extend_from_slice(&segment(b"__PAGEZERO", 0, VMBASE, 0, 0, 0, &[]));
        let text = [
            section(b"__text", b"__TEXT", VMBASE + u64::from(MTEXT), self.text.len(), MTEXT, 0x8000_0400),
            section(b"__cstring", b"__TEXT", VMBASE + u64::from(MCSTRING), self.cstring.len(), MCSTRING, 2),
        ];
        commands.extend_from_slice(&segment(b"__TEXT", VMBASE, 0x4000, 0, 0x1000, 5, &text));
        let constant = [section(b"__const", b"__DATA_CONST", VMBASE + u64::from(MCONST), self.data.len(), 0x1000, 0)];
        commands.extend_from_slice(&segment(b"__DATA_CONST", VMBASE + u64::from(MCONST), 0x4000, 0x1000, 0x1000, 3, &constant));
        commands.extend_from_slice(&segment(b"__LINKEDIT", VMBASE + u64::from(LINKEDIT), 0x4000, 0x2000, linkedit.len() as u64, 1, &[]));
        for value in [0x26u32, 16, 0x2000, starts_size as u32] {
            commands.extend_from_slice(&value.to_le_bytes());
        }
        let mut count = 5;
        if self.chained.is_some() {
            for value in [0x8000_0034u32, 16, 0x2000 + starts_size as u32, (linkedit.len() - starts_size) as u32] {
                commands.extend_from_slice(&value.to_le_bytes());
            }
            count += 1;
        }

        let mut out = Vec::new();
        let subtype: u32 = if self.cputype == CPU_X86_64 { 3 } else { 0 };
        for value in [0xfeed_facfu32, self.cputype, subtype, 2, count, commands.len() as u32, 0x20_0085, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&commands);
        assert!(out.len() <= MTEXT as usize, "the load commands run into __text");
        out.resize(MTEXT as usize, 0);
        out.extend_from_slice(&self.text);
        assert!(out.len() <= MCSTRING as usize, "__text runs into __cstring");
        out.resize(MCSTRING as usize, 0);
        out.extend_from_slice(&self.cstring);
        out.resize(0x1000, 0);
        out.extend_from_slice(&self.data_in_file());
        out.resize(0x2000, 0);
        out.extend_from_slice(&linkedit);
        out
    }

    /// The image as dyld maps it, with its pointers slid to wherever the returned buffer sits and its binds resolved
    pub fn mapped(&self) -> Vec<u8> {
        let file = self.file();
        let mut out = vec![0u8; LINKEDIT as usize + file.len() - 0x2000];
        put(&mut out, 0, &file[..0x1000]);
        put(&mut out, MCONST as usize, &file[0x1000..0x2000]);
        put(&mut out, LINKEDIT as usize, &file[0x2000..]);
        let base = out.as_ptr() as u64;
        for &(offset, rva) in &self.pointers {
            put(&mut out, (MCONST + offset) as usize, &(base + u64::from(rva)).to_le_bytes());
        }
        for &offset in &self.binds {
            put(&mut out, (MCONST + offset) as usize, &0x7fff_0000_1000u64.to_le_bytes());
        }
        out
    }
}

fn fixed<const N: usize>(name: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    out[..name.len()].copy_from_slice(name);
    out
}

fn section(name: &[u8], segment: &[u8], address: u64, size: usize, offset: u32, flags: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&fixed::<16>(name));
    out.extend_from_slice(&fixed::<16>(segment));
    out.extend_from_slice(&address.to_le_bytes());
    out.extend_from_slice(&(size as u64).to_le_bytes());
    for value in [offset, 4, 0, 0, flags, 0, 0, 0] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

fn segment(name: &[u8], vmaddr: u64, vmsize: u64, fileoff: u64, filesize: u64, protection: u32, sections: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0x19u32.to_le_bytes());
    out.extend_from_slice(&(72 + 80 * sections.len() as u32).to_le_bytes());
    out.extend_from_slice(&fixed::<16>(name));
    for value in [vmaddr, vmsize, fileoff, filesize] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for value in [protection, protection, sections.len() as u32, 0] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for section in sections {
        out.extend_from_slice(section);
    }
    out
}

/// A universal binary holding `slices`, each 0x1000-aligned
pub fn universal(slices: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0xcafe_babeu32.to_be_bytes());
    out.extend_from_slice(&(slices.len() as u32).to_be_bytes());
    let mut offset = 0x1000;
    for (cputype, slice) in slices {
        for value in [*cputype, 0, offset, slice.len() as u32, 12] {
            out.extend_from_slice(&value.to_be_bytes());
        }
        offset = (offset + slice.len() as u32).next_multiple_of(0x1000);
    }
    for (_, slice) in slices {
        out.resize(out.len().next_multiple_of(0x1000), 0);
        out.extend_from_slice(slice);
    }
    out
}
