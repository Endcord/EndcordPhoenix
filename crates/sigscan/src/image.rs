//! What every format reads into: sections at RVAs, function bounds, and lookups over them.

use std::fmt;

use crate::pe;

pub(crate) const SCN_CODE: u32 = 0x20;
pub(crate) const SCN_EXECUTE: u32 = 0x2000_0000;
pub(crate) const SCN_WRITE: u32 = 0x8000_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotPe(&'static str),
    Truncated(&'static str),
    NotX64(u16),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotPe(what) => write!(f, "not a PE image: {what}"),
            Error::Truncated(what) => write!(f, "the image ends inside its {what}"),
            Error::NotX64(machine) => write!(f, "machine {machine:#x} isn't x86-64"),
        }
    }
}

impl std::error::Error for Error {}

/// File: section data sits at PointerToRawData. Mapped: the loader already put it at its RVA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    File,
    Mapped,
}

#[derive(Debug, Clone)]
pub struct Section<'a> {
    pub name: String,
    pub rva: u32,
    pub data: &'a [u8],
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

/// A function's first chunk, from the exception table
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Function {
    pub begin: u32,
    pub end: u32,
    /// A leaf function has no exception-table entry: its bounds come from the padding around it
    pub guessed: bool,
}

/// A function table entry, sorted by `begin`
#[derive(Debug, Clone, Copy)]
pub(crate) struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}

pub struct Image<'a> {
    pub image_base: u64,
    pub sections: Vec<Section<'a>>,
    pub(crate) functions: Vec<RuntimeFunction>,
}

pub(crate) fn u16_at(bytes: &[u8], at: usize, what: &'static str) -> Result<u16, Error> {
    bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or(Error::Truncated(what))
}

pub(crate) fn u32_at(bytes: &[u8], at: usize, what: &'static str) -> Result<u32, Error> {
    bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(Error::Truncated(what))
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8], layout: Layout) -> Result<Self, Error> {
        pe::parse(bytes, layout)
    }

    /// `length` bytes at `rva`, if one section holds them all
    pub fn read(&self, rva: u32, length: usize) -> Option<&'a [u8]> {
        let section = self.sections.iter().find(|section| section.contains(rva))?;
        let at = (rva - section.rva) as usize;
        section.data.get(at..at + length)
    }

    pub fn function_count(&self) -> usize {
        self.functions.len()
    }

    /// The function `rva` is in. A split-off chunk (cold path, funclet) resolves to the function it belongs to.
    pub fn function_containing(&self, rva: u32) -> Option<Function> {
        let next = self.functions.partition_point(|entry| entry.begin <= rva);
        let Some(mut entry) = next.checked_sub(1).map(|at| self.functions[at]).filter(|entry| rva < entry.end) else {
            return self.leaf_containing(rva, next);
        };
        // Chained unwind info points at the parent entry; bounded so a malformed table can't loop
        for _ in 0..32 {
            match pe::chained_parent(self, entry.unwind) {
                Some(parent) => entry = parent,
                None => break,
            }
        }
        Some(Function { begin: entry.begin, end: entry.end, guessed: false })
    }

    /// Between two table entries. Compilers start functions 16-byte aligned after a `ret` or int3 (0xCC) padding, so
    /// the leaf begins at the last such boundary before `rva` and ends at the first `ret` that reaches one after it.
    fn leaf_containing(&self, rva: u32, next: usize) -> Option<Function> {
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
