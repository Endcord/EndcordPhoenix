//! Lists the source files a build was compiled from: `cargo run --release --example paths -- <exe> [filter]`. Panic
//! sites keep their file path as a `&str` in data, so each `.rs` path is printed once with how many functions load it.

use std::collections::BTreeMap;

use endcord_sigscan::{Image, Layout, XrefIndex};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: paths <exe> [filter]");
        std::process::exit(2);
    };
    let filter = args.next();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    });
    let image = Image::parse(&bytes, Layout::File).unwrap_or_else(|error| {
        eprintln!("{path}: {error}");
        std::process::exit(1);
    });
    let index = XrefIndex::build(&image);
    let table = image.str_table();

    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    for entry in &table {
        let Some(text) = image.str_text(entry) else { continue };
        if !text.ends_with(".rs") || text.len() < 4 {
            continue;
        }
        if filter.as_deref().is_some_and(|filter| !text.contains(filter)) {
            continue;
        }
        *files.entry(text).or_default() += index.references_to(entry.pointer).count();
    }
    for (file, references) in &files {
        println!("{references:>6}  {file}");
    }
    eprintln!("{} source files", files.len());
}
