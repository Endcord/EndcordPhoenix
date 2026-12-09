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
    // A Div's `StyleRefinement` `(&Div) -> *mut StyleRefinement` (the arena access every gpui style setter starts with)
    ("style_of", 0x078c_f330, Check::Starts),
    // mana_html::hosted::display::Card: `new(out[0x2a0])`, push child `(&mut Card, &AnyElement moved)` (`add rcx,280h`),
    // into AnyElement `(out, &Card)`
    ("card_new", 0x04fa_0c50, Check::Starts),
    ("card_push", 0x00e4_d5cd, Check::Starts),
    ("card_into_any", 0x04fc_0690, Check::Starts),
    // mana_html::hosted::display::Divider: `new(out[0x290])`, into AnyElement `(out, &Divider)`
    ("divider_new", 0x04fa_1cb0, Check::Starts),
    ("divider_into_any", 0x04fc_16e0, Check::Starts),
    // mana_html::hosted::Button: `new(out[0x288], id ptr, id len, &SharedString moved)` (one of the per-crate copies,
    // this one in the login screens), the step every caller runs on its inner element before the click callback
    // `(out[0x228], &Button)`, and into AnyElement `(out, &Button)`
    ("button_new", 0x02fa_e9ae, Check::Starts),
    ("button_prepare", 0x07a2_8870, Check::Starts),
    ("button_into_any", 0x04fb_e9e0, Check::Starts),
    // mana_gpui::components::clickable::Clickable: `new(out[0x290], id ptr, id len, &SharedString label)` (its Div at
    // +0x188 holds the children, its click callback is at +0x220), into AnyElement `(out, &Clickable)`
    ("clickable_new", 0x07e6_e9b5, Check::Starts),
    ("clickable_into_any", 0x0794_1e50, Check::Starts),
    // mana_html::hosted::icon::Icon, a plain 0x40-byte value, into AnyElement `(out, &Icon)`
    ("icon_into_any", 0x073c_8980, Check::Starts),
    // The theme in use `(&App) -> &ThemeRef` (mana_gpui/src/theme.rs), as Card's render and Party Mode read it
    ("theme_of", 0x0790_c520, Check::Starts),
    // A Div's Interactivity `(&Div) -> *mut Interactivity`, the arena access next to `style_of`
    ("interactivity_of", 0x078c_f370, Check::Starts),
    // gpui::elements::Deferred (`{child: AnyElement, priority}`, drawn after everything else) into AnyElement
    // `(out, &Deferred)`, as the workspace's drag-and-drop help bar makes one
    ("deferred_into_any", 0x051c_a910, Check::Starts),
];

/// Text variants of mana's Text component: indexes into its typography table (`heading-xs/medium`,
/// `heading-xs/semibold`, … `body-md/normal`, …), read from the names stored with it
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
pub const TEXT_SIZE: usize = 0x310;
pub const SWITCH_SIZE: usize = 0x258;
pub const SHARED_STRING_SIZE: usize = 0x18;
/// Where a Switch keeps its change callback (an `Rc<dyn Fn>`: pointer, vtable)
pub const SWITCH_CALLBACK: usize = 0x240;

pub const CARD_SIZE: usize = 0x2a0;
pub const DIVIDER_SIZE: usize = 0x290;
pub const BUTTON_SIZE: usize = 0x288;
/// The part of a Button `button_prepare` rewrites (its inner element)
pub const BUTTON_INNER: usize = 0x228;
/// A Card's `StyleRefinement` is its first field; this byte turns on the theme's padding (Card's render checks it)
pub const CARD_PADDED: usize = 0x299;
/// A Button's variant byte: 0 primary, 1 secondary (the multi-step modal's "next" and "secondary" buttons)
pub const BUTTON_VARIANT: usize = 0x222;
/// Where a Button keeps its click callback (`Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>`: pointer, vtable)
pub const BUTTON_CALLBACK: usize = 0x270;
/// Where a mana Text keeps its `StyleRefinement`
pub const TEXT_STYLE: usize = 0x10;

pub const CLICKABLE_SIZE: usize = 0x290;
/// The Clickable's own Div: children go in it, and its style is the clickable area's
pub const CLICKABLE_DIV: usize = 0x188;
/// `Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>`, called like a Button's
pub const CLICKABLE_CALLBACK: usize = 0x220;

