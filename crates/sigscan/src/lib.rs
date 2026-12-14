//! Finds code in a client build without fixed offsets: by the strings it uses, the calls it makes and byte patterns
//! with wildcards. Every lookup returns all matches, so a locator can insist on exactly one.

mod aarch64;
mod elf;
mod image;
mod locator;
mod macho;
mod pe;
mod xref;

use std::collections::BTreeSet;
use std::fmt;

pub use image::{Arch, Error, Format, Function, Image, Layout, Section};
pub use locator::{Locator, Manifest, Outcome, Resolved, ViaStub, resolve_all};
pub use xref::XrefIndex;

/// Bytes with wildcards, written like `48 8D 05 ?? ?? ?? ??`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Option<u8>>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError(String);

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bad pattern: {}", self.0)
    }
}

impl std::error::Error for PatternError {}

impl Pattern {
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let bytes = text
            .split_whitespace()
            .map(|token| match token {
                "?" | "??" => Ok(None),
                hex => u8::from_str_radix(hex, 16).map(Some).map_err(|_| PatternError(format!("{hex:?} isn't a byte or ??"))),
            })
            .collect::<Result<Vec<_>, _>>()?;
        match bytes.iter().position(Option::is_some) {
            Some(_) => Ok(Pattern(bytes)),
            None => Err(PatternError("it needs at least one fixed byte".into())),
        }
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn matches(&self, bytes: &[u8]) -> bool {
        self.matches_at(bytes, 0)
    }

    fn matches_at(&self, haystack: &[u8], start: usize) -> bool {
        haystack.len() >= start + self.0.len() && self.0.iter().zip(&haystack[start..]).all(|(want, got)| want.is_none_or(|want| want == *got))
    }

    /// The two fixed bytes in a row least likely to be common in code, and where they are
    fn anchor(&self) -> Option<(usize, u16)> {
        const COMMON: [u8; 12] = [0x00, 0xff, 0x48, 0x89, 0x8b, 0x24, 0xcc, 0x0f, 0x4c, 0x8d, 0x44, 0x85];
        let score = |byte: u8| usize::from(COMMON.contains(&byte));
        self.0
            .windows(2)
            .enumerate()
            .filter_map(|(at, pair)| Some((at, pair[0]?, pair[1]?)))
            .min_by_key(|&(_, a, b)| score(a) + score(b))
            .map(|(at, a, b)| (at, u16::from_be_bytes([a, b])))
    }

    /// Offsets in `haystack` where the pattern matches
    pub fn find_in(&self, haystack: &[u8]) -> Vec<usize> {
        let (anchor, first) = self.0.iter().enumerate().find_map(|(at, byte)| byte.map(|b| (at, b))).expect("parse keeps a fixed byte");
        if haystack.len() < self.0.len() {
            return Vec::new();
        }
        (0..=haystack.len() - self.0.len())
            .filter(|&start| haystack[start + anchor] == first && self.0.iter().zip(&haystack[start..]).all(|(want, got)| want.is_none_or(|want| want == *got)))
            .collect()
    }
}

/// Whether `value` is moved in as a 32-bit immediate within 24 bytes of `start..end`
pub(crate) fn loads_immediate_near(data: &[u8], start: usize, end: usize, value: u32) -> bool {
    let from = start.saturating_sub(24).max(1);
    let to = (end + 24).min(data.len());
    let needle = value.to_le_bytes();
    (from..to.saturating_sub(3)).filter(|&at| data[at..at + 4] == needle).any(|at| {
        // mov r32, imm32 (B8+r)
        (0xb8..=0xbf).contains(&data[at - 1])
            // mov r/m, imm32 (C7 /0): register 2 bytes back, [rbp+d8] 3, [rsp+d8] 4, [rbp+d32] 6, [rsp+d32] 7
            || [2, 3, 4, 6, 7].iter().any(|&back| at >= back && data[at - back] == 0xc7)
    })
}

/// Whether a `&str`'s length is set as an immediate next to the reference at `start..end`, offsets in `data`
pub(crate) fn length_near(arch: Arch, data: &[u8], start: usize, end: usize, value: u32) -> bool {
    match arch {
        Arch::X86_64 => loads_immediate_near(data, start, end, value),
        Arch::Aarch64 => aarch64::moves_immediate_near(data, start, end, value),
    }
}

