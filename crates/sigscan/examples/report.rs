//! Runs a locator manifest over a whole build: `cargo run --release --example report -- <exe> <manifest.json>`.
//!
//! Builds the cross-reference index once, resolves every locator, and prints the single function each found or why it
//! didn't. Exits non-zero if any locator failed, so it can gate a new build in CI. Reads the files only.

use std::process::ExitCode;
use std::time::Instant;

use endcord_sigscan::{Image, Layout, Manifest, Outcome, XrefIndex};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(exe), Some(manifest_path), None) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: report <exe> <manifest.json>");
        return ExitCode::from(2);
    };

    let bytes = match std::fs::read(&exe) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{exe}: {error}");
            return ExitCode::from(1);
        }
    };
    let image = match Image::parse(&bytes, Layout::File) {
        Ok(image) => image,
        Err(error) => {
            eprintln!("{exe}: {error}");
            return ExitCode::from(1);
        }
    };
    let manifest = match std::fs::read_to_string(&manifest_path).map_err(|e| e.to_string()).and_then(|json| Manifest::parse(&json).map_err(|e| e.to_string())) {
        Ok(manifest) => manifest,
        Err(error) => {
            eprintln!("{manifest_path}: {error}");
            return ExitCode::from(1);
        }
    };

    println!("{exe}: {:.1} MiB, {} functions in the exception table", bytes.len() as f64 / (1 << 20) as f64, image.function_count());

    let started = Instant::now();
    let index = XrefIndex::build(&image);
    let indexed = started.elapsed();
    println!("index: {} references, {} calls, built in {indexed:?}", index.reference_count(), index.call_count());

    let started = Instant::now();
    let table = image.str_table();
    let resolved = manifest.resolve(&image, &index, &table);
    let took = started.elapsed();
    println!("{} &str in data; {} locator(s) resolved in {took:?}\n", table.len(), resolved.len());

    let mut failures = 0;
    for entry in &resolved {
        match &entry.outcome {
            Outcome::Found(function) => {
                let guessed = if function.guessed { " (guessed bounds)" } else { "" };
                println!("  ok    {:<28} {:#x}..{:#x}{guessed}", entry.name, function.begin, function.end);
            }
            Outcome::Empty => {
                failures += 1;
                println!("  EMPTY {:<28} no constraints", entry.name);
            }
            Outcome::None => {
                failures += 1;
                println!("  NONE  {:<28} nothing matched", entry.name);
            }
            Outcome::Many(hits) => {
                failures += 1;
                let where_ = hits.iter().take(8).map(|f| format!("{:#x}", f.begin)).collect::<Vec<_>>().join(", ");
                println!("  MANY  {:<28} {} matched: {where_}", entry.name, hits.len());
            }
        }
    }

    if failures == 0 {
        println!("\nall {} locator(s) resolved", resolved.len());
        ExitCode::SUCCESS
    } else {
        println!("\n{failures} locator(s) failed");
        ExitCode::FAILURE
    }
}
