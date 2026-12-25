//! Delivers Message Logger updates to the client's receive side. These frames never go to Discord.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::task::Waker;
use std::time::{Duration, Instant};

use endcord_hook::Hook;
use endcord_sigscan::Image;
use serde::Deserialize;

use crate::gateway;
use crate::guard::{self, Feature};

const LOCAL_EVENT: &str = "ENDCORD_MESSAGE_HISTORY";
const STREAM_IDLE: Duration = Duration::from_secs(90);
const EXPIRES: Duration = Duration::from_secs(5);
const MAX_PENDING: usize = 16;
const MAX_PAYLOAD: usize = 32 * 1024;

#[repr(C)]
struct TextFrame {
    tag: u64,
    capacity: usize,
    bytes: *mut u8,
    length: usize,
}

type Alloc = unsafe extern "C" fn(usize, usize) -> *mut u8;
type Poll = unsafe extern "C-unwind" fn(*mut TextFrame, usize, *const *const Waker) -> usize;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static NEXT_ID: AtomicU64 = AtomicU64::new(0);
static ALLOC: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static RECEIVE: Mutex<Receive> = Mutex::new(Receive { streams: Vec::new(), pending: VecDeque::new(), injected: VecDeque::new() });

#[derive(Clone, Copy, PartialEq, Eq)]
struct StreamId {
    kind: usize,
    address: usize,
}

struct Stream {
    id: StreamId,
    polled: Instant,
    waker: Waker,
}

struct Packet {
    ticket: u64,
    stream: StreamId,
    until: Instant,
    marker: Vec<u8>,
    event: Vec<u8>,
}

struct Receive {
    streams: Vec<Stream>,
    pending: VecDeque<Packet>,
    injected: VecDeque<Packet>,
}

impl Receive {
    fn take_marker(&mut self, bytes: &[u8], now: Instant) -> Option<(Vec<u8>, u64)> {
        self.prune(now);
        let [stream] = self.streams.as_slice() else { return None };
        let at = self.injected.iter().position(|packet| packet.stream == stream.id && packet.marker == bytes)?;
        self.injected.remove(at).map(|packet| (packet.event, packet.ticket))
    }

    fn prune(&mut self, now: Instant) {
        self.streams.retain(|stream| now.duration_since(stream.polled) < STREAM_IDLE);
        let valid = |packet: &Packet| now < packet.until && self.streams.iter().any(|stream| stream.id == packet.stream);
        self.pending.retain(valid);
        self.injected.retain(valid);
    }
}

#[derive(Deserialize)]
struct Message<'a> {
    id: &'a str,
    channel_id: &'a str,
}

