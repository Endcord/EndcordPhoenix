//! Gateway frames after decompression, `{"t":"MESSAGE_CREATE","s":42,"op":0,"d":{...}}`. Phoenix passes each one to
//! `gateway.frame`, whose third argument is `(ptr, len)` or `(0, &Vec<u8>)`. A rewritten frame goes in as our own
//! borrowed bytes, so Discord's buffers and allocator are never touched.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};

use endcord_common::Counters;
use endcord_runtime::Outcome;
use serde::Deserialize;
use serde_json::value::RawValue;

/// Dropped events are renamed to this. Clients skip unknown event names, and the kept sequence number keeps resume working.
pub const DROPPED: &str = "ENDCORD_DROPPED";

/// What the frame hook needs from the plugin engine
pub trait Plugins {
    fn wants(&self, event: &str) -> bool;
    fn gateway(&self, event: &str, payload: &str) -> Outcome;
}

#[derive(Default)]
pub struct Stats {
    frames: AtomicU64,
    events: AtomicU64,
    replaced: AtomicU64,
    dropped: AtomicU64,
}

impl Stats {
    pub fn snapshot(&self) -> Counters {
        Counters {
            frames: self.frames.load(Ordering::Relaxed),
            events: self.events.load(Ordering::Relaxed),
            replaced: self.replaced.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
        }
    }
}

#[derive(Deserialize)]
struct Frame<'a> {
    op: u64,
    #[serde(default)]
    s: Option<u64>,
    #[serde(default, borrow)]
    t: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    d: Option<&'a RawValue>,
}

#[derive(Deserialize)]
struct ReadyFrame<'a> {
    #[serde(borrow)]
    d: ReadyData<'a>,
}

#[derive(Deserialize)]
struct ReadyData<'a> {
    #[serde(borrow)]
    user: &'a RawValue,
}

/// A frame's event name from its first bytes, if it starts the way Discord writes them
#[derive(Debug, PartialEq, Eq)]
pub enum Peek<'a> {
    Event(&'a str),
    /// `"t":null`: a hello, heartbeat ack or other non-dispatch frame
    NotDispatch,
    /// Some other layout, needs a full parse
    Unknown,
}

