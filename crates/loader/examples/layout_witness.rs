//! Lists the functions whose code uses every one of a set of field offsets, smallest first: candidates for a function
//! that pins a struct's layout. `cargo run --release -p endcord-loader --example layout_witness -- <hex offset>...`

use endcord::shape;
use endcord_sigscan::{Image, Layout};

fn main() {
    let wanted: Vec<i64> = std::env::args().skip(1).map(|arg| i64::from_str_radix(arg.trim_start_matches("0x"), 16).expect("hex offset")).collect();
    let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is set");
    let path = std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe");
    let bytes = std::fs::read(&path).expect("reads");
    let image = Image::parse(&bytes, Layout::File).expect("parses");
    let mut found = Vec::new();
    for section in image.sections.iter().filter(|section| section.is_code()) {
        let mut rva = section.rva;
        let end = section.rva + section.data.len() as u32;
        while rva < end {
            let Some(function) = image.function_containing(rva).filter(|function| !function.guessed && function.begin == rva) else {
                rva += 1;
                continue;
            };
            let len = (function.end - function.begin) as usize;
            if let Some(code) = image.read(rva, len) {
                let offsets = shape::displacements(code, rva);
                if wanted.iter().all(|offset| offsets.contains(offset)) {
                    found.push((len, rva));
                }
            }
            rva = function.end.max(rva + 1);
        }
    }
    found.sort_unstable();
    for (len, rva) in found.iter().take(20) {
        println!("{rva:#010x} len {len}");
    }
    println!("{} functions use all {} offsets", found.len(), wanted.len());
}
