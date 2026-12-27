use std::collections::{HashMap, HashSet};
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use serde::Deserialize;

pub(super) const MAX_PETS: usize = 16;
const MAX_REGISTRATIONS_PER_SECOND: u8 = 32;
const MAX_SPEC_BYTES: usize = 16 * 1024;
pub(super) const FRAME_NAMES: [&str; 5] = ["run1", "run2", "sit", "sleep1", "sleep2"];

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum Spec {
    #[serde(rename_all = "camelCase")]
    Pixel {
        id: String,
        palette: HashMap<String, String>,
        frames: HashMap<String, Vec<String>>,
        follows: Vec<String>,
        speed: f64,
        sleep_after: u32,
    },
    Oneko {},
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(super) fn color(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some([(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]),
        8 => Some([(value >> 24) as u8, (value >> 16) as u8, (value >> 8) as u8, value as u8]),
        _ => None,
    }
}

pub(super) fn parse(text: &str) -> Option<Spec> {
    if text.len() > MAX_SPEC_BYTES {
        return None;
    }
    let spec: Spec = serde_json::from_str(text).ok()?;
    if let Spec::Pixel { id, palette, frames, follows, speed, sleep_after } = &spec {
        if !valid_id(id)
            || palette.len() > 64
            || palette.iter().any(|(key, value)| key.chars().count() != 1 || key.chars().any(char::is_control) || color(value).is_none())
            || frames.len() != FRAME_NAMES.len()
            || FRAME_NAMES.iter().any(|name| frames.get(*name).is_none_or(|rows| rows.len() > 16 || rows.iter().any(|row| row.chars().count() > 16)))
            || follows.len() > 8
            || follows.iter().any(|id| !valid_id(id))
            || !speed.is_finite()
            || *sleep_after > 864_000
        {
            return None;
        }
    }
    Some(spec)
}

pub(super) struct Pending {
    pub(super) number: u32,
    pub(super) spec: Spec,
}

pub(super) struct Slots {
    active: HashSet<u32>,
    next: u32,
    window: Instant,
    registrations: u8,
}

impl Default for Slots {
    fn default() -> Self {
        Self { active: HashSet::new(), next: 0, window: Instant::now(), registrations: 0 }
    }
}

impl Slots {
    /// A failed enqueue immediately returns its slot. Removal only updates the active set, so a full queue cannot prevent cleanup.
    pub(super) fn enqueue(&mut self, sender: &SyncSender<Pending>, spec: Spec, now: Instant) -> Option<u32> {
        if now.duration_since(self.window) >= Duration::from_secs(1) {
            self.window = now;
            self.registrations = 0;
        }
        if self.active.len() >= MAX_PETS || self.registrations >= MAX_REGISTRATIONS_PER_SECOND {
            return None;
        }
        self.registrations += 1;
        self.next = self.next.checked_add(1)?;
        let number = self.next;
        self.active.insert(number);
        if sender.try_send(Pending { number, spec }).is_err() {
            self.release(number);
            return None;
        }
        Some(number)
    }

    pub(super) fn contains(&self, number: u32) -> bool {
        self.active.contains(&number)
    }

    pub(super) fn release(&mut self, number: u32) {
        self.active.remove(&number);
    }
}
