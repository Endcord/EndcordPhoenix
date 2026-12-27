//! Validation for the cached assets Endcord itself opens. Discord's image loader is separate.

use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

const MAX_SOUND_BYTES: usize = 8 << 20;
const MAX_SOUND_SECONDS: usize = 60;

fn regular(meta: &Metadata) -> bool {
    if !meta.is_file() || meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    true
}

/// None means missing; linked, nonregular, oversized and changed files are errors.
pub(crate) fn read_bounded(path: &Path, max: usize) -> io::Result<Option<Vec<u8>>> {
    let invalid = || io::Error::other("invalid media cache file");
    if let Some(parent) = path.parent() {
        let directory = match fs::symlink_metadata(parent) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !directory.is_dir() || directory.file_type().is_symlink() {
            return Err(invalid());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if directory.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(invalid());
            }
        }
    }
    let before = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !regular(&before) || before.len() == 0 || before.len() > max as u64 {
        return Err(invalid());
    }
    let file = File::open(path)?;
    let opened = file.metadata()?;
    if !regular(&opened) || opened.len() != before.len() {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (opened.dev(), opened.ino()) != (before.dev(), before.ino()) {
            return Err(invalid());
        }
    }
    let mut bytes = Vec::with_capacity(opened.len() as usize);
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != opened.len() || bytes.len() > max {
        return Err(invalid());
    }
    Ok(Some(bytes))
}

#[derive(Clone, Copy)]
enum Sound {
    Mp3,
    Wav,
}

impl Sound {
    fn for_url(url: &str) -> Option<Self> {
        match url {
            "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.wav" => Some(Self::Wav),
            "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.mp3"
            | "https://www.myinstants.com/media/sounds/nextel-walkie-talkie.mp3"
            | "https://raw.githubusercontent.com/redbaron2k7/videoStartNotifier/117738bff76699a89531a067e321b6406bffbc88/start.mp3"
            | "https://raw.githubusercontent.com/redbaron2k7/videoStartNotifier/117738bff76699a89531a067e321b6406bffbc88/stop.mp3" => Some(Self::Mp3),
            _ => None,
        }
    }

    fn accepts(self, bytes: &[u8]) -> bool {
        bytes.len() <= MAX_SOUND_BYTES
            && match self {
                Self::Mp3 => mp3(bytes),
                Self::Wav => wav(bytes),
            }
    }

    fn file_name(self, url: &str) -> String {
        let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
        let extension = match self {
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
        };
        format!("{hash:016x}.{extension}")
    }
}

/// Validate cached bytes too, and never overwrite an invalid cache with a new fetch.
pub(crate) fn sound_path(folder: &Path, url: &str, fetch: impl FnOnce() -> Option<Vec<u8>>) -> Option<PathBuf> {
    let kind = Sound::for_url(url)?;
    let path = folder.join(kind.file_name(url));
    match read_bounded(&path, MAX_SOUND_BYTES).ok()? {
        Some(bytes) => kind.accepts(&bytes).then_some(path),
        None => {
            let bytes = fetch()?;
            if !kind.accepts(&bytes) {
                return None;
            }
            endcord_common::write_atomic(&path, &bytes).ok()?;
            // If another local writer replaced the path while downloading, fail before handing it to a player.
            let cached = read_bounded(&path, MAX_SOUND_BYTES).ok()??;
            (cached == bytes).then_some(path)
        }
    }
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?)))
}

