//! Static image codecs and bitmap drawing for plugin-owned bytes. No files, metadata or network access.
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::num::NonZeroU64;
use std::time::{Duration, Instant};

const MAX_SIDE: u32 = 512;
const MAX_RGBA: usize = MAX_SIDE as usize * MAX_SIDE as usize * 4;
const MAX_ENCODED: usize = 2 << 20;
const DECODER_MEMORY: usize = 4 << 20;
const CALLS_PER_TURN: u8 = 2;
const CALLS_PER_SECOND: u8 = 8;

pub(crate) struct Budget {
    turn: u8,
    window: Instant,
    calls: u8,
}
impl Default for Budget {
    fn default() -> Self {
        Self { turn: CALLS_PER_TURN, window: Instant::now(), calls: 0 }
    }
}
impl Budget {
    pub(crate) fn begin_turn(&mut self) {
        self.turn = CALLS_PER_TURN;
    }
    pub(crate) fn claim(&mut self, deadline: Option<Instant>) -> Result<(), &'static str> {
        let now = Instant::now();
        if deadline.is_none_or(|deadline| deadline <= now) {
            return Err("image work is outside its execution budget");
        }
        if now.duration_since(self.window) >= Duration::from_secs(1) {
            self.window = now;
            self.calls = 0;
        }
        if self.turn == 0 || self.calls >= CALLS_PER_SECOND {
            return Err("image operation limit reached");
        }
        self.turn -= 1;
        self.calls += 1;
        Ok(())
    }
}

fn rgba_size(width: u32, height: u32) -> Result<usize, &'static str> {
    if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err("image dimensions must be 1 to 512 pixels");
    }
    Ok(width as usize * height as usize * 4)
}

