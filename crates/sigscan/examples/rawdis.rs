//! Disassembles raw bytes at an RVA, for leaf functions the exception table doesn't cover:
//! `cargo run --release --example rawdis -- <exe> <rva> [bytes]` (bytes defaults to 0x80; stops at the first `ret`/`jmp`
//! unless a length is given). Data references are printed as RVAs, with printable bytes when they look like text.
//! Reads the file only.

use endcord_sigscan::{Image, Layout};
use iced_x86::{Decoder, DecoderOptions, Formatter, Instruction, IntelFormatter, Mnemonic};

fn parse(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(path), Some(rva)) = (args.first(), args.get(1).and_then(|a| parse(a))) else {
        eprintln!("usage: rawdis <exe> <rva> [hex length]");
        std::process::exit(2);
    };
    let fixed = args.get(2).and_then(|a| parse(a));
    let bytes = std::fs::read(path).expect("read exe");
    let image = Image::parse(&bytes, Layout::File).expect("parse");
    let length = fixed.unwrap_or(0x80) as usize;
    let code = image.read(rva, length).expect("readable");
    let base = image.image_base;
    let mut decoder = Decoder::with_ip(64, code, base + rva as u64, DecoderOptions::NONE);
    let mut formatter = IntelFormatter::new();
    formatter.options_mut().set_rip_relative_addresses(true);
    let mut instruction = Instruction::default();
    let mut text = String::new();
    while decoder.can_decode() {
        decoder.decode_out(&mut instruction);
        text.clear();
        formatter.format(&instruction, &mut text);
        let at = (instruction.ip() - base) as u32;
        let mut note = String::new();
        if instruction.is_ip_rel_memory_operand() {
            let target = (instruction.ip_rel_memory_address() - base) as u32;
            note = format!("data {target:#x}");
            if let Some(data) = image.read(target, 64) {
                let printable = data.iter().take_while(|&&b| (0x20..0x7f).contains(&b)).count();
                if printable >= 3 {
                    note = format!("{note} {:?}", String::from_utf8_lossy(&data[..printable]));
                }
            }
        }
        if matches!(instruction.mnemonic(), Mnemonic::Call | Mnemonic::Jmp) && instruction.near_branch64() != 0 {
            note = format!("-> {:#x}", instruction.near_branch64().wrapping_sub(base));
        }
        println!("  {at:>9x}  {text:<48} {}", if note.is_empty() { String::new() } else { format!("; {note}") });
        if fixed.is_none() && matches!(instruction.mnemonic(), Mnemonic::Ret | Mnemonic::Int3) {
            break;
        }
    }
}