fn dword(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

fn wav(bytes: &[u8]) -> bool {
    wav_samples(bytes).is_some()
}

fn wav_samples(bytes: &[u8]) -> Option<usize> {
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" || dword(bytes, 4)?.checked_add(8)? != bytes.len() {
        return None;
    }
    let mut at = 12;
    let (mut format, mut samples) = (None, None);
    let mut chunks = 0;
    while at < bytes.len() {
        chunks += 1;
        if chunks > 64 {
            return None;
        }
        let tag = bytes.get(at..at + 4)?;
        let len = dword(bytes, at + 4)?;
        let start = at + 8;
        let end = start.checked_add(len)?;
        let data = bytes.get(start..end)?;
        at = end.checked_add(len % 2)?;
        if at > bytes.len() {
            return None;
        }
        match tag {
            b"fmt " => {
                if format.is_some() || !matches!(len, 16 | 18 | 40) {
                    return None;
                }
                let mut codec = word(data, 0)?;
                let channels = word(data, 2)?;
                let rate = dword(data, 4)?;
                let byte_rate = dword(data, 8)?;
                let align = word(data, 12)?;
                let bits = word(data, 14)?;
                if codec == 0xfffe {
                    // WAVE_FORMAT_EXTENSIBLE with the standard PCM or IEEE float subtype GUID.
                    if len != 40
                        || word(data, 16)? != 22
                        || !(1..=bits).contains(&word(data, 18)?)
                        || data.get(26..40)? != [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]
                    {
                        return None;
                    }
                    codec = word(data, 24)?;
                } else if len != 16 && (len != 18 || word(data, 16)? != 0) {
                    return None;
                }
                if !matches!((codec, bits), (1, 8 | 16 | 24 | 32) | (3, 32))
                    || !(1..=2).contains(&channels)
                    || !(8_000..=96_000).contains(&rate)
                    || align != channels * (bits / 8)
                    || byte_rate != rate * align
                {
                    return None;
                }
                format = Some((rate, align));
            }
            b"data" => {
                let (rate, align) = format?;
                if samples.is_some() || len == 0 || len % align != 0 || len / align > rate * MAX_SOUND_SECONDS {
                    return None;
                }
                samples = Some(len / align);
            }
            _ => {}
        }
    }
    samples
}

fn mp3(bytes: &[u8]) -> bool {
    mp3_frames(bytes).is_some()
}

