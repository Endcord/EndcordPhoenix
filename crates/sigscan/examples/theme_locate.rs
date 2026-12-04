//! Locates Phoenix's built-in colour theme data by signature: `cargo run --release --example theme_locate -- <exe>`
//!
//! Prints, with no hard-coded addresses:
//! - the embedded Mana theme JSON (`lea rdx,[rip+json]` / `mov r8d,len` in the one function that loads the panic text
//!   "built-in theme file parses"), its themes and token counts;
//! - the `theme(id) -> &'static Theme` accessor (`imul rcx,rax,<stride>` / `lea rax,[rip+THEMES]`), the THEMES static,
//!   its Once state and the per-theme stride;
//! - the colours offset inside a Theme (the `colors(id)` wrapper: `call theme; add rax,imm8`);
//! - the name -> field-offset map of the generated colour lookup, and whether it equals "4 * index in the JSON's
//!   alphabetical key order".
//!
//! Reads the file only.

use endcord_sigscan::{Image, Layout, Pattern, XrefIndex};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind, Register};

fn decode(image: &Image<'_>, begin: u32, end: u32) -> Vec<Instruction> {
    let code = image.read(begin, (end - begin) as usize).expect("function bytes");
    let mut decoder = Decoder::with_ip(64, code, begin as u64, DecoderOptions::NONE);
    let mut out = Vec::new();
    while decoder.can_decode() {
        out.push(decoder.decode());
    }
    out
}

