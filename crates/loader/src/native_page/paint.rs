//! Style writes and color conversion for native settings controls.

use super::*;

/// # Safety
/// `style` is a live `StyleRefinement` and `offset` one of `native_map::style`'s fields, of `T`'s size.
pub(super) unsafe fn set<T>(style: *mut u8, offset: usize, value: T) {
    // SAFETY: the caller's promise puts the write inside the refinement, and write_unaligned needs no alignment.
    unsafe { std::ptr::write_unaligned(style.add(offset) as *mut T, value) };
}

/// `Some(value)` for a `{tag u32, f32}` option
pub(super) fn some(value: f32) -> u64 {
    (u64::from(value.to_bits()) << 32) | 1
}

/// A length in pixels for a `{tag u32, f32}` definite length
pub(super) fn pixels(value: f32) -> u64 {
    u64::from(value.to_bits()) << 32
}

/// # Safety
/// As [`set`].
pub(super) unsafe fn pad(style: *mut u8, value: f32) {
    for side in 0..4 {
        // SAFETY: PADDING holds four 8-byte lengths, one per side.
        unsafe { set(style, style::PADDING + side * 8, pixels(value)) };
    }
}

/// `flex_1().min_w_0()`: takes an equal share of its row's room, can shrink below its content, and wraps its text
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn share(style: *mut u8) {
    // SAFETY: each is a measured field written at its own size: two `{tag, f32}` options and two 8-byte lengths.
    unsafe {
        set(style, style::FLEX_GROW, some(1.0));
        set(style, style::FLEX_SHRINK, some(1.0));
        set(style, style::FLEX_BASIS, style::RELATIVE_ZERO);
        set(style, style::MIN_WIDTH, 0u64);
    }
}

/// [`share`], but never narrower than `min` pixels, so a long button next to it can't squeeze the text into a sliver
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn share_at_least(style: *mut u8, min: f32) {
    // SAFETY: the caller's style, and MIN_WIDTH is an 8-byte length.
    unsafe {
        share(style);
        set(style, style::MIN_WIDTH, pixels(min));
    }
}

/// Sets a text refinement's colour, `h s l` in 0..1
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn color(style: *mut u8, [h, s, l]: [f32; 3]) {
    // SAFETY: TEXT_COLOR is an option's u32 tag followed by four f32s.
    unsafe {
        set(style, style::TEXT_COLOR, 1u32);
        set(style, style::TEXT_COLOR + 4, [h, s, l, 1.0f32]);
    }
}

/// Discord's green, red and light brand colour (`#23a55a`, `#f23f43`, `#949cf7`)
pub(super) const GOOD: [f32; 3] = [0.4038, 0.65, 0.3922];
pub(super) const BAD: [f32; 3] = [0.9963, 0.8732, 0.598];
pub(super) const BRAND: [f32; 3] = [0.6532, 0.8609, 0.7745];
/// Classic Discord blurple (`#5865f2`), for primary buttons
pub(super) const BLURPLE: [f32; 3] = [0.6528, 0.8555, 0.6471];
/// Gold (`#f0b232`), for warnings
pub(super) const GOLD: [f32; 3] = [0.1123, 0.8636, 0.5686];

/// The colour a tone shows in, if any
pub(super) fn tone_color(tone: Tone) -> Option<[f32; 3]> {
    match tone {
        Tone::Plain | Tone::Muted => None,
        Tone::Good => Some(GOOD),
        Tone::Bad => Some(BAD),
        Tone::Brand => Some(BRAND),
        Tone::Warning => Some(GOLD),
    }
}

/// Builds one page. Controls (switches and buttons) are numbered in the order they are drawn, which is the order
/// [`Page::controls`] lists them, so a callback finds its action by that number.
///
/// # Safety
/// Every method calls the [`Builders`] and writes into what they make, so all of them may only run on Discord's UI
/// thread inside a render, as [`draw`] does. Each builder writes into a fresh [`Buf`] of at least its measured size, and
/// a style pointer always points into a value built here that is still alive, at a field `native_map::style` measured.
/// The look of a field (the search box, a drop-down's field and its list): darker than the page, rounded, a thin
/// border, in the brand colour while it is in use
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn field_look(style: *mut u8, active: bool) {
    // SAFETY: radii, background and border are measured fields of the caller's style. The zeroed 0x30 bytes end
    // where PADDING starts.
    unsafe {
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(8.0));
        }
        set(style, style::BACKGROUND, 0u64);
        set(style, style::BACKGROUND + 8, [0.0f32, 0.0, 0.0, 0.22]);
        std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(1.0));
        }
        let [h, s, l] = BRAND;
        let border = if active { [h, s, l, 0.9f32] } else { [0.0f32, 0.0, 1.0, 0.08] };
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, border);
    }
}