pub(crate) struct Rgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Rgba, &'static str> {
    if bytes.len() > MAX_ENCODED {
        return Err("PNG input exceeds 2 MiB");
    }
    let mut decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: DECODER_MEMORY });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let header = decoder.read_header_info().map_err(|_| "invalid PNG header")?;
    let (width, height) = (header.width, header.height);
    let size = rgba_size(width, height)?;
    let mut reader = decoder.read_info().map_err(|_| "invalid or oversized PNG")?;
    if reader.info().animation_control.is_some() {
        return Err("animated PNG is not supported");
    }
    let len = reader.output_buffer_size().filter(|len| *len <= MAX_RGBA).ok_or("PNG decoded data exceeds the limit")?;
    let mut pixels = vec![0; len];
    let frame = reader.next_frame(&mut pixels).map_err(|_| "invalid PNG image data")?;
    if frame.width != width || frame.height != height || frame.bit_depth != png::BitDepth::Eight || frame.buffer_size() > pixels.len() {
        return Err("unexpected PNG frame");
    }
    reader.finish().map_err(|_| "invalid PNG end")?;
    if reader.info().animation_control.is_some() {
        return Err("animated PNG is not supported");
    }
    pixels.truncate(frame.buffer_size());
    let mut rgba = Vec::with_capacity(size);
    match frame.color_type {
        png::ColorType::Rgba => rgba = pixels,
        png::ColorType::Rgb => {
            let (pixels, remainder) = pixels.as_chunks::<3>();
            if !remainder.is_empty() {
                return Err("invalid RGB pixel length");
            }
            for rgb in pixels {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
        }
        png::ColorType::Grayscale => {
            for grey in pixels {
                rgba.extend_from_slice(&[grey, grey, grey, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            let (pixels, remainder) = pixels.as_chunks::<2>();
            if !remainder.is_empty() {
                return Err("invalid grayscale pixel length");
            }
            for grey in pixels {
                rgba.extend_from_slice(&[grey[0], grey[0], grey[0], grey[1]]);
            }
        }
        png::ColorType::Indexed => return Err("unexpected unexpanded PNG palette"),
    }
    if rgba.len() != size {
        return Err("invalid PNG pixel length");
    }
    Ok(Rgba { width, height, rgba })
}

fn from_rgb(width: u32, height: u32, pixels: &[u8]) -> Result<Rgba, &'static str> {
    let size = rgba_size(width, height)?;
    if pixels.len() != size / 4 * 3 {
        return Err("invalid RGB pixel length");
    }
    let mut rgba = Vec::with_capacity(size);
    for rgb in pixels.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Ok(Rgba { width, height, rgba })
}

pub(crate) fn decode_jpeg(bytes: &[u8]) -> Result<Rgba, &'static str> {
    use zune_core::{colorspace::ColorSpace, options::DecoderOptions};
    if bytes.len() > MAX_ENCODED || !bytes.starts_with(&[0xff, 0xd8]) || !bytes.ends_with(&[0xff, 0xd9]) {
        return Err("invalid or oversized JPEG");
    }
    let options = DecoderOptions::default()
        .set_max_width(MAX_SIDE as usize)
        .set_max_height(MAX_SIDE as usize)
        .set_strict_mode(true)
        .set_use_unsafe(false)
        .jpeg_set_max_scans(16)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(bytes, options);
    decoder.decode_headers().map_err(|_| "invalid JPEG header")?;
    let info = decoder.info().ok_or("missing JPEG header")?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let size = rgba_size(width, height)?;
    let color = decoder.get_output_colorspace().ok_or("missing JPEG color space")?;
    let channels = match (info.components, color) {
        (1, ColorSpace::Luma) => 1,
        (3, ColorSpace::RGB) => 3,
        _ => return Err("unsupported JPEG color space"),
    };
    let len = size / 4 * channels;
    if decoder.output_buffer_size() != Some(len) {
        return Err("unexpected JPEG buffer size");
    }
    let mut pixels = vec![0; len];
    decoder.decode_into(&mut pixels).map_err(|_| "invalid JPEG image data")?;
    if channels == 3 {
        from_rgb(width, height, &pixels)
    } else {
        let mut rgba = Vec::with_capacity(size);
        for gray in pixels {
            rgba.extend_from_slice(&[gray, gray, gray, 255]);
        }
        Ok(Rgba { width, height, rgba })
    }
}

// VP8X gives a canvas size; a contradictory VP8 frame header can give the codec a much larger allocation.
fn webp_shape(bytes: &[u8]) -> Result<(u32, u32), &'static str> {
    let invalid = "invalid or oversized WebP";
    if bytes.len() > MAX_ENCODED || bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(invalid);
    }
    if u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize + 8 != bytes.len() {
        return Err(invalid);
    }
    let (mut canvas, mut payload) = (None, None);
    let mut chunks = bytes.get(12..).ok_or(invalid)?;
    let mut count = 0;
    while !chunks.is_empty() {
        count += 1;
        if count > 64 || chunks.len() < 8 {
            return Err(invalid);
        }
        let len = u32::from_le_bytes(chunks[4..8].try_into().unwrap()) as usize;
        let padded = len.checked_add(len % 2).and_then(|len| len.checked_add(8)).ok_or(invalid)?;
        let data = chunks.get(8..8usize.checked_add(len).ok_or(invalid)?).ok_or(invalid)?;
        match &chunks[..4] {
            b"VP8X" => {
                if canvas.is_some() || data.len() != 10 || data[0] & 2 != 0 {
                    return Err("invalid or animated WebP");
                }
                let width = 1 + u32::from_le_bytes([data[4], data[5], data[6], 0]);
                let height = 1 + u32::from_le_bytes([data[7], data[8], data[9], 0]);
                rgba_size(width, height)?;
                canvas = Some((width, height));
            }
            b"ANIM" | b"ANMF" => return Err("animated WebP is not supported"),
            b"VP8 " | b"VP8L" => {
                if payload.is_some() {
                    return Err(invalid);
                }
                let (width, height) = if &chunks[..4] == b"VP8 " {
                    if data.len() < 10 || data[0] & 1 != 0 || data[3..6] != [0x9d, 1, 0x2a] {
                        return Err(invalid);
                    }
                    (u32::from(u16::from_le_bytes([data[6], data[7]]) & 0x3fff), u32::from(u16::from_le_bytes([data[8], data[9]]) & 0x3fff))
                } else {
                    if data.len() < 5 || data[0] != 0x2f {
                        return Err(invalid);
                    }
                    let packed = u32::from_le_bytes(data[1..5].try_into().unwrap());
                    (1 + (packed & 0x3fff), 1 + ((packed >> 14) & 0x3fff))
                };
                rgba_size(width, height)?;
                payload = Some((width, height));
            }
            _ => {}
        }
        chunks = chunks.get(padded..).ok_or(invalid)?;
    }
    let shape = payload.ok_or(invalid)?;
    if canvas.is_some_and(|canvas| canvas != shape) {
        return Err(invalid);
    }
    Ok(shape)
}

