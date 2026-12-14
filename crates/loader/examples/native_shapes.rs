//! Measures how `native_map::BUILDERS` are found, on a build where their addresses are known: for each, the shortest
//! masked prefix of its own code that is unique in the build, or else the shortest unique run of code that calls it,
//! plus its masked length and hash. Prints the table to paste into native_map.rs.
//!
//! `cargo run --release -p endcord-loader --example native_shapes [-- <Discord.exe>]`

use endcord::native_map;
use endcord::shape::{self, Masked};
use endcord_sigscan::{Image, Layout, Section, XrefIndex};
use iced_x86::{Decoder, DecoderOptions, FlowControl};

/// Shorter prefixes match by chance too easily on a later build
const MIN_PATTERN: usize = 16;
const MAX_WINDOW: usize = 96;
const MAX_SITES: usize = 400;

fn installed_exe() -> std::path::PathBuf {
    if let Some(path) = std::env::args_os().nth(1) {
        return path.into();
    }
    let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is set");
    std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe")
}

/// Ends of the instructions in `code`, decoded at `rva`
fn ends(code: &[u8], rva: u32) -> Vec<usize> {
    let mut decoder = Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE);
    (&mut decoder).into_iter().map(|instruction| (instruction.next_ip() - u64::from(rva)) as usize).collect()
}

/// A leaf the exception table doesn't list runs to its first jmp or ret
fn leaf_len(image: &Image<'_>, rva: u32) -> usize {
    let code = image.read(rva, 64).expect("readable");
    let mut decoder = Decoder::with_ip(64, code, u64::from(rva), DecoderOptions::NONE);
    for instruction in &mut decoder {
        if matches!(instruction.flow_control(), FlowControl::UnconditionalBranch | FlowControl::Return | FlowControl::IndirectBranch) {
            return (instruction.next_ip() - u64::from(rva)) as usize;
        }
    }
    panic!("no end in 64 bytes at {rva:#x}")
}

fn matches_at(data: &[u8], at: usize, pattern: &[Option<u8>]) -> bool {
    data.len() >= at + pattern.len() && pattern.iter().zip(&data[at..]).all(|(want, got)| want.is_none_or(|want| want == *got))
}

fn text(pattern: &[Option<u8>]) -> String {
    pattern.iter().map(|byte| byte.map_or("??".to_owned(), |b| format!("{b:02X}"))).collect::<Vec<_>>().join(" ")
}

