//! What every format reads into: sections at RVAs, function bounds, and lookups over them.

use std::fmt;

use crate::{elf, macho, pe};

pub(crate) const SCN_CODE: u32 = 0x20;
pub(crate) const SCN_INITIALIZED: u32 = 0x40;
pub(crate) const SCN_EXECUTE: u32 = 0x2000_0000;
pub(crate) const SCN_READ: u32 = 0x4000_0000;
pub(crate) const SCN_WRITE: u32 = 0x8000_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The bytes don't start like a PE, ELF or Mach-O image
    UnknownFormat,
    NotPe(&'static str),
    /// An ELF or Mach-O image that isn't one this crate reads
    Malformed(&'static str),
    Truncated(&'static str),
    NotX64(u16),
    /// ELF `e_machine` or Mach-O `cputype` other than x86-64 and AArch64
    UnsupportedMachine(u32),
    /// `parse_for` was asked for an architecture the image doesn't have
    MissingArch(Arch),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnknownFormat => write!(f, "not a PE, ELF or Mach-O image"),
            Error::NotPe(what) => write!(f, "not a PE image: {what}"),
            Error::Malformed(what) => write!(f, "unreadable image: {what}"),
            Error::Truncated(what) => write!(f, "the image ends inside its {what}"),
            Error::NotX64(machine) => write!(f, "machine {machine:#x} isn't x86-64"),
            Error::UnsupportedMachine(machine) => write!(f, "machine {machine:#x} is neither x86-64 nor AArch64"),
            Error::MissingArch(arch) => write!(f, "no {arch:?} code in the image"),
        }
    }
}

impl std::error::Error for Error {}

/// File: the bytes of the file on disk. Mapped: the image as the OS loader laid it out, starting at its lowest address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    File,
    Mapped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Pe,
    Elf,
    MachO,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
}

#[derive(Debug, Clone)]
pub struct Section<'a> {
    pub name: String,
    pub rva: u32,
    pub data: &'a [u8],
    /// PE section flags. ELF and Mach-O sections get the equivalent code, read and write bits.
    pub characteristics: u32,
}

impl Section<'_> {
    pub fn is_code(&self) -> bool {
        self.characteristics & (SCN_CODE | SCN_EXECUTE) != 0
    }

    /// Read-only data: where string literals live
    pub fn is_constant_data(&self) -> bool {
        !self.is_code() && self.characteristics & SCN_WRITE == 0
    }

    pub fn contains(&self, rva: u32) -> bool {
        rva >= self.rva && ((rva - self.rva) as usize) < self.data.len()
    }
}

/// PE-style flags for a section that is executable, writable or neither
pub(crate) fn characteristics(execute: bool, write: bool) -> u32 {
    match (execute, write) {
        (true, _) => SCN_CODE | SCN_EXECUTE | SCN_READ,
        (false, true) => SCN_INITIALIZED | SCN_READ | SCN_WRITE,
        (false, false) => SCN_INITIALIZED | SCN_READ,
    }
}

/// A function's first chunk, from the exception table (PE), the unwind tables (ELF) or the function starts (Mach-O)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Function {
    pub begin: u32,
    pub end: u32,
    /// A leaf function has no exception-table entry: its bounds come from the padding around it
    pub guessed: bool,
}

/// A function table entry, sorted by `begin`. `unwind` is PE's unwind info, 0 elsewhere.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}

/// An executable image. RVAs are offsets from `image_base`: PE's ImageBase, the lowest ELF PT_LOAD page, or Mach-O's
/// __TEXT vmaddr. A mapped ELF or Mach-O image's base is the address of its bytes, as a mapped PE's header says.
pub struct Image<'a> {
    pub image_base: u64,
    pub sections: Vec<Section<'a>>,
    pub(crate) functions: Vec<RuntimeFunction>,
    pub(crate) format: Format,
    pub(crate) arch: Arch,
    /// Pointers the file holds in a form the loader rewrites (ELF relocations, Mach-O chained fixups), by RVA, as the
    /// address each points at. Sorted. Empty for a mapped image, which the loader already rewrote.
    pub(crate) pointers: Vec<(u32, u64)>,
}

pub(crate) fn u16_at(bytes: &[u8], at: usize, what: &'static str) -> Result<u16, Error> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(Error::Truncated(what))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize, what: &'static str) -> Result<u32, Error> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Error::Truncated(what))
}

pub(crate) fn u64_at(bytes: &[u8], at: usize, what: &'static str) -> Result<u64, Error> {
    bytes.get(at..at + 8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes"))).ok_or(Error::Truncated(what))
}

/// `size` bytes at `offset`, if they are all there
pub(crate) fn range(bytes: &[u8], offset: u64, size: u64) -> Option<&[u8]> {
    let start = usize::try_from(offset).ok()?;
    bytes.get(start..start.checked_add(usize::try_from(size).ok()?)?)
}

/// Little-endian reads that move along a byte slice
pub(crate) struct Cursor<'a> {
    pub data: &'a [u8],
    pub at: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Cursor { data, at: 0 }
    }

    pub fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(bytes)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    pub fn uleb(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    pub fn sleb(&mut self) -> Option<i64> {
        let mut value = 0i64;
        for shift in (0..64).step_by(7) {
            let byte = self.u8()?;
            value |= i64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                if shift < 57 && byte & 0x40 != 0 {
                    value |= -1i64 << (shift + 7);
                }
                return Some(value);
            }
        }
        None
    }

    /// Up to the next NUL, which is skipped
    pub fn cstr(&mut self) -> Option<&'a [u8]> {
        let length = self.data.get(self.at..)?.iter().position(|&byte| byte == 0)?;
        let text = self.bytes(length)?;
        self.at += 1;
        Some(text)
    }
}

