//! Pictures a plugin chooses, shown where Discord draws an avatar, a banner or a badge (`ui.image`).
//!
//! Phoenix builds those addresses itself from a hash (`…/avatars/{user}/{hash}.png`, `…/badge-icons/{hash}.png`), so a
//! plugin gets a stand-in hash for its picture: hex, starting with [`MARK`], derived from the address and at least as
//! long as it. The plugin puts it where the hash goes (an avatar override, a badge's icon); Phoenix builds its address
//! around it and hands that to its media loader, whose entry is hooked: an address holding a stand-in gets the picture's
//! own address written over it, in the same buffer (the stand-in makes the buffer long enough), so nothing is allocated
//! or freed on Discord's heap.

use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// What every stand-in starts with: hex, so it reads as a hash, and longer than Discord's own 32-digit ones
pub const MARK: &str = "ecec";
/// The shortest stand-in, longer than any hash Discord makes (32 digits, or "a_" and 32)
const SHORTEST: usize = 40;
/// The longest address a picture may have
const LONGEST: usize = 1000;

struct Picture {
    url: String,
    owners: Vec<String>,
}

static PICTURES: RwLock<Option<HashMap<String, Picture>>> = RwLock::new(None);
/// Whether any picture is registered: the hook's fast way out
static ANY: AtomicBool = AtomicBool::new(false);

pub fn any() -> bool {
    ANY.load(Ordering::Relaxed)
}

fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |hash, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

/// The stand-in hash for an address: the same address always gets the same one
pub fn key_for(url: &str) -> String {
    let length = url.len().max(SHORTEST);
    let mut key = String::from(MARK);
    let mut seed = 0xcbf2_9ce4_8422_2325;
    while key.len() < length {
        seed = fnv(seed, url.as_bytes());
        key.push_str(&format!("{seed:016x}"));
    }
    key.truncate(length);
    key
}

/// An address a picture may come from: https, plain ASCII, no spaces, quotes or control characters
fn acceptable(url: &str) -> bool {
    url.len() <= LONGEST
        && url.strip_prefix("https://").is_some_and(|rest| rest.split('/').next().is_some_and(|host| !host.is_empty() && !host.contains('@')))
        && url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'`'))
}

/// Registers `url` for `plugin`; the stand-in hash to use for it, or None for an address that can't be a picture
pub fn add(plugin: &str, url: &str) -> Option<String> {
    if !acceptable(url) {
        return None;
    }
    let key = key_for(url);
    let mut pictures = PICTURES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let picture = pictures.get_or_insert_with(HashMap::new).entry(key.clone()).or_insert_with(|| Picture { url: url.to_owned(), owners: Vec::new() });
    if !picture.owners.iter().any(|owner| owner == plugin) {
        picture.owners.push(plugin.to_owned());
    }
    ANY.store(true, Ordering::Relaxed);
    Some(key)
}

/// Forgets every picture `plugin` registered (it stopped)
pub fn release(plugin: &str) {
    let mut pictures = PICTURES.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(map) = pictures.as_mut() else { return };
    map.retain(|_, picture| {
        picture.owners.retain(|owner| owner != plugin);
        !picture.owners.is_empty()
    });
    ANY.store(!map.is_empty(), Ordering::Relaxed);
}

/// The picture an address Phoenix built stands for, if it holds a stand-in
pub fn target(url: &[u8]) -> Option<String> {
    let mark = MARK.as_bytes();
    let pictures = PICTURES.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = pictures.as_ref()?;
    // A stand-in starts where a hex run does; a real hash can hold the mark too, so each place it shows is tried
    let starts = (0..url.len().saturating_sub(mark.len() - 1)).filter(|&at| url[at..].starts_with(mark) && (at == 0 || !url[at - 1].is_ascii_hexdigit()));
    starts.into_iter().find_map(|start| {
        let run = url[start..].iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
        let key = std::str::from_utf8(&url[start..start + run]).ok()?;
        map.get(key).map(|picture| picture.url.clone())
    })
}

