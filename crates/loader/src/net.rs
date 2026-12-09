//! `ctx.net.fetch` for plugins: HTTPS through WinHTTP, one thread per request.
//! Only `https://`, with a generic user agent and none of Discord's cookies or credentials, so the token never leaves.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde::Deserialize;
use windows_sys::Win32::Networking::WinHttp::{
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
    WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};

/// Largest response body, in bytes
const MOST: usize = 8 << 20;
/// Across all plugins
const IN_FLIGHT: usize = 16;
static FLYING: AtomicUsize = AtomicUsize::new(0);
/// Per plugin, so one can't take every slot
const PLUGIN_IN_FLIGHT: usize = 6;
static PER_PLUGIN: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

/// A slot for one of `plugin`'s requests, given back when dropped
struct Slot(String);

impl Slot {
    fn take(plugin: &str) -> Result<Self, &'static str> {
        if FLYING.fetch_add(1, Ordering::Relaxed) >= IN_FLIGHT {
            FLYING.fetch_sub(1, Ordering::Relaxed);
            return Err("too many requests at once");
        }
        let mut counts = PER_PLUGIN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let count = counts.entry(plugin.to_owned()).or_default();
        if *count >= PLUGIN_IN_FLIGHT {
            FLYING.fetch_sub(1, Ordering::Relaxed);
            return Err("this plugin has too many requests at once");
        }
        *count += 1;
        Ok(Self(plugin.to_owned()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        FLYING.fetch_sub(1, Ordering::Relaxed);
        let mut counts = PER_PLUGIN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(count) = counts.get_mut(&self.0) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                counts.remove(&self.0);
            }
        }
    }
}

#[derive(Deserialize)]
pub struct Request {
    pub url: String,
    #[serde(default = "get")]
    pub method: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: Option<String>,
}

fn get() -> String {
    "GET".into()
}

/// What came back, or why nothing did
pub enum Answer {
    Done { status: u16, body: String },
    Failed(String),
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// `done` runs on the request's thread
pub fn fetch(plugin: &str, request: Request, done: impl FnOnce(Answer) + Send + 'static) {
    if !request.url.to_ascii_lowercase().starts_with("https://") {
        done(Answer::Failed("only https:// addresses are fetched".into()));
        return;
    }
    if !["GET", "POST", "HEAD"].contains(&request.method.to_ascii_uppercase().as_str()) {
        done(Answer::Failed(format!("{} isn't a method plugins may use", request.method)));
        return;
    }
    let slot = match Slot::take(plugin) {
        Ok(slot) => slot,
        Err(problem) => {
            done(Answer::Failed(problem.into()));
            return;
        }
    };
    // A thread that doesn't start drops the closure, and with it the slot
    _ = std::thread::Builder::new().name("endcord-fetch".into()).spawn(move || {
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&request))).unwrap_or_else(|_| Answer::Failed("the request failed".into()));
        drop(slot);
        done(answer);
    });
}

/// `ctx.net.fetchSync`: waits up to `timeout`. After a timeout the request finishes in the background and is dropped.
pub fn fetch_now(plugin: &str, request: Request, timeout: Duration) -> Answer {
    let (sender, receiver) = std::sync::mpsc::channel();
    fetch(plugin, request, move |answer| _ = sender.send(answer));
    receiver.recv_timeout(timeout).unwrap_or_else(|_| Answer::Failed("timed out".into()))
}

/// A WinHTTP handle this module opened and alone closes
struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the handle is ours and closed only here, after the handles opened from it, which drop first.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn run(request: &Request) -> Answer {
    match run_bytes(request) {
        Ok((status, bytes)) => Answer::Done { status, body: String::from_utf8_lossy(&bytes).into_owned() },
        Err(error) => Answer::Failed(error),
    }
}

/// Blocking https GET, for sounds
pub fn get_bytes(url: &str) -> Result<(u16, Vec<u8>), String> {
    if !url.to_ascii_lowercase().starts_with("https://") {
        return Err("only https:// addresses are fetched".into());
    }
    run_bytes(&Request { url: url.to_owned(), method: "GET".into(), headers: Vec::new(), body: None })
}

