//! Discord functions and layouts the in-Discord page draws with, measured on one Phoenix build (see
//! docs/SETTINGS-PAGE.md). On any build each function is found by the shape of its code or of a call to it, and only
//! used if its whole body, addresses aside, is the code that was measured. A builder whose code changed in any way
//! turns the page off rather than being called with a layout it no longer has.

use std::collections::HashSet;
use std::sync::OnceLock;

use endcord_sigscan::{Image, Pattern};

use crate::shape;

/// The build everything here was measured on (`scan::fingerprint`)
#[cfg(windows)]
pub const MEASURED_BUILD: &str = "cd130163-21f0d000-21f0b8cc";
#[cfg(not(windows))]
pub const MEASURED_BUILD: &str = "2be0f5f6e0b5bd08830840ff";

/// How a builder is found on a build where it moved
#[derive(Debug, Clone, Copy)]
pub enum Find {
    /// A masked prefix of its own code that is unique in the measured build
    Start(&'static str),
    /// A unique masked run of code ending in a call to it, the call this many bytes in
    CallIn(&'static str, usize),
}

/// A builder as measured: where, how long and what its masked body hashes to
#[derive(Debug, Clone, Copy)]
pub struct Builder {
    pub name: &'static str,
    pub rva: u32,
    pub len: usize,
    pub hash: u64,
    /// When non-zero, [`shape::deep_hash`] must match too: copies of one generic that differ only in what they call
    pub deep: u64,
    pub find: Find,
}

// Phoenix 2.0 also has `Text::new`, `Switch::label` and `Switch::description` overloads that take `String` or
// rich-text lists. The table measures the `SharedString` overloads the page calls. Selecting another overload makes
// Discord free the 24-byte `SharedString` as a `String` or span list.
#[rustfmt::skip]
pub const WINDOWS_BUILDERS: &[Builder] = &[
    Builder { name: "div", rva: 0x0cfd6e10, len: 367, hash: 0x6b1b501ad25cd5c4, deep: 0x0, find: Find::Start("55 56 57 48 81 EC 40 05 00 00 48 8D AC 24 80 00 00 00 48 C7 85 B8 04 00 00 FE FF FF FF 48 89 CE") },
    Builder { name: "flex", rva: 0x0cfff490, len: 109, hash: 0x896d45b8106bea9c, deep: 0x0, find: Find::Start("55 56 48 83 EC 38 48 8D 6C 24 30 48 C7 45 00 FE FF FF FF 48 89 CE 48 8B 02 48 85 C0 74 06 80 78 10 00 74 2A 48 8B 42 08 48 8B 80 48 04 00 00 C6 80 77 02 00 00 01") },
    Builder { name: "flex_col", rva: 0x0cfff830, len: 109, hash: 0x0243c19c5725c803, deep: 0x0, find: Find::Start("55 56 48 83 EC 38 48 8D 6C 24 30 48 C7 45 00 FE FF FF FF 48 89 CE 48 8B 02 48 85 C0 74 06 80 78 10 00 74 2A 48 8B 42 08 48 8B 80 48 04 00 00 C6 80 78 02 00 00 01") },
    Builder { name: "gap", rva: 0x0b1e3ff0, len: 97, hash: 0x371f9dfb25fc4f06, deep: 0x0, find: Find::CallIn("48 8D 95 10 06 00 00 66 0F 6F D0 E8 ?? ?? ?? ??", 11) },
    Builder { name: "push_child", rva: 0x0cf37880, len: 9, hash: 0x7af47ceaefe3531e, deep: 0x0, find: Find::CallIn("0F 29 4A 10 48 8B 8D 10 01 00 00 E8 ?? ?? ?? ??", 11) },
    Builder { name: "div_into_any", rva: 0x0216479c, len: 449, hash: 0x0408dcd87ed3531a, deep: 0x0, find: Find::CallIn("48 89 F9 E8 ?? ?? ?? ?? C6 85 1F 07 00 00 00 48 89 F1 48 89 FA E8 ?? ?? ?? ??", 21) },
    Builder { name: "shared_string", rva: 0x0dd06383, len: 113, hash: 0xf7c8bdf0ec7569f4, deep: 0x0, find: Find::Start("41 57 41 56 56 57 53 48 83 EC 40 4C 89 C7 48 89 D3 48 89 CE 4C 8D 74 24 28 4C 89 F1 E8 ?? ?? ?? ?? 41 80 3E FF") },
    Builder { name: "text_new", rva: 0x0b0ee790, len: 345, hash: 0xf97711f3069b5035, deep: 0x0, find: Find::Start("55 41 56 56 57 53 48 81 EC F0 02 00 00 48 8D AC 24 80 00 00 00 48 C7 85 68 02 00 00 FE FF FF FF 4C 89 CE 4D 89 C6") },
    Builder { name: "text_into_any", rva: 0x0b4b53a0, len: 142, hash: 0xc8c1e0c2f7937c35, deep: 0x0, find: Find::Start("56 48 81 EC B0 06 00 00 48 89 CE 48 8D 4C 24 38") },
    Builder { name: "switch_new", rva: 0x0f53d388, len: 410, hash: 0xe80be3fced70d673, deep: 0x0, find: Find::Start("55 56 57 53 48 81 EC 38 04 00 00 48 8D AC 24 80 00 00 00 48 C7 85 B0 03 00 00 FE FF FF FF 44 88 CB") },
    Builder { name: "switch_label", rva: 0x0ab42510, len: 186, hash: 0x087f0937760780d1, deep: 0x0, find: Find::Start("55 56 48 83 EC 48 48 8D 6C 24 40 48 C7 45 00 FE FF FF FF 4C 89 45 F8 48 89 CE 48 8D 82 98 00 00 00") },
    Builder { name: "switch_description", rva: 0x096ba811, len: 176, hash: 0xaecf0fdb1ad3d816, deep: 0x0, find: Find::Start("55 56 48 83 EC 48 48 8D 6C 24 40 48 C7 45 00 FE FF FF FF 4C 89 45 F8 48 89 CE 48 89 55 F0 48 8D 8A B0 00 00 00 48 89 4D E8 E8 ?? ?? ?? ??") },
    Builder { name: "switch_into_any", rva: 0x0aabc580, len: 142, hash: 0xf5bc1a70b03c7868, deep: 0x0, find: Find::Start("56 48 81 EC E0 05 00 00 48 89 CE 48 8D 4C 24 30 41 B8 60 02 00 00 E8 ?? ?? ?? ?? C7 84 24 C0 05 00 00 00 00 00 00 48 C7 84 24 90 02 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 C8 05 00 00 48 C7 44 24 20 00 00 00 00 C6 84 24 D8 05 00 00 00 48 C7 84 24 10 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 B0 05 00 00 48 C7 84 24 B8 05 00 00 17 00 00 00") },
    Builder { name: "app_notify", rva: 0x0b929330, len: 1577, hash: 0x36e3d046841e7e33, deep: 0x0, find: Find::Start("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC F8 00 00 00 48 8D AC 24 80 00 00 00 48 C7 45 70 FE FF FF FF 45 89 C6 41 89 D7") },
    Builder { name: "style_of", rva: 0x0cfeb2f0, len: 60, hash: 0x3471f9f256c18709, deep: 0x0, find: Find::Start("48 83 EC 28 48 8B 01 48 85 C0 74 06 80 78 10 00 74 10") },
    Builder { name: "card_new", rva: 0x0a7015f0, len: 149, hash: 0xa97314a1cfd90e61, deep: 0x0, find: Find::Start("55 56 48 81 EC C8 02 00 00 48 8D AC 24 80 00 00 00 48 C7 85 40 02 00 00 FE FF FF FF 48 89 CE 48 C7 85 28 02 00 00 00 00 00 00") },
    Builder { name: "card_push", rva: 0x0975ba5e, len: 41, hash: 0x9f940cc8859dbb09, deep: 0x0, find: Find::Start("48 83 EC 48 48 81 C1 80 02 00 00 0F 10 02 0F 10 4A 10") /* 2 equivalent copies */ },
    Builder { name: "card_into_any", rva: 0x0ab1a860, len: 142, hash: 0xaa982798742c2312, deep: 0x0, find: Find::Start("56 48 81 EC 20 06 00 00 48 89 CE 48 8D 4C 24 30") },
    Builder { name: "divider_new", rva: 0x0a730f00, len: 48, hash: 0xcf69e7a3736aa86d, deep: 0x0, find: Find::Start("56 48 83 EC 20 48 89 CE E8 ?? ?? ?? ?? C6 86 8A 02 00 00 03") },
    Builder { name: "divider_into_any", rva: 0x0ab27710, len: 142, hash: 0x8d5f998d7267ed7d, deep: 0x0, find: Find::Start("56 48 81 EC 10 06 00 00 48 89 CE 48 8D 4C 24 30 41 B8 90 02 00 00 E8 ?? ?? ?? ?? C7 84 24 F0 05 00 00 00 00 00 00 48 C7 84 24 C0 02 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 F8 05 00 00 48 C7 44 24 20 00 00 00 00 C6 84 24 08 06 00 00 00 48 C7 84 24 40 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 E0 05 00 00 48 C7 84 24 E8 05 00 00 21 00 00 00") },
    Builder { name: "clickable_new", rva: 0x096bc066, len: 414, hash: 0x943ab4f8e9ae6c6e, deep: 0x0, find: Find::Start("55 56 48 81 EC 98 01 00 00 48 8D AC 24 80 00 00 00 48 C7 85 10 01 00 00 FE FF FF FF 4C 89 8D 00 01 00 00") },
    Builder { name: "clickable_into_any", rva: 0x0b4981d0, len: 142, hash: 0x6e0a2878389ee459, deep: 0x0, find: Find::Start("56 48 81 EC 60 06 00 00 48 89 CE 48 8D 8C 24 58 03 00 00") },
    Builder { name: "icon_into_any", rva: 0x0aa93930, len: 167, hash: 0x1c03b3c4bb9cf171, deep: 0x0, find: Find::Start("56 48 81 EC C0 03 00 00 48 89 CE 0F 10 02 0F 10 4A 10 0F 10 52 20 0F 10 5A 30 0F 11 9C 24 80 03 00 00 0F 11 94 24 70 03 00 00 0F 11 8C 24 60 03 00 00 0F 11 84 24 50 03 00 00 C7 84 24 A0 03 00 00 00 00 00 00 48 C7 44 24 30 02 00 00 00 0F 57 C0 0F 11 84 24 A8 03 00 00 48 C7 44 24 20 00 00 00 00 C6 84 24 B8 03 00 00 00 48 C7 84 24 B0 02 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 90 03 00 00 48 C7 84 24 98 03 00 00 1B 00 00 00") },
    Builder { name: "theme_of", rva: 0x0b6d8f80, len: 367, hash: 0xed4d41083c052a9c, deep: 0x0, find: Find::Start("56 57 53 48 81 EC 80 00 00 00 48 89 CE E8 ?? ?? ?? ?? 48 85 C0") },
    Builder { name: "interactivity_of", rva: 0x0cfec4f0, len: 53, hash: 0x114c0d7450c62e7f, deep: 0x0, find: Find::Start("48 83 EC 28 48 8B 01 48 85 C0 74 06 80 78 10 00 74 09") },
];

#[rustfmt::skip]
pub const LINUX_BUILDERS: &[Builder] = &[
    Builder { name: "div", rva: 0x1602fcb0, len: 364, hash: 0x70ecb110dc4307be, deep: 0x0, find: Find::Start("41 56 53 48 81 EC 18 05 00 00 48 89 FB 66 66 66 64 48 8B 04 25 00 00 00 00") },
    Builder { name: "flex", rva: 0x15af46c0, len: 122, hash: 0x5525a8307a686d59, deep: 0x0, find: Find::Start("41 56 53 50 48 89 F3 49 89 FE 48 8B 06 48 85 C0 74 06 80 78 10 00 74 2E 48 8B 43 08 48 8B 80 48 04 00 00 C6 80 77 02 00 00 01") },
    Builder { name: "flex_col", rva: 0x15af49e0, len: 122, hash: 0xee92ee483ccb230e, deep: 0x0, find: Find::Start("41 56 53 50 48 89 F3 49 89 FE 48 8B 06 48 85 C0 74 06 80 78 10 00 74 2E 48 8B 43 08 48 8B 80 48 04 00 00 C6 80 78 02 00 00 01") },
    Builder { name: "gap", rva: 0x148474e0, len: 106, hash: 0x4f5be5e9372bca4d, deep: 0x82a106cc6e38f6ea, find: Find::Start("41 56 53 50 F3 0F 11 44 24 04 48 89 F3 49 89 FE 48 89 F7 FF 15 ?? ?? ?? ?? 66 0F 6E 44 24 04 66 0F 7E C1 48 C1 E1 20 48 89 88 B8 01 00 00 48 89 88 C0 01 00 00") },
    Builder { name: "push_child", rva: 0x159650f0, len: 10, hash: 0x9803594e12a9a443, deep: 0x252ef6ff0223e5d8, find: Find::Start("48 83 C7 40 FF 25 ?? ?? ?? ??") },
    Builder { name: "div_into_any", rva: 0x15e13490, len: 451, hash: 0x52c11a0b87405e13, deep: 0x0, find: Find::Start("55 41 57 41 56 53 48 81 EC 38 01 00 00 49 89 F7 49 89 FE") },
    Builder { name: "shared_string", rva: 0x15af8816, len: 121, hash: 0x1dbac1d0670899a8, deep: 0x0, find: Find::Start("41 57 41 56 41 55 41 54 53 48 83 EC 20 49 89 D6 49 89 F7 48 89 FB 4C 8D 64 24 08 4C 89 E7 FF 15 ?? ?? ?? ?? 41 80 3C 24 FF") },
    Builder { name: "text_new", rva: 0x146aeeb0, len: 373, hash: 0xbd296e605d2a09ef, deep: 0x0, find: Find::Start("55 41 57 41 56 53 48 81 EC C8 02 00 00 48 89 CB 49 89 D7") },
    Builder { name: "text_into_any", rva: 0x14b5bca0, len: 143, hash: 0x3f3c3480e0cfb215, deep: 0x0, find: Find::Start("53 48 81 EC 90 06 00 00 48 89 FB 48 8D 7C 24 18") },
    Builder { name: "switch_new", rva: 0x12114591, len: 400, hash: 0xbe94bb9ec91c36c6, deep: 0x0, find: Find::Start("55 41 56 53 48 81 EC 10 04 00 00 89 CD 48 89 FB") },
    Builder { name: "switch_label", rva: 0x140e5180, len: 227, hash: 0x47c7c8c15696c3ed, deep: 0x0, find: Find::Start("41 57 41 56 41 55 41 54 53 49 89 D4 48 89 F3 49 89 FE 4C 8D AE 98 00 00 00") },
    Builder { name: "switch_description", rva: 0x120d4bab, len: 213, hash: 0x7a613de3a952129f, deep: 0x0, find: Find::CallIn("BA F0 01 00 00 48 89 DF 48 89 EE 41 FF D5 4C 89 FF 48 89 DE 4C 89 F2 FF 15 ?? ?? ?? ??", 23) },
    Builder { name: "switch_into_any", rva: 0x14a42c80, len: 140, hash: 0x3d2c90e07584fde3, deep: 0x0, find: Find::Start("53 48 81 EC C0 05 00 00 48 89 FB 48 8D 7C 24 10 BA 60 02 00 00") },
    Builder { name: "app_notify", rva: 0x15fb87a0, len: 1597, hash: 0x6de3d25602dc9d42, deep: 0x0, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC C8 00 00 00 89 D1") },
    Builder { name: "style_of", rva: 0x15ad5310, len: 52, hash: 0xef0da6033dbaa43b, deep: 0x0, find: Find::Start("48 8B 07 48 85 C0 74 06 80 78 10 00 74 0C 48 8B 47 08") },
    Builder { name: "card_new", rva: 0x1417c040, len: 147, hash: 0x9e9cc49747342a19, deep: 0x0, find: Find::Start("53 48 81 EC A0 02 00 00 48 89 FB 48 C7 44 24 08 00 00 00 00") },
    Builder { name: "card_push", rva: 0x11cd0605, len: 39, hash: 0x5c8a1613a0092867, deep: 0x0, find: Find::Start("48 83 EC 28 48 81 C7 80 02 00 00 0F 10 06 0F 10 4E 10") },
    Builder { name: "card_into_any", rva: 0x145fad00, len: 140, hash: 0xe29df8da530e9b1b, deep: 0x0, find: Find::Start("53 48 81 EC 00 06 00 00 48 89 FB 48 8D 7C 24 10 BA A0 02 00 00 FF 15 ?? ?? ?? ?? C7 84 24 E0 05 00 00 00 00 00 00 48 C7 84 24 B0 02 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 E8 05 00 00 48 C7 04 24 00 00 00 00 C6 84 24 F8 05 00 00 00 48 C7 84 24 30 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 D0 05 00 00 48 C7 84 24 D8 05 00 00 1E 00 00 00") },
    Builder { name: "divider_new", rva: 0x141bdd60, len: 41, hash: 0x9d51e4bc724d1117, deep: 0x0, find: Find::Start("53 48 89 FB FF 15 ?? ?? ?? ?? C6 83 8A 02 00 00 03") },
    Builder { name: "divider_into_any", rva: 0x1460a620, len: 140, hash: 0x058933e147e8a484, deep: 0x0, find: Find::Start("53 48 81 EC F0 05 00 00 48 89 FB 48 8D 7C 24 10 BA 90 02 00 00 FF 15 ?? ?? ?? ?? C7 84 24 D0 05 00 00 00 00 00 00 48 C7 84 24 A0 02 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 D8 05 00 00 48 C7 04 24 00 00 00 00 C6 84 24 E8 05 00 00 00 48 C7 84 24 20 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 C0 05 00 00 48 C7 84 24 C8 05 00 00 21 00 00 00") },
    Builder { name: "clickable_new", rva: 0x127873e6, len: 939, hash: 0x1267ee06b45853ce, deep: 0x0, find: Find::Start("41 57 41 56 53 48 81 EC 70 01 00 00 48 89 CB 49 89 FE C6 44 24 38 18") },
    Builder { name: "clickable_into_any", rva: 0x1502fa90, len: 143, hash: 0xdd052a2b77a911c9, deep: 0x0, find: Find::Start("53 48 81 EC 40 06 00 00 48 89 FB 48 8D BC 24 38 03 00 00 BA D8 02 00 00") },
    Builder { name: "icon_into_any", rva: 0x14516bb0, len: 165, hash: 0xdfc10df9b2157c74, deep: 0x0, find: Find::Start("53 48 81 EC A0 03 00 00 48 89 FB 0F 10 06 0F 10 4E 10 0F 10 56 20 0F 10 5E 30 0F 11 9C 24 60 03 00 00 0F 11 94 24 50 03 00 00 0F 11 8C 24 40 03 00 00 0F 11 84 24 30 03 00 00 C7 84 24 80 03 00 00 00 00 00 00 48 C7 44 24 10 02 00 00 00 0F 57 C0 0F 11 84 24 88 03 00 00 48 C7 04 24 00 00 00 00 C6 84 24 98 03 00 00 00 48 C7 84 24 90 02 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 70 03 00 00 48 C7 84 24 78 03 00 00 1B 00 00 00") },
    Builder { name: "theme_of", rva: 0x14ed4340, len: 325, hash: 0x53e25f76800a6f52, deep: 0x0, find: Find::Start("41 57 41 56 53 48 83 EC 60 48 89 FB FF 15 ?? ?? ?? ?? 48 85 C0") },
    Builder { name: "interactivity_of", rva: 0x15ad6990, len: 45, hash: 0x8826dcded7c05c75, deep: 0x0, find: Find::Start("48 8B 07 48 85 C0 74 06 80 78 10 00 74 05 48 8B 47 08") },
];

#[cfg(windows)]
pub const BUILDERS: &[Builder] = WINDOWS_BUILDERS;
#[cfg(not(windows))]
pub const BUILDERS: &[Builder] = LINUX_BUILDERS;

/// The builder table measured on this image's platform
pub fn builders_for(image: &Image<'_>) -> &'static [Builder] {
    if image.format() == endcord_sigscan::Format::Pe { WINDOWS_BUILDERS } else { LINUX_BUILDERS }
}

/// The layout table measured on this image's platform
pub fn layouts_for(image: &Image<'_>) -> &'static [Builder] {
    if image.format() == endcord_sigscan::Format::Pe { WINDOWS_LAYOUTS } else { LINUX_LAYOUTS }
}

#[cfg(not(windows))]
mod linux_builds;
mod windows_builds;

/// Resolves the same builders, in the same order, for both the live page and endcord-check.
pub fn resolve_page_builders(image: &Image<'_>, known: &[u32]) -> Result<Vec<u32>, String> {
    let pe = image.format() == endcord_sigscan::Format::Pe;
    let table = builders_for(image);
    let known = if known.len() == table.len() { known } else { &[] };
    if pe {
        for &overrides in windows_builds::BUILDS {
            let witness = &overrides[0];
            if holds(image, witness, witness.rva) {
                return resolve(image, &with_overrides(WINDOWS_BUILDERS, overrides), known);
            }
        }
    }
    #[cfg(not(windows))]
    if !pe {
        for &overrides in linux_builds::BUILDS {
            let witness = &overrides[0];
            if holds(image, witness, witness.rva) {
                return resolve(image, &with_overrides(LINUX_BUILDERS, overrides), known);
            }
        }

        // A relink can move App::notify too. Recover by its measured body, then independently verify
        // every builder. A shared notify body doesn't choose the table by itself.
        let mut previous: Option<Vec<Builder>> = None;
        for &overrides in linux_builds::BUILDS {
            let table = with_overrides(LINUX_BUILDERS, overrides);
            if previous
                .as_ref()
                .is_some_and(|last| last.iter().zip(&table).all(|(left, right)| (left.len, left.hash, left.deep) == (right.len, right.hash, right.deep)))
            {
                continue;
            }
            if let Ok(builders) = resolve_relinked(image, &overrides[0], table.clone(), known) {
                return Ok(builders);
            }
            previous = Some(table);
        }
    }
    resolve(image, table, known)
}

fn with_overrides(base: &[Builder], overrides: &[Builder]) -> Vec<Builder> {
    base.iter().map(|builder| overrides.iter().find(|replacement| replacement.name == builder.name).copied().unwrap_or(*builder)).collect()
}

#[cfg(not(windows))]
fn resolve_relinked(image: &Image<'_>, witness: &Builder, mut table: Vec<Builder>, known: &[u32]) -> Result<Vec<u32>, String> {
    let found = search(image, std::slice::from_ref(witness))?;
    let entry = table.iter_mut().find(|builder| builder.name == witness.name).ok_or("missing builder witness")?;
    entry.rva = found[0];
    resolve(image, &table, known)
}

#[cfg(all(test, target_os = "linux"))]
mod relink_tests {
    use super::*;
    use endcord_sigscan::{Format, Layout};
    use iced_x86::{Decoder, DecoderOptions, Mnemonic, OpKind};

    #[test]
    #[ignore = "requires a measured Linux Canary executable"]
    fn rechecks_all_builders_after_the_notify_address_moves() {
        let path = std::env::var_os("ENDCORD_PHOENIX_EXE").expect("set ENDCORD_PHOENIX_EXE");
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes, Layout::File).unwrap();
        let overrides = linux_builds::BUILDS.iter().find(|table| holds(&image, &table[0], table[0].rva)).expect("use a measured Canary build");
        let mut table = with_overrides(LINUX_BUILDERS, overrides);
        let witness = table.iter_mut().find(|builder| builder.name == "app_notify").unwrap();
        witness.rva = 0;
        let witness = *witness;

        let relocated = resolve_relinked(&image, &witness, table, &[]).unwrap();
        assert_eq!(relocated, resolve_page_builders(&image, &[]).unwrap());
    }

    fn direct_calls(image: &Image<'_>, rva: u32, len: usize) -> Vec<u32> {
        let code = image.read(rva, len).expect("readable");
        let mut decoder = Decoder::with_ip(64, code, image.image_base + u64::from(rva), DecoderOptions::NONE);
        let mut calls = Vec::new();
        while decoder.can_decode() {
            let inst = decoder.decode();
            if inst.mnemonic() == Mnemonic::Call
                && inst.op0_kind() == OpKind::NearBranch64
                && let Some(target) = inst.near_branch64().checked_sub(image.image_base)
                && let Ok(target) = u32::try_from(target)
            {
                calls.push(target);
            }
        }
        calls
    }

    #[test]
    #[ignore = "set ENDCORD_PHOENIX_WINDOWS_EXE to a measured Windows Phoenix executable"]
    fn windows_page_uses_the_shared_string_overloads() {
        let path = std::env::var_os("ENDCORD_PHOENIX_WINDOWS_EXE").expect("set ENDCORD_PHOENIX_WINDOWS_EXE");
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes, Layout::File).unwrap();
        assert_eq!(image.format(), Format::Pe);
        let builders = resolve_page_builders(&image, &[]).unwrap();
        let entry = |name: &str| {
            let index = WINDOWS_BUILDERS.iter().position(|builder| builder.name == name).unwrap();
            (&WINDOWS_BUILDERS[index], builders[index])
        };
        let (text_builder, text_new) = entry("text_new");
        let (_, shared_string) = entry("shared_string");
        assert!(
            !direct_calls(&image, text_new, text_builder.len).contains(&shared_string),
            "text_new is the String overload, which frees the SharedString argument"
        );
        for (name, slot) in [("switch_label", 0x18u64), ("switch_description", 0x30u64)] {
            let (builder, rva) = entry(name);
            let code = image.read(rva, builder.len).unwrap();
            let mut decoder = Decoder::with_ip(64, code, image.image_base + u64::from(rva), DecoderOptions::NONE);
            let mut clears_span_slot = false;
            while decoder.can_decode() {
                let inst = decoder.decode();
                if inst.mnemonic() == Mnemonic::Mov
                    && inst.op0_kind() == OpKind::Memory
                    && inst.memory_displacement64() == slot
                    && inst.op_count() > 1
                    && match inst.op1_kind() {
                        OpKind::Immediate64 => inst.immediate64() == u64::MAX,
                        OpKind::Immediate32to64 => inst.immediate32to64() == -1,
                        OpKind::Immediate32 => inst.immediate32() == u32::MAX,
                        _ => false,
                    }
                {
                    clears_span_slot = true;
                }
            }
            assert!(clears_span_slot, "{name} is not the SharedString overload");
        }
    }
}

/// Functions never called, whose code pins a layout the page writes into: found and checked like a builder
#[rustfmt::skip]
pub const WINDOWS_LAYOUTS: &[Builder] = &[
    // StyleRefinement's Debug impl reads every field, so any change to its layout changes this code
    Builder { name: "style_layout", rva: 0x0cff_1770, len: 2921, hash: 0x05906878515f9da7, deep: 0, find: Find::Start("56 57 48 83 EC 38 48 89 CE 4C 8D 05 ?? ?? ?? ?? 48 8D 4C 24 28 41 B9 0F 00 00 00 E8 ?? ?? ?? ?? 80 BE 77 02 00 00 FF") },
];

#[rustfmt::skip]
pub const LINUX_LAYOUTS: &[Builder] = &[
    Builder { name: "style_layout", rva: 0x15adddd0, len: 2732, hash: 0xceed915ef084b803, deep: 0x0, find: Find::Start("55 53 48 83 EC 18 48 89 FB 48 8D 15 ?? ?? ?? ?? 48 8D 7C 24 08 B9 0F 00 00 00 FF 15 ?? ?? ?? ?? 80 BB 77 02 00 00 FF") },
];

/// Discord's floating layers set an Interactivity's hitbox behaviour right after asking `interactivity_of` for it
#[cfg(windows)]
pub const LAYOUTS: &[Builder] = WINDOWS_LAYOUTS;
#[cfg(not(windows))]
pub const LAYOUTS: &[Builder] = LINUX_LAYOUTS;

const WINDOWS_HITBOX_SITE: &str = "E8 ?? ?? ?? ?? 90 C6 80 EF 04 00 00 02";
const LINUX_HITBOX_SITE: &str = "FF 15 ?? ?? ?? ?? C6 80 EF 04 00 00 02";

/// mana Text variants, indexes into its typography table (`heading-xs/medium`, `heading-xs/semibold`, …
/// `body-md/normal`, …) as named by the strings stored with it
pub const TEXT_SECTION: u16 = 1; // heading-xs/semibold, 14 px
pub const TEXT_VALUE: u16 = 7; // heading-lg/semibold, 20 px
pub const TEXT_TITLE: u16 = 9; // heading-xl/semibold, 24 px
pub const TEXT_TAG: u16 = 14; // body-xs/semibold, 12 px
pub const TEXT_SMALL: u16 = 15; // body-sm/normal, 14 px
pub const TEXT_SMALL_STRONG: u16 = 16; // body-sm/medium, 14 px
pub const TEXT_LABEL: u16 = 19; // body-md/medium, 16 px
pub const TEXT_NAME: u16 = 20; // body-md/semibold, 16 px

/// Sizes of the values the builders write
pub const DIV_SIZE: usize = 0x88;
pub const ANY_SIZE: usize = 0x20;
pub const TEXT_SIZE: usize = 0x328;
pub const SWITCH_SIZE: usize = 0x260;
/// The inner `Field` inside a Phoenix 2.0 `Switch` that `switch_label` and `switch_description` rewrite
pub const SWITCH_FIELD_SIZE: usize = 0x1f0;
pub const SHARED_STRING_SIZE: usize = 0x18;
/// Where a Switch keeps its change callback (an `Rc<dyn Fn>`: pointer, vtable)
pub const SWITCH_CALLBACK: usize = 0x248;

pub const CARD_SIZE: usize = 0x2a0;
pub const DIVIDER_SIZE: usize = 0x290;
/// Card's render applies the theme's padding when this byte is set. Its `StyleRefinement` is the first field.
pub const CARD_PADDED: usize = 0x299;
/// Where a mana Text keeps its `StyleRefinement`
pub const TEXT_STYLE: usize = 0x10;
/// `Text`'s own semantic colour enum on Phoenix 2.0: 0 uses the theme's default text colour (overriding
/// `StyleRefinement::text.color`), 9 leaves `StyleRefinement::text.color` intact
pub const TEXT_COLOR_MODE: usize = 0x2d8;
pub const TEXT_COLOR_INHERIT: u32 = 9;

pub const CLICKABLE_SIZE: usize = 0x2d8;
/// The Clickable's own Div: children go in it, and its style is the clickable area's
pub const CLICKABLE_DIV: usize = 0x1d0;
/// `Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>`, called like a Button's
pub const CLICKABLE_CALLBACK: usize = 0x268;

/// An Icon as Discord's callers fill it: `[0] = 2`, `+0x20` size (3 for Party Mode's back arrow), `+0x28` theme colour
/// word, `+0x38` icon number, `+0x3b = 1`
pub const ICON_SIZE: usize = 0x40;
pub const ICON_SCALE: usize = 0x20;
pub const ICON_COLOR: usize = 0x28;
pub const ICON_ID: usize = 0x38;
/// Icon numbers index Discord's icon set sorted by name. Settings (a gear) and XSmall.
pub const ICON_SETTINGS: u16 = 0x0223;
pub const ICON_CLOSE: u16 = 0x02bb;
/// MagnifyingGlass
pub const ICON_SEARCH: u16 = 0x0184;
/// ChevronSmallDown and ChevronSmallUp for a closed and open drop-down, CheckmarkSmall by the picked choice
pub const ICON_CHEVRON_DOWN: u16 = 0x0075;
pub const ICON_CHEVRON_UP: u16 = 0x0078;
pub const ICON_CHECK: u16 = 0x006f;
/// Pencil, for the Custom Profile row
pub const ICON_PENCIL: u16 = 0x01e5;
/// EyeDropper and ArrowsUpDown, for the colour picker's screen picker and number format switch
pub const ICON_EYEDROPPER: u16 = 0x0119;
pub const ICON_ARROWS_UP_DOWN: u16 = 0x0023;

/// Every icon the page draws or a plugin setting may name (`icon` in its schema), with its number on the measured build.
/// Numbers shift when Discord adds icons, so the page draws the number [`icon_numbers`] reads from the build.
pub const ICON_NAMES: &[(&str, u16)] = &[
    ("AngleBrackets", 0x0007),
    ("ArrowsUpDown", 0x0023),
    ("Badge", 0x002a),
    ("BoostGem", 0x003d),
    ("BoostTier1", 0x0040),
    ("BoostTier2", 0x0042),
    ("BoostTier3", 0x0044),
    ("Bug", 0x004b),
    ("Calendar", 0x004d),
    ("CheckmarkSmall", 0x006f),
    ("ChevronSmallDown", 0x0075),
    ("ChevronSmallUp", 0x0078),
    ("CircleInformation", 0x007b),
    ("Clock", 0x0088),
    ("Crown", 0x009c),
    ("Download", 0x00a6),
    ("EyeDropper", 0x0119),
    ("Gift", 0x0139),
    ("Heart", 0x0155),
    ("Image", 0x015d),
    ("ImageSparkle", 0x0163),
    ("Letters", 0x0175),
    ("Link", 0x0177),
    ("MagicWand", 0x0183),
    ("MagnifyingGlass", 0x0184),
    ("NitroWheel", 0x01ab),
    ("Orbs", 0x01ad),
    ("PaintPalette", 0x01ae),
    ("PaintbrushThin", 0x01b3),
    ("Pencil", 0x01e5),
    ("PencilSparkle", 0x01e6),
    ("PuzzlePiece", 0x01fa),
    ("Quests", 0x01ff),
    ("Save", 0x0217),
    ("Server", 0x0221),
    ("Settings", 0x0223),
    ("Shield", 0x0229),
    ("ShieldUser", 0x022c),
    ("Sparkles", 0x023e),
    ("StaffBadge", 0x0243),
    ("Star", 0x0250),
    ("StarShooting", 0x0252),
    ("Warning", 0x02a9),
    ("XSmall", 0x02bb),
];

pub fn icon_named(name: &str) -> Option<u16> {
    ICON_NAMES.iter().find(|(known, _)| *known == name).map(|&(_, id)| id)
}

/// The numbers [`ICON_NAMES`] have on this build, in its order
static NUMBERS: OnceLock<Vec<Option<u16>>> = OnceLock::new();

/// The number an icon measured as `measured` has on this build. None before [`set_icon_numbers`] or when this build has
/// no icon by that name.
pub fn icon_number(measured: u16) -> Option<u16> {
    let index = ICON_NAMES.iter().position(|&(_, id)| id == measured)?;
    *NUMBERS.get()?.get(index)?
}

pub fn set_icon_numbers(numbers: Vec<Option<u16>>) {
    _ = NUMBERS.set(numbers);
}

/// The measured numbers, for the build they were measured on when its table can't be read
pub fn measured_icon_numbers() -> Vec<Option<u16>> {
    ICON_NAMES.iter().map(|&(_, id)| Some(id)).collect()
}

/// A real icon table has a few hundred names; a shorter run of name pointers is something else
const MIN_ICONS: usize = 400;

/// Each [`ICON_NAMES`] entry's number on this build, read from Discord's table of icon names: a run of pointers, one per
/// name, the names sorted and stored back to back so one ends where the next begins
pub fn icon_numbers(image: &Image<'_>) -> Result<Vec<Option<u16>>, String> {
    let base = image.image_base;
    let data: Vec<_> = image.sections.iter().filter(|section| section.is_constant_data()).collect();
    let names_at = |value: u64| {
        let rva = u32::try_from(value.checked_sub(base)?).ok()?;
        data.iter().any(|section| section.contains(rva)).then_some(rva).filter(|&rva| image.read(rva, 1).is_some_and(|b| b[0].is_ascii_uppercase()))
    };
    for section in &data {
        let words: Vec<u64> = (0..section.data.len() / 8).map(|i| image.pointer(section.rva + (i * 8) as u32).unwrap_or(0)).collect();
        let mut from = 0;
        for at in 0..=words.len() {
            if at < words.len() && names_at(words[at]).is_some() {
                continue;
            }
            if at - from >= MIN_ICONS
                && let Some(numbers) = read_icon_table(image, &words[from..at])
            {
                return Ok(numbers);
            }
            from = at + 1;
        }
    }
    for section in &data {
        if let Some(numbers) = read_spaced_icon_table(section.data) {
            return Ok(numbers);
        }
    }
    Err("Discord's table of icon names wasn't found".into())
}

/// Phoenix 2.0 stores the sorted icon set as one space-separated ASCII run in `.rodata` (`A Accessibility ...`).
fn read_spaced_icon_table(data: &[u8]) -> Option<Vec<Option<u16>>> {
    const ANCHOR: &[u8] = b"A Accessibility ";
    let mut from = 0;
    while let Some(offset) = data[from..].windows(ANCHOR.len()).position(|window| window == ANCHOR) {
        let start = from + offset;
        let mut names: Vec<&str> = Vec::new();
        let mut at = start;
        while at < data.len() {
            let end = data[at..].iter().position(|&b| !b.is_ascii_alphanumeric()).map_or(data.len(), |n| at + n);
            if end == at || !data[at].is_ascii_uppercase() {
                break;
            }
            let word = std::str::from_utf8(&data[at..end]).ok()?;
            if let Some(&prev) = names.last()
                && prev >= word
            {
                break;
            }
            names.push(word);
            if data.get(end) != Some(&b' ') {
                break;
            }
            at = end + 1;
        }
        if names.len() >= MIN_ICONS {
            let numbers: Vec<Option<u16>> =
                ICON_NAMES.iter().map(|(name, _)| names.iter().position(|known| known == name).and_then(|at| u16::try_from(at).ok())).collect();
            if numbers.iter().filter(|number| number.is_some()).count() >= ICON_NAMES.len() / 2 {
                return Some(numbers);
            }
        }
        from = start + 1;
    }
    None
}

fn read_icon_table(image: &Image<'_>, pointers: &[u64]) -> Option<Vec<Option<u16>>> {
    let starts: HashSet<u64> = pointers.iter().copied().collect();
    let names: Vec<String> = pointers
        .iter()
        .map(|&pointer| {
            let text = image.read(u32::try_from(pointer.checked_sub(image.image_base)?).ok()?, 64)?;
            let length = (1..text.len()).find(|&at| starts.contains(&(pointer + at as u64)) || !text[at].is_ascii_alphanumeric()).unwrap_or(text.len());
            Some(String::from_utf8_lossy(&text[..length]).into_owned())
        })
        .collect::<Option<_>>()?;
    if !names.windows(2).all(|pair| pair[0] < pair[1]) {
        return None;
    }
    let numbers: Vec<Option<u16>> =
        ICON_NAMES.iter().map(|(name, _)| names.iter().position(|known| known == name).and_then(|at| u16::try_from(at).ok())).collect();
    // Discord's icon table, if most of the page's icons are in it; one it dropped is left out of the page
    numbers.iter().filter(|number| number.is_some()).count().ge(&(ICON_NAMES.len() / 2)).then_some(numbers)
}

/// Interactivity's hitbox behaviour. Discord's floating layers set 1 (BlockMouse) so nothing under them gets clicks.
pub const HITBOX_BEHAVIOR: usize = 0x4ef;
pub const BLOCK_MOUSE: u8 = 1;
/// BlockMouseExceptScroll: clicks stop, the scroll wheel passes through. Five of Discord's floating layers write it
/// through the same Interactivity accessor.
pub const BLOCK_MOUSE_EXCEPT_SCROLL: u8 = 2;
pub const DEFERRED_SIZE: usize = 0x28;
/// The theme colour word Party Mode and the quick switcher give their icons
pub const THEME_ICON_COLOR: usize = 0x628;
/// Offset added to a ThemeRef pointer when its tag is 1 (neither 0 nor 2)
pub const THEME_REF_ALT_OFFSET: usize = 0x70;

/// Fields of gpui's `StyleRefinement`, from its `Debug` impl (which names each field next to the offset it reads)
pub mod style {
    /// `Option<Display>`: 1 is Flex
    pub const DISPLAY: usize = 0x277;
    /// `Option<FlexDirection>`: 1 is Column
    pub const DIRECTION: usize = 0x278;
    /// `Option<AlignItems>`: 4 is Center
    pub const ALIGN_ITEMS: usize = 0x279;
    /// `Size<Option<DefiniteLength>>`: width then height, each `{tag u32 (0 = pixels), f32}`
    pub const GAP: usize = 0x1b8;
    /// `Option<f32>` as `{tag u32 (1 = some), f32}`
    pub const FLEX_GROW: usize = 0xf0;
    pub const FLEX_SHRINK: usize = 0xf8;
    pub const OPACITY: usize = 0x100;
    pub const CENTER: u8 = 4;
    /// `Option<FlexWrap>`: 1 is Wrap
    pub const WRAP: usize = 0x276;
    /// `Edges<Option<DefiniteLength>>`: top, right, bottom, left, each `{tag u32 (0 = pixels), f32}`
    pub const PADDING: usize = 0x198;
    /// `Option<Length>` as `{tag u32, f32}`: 2 is a fraction, so `2` alone is `relative(0.)`, `flex_1`'s basis
    pub const FLEX_BASIS: usize = 0x238;
    pub const RELATIVE_ZERO: u64 = 2;
    /// `min_size.width`, `Option<Length>`: `0` alone is zero pixels, `min_w_0`
    pub const MIN_WIDTH: usize = 0x1f8;
    /// The text refinement's `color`: `Option<Hsla>` as `{tag u32 (1 = some), h, s, l, a}` (the text refinement is
    /// the style's first field)
    pub const TEXT_COLOR: usize = 0x88;
    /// `Corners<Option<AbsoluteLength>>`: four `{tag u32 (0 = pixels), f32}`
    pub const CORNER_RADII: usize = 0x130;
    /// `Option<Fill>`: `0u64` is a solid colour, its `Hsla` at +8, then 0x30 bytes of gradient left zero
    pub const BACKGROUND: usize = 0x150;
    /// The background's tag for a linear gradient (gpui's `BackgroundTag::LinearGradient`), and where in the background
    /// its angle (f32 degrees) and its two colour stops (`Hsla`, then an f32 from 0 to 1) are
    pub const LINEAR_GRADIENT: u32 = 1;
    pub const GRADIENT_ANGLE: usize = 0x18;
    pub const GRADIENT_STOPS: usize = 0x1c;
    /// `Option<Position>`: 1 is Absolute
    pub const POSITION: usize = 0x275;
    /// `Edges<Option<Length>>` inset: top, right, bottom, left, each `{tag u32 (0 = pixels), f32}`
    pub const INSET: usize = 0x1c8;
    /// `Size<Option<Length>>`: width, height
    pub const SIZE: usize = 0x1e8;
    /// `Option<JustifyContent>`: 4 is Center
    pub const JUSTIFY: usize = 0x27c;
    /// `Option<FlexDirection>` value: children laid out bottom to top
    pub const COLUMN_REVERSE: u8 = 3;
    /// `Edges<Option<AbsoluteLength>>`: top, right, bottom, left, each `{tag u32 (0 = pixels), f32}`
    pub const BORDER_WIDTHS: usize = 0x110;
    /// `Option<Hsla>` as `{tag u32 (1 = some), h, s, l, a}`
    pub const BORDER_COLOR: usize = 0x250;
}

/// Whether `rva` holds `builder`'s code as measured
pub fn holds(image: &Image<'_>, builder: &Builder, rva: u32) -> bool {
    if let Some(function) = image.function_containing(rva).filter(|function| !function.guessed)
        && (function.begin != rva || (function.end - function.begin) as usize != builder.len)
    {
        return false;
    }
    image.read(rva, builder.len).and_then(|code| shape::mask(code, rva)).is_some_and(|body| shape::hash(&body) == builder.hash)
        && (builder.deep == 0 || shape::deep_hash(image, rva, builder.len) == Some(builder.deep))
}

/// Every builder's RVA, in `BUILDERS` order. `known` is where they were last found on this build, tried first with
/// the measured addresses; the rest are searched for in one pass over the code.
pub fn resolve(image: &Image<'_>, table: &[Builder], known: &[u32]) -> Result<Vec<u32>, String> {
    let mut found: Vec<Option<u32>> = table
        .iter()
        .enumerate()
        .map(|(index, builder)| known.get(index).copied().into_iter().chain([builder.rva]).find(|&rva| holds(image, builder, rva)))
        .collect();
    let missing: Vec<usize> = (0..table.len()).filter(|&index| found[index].is_none()).collect();
    search_into(image, table, &missing, &mut found)
}

/// Every builder searched for, wherever it was measured: what a new build goes through
pub fn search(image: &Image<'_>, table: &[Builder]) -> Result<Vec<u32>, String> {
    let mut found = vec![None; table.len()];
    search_into(image, table, &(0..table.len()).collect::<Vec<_>>(), &mut found)
}

fn search_into(image: &Image<'_>, table: &[Builder], missing: &[usize], found: &mut [Option<u32>]) -> Result<Vec<u32>, String> {
    if !missing.is_empty() {
        let patterns: Vec<Pattern> = missing
            .iter()
            .map(|&index| match table[index].find {
                Find::Start(text) | Find::CallIn(text, _) => Pattern::parse(text).map_err(|error| format!("{}: {error}", table[index].name)),
            })
            .collect::<Result<_, _>>()?;
        let hits = image.find_code_all(&patterns);
        let mut problems = Vec::new();
        for (&index, sites) in missing.iter().zip(&hits) {
            let builder = &table[index];
            let mut targets: Vec<u32> = sites.iter().filter_map(|&site| target(image, builder.find, site)).collect();
            targets.sort_unstable();
            targets.dedup();
            targets.retain(|&rva| holds(image, builder, rva));
            match targets.as_slice() {
                [] if sites.is_empty() => problems.push(format!("{} isn't in this build", builder.name)),
                [] => problems.push(format!("{} changed", builder.name)),
                // Copies of one generic, compiled once per crate, are as good as each other
                [first, rest @ ..] if rest.iter().all(|&copy| shape::equivalent(image, *first, copy, COPY_DEPTH)) => found[index] = Some(*first),
                _ => problems.push(format!("{} matched {} different functions", builder.name, targets.len())),
            }
        }
        if !problems.is_empty() {
            return Err(problems.join(", "));
        }
    }
    Ok(found.iter().flatten().copied().collect())
}

/// Where Discord itself sets a hitbox behaviour through `interactivity_of` (at `accessor`), so the field is still where
/// the page writes it. `known` is the site found last time on this build.
pub fn hitbox_site(image: &Image<'_>, accessor: u32, known: Option<u32>) -> Result<u32, String> {
    let pattern = Pattern::parse(if image.format() == endcord_sigscan::Format::Pe { WINDOWS_HITBOX_SITE } else { LINUX_HITBOX_SITE })
        .map_err(|error| error.to_string())?;
    let calls_accessor = |site: u32| {
        image.read(site, pattern.len()).is_some_and(|bytes| pattern.find_in(bytes) == [0]) && target(image, Find::CallIn("", 0), site) == Some(accessor)
    };
    if let Some(site) = known.filter(|&site| calls_accessor(site)) {
        return Ok(site);
    }
    let sites = image.find_code_all(std::slice::from_ref(&pattern)).remove(0);
    sites.into_iter().find(|&site| calls_accessor(site)).ok_or_else(|| "nothing sets a hitbox behaviour where the page does any more".to_owned())
}

/// How many calls down copies must match to count as the same function
const COPY_DEPTH: u32 = 4;

/// The function a match points at: the match itself, or the direct / GOT-indirect call in it
fn target(image: &Image<'_>, find: Find, site: u32) -> Option<u32> {
    match find {
        Find::Start(_) => Some(site),
        Find::CallIn(_, at) => {
            let call = site.checked_add(u32::try_from(at).ok()?)?;
            if image.read(call, 2) == Some(&[0xFF, 0x15]) {
                let disp = image.read(call + 2, 4)?;
                let got = (call + 6).checked_add_signed(i32::from_le_bytes([disp[0], disp[1], disp[2], disp[3]]))?;
                let va = image.pointer(got)?;
                return u32::try_from(va.checked_sub(image.image_base)?).ok();
            }
            let rel = image.read(call + 1, 4)?;
            (call + 5).checked_add_signed(i32::from_le_bytes([rel[0], rel[1], rel[2], rel[3]]))
        }
    }
}
