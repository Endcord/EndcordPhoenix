//! Bounded single-frame GIF decoder for sprite sheets, as RGBA.

pub const MAX_BYTES: usize = 1 << 20;

/// A picture, four bytes a pixel (red, green, blue, alpha), rows top to bottom
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The pixel at (`x`, `y`), see-through outside the picture
    pub fn at(&self, x: usize, y: usize) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let at = (y * self.width + x) * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2], self.rgba[at + 3]]
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn word(&mut self) -> Option<usize> {
        Some(usize::from(self.byte()?) | usize::from(self.byte()?) << 8)
    }

    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(length)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    /// A run of sub-blocks (a length byte, that many bytes, until a zero length), joined
    fn blocks(&mut self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let length = usize::from(self.byte()?);
            if length == 0 {
                return Some(out);
            }
            out.extend_from_slice(self.take(length)?);
        }
    }
}

/// A complete single-frame GIF, without trailing or animated data.
pub fn decode(bytes: &[u8]) -> Option<Picture> {
    if bytes.len() > MAX_BYTES || bytes.last() != Some(&0x3b) {
        return None;
    }
    let mut reader = Reader { bytes, at: 0 };
    let signature = reader.take(6)?;
    if signature != b"GIF87a" && signature != b"GIF89a" {
        return None;
    }
    let (width, height) = (reader.word()?, reader.word()?);
    if width == 0 || height == 0 || width > 512 || height > 512 {
        return None;
    }
    let flags = reader.byte()?;
    reader.take(2)?;
    let mut palette: &[u8] = &[];
    if flags & 0x80 != 0 {
        palette = reader.take(3 << ((flags & 7) + 1))?;
    }
    let mut transparent = None;
    loop {
        match reader.byte()? {
            0x21 => {
                let label = reader.byte()?;
                let data = reader.blocks()?;
                if label == 0xf9 {
                    if data.len() != 4 {
                        return None;
                    }
                    transparent = (data[0] & 1 != 0).then_some(data[3]);
                }
            }
            0x2c => {
                let (left, top, w, h) = (reader.word()?, reader.word()?, reader.word()?, reader.word()?);
                if w == 0 || h == 0 || left.checked_add(w)? > width || top.checked_add(h)? > height {
                    return None;
                }
                let packed = reader.byte()?;
                if packed & 0x80 != 0 {
                    palette = reader.take(3 << ((packed & 7) + 1))?;
                }
                let interlaced = packed & 0x40 != 0;
                let minimum = reader.byte()?;
                if !(2..=8).contains(&minimum) {
                    return None;
                }
                if palette.is_empty() || transparent.is_some_and(|index| usize::from(index) >= palette.len() / 3) {
                    return None;
                }
                let indexes = lzw(&reader.blocks()?, minimum, w * h)?;
                loop {
                    match reader.byte()? {
                        0x3b if reader.at == bytes.len() => break,
                        0x21 => {
                            reader.byte()?;
                            reader.blocks()?;
                        }
                        _ => return None,
                    }
                }
                let mut rgba = vec![0u8; width * height * 4];
                let rows: Vec<usize> = if interlaced {
                    (0..h).step_by(8).chain((4..h).step_by(8)).chain((2..h).step_by(4)).chain((1..h).step_by(2)).collect()
                } else {
                    (0..h).collect()
                };
                for (row_index, &row) in rows.iter().enumerate() {
                    for column in 0..w {
                        let &index = indexes.get(row_index * w + column)?;
                        let (x, y) = (left + column, top + row);
                        if Some(index) == transparent {
                            continue;
                        }
                        let color = palette.get(usize::from(index) * 3..usize::from(index) * 3 + 3)?;
                        let at = (y * width + x) * 4;
                        rgba[at..at + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
                    }
                }
                return Some(Picture { width, height, rgba });
            }
            _ => return None,
        }
    }
}

/// Require exactly `count` colour indexes and a terminating LZW end code.
fn lzw(data: &[u8], minimum: u8, count: usize) -> Option<Vec<u8>> {
    const MAX: usize = 4096;
    let clear = 1usize << minimum;
    let end = clear + 1;
    let mut prefix = vec![0u16; MAX];
    let mut suffix = vec![0u8; MAX];
    let mut first = vec![0u8; MAX];
    for code in 0..clear {
        suffix[code] = code as u8;
        first[code] = code as u8;
    }
    let mut width = u32::from(minimum) + 1;
    let mut next = end + 1;
    let mut previous: Option<usize> = None;
    let (mut bits, mut held, mut at) = (0u32, 0u32, 0usize);
    let mut out = Vec::with_capacity(count);
    let mut string = Vec::new();
    let mut initialized = false;
    loop {
        while held < width {
            let &byte = data.get(at)?;
            bits |= u32::from(byte) << held;
            held += 8;
            at += 1;
        }
        let code = (bits & ((1 << width) - 1)) as usize;
        bits >>= width;
        held -= width;
        if code == clear {
            initialized = true;
            width = u32::from(minimum) + 1;
            next = end + 1;
            previous = None;
            continue;
        }
        if !initialized {
            return None;
        }
        if code == end {
            return (out.len() == count && at == data.len()).then_some(out);
        }
        if out.len() == count {
            return None;
        }
        let Some(last) = previous else {
            if code >= clear {
                return None;
            }
            out.push(code as u8);
            previous = Some(code);
            continue;
        };
        let head = if code < next {
            first[code]
        } else if code == next {
            first[last]
        } else {
            return None;
        };
        if next < MAX {
            prefix[next] = last as u16;
            suffix[next] = head;
            first[next] = first[last];
            next += 1;
            if next == 1 << width && width < 12 {
                width += 1;
            }
        }
        string.clear();
        let mut walk = code;
        while walk >= clear {
            if walk <= end || walk >= next || string.len() >= count - out.len() {
                return None;
            }
            string.push(suffix[walk]);
            let lower = usize::from(prefix[walk]);
            if lower >= walk {
                return None;
            }
            walk = lower;
        }
        string.push(suffix[walk]);
        if string.len() > count - out.len() {
            return None;
        }
        out.extend(string.iter().rev());
        previous = Some(code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_one_pixel_see_through_gif() {
        // The classic 1x1 transparent GIF
        let bytes =
            b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
        let picture = decode(bytes).unwrap();
        assert_eq!((picture.width, picture.height), (1, 1));
        assert_eq!(picture.at(0, 0), [0, 0, 0, 0], "index 0 is the see-through colour");
    }

    #[test]
    fn reads_an_opaque_gif_with_repeats() {
        // 4x2, two colours (red, blue), red red blue blue / blue blue red red, written by hand: codes of 3 bits
        // clear(4) 0 0 1 1 1 1 0 0 end(5)
        let codes = [4u16, 0, 0, 1, 1, 1, 1, 0, 0, 5];
        // Code width grows from 3 to 4 bits once code 8 is assigned (after the fifth data code)
        let mut bits = 0u64;
        let mut held = 0u32;
        let mut width = 3u32;
        let mut next = 6;
        let mut previous = false;
        for &code in &codes {
            bits |= u64::from(code) << held;
            held += width;
            if code != 4 && code != 5 {
                if previous {
                    next += 1;
                    if next == 1 << width {
                        width += 1;
                    }
                }
                previous = true;
            }
        }
        let data: Vec<u8> = (0..held.div_ceil(8)).map(|byte| (bits >> (byte * 8)) as u8).collect();
        let mut bytes = b"GIF89a\x04\x00\x02\x00\x80\x00\x00\xff\x00\x00\x00\x00\xff,\x00\x00\x00\x00\x04\x00\x02\x00\x00\x02".to_vec();
        bytes.push(data.len() as u8);
        bytes.extend(&data);
        bytes.extend(b"\x00;");
        let picture = decode(&bytes).unwrap();
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let row = |y| (0..4).map(|x| picture.at(x, y)).collect::<Vec<_>>();
        assert_eq!(row(0), [red, red, blue, blue]);
        assert_eq!(row(1), [blue, blue, red, red]);
    }

    #[test]
    fn rejects_truncated_oversized_and_extra_frame_data() {
        let bytes =
            b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\xff\xff\x00\x00\x00!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";
        assert!(decode(bytes).is_some());
        for len in 0..bytes.len() {
            assert!(decode(&bytes[..len]).is_none());
        }
        let mut bad = bytes.to_vec();
        bad[6..8].copy_from_slice(&513u16.to_le_bytes());
        assert!(decode(&bad).is_none());
        let mut bad = bytes.to_vec();
        bad[bytes.len() - 3] = 0; // removes LZW end code
        assert!(decode(&bad).is_none());
        let mut bad = bytes.to_vec();
        bad.pop();
        let image = bytes.iter().position(|byte| *byte == b',').unwrap();
        bad.extend_from_slice(&bytes[image..]);
        assert!(decode(&bad).is_none());
        assert!(decode(&vec![0; MAX_BYTES + 1]).is_none());
    }

    #[test]
    #[ignore = "needs the sprite sheet at ENDCORD_ONEKO_GIF"]
    fn reads_the_oneko_sprite_sheet() {
        let path = std::env::var_os("ENDCORD_ONEKO_GIF").expect("ENDCORD_ONEKO_GIF");
        let picture = decode(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!((picture.width, picture.height), (256, 128));
        let opaque = picture.rgba.chunks(4).filter(|pixel| pixel[3] == 255).count();
        println!("{opaque} opaque pixels of {}", picture.width * picture.height);
        assert!(opaque > 2000 && opaque < 256 * 128 / 2, "cats on a see-through sheet");
        // The idle cat's cell (sprite -3, -3) has pixels in it
        assert!((96..128).any(|y| (96..128).any(|x| picture.at(x, y)[3] == 255)));
    }
}