fn run_bytes(request: &Request) -> Result<(u16, Vec<u8>), String> {
    let url = wide(&request.url);
    let mut host = vec![0u16; 256];
    let mut path = vec![0u16; 4096];
    let mut extra = vec![0u16; 8192];
    let mut parts = URL_COMPONENTS {
        dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
        lpszHostName: host.as_mut_ptr(),
        dwHostNameLength: host.len() as u32,
        lpszUrlPath: path.as_mut_ptr(),
        dwUrlPathLength: path.len() as u32,
        lpszExtraInfo: extra.as_mut_ptr(),
        dwExtraInfoLength: extra.len() as u32,
        ..Default::default()
    };
    // SAFETY: `url` ends in a zero (length 0 says so), and each buffer in `parts` comes with its length in u16s. On success
    // the lengths written back are less than those.
    if unsafe { WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) } == 0 {
        return Err("not an address".into());
    }
    host.truncate(parts.dwHostNameLength as usize);
    host.push(0);
    let mut target: Vec<u16> = path[..parts.dwUrlPathLength as usize].to_vec();
    target.extend_from_slice(&extra[..parts.dwExtraInfoLength as usize]);
    target.push(0);

    let agent = wide("EndcordPhoenix");
    // SAFETY: `agent` ends in a zero and the proxy strings are optional and null.
    let session = Handle(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0) });
    if session.0.is_null() {
        return Err("WinHTTP didn't open".into());
    }
    let timeout = Duration::from_secs(15).as_millis() as i32;
    // SAFETY: `session` was checked open above.
    unsafe { WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout) };
    // SAFETY: as above, and `host` ends in a zero.
    let connection = Handle(unsafe { WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0) });
    if connection.0.is_null() {
        return Err("couldn't connect".into());
    }
    let method = wide(&request.method.to_ascii_uppercase());
    // SAFETY: `connection` was checked open, `method` and `target` end in a zero, and the rest are optional and null.
    let handle = Handle(unsafe {
        WinHttpOpenRequest(connection.0, method.as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)
    });
    if handle.0.is_null() {
        return Err("couldn't open the request".into());
    }
    let mut headers = String::new();
    for (name, value) in &request.headers {
        // No credentials or cookies from plugins, and no header injection
        let lower = name.to_ascii_lowercase();
        if lower == "authorization" || lower == "cookie" || name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']) {
            continue;
        }
        headers.push_str(&format!("{name}: {value}\r\n"));
    }
    let headers = wide(&headers);
    let body = request.body.as_deref().unwrap_or_default().as_bytes();
    // SAFETY: `handle` was checked open. The headers end in a zero, which u32::MAX (-1) tells WinHTTP, and the body is
    // passed with its own length. Both outlive this blocking call.
    let sent = unsafe {
        WinHttpSendRequest(
            handle.0,
            headers.as_ptr(),
            u32::MAX,
            if body.is_empty() { std::ptr::null() } else { body.as_ptr().cast() },
            body.len() as u32,
            body.len() as u32,
            0,
        )
    };
    // SAFETY: the reserved argument must be null.
    if sent == 0 || unsafe { WinHttpReceiveResponse(handle.0, std::ptr::null_mut()) } == 0 {
        return Err("no answer".into());
    }
    let mut status: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: WINHTTP_QUERY_FLAG_NUMBER writes one u32, into `status`, whose size `size` gives.
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&mut status as *mut u32).cast(),
            &mut size,
            std::ptr::null_mut(),
        )
    };
    let mut bytes = Vec::new();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let mut read: u32 = 0;
        // SAFETY: `chunk` is passed with its length, and `read` comes back no larger.
        if unsafe { WinHttpReadData(handle.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) } == 0 {
            return Err("the answer broke off".into());
        }
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read as usize]);
        if bytes.len() > MOST {
            return Err("the answer is too big".into());
        }
    }
    Ok((status as u16, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_plugin_cannot_take_every_request_slot() {
        let held: Vec<Slot> = (0..PLUGIN_IN_FLIGHT).map(|_| Slot::take("greedy").unwrap()).collect();
        assert!(Slot::take("greedy").is_err());
        assert!(Slot::take("other").is_ok(), "others still get theirs");
        drop(held);
        assert!(Slot::take("greedy").is_ok(), "given back once done");
    }

    #[test]
    fn only_https_is_fetched() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let request = Request { url: "http://example.invalid/".into(), method: "GET".into(), headers: Vec::new(), body: None };
        fetch("test", request, move |answer| _ = sender.send(matches!(answer, Answer::Failed(_))));
        assert!(receiver.recv().unwrap());
        let (sender, receiver) = std::sync::mpsc::channel();
        let request = Request { url: "https://example.invalid/".into(), method: "DELETE".into(), headers: Vec::new(), body: None };
        fetch("test", request, move |answer| _ = sender.send(matches!(answer, Answer::Failed(_))));
        assert!(receiver.recv().unwrap(), "only GET, POST and HEAD");
    }

    #[test]
    #[ignore = "uses the network"]
    fn fetches_over_https() {
        let (sender, receiver) = std::sync::mpsc::channel();
        let request = Request {
            url: "https://raw.githubusercontent.com/adryd325/oneko.js/c4ee66353b11a44e4a5b7e914a81f8d33111555e/oneko.js?x=1".into(),
            method: "GET".into(),
            headers: vec![("Accept".into(), "text/plain".into()), ("Authorization".into(), "never sent".into())],
            body: None,
        };
        fetch("test", request, move |answer| {
            _ = sender.send(match answer {
                Answer::Done { status, body } => (status, body.len(), body.contains("oneko")),
                Answer::Failed(error) => panic!("{error}"),
            })
        });
        let (status, length, oneko) = receiver.recv_timeout(Duration::from_secs(30)).unwrap();
        println!("{status} {length}");
        assert!(status == 200 && length > 1000 && oneko);
    }

    #[test]
    #[ignore = "uses the network"]
    fn fetches_right_away_or_times_out() {
        let url = "https://raw.githubusercontent.com/adryd325/oneko.js/c4ee66353b11a44e4a5b7e914a81f8d33111555e/oneko.js";
        let request = || Request { url: url.into(), method: "GET".into(), headers: Vec::new(), body: None };
        match fetch_now("test", request(), Duration::from_secs(10)) {
            Answer::Done { status, body } => assert!(status == 200 && body.contains("oneko")),
            Answer::Failed(error) => panic!("{error}"),
        }
        assert!(matches!(fetch_now("test", request(), Duration::from_millis(1)), Answer::Failed(error) if error == "timed out"));
        assert!(matches!(fetch_now("test", Request { url: "http://example.com".into(), ..request() }, Duration::from_secs(1)), Answer::Failed(_)));
    }
}
