//! Builder measurements for supported Windows Phoenix releases.

use super::{Builder, Find};

// Phoenix 2.0 Canary 102221 changes several wrappers. The field layouts are the same as Windows Stable 2.0.
#[rustfmt::skip]
const CANARY_102221: &[Builder] = &[
    Builder { name: "div", rva: 0x0cd0fe80, len: 367, hash: 0xd418cee61fb34c29, deep: 0x0, find: Find::Start("55 56 57 48 81 EC 40 05 00 00 48 8D AC 24 80 00 00 00 48 C7 85 B8 04 00 00 FE FF FF FF 48 89 CE") },
    Builder { name: "div_into_any", rva: 0x01ef0811, len: 456, hash: 0xcd046550d4eb80fc, deep: 0x0, find: Find::CallIn("48 89 F9 E8 ?? ?? ?? ?? C6 85 1F 07 00 00 00 48 89 F1 48 89 FA E8 ?? ?? ?? ??", 21) },
    Builder { name: "text_into_any", rva: 0x0c6850e0, len: 142, hash: 0xf4c07c29ce973165, deep: 0x0, find: Find::Start("56 48 81 EC C0 06 00 00 48 89 CE 48 8D 4C 24 38 41 B8 28 03 00 00 E8 ?? ?? ?? ?? C7 84 24 A0 06 00 00 00 00 00 00 48 C7 84 24 60 03 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 A8 06 00 00 48 C7 44 24 28 00 00 00 00 C6 84 24 B8 06 00 00 00 48 C7 84 24 E0 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 90 06 00 00 48 C7 84 24 98 06 00 00 21 00 00 00") },
    Builder { name: "switch_new", rva: 0x10d01744, len: 405, hash: 0x4e0fd636b2a25d44, deep: 0x0, find: Find::Start("55 56 57 53 48 81 EC 38 04 00 00 48 8D AC 24 80 00 00 00 48 C7 85 B0 03 00 00 FE FF FF FF 44 88 CB") },
    Builder { name: "switch_into_any", rva: 0x0bc01370, len: 142, hash: 0x73a388597cb46238, deep: 0x0, find: Find::Start("56 48 81 EC F0 05 00 00 48 89 CE 48 8D 4C 24 30") },
    Builder { name: "app_notify", rva: 0x0cc88340, len: 1951, hash: 0x86a8d0656cb778ef, deep: 0x0, find: Find::Start("55 41 57 41 56 41 55 41 54 56 57 53 48 81 EC 38 01 00 00 48 8D AC 24 80 00 00 00 48 C7 85 B0 00 00 00 FE FF FF FF 44 89 C3 41 89 D6") },
    Builder { name: "card_into_any", rva: 0x0bc84e30, len: 142, hash: 0x4ee9747f246fd102, deep: 0x0, find: Find::Start("56 48 81 EC 30 06 00 00 48 89 CE 48 8D 4C 24 30") },
    Builder { name: "divider_into_any", rva: 0x0bc859d0, len: 142, hash: 0x5cf1921cee522f35, deep: 0x0, find: Find::Start("56 48 81 EC 20 06 00 00 48 89 CE 48 8D 4C 24 30 41 B8 90 02 00 00 E8 ?? ?? ?? ?? C7 84 24 00 06 00 00 00 00 00 00 48 C7 84 24 C0 02 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 08 06 00 00 48 C7 44 24 20 00 00 00 00 C6 84 24 18 06 00 00 00 48 C7 84 24 40 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 F0 05 00 00 48 C7 84 24 F8 05 00 00 21 00 00 00") },
    Builder { name: "clickable_into_any", rva: 0x0ca47bb0, len: 142, hash: 0x19ac0cc826734c19, deep: 0x0, find: Find::Start("56 48 81 EC 70 06 00 00 48 89 CE 48 8D 8C 24 68 03 00 00") },
    Builder { name: "icon_into_any", rva: 0x0c30bc80, len: 167, hash: 0x0ee3458b1eae6721, deep: 0x0, find: Find::Start("56 48 81 EC D0 03 00 00 48 89 CE 0F 10 02 0F 10 4A 10 0F 10 52 20 0F 10 5A 30 0F 11 9C 24 90 03 00 00 0F 11 94 24 80 03 00 00 0F 11 8C 24 70 03 00 00 0F 11 84 24 60 03 00 00 C7 84 24 B0 03 00 00 00 00 00 00 48 C7 44 24 30 02 00 00 00 0F 57 C0 0F 11 84 24 B8 03 00 00 48 C7 44 24 20 00 00 00 00 C6 84 24 C8 03 00 00 00 48 C7 84 24 B0 02 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 A0 03 00 00 48 C7 84 24 A8 03 00 00 1B 00 00 00") },
    Builder { name: "theme_of", rva: 0x0c599fb0, len: 366, hash: 0x77984db03dcd9a53, deep: 0x0, find: Find::Start("56 57 53 48 81 EC 80 00 00 00 48 89 CE E8 ?? ?? ?? ?? 48 85 C0") },
];

pub(super) const BUILDS: &[&[Builder]] = &[CANARY_102221];