/// x86-64 opcodes whose ModRM operand can be `[rip+disp32]` with nothing after the displacement
pub(crate) const RIP_OPCODES: [&[u8]; 6] = [&[0x8d], &[0x8b], &[0x89], &[0x0f, 0x10], &[0x0f, 0x11], &[0x0f, 0x28]];

/// Longest length accepted for a `&str` in data, to keep random bytes out of `str_table`
const MAX_STR: u64 = 8192;

/// A Rust `&str` stored in data: the text, its length, and where the pointer and length pair sits
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StrRef {
    pub text: u32,
    pub length: u32,
    pub pointer: u32,
}

impl<'a> Image<'a> {
    fn code_sections(&self) -> impl Iterator<Item = &Section<'_>> {
        self.sections.iter().filter(|section| section.is_code())
    }

    /// RVAs of `pattern` in code
    pub fn find_code(&self, pattern: &Pattern) -> Vec<u32> {
        self.code_sections().flat_map(|section| pattern.find_in(section.data).into_iter().map(move |at| section.rva + at as u32)).collect()
    }

    /// RVAs of each pattern in code, found in one pass over it. A pattern needs two fixed bytes in a row; one without
    /// them is searched for on its own.
    pub fn find_code_all(&self, patterns: &[Pattern]) -> Vec<Vec<u32>> {
        let mut out = vec![Vec::new(); patterns.len()];
        let mut buckets: Vec<Vec<(usize, usize)>> = vec![Vec::new(); 1 << 16];
        for (index, pattern) in patterns.iter().enumerate() {
            match pattern.anchor() {
                Some((at, pair)) => buckets[usize::from(pair)].push((index, at)),
                None => out[index] = self.find_code(pattern),
            }
        }
        for section in self.code_sections() {
            let data = section.data;
            for at in 0..data.len().saturating_sub(1) {
                let bucket = &buckets[usize::from(u16::from_be_bytes([data[at], data[at + 1]]))];
                for &(index, anchor) in bucket {
                    if at >= anchor && patterns[index].matches_at(data, at - anchor) {
                        out[index].push(section.rva + (at - anchor) as u32);
                    }
                }
            }
        }
        out
    }

    /// RVAs where `text` sits in read-only data
    pub fn find_string(&self, text: &str) -> Vec<u32> {
        let needle = text.as_bytes();
        if needle.is_empty() {
            return Vec::new();
        }
        self.sections
            .iter()
            .filter(|section| section.is_constant_data())
            .flat_map(|section| {
                section.data.windows(needle.len()).enumerate().filter(move |(_, window)| *window == needle).map(move |(at, _)| section.rva + at as u32)
            })
            .collect()
    }

    /// Instructions that load or take the address of `target` RIP-relatively (lea, mov, movups/movaps), as the RVA
    /// of each instruction's first byte (its REX prefix, if it has one). On AArch64: `ADRP` with the `ADD`, load or
    /// store that completes the address, as the `ADRP`'s RVA, and `ADR` and literal loads.
    pub fn references_to(&self, target: u32) -> Vec<u32> {
        self.rip_references(target).into_iter().map(|(section, start, _)| section.rva + start as u32).collect()
    }

    /// (section, start, end) of each PC-relative reference to `target`, as offsets in the section
    fn rip_references(&self, target: u32) -> Vec<(&Section<'_>, usize, usize)> {
        let mut found = Vec::new();
        if self.arch == Arch::Aarch64 {
            for section in self.code_sections() {
                let offset = |rva: u32| (rva - section.rva) as usize;
                aarch64::scan(
                    section,
                    |site, end, to| {
                        if to == target {
                            found.push((section, offset(site), offset(end)))
                        }
                    },
                    |_, _| {},
                );
            }
            return found;
        }
        for section in self.code_sections() {
            let data = section.data;
            for at in 2..data.len().saturating_sub(3) {
                let disp = i32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes"));
                let next = section.rva as i64 + at as i64 + 4;
                if next + disp as i64 != target as i64 || data[at - 1] & 0xc7 != 0x05 {
                    continue;
                }
                let opcode = RIP_OPCODES.iter().find(|opcode| at > opcode.len() && data[at - 1 - opcode.len()..at - 1] == ***opcode);
                if let Some(opcode) = opcode {
                    let mut start = at - 1 - opcode.len();
                    if start > 0 && (0x40..=0x4f).contains(&data[start - 1]) {
                        start -= 1;
                    }
                    found.push((section, start, at + 4));
                }
            }
        }
        found
    }

    /// `call rel32` instructions that go to `target`, or `BL`s on AArch64
    pub fn calls_to(&self, target: u32) -> Vec<u32> {
        let mut found = Vec::new();
        if self.arch == Arch::Aarch64 {
            for section in self.code_sections() {
                aarch64::scan(
                    section,
                    |_, _, _| {},
                    |site, to| {
                        if to == target {
                            found.push(site)
                        }
                    },
                );
            }
            return found;
        }
        for section in self.code_sections() {
            let data = section.data;
            for at in 0..data.len().saturating_sub(4) {
                if data[at] != 0xe8 {
                    continue;
                }
                let rel = i32::from_le_bytes(data[at + 1..at + 5].try_into().expect("4 bytes"));
                if section.rva as i64 + at as i64 + 5 + rel as i64 == target as i64 {
                    found.push(section.rva + at as u32);
                }
            }
        }
        found
    }

    /// Every function that uses the string `text`, each once
    pub fn functions_using_string(&self, text: &str) -> Vec<Function> {
        let functions: BTreeSet<Function> =
            self.find_string(text).into_iter().flat_map(|rva| self.references_to(rva)).filter_map(|reference| self.function_containing(reference)).collect();
        functions.into_iter().collect()
    }

    /// Like `functions_using_string`, for Rust `&str` literals. Rust strings aren't NUL-terminated, so a literal that
    /// starts another one shares its address ("MESSAGE" inside "MESSAGE_CREATE"). Requiring the length as an immediate
    /// next to the pointer tells them apart.
    pub fn functions_using_str(&self, text: &str) -> Vec<Function> {
        let Ok(length) = u32::try_from(text.len()) else { return Vec::new() };
        let functions: BTreeSet<Function> = self
            .find_string(text)
            .into_iter()
            .flat_map(|rva| self.rip_references(rva))
            .filter(|&(section, start, end)| length_near(self.arch, section.data, start, end, length))
            .filter_map(|(section, start, _)| self.function_containing(section.rva + start as u32))
            .collect();
        functions.into_iter().collect()
    }

    /// Every Rust `&str` the image holds as a pointer and length in its data, found in one pass. Code loads the pair,
    /// not the text, so these are invisible to a plain reference search. Every `panic!` site has one, naming its source
    /// file, which makes them the way to find the functions of a given file.
    pub fn str_table(&self) -> Vec<StrRef> {
        let mut found = Vec::new();
        for section in self.sections.iter().filter(|section| !section.is_code()) {
            let data = section.data;
            let mut fixed = self.pointers[self.pointers.partition_point(|&(at, _)| at < section.rva)..].iter().peekable();
            // Every 8-byte slot with 16 bytes from it, the last one included
            for at in (0..data.len().saturating_sub(15)).step_by(8) {
                let rva = section.rva + at as u32;
                while fixed.next_if(|&&(fixed, _)| fixed < rva).is_some() {}
                let address = match fixed.peek() {
                    Some(&&(fixed, address)) if fixed == rva => address,
                    _ => u64::from_le_bytes(data[at..at + 8].try_into().expect("8 bytes")),
                };
                let length = u64::from_le_bytes(data[at + 8..at + 16].try_into().expect("8 bytes"));
                // Nothing points at the headers, and a PIE's unrelocated pointers are 0
                if !(1..=MAX_STR).contains(&length) || address <= self.image_base {
                    continue;
                }
                let Ok(text) = u32::try_from(address - self.image_base) else { continue };
                if self.read(text, length as usize).is_some() {
                    found.push(StrRef { text, length: length as u32, pointer: section.rva + at as u32 });
                }
            }
        }
        found
    }

    /// The text a `StrRef` points at, if it is valid UTF-8
    pub fn str_text(&self, entry: &StrRef) -> Option<&'a str> {
        std::str::from_utf8(self.read(entry.text, entry.length as usize)?).ok()
    }

    /// Every function that loads one of `table`'s strings whose text ends with `suffix`, each once. A panic location's
    /// path carries the whole build directory in front of it, so matching the tail is what finds a source file.
    pub fn functions_in_file(&self, table: &[StrRef], suffix: &str) -> Vec<Function> {
        let functions: BTreeSet<Function> = table
            .iter()
            .filter(|entry| self.str_text(entry).is_some_and(|text| path_ends_with(text, suffix)))
            .flat_map(|entry| self.references_to(entry.pointer))
            .filter_map(|reference| self.function_containing(reference))
            .collect();
        functions.into_iter().collect()
    }

    /// Every function that calls the function starting at `target`, each once
    pub fn callers_of(&self, target: u32) -> Vec<Function> {
        let functions: BTreeSet<Function> = self.calls_to(target).into_iter().filter_map(|call| self.function_containing(call)).collect();
        functions.into_iter().collect()
    }

    /// Follows `jmp rel32` thunks (incremental linking, import stubs) to the code they lead to, or `B` on AArch64
    pub fn through_thunks(&self, mut rva: u32) -> u32 {
        for _ in 0..8 {
            let next = match self.arch {
                Arch::X86_64 => match self.read(rva, 5) {
                    Some([0xe9, rel @ ..]) => 5 + i64::from(i32::from_le_bytes(rel.try_into().expect("4 bytes"))),
                    _ => break,
                },
                Arch::Aarch64 => match self.read(rva, 4).and_then(|word| aarch64::b(u32::from_le_bytes(word.try_into().ok()?))) {
                    Some(offset) => offset,
                    None => break,
                },
            };
            rva = (rva as i64 + next) as u32;
        }
        rva
    }
}

