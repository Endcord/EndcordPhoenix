//! Builder measurements for supported Linux Phoenix releases.

use super::{Builder, Find};

#[rustfmt::skip]
const CANARY_CARD_PUSH: Builder = Builder { name: "card_push", rva: 0x12b77e1b, len: 39, hash: 0x5c8a1613a0092867, deep: 0x905c28e3248dde5b, find: Find::Start("48 83 EC 28 48 81 C7 80 02 00 00 0F 10 06 0F 10 4E 10") };

#[rustfmt::skip]
const CANARY_THEME: Builder = Builder { name: "theme_of", rva: 0x159fb480, len: 325, hash: 0xef5498f034b52634, deep: 0, find: Find::Start("41 57 41 56 53 48 83 EC 60 48 89 FB FF 15 ?? ?? ?? ?? 48 85 C0") };

// These Canary builds still use the same field layouts. Their wrappers moved or changed code.
#[rustfmt::skip]
const CANARY_102113: &[Builder] = &[
    Builder { name: "app_notify", rva: 0x16bc44f0, len: 1867, hash: 0xe60910bffc28ebb9, deep: 0, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC C8 00 00 00 89 D5 41 89 F7 49 89 FD") },
    Builder { name: "div", rva: 0x16c55ff0, len: 364, hash: 0xe1b453da3d1606d1, deep: 0, find: Find::Start("41 56 53 48 81 EC 18 05 00 00 48 89 FB 66 66 66 64 48 8B 04 25 00 00 00 00") },
    Builder { name: "div_into_any", rva: 0x169c2e20, len: 451, hash: 0x74c78eac3d710244, deep: 0, find: Find::Start("55 41 57 41 56 53 48 81 EC 38 01 00 00 49 89 F7 49 89 FE") },
    Builder { name: "text_into_any", rva: 0x15b7afb0, len: 143, hash: 0x11a5bd9426343165, deep: 0, find: Find::Start("53 48 81 EC A0 06 00 00 48 89 FB 48 8D 7C 24 18 BA 28 03 00 00") },
    Builder { name: "switch_into_any", rva: 0x1559b500, len: 140, hash: 0xff42a3a629214d73, deep: 0, find: Find::Start("53 48 81 EC D0 05 00 00 48 89 FB 48 8D 7C 24 10 BA 60 02 00 00") },
    CANARY_CARD_PUSH,
    Builder { name: "card_into_any", rva: 0x1561a880, len: 140, hash: 0xd70312a2a556b9c0, deep: 0, find: Find::Start("53 48 81 EC 10 06 00 00 48 89 FB 48 8D 7C 24 10 BA A0 02 00 00") },
    Builder { name: "divider_into_any", rva: 0x15621a90, len: 140, hash: 0xd11a3ba7b909d244, deep: 0, find: Find::Start("53 48 81 EC 00 06 00 00 48 89 FB 48 8D 7C 24 10 BA 90 02 00 00") },
    Builder { name: "clickable_new", rva: 0x130e752b, len: 457, hash: 0x43a8217fd7e089a2, deep: 0, find: Find::Start("41 56 53 48 81 EC 68 01 00 00 48 89 CB 49 89 FE C6 44 24 10 18 48 89 74 24 18") },
    Builder { name: "clickable_into_any", rva: 0x15b64820, len: 143, hash: 0x8afbd3f23788bd29, deep: 0, find: Find::Start("53 48 81 EC 50 06 00 00 48 89 FB 48 8D BC 24 48 03 00 00 BA D8 02 00 00") },
    Builder { name: "icon_into_any", rva: 0x15559c80, len: 165, hash: 0x69cdd60e0d67b804, deep: 0, find: Find::Start("53 48 81 EC B0 03 00 00 48 89 FB 0F 10 06 0F 10 4E 10 0F 10 56 20 0F 10 5E 30 0F 11 9C 24 70 03 00 00") },
    CANARY_THEME,
];

#[rustfmt::skip]
const CANARY_102161: &[Builder] = &[
    Builder { name: "app_notify", rva: 0x16ca2260, len: 1867, hash: 0xe60910bffc28ebb9, deep: 0, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC C8 00 00 00 89 D5 41 89 F7 49 89 FD") },
    Builder { name: "div", rva: 0x16d33c90, len: 364, hash: 0x5cda74ccc4bf9999, deep: 0, find: Find::Start("41 56 53 48 81 EC 18 05 00 00 48 89 FB 66 66 66 64 48 8B 04 25 00 00 00 00") },
    Builder { name: "div_into_any", rva: 0x16aa0b00, len: 451, hash: 0x39d77680c97e58cc, deep: 0, find: Find::Start("55 41 57 41 56 53 48 81 EC 38 01 00 00 49 89 F7 49 89 FE") },
    Builder { name: "switch_new", rva: 0x12be1fdb, len: 395, hash: 0x0a82b837fa8bf5c1, deep: 0, find: Find::Start("55 41 56 53 48 81 EC 10 04 00 00 89 CD 48 89 FB") },
    Builder { name: "text_into_any", rva: 0x15c58640, len: 143, hash: 0x11a5bd9426343165, deep: 0, find: Find::Start("53 48 81 EC A0 06 00 00 48 89 FB 48 8D 7C 24 18 BA 28 03 00 00") },
    Builder { name: "switch_into_any", rva: 0x15676a30, len: 140, hash: 0xff42a3a629214d73, deep: 0, find: Find::Start("53 48 81 EC D0 05 00 00 48 89 FB 48 8D 7C 24 10 BA 60 02 00 00") },
    Builder { name: "card_into_any", rva: 0x156f5890, len: 140, hash: 0xd70312a2a556b9c0, deep: 0, find: Find::Start("53 48 81 EC 10 06 00 00 48 89 FB 48 8D 7C 24 10 BA A0 02 00 00") },
    Builder { name: "divider_into_any", rva: 0x156fcb40, len: 140, hash: 0xd11a3ba7b909d244, deep: 0, find: Find::Start("53 48 81 EC 00 06 00 00 48 89 FB 48 8D 7C 24 10 BA 90 02 00 00") },
    Builder { name: "clickable_new", rva: 0x131931eb, len: 457, hash: 0x43a8217fd7e089a2, deep: 0, find: Find::Start("41 56 53 48 81 EC 68 01 00 00 48 89 CB 49 89 FE C6 44 24 10 18 48 89 74 24 18") },
    Builder { name: "clickable_into_any", rva: 0x15c41eb0, len: 143, hash: 0x8afbd3f23788bd29, deep: 0, find: Find::Start("53 48 81 EC 50 06 00 00 48 89 FB 48 8D BC 24 48 03 00 00 BA D8 02 00 00") },
    Builder { name: "icon_into_any", rva: 0x156351a0, len: 165, hash: 0x69cdd60e0d67b804, deep: 0, find: Find::Start("53 48 81 EC B0 03 00 00 48 89 FB 0F 10 06 0F 10 4E 10 0F 10 56 20 0F 10 5E 30 0F 11 9C 24 70 03 00 00") },
    Builder { name: "theme_of", rva: 0x15ad8140, len: 325, hash: 0xa593381f4653a30c, deep: 0, find: Find::Start("41 57 41 56 53 48 83 EC 60 48 89 FB FF 15 ?? ?? ?? ?? 48 85 C0") },
    Builder { name: "card_push", rva: 0x12c22689, ..CANARY_CARD_PUSH },
];

// The builder bodies and layout are unchanged from 102161. Their measured addresses moved.
#[rustfmt::skip]
const CANARY_102169: &[Builder] = &[
    Builder { rva: 0x16d9b300, ..CANARY_102161[0] },  // app_notify
    Builder { rva: 0x16e2cd30, ..CANARY_102161[1] },  // div
    Builder { rva: 0x16b99030, ..CANARY_102161[2] },  // div_into_any
    Builder { rva: 0x12cb1235, ..CANARY_102161[3] },  // switch_new
    Builder { rva: 0x15d4f930, ..CANARY_102161[4] },  // text_into_any
    Builder { rva: 0x1576bcb0, ..CANARY_102161[5] },  // switch_into_any
    Builder { rva: 0x157fa6d0, ..CANARY_102161[6] },  // card_into_any
    Builder { rva: 0x157fb480, ..CANARY_102161[7] },  // divider_into_any
    Builder { rva: 0x1326938b, ..CANARY_102161[8] },  // clickable_new
    Builder { rva: 0x15d389f0, ..CANARY_102161[9] },  // clickable_into_any
    Builder { rva: 0x15755910, ..CANARY_102161[10] }, // icon_into_any
    Builder { rva: 0x15bcf610, ..CANARY_102161[11] }, // theme_of
    Builder { rva: 0x12cfa2e1, ..CANARY_102161[12] }, // card_push
];

// 102202 changes the theme stack stride. The other bodies match 102161.
#[rustfmt::skip]
const CANARY_102202: &[Builder] = &[
    Builder { rva: 0x17036a70, ..CANARY_102161[0] },  // app_notify
    Builder { rva: 0x170c84d0, ..CANARY_102161[1] },  // div
    Builder { rva: 0x16e342e0, ..CANARY_102161[2] },  // div_into_any
    Builder { rva: 0x12ed56f0, ..CANARY_102161[3] },  // switch_new
    Builder { rva: 0x15fe7060, ..CANARY_102161[4] },  // text_into_any
    Builder { rva: 0x159eb4a0, ..CANARY_102161[5] },  // switch_into_any
    Builder { rva: 0x15a7e7f0, ..CANARY_102161[6] },  // card_into_any
    Builder { rva: 0x15a7f6d0, ..CANARY_102161[7] },  // divider_into_any
    Builder { rva: 0x1349aa43, ..CANARY_102161[8] },  // clickable_new
    Builder { rva: 0x15fcff10, ..CANARY_102161[9] },  // clickable_into_any
    Builder { rva: 0x159d6990, ..CANARY_102161[10] }, // icon_into_any
    Builder { rva: 0x15e643b0, len: 324, hash: 0xa3a6c40f305f76eb, ..CANARY_102161[11] }, // theme_of
    Builder { rva: 0x12f1ed46, ..CANARY_102161[12] }, // card_push
];

#[rustfmt::skip]
const CANARY_102203: &[Builder] = &[
    Builder { rva: 0x1704c940, ..CANARY_102161[0] },  // app_notify
    Builder { rva: 0x170de3a0, ..CANARY_102161[1] },  // div
    Builder { rva: 0x16e4a1b0, ..CANARY_102161[2] },  // div_into_any
    Builder { rva: 0x12ee5ba0, ..CANARY_102161[3] },  // switch_new
    Builder { rva: 0x15ffced0, ..CANARY_102161[4] },  // text_into_any
    Builder { rva: 0x15a006a0, ..CANARY_102161[5] },  // switch_into_any
    Builder { rva: 0x15a93cc0, ..CANARY_102161[6] },  // card_into_any
    Builder { rva: 0x15a94ba0, ..CANARY_102161[7] },  // divider_into_any
    Builder { rva: 0x134ac763, ..CANARY_102161[8] },  // clickable_new
    Builder { rva: 0x15fe5d80, ..CANARY_102161[9] },  // clickable_into_any
    Builder { rva: 0x159c48d0, ..CANARY_102161[10] }, // icon_into_any
    Builder { rva: 0x15e7a000, len: 324, hash: 0xa3a6c40f305f76eb, ..CANARY_102161[11] }, // theme_of
    Builder { rva: 0x12f2f1f6, ..CANARY_102161[12] }, // card_push
];

#[rustfmt::skip]
const CANARY_102219: &[Builder] = &[
    Builder { rva: 0x173cda90, ..CANARY_102161[0] },  // app_notify
    Builder { rva: 0x1745f4f0, ..CANARY_102161[1] },  // div
    Builder { rva: 0x171cb740, ..CANARY_102161[2] },  // div_into_any
    Builder { rva: 0x131c3137, ..CANARY_102161[3] },  // switch_new
    Builder { rva: 0x163771e0, ..CANARY_102161[4] },  // text_into_any
    Builder { rva: 0x15d70c70, ..CANARY_102161[5] },  // switch_into_any
    Builder { rva: 0x15e05290, ..CANARY_102161[6] },  // card_into_any
    Builder { rva: 0x15e06110, ..CANARY_102161[7] },  // divider_into_any
    Builder { rva: 0x137f12f0, ..CANARY_102161[8] },  // clickable_new
    Builder { rva: 0x1635f290, ..CANARY_102161[9] },  // clickable_into_any
    Builder { rva: 0x15d57fa0, ..CANARY_102161[10] }, // icon_into_any
    Builder { rva: 0x161f0d70, len: 324, hash: 0xa3a6c40f305f76eb, ..CANARY_102161[11] }, // theme_of
    Builder { rva: 0x13182bc3, ..super::BUILDERS[11] }, // switch_description
    Builder { rva: 0x1386c754, ..CANARY_102161[12] }, // card_push
];

#[rustfmt::skip]
const CANARY_101917: &[Builder] = &[
    Builder { name: "app_notify", rva: 0x164e7b30, len: 1547, hash: 0x910ed5a88181b4e3, deep: 0, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC C8 00 00 00 89 D1 89 F2 49 89 FE") },
    Builder { name: "card_push", rva: 0x126c5b9e, ..CANARY_CARD_PUSH },
    Builder { name: "theme_of", rva: 0x153e9ab0, hash: 0x169949eb3dd62323, ..CANARY_THEME },
];

// Stable and PTB share the builder code. Their thread-local slots and linked addresses
// differ from Canary, while the UI layout and calling conventions remain the same.
#[rustfmt::skip]
const STABLE_101989: &[Builder] = &[
    Builder { rva: 0x166a2580, ..CANARY_101917[0] }, // app_notify
    Builder { rva: 0x1671b3a0, hash: 0x14c065fa89b346ee, ..CANARY_102161[1] }, // div
    Builder { rva: 0x164f8c70, hash: 0x8d3b0e5907025de3, ..CANARY_102161[2] }, // div_into_any
    Builder { rva: 0x12836eaf, ..CANARY_CARD_PUSH },
    Builder { rva: 0x155a4600, hash: 0xab219a66bf42bf73, ..CANARY_THEME },
];

#[rustfmt::skip]
const PTB_102154: &[Builder] = &[
    Builder { rva: 0x166a28c0, ..STABLE_101989[0] },
    Builder { rva: 0x1671b6e0, ..STABLE_101989[1] },
    Builder { rva: 0x164f8fb0, ..STABLE_101989[2] },
    Builder { rva: 0x128371ef, ..STABLE_101989[3] },
    Builder { rva: 0x155a4940, ..STABLE_101989[4] },
];

// The five wrappers moved together in PTB 102199. Verify each body independently.
#[rustfmt::skip]
const PTB_102199: &[Builder] = &[
    Builder { rva: 0x166abf00, ..STABLE_101989[0] },
    Builder { rva: 0x16724d20, ..STABLE_101989[1] },
    Builder { rva: 0x16502130, ..STABLE_101989[2] },
    Builder { rva: 0x1283d52f, ..STABLE_101989[3] },
    Builder { rva: 0x155adf90, ..STABLE_101989[4] },
];

#[rustfmt::skip]
#[rustfmt::skip]
const CANARY_102220: &[Builder] = &[
    Builder { name: "app_notify", rva: 0x17590c10, len: 1867, hash: 0xe60910bffc28ebb9, deep: 0x0, find: Find::Start("55 41 57 41 56 41 55 41 54 53 48 81 EC C8 00 00 00 89 D5 41 89 F7") },
    Builder { name: "div", rva: 0x17622670, len: 364, hash: 0x5cda74ccc4bf9999, deep: 0x0, find: Find::Start("41 56 53 48 81 EC 18 05 00 00 48 89 FB 66 66 66 64 48 8B 04 25 00 00 00 00") },
    Builder { name: "div_into_any", rva: 0x1738e400, len: 451, hash: 0x39d77680c97e58cc, deep: 0x0, find: Find::CallIn("48 8D 74 24 50 31 ED 4C 89 FF FF 15 ?? ?? ?? ??", 10) },
    Builder { name: "switch_new", rva: 0x1336409d, len: 395, hash: 0x0a82b837fa8bf5c1, deep: 0x0, find: Find::Start("55 41 56 53 48 81 EC 10 04 00 00 89 CD 48 89 FB") },
    Builder { name: "text_into_any", rva: 0x16538370, len: 143, hash: 0x11a5bd9426343165, deep: 0x0, find: Find::Start("53 48 81 EC A0 06 00 00 48 89 FB 48 8D 7C 24 18 BA 28 03 00 00 FF 15 ?? ?? ?? ?? C7 84 24 80 06 00 00 00 00 00 00 48 C7 84 24 40 03 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 88 06 00 00 48 C7 44 24 08 00 00 00 00 C6 84 24 98 06 00 00 00 48 C7 84 24 C0 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 70 06 00 00 48 C7 84 24 78 06 00 00 21 00 00 00") },
    Builder { name: "switch_into_any", rva: 0x15f32440, len: 140, hash: 0xff42a3a629214d73, deep: 0x0, find: Find::Start("53 48 81 EC D0 05 00 00 48 89 FB 48 8D 7C 24 10") },
    Builder { name: "card_into_any", rva: 0x15fc7240, len: 140, hash: 0xd70312a2a556b9c0, deep: 0x0, find: Find::Start("53 48 81 EC 10 06 00 00 48 89 FB 48 8D 7C 24 10") },
    Builder { name: "divider_into_any", rva: 0x15fc8140, len: 140, hash: 0xd11a3ba7b909d244, deep: 0x0, find: Find::Start("53 48 81 EC 00 06 00 00 48 89 FB 48 8D 7C 24 10 BA 90 02 00 00 FF 15 ?? ?? ?? ?? C7 84 24 E0 05 00 00 00 00 00 00 48 C7 84 24 A0 02 00 00 02 00 00 00 0F 57 C0 0F 11 84 24 E8 05 00 00 48 C7 04 24 00 00 00 00 C6 84 24 F8 05 00 00 00 48 C7 84 24 20 05 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 D0 05 00 00 48 C7 84 24 D8 05 00 00 21 00 00 00") },
    Builder { name: "clickable_new", rva: 0x13999095, len: 457, hash: 0x43a8217fd7e089a2, deep: 0x0, find: Find::Start("41 56 53 48 81 EC 68 01 00 00 48 89 CB 49 89 FE C6 44 24 10 18") },
    Builder { name: "clickable_into_any", rva: 0x16520320, len: 143, hash: 0x8afbd3f23788bd29, deep: 0x0, find: Find::Start("53 48 81 EC 50 06 00 00 48 89 FB 48 8D BC 24 48 03 00 00") },
    Builder { name: "icon_into_any", rva: 0x15f1d2c0, len: 165, hash: 0x69cdd60e0d67b804, deep: 0x0, find: Find::Start("53 48 81 EC B0 03 00 00 48 89 FB 0F 10 06 0F 10 4E 10 0F 10 56 20 0F 10 5E 30 0F 11 9C 24 70 03 00 00 0F 11 94 24 60 03 00 00 0F 11 8C 24 50 03 00 00 0F 11 84 24 40 03 00 00 C7 84 24 90 03 00 00 00 00 00 00 48 C7 44 24 10 02 00 00 00 0F 57 C0 0F 11 84 24 98 03 00 00 48 C7 04 24 00 00 00 00 C6 84 24 A8 03 00 00 00 48 C7 84 24 90 02 00 00 02 00 00 00 48 8D 05 ?? ?? ?? ?? 48 89 84 24 80 03 00 00 48 C7 84 24 88 03 00 00 1B 00 00 00") },
    Builder { name: "theme_of", rva: 0x163b2660, len: 324, hash: 0xa3a6c40f305f76eb, deep: 0x0, find: Find::Start("41 57 41 56 53 48 83 EC 60 48 89 FB FF 15 ?? ?? ?? ?? 48 85 C0") },
    Builder { name: "switch_description", rva: 0x13323b61, len: 213, hash: 0x7a613de3a952129f, deep: 0x0, find: Find::CallIn("41 FF D6 4C 89 FF 4C 89 EE 48 89 DA FF 15 ?? ?? ?? ??", 12) },
    Builder { rva: 0x133adabb, ..CANARY_CARD_PUSH }, // card_push
];

pub(super) const BUILDS: &[&[Builder]] = &[
    CANARY_102220,
    CANARY_102219,
    CANARY_102203,
    CANARY_102202,
    CANARY_102169,
    CANARY_102161,
    CANARY_102113,
    PTB_102199,
    PTB_102154,
    STABLE_101989,
    CANARY_101917,
];
