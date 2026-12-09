//! 64-bit little-endian ELF for x86-64 and AArch64: sections, or the PT_LOAD segments when there are no section headers
//! (always so in a mapped image, which doesn't load them), and function bounds from the unwind tables.

use std::collections::HashMap;

use crate::image::{Arch, Cursor, Error, Format, Image, Layout, RuntimeFunction, Section, characteristics, range, u16_at, u32_at, u64_at};

const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_GNU_EH_FRAME: u32 = 0x6474_e550;
const PF_X: u32 = 1;
const PF_W: u32 = 2;
const SHT_NOBITS: u32 = 8;
const SHF_WRITE: u64 = 1;
const SHF_ALLOC: u64 = 2;
const SHF_EXECINSTR: u64 = 4;
const SHF_TLS: u64 = 0x400;
const EM_X86_64: u16 = 62;
const EM_AARCH64: u16 = 183;
const DT_NULL: u64 = 0;
const DT_RELA: u64 = 7;
const DT_RELASZ: u64 = 8;
const DT_RELAENT: u64 = 9;
const R_X86_64_RELATIVE: u32 = 8;
const R_AARCH64_RELATIVE: u32 = 1027;
const DW_EH_PE_OMIT: u8 = 0xff;
/// `.eh_frame_hdr` table entries as signed 4-byte offsets from the header, the only form its binary search table uses
const DW_EH_PE_DATAREL_SDATA4: u8 = 0x3b;

struct Segment {
    kind: u32,
    flags: u32,
    offset: u64,
    vaddr: u64,
    filesz: u64,
    memsz: u64,
}

pub(crate) fn parse(bytes: &[u8], layout: Layout) -> Result<Image<'_>, Error> {
    if bytes.get(4) != Some(&2) {
        return Err(Error::Malformed("not a 64-bit ELF"));
    }
    if bytes.get(5) != Some(&1) {
        return Err(Error::Malformed("not a little-endian ELF"));
    }
    let arch = match u16_at(bytes, 18, "ELF header")? {
        EM_X86_64 => Arch::X86_64,
        EM_AARCH64 => Arch::Aarch64,
        other => return Err(Error::UnsupportedMachine(other.into())),
    };
    let phoff = u64_at(bytes, 32, "ELF header")?;
    let shoff = u64_at(bytes, 40, "ELF header")?;
    let phentsize = u64::from(u16_at(bytes, 54, "ELF header")?);
    let phnum = u64::from(u16_at(bytes, 56, "ELF header")?);
    if phentsize < 56 {
        return Err(Error::Malformed("program headers under 56 bytes"));
    }

    let table = range(bytes, phoff, phentsize * phnum).ok_or(Error::Truncated("program headers"))?;
    let segments: Vec<Segment> = table
        .chunks_exact(phentsize as usize)
        .map(|header| Segment {
            kind: u32_at(header, 0, "").unwrap_or(0),
            flags: u32_at(header, 4, "").unwrap_or(0),
            offset: u64_at(header, 8, "").unwrap_or(0),
            vaddr: u64_at(header, 16, "").unwrap_or(0),
            filesz: u64_at(header, 32, "").unwrap_or(0),
            memsz: u64_at(header, 40, "").unwrap_or(0),
        })
        .collect();
    let loads: Vec<&Segment> = segments.iter().filter(|segment| segment.kind == PT_LOAD).collect();
    let base = loads.iter().map(|segment| segment.vaddr).min().ok_or(Error::Malformed("no PT_LOAD segment"))? & !0xfff;
    let rva = |vaddr: u64| vaddr.checked_sub(base).and_then(|offset| u32::try_from(offset).ok());

    let mut sections = match layout {
        Layout::File if shoff != 0 => section_headers(bytes, shoff, base)?,
        _ => Vec::new(),
    };
    if sections.is_empty() {
        // Without the headers, small numbers in data can't pass for pointers into them
        let headers = (phoff + phentsize * phnum).max(64);
        for (index, segment) in loads.iter().enumerate() {
            let skip = if segment.offset == 0 { headers.min(segment.filesz) } else { 0 };
            let at = segment.vaddr.checked_add(skip).and_then(rva).ok_or(Error::Malformed("a segment past 4 GiB"))?;
            let data = match layout {
                Layout::File => range(bytes, segment.offset + skip, segment.filesz - skip),
                Layout::Mapped => range(bytes, u64::from(at), segment.memsz.saturating_sub(skip)),
            };
            let data = data.ok_or(Error::Truncated("segment data"))?;
            let characteristics = characteristics(segment.flags & PF_X != 0, segment.flags & PF_W != 0);
            // A section that would run past 4 GiB of RVAs makes every `rva + offset` overflow, so it's left out
            if u32::try_from(data.len()).ok().and_then(|len| at.checked_add(len)).is_none() {
                continue;
            }
            sections.push(Section { name: format!("segment {index}"), rva: at, data, characteristics });
        }
    }

    let image_base = match layout {
        Layout::File => base,
        Layout::Mapped => bytes.as_ptr() as u64,
    };
    let mut image = Image { image_base, sections, functions: Vec::new(), format: Format::Elf, arch, pointers: Vec::new() };
    let eh_frame_hdr = segments.iter().find(|segment| segment.kind == PT_GNU_EH_FRAME).and_then(|segment| rva(segment.vaddr));
    let eh_frame = image.sections.iter().find(|section| section.name == ".eh_frame").map(|section| section.rva);
    image.functions = Unwind { image: &image, encodings: HashMap::new() }.functions(eh_frame_hdr, eh_frame);
    if layout == Layout::File
        && let Some(dynamic) = segments.iter().find(|segment| segment.kind == PT_DYNAMIC)
        && let Some(at) = rva(dynamic.vaddr)
    {
        image.pointers = relative_relocations(&image, at, dynamic.filesz);
    }
    Ok(image)
}

