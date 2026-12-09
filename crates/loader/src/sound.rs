//! `ctx.ui.playSound(url, volume)`: a sound from an https address, fetched once into `cache\sounds` and played through
//! Windows' MCI on a thread of its own, so AntiSnitch's alarm and WebcamStartNotifier's chimes sound as in Endcord.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::Media::Multimedia::mciSendStringW;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();
static NEXT: AtomicU32 = AtomicU32::new(1);
/// Sounds playing at once; past this many, a new one is skipped
const AT_ONCE: usize = 4;
static PLAYING: AtomicUsize = AtomicUsize::new(0);

pub fn set_cache(cache: PathBuf) {
    _ = FOLDER.set(cache.join("sounds"));
}

fn send(command: &str) -> u32 {
    let wide: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) }
}

/// A stable file name for an address
fn file_for(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let extension = url.split(['?', '#']).next().and_then(|path| path.rsplit('.').next()).filter(|ext| ["mp3", "wav", "ogg"].contains(ext)).unwrap_or("mp3");
    format!("{hash:016x}.{extension}")
}

/// Plays the sound at `url` at `volume` (0 to 100); returns false when it can't start
pub fn play(url: &str, volume: f64) -> bool {
    let Some(folder) = FOLDER.get().cloned() else { return false };
    if PLAYING.fetch_add(1, Ordering::Relaxed) >= AT_ONCE {
        PLAYING.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    let url = url.to_owned();
    let level = (volume.clamp(0.0, 100.0) * 10.0).round() as u32;
    let started = std::thread::Builder::new().name("endcord-sound".into()).spawn(move || {
        let path = folder.join(file_for(&url));
        if !path.is_file() {
            match crate::net::get_bytes(&url) {
                Ok((200, bytes)) if !bytes.is_empty() && bytes.len() < (16 << 20) => {
                    // Through a temporary file: a half-written one (two plays at once, a crash) would be trusted forever
                    _ = endcord_common::write_atomic(&path, &bytes);
                }
                _ => {
                    crate::settings::log_warn("sound: couldn't fetch a sound a plugin asked for");
                    PLAYING.fetch_sub(1, Ordering::Relaxed);
                    return;
                }
            }
        }
        let alias = format!("endcord{}", NEXT.fetch_add(1, Ordering::Relaxed));
        let kind = if path.extension().is_some_and(|ext| ext == "wav") { "waveaudio" } else { "mpegvideo" };
        if send(&format!("open \"{}\" type {kind} alias {alias}", path.display())) == 0 {
            if kind == "mpegvideo" {
                send(&format!("setaudio {alias} volume to {level}"));
            }
            send(&format!("play {alias} wait"));
            send(&format!("close {alias}"));
        }
        PLAYING.fetch_sub(1, Ordering::Relaxed);
    });
    if started.is_err() {
        PLAYING.fetch_sub(1, Ordering::Relaxed);
        return false;
    }
    true
}
