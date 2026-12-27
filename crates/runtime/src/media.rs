//! A small, static PNG codec for plugin-owned bytes. No files, metadata, or network access.
use std::io::{Cursor, Write};
use std::time::{Duration, Instant};

const MAX_SIDE: u32 = 512;
const MAX_RGBA: usize = MAX_SIDE as usize * MAX_SIDE as usize * 4;
const MAX_PNG: usize = 2 << 20;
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
        return Err("PNG dimensions must be 1–512 pixels");
    }
    Ok(width as usize * height as usize * 4)
}

pub(crate) struct Rgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Rgba, &'static str> {
    if bytes.len() > MAX_PNG {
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

#[derive(Default)]
struct Limited(Vec<u8>);
impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_PNG - self.0.len() {
            return Err(std::io::Error::other("PNG output exceeds the limit"));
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(decode(&vec![0; MAX_PNG + 1]).is_err());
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