/// The RELATIVE relocations in the dynamic table's DT_RELA: each pointer's RVA and the address it gets. Packed forms
/// need nothing or aren't read: DT_RELR leaves the address in the file, and Android's APS2 (DT_ANDROID_RELA) is skipped.
fn relative_relocations(image: &Image<'_>, dynamic: u32, size: u64) -> Vec<(u32, u64)> {
    let relative = match image.arch {
        Arch::X86_64 => R_X86_64_RELATIVE,
        Arch::Aarch64 => R_AARCH64_RELATIVE,
    };
    let Some(table) = usize::try_from(size).ok().and_then(|size| image.read(dynamic, size)) else { return Vec::new() };
    let (mut rela, mut rela_size, mut entry_size) = (None, 0, 24);
    for entry in table.as_chunks::<16>().0 {
        let value = u64::from_le_bytes(entry[8..].try_into().expect("8 bytes"));
        match u64::from_le_bytes(entry[..8].try_into().expect("8 bytes")) {
            DT_NULL => break,
            DT_RELA => rela = Some(value),
            DT_RELASZ => rela_size = value,
            DT_RELAENT => entry_size = value,
            _ => {}
        }
    }
    let rva = |address: u64| address.checked_sub(image.image_base).and_then(|offset| u32::try_from(offset).ok());
    let entries = rela.and_then(rva).and_then(|at| image.read(at, usize::try_from(rela_size).ok()?));
    let (Some(entries), Ok(entry_size @ 24..)) = (entries, usize::try_from(entry_size)) else { return Vec::new() };
    let mut found: Vec<(u32, u64)> = entries
        .chunks_exact(entry_size)
        .filter(|entry| u64_at(entry, 8, "").is_ok_and(|info| info as u32 == relative))
        .filter_map(|entry| Some((rva(u64_at(entry, 0, "").ok()?)?, u64_at(entry, 16, "").ok()?)))
        .collect();
    found.sort_unstable();
    found.dedup_by_key(|&mut (at, _)| at);
    found
}

