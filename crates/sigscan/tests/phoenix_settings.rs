//! Real-build check for `manifests/phoenix-settings.json`: every settings locator must resolve to exactly the function it
//! was measured at on the installed Phoenix build. The build isn't in CI, so the test is ignored by default:
//!
//! `cargo test -p endcord-sigscan --test phoenix_settings -- --ignored`
//!
//! `ENDCORD_PHOENIX_EXE` points it at another Discord.exe; the default is the usual Phoenix install. A build that
//! doesn't match these ranges fails here on purpose: the locators are per build, and the page must turn itself off then.
#![cfg(windows)]

use endcord_sigscan::{Image, Layout, Manifest, Outcome, XrefIndex};

const MANIFEST: &str = include_str!("../../../manifests/phoenix-settings.json");

/// The RVA ranges measured on the build with fingerprint `dc603c93-1ef36000-1ee6c2a8`
const MEASURED: [(&str, u32, u32); 3] = [
    ("settings.sections", 0x0830_0137, 0x0830_08ce),
    ("settings.sidebar", 0x0028_139a, 0x0028_4207),
    ("settings.section_view", 0x0027_86fb, 0x0027_aacb),
];

fn installed_exe() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("ENDCORD_PHOENIX_EXE") {
        return path.into();
    }
    let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA is set on Windows");
    std::path::PathBuf::from(local).join("DiscordPhoenix").join("app").join("Discord.exe")
}

#[test]
#[ignore = "needs the installed Phoenix Discord.exe"]
fn settings_locators_resolve_to_their_measured_functions() {
    let path = installed_exe();
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let image = Image::parse(&bytes, Layout::File).expect("the build parses");
    let index = XrefIndex::build(&image);
    let table = image.str_table();
    let manifest = Manifest::parse(MANIFEST).expect("the settings manifest parses");
    let resolved = manifest.resolve(&image, &index, &table);

    assert_eq!(resolved.len(), MEASURED.len(), "the manifest lists a locator this test doesn't know");
    for (name, begin, end) in MEASURED {
        let entry = resolved.iter().find(|entry| entry.name == name).unwrap_or_else(|| panic!("{name} is not in the manifest"));
        match &entry.outcome {
            Outcome::Found(function) => {
                assert!(!function.guessed, "{name}: the exception table should bound it");
                assert_eq!((function.begin, function.end), (begin, end), "{name} moved");
            }
            other => panic!("{name} did not resolve to one function: {other:?}"),
        }
    }
}