pub fn peek(bytes: &[u8]) -> Peek<'_> {
    let Some(rest) = bytes.strip_prefix(br#"{"t":"#) else { return Peek::Unknown };
    if rest.starts_with(b"null") {
        return Peek::NotDispatch;
    }
    let Some(name) = rest.strip_prefix(b"\"") else { return Peek::Unknown };
    let length = name.iter().take(64).take_while(|&&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_').count();
    match (name.get(length), std::str::from_utf8(&name[..length])) {
        (Some(b'"'), Ok(event)) if length > 0 => Peek::Event(event),
        _ => Peek::Unknown,
    }
}

pub fn build(event: &str, sequence: Option<u64>, op: u64, payload: &str) -> Vec<u8> {
    let event = serde_json::to_string(event).expect("a string serializes");
    let sequence = sequence.map_or_else(|| "null".to_owned(), |s| s.to_string());
    format!(r#"{{"t":{event},"s":{sequence},"op":{op},"d":{payload}}}"#).into_bytes()
}

/// The whole READY payload, for plugins started later
pub fn ready_payload(bytes: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Whole<'a> {
        #[serde(borrow)]
        d: &'a RawValue,
    }
    serde_json::from_slice::<Whole<'_>>(bytes).ok().and_then(|frame| endcord_runtime::clean_plugin_ready(frame.d.get()))
}

/// The signed-in user's JSON, if this frame is READY. Scans the whole payload, which is fine once per session.
pub fn ready_user(bytes: &[u8]) -> Option<String> {
    serde_json::from_slice::<ReadyFrame<'_>>(bytes).ok().and_then(|frame| endcord_runtime::plugin_public_user(frame.d.user.get()))
}

/// The replacement frame, or None to pass the original
pub fn rewrite(bytes: &[u8], plugins: &impl Plugins, stats: &Stats) -> Option<Vec<u8>> {
    stats.frames.fetch_add(1, Ordering::Relaxed);
    let event: Cow<'_, str> = match peek(bytes) {
        Peek::NotDispatch => return None,
        Peek::Event(event) => {
            if !plugins.wants(event) {
                return None;
            }
            event.into()
        }
        Peek::Unknown => {
            let frame: Frame<'_> = serde_json::from_slice(bytes).ok()?;
            let event = frame.t?;
            if !plugins.wants(&event) {
                return None;
            }
            event
        }
    };
    let frame: Frame<'_> = serde_json::from_slice(bytes).ok()?;
    let payload = frame.d?;
    stats.events.fetch_add(1, Ordering::Relaxed);
    match plugins.gateway(&event, payload.get()) {
        Outcome::Pass => None,
        Outcome::Replace(json) => {
            stats.replaced.fetch_add(1, Ordering::Relaxed);
            Some(build(&event, frame.s, frame.op, &json))
        }
        Outcome::Retype { event, payload } => {
            stats.replaced.fetch_add(1, Ordering::Relaxed);
            Some(build(&event, frame.s, frame.op, &payload))
        }
        Outcome::Drop => {
            stats.dropped.fetch_add(1, Ordering::Relaxed);
            Some(build(DROPPED, frame.s, frame.op, "{}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    struct Fake {
        wanted: &'static [&'static str],
        answer: Outcome,
        seen: RefCell<Vec<(String, String)>>,
    }

    impl Plugins for Fake {
        fn wants(&self, event: &str) -> bool {
            self.wanted.contains(&event)
        }
        fn gateway(&self, event: &str, payload: &str) -> Outcome {
            self.seen.borrow_mut().push((event.into(), payload.into()));
            self.answer.clone()
        }
    }

    fn fake(wanted: &'static [&'static str], answer: Outcome) -> Fake {
        Fake { wanted, answer, seen: RefCell::default() }
    }

    const CREATE: &[u8] = br#"{"t":"MESSAGE_CREATE","s":7,"op":0,"d":{"id":"1","content":"hi"}}"#;

    #[test]
    fn peeks_the_event_name() {
        assert_eq!(peek(CREATE), Peek::Event("MESSAGE_CREATE"));
        assert_eq!(peek(br#"{"t":null,"s":null,"op":11,"d":null}"#), Peek::NotDispatch);
        assert_eq!(peek(br#"{"op":0,"t":"X"}"#), Peek::Unknown);
        assert_eq!(peek(br#"{"t":"lower"}"#), Peek::Unknown);
        assert_eq!(peek(br#"{"t":"UNTERMINATED"#), Peek::Unknown);
    }

    #[test]
    fn unwanted_events_pass_without_the_engine() {
        let plugins = fake(&["TYPING_START"], Outcome::Drop);
        let stats = Stats::default();
        assert_eq!(rewrite(CREATE, &plugins, &stats), None);
        assert!(plugins.seen.borrow().is_empty());
        assert_eq!(stats.snapshot().frames, 1);
        assert_eq!(stats.snapshot().events, 0);
    }

    #[test]
    fn replaced_payloads_keep_the_sequence() {
        let plugins = fake(&["MESSAGE_CREATE"], Outcome::Replace(r#"{"id":"1","content":"changed"}"#.into()));
        let out = rewrite(CREATE, &plugins, &Stats::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), r#"{"t":"MESSAGE_CREATE","s":7,"op":0,"d":{"id":"1","content":"changed"}}"#);
        assert_eq!(plugins.seen.borrow()[0], ("MESSAGE_CREATE".into(), r#"{"id":"1","content":"hi"}"#.into()));
    }

    #[test]
    fn dropped_and_retyped_events() {
        let stats = Stats::default();
        let out = rewrite(CREATE, &fake(&["MESSAGE_CREATE"], Outcome::Drop), &stats).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), r#"{"t":"ENDCORD_DROPPED","s":7,"op":0,"d":{}}"#);
        let retype = Outcome::Retype { event: "MESSAGE_UPDATE".into(), payload: r#"{"id":"1"}"#.into() };
        let out = rewrite(CREATE, &fake(&["MESSAGE_CREATE"], retype), &stats).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), r#"{"t":"MESSAGE_UPDATE","s":7,"op":0,"d":{"id":"1"}}"#);
        assert_eq!(stats.snapshot(), Counters { frames: 2, events: 2, replaced: 1, dropped: 1 });
    }

    #[test]
    fn frames_laid_out_differently_still_work() {
        let frame = br#"{"op":0,"d":{"channel_id":"5"},"s":null,"t":"TYPING_START"}"#;
        let out = rewrite(frame, &fake(&["TYPING_START"], Outcome::Drop), &Stats::default()).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), r#"{"t":"ENDCORD_DROPPED","s":null,"op":0,"d":{}}"#);
        assert_eq!(rewrite(b"not json", &fake(&["X"], Outcome::Drop), &Stats::default()), None);
    }

    #[test]
    fn ready_gives_the_user() {
        let ready = br#"{"t":"READY","s":1,"op":0,"d":{"v":10,"user":{"id":"42","username":"rootpoi"},"guilds":[{"id":"1"}]}}"#;
        assert_eq!(ready_user(ready).as_deref(), Some(r#"{"id":"42","username":"rootpoi"}"#));
        assert_eq!(ready_user(CREATE), None);
        let private =
            br#"{"t":"READY","d":{"user":{"id":"1","email":"private","token":"private"},"session_id":"secret","private_new_field":"secret","guilds":[]}}"#;
        assert_eq!(ready_user(private).as_deref(), Some(r#"{"id":"1"}"#));
        let cached: serde_json::Value = serde_json::from_str(&ready_payload(private).unwrap()).unwrap();
        assert!(cached.get("session_id").is_none() && cached.get("private_new_field").is_none() && cached["user"].get("email").is_none());
    }
}
