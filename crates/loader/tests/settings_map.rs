//! Checks `settings_map::derive` against addresses measured by hand on the installed Phoenix build. Ignored by default:
//! `cargo test -p endcord-loader --test settings_map -- --ignored --nocapture` (`ENDCORD_PHOENIX_EXE` picks another
//! Discord.exe). On a new build the values won't match, but derivation should still succeed and print the new map.
#![cfg(windows)]

use endcord::settings_map::{self, SettingsMap};
use endcord_sigscan::{Image, Layout, XrefIndex};

fn installed_exe() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("ENDCORD_PHOENIX_EXE") {
        return path.into();
    }
    let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is set");
    std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe")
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
    let map = derive_with(|image, map| {
        // The four hooked functions need exception-table bounds. Hooks refuse guessed ones, which would drop the rows.
        for (name, (begin, end)) in [("filter", map.filter), ("sections", map.sections), ("section_view", map.section_view), ("section_load", map.section_load)]
        {
            let function = image.function_containing(begin).unwrap_or_else(|| panic!("{name} is a function"));
            assert_eq!((function.begin, function.end, function.guessed), (begin, end, false), "{name}");
        }
    });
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
    // Developer, Connected Apps and Registered Games: the sections the Endcord rows borrow icons from, and their flags
    // on this build (as the hand-measured version wrote them).
    derive_with(|image, map| {
        if std::env::var_os("ENDCORD_PHOENIX_EXE").is_some() {
            return;
        }
        for (id, flag) in [(0x10u32, 0x0007u16), (0x12, 0x0177), (0x13, 0x0137)] {
            let bytes = image.read(map.flag_table + id * 2, 2).expect("the flag table is readable");
            assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), flag, "icon flag of section {id:#x}");
        }
    });
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_native_page_builders_are_found_where_they_were_measured_and_by_search() {
    use endcord::native_map::{self, BUILDERS};
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let measured: Vec<u32> = BUILDERS.iter().map(|builder| builder.rva).collect();
    let started = std::time::Instant::now();
    // What a new build goes through: nothing known, every builder found from its code alone
    let searched = native_map::search(&image, BUILDERS).unwrap_or_else(|error| panic!("{error}"));
    println!("searched in {} ms", started.elapsed().as_millis());
    if endcord::scan::fingerprint(&bytes).as_deref() != Some(native_map::MEASURED_BUILD) {
        return; // another build: finding them all is the check
    }
    assert_eq!(searched, measured);
    assert_eq!(native_map::resolve(&image, BUILDERS, &[]).unwrap(), measured);
    let layouts: Vec<u32> = native_map::LAYOUTS.iter().map(|layout| layout.rva).collect();
    assert_eq!(native_map::search(&image, native_map::LAYOUTS).unwrap(), layouts);
    let accessor = BUILDERS.iter().find(|builder| builder.name == "interactivity_of").unwrap().rva;
    let site = native_map::hitbox_site(&image, accessor, None).unwrap();
    assert_eq!(native_map::hitbox_site(&image, accessor, Some(site)).unwrap(), site);
    assert!(native_map::hitbox_site(&image, accessor + 1, None).is_err(), "only a call to the accessor counts");
    // A cached address that no longer holds the builder is passed over
    let wrong: Vec<u32> = measured.iter().map(|rva| rva + 0x10).collect();
    assert_eq!(native_map::resolve(&image, BUILDERS, &wrong).unwrap(), measured);
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn icon_numbers_are_read_from_discords_own_table() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let started = std::time::Instant::now();
    let numbers = endcord::native_map::icon_numbers(&image).unwrap_or_else(|error| panic!("{error}"));
    println!("icon table read in {} ms", started.elapsed().as_millis());
    if endcord::scan::fingerprint(&bytes).as_deref() == Some(endcord::native_map::MEASURED_BUILD) {
        assert_eq!(numbers, endcord::native_map::measured_icon_numbers());
    }
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn a_builder_whose_code_changed_is_refused() {
    use endcord::native_map::{BUILDERS, holds};
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    if endcord::scan::fingerprint(&bytes).as_deref() != Some(endcord::native_map::MEASURED_BUILD) {
        return;
    }
    for builder in BUILDERS {
        assert!(holds(&image, builder, builder.rva), "{}", builder.name);
        let mut changed = *builder;
        changed.hash ^= 1;
        assert!(!holds(&image, &changed, builder.rva), "{}", builder.name);
    }
    // The switch's label and description setters share their code; each is still told from the other
    let label = BUILDERS.iter().find(|builder| builder.name == "switch_label").unwrap();
    let description = BUILDERS.iter().find(|builder| builder.name == "switch_description").unwrap();
    assert_ne!(label.rva, description.rva);
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_typing_function_is_found_by_its_shape() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let index = endcord::scan::LazyIndex::new(&image);
    let function = endcord::typing::derive(&index).unwrap_or_else(|error| panic!("{error}"));
    println!("typing: {:#x}..{:#x}", function.begin, function.end);
    if std::env::var_os("ENDCORD_PHOENIX_EXE").is_none() {
        // Measured by hand on this build: the `typing` command's call into `ops\typing.rs`
        assert_eq!((function.begin, function.end), (0x5e96dd0, 0x5e971a8));
    }
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn a_found_function_comes_from_the_cache_next_time() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let folder = std::env::temp_dir().join(format!("endcord-cached-{}", std::process::id()));
    let paths = endcord_common::Paths::at(folder.clone());
    let first = endcord::cached::function(&image, &paths, "member-since", "test", || endcord::member_since::derive(&image)).unwrap();
    let again = endcord::cached::function(&image, &paths, "member-since", "test", || panic!("searched again")).unwrap();
    assert_eq!(first, again);
    // A cache whose bytes no longer match is searched past
    let cache = paths.cache().join("member-since-test.json");
    let text = std::fs::read_to_string(&cache).unwrap().replace(&format!("\"begin\":{}", first.begin), &format!("\"begin\":{}", first.begin + 1));
    std::fs::write(&cache, text).unwrap();
    let searched = endcord::cached::function(&image, &paths, "member-since", "test", || Ok(first)).unwrap();
    assert_eq!(searched, first);
    _ = std::fs::remove_dir_all(folder);
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_member_since_date_helper_is_found_from_its_call_site() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let function = endcord::member_since::derive(&image).unwrap_or_else(|error| panic!("{error}"));
    println!("member since: {:#x}..{:#x}", function.begin, function.end);
    if std::env::var_os("ENDCORD_PHOENIX_EXE").is_none() {
        // The 0x1e-byte wrapper called after `(id >> 22) + 1420070400000` at 0xacfe2ad
        assert_eq!((function.begin, function.end), (0x4afe773, 0x4afe791));
    }
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn your_own_actions_are_found_by_their_shapes() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let index = endcord::scan::LazyIndex::new(&image);
    let found = endcord::actions::derive(&index);
    let count = |kind: usize| found.iter().filter(|(k, _)| *k == kind).count();
    println!("relationships {}, group DMs {}, leaving a server {}", count(0), count(1), count(2));
    for (kind, function) in &found {
        println!("  {kind} {:#x}..{:#x}", function.begin, function.end);
    }
    assert!(count(0) > 0 && count(1) > 0 && count(2) > 0, "every kind is found");
    assert!(found.len() <= 160, "no more than the loader hooks");
    for (_, function) in &found {
        assert!(
            endcord_hook::plan(image.read(function.begin, (function.end - function.begin) as usize).unwrap(), 0x1000).is_ok(),
            "{:#x} can be hooked",
            function.begin
        );
    }
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_serde_sites_are_found_by_their_shapes() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let index = endcord::scan::LazyIndex::new(&image);
    let sites = endcord::serde_hooks::derive(&index);
    println!("{sites:#x?}");
    let (message, voice, profile) = (sites.message.expect("message"), sites.voice.expect("voice"), sites.profile.expect("profile"));
    let attachment = sites.attachment.expect("attachment");
    let media = sites.media.expect("media");
    if std::env::var_os("ENDCORD_PHOENIX_EXE").is_none() {
        // Measured by hand on this build: the body's `content` String, `VoiceStateUpdate.self_mute`, and the profile
        // parser `(out, bytes, len)`
        assert_eq!((message.begin, message.offset), (0x648b3e0, 0xe0));
        assert_eq!((voice.begin, voice.offset), (0xdb530f0, 0x58));
        assert_eq!(profile.begin, 0xf396dbc);
        // An attachment's `filename` String, with `uploaded_filename` right after it
        assert_eq!((attachment.begin, attachment.offset), (0x648b1c0, 0x28));
        // The media loader's entry, its request's address at +0x18
        assert_eq!((media.begin, media.offset), (0x67e3a8f, 0x18));
    }
    for site in [message, voice, profile, attachment, media] {
        assert!(endcord_hook::plan(image.read(site.begin, (site.end - site.begin) as usize).unwrap(), 0x1000).is_ok(), "{:#x} can be hooked", site.begin);
    }
}

/// File offset of the pointer table to Discord's icon names (numbered alphabetically) on the measured build
const ICON_NAME_TABLE: usize = 0x1562_d4c8;

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_named_icons_are_the_ones_measured() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    if endcord::scan::fingerprint(&bytes).as_deref() != Some(endcord::native_map::MEASURED_BUILD) {
        println!("not the measured build; the native page stays off there");
        return;
    }
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    // Each entry points at its name. Names are stored back to back, so one ends where the next starts.
    let pointers: Vec<u64> = (0..800)
        .map(|index| u64::from_le_bytes(bytes[ICON_NAME_TABLE + index * 8..ICON_NAME_TABLE + index * 8 + 8].try_into().unwrap()))
        .take_while(|&pointer| pointer > image.image_base && pointer < image.image_base + 0x2000_0000)
        .collect();
    let starts: std::collections::HashSet<u64> = pointers.iter().copied().collect();
    let name = |index: usize| -> String {
        let rva = (pointers[index] - image.image_base) as u32;
        let text = image.read(rva, 48).expect("the name is readable");
        let length = (1..48).find(|&at| starts.contains(&(pointers[index] + at as u64)) || !text[at].is_ascii_alphanumeric()).unwrap_or(48);
        String::from_utf8_lossy(&text[..length]).into_owned()
    };
    for &(wanted, id) in endcord::native_map::ICON_NAMES {
        assert_eq!(name(usize::from(id)), wanted, "icon {id:#x}");
    }
    for (id, wanted) in [
        (endcord::native_map::ICON_SETTINGS, "Settings"),
        (endcord::native_map::ICON_CLOSE, "XSmall"),
        (endcord::native_map::ICON_PENCIL, "Pencil"),
        (0x02a9, "Warning"),
    ] {
        assert_eq!(name(usize::from(id)), wanted, "icon {id:#x}");
    }
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn discord_lets_the_scroll_wheel_through_its_own_floating_layers() {
    // BlockMouseExceptScroll (2) is a value Discord itself writes to an Interactivity's hitbox behaviour, through the
    // accessor the page uses: `call interactivity_of; mov byte ptr [rax+4dfh],2`
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    if endcord::scan::fingerprint(&bytes).as_deref() != Some(endcord::native_map::MEASURED_BUILD) {
        return;
    }
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let accessor = endcord::native_map::BUILDERS.iter().find(|builder| builder.name == "interactivity_of").unwrap().rva;
    let mut found = 0;
    for site in [0x04e8_3edd_u32, 0x07cf_8024] {
        let code = image.read(site, 13).expect("readable");
        let call = i32::from_le_bytes(code[1..5].try_into().unwrap());
        let target = (site as i64 + 5 + call as i64) as u32;
        let behaviour = u32::from_le_bytes(code[8..12].try_into().unwrap());
        if code[0] == 0xe8 && target == accessor && code[5] == 0x90 && code[6..8] == [0xc6, 0x80] && behaviour as usize == endcord::native_map::HITBOX_BEHAVIOR
        {
            assert_eq!(code[12], endcord::native_map::BLOCK_MOUSE_EXCEPT_SCROLL);
            found += 1;
        }
    }
    assert_eq!(found, 2, "both of Discord's own uses were read");
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn phoenix_draws_the_gradients_the_colour_picker_writes() {
    // The quad shader's own reflection (its RDEF chunk) names each field of gpui's Background with its offset: the
    // picker writes a linear gradient there, field by field, so they must sit where it writes them
    use endcord::native_map::style;
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let needle: &[u8] = b"gradient_angle_or_pattern_height\0colors\0color\0percentage\0";
    let at = bytes.windows(needle.len()).position(|window| window == needle).expect("the quad shader is in the build");
    let rdef = bytes[..at].windows(4).rposition(|window| window == b"RDEF").expect("its reflection");
    let size = u32::from_le_bytes(bytes[rdef + 4..rdef + 8].try_into().unwrap()) as usize;
    let chunk = &bytes[rdef + 8..rdef + 8 + size];
    let named = |offset: u32, name: &str| chunk[offset as usize..].starts_with(name.as_bytes()) && chunk[offset as usize + name.len()] == 0;
    // Members are (name, type, offset), each a u32
    let words: Vec<u32> = chunk.as_chunks::<4>().0.iter().map(|word| u32::from_le_bytes(*word)).collect();
    let offset_of = |name: &str| -> Option<u32> {
        words.windows(3).find_map(|member| ((member[0] as usize) < chunk.len() && named(member[0], name) && member[2] < 0x100).then_some(member[2]))
    };
    let fields = [
        ("tag", 0),
        ("color_space", 4),
        ("solid", 8),
        ("gradient_angle_or_pattern_height", style::GRADIENT_ANGLE),
        ("colors", style::GRADIENT_STOPS),
        ("pad", style::GRADIENT_STOPS + 40),
    ];
    for (name, offset) in fields {
        assert_eq!(offset_of(name), Some(offset as u32), "{name}");
    }
    assert_eq!((offset_of("color"), offset_of("percentage")), (Some(0), Some(16)), "a stop: its colour, then where it sits");
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn the_gateway_frame_hook_has_real_bounds() {
    // Hooks refuse bounds only guessed (a function the exception table doesn't list): the gateway hook must not be one
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let fingerprint = endcord::scan::fingerprint(&bytes).expect("a fingerprint");
    let cache = std::env::temp_dir().join(format!("endcord-locate-{}", std::process::id()));
    _ = std::fs::remove_dir_all(&cache);
    for pass in ["derived", "cached"] {
        let located = endcord::scan::locate(&image, &cache, &fingerprint).unwrap_or_else(|located| located);
        let (_, frame) = located.functions.iter().find(|(name, _)| name == "gateway.frame").unwrap_or_else(|| panic!("found when {pass}"));
        assert!(!frame.guessed, "gateway.frame's bounds are the exception table's when {pass}");
    }
    _ = std::fs::remove_dir_all(&cache);
}
