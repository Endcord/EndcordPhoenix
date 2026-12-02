//! Scans this test's own executable, in the file and in the layout Windows maps it in: a function must be found from
//! the string it uses, and another from the call made to it. Holds for debug and release builds.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use endcord_sigscan::{Image, Layout, Pattern, StrRef};

unsafe extern "C" {
    /// The MSVC linker's symbol for this module's load address
    static __ImageBase: u8;
}

/// A leaf: no stack frame, so no exception-table entry
#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_sigscan_marker() -> &'static str {
    "endcord-sigscan-marker-5f2c1a"
}

/// Its literal is the marker's first 15 bytes, which the compiler may store inside the marker itself
#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_sigscan_prefix_user() -> &'static str {
    "endcord-sigscan"
}

/// The side effect keeps release builds from deleting the call to it
static CALLS: AtomicUsize = AtomicUsize::new(0);

#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_sigscan_callee() -> usize {
    CALLS.fetch_add(1, Ordering::Relaxed)
}

#[inline(never)]
fn caller() -> usize {
    endcord_sigscan_callee() + 1
}

/// Through a pointer the optimizer can't see into, so no caller of the marker gets its constant copied in
fn call(function: fn() -> &'static str) -> &'static str {
    black_box(function)()
}

fn rva_of(address: usize) -> u32 {
    (address - &raw const __ImageBase as usize) as u32
}

/// Built at run time from a reversed literal, so this test's own code never points at the marker
fn marker_text() -> String {
    "a1c2f5-rekram-nacsgis-drocdne".chars().rev().collect()
}

/// Panics carry their source file as a `&str` in data, so the table must hold this file and lead back to its code
fn check_str_table(image: &Image<'_>) {
    let table = image.str_table();
    assert!(table.len() > 50, "{} &str pointers is too few", table.len());

    let mine: Vec<&StrRef> = table.iter().filter(|entry| image.str_text(entry).is_some_and(|text| text.ends_with("self_scan.rs"))).collect();
    assert!(!mine.is_empty(), "this file's panic locations are missing");
    for entry in &mine {
        let text = image.str_text(entry).expect("checked above");
        assert_eq!(text.len(), entry.length as usize);
        assert!(text.contains("self_scan"), "{text:?}");
    }

    let functions = image.functions_in_file(&table, "self_scan.rs");
    assert!(!functions.is_empty(), "nothing loads this file's panic locations");
    let unwrapping = image.function_containing(image.through_thunks(rva_of(mapped as *const () as usize)));
    assert!(functions.contains(&unwrapping.expect("mapped() is in the table")), "mapped() unwraps, so it should be found");

    assert!(image.functions_in_file(&table, "a-file-that-is-not-here.rs").is_empty());
}

fn file() -> Vec<u8> {
    std::fs::read(std::env::current_exe().unwrap()).unwrap()
}

/// Headers, then each section at its RVA, as the Windows loader lays it out
fn mapped(file: &[u8]) -> Vec<u8> {
    let image = Image::parse(file, Layout::File).unwrap();
    let pe = u32::from_le_bytes(file[0x3c..0x40].try_into().unwrap()) as usize;
    let optional = pe + 24;
    let size_of_image = u32::from_le_bytes(file[optional + 56..optional + 60].try_into().unwrap()) as usize;
    let size_of_headers = u32::from_le_bytes(file[optional + 60..optional + 64].try_into().unwrap()) as usize;
    let mut out = vec![0u8; size_of_image];
    out[..size_of_headers].copy_from_slice(&file[..size_of_headers]);
    for section in &image.sections {
        let at = section.rva as usize;
        out[at..at + section.data.len()].copy_from_slice(section.data);
    }
    out
}

fn check(image: &Image<'_>) {
    assert_eq!(call(endcord_sigscan_marker).len() + call(endcord_sigscan_prefix_user).len(), marker_text().len() + 15);
    assert!(caller() >= 1);
    assert!(image.function_count() > 100, "the exception table is read");

    let marker_code = image.through_thunks(rva_of(endcord_sigscan_marker as *const () as usize));
    let marker = image.function_containing(marker_code).unwrap();
    assert_eq!(marker.begin, marker_code, "the function starts where its symbol points");
    assert!(marker.guessed, "the marker is a leaf: bounds from the padding around it");
    let prefix_user = image.function_containing(image.through_thunks(rva_of(endcord_sigscan_prefix_user as *const () as usize))).unwrap();

    let strings = image.find_string(&marker_text());
    assert_eq!(strings.len(), 1, "the marker is in read-only data once");
    assert_eq!(image.functions_using_str(&marker_text()), [marker]);
    assert!(!image.functions_using_str(&marker_text()).contains(&prefix_user), "a shorter literal at the same address isn't a use");
    assert!(image.functions_using_string(&marker_text()).contains(&marker));

    let callee_entry = rva_of(endcord_sigscan_callee as *const () as usize);
    let caller_code = image.through_thunks(rva_of(caller as *const () as usize));
    let calling = image.function_containing(caller_code).unwrap();
    assert!(!calling.guessed && calling.begin == caller_code, "{calling:?}");
    assert!(image.callers_of(callee_entry).contains(&calling), "{:?} should include {calling:?}", image.callers_of(callee_entry));

    // A pattern with the displacement wildcarded finds the same instruction
    check_str_table(image);

    let reference = image.references_to(strings[0]).into_iter().find(|&at| marker.begin <= at && at < marker.end).unwrap();
    let bytes = image.read(reference, 3).unwrap();
    let pattern = Pattern::parse(&format!("{:02X} {:02X} {:02X} ?? ?? ?? ??", bytes[0], bytes[1], bytes[2])).unwrap();
    assert!(image.find_code(&pattern).contains(&reference));
    assert_eq!(image.function_containing(reference), Some(marker));
}

#[test]
fn finds_its_own_functions_in_the_file() {
    let bytes = file();
    check(&Image::parse(&bytes, Layout::File).unwrap());
}

#[test]
fn finds_its_own_functions_as_mapped() {
    let bytes = mapped(&file());
    check(&Image::parse(&bytes, Layout::Mapped).unwrap());
}