impl<'a> Image<'a> {
    /// Reads a PE32+, 64-bit little-endian ELF or 64-bit Mach-O image, telling them apart by their magic. A universal
    /// Mach-O gives its first slice.
    pub fn parse(bytes: &'a [u8], layout: Layout) -> Result<Self, Error> {
        Self::parse_slice(bytes, layout, None)
    }

    /// Like `parse`, for an image of `arch`: a universal Mach-O gives that slice, and any other image must be one.
    pub fn parse_for(bytes: &'a [u8], layout: Layout, arch: Arch) -> Result<Self, Error> {
        let image = Self::parse_slice(bytes, layout, Some(arch))?;
        if image.arch == arch { Ok(image) } else { Err(Error::MissingArch(arch)) }
    }

    fn parse_slice(bytes: &'a [u8], layout: Layout, arch: Option<Arch>) -> Result<Self, Error> {
        match bytes.get(..4) {
            Some([b'M', b'Z', ..]) => pe::parse(bytes, layout),
            Some(b"\x7fELF") => elf::parse(bytes, layout),
            Some([0xcf, 0xfa, 0xed, 0xfe]) => macho::parse(bytes, layout),
            Some([0xca, 0xfe, 0xba, 0xbe | 0xbf]) => macho::parse_universal(bytes, layout, arch),
            _ => Err(Error::UnknownFormat),
        }
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn arch(&self) -> Arch {
        self.arch
    }

    /// `length` bytes at `rva`, if one section holds them all
    pub fn read(&self, rva: u32, length: usize) -> Option<&'a [u8]> {
        let section = self.sections.iter().find(|section| section.contains(rva))?;
        let at = (rva - section.rva) as usize;
        section.data.get(at..at.checked_add(length)?)
    }

    /// The bytes from `rva` to the end of its section
    pub(crate) fn tail(&self, rva: u32) -> Option<&'a [u8]> {
        let section = self.sections.iter().find(|section| section.contains(rva))?;
        Some(&section.data[(rva - section.rva) as usize..])
    }

    /// The 8-byte pointer stored at `rva`, an address that `image_base` is subtracted from to get an RVA. In a file, a
    /// PIE ELF's RELATIVE relocations and a Mach-O's chained fixups are applied. A bound import reads as 0.
    pub fn pointer(&self, rva: u32) -> Option<u64> {
        match self.pointers.binary_search_by_key(&rva, |&(at, _)| at) {
            Ok(index) => Some(self.pointers[index].1),
            Err(_) => Some(u64::from_le_bytes(self.read(rva, 8)?.try_into().ok()?)),
        }
    }

    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// Unwind-table entries with the requested size. Leaf guesses and padding are excluded.
    pub fn functions_of_size(&self, size: usize) -> impl Iterator<Item = Function> + '_ {
        self.functions.iter().filter_map(move |entry| {
            (entry.end.checked_sub(entry.begin)? as usize == size).then_some(Function { begin: entry.begin, end: entry.end, guessed: false })
        })
    }

    /// The function `rva` is in. A split-off chunk (cold path, funclet) resolves to the function it belongs to.
    pub fn function_containing(&self, rva: u32) -> Option<Function> {
        let next = self.functions.partition_point(|entry| entry.begin <= rva);
        let Some(mut entry) = next.checked_sub(1).map(|at| self.functions[at]).filter(|entry| rva < entry.end) else {
            return self.leaf_containing(rva, next);
        };
        // Chained unwind info points at the parent entry; bounded so a malformed table can't loop
        for _ in 0..32 {
            match pe::chained_parent(self, entry) {
                Some(parent) => entry = parent,
                None => break,
            }
        }
        Some(Function { begin: entry.begin, end: entry.end, guessed: false })
    }

    /// Between two table entries. Compilers start functions 16-byte aligned after a `ret` or int3 (0xCC) padding, so
    /// the leaf begins at the last such boundary before `rva` and ends at the first `ret` that reaches one after it.
    fn leaf_containing(&self, rva: u32, next: usize) -> Option<Function> {
        if self.arch != Arch::X86_64 {
            return None;
        }
        let section = self.sections.iter().find(|section| section.is_code() && section.contains(rva))?;
        let section_end = section.rva + section.data.len() as u32;
        let floor = next.checked_sub(1).map_or(section.rva, |at| self.functions[at].end).max(section.rva);
        let ceiling = self.functions.get(next).map_or(section_end, |entry| entry.begin).min(section_end);
        let byte = |at: u32| section.data[(at - section.rva) as usize];
        let boundary = |at: u32| at == floor || (at.is_multiple_of(16) && matches!(byte(at - 1), 0xcc | 0xc3));

        let mut begin = rva & !15;
        while begin > floor && !boundary(begin) {
            begin -= 16;
        }
        let begin = begin.max(floor);
        let end = (rva..ceiling).find(|&at| byte(at) == 0xc3 && (at + 1 == ceiling || (at + 1) % 16 == 0 || byte(at + 1) == 0xcc))?;
        Some(Function { begin, end: end + 1, guessed: true })
    }
}
