//! Site finder for reading code without unwind entries: `cargo run --release --example sbscan -- <exe> <target>...`
//!
//! A target is `raw:<rva>:<len>` (linear disassembly of `len` bytes, both hex), `refs:<rva>` (every RIP-relative
//! load/lea of that address, with the function each site is in), `calls:<rva>` (every `call rel32` to it, by site), or
//! `pat:<bytes>` (code matches of a byte pattern such as `48 8B 40 28 ?? ??`). Reads the file only.

use endcord_sigscan::{Image, Layout, Pattern, XrefIndex};
use iced_x86::{Decoder, DecoderOptions, Formatter, Instruction, IntelFormatter, Mnemonic, OpKind};

fn hex(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

fn site_label(image: &Image<'_>, site: u32) -> String {
    match image.function_containing(site) {
        Some(function) => format!("{site:#x} in {:#x}..{:#x}{}", function.begin, function.end, if function.guessed { " (guessed)" } else { "" }),
        None => format!("{site:#x} in no function"),
    }
}

fn raw(image: &Image<'_>, rva: u32, length: u32) {
    println!("\n=== raw {rva:#x} +{length:#x}");
    let Some(code) = image.read(rva, length as usize) else {
        println!("  (not readable)");
        return;
    };
    let base = image.image_base;
    let mut decoder = Decoder::with_ip(64, code, base + rva as u64, DecoderOptions::NONE);
    let mut formatter = IntelFormatter::new();
    formatter.options_mut().set_rip_relative_addresses(true);
    let mut text = String::new();
    let mut instruction = Instruction::default();
    while decoder.can_decode() {
        decoder.decode_out(&mut instruction);
        text.clear();
        formatter.format(&instruction, &mut text);
        let at = (instruction.ip() - base) as u32;
        let mut note = String::new();
        if instruction.is_ip_rel_memory_operand() {
            note = format!("data {:#x}", instruction.ip_rel_memory_address() - base);
        }
        if matches!(instruction.mnemonic(), Mnemonic::Call | Mnemonic::Jmp) && instruction.op0_kind() == OpKind::NearBranch64 {
            note = format!("-> {:#x}", image.through_thunks((instruction.near_branch64() - base) as u32));
        }
        if note.is_empty() {
            println!("  {at:>9x}  {text}");
        } else {
            println!("  {at:>9x}  {text:<48} ; {note}");
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: sbscan <exe> <raw:RVA:LEN | refs:RVA | calls:RVA | pat:BYTES>...");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|error| {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    });
    let image = Image::parse(&bytes, Layout::File).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(1);
    });
    let mut index = None;
    for target in args {
        if let Some(rest) = target.strip_prefix("raw:") {
            let mut parts = rest.split(':');
            match (parts.next().and_then(hex), parts.next().and_then(hex)) {
                (Some(rva), Some(length)) => raw(&image, rva, length),
                _ => eprintln!("{target}: want raw:RVA:LEN"),
            }
        } else if let Some(rva) = target.strip_prefix("refs:").and_then(hex) {
            let index = index.get_or_insert_with(|| XrefIndex::build(&image));
            let sites: Vec<u32> = index.references_to(rva).collect();
            println!("\n##### {} reference(s) to {rva:#x}", sites.len());
            sites.iter().for_each(|&site| println!("  {}", site_label(&image, site)));
        } else if let Some(rva) = target.strip_prefix("calls:").and_then(hex) {
            let index = index.get_or_insert_with(|| XrefIndex::build(&image));
            let sites: Vec<u32> = index.calls_to(rva).collect();
            println!("\n##### {} call(s) to {rva:#x}", sites.len());
            sites.iter().for_each(|&site| println!("  {}", site_label(&image, site)));
        } else if let Some(text) = target.strip_prefix("pat:") {
            match Pattern::parse(text) {
                Ok(pattern) => {
                    let sites = image.find_code(&pattern);
                    println!("\n##### {} match(es) of {text:?}", sites.len());
                    sites.iter().take(200).for_each(|&site| println!("  {}", site_label(&image, site)));
                }
                Err(error) => eprintln!("{error}"),
            }
        } else {
            eprintln!("{target}: not a target");
        }
    }
}