pub(crate) fn decode_webp(bytes: &[u8]) -> Result<Rgba, &'static str> {
    let (width, height) = webp_shape(bytes)?;
    let size = rgba_size(width, height)?;
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|_| "invalid WebP header")?;
    decoder.set_memory_limit(DECODER_MEMORY);
    if decoder.is_animated() || decoder.dimensions() != (width, height) {
        return Err("unexpected WebP image shape");
    }
    let len = if decoder.has_alpha() { size } else { size / 4 * 3 };
    if decoder.output_buffer_size() != Some(len) {
        return Err("unexpected WebP buffer size");
    }
    let mut pixels = vec![0; len];
    decoder.read_image(&mut pixels).map_err(|_| "invalid WebP image data")?;
    if len == size { Ok(Rgba { width, height, rgba: pixels }) } else { from_rgb(width, height, &pixels) }
}

pub(crate) fn decode_gif(bytes: &[u8]) -> Result<Rgba, &'static str> {
    if bytes.len() > MAX_ENCODED || bytes.last() != Some(&0x3b) {
        return Err("invalid or oversized GIF");
    }
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.set_memory_limit(gif::MemoryLimit::Bytes(NonZeroU64::new(MAX_RGBA as u64).unwrap()));
    options.check_frame_consistency(true);
    options.check_lzw_end_code(true);
    let mut decoder = options.read_info(Cursor::new(bytes)).map_err(|_| "invalid GIF header")?;
    let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
    let size = rgba_size(width, height)?;
    let frame = decoder.next_frame_info().map_err(|_| "invalid GIF frame")?.ok_or("missing GIF frame")?;
    if frame.left != 0 || frame.top != 0 || u32::from(frame.width) != width || u32::from(frame.height) != height {
        return Err("GIF frame must fill the image");
    }
    let mut rgba = vec![0; size];
    decoder.read_into_buffer(&mut rgba).map_err(|_| "invalid GIF image data")?;
    if decoder.next_frame_info().map_err(|_| "invalid GIF trailer")?.is_some() {
        return Err("animated GIF is not supported");
    }
    use std::io::BufRead;
    if !decoder.into_inner().fill_buf().map_err(|_| "invalid GIF trailer")?.is_empty() {
        return Err("unexpected trailing GIF data");
    }
    Ok(Rgba { width, height, rgba })
}