fn mp3_frames(mut bytes: &[u8]) -> Option<usize> {
    if bytes.starts_with(b"ID3") {
        let header = bytes.get(..10)?;
        let version = header[3];
        let flags = header[5];
        let valid_flags = match version {
            2 => 0xc0,
            3 => 0xe0,
            4 => 0xf0,
            _ => return None,
        };
        if header[4] == 255 || flags & !valid_flags != 0 || header[6..10].iter().any(|b| b & 0x80 != 0) {
            return None;
        }
        let size = header[6..10].iter().fold(0usize, |size, b| size * 128 + usize::from(*b));
        let end = 10usize.checked_add(size)?;
        if version == 4 && flags & 0x10 != 0 {
            let footer = bytes.get(end..end.checked_add(10)?)?;
            if &footer[..3] != b"3DI" || footer[3..] != header[3..] {
                return None;
            }
            bytes = bytes.get(end + 10..)?;
        } else {
            bytes = bytes.get(end..)?;
        }
    }
    if bytes.len() >= 128 && bytes[bytes.len() - 128..].starts_with(b"TAG") {
        bytes = &bytes[..bytes.len() - 128];
    }
    const MPEG1: [usize; 16] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0];
    const MPEG2: [usize; 16] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0];
    let (mut frames, mut samples, mut rate_and_version) = (0, 0usize, None);
    while !bytes.is_empty() {
        let frame = bytes.get(..4)?;
        let version = (frame[1] >> 3) & 3;
        let layer = (frame[1] >> 1) & 3;
        let frequency = usize::from((frame[2] >> 2) & 3);
        if frame[0] != 0xff || frame[1] & 0xe0 != 0xe0 || version == 1 || layer != 1 || frequency == 3 || frame[3] & 3 == 2 {
            return None;
        }
        let rate = [44100, 48000, 32000][frequency]
            / match version {
                3 => 1,
                2 => 2,
                _ => 4,
            };
        if rate_and_version.is_some_and(|previous| previous != (rate, version)) {
            return None;
        }
        rate_and_version = Some((rate, version));
        let bitrate_index = usize::from(frame[2] >> 4);
        let (table, coefficient, per_frame) = if version == 3 { (&MPEG1, 144, 1152) } else { (&MPEG2, 72, 576) };
        let bitrate = table[bitrate_index];
        if bitrate == 0 {
            return None;
        }
        let len = coefficient * bitrate * 1000 / rate + usize::from((frame[2] >> 1) & 1);
        let minimum = 4
            + if frame[1] & 1 == 0 { 2 } else { 0 }
            + match (version, frame[3] >> 6) {
                (3, 3) => 17,
                (3, _) => 32,
                (_, 3) => 9,
                _ => 17,
            };
        if len < minimum {
            return None;
        }
        bytes = bytes.get(len..)?;
        samples = samples.checked_add(per_frame)?;
        if samples > rate * MAX_SOUND_SECONDS {
            return None;
        }
        frames += 1;
    }
    (frames > 0).then_some(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn test_dir() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let dir = std::env::temp_dir().join(format!("endcord-asset-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn wav_fixture() -> Vec<u8> {
        // Four silent 16-bit samples, synthesized here; no external audio.
        let mut bytes = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x08\0\0\0".to_vec();
        bytes.extend([0; 8]);
        bytes
    }

    fn mp3_fixture() -> Vec<u8> {
        // Synthetic structural MPEG-1 Layer III frames; not decoded or played.
        let mut bytes = vec![0; 417 * 2];
        for frame in bytes.as_chunks_mut::<417>().0 {
            frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        }
        bytes
    }

    #[test]
    fn wav_and_mp3_require_complete_bounded_structures() {
        let wave = wav_fixture();
        let mp3 = mp3_fixture();
        assert_eq!(wav_samples(&wave), Some(4));
        assert_eq!(mp3_frames(&mp3), Some(2));
        for truncated in [&wave[..wave.len() - 1], b"RIFFhtml error"] {
            assert!(!wav(truncated));
        }
        for truncated in [&mp3[..mp3.len() - 1], b"ID3\x04\x00\x00\x7f\x7f\x7f\x7f", b"<html>error</html>"] {
            assert!(!super::mp3(truncated));
        }
        let mut malformed = wave.clone();
        malformed[32..34].copy_from_slice(&0u16.to_le_bytes());
        assert!(!wav(&malformed));
        let mut malformed = mp3.clone();
        malformed[417 + 2] = 0xf0;
        assert!(!super::mp3(&malformed));
        let mut with_metadata = b"ID3\x04\x00\x00\x00\x00\x00\x03abc".to_vec();
        with_metadata.extend_from_slice(&mp3);
        assert!(super::mp3(&with_metadata));
    }

    #[test]
    fn cache_is_validated_on_every_use_and_invalid_data_is_not_replaced() {
        let dir = test_dir();
        let url = "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/moyai/moyai.wav";
        let path = sound_path(&dir, url, || Some(wav_fixture())).unwrap();
        assert_eq!(sound_path(&dir, url, || panic!("cached asset must not fetch")), Some(path.clone()));
        fs::write(&path, b"wrong bytes").unwrap();
        assert!(sound_path(&dir, url, || panic!("invalid cached asset must not fetch")).is_none());
        assert_eq!(fs::read(&path).unwrap(), b"wrong bytes");
        assert!(sound_path(&dir, "https://example.test/a.wav", || panic!("arbitrary URL")).is_none());
        fs::remove_file(&path).unwrap();
        assert!(sound_path(&dir, url, || Some(mp3_fixture())).is_none());
        assert!(!path.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cache_reader_rejects_nonregular_and_oversized_files() {
        let dir = test_dir();
        let path = dir.join("asset");
        assert!(read_bounded(&path, 4).unwrap().is_none());
        fs::write(&path, b"12345").unwrap();
        assert!(read_bounded(&path, 4).is_err());
        assert!(read_bounded(&dir, 4).is_err());
        #[cfg(unix)]
        {
            let link = dir.join("link");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(read_bounded(&link, 8).is_err());
            fs::remove_file(&link).unwrap();
            fs::hard_link(&path, &link).unwrap();
            assert!(read_bounded(&path, 8).is_err());
            fs::remove_file(&link).unwrap();
            let folder_link = dir.join("folder");
            std::os::unix::fs::symlink(&dir, &folder_link).unwrap();
            assert!(read_bounded(&folder_link.join("asset"), 8).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