/// The allocated sections, named from the section name table
fn section_headers(bytes: &[u8], shoff: u64, base: u64) -> Result<Vec<Section<'_>>, Error> {
    let entry_size = u64::from(u16_at(bytes, 58, "ELF header")?);
    let mut count = u64::from(u16_at(bytes, 60, "ELF header")?);
    let mut names_index = u64::from(u16_at(bytes, 62, "ELF header")?);
    if entry_size < 64 {
        return Err(Error::Malformed("section headers under 64 bytes"));
    }
    let header = |index: u64| {
        let at = index.checked_mul(entry_size).and_then(|offset| offset.checked_add(shoff));
        at.and_then(|at| range(bytes, at, 64)).ok_or(Error::Truncated("section headers"))
    };
    // Past 0xff00 sections the counts move into section 0
    if count == 0 {
        count = u64_at(header(0)?, 32, "section headers")?;
    }
    if names_index == 0xffff {
        names_index = u32_at(header(0)?, 40, "section headers")?.into();
    }
    let names = header(names_index).ok().and_then(|names| range(bytes, u64_at(names, 24, "").ok()?, u64_at(names, 32, "").ok()?));

    let mut sections = Vec::new();
    for index in 1..count {
        let header = header(index)?;
        let name = u32_at(header, 0, "section headers")? as usize;
        let kind = u32_at(header, 4, "section headers")?;
        let flags = u64_at(header, 8, "section headers")?;
        let address = u64_at(header, 16, "section headers")?;
        let size = u64_at(header, 32, "section headers")?;
        // .tbss overlaps the sections after it
        if flags & SHF_ALLOC == 0 || size == 0 || (kind == SHT_NOBITS && flags & SHF_TLS != 0) {
            continue;
        }
        let Some(rva) = address.checked_sub(base).and_then(|offset| u32::try_from(offset).ok()) else { continue };
        let data = match kind {
            SHT_NOBITS => &[],
            _ => range(bytes, u64_at(header, 24, "section headers")?, size).ok_or(Error::Truncated("section data"))?,
        };
        let name = names.and_then(|names| names.get(name..)).and_then(|names| names.split(|&byte| byte == 0).next()).unwrap_or_default();
        let characteristics = characteristics(flags & SHF_EXECINSTR != 0, flags & SHF_WRITE != 0);
        // A section that would run past 4 GiB of RVAs makes every `rva + offset` overflow, so it's left out
        if u32::try_from(data.len()).ok().and_then(|len| rva.checked_add(len)).is_none() {
            continue;
        }
        sections.push(Section { name: String::from_utf8_lossy(name).into_owned(), rva, data, characteristics });
    }
    Ok(sections)
}

/// A value in one of DWARF's pointer encodings, by its low four bits
fn read_value(cursor: &mut Cursor<'_>, encoding: u8) -> Option<i64> {
    Some(match encoding & 0x0f {
        0x00 | 0x04 | 0x0c => cursor.u64()? as i64,
        0x01 => cursor.uleb()? as i64,
        0x02 => cursor.u16()?.into(),
        0x03 => cursor.u32()?.into(),
        0x09 => cursor.sleb()?,
        0x0a => (cursor.u16()? as i16).into(),
        0x0b => (cursor.u32()? as i32).into(),
        _ => return None,
    })
}

/// Reads the FDEs that `.eh_frame_hdr` lists, or every FDE in `.eh_frame`
struct Unwind<'i, 'a> {
    image: &'i Image<'a>,
    /// Each CIE's encoding for its FDEs' addresses, by RVA
    encodings: HashMap<u32, Option<u8>>,
}

impl Unwind<'_, '_> {
    fn functions(&mut self, hdr: Option<u32>, mut eh_frame: Option<u32>) -> Vec<RuntimeFunction> {
        let mut found = Vec::new();
        if let Some(hdr) = hdr
            && let Some(data) = self.image.tail(hdr)
            && data.len() >= 4
            && data[0] == 1
        {
            let (pointer, count, table) = (data[1], data[2], data[3]);
            let mut cursor = Cursor { data, at: 4 };
            if let Some(frame) = self.address(&mut cursor, pointer, hdr, hdr) {
                eh_frame = Some(frame);
            }
            let count = if count == DW_EH_PE_OMIT || table != DW_EH_PE_DATAREL_SDATA4 { None } else { read_value(&mut cursor, count) };
            for _ in 0..count.unwrap_or(0) {
                let (Some(_), Some(fde)) = (cursor.u32(), cursor.u32()) else { break };
                if let Some(bounds) = u32::try_from(i64::from(hdr) + i64::from(fde as i32)).ok().and_then(|fde| self.fde(fde)) {
                    found.push(bounds);
                }
            }
        }
        if found.is_empty()
            && let Some(frame) = eh_frame
        {
            self.scan(frame, &mut found);
        }
        found.sort_unstable();
        found.dedup_by_key(|bounds| bounds.0);
        found.into_iter().map(|(begin, end)| RuntimeFunction { begin, end, unwind: 0 }).collect()
    }

