//! The one-pass index must agree with the linear scan it replaces, on this test's own executable, in the file and as
//! Windows maps it. A locator built from the index must resolve this file's marker to exactly one function.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use endcord_sigscan::{Image, Layout, Manifest, Outcome, XrefIndex};

unsafe extern "C" {
    static __ImageBase: u8;
}

#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_xref_marker() -> &'static str {
    "endcord-xref-marker-9b4e7d"
}

static CALLS: AtomicUsize = AtomicUsize::new(0);

#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_xref_callee() -> usize {
    CALLS.fetch_add(1, Ordering::Relaxed)
}

#[inline(never)]
fn xref_caller() -> usize {
    endcord_xref_callee() + 1
}

fn call(function: fn() -> &'static str) -> &'static str {
    black_box(function)()
}

fn rva_of(address: usize) -> u32 {
    (address - &raw const __ImageBase as usize) as u32
}

/// Built reversed at run time, so this test's own code never points at the marker literal
fn marker_text() -> String {
    "d7e4b9-rekram-ferx-drocdne".chars().rev().collect()
}

fn file() -> Vec<u8> {
    std::fs::read(std::env::current_exe().unwrap()).unwrap()
}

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

fn sorted(mut rvas: Vec<u32>) -> Vec<u32> {
    rvas.sort_unstable();
    rvas
}

fn check(image: &Image<'_>) {
    // Keep the marker and the call reachable in release
    assert_eq!(call(endcord_xref_marker).len(), marker_text().len());
    assert!(xref_caller() >= 1);

    let index = XrefIndex::build(image);
    assert!(index.reference_count() > 100 && index.call_count() > 10, "a real index: {} refs, {} calls", index.reference_count(), index.call_count());

    // Index and linear scan agree on the marker's string site
    let site = *image.find_string(&marker_text()).first().expect("the marker is in read-only data");
    assert_eq!(sorted(index.references_to(site).collect()), sorted(image.references_to(site)), "references_to disagrees");

    // ... and on functions, string use, callers, and panic-location file
    let marker = image.function_containing(image.through_thunks(rva_of(endcord_xref_marker as *const () as usize))).unwrap();
    assert_eq!(index.functions_using_str(image, &marker_text()), [marker]);
    assert_eq!(index.functions_using_str(image, &marker_text()), image.functions_using_str(&marker_text()));
    assert_eq!(index.functions_using_string(image, &marker_text()), image.functions_using_string(&marker_text()));

    let callee = rva_of(endcord_xref_callee as *const () as usize);
    let calling = image.function_containing(image.through_thunks(rva_of(xref_caller as *const () as usize))).unwrap();
    assert_eq!(index.callers_of(image, callee), image.callers_of(callee));
    assert!(index.callers_of(image, callee).contains(&calling), "the caller should be found");

    let table = image.str_table();
    assert_eq!(index.functions_in_file(image, &table, "xref_index.rs"), image.functions_in_file(&table, "xref_index.rs"));

    // A manifest locator: the marker is the one function that loads the marker string
    let json = format!(r#"{{"locators":[{{"name":"marker","uses_str":[{:?}]}}]}}"#, marker_text());
    let manifest = Manifest::parse(&json).unwrap();
    let resolved = manifest.resolve(image, &index, &table);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].outcome, Outcome::Found(marker), "the locator should resolve to the marker alone");

    // A locator with no constraints is an error, not a match
    let empty = Manifest::parse(r#"{"locators":[{"name":"x"}]}"#).unwrap();
    assert_eq!(empty.resolve(image, &index, &table)[0].outcome, Outcome::Empty);

    // An intersection with nothing in common fails: the marker is a leaf with no panic location
    let none = format!(r#"{{"locators":[{{"name":"x","uses_str":[{:?}],"in_file":"xref_index.rs"}}]}}"#, marker_text());
    assert_eq!(Manifest::parse(&none).unwrap().resolve(image, &index, &table)[0].outcome, Outcome::None);

    // A locator that matches many is a failure, not a guess: this file has many functions with panic locations
    let many = Manifest::parse(r#"{"locators":[{"name":"x","in_file":"xref_index.rs"}]}"#).unwrap();
    assert!(matches!(many.resolve(image, &index, &table)[0].outcome, Outcome::Many(_)), "the whole file is many functions");
}

#[test]
fn index_matches_the_linear_scan_in_the_file() {
    let bytes = file();
    check(&Image::parse(&bytes, Layout::File).unwrap());
}

#[test]
fn index_matches_the_linear_scan_as_mapped() {
    let bytes = mapped(&file());
    check(&Image::parse(&bytes, Layout::Mapped).unwrap());
}
