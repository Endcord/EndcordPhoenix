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
        let Some(path) = crate::assets::sound_path(&folder, &url, || match crate::net::get_bytes(&url) {
            Ok((200, bytes)) => Some(bytes),
            _ => None,
        }) else {
            crate::settings::log_warn("sound: refused or unavailable cached asset");
            PLAYING.fetch_sub(1, Ordering::Relaxed);
            return;
        };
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
