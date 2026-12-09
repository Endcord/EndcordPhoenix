//! 64-bit Mach-O for x86-64 and arm64, thin or one slice of a universal binary: sections, and function bounds from
//! LC_FUNCTION_STARTS, each function ending where the next starts.

use crate::image::{Arch, Cursor, Error, Format, Image, Layout, RuntimeFunction, Section, characteristics, range, u32_at, u64_at};

const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const LC_SEGMENT_64: u32 = 0x19;
const LC_FUNCTION_STARTS: u32 = 0x26;
const S_ATTR_PURE_INSTRUCTIONS: u32 = 0x8000_0000;
const S_ATTR_SOME_INSTRUCTIONS: u32 = 0x400;
const S_ZEROFILL: u32 = 0x1;
const S_GB_ZEROFILL: u32 = 0xc;
const S_THREAD_LOCAL_ZEROFILL: u32 = 0x12;
const VM_PROT_WRITE: u32 = 2;

pub(crate) fn arch(cputype: u32) -> Result<Arch, Error> {
    match cputype {
        CPU_TYPE_X86_64 => Ok(Arch::X86_64),
        CPU_TYPE_ARM64 => Ok(Arch::Aarch64),
        other => Err(Error::UnsupportedMachine(other)),
    }
}

fn be32(bytes: &[u8], at: usize) -> Result<u32, Error> {
    bytes.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().expect("4 bytes"))).ok_or(Error::Truncated("universal header"))
}

/// The slice of a universal binary for `want`, or its first one
pub(crate) fn parse_universal(bytes: &[u8], layout: Layout, want: Option<Arch>) -> Result<Image<'_>, Error> {
    if layout == Layout::Mapped {
        return Err(Error::Malformed("a universal binary is never mapped whole"));
    }
    let wide = be32(bytes, 0)? == 0xcafe_babf;
    let count = be32(bytes, 4)? as usize;
    let entry_size = if wide { 32 } else { 20 };
    for index in 0..count {
        let entry = 8 + index * entry_size;
        let cputype = be32(bytes, entry)?;
        let (offset, size) = if wide {
            let high = |at| Ok::<u64, Error>((u64::from(be32(bytes, at)?) << 32) | u64::from(be32(bytes, at + 4)?));
            (high(entry + 8)?, high(entry + 16)?)
        } else {
            (u64::from(be32(bytes, entry + 8)?), u64::from(be32(bytes, entry + 12)?))
        };
        if want.is_some_and(|want| arch(cputype).ok() != Some(want)) {
            continue;
        }
        let start = usize::try_from(offset).map_err(|_| Error::Truncated("universal slice"))?;
        let end = usize::try_from(size).ok().and_then(|size| start.checked_add(size));
        let slice = end.and_then(|end| bytes.get(start..end)).ok_or(Error::Truncated("universal slice"))?;
        return parse(slice, Layout::File);
    }
    match want {
        Some(arch) => Err(Error::MissingArch(arch)),
        None => Err(Error::Malformed("an empty universal binary")),
    }
}

struct Segment {
    name: [u8; 16],
    vmaddr: u64,
    fileoff: u64,
    filesize: u64,
}

