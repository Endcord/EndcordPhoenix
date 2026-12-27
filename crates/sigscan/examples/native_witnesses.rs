//! Counts source-bearing functions and decoded calls between candidate groups. The output is a research lead,
//! not a locator or an ABI check. No code from the inspected image is executed.

use std::collections::{BTreeMap, BTreeSet};

use endcord_sigscan::{Arch, Format, Function, Image, Layout, XrefIndex};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};

fn calls(body: &[u8], address: u64, resolve_slot: impl Fn(u64) -> Option<u64>) -> BTreeSet<u64> {
    let mut decoder = Decoder::with_ip(64, body, address, DecoderOptions::NONE);
    let mut targets = BTreeSet::new();
    while decoder.can_decode() {
        let instruction = decoder.decode();
        if instruction.mnemonic() != Mnemonic::Call {
            continue;
        }
        if instruction.op0_kind() == OpKind::NearBranch64 {
            targets.insert(instruction.near_branch64());
        } else if instruction.is_ip_rel_memory_operand()
            && let Some(target) = resolve_slot(instruction.ip_rel_memory_address())
        {
            targets.insert(target);
        }
    }
    targets
}

fn exact_function(image: &Image<'_>, rva: u32) -> Option<Function> {
    image.function_containing(rva).filter(|function| function.begin == rva && !function.guessed)
}

fn decoded_callees(image: &Image<'_>, function: Function) -> Vec<Function> {
    let Some(body) = image.read(function.begin, (function.end - function.begin) as usize) else { return Vec::new() };
    let got = |address: u64| {
        if image.format() != Format::Elf {
            return None;
        }
        let slot = address.checked_sub(image.image_base).and_then(|offset| u32::try_from(offset).ok())?;
        image.pointer(slot).filter(|target| *target != 0)
    };
    calls(body, image.image_base + u64::from(function.begin), got)
        .into_iter()
        .filter_map(|target| target.checked_sub(image.image_base).and_then(|offset| u32::try_from(offset).ok()))
        .filter_map(|rva| exact_function(image, image.through_thunks(rva)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn parse_rva(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix("0x").unwrap_or(text), 16).ok()
}

fn inspect(path: &str, specs: &[(String, String)]) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let image = Image::parse(&bytes, Layout::File).map_err(|error| error.to_string())?;
    if image.arch() != Arch::X86_64 {
        return Err("expected an x86-64 image".into());
    }
    let index = XrefIndex::build(&image);
    let table = image.str_table();
    let mut memberships = BTreeMap::<u32, BTreeSet<&str>>::new();
    let mut functions = BTreeMap::<u32, Function>::new();
    println!("{path}");
    for (name, spec) in specs {
        let candidates = if let Some(text) = spec.strip_prefix("str:") {
            index.functions_using_str(&image, text)
        } else if let Some(text) = spec.strip_prefix("rva:") {
            let start = parse_rva(text).ok_or("invalid function RVA")?;
            exact_function(&image, start).into_iter().collect()
        } else if let Some(text) = spec.strip_prefix("callees:") {
            let start = parse_rva(text).ok_or("invalid function RVA")?;
            let function = exact_function(&image, start).ok_or("callee probe needs a function with known bounds")?;
            decoded_callees(&image, function)
        } else if let Some(text) = spec.strip_prefix("callers:") {
            let start = parse_rva(text).ok_or("invalid function RVA")?;
            exact_function(&image, start).ok_or("caller probe needs a function with known bounds")?;
            index
                .callers_of(&image, start)
                .into_iter()
                .filter(|function| !function.guessed && decoded_callees(&image, *function).iter().any(|target| target.begin == start))
                .collect()
        } else {
            index.functions_in_file(&image, &table, spec)
        };
        let known: Vec<_> = candidates.iter().copied().filter(|function| !function.guessed).collect();
        let smallest = known.iter().map(|f| f.end - f.begin).min().unwrap_or_default();
        let largest = known.iter().map(|f| f.end - f.begin).max().unwrap_or_default();
        println!("  {name:<16} {:>4} functions, {:>4} known bounds, {smallest}..{largest} bytes", candidates.len(), known.len());
        for function in &known {
            functions.insert(function.begin, *function);
            memberships.entry(function.begin).or_default().insert(name);
        }
    }

    let mut overlaps = BTreeMap::new();
    for (&at, names) in &memberships {
        for &left in names {
            for &right in names.iter().filter(|&&right| left < right) {
                overlaps.entry((left, right)).or_insert_with(BTreeSet::new).insert(at);
            }
        }
    }
    for ((left, right), sites) in overlaps {
        println!("  overlap {left} / {right}: {}{}", sites.len(), if sites.len() == 1 { format!(" at {:#x}", sites.first().unwrap()) } else { String::new() });
    }

    let mut edges = BTreeMap::<(&str, &str), BTreeSet<(u32, u32)>>::new();
    for function in functions.values() {
        for callee in decoded_callees(&image, *function) {
            let target = callee.begin;
            let Some(destinations) = memberships.get(&target) else { continue };
            for &from in &memberships[&function.begin] {
                for &to in destinations {
                    if from != to {
                        edges.entry((from, to)).or_default().insert((function.begin, target));
                    }
                }
            }
        }
    }
    for ((from, to), pairs) in edges {
        let callers: BTreeSet<_> = pairs.iter().map(|(caller, _)| caller).collect();
        let targets: BTreeSet<_> = pairs.iter().map(|(_, target)| target).collect();
        println!(
            "  call {from} -> {to}: {} caller(s), {} target(s), {} pairs{}",
            callers.len(),
            targets.len(),
            pairs.len(),
            if pairs.len() == 1 {
                let (caller, target) = pairs.first().unwrap();
                format!(" ({caller:#x} -> {target:#x})")
            } else {
                String::new()
            }
        );
    }
    Ok(())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next();
    let specs: Option<Vec<_>> = args.map(|arg| arg.split_once('=').map(|(name, spec)| (name.to_owned(), spec.to_owned()))).collect();
    let (Some(path), Some(specs)) = (path, specs) else {
        eprintln!("usage: native_witnesses <exe> name=<source suffix, str:literal, rva:hex, callees:hex, or callers:hex> ...");
        std::process::exit(2);
    };
    let unique: BTreeSet<_> = specs.iter().map(|(name, _)| name).collect();
    if specs.is_empty() || unique.len() != specs.len() || specs.iter().any(|(name, spec)| name.is_empty() || spec.is_empty()) {
        eprintln!("use distinct, nonempty candidate groups");
        std::process::exit(2);
    }
    if let Err(error) = inspect(&path, &specs) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_resolves_decoded_static_slots() {
        let body = [0xff, 0x15, 0x10, 0, 0, 0, 0xff, 0xd0, 0xc3];
        assert_eq!(calls(&body, 0x1000, |slot| (slot == 0x1016).then_some(0x2000)), BTreeSet::from([0x2000]));
        assert!(calls(&body, 0x1000, |_| None).is_empty());
    }

    #[test]
    fn ignores_call_opcode_inside_immediate_and_indirect_calls() {
        let body = [0xb8, 0xe8, 0, 0, 0, 0xff, 0xd0, 0xe8, 0x10, 0, 0, 0, 0xc3];
        assert_eq!(calls(&body, 0x1000, |_| None), BTreeSet::from([0x101c]));
    }
}
