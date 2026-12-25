//! `ctx.net.fetch` for plugins: HTTPS on one thread per request, through WinHTTP on Windows and curl elsewhere.
//! Only `https://`, with a generic user agent and none of Discord's cookies or credentials, so the token never leaves.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde::Deserialize;

#[cfg(not(windows))]
use self::curl::run_bytes;
#[cfg(windows)]
use self::winhttp::run_bytes;

/// Largest response body, in bytes
const MOST: usize = 8 << 20;
/// Across all plugins
const IN_FLIGHT: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(15);
static FLYING: AtomicUsize = AtomicUsize::new(0);
static OFFLINE: AtomicBool = AtomicBool::new(false);

pub fn set_offline(on: bool) {
    OFFLINE.store(on, Ordering::Relaxed);
}

pub fn is_offline() -> bool {
    OFFLINE.load(Ordering::Relaxed)
}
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

/// `done` runs on the request's thread
pub fn fetch(plugin: &str, request: Request, done: impl FnOnce(Answer) + Send + 'static) {
    if is_offline() {
        done(Answer::Failed("offline mode is on".into()));
        return;
    }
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

fn run(request: &Request) -> Answer {
    match run_bytes(request, None) {
        Ok((status, bytes)) => Answer::Done { status, body: String::from_utf8_lossy(&bytes).into_owned() },
        Err(error) => Answer::Failed(error),
    }
}

/// A request sent as the signed-in user. `token` never comes from plugin JavaScript and never leaves this module.
pub fn api(token: &str, method: &str, url: &str, body: Option<&str>) -> Result<(u16, Vec<u8>), String> {
    if is_offline() {
        return Err("offline mode is on".into());
    }
    if !url.starts_with("https://discord.com/api/v10/") || !token_ok(token) {
        return Err("discord.request: invalid API target".into());
    }
    let mut headers = vec![("Accept".into(), "application/json".into())];
    if body.is_some() {
        headers.push(("Content-Type".into(), "application/json".into()));
    }
    let request = Request { url: url.to_owned(), method: method.to_owned(), headers, body: body.map(str::to_owned) };
    run_bytes(&request, Some(token))
}

/// Whether a session token is safe to put in a header. Tokens are base64url-ish, never whitespace or control bytes.
pub fn token_ok(token: &str) -> bool {
    !token.is_empty() && token.len() <= 256 && token.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+' | b'/' | b'='))
}

/// Blocking https GET, for sounds
pub fn get_bytes(url: &str) -> Result<(u16, Vec<u8>), String> {
    if is_offline() {
        return Err("offline mode is on".into());
    }
    if !url.to_ascii_lowercase().starts_with("https://") {
        return Err("only https:// addresses are fetched".into());
    }
    run_bytes(&Request { url: url.to_owned(), method: "GET".into(), headers: Vec::new(), body: None }, None)
}

/// No credentials or cookies from plugins, and no header injection
fn sendable(name: &str, value: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !(lower == "authorization" || lower == "cookie" || name.contains(['\r', '\n', ':']) || value.contains(['\r', '\n']))
}

#[cfg(windows)]
mod winhttp {
    use windows_sys::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
        WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetTimeouts,
    };

    use super::{MOST, Request, TIMEOUT, sendable};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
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

    pub fn run_bytes(request: &Request, authorization: Option<&str>) -> Result<(u16, Vec<u8>), String> {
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
        // SAFETY: `url` ends in a zero (length 0 says so), and each buffer in `parts` comes with its length in u16s. On
        // success the lengths written back are less than those.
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
        let timeout = TIMEOUT.as_millis() as i32;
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
            if sendable(name, value) {
                headers.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        if let Some(token) = authorization {
            headers.push_str(&format!("Authorization: {token}\r\n"));
        }
        let headers = wide(&headers);
        let body = request.body.as_deref().unwrap_or_default().as_bytes();
        // SAFETY: `handle` was checked open. The headers end in a zero, which u32::MAX (-1) tells WinHTTP, and the body
        // is passed with its own length. Both outlive this blocking call.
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
}

#[cfg(not(windows))]
mod curl {
    use std::fs::OpenOptions;
    use std::io::{Read, Write};
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::{MOST, Request, TIMEOUT, sendable};

    /// curl's exit code when the answer passes `--max-filesize`
    const TOO_BIG: i32 = 63;
    static NEXT_CONFIG: AtomicU64 = AtomicU64::new(1);

    /// A curl config file removed when it drops
    struct ConfigFile(std::path::PathBuf);

    impl ConfigFile {
        fn with_header(token: &str) -> Result<Self, String> {
            let folder = std::env::temp_dir();
            for _ in 0..10 {
                let number = NEXT_CONFIG.fetch_add(1, Ordering::Relaxed);
                let path = folder.join(format!("endcord-api-{}-{number}.cfg", std::process::id()));
                match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                    Ok(mut file) => {
                        // Token characters were checked before the call, so no quotes or newlines reach the config
                        let config = format!("header = \"Authorization: {token}\"\n");
                        if let Err(error) = file.write_all(config.as_bytes()) {
                            drop(file);
                            let _ = std::fs::remove_file(&path);
                            return Err(format!("couldn't write the request config: {error}"));
                        }
                        return Ok(Self(path));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(format!("couldn't make the request config: {error}")),
                }
            }
            Err("couldn't make the request config".into())
        }
    }

    impl Drop for ConfigFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    pub fn run_bytes(request: &Request, authorization: Option<&str>) -> Result<(u16, Vec<u8>), String> {
        let method = request.method.to_ascii_uppercase();
        let body = request.body.clone().unwrap_or_default().into_bytes();
        let mut command = Command::new("curl");
        if let Some(environment) = crate::unix::environment() {
            command.env_clear().envs(environment.iter().map(|(name, value)| (name, value)));
        }
        // --disable must come first: it keeps ~/.curlrc from adding cookies, credentials or plain http
        // --globoff: `[1-9]` and `{a,b}` in a link would otherwise make one request into many, past the request limits
        command.args([
            "--disable",
            "--globoff",
            "--silent",
            "--show-error",
            "--location",
            "--max-redirs",
            "10",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
        ]);
        command.args(["--user-agent", "EndcordPhoenix", "--max-time"]).arg(TIMEOUT.as_secs().to_string()).arg("--max-filesize").arg(MOST.to_string());
        for (name, value) in &request.headers {
            // curl reads a header that starts with @ from a file
            if sendable(name, value) && !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-') {
                command.arg("--header").arg(format!("{name}: {value}"));
            }
        }
        let _config = match authorization {
            Some(token) => {
                if !super::token_ok(token) {
                    return Err("discord.request: invalid token".into());
                }
                let config = ConfigFile::with_header(token)?;
                command.arg("--config").arg(&config.0);
                Some(config)
            }
            None => None,
        };
        let upload = method != "HEAD" && !body.is_empty();
        if method == "HEAD" {
            command.args(["--head", "--output", "/dev/null"]);
        } else {
            command.arg("--request").arg(&method);
        }
        if upload {
            command.args(["--data-binary", "@-"]);
        }
        command.args(["--write-out", "\n%{http_code}", "--url"]).arg(&request.url);
        command.stdin(if upload { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| format!("couldn't run curl: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            // On its own thread, so a server answering before the upload ends can't stall both pipes
            std::thread::spawn(move || _ = stdin.write_all(&body));
        }
        let errors = child.stderr.take().map(|mut stderr| {
            std::thread::spawn(move || {
                let mut text = Vec::new();
                _ = (&mut stderr).take(4096).read_to_end(&mut text);
                text
            })
        });
        // Read as it comes, so an answer without a length that runs on is cut off at the cap instead of kept whole.
        // Older curl doesn't apply --max-filesize to those.
        let mut bytes = Vec::new();
        if let Some(mut stdout) = child.stdout.take() {
            let mut chunk = [0u8; 64 << 10];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => bytes.extend_from_slice(&chunk[..read]),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    // curl would block on a pipe nobody reads, past its own time limit, so it's stopped
                    Err(error) => {
                        _ = child.kill();
                        _ = child.wait();
                        return Err(format!("curl: {error}"));
                    }
                }
                if bytes.len() > MOST + 16 {
                    _ = child.kill();
                    _ = child.wait();
                    return Err("the answer is too big".into());
                }
            }
        }
        let status = child.wait().map_err(|error| format!("curl: {error}"))?;
        let stderr = errors.and_then(|thread| thread.join().ok()).unwrap_or_default();
        if status.code() == Some(TOO_BIG) {
            return Err("the answer is too big".into());
        }
        if !status.success() {
            let error = String::from_utf8_lossy(&stderr).trim().to_owned();
            return Err(if error.is_empty() { format!("curl ended with {status}") } else { error });
        }
        let split = bytes.iter().rposition(|&byte| byte == b'\n').ok_or("curl gave no status")?;
        let code = std::str::from_utf8(&bytes[split + 1..]).ok().and_then(|code| code.trim().parse().ok()).ok_or("curl gave no status")?;
        bytes.truncate(split);
        if bytes.len() > MOST {
            return Err("the answer is too big".into());
        }
        Ok((code, bytes))
    }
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
    fn session_tokens_must_be_header_safe() {
        assert!(token_ok("MTM5MDYw.G69Pwa.abc-def_123"));
        assert!(!token_ok(""));
        assert!(!token_ok("token\r\nX: y"));
        assert!(!token_ok("has space"));
    }

    #[test]
    fn credentials_and_injected_lines_stay_home() {
        assert!(sendable("Accept", "text/plain"));
        assert!(!sendable("authorization", "x"));
        assert!(!sendable("Cookie", "x"));
        assert!(!sendable("X-A", "one\r\nCookie: two"));
        assert!(!sendable("X-A: b", "c"));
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
