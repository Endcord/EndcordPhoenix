//! A build where the manifest doesn't fully resolve is cached like any other, and read back with the misses named.

#[path = "../../sigscan/tests/build/mod.rs"]
mod build;

use build::{DATA, EM_X86_64, Elf, RODATA, TEXT};
use endcord::scan;
use endcord_sigscan::{Image, Layout};

#[test]
fn a_build_that_misses_a_locator_is_scanned_once() {
    let mut elf = Elf::new(EM_X86_64);
    elf.rodata = b"hello world\0".to_vec();
    elf.text = build::x86_functions(TEXT, RODATA, DATA);
    elf.data = [0u64.to_le_bytes(), 5u64.to_le_bytes()].concat();
    elf.functions = vec![(0, 0x20), (0x20, 0x20)];
    let bytes = elf.file();
    let image = Image::parse(&bytes, Layout::File).unwrap();

    let cache = std::env::temp_dir().join(format!("endcord-scan-cache-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();

    let first = scan::locate(&image, &cache, "stand-in").expect_err("nothing of Discord's is in this image");
    assert!(!first.from_cache);
    assert!(cache.join("stand-in.json").exists(), "the miss is cached too");
    let second = scan::locate(&image, &cache, "stand-in").expect_err("still a miss");
    assert!(second.from_cache, "the second start doesn't scan again");
    assert_eq!(second.statuses.len(), first.statuses.len(), "every locator is still listed");
    assert!(second.statuses.iter().all(|status| status.found.is_none() && status.problem.is_some()));
    _ = std::fs::remove_dir_all(&cache);
}