/// Opaque dark surface for floating dropdown menus so underlying cards never bleed through
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn menu_look(style: *mut u8) {
    // SAFETY: radii, background and border are measured fields of the caller's style.
    unsafe {
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(8.0));
        }
        set(style, style::BACKGROUND, 0u64);
        set(style, style::BACKGROUND + 8, [0.63f32, 0.08, 0.11, 0.99]);
        std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(1.0));
        }
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, [0.0f32, 0.0, 1.0, 0.14]);
    }
}

/// `0xRRGGBB` as gpui's `h s l a`, opaque
pub(super) fn hsla(rgb: u32) -> [f32; 4] {
    let [h, s, l] = hsl(rgb);
    [h, s, l, 1.0]
}

/// `angle` is in CSS degrees (90 runs left to right, 180 top to bottom), colours are `h s l a` in 0..1. gpui's
/// `Background` holds a tag (1 = linear gradient), colour space (0 = sRGB), an unused solid colour, the angle, then two
/// stops of colour and position (0 and 1), as the quad shader's reflection names them in this build.
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn gradient(style: *mut u8, angle: f32, from: [f32; 4], to: [f32; 4]) {
    // SAFETY: the Background field runs from BACKGROUND to PADDING, and every offset here lands inside it as
    // the quad shader's reflection lays it out.
    unsafe {
        set(style, style::BACKGROUND, style::LINEAR_GRADIENT);
        set(style, style::BACKGROUND + 4, 0u32);
        set(style, style::BACKGROUND + 8, [0.0f32; 4]);
        set(style, style::BACKGROUND + style::GRADIENT_ANGLE, angle);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS, from);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 16, 0.0f32);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 20, to);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 36, 1.0f32);
        set(style, style::BACKGROUND + style::GRADIENT_STOPS + 40, 0u32);
    }
}

/// A ring around a picked cell: rounded to `radius`, white, or dark over a light colour
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn ring(style: *mut u8, radius: f32, dark: bool) {
    // SAFETY: radii, border widths and border colour are measured fields of the caller's style.
    unsafe {
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(radius));
        }
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(2.0));
        }
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, if dark { [0.0f32, 0.0, 0.0, 0.75] } else { [0.0f32, 0.0, 1.0, 1.0] });
    }
}

/// `0xRRGGBB` as gpui's `h s l` in 0..1
pub(super) fn hsl(rgb: u32) -> [f32; 3] {
    let [r, g, b] = [(rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff].map(|channel| channel as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if (max - min).abs() < f32::EPSILON {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

/// Styles a square of colour: its size, rounded corners, the colour (or nothing) and a border, white when `picked`
///
/// # Safety
/// As [`set`].
pub(super) unsafe fn paint_square(style: *mut u8, rgb: Option<u32>, size: f32, picked: bool) {
    // SAFETY: size, radii, background and border are measured fields of the caller's style. The zeroed 0x30
    // bytes end where PADDING starts.
    unsafe {
        set(style, style::SIZE, pixels(size));
        set(style, style::SIZE + 8, pixels(size));
        set(style, style::FLEX_SHRINK, some(0.0));
        for corner in 0..4 {
            set(style, style::CORNER_RADII + corner * 8, pixels(6.0));
        }
        if let Some(rgb) = rgb {
            let [h, s, l] = hsl(rgb);
            set(style, style::BACKGROUND, 0u64);
            set(style, style::BACKGROUND + 8, [h, s, l, 1.0f32]);
            std::ptr::write_bytes(style.add(style::BACKGROUND + 0x18), 0, 0x30);
        }
        let width = if picked { 2.0 } else { 1.0 };
        for side in 0..4 {
            set(style, style::BORDER_WIDTHS + side * 8, pixels(width));
        }
        let border = if picked { [0.0f32, 0.0, 1.0, 1.0] } else { [0.0f32, 0.0, 1.0, 0.16] };
        set(style, style::BORDER_COLOR, 1u32);
        set(style, style::BORDER_COLOR + 4, border);
    }
}