/// Every (section, offset) where `pattern` matches, found from its first two fixed bytes in a row
fn find(code: &[&Section<'_>], pattern: &[Option<u8>]) -> Vec<(usize, usize)> {
    let anchor = pattern.windows(2).position(|pair| pair[0].is_some() && pair[1].is_some()).expect("two fixed bytes in a row");
    let (a, b) = (pattern[anchor].unwrap(), pattern[anchor + 1].unwrap());
    let mut out = Vec::new();
    for (index, section) in code.iter().enumerate() {
        let data = section.data;
        for at in 0..data.len().saturating_sub(1) {
            if data[at] == a && data[at + 1] == b && at >= anchor && matches_at(data, at - anchor, pattern) {
                out.push((index, at - anchor));
            }
        }
    }
    out
}

fn main() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let code: Vec<&Section<'_>> = image.sections.iter().filter(|section| section.is_code()).collect();
    let index = XrefIndex::build(&image);
    let overrides: Vec<(String, u32)> = std::env::args()
        .skip(2)
        .filter_map(|arg| {
            let (name, hex) = arg.split_once('=')?;
            let rva = u32::from_str_radix(hex.trim_start_matches("0x"), 16).ok()?;
            Some((name.to_owned(), rva))
        })
        .collect();
    let targets: Vec<(&str, u32)> = if overrides.is_empty() {
        native_map::BUILDERS.iter().chain(native_map::LAYOUTS).map(|b| (b.name, b.rva)).collect()
    } else {
        overrides.iter().map(|(n, r)| (n.as_str(), *r)).collect()
    };
    for (name, rva) in targets {
        let len = match image.function_containing(rva) {
            Some(function) if function.begin == rva && !function.guessed => (function.end - function.begin) as usize,
            _ => leaf_len(&image, rva),
        };
        let raw = image.read(rva, len).unwrap();
        let body: Masked = shape::mask(raw, rva).expect("decodes");
        let hash = shape::hash(&body);

        // Its own start
        let mut found = None;
        let first = ends(raw, rva).into_iter().find(|&end| end >= MIN_PATTERN).unwrap_or(len);
        let mut candidates = find(&code, &body[..first]);
        let mut counts = Vec::new();
        for end in ends(raw, rva).into_iter().filter(|&end| end >= first) {
            candidates.retain(|&(section, at)| matches_at(code[section].data, at, &body[..end]));
            counts.push((end, candidates.len()));
            if candidates.len() == 1 {
                found = Some(format!("Find::Start(\"{}\")", text(&body[..end])));
                break;
            }
        }
        // Copies of it that do exactly the same thing are as good as it
        let copies: Vec<u32> = candidates.iter().map(|&(section, at)| code[section].rva + at as u32).collect();
        let same = copies.len() > 1 && copies.iter().all(|&copy| shape::equivalent(&image, rva, copy, 3));
        let copies_prefix = counts.iter().find(|&&(_, count)| count == copies.len()).map(|&(end, _)| end);

        // Else a call to it
        if found.is_none() {
            let mut best: Option<(usize, String)> = None;
            let debug = std::env::var_os("SHAPES_DEBUG").is_some();
            if debug {
                eprintln!("{name}: {} call sites", index.calls_to(rva).count());
            }
            let mut sites: Vec<u32> = index.calls_to(rva).take(MAX_SITES).collect();
            if sites.is_empty() {
                // ELF PIE calls often go through a GOT slot (`FF 15 disp32`)
                let target_va = image.image_base + u64::from(rva);
                let mut got_slots = Vec::new();
                for section in &image.sections {
                    if section.is_code() {
                        continue;
                    }
                    for i in 0..section.data.len() / 8 {
                        let slot = section.rva + (i * 8) as u32;
                        if image.pointer(slot) == Some(target_va) {
                            got_slots.push(slot);
                        }
                    }
                }
                for slot in got_slots {
                    for site in index.references_to(slot) {
                        if image.read(site, 2) == Some(&[0xFF, 0x15]) {
                            sites.push(site);
                            if sites.len() >= MAX_SITES {
                                break;
                            }
                        }
                    }
                }
            }
            for site in sites {
                let Some(caller) = image.function_containing(site) else { continue };
                if debug {
                    eprintln!("  site {site:#x} in {:#x}..{:#x}", caller.begin, caller.end);
                }
                let caller_len = (caller.end - caller.begin) as usize;
                let Some(caller_raw) = image.read(caller.begin, caller_len) else { continue };
                let call = (site - caller.begin) as usize;
                let call_len = if image.read(site, 2) == Some(&[0xFF, 0x15]) { 6 } else { 5 };
                let window_end = call + call_len;
                // Only up to the call: code further on may not decode (jump tables)
                let Some(before) = caller_raw.get(..window_end) else { continue };
                let Some(caller_body) = shape::mask(before, caller.begin) else { continue };
                let starts: Vec<usize> = std::iter::once(0).chain(ends(before, caller.begin)).filter(|&start| start <= call).collect();
                if !starts.contains(&call) {
                    continue;
                }
                let mut candidates: Option<Vec<(usize, usize)>> = None;
                for &start in starts.iter().rev() {
                    let size = window_end - start;
                    if size > MAX_WINDOW || best.as_ref().is_some_and(|(best, _)| size >= *best) {
                        break;
                    }
                    if size < MIN_PATTERN {
                        continue;
                    }
                    let window = &caller_body[start..window_end];
                    let list = match candidates.take() {
                        None => find(&code, window).into_iter().map(|(section, at)| (section, at + window.len())).collect(),
                        Some(mut list) => {
                            list.retain(|&(section, end)| end >= window.len() && matches_at(code[section].data, end - window.len(), window));
                            list
                        }
                    };
                    if debug {
                        eprintln!("    window {size}: {} matches", list.len());
                    }
                    if list.len() == 1 {
                        best = Some((size, format!("Find::CallIn(\"{}\", {})", text(window), call - start)));
                        break;
                    }
                    candidates = Some(list);
                }
            }
            found = best.map(|(_, find)| find);
        }

        if found.is_none() && same {
            found = copies_prefix.map(|end| format!("Find::Start(\"{}\") /* {} equivalent copies */", text(&body[..end]), copies.len()));
        }
        // Else copies that differ in what they call, told apart by that
        let mut deep = 0;
        if found.is_none() && copies.len() > 1 {
            let mine = shape::deep_hash(&image, rva, len).expect("hashes");
            let alike = copies.iter().filter(|&&copy| shape::deep_hash(&image, copy, len) == Some(mine)).count();
            if alike == 1 {
                deep = mine;
                found =
                    copies_prefix.map(|end| format!("Find::Start(\"{}\") /* told from {} copies by what it calls */", text(&body[..end]), copies.len() - 1));
            }
        }
        let find = found.unwrap_or_else(|| "/* NOT FOUND */ Find::Start(\"\")".to_owned());
        println!("    Builder {{ name: \"{name}\", rva: {rva:#010x}, len: {len}, hash: {hash:#018x}, deep: {deep:#x}, find: {find} }},");
    }
}