pub(crate) fn parse(bytes: &[u8], layout: Layout) -> Result<Image<'_>, Error> {
    let arch = arch(u32_at(bytes, 4, "Mach-O header")?)?;
    let count = u32_at(bytes, 16, "Mach-O header")?;
    let size = u32_at(bytes, 20, "Mach-O header")? as usize;
    let commands = bytes.get(32..32 + size).ok_or(Error::Truncated("load commands"))?;

    let mut segments = Vec::new();
    // (segment index, section header)
    let mut headers = Vec::new();
    let mut function_starts = None;
    let mut at = 0usize;
    for _ in 0..count {
        let command = u32_at(commands, at, "load commands")?;
        let length = u32_at(commands, at + 4, "load commands")? as usize;
        let body = commands.get(at..at + length).filter(|_| length >= 8).ok_or(Error::Truncated("load commands"))?;
        match command {
            LC_SEGMENT_64 => {
                let name = body.get(8..24).ok_or(Error::Truncated("segment command"))?.try_into().expect("16 bytes");
                let sections = u32_at(body, 64, "segment command")? as usize;
                for index in 0..sections {
                    headers.push((segments.len(), body.get(72 + index * 80..72 + (index + 1) * 80).ok_or(Error::Truncated("section headers"))?));
                }
                segments.push((
                    Segment {
                        name,
                        vmaddr: u64_at(body, 24, "segment command")?,
                        fileoff: u64_at(body, 40, "segment command")?,
                        filesize: u64_at(body, 48, "segment command")?,
                    },
                    u32_at(body, 60, "segment command")?,
                ));
            }
            LC_FUNCTION_STARTS => function_starts = Some((u32_at(body, 8, "function starts")?, u32_at(body, 12, "function starts")?)),
            _ => {}
        }
        at += length;
    }

    let text = segments.iter().find(|(segment, _)| segment.name.starts_with(b"__TEXT\0")).ok_or(Error::Malformed("no __TEXT segment"))?;
    let base = text.0.vmaddr;
    let rva = |address: u64| address.checked_sub(base).and_then(|offset| u32::try_from(offset).ok());

    let mut sections = Vec::with_capacity(headers.len());
    for (segment, header) in headers {
        let address = u64_at(header, 32, "section headers")?;
        let size = u64_at(header, 40, "section headers")?;
        let offset = u32_at(header, 48, "section headers")?;
        let flags = u32_at(header, 64, "section headers")?;
        let Some(at) = rva(address) else { continue };
        let zerofill = matches!(flags & 0xff, S_ZEROFILL | S_GB_ZEROFILL | S_THREAD_LOCAL_ZEROFILL);
        let data = match layout {
            Layout::File if zerofill => Some(&[][..]),
            Layout::File => range(bytes, offset.into(), size),
            Layout::Mapped => range(bytes, at.into(), size),
        };
        let data = data.ok_or(Error::Truncated("section data"))?;
        let name = format!("{},{}", name(&header[16..32]), name(&header[..16]));
        let code = flags & (S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS) != 0;
        sections.push(Section { name, rva: at, data, characteristics: characteristics(code, segments[segment].1 & VM_PROT_WRITE != 0) });
    }

    // Linkedit data is addressed by file offset, which a mapped image has to find through its segment
    let linkedit = |offset: u32, size: u32| match layout {
        Layout::File => range(bytes, offset.into(), size.into()),
        Layout::Mapped => {
            let offset = u64::from(offset);
            let (segment, _) = segments.iter().find(|(segment, _)| offset >= segment.fileoff && offset - segment.fileoff < segment.filesize)?;
            range(bytes, rva(segment.vmaddr)? as u64 + offset - segment.fileoff, size.into())
        }
    };

    let image_base = match layout {
        Layout::File => base,
        Layout::Mapped => bytes.as_ptr() as u64,
    };
    let mut image = Image { image_base, sections, functions: Vec::new(), format: Format::MachO, arch };
    if let Some(starts) = function_starts.and_then(|(offset, size)| linkedit(offset, size)) {
        image.functions = functions(&image, starts);
    }
    Ok(image)
}

fn name(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw.split(|&byte| byte == 0).next().unwrap_or_default()).into_owned()
}

/// ULEB128 deltas from the start of __TEXT, ending at a zero. A function ends where the next starts or its section does.
fn functions(image: &Image<'_>, starts: &[u8]) -> Vec<RuntimeFunction> {
    let mut cursor = Cursor::new(starts);
    let mut begins = Vec::new();
    let mut address = 0u64;
    while let Some(delta) = cursor.uleb().filter(|&delta| delta != 0) {
        address += delta;
        let Ok(begin) = u32::try_from(address) else { break };
        begins.push(begin);
    }
    begins.sort_unstable();
    begins.dedup();
    let mut functions = Vec::with_capacity(begins.len());
    for (index, &begin) in begins.iter().enumerate() {
        let Some(section) = image.sections.iter().find(|section| section.is_code() && section.contains(begin)) else { continue };
        let section_end = section.rva + section.data.len() as u32;
        let end = begins.get(index + 1).map_or(section_end, |&next| next.min(section_end));
        functions.push(RuntimeFunction { begin, end, unwind: 0 });
    }
    functions
}