/// An Icon as Discord's callers write it: `[0] = 2`, `+0x20` size (3 as Party Mode's back arrow), `+0x28` colour (a
/// theme colour word), `+0x38` the icon's number in Discord's icon set, `+0x3b = 1`
pub const ICON_SIZE: usize = 0x40;
pub const ICON_SCALE: usize = 0x20;
pub const ICON_COLOR: usize = 0x28;
pub const ICON_ID: usize = 0x38;
/// Icons by their number in Discord's icon set, the icon names in alphabetical order: Settings (a gear) and XSmall
pub const ICON_SETTINGS: u16 = 0x0223;
pub const ICON_CLOSE: u16 = 0x02bb;
/// MagnifyingGlass
pub const ICON_SEARCH: u16 = 0x0184;
/// ChevronSmallDown and ChevronSmallUp, at the end of a drop-down's field (closed, open), and CheckmarkSmall by a picked
/// choice
pub const ICON_CHEVRON_DOWN: u16 = 0x0075;
pub const ICON_CHEVRON_UP: u16 = 0x0078;
pub const ICON_CHECK: u16 = 0x006f;
/// Pencil, for the Custom Profile row
pub const ICON_PENCIL: u16 = 0x01e5;
/// EyeDropper and ArrowsUpDown, in a colour picker: pick a colour off the screen, switch how its numbers show
pub const ICON_EYEDROPPER: u16 = 0x0119;
pub const ICON_ARROWS_UP_DOWN: u16 = 0x0023;

/// Icons a plugin's setting may name (`icon` in its schema), by their name in Discord's icon set and their number in it
/// on this build
pub const ICON_NAMES: &[(&str, u16)] = &[
    ("ArrowsUpDown", 0x0023),
    ("Badge", 0x002a),
    ("BoostGem", 0x003d),
    ("BoostTier1", 0x0040),
    ("BoostTier2", 0x0042),
    ("BoostTier3", 0x0044),
    ("Bug", 0x004b),
    ("Calendar", 0x004d),
    ("CircleInformation", 0x007b),
    ("Clock", 0x0088),
    ("Crown", 0x009c),
    ("EyeDropper", 0x0119),
    ("Gift", 0x0139),
    ("Heart", 0x0155),
    ("Image", 0x015d),
    ("ImageSparkle", 0x0163),
    ("Letters", 0x0175),
    ("Link", 0x0177),
    ("MagicWand", 0x0183),
    ("NitroWheel", 0x01ab),
    ("Orbs", 0x01ad),
    ("PaintPalette", 0x01ae),
    ("PaintbrushThin", 0x01b3),
    ("Pencil", 0x01e5),
    ("PencilSparkle", 0x01e6),
    ("Quests", 0x01ff),
    ("Save", 0x0217),
    ("Server", 0x0221),
    ("Shield", 0x0229),
    ("ShieldUser", 0x022c),
    ("Sparkles", 0x023e),
    ("StaffBadge", 0x0243),
    ("Star", 0x0250),
    ("StarShooting", 0x0252),
    ("Warning", 0x02a9),
];

/// An icon's number by its name, among [`ICON_NAMES`]
pub fn icon_named(name: &str) -> Option<u16> {
    ICON_NAMES.iter().find(|(known, _)| *known == name).map(|&(_, id)| id)
}

/// The Interactivity's hitbox behaviour: 1 is BlockMouse (Discord's floating layers set it), so what is under it gets no
/// clicks
pub const HITBOX_BEHAVIOR: usize = 0x4df;
pub const BLOCK_MOUSE: u8 = 1;
/// BlockMouseExceptScroll: clicks stop here, the scroll wheel goes on to what is under it (five of Discord's own
/// floating layers write 2 here through the same Interactivity accessor)
pub const BLOCK_MOUSE_EXCEPT_SCROLL: u8 = 2;
pub const DEFERRED_SIZE: usize = 0x28;
/// The theme colour word Party Mode and the quick switcher give their icons
pub const THEME_ICON_COLOR: usize = 0x6a4;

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
