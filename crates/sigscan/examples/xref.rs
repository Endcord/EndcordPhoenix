//! Lists the code that takes the address of a data RVA RIP-relatively (lea/mov/movups), with the function each
//! reference sits in: `cargo run --release --example xref -- <exe> <rva>...`. Meant for vtables and statics that
//! no string names. Reads the file only.

use endcord_sigscan::{Image, Layout, XrefIndex};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: xref <exe> <rva>...");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path).expect("read exe");
    let image = Image::parse(&bytes, Layout::File).expect("parse");
    let index = XrefIndex::build(&image);
    for target in args {
        let Ok(rva) = u32::from_str_radix(target.trim_start_matches("0x"), 16) else { continue };
        let sites: Vec<u32> = index.references_to(rva).collect();
        println!("{rva:#x}: {} reference(s)", sites.len());
        for site in sites.iter().take(40) {
            match image.function_containing(*site) {
                Some(function) => println!("  {site:#x} in {:#x}..{:#x}", function.begin, function.end),
                None => println!("  {site:#x} (no function)"),
            }
        }
    }
}
