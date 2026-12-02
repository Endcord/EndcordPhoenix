//! Disassembles functions of a client build with what they touch spelled out:
//! `cargo run --release --example disasm -- <exe> <target>...`
//!
//! A target is an RVA (`0x1234`, the function containing it), `str:<text>` (every function loading that `&str`),
//! `file:<path suffix>` (every function with a panic location in that file), or `callers:<rva>` (who calls the function
//! at that RVA). Each call is labelled with the source files its target panics in, each data reference with the text it
//! points at, so a function can be read without symbols. Reads the file only.

use std::collections::{BTreeSet, HashMap};

use endcord_sigscan::{Function, Image, Layout, StrRef, XrefIndex};
use iced_x86::{Decoder, DecoderOptions, Formatter, Instruction, IntelFormatter, Mnemonic, OpKind};

struct Atlas<'a> {
    image: Image<'a>,
    index: XrefIndex,
    /// A `&str`'s pointer slot to its text
    strs: HashMap<u32, &'a str>,
    /// A function's start to the source files its panics name
    files: HashMap<u32, BTreeSet<&'a str>>,
    table: Vec<StrRef>,
}

impl<'a> Atlas<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let image = Image::parse(bytes, Layout::File).unwrap_or_else(|error| {
            eprintln!("{error}");
            std::process::exit(1);
        });
        let index = XrefIndex::build(&image);
        let table = image.str_table();
        let mut strs = HashMap::new();
        let mut files: HashMap<u32, BTreeSet<&str>> = HashMap::new();
        for entry in &table {
            let Some(text) = image.str_text(entry) else { continue };
            strs.insert(entry.pointer, text);
            if text.ends_with(".rs") {
                for site in index.references_to(entry.pointer) {
                    if let Some(function) = image.function_containing(site) {
                        files.entry(function.begin).or_default().insert(short(text));
                    }
                }
            }
        }
        Atlas { image, index, strs, files, table }
    }

    fn label(&self, function: &Function) -> String {
        let files = self.files.get(&function.begin).map(|files| files.iter().copied().collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let guessed = if function.guessed { " (guessed bounds)" } else { "" };
        format!("{:#x}..{:#x}{guessed} {files}", function.begin, function.end)
    }

    /// What a data address holds: a `&str` slot, a string, or nothing worth printing
    fn describe_data(&self, rva: u32) -> Option<String> {
        if let Some(text) = self.strs.get(&rva) {
            return Some(format!("&str {:?}", clip(text)));
        }
        let bytes = self.image.read(rva, 96)?;
        let printable = bytes.iter().take_while(|&&b| (0x20..0x7f).contains(&b) || b == b'\n' || b == b'\t').count();
        (printable >= 4).then(|| format!("bytes {:?}", clip(&String::from_utf8_lossy(&bytes[..printable]))))
    }

    fn disassemble(&self, function: &Function) {
        println!("\n=== {}", self.label(function));
        let Some(code) = self.image.read(function.begin, (function.end - function.begin) as usize) else {
            println!("  (not readable)");
            return;
        };
        let base = self.image.image_base;
        let mut decoder = Decoder::with_ip(64, code, base + function.begin as u64, DecoderOptions::NONE);
        let mut formatter = IntelFormatter::new();
        formatter.options_mut().set_rip_relative_addresses(true);
        let mut text = String::new();
        let mut instruction = Instruction::default();
        while decoder.can_decode() {
            decoder.decode_out(&mut instruction);
            text.clear();
            formatter.format(&instruction, &mut text);
            let rva = (instruction.ip() - base) as u32;
            let mut note = String::new();
            if instruction.is_ip_rel_memory_operand() {
                let target = (instruction.ip_rel_memory_address() - base) as u32;
                note = self.describe_data(target).unwrap_or_else(|| format!("data {target:#x}"));
            }
            if matches!(instruction.mnemonic(), Mnemonic::Call | Mnemonic::Jmp) && instruction.op0_kind() == OpKind::NearBranch64 {
                let target = self.image.through_thunks((instruction.near_branch64() - base) as u32);
                let inside = target >= function.begin && target < function.end;
                if !inside {
                    note = match self.image.function_containing(target) {
                        Some(callee) if callee.begin == target => format!("-> {}", self.label(&callee)),
                        Some(callee) => format!("-> {target:#x} inside {}", self.label(&callee)),
                        None => format!("-> {target:#x}"),
                    };
                }
            }
            if note.is_empty() {
                println!("  {rva:>9x}  {text}");
            } else {
                println!("  {rva:>9x}  {text:<48} ; {note}");
            }
        }
    }
}

fn short(path: &str) -> &str {
    path.rsplit_once("libdiscord/").map_or(path, |(_, tail)| tail)
}

fn clip(text: &str) -> String {
    let text: String = text.chars().take(80).collect();
    text
}

fn parse_rva(text: &str) -> Option<u32> {
    u32::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: disasm <exe> <0xRVA | str:TEXT | file:SUFFIX | callers:0xRVA>...");
        std::process::exit(2);
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|error| {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    });
    let atlas = Atlas::new(&bytes);
    for target in args {
        if let Some(text) = target.strip_prefix("str:") {
            let functions = atlas.index.functions_using_str(&atlas.image, text);
            println!("\n##### {} function(s) load &str {text:?}", functions.len());
            functions.iter().for_each(|function| atlas.disassemble(function));
        } else if let Some(text) = target.strip_prefix("string:") {
            let functions = atlas.index.functions_using_string(&atlas.image, text);
            println!("\n##### {} function(s) reference {text:?}", functions.len());
            functions.iter().for_each(|function| atlas.disassemble(function));
        } else if let Some(suffix) = target.strip_prefix("file:") {
            let functions = atlas.index.functions_in_file(&atlas.image, &atlas.table, suffix);
            println!("\n##### {} function(s) panic in *{suffix}", functions.len());
            for function in &functions {
                println!("  {}", atlas.label(function));
            }
        } else if let Some(rva) = target.strip_prefix("callers:").and_then(parse_rva) {
            let callers = atlas.index.callers_of(&atlas.image, rva);
            println!("\n##### {} caller(s) of {rva:#x}", callers.len());
            for caller in &callers {
                println!("  {}", atlas.label(caller));
            }
        } else if let Some(rva) = parse_rva(&target) {
            match atlas.image.function_containing(rva) {
                Some(function) => atlas.disassemble(&function),
                None => println!("\n{rva:#x} is in no function"),
            }
        } else {
            eprintln!("{target}: not a target");
        }
    }
}