/// Writes the picture's address over the `String` at `field` (capacity, pointer, length) when it holds a stand-in and
/// the picture's address fits in its buffer. Returns whether it did.
///
/// # Safety
/// `field` is a `String` Discord's media loader owns and nothing else is using for the call.
pub unsafe fn rewrite_in_place(field: usize) -> bool {
    if !unsafe { crate::settings::readable(field, 24) } {
        return false;
    }
    let [capacity, pointer, length] = unsafe { std::ptr::read_unaligned(field as *const [usize; 3]) };
    if pointer == 0 || length == 0 || length > capacity || capacity > 1 << 20 || !unsafe { crate::settings::readable(pointer, capacity) } {
        return false;
    }
    let url = unsafe { std::slice::from_raw_parts(pointer as *const u8, length) };
    let Some(picture) = target(url) else { return false };
    if picture.len() > capacity {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(picture.as_ptr(), pointer as *mut u8, picture.len());
        std::ptr::write_unaligned((field + 16) as *mut usize, picture.len());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stand_ins_are_long_hex_and_stable() {
        let url = "https://cdn.discordapp.com/attachments/1/2/me.png?ex=1&is=2&hm=3";
        let key = key_for(url);
        assert_eq!(key, key_for(url));
        assert!(key.starts_with(MARK) && key.len() == url.len() && key.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(key_for("https://x.example/a.png").len(), SHORTEST, "never as short as a real hash");
        assert_ne!(key_for("https://x.example/a.png"), key_for("https://x.example/b.png"));
    }

    #[test]
    fn only_https_pictures() {
        assert!(add("t", "http://x.example/a.png").is_none());
        assert!(add("t", "https://user@x.example/a.png").is_none());
        assert!(add("t", "https://x.example/a b.png").is_none());
        assert!(add("t", "javascript:alert(1)").is_none());
        assert!(add("t", &format!("https://x.example/{}", "a".repeat(1000))).is_none());
    }

    #[test]
    fn a_built_address_is_written_over_in_its_own_buffer() {
        let picture = "https://cdn.discordapp.com/attachments/1/2/me.png";
        let key = add("test-rewrite", picture).unwrap();
        // What Phoenix builds around the stand-in, in a buffer of its own
        let built = format!("https://cdn.discordapp.com/avatars/123/{key}.webp?size=80");
        let mut buffer = built.clone().into_bytes();
        buffer.reserve(8);
        let mut field: [usize; 3] = [buffer.capacity(), buffer.as_mut_ptr() as usize, buffer.len()];
        assert!(unsafe { rewrite_in_place(field.as_mut_ptr() as usize) });
        let length = unsafe { std::ptr::read_volatile(&field[2]) };
        assert_eq!(&buffer[..length], picture.as_bytes());
        assert_eq!(unsafe { std::ptr::read_volatile(&field[0]) }, buffer.capacity(), "the capacity stays");

        // An address without a stand-in, or a released one, stays as it is
        let mut other = b"https://cdn.discordapp.com/avatars/123/0123456789abcdef0123456789abcdef.png".to_vec();
        let mut field: [usize; 3] = [other.capacity(), other.as_mut_ptr() as usize, other.len()];
        assert!(!unsafe { rewrite_in_place(field.as_mut_ptr() as usize) });
        release("test-rewrite");
        let mut again = built.into_bytes();
        let mut field: [usize; 3] = [again.capacity(), again.as_mut_ptr() as usize, again.len()];
        assert!(!unsafe { rewrite_in_place(field.as_mut_ptr() as usize) });
        assert!(target(again.as_slice()).is_none());
        // After a real hash that happens to hold the mark
        let key = add("test-rewrite", picture).unwrap();
        let built = format!("https://cdn.discordapp.com/guilds/1/users/2/avatars/ecec0123/{key}.png");
        assert_eq!(target(built.as_bytes()).as_deref(), Some(picture));
        release("test-rewrite");
        _ = (&mut other, &mut again);
    }

    #[test]
    fn a_picture_too_long_for_the_buffer_is_left_alone() {
        let picture = format!("https://x.example/{}", "p".repeat(300));
        // A stand-in from a shorter address: the built one can't hold the picture
        let key = add("test-long", "https://x.example/short.png").unwrap();
        PICTURES.write().unwrap().as_mut().unwrap().get_mut(&key).unwrap().url = picture;
        let mut buffer = format!("https://c.example/{key}").into_bytes();
        buffer.shrink_to_fit();
        let mut field: [usize; 3] = [buffer.capacity(), buffer.as_mut_ptr() as usize, buffer.len()];
        assert!(!unsafe { rewrite_in_place(field.as_mut_ptr() as usize) });
        release("test-long");
    }
}
