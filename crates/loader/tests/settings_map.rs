//! Real-build check for `settings_map::derive`: on the installed Phoenix build every derived address must be the one
//! measured by hand (and proven live) on that build. Ignored by default because it needs the installed Discord.exe:
//!
//! `cargo test -p endcord-loader --test settings_map -- --ignored --nocapture`
//!
//! `ENDCORD_PHOENIX_EXE` points it at another Discord.exe. On a new build the measured values below won't match, but the
//! derivation should still succeed: run with `--nocapture` to see the new map.

use endcord::settings_map::{self, SettingsMap};
use endcord_sigscan::{Image, Layout, XrefIndex};

fn installed_exe() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("ENDCORD_PHOENIX_EXE") {
        return path.into();
    }
    let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is set");
    std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe")
}

fn derive() -> SettingsMap {
    derive_with(|_, _| {})
}

fn derive_with(check: impl FnOnce(&Image<'_>, &SettingsMap)) -> SettingsMap {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let index = XrefIndex::build(&image);
    let table = image.str_table();
    let started = std::time::Instant::now();
    let map = settings_map::derive(&image, &index, &table).unwrap_or_else(|error| panic!("derive failed: {error}"));
    println!("derived in {} ms: {map:#x?}", started.elapsed().as_millis());
    check(&image, &map);
    map
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn derives_the_addresses_measured_on_the_installed_build() {
    let map = derive();
    if std::env::var_os("ENDCORD_PHOENIX_EXE").is_some() {
        return; // another build: deriving at all is the check
    }
    assert_eq!(map.sidebar, (0x0028_139a, 0x0028_4207));
    assert_eq!(map.sections, (0x0830_0137, 0x0830_08ce));
    assert_eq!(map.section_view, (0x0027_86fb, 0x0027_aacb));
    assert_eq!(map.filter, (0x0810_c6da, 0x0810_c732));
    assert_eq!(map.section_load, (0x0027_48c5, 0x0027_56a7));
    assert_eq!(map.loop_bound, 0x0028_2809);
    assert_eq!(map.loop_bound_imm, 0x0028_280c);
    assert_eq!(map.groups, 6);
    assert_eq!(map.group_table, 0x1305_1fb0);
    assert_eq!(map.table_leas, vec![(0x0028_281d, 7), (0x0028_28f1, 7)]);
    assert_eq!(map.flag_table, 0x1305_6a44);
    assert_eq!(map.flag_lea, (0x0028_2ae0, 7));
    assert_eq!(map.section_offset, 0x5d3);
    assert_eq!(map.max_section_id, 0x1d);
    assert_eq!(map.selected_call, Some((0x0028_29b9, 0x0830_010f)));
    assert_eq!(map.title, Some((0x0028_966f, 0x0028_9878)));
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_borrowed_icons_are_the_ones_measured() {
    // Developer, Connected Apps, Appearance, Registered Games, Data & Privacy and System: the sections the Endcord rows
    // borrow icons from, and their flags on this build (the first four as the hand-measured version wrote them).
    derive_with(|image, map| {
        if std::env::var_os("ENDCORD_PHOENIX_EXE").is_some() {
            return;
        }
        for (id, flag) in [(0x10u32, 0x0007u16), (0x12, 0x0177), (0x0b, 0x01ae), (0x13, 0x0137), (0x02, 0x022b), (0x0e, 0x0170)] {
            let bytes = image.read(map.flag_table + id * 2, 2).expect("the flag table is readable");
            assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), flag, "icon flag of section {id:#x}");
        }
    });
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn finds_discords_theme_file() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let index = XrefIndex::build(&image);
    let table = image.str_table();
    let text = endcord::theme_locate::locate(&image, &index, &table).unwrap_or_else(|error| panic!("{error}"));
    println!("theme file at {:#x}, {:#x} bytes; fingerprint {:?}", text.rva, text.length, endcord::scan::fingerprint(&bytes));
    let (file_bytes, file) = endcord::theme_locate::read(&image, text).unwrap();
    assert_eq!(file.slots.iter().map(|slot| slot.id.as_str()).collect::<Vec<_>>(), ["dark", "light", "midnight", "darker"]);
    assert!(file.slots.iter().all(|slot| slot.colors.len() > 500));
    // Every built-in Endcord theme plans cleanly against the real file, and its friendly tokens all land.
    for entry in endcord_common::theme::builtins() {
        let plan = endcord_common::theme_patch::plan(file_bytes, &file, &entry.theme).unwrap();
        assert!(plan.skipped.is_empty(), "{}: {:?}", entry.id, plan.skipped);
        assert!(!plan.writes.is_empty());
        let mut copy = file_bytes.to_vec();
        endcord_common::theme_patch::apply_to(&mut copy, &plan);
        assert_eq!(endcord_common::theme_patch::scan(std::str::from_utf8(&copy).unwrap()).unwrap(), file);
        println!("{}: {} tokens, {} writes", entry.id, plan.tokens_set, plan.writes.len());
    }
    if std::env::var_os("ENDCORD_PHOENIX_EXE").is_none() {
        assert_eq!((text.rva, text.length), (0x16de_b1b8, 0x3_6652));
    }
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_native_page_builders_are_where_they_were_measured() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    if endcord::scan::fingerprint(&bytes).as_deref() != Some(endcord::native_map::MEASURED_BUILD) {
        println!("not the measured build; the native page stays off there");
        return;
    }
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    endcord::native_map::verify(&image).unwrap_or_else(|error| panic!("{error}"));
}