    /// Every record from `frame` to the zero terminator or the end of its section
    fn scan(&mut self, frame: u32, found: &mut Vec<(u32, u32)>) {
        let Some(data) = self.image.tail(frame) else { return };
        let mut at = 0usize;
        loop {
            let mut cursor = Cursor { data, at };
            let length = match cursor.u32() {
                None | Some(0) => break,
                Some(0xffff_ffff) => cursor.u64(),
                Some(length) => Some(length.into()),
            };
            let Some(next) = length.and_then(|length| usize::try_from(length).ok()).and_then(|length| cursor.at.checked_add(length)) else { break };
            if let Some(bounds) = self.fde(frame + at as u32) {
                found.push(bounds);
            }
            at = next;
        }
    }

    /// An encoded address as an RVA. `field` is the RVA of `cursor.data[0]`.
    fn address(&self, cursor: &mut Cursor<'_>, encoding: u8, field: u32, datarel: u32) -> Option<u32> {
        let here = i64::from(field) + cursor.at as i64;
        let value = read_value(cursor, encoding)?;
        let rva = match encoding & 0xf0 {
            0x00 => value.wrapping_sub(self.image.image_base as i64),
            0x10 => here.checked_add(value)?,
            0x30 => i64::from(datarel).checked_add(value)?,
            _ => return None,
        };
        u32::try_from(rva).ok()
    }

    /// The bounds an FDE covers. None for a CIE or anything unreadable.
    fn fde(&mut self, rva: u32) -> Option<(u32, u32)> {
        let mut cursor = Cursor::new(self.image.tail(rva)?);
        if cursor.u32()? == 0xffff_ffff {
            cursor.u64()?;
        }
        let id_at = rva + cursor.at as u32;
        let id = cursor.u32()?;
        if id == 0 {
            return None;
        }
        let cie = id_at.checked_sub(id)?;
        let encoding = *self.encodings.entry(cie).or_insert_with(|| cie_encoding(self.image, cie));
        let encoding = encoding?;
        let begin = self.address(&mut cursor, encoding, rva, 0)?;
        let length = read_value(&mut cursor, encoding & 0x0f)?;
        let end = u32::try_from(i64::from(begin).checked_add(length)?).ok()?;
        (end > begin).then_some((begin, end))
    }
}

/// The encoding a CIE's FDEs use for their start address: its 'R' augmentation, or an absolute pointer without one
fn cie_encoding(image: &Image<'_>, rva: u32) -> Option<u8> {
    let mut cursor = Cursor::new(image.tail(rva)?);
    if cursor.u32()? == 0xffff_ffff {
        cursor.u64()?;
    }
    if cursor.u32()? != 0 {
        return None;
    }
    let version = cursor.u8()?;
    let augmentation = cursor.cstr()?;
    if augmentation.starts_with(b"eh") {
        cursor.u64()?;
    }
    cursor.uleb()?;
    cursor.sleb()?;
    if version == 1 {
        cursor.u8()?;
    } else {
        cursor.uleb()?;
    }
    let Some(letters) = augmentation.strip_prefix(b"z") else { return Some(0) };
    cursor.uleb()?;
    for letter in letters {
        match letter {
            b'R' => return cursor.u8(),
            b'L' => _ = cursor.u8()?,
            b'P' => {
                let encoding = cursor.u8()?;
                read_value(&mut cursor, encoding)?;
            }
            b'S' | b'B' | b'G' => {}
            _ => return None,
        }
    }
    Some(0)
}