pub(crate) fn queue(delete: bool, json: &str) -> Option<u64> {
    if !ACTIVE.load(Ordering::Acquire) || json.len() > MAX_PAYLOAD {
        return None;
    }
    let Ok(Message { id, channel_id }) = serde_json::from_str(json) else { return None };
    if ![id, channel_id].iter().all(|id| id.parse::<u64>().is_ok_and(|id| id != 0)) {
        return None;
    }
    let (waker, ticket) = {
        let Ok(mut receive) = RECEIVE.lock() else { return None };
        let now = Instant::now();
        receive.prune(now);
        // The menu does not carry an account ID. A second live connection
        // makes the destination ambiguous, so leave the record alone.
        let [stream] = receive.streams.as_slice() else { return None };
        let id = stream.id;
        let waker = stream.waker.clone();
        if receive.pending.len() + receive.injected.len() >= MAX_PENDING {
            return None;
        }
        let ticket = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let marker = gateway::build(LOCAL_EVENT, None, 0, &format!(r#"{{"ticket":{ticket}}}"#));
        let event = gateway::build(if delete { "MESSAGE_DELETE" } else { "MESSAGE_UPDATE" }, None, 0, json);
        receive.pending.push_back(Packet { ticket, stream: id, until: now + EXPIRES, marker, event });
        (waker, ticket)
    };
    waker.wake();
    Some(ticket)
}

/// Swaps an internally queued marker for its actual update, bypassing plugin interceptors.
/// Ordinary messages and unrecognized markers keep their usual path.
pub(crate) fn take(bytes: &[u8]) -> Option<(Vec<u8>, u64)> {
    if gateway::peek(bytes) != gateway::Peek::Event(LOCAL_EVENT) {
        return None;
    }
    RECEIVE.lock().ok()?.take_marker(bytes, Instant::now())
}

/// # Safety
/// The caller verified these two receive functions and the allocator in the mapped image. Discord has not started yet.
pub(crate) unsafe fn install(image: &Image<'_>, base: usize, alloc: usize, polls: [(u32, u32); 2], hooks: &mut Vec<Hook>) -> Result<(), String> {
    ALLOC.store(base + alloc, Ordering::Relaxed);
    let detours = [poll::<0> as Poll, poll::<1> as Poll];
    for (index, ((begin, end), detour)) in polls.into_iter().zip(detours).enumerate() {
        // SAFETY: the caller measured the whole function and its polling ABI.
        let code = unsafe { crate::live_code(image, Some(base), begin, end) }.ok_or("the gateway receiver is not mapped")?;
        // SAFETY: the target has Poll's signature and this is still single-threaded init.
        let hook = unsafe { Hook::install(code, detour as usize) }.map_err(|error| error.to_string())?;
        ORIGINAL[index].store(hook.original(), Ordering::Relaxed);
        guard::trampoline(hook.original(), Feature::MessageHistory);
        hooks.push(hook);
    }
    Ok(())
}

pub(crate) fn enable() {
    ACTIVE.store(true, Ordering::Release);
}

unsafe extern "C-unwind" fn poll<const KIND: usize>(out: *mut TextFrame, stream: usize, context: *const *const Waker) -> usize {
    let _scope = guard::enter(Feature::MessageHistory);
    // SAFETY: the trampoline was stored by init with this exact signature.
    let original: Poll = unsafe { std::mem::transmute(ORIGINAL[KIND].load(Ordering::Relaxed)) };
    if ACTIVE.load(Ordering::Acquire) && !out.is_null() && !context.is_null() {
        // SAFETY: the poll's live Context has a reference to its Waker at the start on these builds.
        if let Some(waker) = unsafe { (*context).as_ref() }
            // SAFETY: out is the writable result slot of the current Poll<Option<WsMessage>>.
            && unsafe { receive(out, StreamId { kind: KIND, address: stream }, waker) }
        {
            return out as usize;
        }
    }
    // SAFETY: the original receives its own arguments.
    guard::discord(|| unsafe { original(out, stream, context) })
}

unsafe fn receive(out: *mut TextFrame, id: StreamId, waker: &Waker) -> bool {
    let mut receive = match RECEIVE.lock() {
        Ok(receive) => receive,
        Err(_) => return false,
    };
    let now = Instant::now();
    receive.prune(now);
    if let Some(stream) = receive.streams.iter_mut().find(|stream| stream.id == id) {
        stream.polled = now;
        stream.waker.clone_from(waker);
    } else {
        receive.streams.push(Stream { id, polled: now, waker: waker.clone() });
    }
    if receive.streams.len() != 1 {
        receive.pending.clear();
        receive.injected.clear();
        return false;
    }
    let Some(at) = receive.pending.iter().position(|packet| packet.stream == id) else { return false };
    let Some(packet) = receive.pending.remove(at) else { return false };
    let length = packet.marker.len();
    // SAFETY: init resolved Discord's allocator. The receiver frees this string on that heap.
    let bytes = unsafe {
        let alloc: Alloc = std::mem::transmute(ALLOC.load(Ordering::Relaxed));
        alloc(length, 1)
    };
    if bytes.is_null() {
        return false;
    }
    // SAFETY: bytes was allocated for length bytes. Tag 2 is Ready(Some(Text)) on the measured streams.
    unsafe {
        std::ptr::copy_nonoverlapping(packet.marker.as_ptr(), bytes, length);
        out.write(TextFrame { tag: 2, capacity: length, bytes, length });
    }
    receive.injected.push_back(packet);
    if receive.pending.iter().any(|packet| packet.stream == id) {
        drop(receive);
        waker.wake_by_ref();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver(now: Instant) -> Receive {
        let id = StreamId { kind: 0, address: 1 };
        let stream = Stream { id, polled: now, waker: Waker::noop().clone() };
        let packet = Packet { ticket: 8, stream: id, until: now + EXPIRES, marker: vec![1], event: vec![2] };
        Receive { streams: vec![stream], pending: VecDeque::new(), injected: VecDeque::from([packet]) }
    }

    #[test]
    fn a_marker_is_consumed_once_only_on_its_live_stream() {
        let now = Instant::now();
        let mut valid = receiver(now);
        assert!(valid.take_marker(&[9], now).is_none());
        assert_eq!(valid.take_marker(&[1], now), Some((vec![2], 8)));
        assert!(valid.take_marker(&[1], now).is_none());
        assert!(receiver(now).take_marker(&[1], now + EXPIRES).is_none());
        let mut ambiguous = receiver(now);
        ambiguous.streams.push(Stream { id: StreamId { kind: 1, address: 2 }, polled: now, waker: Waker::noop().clone() });
        assert!(ambiguous.take_marker(&[1], now).is_none());
        let mut replaced = receiver(now);
        replaced.streams[0].id.address = 3;
        assert!(replaced.take_marker(&[1], now).is_none());
    }
}
