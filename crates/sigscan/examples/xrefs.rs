//! Lists who points at an address: `cargo run --release --example xrefs -- <exe> <target>...`
//!
//! A target is an RVA (`0x1234`: every RIP-relative load/lea of it and every `call rel32` to it, with the containing
//! function) or a range `0x1000-0x2000` (every RIP-relative reference landing inside it). Also reports 8-byte absolute
//! pointers to the target found in data sections (relocated vtables/tables). Reads the file only.

use endcord_sigscan::{Image, Layout, XrefIndex};

fn parse_rva(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: xrefs <exe> <0xRVA | 0xLO-0xHI>...");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path).expect("read exe");
    let image = Image::parse(&bytes, Layout::File).expect("parse PE");
    let index = XrefIndex::build(&image);
    let base = image.image_base;
    let fname = |site: u32| match image.function_containing(site) {
        Some(function) => format!("{:#x}..{:#x}", function.begin, function.end),
        None => "?".to_owned(),
    };
    for target in args {
        if let Some((lo, hi)) = target.split_once('-') {
            let (Some(lo), Some(hi)) = (parse_rva(lo), parse_rva(hi)) else { continue };
            println!("\n##### references into {lo:#x}..{hi:#x}");
            for rva in lo..hi {
                for site in index.references_to(rva) {
                    println!("  ref  {site:#x} -> {rva:#x} (+{:#x})  in {}", rva - lo, fname(site));
                }
            }
            continue;
        }
        let Some(rva) = parse_rva(&target) else { continue };
        println!("\n##### {rva:#x}");
        for site in index.references_to(rva) {
            println!("  ref  {site:#x}  in {}", fname(site));
        }
        for site in index.calls_to(rva) {
            println!("  call {site:#x}  in {}", fname(site));
        }
        let absolute = (base + rva as u64).to_le_bytes();
        for section in image.sections.iter().filter(|section| !section.is_code()) {
            if section.name == ".pdata" || section.name == ".reloc" || section.name == ".xdata" {
                continue;
            }
            let mut at = 0;
            while at + 8 <= section.data.len() {
                if section.data[at..at + 8] == absolute {
                    println!("  ptr  {:#x} ({})", section.rva + at as u32, section.name);
                }
                at += 8;
            }
        }
    }
}
