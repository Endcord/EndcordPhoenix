//! Just enough PE32+ to find sections and function bounds, from a file on disk or an image mapped in memory.

use crate::image::{Arch, Error, Format, Image, Layout, RuntimeFunction, Section, u16_at, u32_at};

const UNW_FLAG_CHAININFO: u8 = 0x4;

pub(crate) fn parse(bytes: &[u8], layout: Layout) -> Result<Image<'_>, Error> {
    if bytes.get(..2) != Some(b"MZ") {
        return Err(Error::NotPe("no MZ header"));
    }
    let pe = u32_at(bytes, 0x3c, "DOS header")? as usize;
    if bytes.get(pe..pe + 4) != Some(b"PE\0\0") {
        return Err(Error::NotPe("no PE signature"));
    }
    let machine = u16_at(bytes, pe + 4, "COFF header")?;
    if machine != 0x8664 {
        return Err(Error::NotX64(machine));
    }
    let section_count = u16_at(bytes, pe + 6, "COFF header")? as usize;
    let optional_size = u16_at(bytes, pe + 20, "COFF header")? as usize;
    let optional = pe + 24;
    if u16_at(bytes, optional, "optional header")? != 0x20b {
        return Err(Error::NotPe("not PE32+"));
    }
    let image_base = bytes.get(optional + 24..optional + 32).ok_or(Error::Truncated("optional header"))?;
    let image_base = u64::from_le_bytes(image_base.try_into().expect("8 bytes"));
    let directories = u32_at(bytes, optional + 108, "optional header")? as usize;

    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let header = optional + optional_size + index * 40;
        let raw_name = bytes.get(header..header + 8).ok_or(Error::Truncated("section table"))?;
        let name = String::from_utf8_lossy(raw_name).trim_end_matches('\0').to_owned();
        let virtual_size = u32_at(bytes, header + 8, "section table")? as usize;
        let rva = u32_at(bytes, header + 12, "section table")?;
        let raw_size = u32_at(bytes, header + 16, "section table")? as usize;
        let raw_pointer = u32_at(bytes, header + 20, "section table")? as usize;
        let characteristics = u32_at(bytes, header + 36, "section table")?;
        let mapped_size = if virtual_size == 0 { raw_size } else { virtual_size };
        let (start, length) = match layout {
            Layout::File => (raw_pointer, raw_size.min(mapped_size)),
            Layout::Mapped => (rva as usize, mapped_size),
        };
        let data = bytes.get(start..start + length).ok_or(Error::Truncated("section data"))?;
        // A section that would run past 4 GiB of RVAs makes every `rva + offset` overflow, so it's left out
        if u32::try_from(data.len()).ok().and_then(|len| rva.checked_add(len)).is_none() {
            continue;
        }
        sections.push(Section { name, rva, data, characteristics });
    }

    let mut image = Image { image_base, sections, functions: Vec::new(), format: Format::Pe, arch: Arch::X86_64, pointers: Vec::new() };
    if directories > 3 {
        let exception_rva = u32_at(bytes, optional + 112 + 3 * 8, "data directories")?;
        let exception_size = u32_at(bytes, optional + 112 + 3 * 8 + 4, "data directories")? as usize;
        if let Some(table) = image.read(exception_rva, exception_size) {
            image.functions = table
                .as_chunks::<12>()
                .0
                .iter()
                .map(|entry| RuntimeFunction {
                    begin: u32::from_le_bytes(entry[0..4].try_into().expect("4 bytes")),
                    end: u32::from_le_bytes(entry[4..8].try_into().expect("4 bytes")),
                    unwind: u32::from_le_bytes(entry[8..12].try_into().expect("4 bytes")),
                })
                .collect();
        }
    }
    Ok(image)
}

/// The entry a chunk's unwind info chains to, if it does
pub(crate) fn chained_parent(image: &Image<'_>, entry: RuntimeFunction) -> Option<RuntimeFunction> {
    if image.format != Format::Pe {
        return None;
    }
    let header = image.read(entry.unwind, 4)?;
    if (header[0] >> 3) & UNW_FLAG_CHAININFO == 0 {
        return None;
    }
    let codes = (header[2] as u32 + 1) & !1;
    let parent = image.read(entry.unwind + 4 + codes * 2, 12)?;
    Some(RuntimeFunction {
        begin: u32::from_le_bytes(parent[0..4].try_into().ok()?),
        end: u32::from_le_bytes(parent[4..8].try_into().ok()?),
        unwind: u32::from_le_bytes(parent[8..12].try_into().ok()?),
    })
}