/// The JSON object's keys at nesting depth `depth` below `from`, in order, up to the object's closing brace.
/// Deliberately tiny: the embedded file is machine-generated (no escapes inside keys).
fn colour_keys(json: &[u8]) -> Vec<Vec<String>> {
    let text = std::str::from_utf8(json).expect("utf-8 json");
    let mut themes = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("\"colors\": {") {
        let body = &rest[at + 11..];
        let close = body.find('}').expect("colors object closes");
        let keys = body[..close]
            .lines()
            .filter_map(|line| line.trim().strip_prefix('"').and_then(|line| line.split_once('"')).map(|(key, _)| key.to_owned()))
            .collect();
        themes.push(keys);
        rest = &body[close..];
    }
    themes
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: theme_locate <exe>");
    let bytes = std::fs::read(&path).expect("read exe");
    let image = Image::parse(&bytes, Layout::File).expect("parse PE");
    let index = XrefIndex::build(&image);

    // 1. The embedded JSON
    let loader = index.functions_using_string(&image, "built-in theme file parses");
    println!("functions loading \"built-in theme file parses\": {}", loader.len());
    let mut json = None;
    for function in &loader {
        let code = decode(&image, function.begin, function.end);
        for pair in code.windows(4) {
            let lea = &pair[0];
            if lea.mnemonic() != Mnemonic::Lea || lea.op0_register() != Register::RDX || !lea.is_ip_rel_memory_operand() {
                continue;
            }
            let Some(mov) =
                pair[1..].iter().find(|ins| ins.mnemonic() == Mnemonic::Mov && ins.op0_register() == Register::R8D && ins.op1_kind() == OpKind::Immediate32)
            else {
                continue;
            };
            let target = lea.ip_rel_memory_address() as u32;
            let length = mov.immediate32();
            if image.read(target, 1) == Some(b"{") {
                println!("  json: lea rdx at {:#x}, mov r8d at {:#x} -> rva {target:#x}, length {length:#x} ({length})", lea.ip(), mov.ip());
                json = Some((target, length));
            }
        }
    }
    let (json_rva, json_len) = json.expect("json located");
    let json_bytes = image.read(json_rva, json_len as usize).expect("json bytes");
    let themes = colour_keys(json_bytes);
    println!("  themes with a colors object: {}, keys per theme: {:?}", themes.len(), themes.iter().map(Vec::len).collect::<Vec<_>>());
    let sorted = themes.iter().all(|keys| keys.windows(2).all(|pair| pair[0] < pair[1]));
    println!("  keys strictly sorted in every theme: {sorted}; same key list in every theme: {}", themes.windows(2).all(|pair| pair[0] == pair[1]));

    // 2. The accessor and the static
    let accessor_sites = image.find_code(&Pattern::parse("48 69 C8 ?? ?? 00 00 48 8D 05").expect("pattern"));
    let mut accessor = None;
    for site in accessor_sites {
        let Some(function) = image.function_containing(site) else { continue };
        if function.end - function.begin > 0x80 {
            continue;
        }
        let code = decode(&image, function.begin, function.end);
        let imul = code.iter().find(|ins| ins.ip() as u32 == site).expect("imul decoded");
        let lea = code.iter().find(|ins| ins.ip() as u32 == site + 7).expect("lea decoded");
        let state = code.iter().find(|ins| ins.mnemonic() == Mnemonic::Mov && ins.op0_register() == Register::EAX && ins.is_ip_rel_memory_operand());
        let stride = imul.immediate32();
        let themes_rva = lea.ip_rel_memory_address() as u32;
        let Some(state) = state else { continue };
        let state_rva = state.ip_rel_memory_address() as u32;
        // the Once state sits right after [Theme; N]
        if !(state_rva - themes_rva).is_multiple_of(stride) {
            continue;
        }
        let count = (state_rva - themes_rva) / stride;
        let calls = index.calls_to(function.begin).count();
        println!(
            "accessor theme(id) at {:#x}..{:#x}: THEMES {themes_rva:#x}, stride {stride:#x}, {count} themes, Once state {state_rva:#x} (file value {:?}), {calls} direct call sites",
            function.begin,
            function.end,
            image.read(state_rva, 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        );
        accessor = Some((function.begin, themes_rva, stride, count));
    }
    let (accessor_rva, _, stride, _) = accessor.expect("accessor located");

    // 3. The colours offset: a tiny wrapper `call theme; add rax,imm8; ret`
    for site in index.calls_to(accessor_rva) {
        let Some(function) = image.function_containing(site) else { continue };
        if function.end - function.begin > 0x20 {
            continue;
        }
        let code = decode(&image, function.begin, function.end);
        if let Some(add) =
            code.iter().find(|ins| ins.mnemonic() == Mnemonic::Add && ins.op0_register() == Register::RAX && ins.op1_kind() == OpKind::Immediate8to64)
        {
            println!("colors(id) wrapper at {:#x}: colours at Theme + {:#x}", function.begin, add.immediate(1));
        }
    }

    // 4. The generated name -> &mut u32 lookup: a chain of (lea r8,[name]; mov r9d,len; call eq; ...; add rsi,off)
    let first = themes.first().and_then(|keys| keys.first()).expect("a first key");
    let mut lookups: Vec<u32> =
        image.find_string(first).into_iter().flat_map(|rva| index.functions_referencing(&image, rva)).map(|function| function.begin).collect();
    lookups.sort_unstable();
    lookups.dedup();
    for begin in lookups {
        let Some(function) = image.function_containing(begin) else { continue };
        let code = decode(&image, function.begin, function.end);
        let mut entries: Vec<(String, u64)> = Vec::new();
        let mut name: Option<(u32, u32)> = None;
        for ins in &code {
            match ins.mnemonic() {
                Mnemonic::Lea if ins.op0_register() == Register::R8 && ins.is_ip_rel_memory_operand() => name = Some((ins.ip_rel_memory_address() as u32, 0)),
                Mnemonic::Mov if ins.op0_register() == Register::R9D && ins.op1_kind() == OpKind::Immediate32 => {
                    if let Some((rva, _)) = name {
                        name = Some((rva, ins.immediate32()));
                    }
                }
                Mnemonic::Jne if entries.is_empty() => {
                    if let Some((rva, length)) = name.take() {
                        entries.push((String::from_utf8_lossy(image.read(rva, length as usize).unwrap_or_default()).into_owned(), 0));
                    }
                }
                Mnemonic::Add if ins.op0_register() == Register::RSI => {
                    if let Some((rva, length)) = name.take() {
                        entries.push((String::from_utf8_lossy(image.read(rva, length as usize).unwrap_or_default()).into_owned(), ins.immediate(1)));
                    }
                }
                Mnemonic::Sub if ins.op0_register() == Register::RSI => {
                    if let Some((rva, length)) = name.take() {
                        entries.push((
                            String::from_utf8_lossy(image.read(rva, length as usize).unwrap_or_default()).into_owned(),
                            ins.immediate(1).wrapping_neg(),
                        ));
                    }
                }
                _ => {}
            }
        }
        if entries.len() < 100 {
            continue;
        }
        let keys = &themes[0];
        let matches = entries.len() == keys.len() && entries.iter().enumerate().all(|(at, (name, offset))| *name == keys[at] && *offset == 4 * at as u64);
        if !matches {
            for (at, (name, offset)) in
                entries.iter().enumerate().filter(|(at, (name, offset))| keys.get(*at) != Some(name) || *offset != 4 * *at as u64).take(3)
            {
                println!("  mismatch at {at}: lookup {name:?} @ {offset:#x}, json {:?}", keys.get(at));
            }
        }
        println!(
            "name lookup at {:#x}..{:#x}: {} names, last offset {:#x}; equals 4*index in JSON key order: {matches}",
            function.begin,
            function.end,
            entries.len(),
            entries.last().map_or(0, |entry| entry.1)
        );
    }
    println!("Theme stride {stride:#x}: colours block = {} u32 + 1 f32 = {:#x} bytes", themes[0].len(), themes[0].len() * 4 + 4);
}
