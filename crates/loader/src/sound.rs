//! `ctx.ui.playSound(url, volume)`: fetches an https sound once into `cache\sounds` and plays it through MCI on its own
//! thread.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::Media::Multimedia::mciSendStringW;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();
static NEXT: AtomicU32 = AtomicU32::new(1);
/// New sounds are skipped while this many play
const AT_ONCE: usize = 4;
static PLAYING: AtomicUsize = AtomicUsize::new(0);

pub fn set_cache(cache: PathBuf) {
    _ = FOLDER.set(cache.join("sounds"));
}

fn send(command: &str) -> u32 {
    let wide: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` ends in a zero and outlives the call. No reply buffer (null, length 0) and no window to notify.
    unsafe { mciSendStringW(wide.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) }
}

fn file_for(url: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in url.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let extension = url.split(['?', '#']).next().and_then(|path| path.rsplit('.').next()).filter(|ext| ["mp3", "wav", "ogg"].contains(ext)).unwrap_or("mp3");
    format!("{hash:016x}.{extension}")
}

/// `volume` is 0 to 100. False when the sound can't start.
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
                    // Atomic, since a half-written file would stay cached forever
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
        // mpegvideo plays WAV too and is the one that takes a volume; waveaudio is the fallback, at full volume
        let opened = send(&format!("open \"{}\" type mpegvideo alias {alias}", path.display())) == 0;
        if opened {
            send(&format!("setaudio {alias} volume to {level}"));
        }
        if opened || send(&format!("open \"{}\" type waveaudio alias {alias}", path.display())) == 0 {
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