pub(crate) fn encode_gif(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, &'static str> {
    if rgba.len() != rgba_size(width, height)? {
        return Err("RGBA byte count does not match the dimensions");
    }
    let pixels = rgba.as_chunks::<4>().0;
    let mut colors = BTreeMap::new();
    // Palette index zero is transparent. Preserve exact opaque colors while they fit.
    let mut palette = vec![0, 0, 0];
    for pixel in pixels.iter().filter(|pixel| pixel[3] >= 128) {
        let rgb = [pixel[0], pixel[1], pixel[2]];
        let index = colors.len() + 1;
        if let std::collections::btree_map::Entry::Vacant(entry) = colors.entry(rgb) {
            if index == 256 {
                break;
            }
            entry.insert(index as u8);
            palette.extend_from_slice(&rgb);
        }
    }
    let exact = pixels.iter().all(|pixel| pixel[3] < 128 || colors.contains_key(&[pixel[0], pixel[1], pixel[2]]));
    let indices: Vec<u8> = if exact {
        pixels.iter().map(|pixel| if pixel[3] < 128 { 0 } else { colors[&[pixel[0], pixel[1], pixel[2]]] }).collect()
    } else {
        palette.truncate(3);
        for r in 0..6 {
            for g in 0..6 {
                for b in 0..6 {
                    palette.extend_from_slice(&[r * 51, g * 51, b * 51]);
                }
            }
        }
        let bucket = |byte: u8| (u16::from(byte) + 25) / 51;
        pixels.iter().map(|pixel| if pixel[3] < 128 { 0 } else { (1 + bucket(pixel[0]) * 36 + bucket(pixel[1]) * 6 + bucket(pixel[2])) as u8 }).collect()
    };
    let mut output = Limited::default();
    let mut encoder = gif::Encoder::new(&mut output, width as u16, height as u16, &palette).map_err(|_| "could not encode GIF")?;
    let frame = gif::Frame::from_indexed_pixels(width as u16, height as u16, indices, Some(0));
    encoder.write_frame(&frame).map_err(|_| "could not encode GIF")?;
    encoder.into_inner().map_err(|_| "could not finish GIF")?;
    Ok(output.0)
}

fn drawing_image(width: u32, height: u32, rgba: &[u8]) -> Result<Rgba, &'static str> {
    if rgba.len() != rgba_size(width, height)? {
        return Err("RGBA byte count does not match the dimensions");
    }
    Ok(Rgba { width, height, rgba: rgba.to_vec() })
}

fn check_rect(image: &Rgba, x: u32, y: u32, width: u32, height: u32) -> Result<(), &'static str> {
    if width == 0
        || height == 0
        || x.checked_add(width).is_none_or(|right| right > image.width)
        || y.checked_add(height).is_none_or(|bottom| bottom > image.height)
    {
        return Err("drawing area is outside the image");
    }
    Ok(())
}

pub(crate) fn fill_rect(width: u32, height: u32, rgba: &[u8], rect: [u32; 4], color: [u8; 4]) -> Result<Rgba, &'static str> {
    let mut image = drawing_image(width, height, rgba)?;
    let [x, y, w, h] = rect;
    check_rect(&image, x, y, w, h)?;
    for row in y..y + h {
        let start = ((row * width + x) * 4) as usize;
        for pixel in image.rgba[start..start + w as usize * 4].as_chunks_mut::<4>().0 {
            *pixel = color;
        }
    }
    Ok(image)
}

pub(crate) fn draw_text(width: u32, height: u32, rgba: &[u8], origin: [u32; 2], text: &str, scale: u32, color: [u8; 4]) -> Result<Rgba, &'static str> {
    use font8x8::{BASIC_FONTS, UnicodeFonts};
    if !(1..=8).contains(&scale) || !(1..=64).contains(&text.len()) || text.bytes().any(|b| !(0x20..=0x7e).contains(&b)) {
        return Err("text must contain 1 to 64 printable ASCII characters at scale 1 to 8");
    }
    let mut image = drawing_image(width, height, rgba)?;
    let [x, y] = origin;
    let side = 8 * scale;
    check_rect(&image, x, y, text.len() as u32 * side, side)?;
    for (i, ch) in text.chars().enumerate() {
        let glyph = BASIC_FONTS.get(ch).ok_or("missing bitmap glyph")?;
        for (row, bits) in glyph.into_iter().enumerate() {
            for col in 0..8 {
                if bits & (1 << col) == 0 {
                    continue;
                }
                let left = x + i as u32 * side + col * scale;
                for dy in 0..scale {
                    let start = (((y + row as u32 * scale + dy) * width + left) * 4) as usize;
                    for pixel in image.rgba[start..start + scale as usize * 4].as_chunks_mut::<4>().0 {
                        *pixel = color;
                    }
                }
            }
        }
    }
    Ok(image)
}

