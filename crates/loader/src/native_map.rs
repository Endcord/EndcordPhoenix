//! The Discord functions the in-Discord page draws with, as measured on one Phoenix build by reading its code (no
//! symbols; see docs/SETTINGS-PAGE.md for how each was identified). They are generic gpui and mana-kit builders that
//! were monomorphised into the build, so unlike the sidebar they can't yet be found again by shape on a new build: the
//! page only turns on for the build they were measured on, and every entry is checked against that build's code
//! before use.

use endcord_sigscan::Image;

/// The build these were measured on (`scan::fingerprint`)
pub const MEASURED_BUILD: &str = "407236a9-1e8a2000-1e866d4d";

/// How an entry is checked before it is trusted
#[derive(Debug, Clone, Copy)]
pub enum Check {
    /// The exception table has a function starting exactly here
    Starts,
    /// The code starts with these bytes (a leaf or thunk the exception table doesn't list)
    Bytes(&'static [u8]),
}

/// (name, rva, check)
pub const FUNCTIONS: &[(&str, u32, Check)] = &[
    // gpui Div: `div(out[0x88], &Location)`, `flex`/`flex_col(out, self)`, `gap(out, self, f32 px)`
    ("div", 0x078c_c990, Check::Starts),
    ("flex", 0x078d_3b90, Check::Starts),
    ("flex_col", 0x078d_3f30, Check::Starts),
    ("gap", 0x0509_9290, Check::Starts),
    // `push child (&mut Div, &AnyElement moved)`: `add rcx, 40h; jmp …`
    ("push_child", 0x078b_6c20, Check::Bytes(&[0x48, 0x83, 0xC1, 0x40, 0xE9])),
    // Div into AnyElement `(out[0x20], &Div moved)`
    ("div_into_any", 0x078d_40f0, Check::Starts),
    // SharedString from text `(out[0x18], ptr, len)`
    ("shared_string", 0x0703_515d, Check::Starts),
    // mana Text `(out[0x310], u16 variant, &SharedString moved, &Location)` and into AnyElement `(out, &Text, &Location)`
    ("text_new", 0x050f_ae30, Check::Starts),
    ("text_into_any", 0x0517_0650, Check::Starts),
    // mana_html::hosted::Switch `(out[0x258], id ptr, id len, checked)`, `.label/.description(out, self, &SharedString)`,
    // into AnyElement `(out, &Switch, &Location)`
    ("switch_new", 0x04a4_94ff, Check::Starts),
    ("switch_label", 0x0009_d692, Check::Starts),
    ("switch_description", 0x0009_d5c0, Check::Starts),
    ("switch_into_any", 0x04fb_f130, Check::Starts),
    // `App::notify(&mut App, entity index, entity version)`
    ("app_notify", 0x0798_a040, Check::Starts),
];

/// Text variants of mana's Text component
pub const TEXT_HEADING: u16 = 7;
pub const TEXT_BODY: u16 = 0x12;

/// Sizes of the values the builders write
pub const DIV_SIZE: usize = 0x88;
pub const ANY_SIZE: usize = 0x20;
pub const TEXT_SIZE: usize = 0x310;
pub const SWITCH_SIZE: usize = 0x258;
pub const SHARED_STRING_SIZE: usize = 0x18;
/// Where a Switch keeps its change callback (an `Rc<dyn Fn>`: pointer, vtable)
pub const SWITCH_CALLBACK: usize = 0x240;

/// Every entry's RVA, in `FUNCTIONS` order, once each checks out on `image`
pub fn verify(image: &Image<'_>) -> Result<Vec<u32>, String> {
    FUNCTIONS
        .iter()
        .map(|&(name, rva, check)| {
            let ok = match check {
                Check::Starts => image.function_containing(rva).is_some_and(|function| function.begin == rva && !function.guessed),
                Check::Bytes(prefix) => image.read(rva, prefix.len()).is_some_and(|bytes| bytes == prefix),
            };
            if ok { Ok(rva) } else { Err(format!("{name} at {rva:#x} isn't what was measured")) }
        })
        .collect()
}
