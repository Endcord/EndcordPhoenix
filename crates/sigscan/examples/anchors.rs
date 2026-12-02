//! Reports what a client build can be located by: `cargo run --release --example anchors -- <exe> <text>...`
//!
//! Each argument after the path is a string to look for, or `@file` to take one string per line from a file, which
//! keeps paths and quotes out of the shell. For every one it prints where the string sits in read-only data and which
//! functions load it, so a locator can be judged before any code depends on it. Reads the file only.

use std::time::Instant;

use endcord_sigscan::{Function, Image, Layout};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: anchors <exe> <text>...");
        std::process::exit(2);
    };
    let mut anchors: Vec<String> = Vec::new();
    for argument in args {
        match argument.strip_prefix('@') {
            Some(list) => match std::fs::read_to_string(list) {
                Ok(text) => anchors.extend(text.lines().filter(|line| !line.is_empty()).map(str::to_owned)),
                Err(error) => {
                    eprintln!("{list}: {error}");
                    std::process::exit(1);
                }
            },
            None => anchors.push(argument),
        }
    }

    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{path}: {error}");
            std::process::exit(1);
        }
    };
    let image = match Image::parse(&bytes, Layout::File) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("{path}: {error}");
            std::process::exit(1);
        }
    };

    println!("{path}: {:.1} MiB, base {:#x}", bytes.len() as f64 / (1 << 20) as f64, image.image_base);
    println!("{} functions in the exception table", image.function_count());
    let mut code = 0usize;
    let mut constant = 0usize;
    for section in &image.sections {
        let kind = if section.is_code() {
            code += section.data.len();
            "code"
        } else if section.is_constant_data() {
            constant += section.data.len();
            "read-only"
        } else {
            "other"
        };
        println!("  {:<10} {:>12} bytes  {kind}", section.name, section.data.len());
    }
    println!("{} MiB of code, {} MiB read-only", code >> 20, constant >> 20);

    let started = Instant::now();
    let table = image.str_table();
    println!("{} &str pointers in data, found in {:?}", table.len(), started.elapsed());

    for anchor in &anchors {
        let started = Instant::now();
        let sites = image.find_string(anchor);
        let strict = image.functions_using_str(anchor);
        let loose = image.functions_using_string(anchor);
        println!("\n{anchor:?}");
        if sites.is_empty() {
            println!("  not in read-only data");
            continue;
        }
        println!("  {} place(s) in read-only data: {}", sites.len(), list(sites.iter().map(|rva| format!("{rva:#x}"))));
        println!("  {:>3} function(s) load it with its length{}", strict.len(), verdict(&strict));
        println!("  {:>3} function(s) reference it at all: {}", loose.len(), list(loose.iter().map(describe)));
        let through = image.functions_in_file(&table, anchor);
        println!("  {:>3} function(s) load a &str ending with it: {}", through.len(), list(through.iter().map(describe)));
        println!("  took {:?}", started.elapsed());
    }
}

/// A single match is what a locator wants; several mean the anchor needs narrowing
fn verdict(functions: &[Function]) -> String {
    match functions {
        [] => ": nothing — the literal may be inlined or merged".into(),
        [only] => format!(": {} <- usable as is", describe(only)),
        many => format!(": {} <- too many, narrow it", list(many.iter().map(describe))),
    }
}

fn describe(function: &Function) -> String {
    let guessed = if function.guessed { " guessed" } else { "" };
    format!("{:#x}..{:#x}{guessed}", function.begin, function.end)
}

fn list(items: impl Iterator<Item = String>) -> String {
    let items: Vec<String> = items.take(8).collect();
    items.join(", ")
}
