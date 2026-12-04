//! Where Discord keeps its built-in theme file: one JSON text in read-only data, which the theme initialiser hands to
//! the parser as `lea rdx, [rip+text]; mov r8d, length`. The initialiser is the one function that names the panic
//! message "built-in theme file parses". Only reads; `theme.rs` writes.

use endcord_common::theme_patch::{self, ThemeFile};
use endcord_sigscan::{Image, StrRef, XrefIndex};
use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind, Register};
use serde::{Deserialize, Serialize};

const ANCHOR: &str = "built-in theme file parses";

/// The theme file's place in the image
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThemeText {
    pub rva: u32,
    pub length: u32,
}

/// Finds the theme file and checks it reads as one
pub fn locate(image: &Image<'_>, index: &XrefIndex, _table: &[StrRef]) -> Result<ThemeText, String> {
    let functions = index.functions_using_string(image, ANCHOR);
    let [function] = functions[..] else {
        return Err(format!("{} functions name {ANCHOR:?}, want 1", functions.len()));
    };
    let bytes = image.read(function.begin, (function.end - function.begin) as usize).ok_or("the theme initialiser isn't readable")?;
    let mut decoder = Decoder::with_ip(64, bytes, function.begin as u64, DecoderOptions::NONE);
    let code: Vec<_> = std::iter::from_fn(|| decoder.can_decode().then(|| decoder.decode())).collect();
    let mut found = Vec::new();
    for (at, instruction) in code.iter().enumerate() {
        if instruction.mnemonic() != Mnemonic::Lea || instruction.memory_base() != Register::RIP || instruction.op0_register() != Register::RDX {
            continue;
        }
        let length = code[at + 1..code.len().min(at + 4)].iter().find_map(|next| {
            (next.mnemonic() == Mnemonic::Mov
                && next.op0_kind() == OpKind::Register
                && next.op0_register() == Register::R8D
                && next.op1_kind() == OpKind::Immediate32)
                .then(|| next.immediate32())
        });
        if let Some(length) = length {
            found.push(ThemeText { rva: instruction.memory_displacement64() as u32, length });
        }
    }
    let [text] = found[..] else {
        return Err(format!("the theme initialiser loads {} text/length pairs, want 1", found.len()));
    };
    read(image, text)?;
    Ok(text)
}

/// The file's bytes and its colour spans, when `text` still is Discord's theme file
pub fn read<'a>(image: &Image<'a>, text: ThemeText) -> Result<(&'a [u8], ThemeFile), String> {
    if !(0x100..=0x0100_0000).contains(&text.length) {
        return Err(format!("{} bytes is no theme file", text.length));
    }
    let bytes = image.read(text.rva, text.length as usize).ok_or("the theme file isn't readable")?;
    let utf8 = std::str::from_utf8(bytes).map_err(|_| "the theme file isn't UTF-8")?;
    let file = theme_patch::scan(utf8)?;
    for base in ["dark", "light"] {
        if !file.slots.iter().any(|slot| slot.id == base) {
            return Err(format!("the theme file has no {base:?} theme"));
        }
    }
    Ok((bytes, file))
}
