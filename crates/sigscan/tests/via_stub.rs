//! A `via_stub` locator must follow the same call shape Phoenix uses for the access gate: a page calls a small stub,
//! the stub's first call is the read, and the page calls the read too. This test plants that shape in its own executable
//! and resolves it from the manifest, in the file and as Windows maps it.
#![cfg(all(windows, target_arch = "x86_64"))]

use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};

use endcord_sigscan::{Image, Layout, Manifest, Outcome, XrefIndex};

unsafe extern "C" {
    static __ImageBase: u8;
}

/// Unique to this test so `uses_str` has one answer
const PAGE_MARKER: &str = "endcord-via-stub-page-4a7c1b";

static CALLS: AtomicUsize = AtomicUsize::new(0);

#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_via_stub_read() -> usize {
    CALLS.fetch_add(1, Ordering::Relaxed)
}

#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_via_stub_stub() -> usize {
    // The read is this stub's first call; the arithmetic after it keeps the call from being a tail call.
    let read = endcord_via_stub_read();
    black_box(read).wrapping_add(1)
}

#[inline(never)]
#[unsafe(no_mangle)]
pub fn endcord_via_stub_page() -> usize {
    let marker = PAGE_MARKER;
    // The page calls the stub and then the read, exactly as Phoenix's blocked page does.
    let stub = endcord_via_stub_stub();
    let read = endcord_via_stub_read();
    // Keep the literal and its length materialized in this function, which is what `uses_str` looks for.
    black_box((marker.as_ptr(), marker.len(), stub, read));
    stub.wrapping_add(read)
}

fn rva_of(address: usize) -> u32 {
    (address - &raw const __ImageBase as usize) as u32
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

fn check(image: &Image<'_>) {
    // Keep every function reachable in release
    assert!(endcord_via_stub_page() > 0);

    let index = XrefIndex::build(image);
    let table = image.str_table();
    let json =
        format!(r#"{{"locators":[{{"name":"page","uses_str":[{PAGE_MARKER:?}]}}],"gates":[{{"name":"read","via_stub":{{"caller":"page","max_size":64}}}}]}}"#);
    let manifest = Manifest::parse(&json).unwrap();
    let resolved = manifest.resolve(image, &index, &table);
    let page = image.function_containing(image.through_thunks(rva_of(endcord_via_stub_page as *const () as usize))).unwrap();
    assert_eq!(resolved[0].outcome, Outcome::Found(page), "the page should resolve by its literal");

    let gates = manifest.resolve_gates(image, &index, &table, &resolved);
    let read = image.function_containing(image.through_thunks(rva_of(endcord_via_stub_read as *const () as usize))).unwrap();
    assert_eq!(gates.len(), 1);
    assert_eq!(gates[0].outcome, Outcome::Found(read), "the read should resolve through the stub");

    // A stub constraint on a name that didn't resolve is a dependency miss, not a wildcard
    let missing = Manifest::parse(r#"{"locators":[],"gates":[{"name":"x","via_stub":{"caller":"nope"}}]}"#).unwrap();
    assert_eq!(missing.resolve_gates(image, &index, &table, &[])[0].outcome, Outcome::Dependency("nope".into()));

    // Only the consecutive [stub, read] pair may produce a result: a caller with no stub is no match
    let page_only = Manifest::parse(&format!(
        r#"{{"locators":[{{"name":"page","uses_str":[{PAGE_MARKER:?}]}}],"gates":[{{"name":"read","via_stub":{{"caller":"page","max_size":1}}}}]}}"#
    ))
    .unwrap();
    let narrow = page_only.resolve(image, &index, &table);
    assert_eq!(page_only.resolve_gates(image, &index, &table, &narrow)[0].outcome, Outcome::None, "a one-byte stub can't hold a call");
}

#[test]
fn via_stub_resolves_in_the_file() {
    let bytes = file();
    check(&Image::parse(&bytes, Layout::File).unwrap());
}

#[test]
fn via_stub_resolves_as_mapped() {
    let bytes = mapped(&file());
    check(&Image::parse(&bytes, Layout::Mapped).unwrap());
}
