//! A one-pass index of every PC-relative reference and direct call in code, grouped by target, so locators resolve by
//! binary search instead of rescanning code. It decodes exactly like `Image::references_to` and `Image::calls_to`, so
//! both agree on every target.

use std::collections::BTreeSet;

use crate::image::{Arch, Format, Function, Image, Section};
use crate::{RIP_OPCODES, StrRef, aarch64, length_near};

/// A RIP-relative load or lea of a target: the instruction's first byte and the RVA just past its displacement, so the
/// immediate-near check in `functions_using_str` still has the span.
#[derive(Clone, Copy)]
struct Ref {
    target: u32,
    site: u32,
    end: u32,
}

/// A direct call and where it is
#[derive(Clone, Copy)]
struct Call {
    target: u32,
    site: u32,
}

/// Cross-references grouped by target. Both tables are sorted by `(target, site)`, so an equal-range is two binary
/// searches and the sites it yields are already in address order.
pub struct XrefIndex {
    refs: Vec<Ref>,
    calls: Vec<Call>,
}

impl XrefIndex {
    /// One pass over code, collecting every reference and call
    pub fn build(image: &Image<'_>) -> Self {
        let mut refs = Vec::new();
        let mut calls = Vec::new();
        for section in image.sections.iter().filter(|section| section.is_code()) {
            match image.arch() {
                Arch::X86_64 => scan(image, section, &mut refs, &mut calls),
                Arch::Aarch64 => {
                    aarch64::scan(section, |site, end, target| refs.push(Ref { target, site, end }), |site, target| calls.push(Call { target, site }))
                }
            }
        }
        refs.sort_unstable_by_key(|entry| (entry.target, entry.site));
        calls.sort_unstable_by_key(|entry| (entry.target, entry.site));
        XrefIndex { refs, calls }
    }

    pub fn reference_count(&self) -> usize {
        self.refs.len()
    }

    pub fn call_count(&self) -> usize {
        self.calls.len()
    }

    fn ref_range(&self, target: u32) -> &[Ref] {
        let lo = self.refs.partition_point(|entry| entry.target < target);
        let hi = self.refs.partition_point(|entry| entry.target <= target);
        &self.refs[lo..hi]
    }

    fn call_range(&self, target: u32) -> &[Call] {
        let lo = self.calls.partition_point(|entry| entry.target < target);
        let hi = self.calls.partition_point(|entry| entry.target <= target);
        &self.calls[lo..hi]
    }

    /// RVAs of the instructions that load or take the address of `target` PC-relatively, in address order
    pub fn references_to(&self, target: u32) -> impl Iterator<Item = u32> + '_ {
        self.ref_range(target).iter().map(|entry| entry.site)
    }

    /// RVAs of the `call rel32` (or `BL`) instructions that go to `target`, in address order
    pub fn calls_to(&self, target: u32) -> impl Iterator<Item = u32> + '_ {
        self.call_range(target).iter().map(|entry| entry.site)
    }

    /// Every function that references `target`, each once
    pub fn functions_referencing(&self, image: &Image<'_>, target: u32) -> Vec<Function> {
        dedup(self.references_to(target).filter_map(|site| image.function_containing(site)))
    }

    /// Every function that calls the function starting at `target`, each once
    pub fn callers_of(&self, image: &Image<'_>, target: u32) -> Vec<Function> {
        dedup(self.calls_to(target).filter_map(|site| image.function_containing(site)))
    }

    /// Every function that references the C string `text`, each once
    pub fn functions_using_string(&self, image: &Image<'_>, text: &str) -> Vec<Function> {
        dedup(image.find_string(text).into_iter().flat_map(|rva| self.references_to(rva)).filter_map(|site| image.function_containing(site)))
    }

    /// Like `functions_using_string`, for Rust `&str` literals: the length must be loaded as an immediate next to the
    /// pointer, which tells a literal apart from a longer one that starts at the same address.
    pub fn functions_using_str(&self, image: &Image<'_>, text: &str) -> Vec<Function> {
        let Ok(length) = u32::try_from(text.len()) else { return Vec::new() };
        let sites = image.find_string(text).into_iter().flat_map(|rva| self.ref_range(rva)).filter(|entry| match span(image, entry) {
            Some((data, start, end)) => length_near(image.arch(), data, start, end, length),
            None => false,
        });
        dedup(sites.filter_map(|entry| image.function_containing(entry.site)))
    }

    /// Every function that loads one of `table`'s strings whose text ends with `suffix`, each once
    pub fn functions_in_file(&self, image: &Image<'_>, table: &[StrRef], suffix: &str) -> Vec<Function> {
        let pointers = table.iter().filter(|entry| image.str_text(entry).is_some_and(|text| crate::path_ends_with(text, suffix)));
        dedup(pointers.flat_map(|entry| self.references_to(entry.pointer)).filter_map(|site| image.function_containing(site)))
    }
}

/// The code section holding a reference, with the span as offsets into it
fn span<'a>(image: &'a Image<'_>, entry: &Ref) -> Option<(&'a [u8], usize, usize)> {
    let section = image.sections.iter().find(|section| section.is_code() && section.contains(entry.site))?;
    Some((section.data, (entry.site - section.rva) as usize, (entry.end - section.rva) as usize))
}

fn dedup(functions: impl Iterator<Item = Function>) -> Vec<Function> {
    functions.collect::<BTreeSet<_>>().into_iter().collect()
}

/// Walks a code section once, pushing every reference and call. Same conditions as `Image::rip_references` and
/// `Image::calls_to`, with the target computed rather than compared.
fn scan(image: &Image<'_>, section: &Section<'_>, refs: &mut Vec<Ref>, calls: &mut Vec<Call>) {
    let data = section.data;
    for at in 2..data.len().saturating_sub(3) {
        if data[at - 1] & 0xc7 != 0x05 {
            continue;
        }
        let Some(opcode) = RIP_OPCODES.iter().find(|opcode| at > opcode.len() && data[at - 1 - opcode.len()..at - 1] == ***opcode) else {
            continue;
        };
        let disp = i32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes"));
        let Ok(target) = u32::try_from(section.rva as i64 + at as i64 + 4 + disp as i64) else {
            continue;
        };
        let mut start = at - 1 - opcode.len();
        if start > 0 && (0x40..=0x4f).contains(&data[start - 1]) {
            start -= 1;
        }
        refs.push(Ref { target, site: section.rva + start as u32, end: section.rva + at as u32 + 4 });
    }
    let got_calls = image.format() != Format::Pe;
    for at in 0..data.len().saturating_sub(4) {
        if data[at] == 0xe8 {
            let rel = i32::from_le_bytes(data[at + 1..at + 5].try_into().expect("4 bytes"));
            if let Ok(target) = u32::try_from(section.rva as i64 + at as i64 + 5 + rel as i64) {
                calls.push(Call { target, site: section.rva + at as u32 });
            }
        } else if got_calls && data[at] == 0xff && at + 6 <= data.len() && data[at + 1] == 0x15 {
            let disp = i32::from_le_bytes(data[at + 2..at + 6].try_into().expect("4 bytes"));
            if let Ok(slot) = u32::try_from(section.rva as i64 + at as i64 + 6 + disp as i64)
                && let Some(va) = image.pointer(slot)
                && let Some(target) = va.checked_sub(image.image_base).and_then(|off| u32::try_from(off).ok())
                && target != 0
            {
                calls.push(Call { target, site: section.rva + at as u32 });
            }
        }
    }
}