/// Tail match on source paths treating `/` and `\` as equal, so one manifest works on PE, ELF and Mach-O
pub(crate) fn path_ends_with(text: &str, suffix: &str) -> bool {
    if text.len() < suffix.len() {
        return false;
    }
    let tail = &text.as_bytes()[text.len() - suffix.len()..];
    tail.iter().zip(suffix.as_bytes()).all(|(&a, &b)| a == b || (matches!(a, b'/' | b'\\') && matches!(b, b'/' | b'\\')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_tail_matches_either_separator() {
        assert!(path_ends_with("crates/discord-desktop/src/user/host/sidebar.rs", r"user\host\sidebar.rs"));
        assert!(path_ends_with(r"crates\discord-desktop\src\user\host\sidebar.rs", "user/host/sidebar.rs"));
        assert!(!path_ends_with("sidebar.rs", r"user\host\sidebar.rs"));
    }

    #[test]
    fn patterns_parse_and_match_with_wildcards() {
        let pattern = Pattern::parse("48 8D ?? 01").unwrap();
        assert_eq!(pattern.len(), 4);
        assert_eq!(pattern.find_in(&[0x00, 0x48, 0x8d, 0x77, 0x01, 0x48, 0x8d, 0x00, 0x02]), [1]);
        assert_eq!(Pattern::parse("?? ??"), Err(PatternError("it needs at least one fixed byte".into())));
        assert!(Pattern::parse("48 GG").is_err());
        assert!(Pattern::parse("48 8D 05 00 00").unwrap().find_in(&[0x48]).is_empty());
    }

    #[test]
    fn rejects_what_isnt_an_x64_pe() {
        assert_eq!(Image::parse(b"hello", Layout::File).err(), Some(Error::UnknownFormat));
        let mut fake = vec![0u8; 0x100];
        fake[..2].copy_from_slice(b"MZ");
        fake[0x3c] = 0x40;
        assert_eq!(Image::parse(&fake, Layout::File).err(), Some(Error::NotPe("no PE signature")));
        fake[0x40..0x44].copy_from_slice(b"PE\0\0");
        fake[0x44..0x46].copy_from_slice(&0x14cu16.to_le_bytes());
        assert_eq!(Image::parse(&fake, Layout::File).err(), Some(Error::NotX64(0x14c)));
    }
}