#[derive(Default)]
struct Limited(Vec<u8>);
impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_ENCODED - self.0.len() {
            return Err(std::io::Error::other("encoded image exceeds the limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(crate) fn encode(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, &'static str> {
    if rgba.len() != rgba_size(width, height)? {
        return Err("RGBA byte count does not match the dimensions");
    }
    let mut output = Limited::default();
    let mut encoder = png::Encoder::new(&mut output, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fastest);
    let mut writer = encoder.write_header().map_err(|_| "could not encode PNG")?;
    writer.write_image_data(rgba).map_err(|_| "could not encode PNG")?;
    writer.finish().map_err(|_| "could not finish PNG")?;
    Ok(output.0)
}

pub(crate) fn register<'js>(
    ctx: &rquickjs::Ctx<'js>,
    native: &rquickjs::Object<'js>,
    budget: &std::rc::Rc<std::cell::RefCell<Budget>>,
    deadline: &std::rc::Rc<std::cell::Cell<Option<Instant>>>,
    live: bool,
) -> rquickjs::Result<()> {
    use rquickjs::{Array, Ctx, Exception, Function, Object, TypedArray};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    fn claim(ctx: &Ctx<'_>, live: bool, budget: &RefCell<Budget>, deadline: &Cell<Option<Instant>>) -> rquickjs::Result<()> {
        if !live {
            return Err(Exception::throw_message(ctx, "media only works while a plugin runs"));
        }
        budget.borrow_mut().claim(deadline.get()).map_err(|error| Exception::throw_message(ctx, error))
    }

    fn finish(ctx: &Ctx<'_>, deadline: &Cell<Option<Instant>>) -> rquickjs::Result<()> {
        if deadline.get().is_none_or(|deadline| Instant::now() > deadline) {
            return Err(Exception::throw_message(ctx, "image work exceeded its execution budget"));
        }
        Ok(())
    }

    fn image<'js>(ctx: Ctx<'js>, decoded: Rgba) -> rquickjs::Result<Object<'js>> {
        let result = Object::new(ctx.clone())?;
        result.set("width", decoded.width)?;
        result.set("height", decoded.height)?;
        result.set("rgba", TypedArray::new_copy(ctx, decoded.rgba)?)?;
        Ok(result)
    }

    fn number(ctx: &Ctx<'_>, value: f64, min: u32, max: u32) -> rquickjs::Result<u32> {
        if !(f64::from(min)..=f64::from(max)).contains(&value) || value.fract() != 0.0 {
            return Err(Exception::throw_range(ctx, "image coordinates and dimensions must be bounded integers"));
        }
        Ok(value as u32)
    }

    type Decode = fn(&[u8]) -> Result<Rgba, &'static str>;
    let decoders: [(&str, Decode); 4] = [("pngDecode", decode), ("jpegDecode", decode_jpeg), ("webpDecode", decode_webp), ("gifDecode", decode_gif)];
    for (name, decode) in decoders {
        let (budget, deadline): (Rc<_>, Rc<_>) = (budget.clone(), deadline.clone());
        native.set(
            name,
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, input: TypedArray<'js, u8>| -> rquickjs::Result<Object<'js>> {
                claim(&ctx, live, &budget, &deadline)?;
                // SAFETY: the codec runs entirely in Rust and no JS executes while this borrowed view exists.
                let decoded =
                    unsafe { input.as_bytes() }.ok_or("detached image input").and_then(decode).map_err(|error| Exception::throw_message(&ctx, error))?;
                finish(&ctx, &deadline)?;
                image(ctx, decoded)
            })?,
        )?;
    }
    type Encode = fn(u32, u32, &[u8]) -> Result<Vec<u8>, &'static str>;
    let encoders: [(&str, Encode); 2] = [("pngEncode", encode), ("gifEncode", encode_gif)];
    for (name, encode) in encoders {
        let (budget, deadline) = (budget.clone(), deadline.clone());
        native.set(
            name,
            Function::new(ctx.clone(), move |ctx: Ctx<'js>, width: f64, height: f64, input: TypedArray<'js, u8>| -> rquickjs::Result<TypedArray<'js, u8>> {
                claim(&ctx, live, &budget, &deadline)?;
                let width = number(&ctx, width, 1, MAX_SIDE)?;
                let height = number(&ctx, height, 1, MAX_SIDE)?;
                // SAFETY: no JS executes while the codec borrows the typed array.
                let encoded = unsafe { input.as_bytes() }
                    .ok_or("detached RGBA input")
                    .and_then(|bytes| encode(width, height, bytes))
                    .map_err(|error| Exception::throw_message(&ctx, error))?;
                finish(&ctx, &deadline)?;
                TypedArray::new_copy(ctx, encoded)
            })?,
        )?;
    }

    let (rect_budget, rect_deadline) = (budget.clone(), deadline.clone());
    native.set(
        "fillRect",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, geometry: Array<'js>, input: TypedArray<'js, u8>, color: TypedArray<'js, u8>| -> rquickjs::Result<Object<'js>> {
                claim(&ctx, live, &rect_budget, &rect_deadline)?;
                let width = number(&ctx, geometry.get(0)?, 1, MAX_SIDE)?;
                let height = number(&ctx, geometry.get(1)?, 1, MAX_SIDE)?;
                let rect = [
                    number(&ctx, geometry.get(2)?, 0, MAX_SIDE)?,
                    number(&ctx, geometry.get(3)?, 0, MAX_SIDE)?,
                    number(&ctx, geometry.get(4)?, 1, MAX_SIDE)?,
                    number(&ctx, geometry.get(5)?, 1, MAX_SIDE)?,
                ];
                // SAFETY: both arrays are read only and no JS executes while their bytes are borrowed.
                let color = unsafe { color.as_bytes() }
                    .and_then(|bytes| bytes.try_into().ok())
                    .ok_or_else(|| Exception::throw_range(&ctx, "color must be four RGBA bytes"))?;
                // SAFETY: drawing reads the input only and runs entirely in Rust.
                let drawn = unsafe { input.as_bytes() }
                    .ok_or("detached RGBA input")
                    .and_then(|bytes| fill_rect(width, height, bytes, rect, color))
                    .map_err(|error| Exception::throw_message(&ctx, error))?;
                finish(&ctx, &rect_deadline)?;
                image(ctx, drawn)
            },
        )?,
    )?;

    let (text_budget, text_deadline) = (budget.clone(), deadline.clone());
    native.set(
        "drawText",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'js>, geometry: Array<'js>, input: TypedArray<'js, u8>, text: String, color: TypedArray<'js, u8>| -> rquickjs::Result<Object<'js>> {
                claim(&ctx, live, &text_budget, &text_deadline)?;
                let width = number(&ctx, geometry.get(0)?, 1, MAX_SIDE)?;
                let height = number(&ctx, geometry.get(1)?, 1, MAX_SIDE)?;
                let origin = [number(&ctx, geometry.get(2)?, 0, MAX_SIDE)?, number(&ctx, geometry.get(3)?, 0, MAX_SIDE)?];
                let scale = number(&ctx, geometry.get(4)?, 1, 8)?;
                // SAFETY: both arrays are read only and no JS executes while their bytes are borrowed.
                let color = unsafe { color.as_bytes() }
                    .and_then(|bytes| bytes.try_into().ok())
                    .ok_or_else(|| Exception::throw_range(&ctx, "color must be four RGBA bytes"))?;
                // SAFETY: drawing reads the input only and runs entirely in Rust.
                let drawn = unsafe { input.as_bytes() }
                    .ok_or("detached RGBA input")
                    .and_then(|bytes| draw_text(width, height, bytes, origin, &text, scale, color))
                    .map_err(|error| Exception::throw_message(&ctx, error))?;
                finish(&ctx, &text_deadline)?;
                image(ctx, drawn)
            },
        )?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_decodes_color_and_gray_with_checked_headers() {
        let rgb = include_bytes!("../tests/fixtures/media-rgb.jpg");
        let gray = include_bytes!("../tests/fixtures/media-gray.jpg");
        let decoded = decode_jpeg(rgb).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert!(decoded.rgba.as_chunks::<4>().0.iter().all(|p| p[0] > 250 && p[1] < 5 && p[2] < 5 && p[3] == 255));
        assert_eq!(decode_jpeg(gray).unwrap().rgba, [127, 127, 127, 255, 127, 127, 127, 255]);
        assert!(decode_jpeg(&rgb[..rgb.len() - 3]).is_err());
        assert!(decode_jpeg(&vec![0; MAX_ENCODED + 1]).is_err());
        let mut oversized = rgb.to_vec();
        let sof = oversized.windows(2).position(|w| w == [0xff, 0xc0]).unwrap();
        oversized[sof + 7..sof + 9].copy_from_slice(&513u16.to_be_bytes());
        assert!(decode_jpeg(&oversized).is_err());
    }

    #[test]
    fn gif_roundtrip_rejects_animation_truncation_and_oversized_canvas() {
        let rgba = [255, 32, 0, 255, 12, 34, 56, 120];
        let encoded = encode_gif(2, 1, &rgba).unwrap();
        let decoded = decode_gif(&encoded).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(&decoded.rgba[..4], &rgba[..4]);
        assert_eq!(decoded.rgba[7], 0);
        assert!(decode_gif(&encoded[..encoded.len() - 1]).is_err());
        let mut oversized = encoded.clone();
        oversized[6..8].copy_from_slice(&513u16.to_le_bytes());
        assert!(decode_gif(&oversized).is_err());
        let mut concatenated = encoded.clone();
        concatenated.extend_from_slice(&encoded);
        assert!(decode_gif(&concatenated).is_err());

        let mut animated = Vec::new();
        let mut writer = gif::Encoder::new(&mut animated, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
        for index in [0, 1] {
            writer.write_frame(&gif::Frame::from_indexed_pixels(1, 1, vec![index], None)).unwrap();
        }
        writer.into_inner().unwrap();
        assert!(matches!(decode_gif(&animated), Err("animated GIF is not supported")));
    }

    #[test]
    fn gif_palette_is_bounded_even_at_the_maximum_pixel_count() {
        let rgba: Vec<u8> = (0..512 * 512u32).flat_map(|i| [i as u8, (i >> 8) as u8, (i >> 4) as u8, if i % 2 == 0 { 255 } else { 0 }]).collect();
        let start = Instant::now();
        let encoded = encode_gif(512, 512, &rgba).unwrap();
        let encode_time = start.elapsed();
        assert!(encoded.len() <= MAX_ENCODED);
        let start = Instant::now();
        let decoded = decode_gif(&encoded).unwrap();
        let decode_time = start.elapsed();
        assert_eq!((decoded.width, decoded.height), (512, 512));
        assert_eq!(decoded.rgba.len(), MAX_RGBA);
        for (src, dst) in rgba.as_chunks::<4>().0.iter().zip(decoded.rgba.as_chunks::<4>().0) {
            assert_eq!(dst[3], src[3]);
            if dst[3] == 255 {
                for channel in 0..3 {
                    assert!(src[channel].abs_diff(dst[channel]) <= 26);
                }
            }
        }
        eprintln!("512x512 GIF encode: {encode_time:?}; decode: {decode_time:?}");
    }

    #[test]
    fn webp_checks_container_and_bitstream_dimensions() {
        let rgba = [255, 0, 50, 255, 1, 2, 3, 100];
        let mut encoded = Vec::new();
        image_webp::WebPEncoder::new(&mut encoded).encode(&rgba, 2, 1, image_webp::ColorType::Rgba8).unwrap();
        let decoded = decode_webp(&encoded).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.rgba, rgba);
        assert!(decode_webp(&encoded[..encoded.len() - 1]).is_err());
        let vp8l = encoded.windows(4).position(|w| w == b"VP8L").unwrap();
        let mut oversized = encoded.clone();
        oversized[vp8l + 9..vp8l + 13].copy_from_slice(&512u32.to_le_bytes());
        assert!(decode_webp(&oversized).is_err());
        let frame = [0, 0, 0, 0x9d, 1, 0x2a, 1, 2, 1, 0];
        let mut bad = b"RIFF".to_vec();
        bad.extend_from_slice(&40u32.to_le_bytes());
        bad.extend_from_slice(b"WEBPVP8X");
        bad.extend_from_slice(&10u32.to_le_bytes());
        bad.extend_from_slice(&[0; 10]); // 1x1 canvas, 513x1 lossy bitstream.
        bad.extend_from_slice(b"VP8 ");
        bad.extend_from_slice(&10u32.to_le_bytes());
        bad.extend_from_slice(&frame);
        assert_eq!(bad.len(), 48);
        assert!(decode_webp(&bad).is_err());
    }

    #[test]
    fn drawing_is_bounded_and_does_not_modify_source_bytes() {
        let source = [0; 16 * 8 * 4];
        let rect = fill_rect(16, 8, &source, [4, 2, 2, 1], [1, 2, 3, 4]).unwrap();
        assert_eq!(&rect.rgba[(2 * 16 + 4) * 4..(2 * 16 + 6) * 4], &[1, 2, 3, 4, 1, 2, 3, 4]);
        assert_eq!(source, [0; 16 * 8 * 4]);
        assert!(fill_rect(16, 8, &source, [u32::MAX, 0, 1, 1], [0; 4]).is_err());
        let text = draw_text(16, 8, &source, [0, 0], "A", 1, [1, 2, 3, 255]).unwrap();
        assert!(text.rgba.as_chunks::<4>().0.contains(&[1, 2, 3, 255]));
        assert!(draw_text(16, 8, &source, [0, 0], "€", 1, [0; 4]).is_err());
        assert!(draw_text(16, 8, &source, [1, 0], "AA", 1, [0; 4]).is_err());
        assert!(draw_text(16, 8, &source, [0, 0], "A", 9, [0; 4]).is_err());
    }

    #[test]
    fn rgba_roundtrips_and_invalid_inputs_are_rejected() {
        let rgba = [255, 0, 0, 255, 5, 6, 7, 0];
        let encoded = encode(2, 1, &rgba).unwrap();
        let decoded = decode(&encoded).unwrap();
        assert_eq!((decoded.width, decoded.height), (2, 1));
        assert_eq!(decoded.rgba, rgba);
        assert!(encode(0, 1, &[]).is_err());
        assert!(encode(513, 1, &[]).is_err());
        assert!(encode(1, 1, &[1, 2, 3]).is_err());
        assert!(decode(b"invalid").is_err());
        assert!(decode(&encoded[..encoded.len() - 3]).is_err());
        assert!(decode(&vec![0; MAX_ENCODED + 1]).is_err());
        let mut oversized = Vec::new();
        let mut encoder = png::Encoder::new(&mut oversized, 513, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&vec![0; 513 * 4]).unwrap();
        writer.finish().unwrap();
        assert!(decode(&oversized).is_err());
    }
}
