//! `ctx.net.fetch` for plugins: HTTPS on one thread per request, through WinHTTP on Windows and curl elsewhere.
//! Only `https://`, with a generic user agent and none of Discord's cookies or credentials, so the token never leaves.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use endcord_common::{Paths, activity};
use serde::Deserialize;

#[cfg(not(windows))]
use self::curl::run_bytes as platform_request;
#[cfg(windows)]
use self::winhttp::run_bytes as platform_request;

/// Largest response body, in bytes
const MOST: usize = 8 << 20;
/// Across all plugins
const IN_FLIGHT: usize = 16;
const TIMEOUT: Duration = Duration::from_secs(15);
static FLYING: AtomicUsize = AtomicUsize::new(0);
static OFFLINE: AtomicBool = AtomicBool::new(false);
static OFFLINE_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn set_offline(on: bool) {
    if on && !OFFLINE.swap(true, Ordering::SeqCst) {
        OFFLINE_GENERATION.fetch_add(1, Ordering::SeqCst);
        crate::api::clear_session();
    } else if !on {
        OFFLINE.store(false, Ordering::SeqCst);
    }
}

pub fn is_offline() -> bool {
    OFFLINE.load(Ordering::SeqCst)
}

/// A request started before any switch to offline cannot resume when the switch is reversed.
#[derive(Clone, Copy)]
pub(crate) struct Online(u64);
impl Online {
    pub(crate) fn current() -> Result<Self, String> {
        let online = Self(OFFLINE_GENERATION.load(Ordering::SeqCst));
        online.check()?;
        Ok(online)
    }
    pub(crate) fn check(self) -> Result<(), String> {
        if is_offline() || OFFLINE_GENERATION.load(Ordering::SeqCst) != self.0 { Err("offline mode is on or the request was cancelled".into()) } else { Ok(()) }
    }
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

const DENIED: &str = "network destination is not allowed for this plugin";

struct NetworkGrant {
    paths: Paths,
    plugin: String,
    host: String,
    generation: u64,
}

impl NetworkGrant {
    fn admit(paths: &Paths, plugin: &str, url: &str) -> Result<Option<Self>, &'static str> {
        let host = https_host(url).ok_or(DENIED)?.to_ascii_lowercase();
        if endcord_common::BUILTIN.iter().any(|builtin| builtin.id == plugin) {
            return if plugin_host_allowed(plugin, &host) { Ok(None) } else { Err(DENIED) };
        }
        let generation = crate::plugins::live_network_grant(paths, plugin, &host).ok_or(DENIED)?;
        Ok(Some(Self { paths: paths.clone(), plugin: plugin.to_owned(), host, generation }))
    }

    fn approved(&self) -> bool {
        crate::plugins::live_network_grant(&self.paths, &self.plugin, &self.host) == Some(self.generation)
    }
}

// Check consent before DNS, before connecting and before delivering a response. While a request
// is active, poll consent without rereading the plugin and its config for every response chunk.
struct RequestCheck<'a> {
    online: Online,
    grant: Option<&'a NetworkGrant>,
    last_checked: Cell<Instant>,
    revoked: Cell<bool>,
}

impl<'a> RequestCheck<'a> {
    fn new(online: Online, grant: Option<&'a NetworkGrant>) -> Self {
        Self { online, grant, last_checked: Cell::new(Instant::now()), revoked: Cell::new(false) }
    }

    fn check(&self) -> Result<(), String> {
        self.online.check()?;
        if self.revoked.get() {
            return Err(DENIED.into());
        }
        if self.grant.is_some() && self.last_checked.get().elapsed() >= Duration::from_millis(250) {
            self.recheck()?;
        }
        Ok(())
    }

    fn recheck(&self) -> Result<(), String> {
        self.online.check()?;
        if self.revoked.get() || self.grant.is_some_and(|grant| !grant.approved()) {
            self.revoked.set(true);
            return Err(DENIED.into());
        }
        self.last_checked.set(Instant::now());
        self.online.check()
    }
}

/// `done` runs on the request's thread
pub fn fetch(paths: &Paths, plugin: &str, request: Request, done: impl FnOnce(Answer) + Send + 'static) {
    let host_label = https_host(&request.url).map(|host| host.to_ascii_lowercase()).unwrap_or_else(|| "invalid".into());
    let online = match Online::current() {
        Ok(online) => online,
        Err(error) => {
            activity::record_blocked(plugin, &host_label);
            done(Answer::Failed(error));
            return;
        }
    };
    if !["GET", "POST", "HEAD"].contains(&request.method.to_ascii_uppercase().as_str()) {
        activity::record_blocked(plugin, &host_label);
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
    let grant = match NetworkGrant::admit(paths, plugin, &request.url) {
        Ok(grant) => grant,
        Err(error) => {
            activity::record_blocked(plugin, &host_label);
            drop(slot);
            done(Answer::Failed(error.into()));
            return;
        }
    };
    let plugin_name = plugin.to_owned();
    // A thread that doesn't start drops the closure, and with it the slot
    _ = std::thread::Builder::new().name("endcord-fetch".into()).spawn(move || {
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&request, online, grant.as_ref())))
            .unwrap_or_else(|_| Answer::Failed("the request failed".into()));
        let bytes = match &answer {
            Answer::Done { body, .. } => body.len(),
            Answer::Failed(_) => 0,
        };
        activity::record_allowed(&plugin_name, &host_label, bytes);
        drop(slot);
        done(answer);
    });
}

/// `ctx.net.fetchSync`: waits up to `timeout`. After a timeout the request finishes in the background and is dropped.
pub fn fetch_now(paths: &Paths, plugin: &str, request: Request, timeout: Duration) -> Answer {
    let (sender, receiver) = std::sync::mpsc::channel();
    fetch(paths, plugin, request, move |answer| _ = sender.send(answer));
    receiver.recv_timeout(timeout).unwrap_or_else(|_| Answer::Failed("timed out".into()))
}

fn run(request: &Request, online: Online, grant: Option<&NetworkGrant>) -> Answer {
    match run_bytes(request, None, online, grant) {
        Ok((status, bytes)) => Answer::Done { status, body: String::from_utf8_lossy(&bytes).into_owned() },
        Err(error) => Answer::Failed(error),
    }
}

/// A request sent as the signed-in user. `token` never comes from plugin JavaScript and never leaves this module.
pub(crate) fn api(token: &str, method: &str, url: &str, body: Option<&str>, online: Online) -> Result<(u16, Vec<u8>), String> {
    online.check()?;
    if !url.starts_with("https://discord.com/api/v10/") || !token_ok(token) {
        return Err("discord.request: invalid API target".into());
    }
    let mut headers = vec![("Accept".into(), "application/json".into())];
    if body.is_some() {
        headers.push(("Content-Type".into(), "application/json".into()));
    }
    let request = Request { url: url.to_owned(), method: method.to_owned(), headers, body: body.map(str::to_owned) };
    run_bytes(&request, Some(token), online, None)
}

/// Whether a session token is safe to put in a header. Tokens are base64url-ish, never whitespace or control bytes.
pub fn token_ok(token: &str) -> bool {
    !token.is_empty() && token.len() <= 256 && token.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+' | b'/' | b'='))
}

/// Blocking https GET, for sounds
pub fn get_bytes(url: &str) -> Result<(u16, Vec<u8>), String> {
    let online = Online::current()?;
    if https_host(url).is_none() {
        return Err("only https:// addresses are fetched".into());
    }
    run_bytes(&Request { url: url.to_owned(), method: "GET".into(), headers: Vec::new(), body: None }, None, online, None)
}

/// Parse only normal HTTPS DNS names. No userinfo, IP literals, alternate ports, fragments,
/// escape sequences in the authority, backslashes, control characters, or ambiguous numeric hosts.
pub(crate) fn https_host(url: &str) -> Option<&str> {
    if url.len() > 8192 || !url.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'\\' | b'#' | b'"' | b'<' | b'>')) {
        return None;
    }
    let host = url.strip_prefix("https://")?.split(['/', '?']).next()?;
    endcord_common::tab::valid_network_host(&host.to_ascii_lowercase()).then_some(host)
}

/// The built-in plugins that actually use ctx.net.fetch. No wildcard third-party egress.
fn plugin_host_allowed(plugin: &str, host: &str) -> bool {
    endcord_common::plugin_fetch_host(plugin).is_some_and(|expected| host.eq_ignore_ascii_case(expected))
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            !matches!(
                (a, b, c),
                (0 | 10 | 127 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (169, 254, _)
                    | (172, 16..=31, _)
                    | (192, 0, 0 | 2)
                    | (192, 88, 99)
                    | (192, 168, _)
                    | (198, 18 | 19, _)
                    | (198, 51, 100)
                    | (203, 0, 113)
            )
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            // Only global-unicast ranges; exclude transition/tunnelling and special allocations.
            (a & 0xe000) == 0x2000 && a != 0x2002 && !(a == 0x2001 && (b < 0x200 || b == 0xdb8))
        }
    }
}

fn public_addresses(host: &str) -> Result<Vec<IpAddr>, String> {
    let mut ips = Vec::new();
    for addr in (host, 443).to_socket_addrs().map_err(|_| "couldn't resolve the HTTPS destination")? {
        let ip = addr.ip();
        if !public_ip(ip) {
            return Err("non-public network destinations are blocked".into());
        }
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    if ips.is_empty() { Err("couldn't resolve the HTTPS destination".into()) } else { Ok(ips) }
}

fn run_bytes(request: &Request, authorization: Option<&str>, online: Online, grant: Option<&NetworkGrant>) -> Result<(u16, Vec<u8>), String> {
    let check = RequestCheck::new(online, grant);
    check.recheck()?;
    let host = https_host(&request.url).ok_or("invalid HTTPS destination")?;
    if grant.is_some_and(|grant| !host.eq_ignore_ascii_case(&grant.host)) {
        return Err(DENIED.into());
    }
    let ips = public_addresses(host)?;
    check.recheck()?;
    let answer = platform_request(request, authorization, host, &ips, &check);
    check.recheck()?;
    answer
}

/// An allowlist, not a credential-header blocklist. No authority, cookies, proxy, framing or routing headers.
fn sendable(name: &str, value: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "accept" | "accept-language" | "content-type" | "cache-control" | "if-none-match" | "if-modified-since")
        && value.len() <= 4096
        && value.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
}

#[cfg(windows)]
mod winhttp {
    use windows_sys::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_RESOLUTION_HOSTNAME, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle,
        WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
        WinHttpSetOption, WinHttpSetTimeouts,
    };

    use super::{MOST, Request, RequestCheck, TIMEOUT, sendable};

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

    pub fn run_bytes(
        request: &Request,
        authorization: Option<&str>,
        _host: &str,
        ips: &[std::net::IpAddr],
        check: &RequestCheck<'_>,
    ) -> Result<(u16, Vec<u8>), String> {
        check.check()?;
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
        let session = Handle(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_NO_PROXY, std::ptr::null(), std::ptr::null(), 0) });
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
        // Disable redirect, cookies and automatic credentials even for a request without an explicit token.
        let disabled = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        // Pin DNS resolution to an already-validated address without changing the TLS server name.
        let resolution = wide(&ips[0].to_string());
        // SAFETY: the live request handle and each option's initialized buffer outlive both calls.
        if unsafe {
            WinHttpSetOption(handle.0, WINHTTP_OPTION_DISABLE_FEATURE, (&raw const disabled).cast(), size_of_val(&disabled) as u32) == 0
                || WinHttpSetOption(handle.0, WINHTTP_OPTION_RESOLUTION_HOSTNAME, resolution.as_ptr().cast(), (resolution.len() * 2) as u32) == 0
        } {
            return Err("couldn't restrict WinHTTP network destination".into());
        }
        check.recheck()?;
        let mut headers = String::new();
        for (name, value) in &request.headers {
            if sendable(name, value) {
                headers.push_str(&format!("{name}: {value}\r\n"));
            }
        }
        let mut headers = wide(&headers);
        if let Some(token) = authorization {
            headers.pop();
            headers.extend("Authorization: ".encode_utf16());
            headers.extend(token.encode_utf16());
            headers.extend("\r\n".encode_utf16());
            headers.push(0);
        }
        let body = request.body.as_deref().unwrap_or_default().as_bytes();
        if authorization.is_none() {
            check.recheck()?;
        }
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
        if authorization.is_some() {
            for unit in &mut headers {
                // SAFETY: initialized owned u16s; volatile zeroes cannot be optimized away.
                unsafe { std::ptr::write_volatile(unit, 0) };
            }
            std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        }
        check.check()?;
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
            check.check()?;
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
    use std::io::{Read, Write};
    use std::net::IpAddr;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::{MOST, Request, RequestCheck, TIMEOUT, sendable};

    /// curl's exit code when the answer passes `--max-filesize`
    const TOO_BIG: i32 = 63;

    /// curl config quoting: no header or body bytes can become an additional option.
    pub(super) fn config_value(mut writer: impl Write, value: &str) -> std::io::Result<()> {
        writer.write_all(b"\"")?;
        let mut start = 0;
        let bytes = value.as_bytes();
        for (index, &byte) in bytes.iter().enumerate() {
            let escape: &[u8] = match byte {
                b'\\' => b"\\\\",
                b'"' => b"\\\"",
                b'\n' => b"\\n",
                b'\r' => b"\\r",
                b'\t' => b"\\t",
                0x0b => b"\\v",
                _ => continue,
            };
            writer.write_all(&bytes[start..index])?;
            writer.write_all(escape)?;
            start = index + 1;
        }
        writer.write_all(&bytes[start..])?;
        writer.write_all(b"\"\n")
    }

    pub fn run_bytes(request: &Request, authorization: Option<&str>, host: &str, ips: &[IpAddr], check: &RequestCheck<'_>) -> Result<(u16, Vec<u8>), String> {
        let method = request.method.to_ascii_uppercase();
        let body = request.body.clone().unwrap_or_default();
        // Never consult PATH, curlrc, proxy variables, TLS overrides or preload environment.
        let mut command = Command::new("/usr/bin/curl");
        command.env_clear();
        // No redirects: both authenticated and plugin requests must stay on their validated destination.
        command.args(["--disable", "--globoff", "--silent", "--show-error", "--proto", "=https", "--noproxy", "*", "--user-agent", "EndcordPhoenix"]);
        command.arg("--max-time").arg(TIMEOUT.as_secs().to_string()).arg("--max-filesize").arg(MOST.to_string());
        // DNS rebinding cannot change the IP between our safety check and curl's connection.
        let pinned = ips
            .iter()
            .map(|ip| match ip {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            })
            .collect::<Vec<_>>()
            .join(",");
        command.arg("--resolve").arg(format!("{host}:443:{pinned}"));
        let upload = method != "HEAD" && !body.is_empty();
        if method == "HEAD" {
            command.args(["--head", "--output", "/dev/null"]);
        } else {
            command.arg("--request").arg(&method);
        }
        // Everything sensitive is supplied on stdin, not argv, environment or disk. URL queries
        // can carry message text (Translate). Reject the curl filename syntax for inline bodies.
        if authorization.is_some_and(|token| !super::token_ok(token)) || (upload && (body.starts_with('@') || body.contains('\0'))) {
            return Err("invalid request body or credential".into());
        }
        command.args(["--config", "-", "--write-out", "\n%{http_code}"]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        check.recheck()?;
        let mut child = command.spawn().map_err(|error| format!("couldn't run curl: {error}"))?;
        // The parent can cancel even if curl is blocked waiting for a response or writing stdout.
        let (sender, receiver) = mpsc::sync_channel(2);
        let mut stdout = child.stdout.take().ok_or("missing curl output")?;
        let reader = std::thread::spawn(move || {
            let mut chunk = [0u8; 64 << 10];
            loop {
                let item = match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(read) => Ok(chunk[..read].to_vec()),
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(error) => Err(error),
                };
                let stop = item.is_err();
                if sender.send(item).is_err() || stop {
                    break;
                }
            }
        });
        let mut bytes = Vec::new();
        let result = std::thread::scope(|scope| {
            let input = child.stdin.take().map(|mut stdin| {
                scope.spawn(move || -> std::io::Result<()> {
                    stdin.write_all(b"url = ")?;
                    config_value(&mut stdin, &request.url)?;
                    for (name, value) in &request.headers {
                        if sendable(name, value) {
                            stdin.write_all(b"header = ")?;
                            config_value(&mut stdin, &format!("{name}: {value}"))?;
                        }
                    }
                    if let Some(token) = authorization {
                        // The validated token has no quotes, controls, or escapes, so write it directly.
                        stdin.write_all(b"header = \"Authorization: ")?;
                        stdin.write_all(token.as_bytes())?;
                        stdin.write_all(b"\"\n")?;
                    }
                    if upload {
                        stdin.write_all(b"data-binary = ")?;
                        config_value(&mut stdin, &body)?;
                    }
                    Ok(())
                })
            });
            let read = loop {
                if let Err(error) = check.check() {
                    break Err(error);
                }
                match receiver.recv_timeout(Duration::from_millis(25)) {
                    Ok(Ok(chunk)) => {
                        bytes.extend_from_slice(&chunk);
                        if bytes.len() > MOST + 16 {
                            break Err("the answer is too big".into());
                        }
                    }
                    Ok(Err(_)) => break Err("couldn't read curl output".into()),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break Ok(()),
                }
            };
            if read.is_err() {
                _ = child.kill();
            }
            drop(receiver);
            let status = loop {
                if check.check().is_err() {
                    _ = child.kill();
                }
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                    Err(error) => {
                        _ = child.kill();
                        _ = child.wait();
                        break Err(format!("curl: {error}"));
                    }
                }
            };
            let input = input.map(|writer| writer.join().ok().and_then(Result::ok).is_some()).unwrap_or(true);
            read?;
            let status = status?;
            if status.code() == Some(TOO_BIG) {
                return Err("the answer is too big".into());
            }
            if !input || !status.success() {
                return Err(format!("curl request failed ({status})"));
            }
            Ok(())
        });
        _ = reader.join();
        result?;
        check.check()?;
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

    fn test_paths() -> Paths {
        Paths::at(std::env::temp_dir().join(format!("endcord-net-test-{}", std::process::id())))
    }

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
        fetch(&test_paths(), "test", request, move |answer| _ = sender.send(matches!(answer, Answer::Failed(_))));
        assert!(receiver.recv().unwrap());
        let (sender, receiver) = std::sync::mpsc::channel();
        let request = Request { url: "https://raw.githubusercontent.com/a/b".into(), method: "DELETE".into(), headers: Vec::new(), body: None };
        fetch(&test_paths(), "clear-urls", request, move |answer| _ = sender.send(matches!(answer, Answer::Failed(_))));
        assert!(receiver.recv().unwrap(), "only GET, POST and HEAD");
    }

    #[test]
    fn session_tokens_must_be_header_safe() {
        assert!(token_ok("MTM5MDYw.G69Pwa.abc-def_123"));
        assert!(!token_ok(""));
        assert!(!token_ok("token\r\nX: y"));
        assert!(!token_ok("has space"));
    }

    #[cfg(not(windows))]
    #[test]
    fn curl_config_does_not_accept_new_options_from_data() {
        let mut output = Vec::new();
        curl::config_value(&mut output, "quoted: \"x\\y\"\nnext\r\t").unwrap();
        assert_eq!(String::from_utf8(output).unwrap(), "\"quoted: \\\"x\\\\y\\\"\\nnext\\r\\t\"\n");
    }

    #[test]
    fn unsafe_network_destinations_are_rejected() {
        for url in [
            "https://127.0.0.1/x",
            "https://2130706433/",
            "https://0x7f.1/",
            "https://[::1]/",
            "https://good.com@other.com/",
            "https://good.com:443/",
            "https://local.home.arpa/",
            "https://a.com\\@evil.com/",
            "https://a.com/#fragment",
            "https://a.com/\n",
        ] {
            assert!(https_host(url).is_none(), "{url:?}");
        }
        assert_eq!(https_host("https://raw.githubusercontent.com/a/b?q=1"), Some("raw.githubusercontent.com"));
        for ip in [
            "10.1.2.3",
            "100.64.1.2",
            "127.0.0.1",
            "169.254.169.254",
            "192.168.10.1",
            "172.16.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::1",
            "fe80::1",
            "2002:7f00:1::1",
        ] {
            assert!(!public_ip(ip.parse().unwrap()), "{ip}");
        }
        assert!(public_ip("8.8.8.8".parse().unwrap()));
        assert!(public_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(plugin_host_allowed("clear-urls", "RAW.GITHUBUSERCONTENT.COM"));
        assert!(!plugin_host_allowed("clear-urls", "raw.githubusercontent.com.evil.com"));
        assert!(!plugin_host_allowed("unknown", "raw.githubusercontent.com"));
    }

    #[test]
    fn a_plugin_without_live_consent_cannot_open_an_approved_builtin_host() {
        let paths = test_paths();
        let target = "https://raw.githubusercontent.com/a/b";
        assert!(matches!(NetworkGrant::admit(&paths, "clear-urls", target), Ok(None)));
        assert!(NetworkGrant::admit(&paths, "clear-urls", "https://example.com/").is_err());
        assert!(NetworkGrant::admit(&paths, "remind-me", target).is_err());
        assert!(NetworkGrant::admit(&paths, "unapproved-test-plugin", target).is_err());
        let request = Request { url: target.into(), method: "GET".into(), headers: Vec::new(), body: None };
        let (sender, receiver) = std::sync::mpsc::channel();
        fetch(&paths, "unapproved-test-plugin", request, move |answer| _ = sender.send(answer));
        assert!(matches!(receiver.recv().unwrap(), Answer::Failed(error) if error == DENIED));
    }

    #[test]
    fn denied_fetch_is_counted_by_host_without_the_url() {
        let plugin = "activity-denied-test";
        let (sender, receiver) = std::sync::mpsc::channel();
        let request = Request { url: "https://example.com/private/path?token=secret".into(), method: "GET".into(), headers: Vec::new(), body: None };
        fetch(&test_paths(), plugin, request, move |answer| _ = sender.send(matches!(answer, Answer::Failed(_))));
        assert!(receiver.recv().unwrap());
        let entries = activity::entries();
        let entry = entries.iter().find(|entry| entry.plugin == plugin).expect("denied request is counted");
        assert_eq!(entry.host, "example.com");
        assert_eq!(entry.blocked, 1);
        assert!(!entry.host.contains("secret") && !entry.host.contains('/'), "no URL path or query is kept");
        activity::clear();
    }

    #[test]
    fn a_request_cannot_use_an_expired_live_generation() {
        let grant = NetworkGrant { paths: test_paths(), plugin: "expired-test-plugin".to_owned(), host: "example.com".to_owned(), generation: 1 };
        let check = RequestCheck::new(Online::current().unwrap(), Some(&grant));
        assert!(check.recheck().is_err());
        assert!(check.revoked.get());
        assert!(check.check().is_err());
    }

    #[test]
    fn running_consent_is_bound_to_the_source_and_activation() {
        use endcord_common::{Config, tab};
        use endcord_runtime::{EngineThread, Options};
        use std::{fs, sync::Arc};

        let root = std::env::temp_dir().join(format!("endcord-net-grant-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let paths = Paths::at(root.clone());
        fs::create_dir_all(paths.plugins()).unwrap();
        let plugin = "network-transport-test";
        let source = r#"export default definePlugin({ name: 'Test', description: 'test', authors: [], permissions: ['net'], networkHosts: ['api.example.com'], start() {} });"#;
        let file = paths.plugins().join(format!("{plugin}.js"));
        fs::write(&file, source).unwrap();
        let hash = endcord_common::sha256::hex(source.as_bytes());
        let permissions = vec!["net".to_owned()];
        let hosts = vec!["api.example.com".to_owned()];
        let log = Arc::new(crate::log::Log::open(&root.join("endcord.log")));
        let engine = EngineThread::spawn(Arc::new(crate::host::PhoenixHost::new(paths.clone(), log.clone())), Options::default()).unwrap();
        let mut folder = crate::plugins::Plugins::new(paths.clone());
        tab::set_plugin_source(&paths, plugin, &hash, true).unwrap();
        tab::set_plugin_capabilities(&paths, plugin, &hash, &permissions, &hosts).unwrap();
        folder.sync_enabled(&engine, &log);
        let grant = NetworkGrant::admit(&paths, plugin, "https://API.EXAMPLE.COM/path").unwrap().unwrap();
        let check = RequestCheck::new(Online::current().unwrap(), Some(&grant));
        assert!(check.recheck().is_ok());
        assert!(NetworkGrant::admit(&paths, plugin, "https://sub.api.example.com/").is_err());
        assert!(NetworkGrant::admit(&paths, plugin, "https://api.example.com:443/").is_err());
        let mut config = Config::load(&paths);
        config.plugin_permission_approvals.remove(plugin);
        config.save(&paths).unwrap();
        assert!(check.recheck().is_err());
        folder.sync_enabled(&engine, &log);
        tab::set_plugin_capabilities(&paths, plugin, &hash, &permissions, &hosts).unwrap();
        folder.sync_enabled(&engine, &log);
        let next = NetworkGrant::admit(&paths, plugin, "https://api.example.com/").unwrap().unwrap();
        assert_ne!(grant.generation, next.generation);
        assert!(check.recheck().is_err(), "approval after restart cannot revive the old request");
        let next_check = RequestCheck::new(Online::current().unwrap(), Some(&next));
        assert!(next_check.recheck().is_ok());
        fs::write(&file, format!("{source} // changed on disk")).unwrap();
        assert!(next_check.recheck().is_err(), "a modified source invalidates the grant before any network call");
        drop(folder);
        drop(engine);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn invalid_or_cancelled_authenticated_requests_fail_before_network() {
        let online = Online::current().unwrap();
        for target in ["https://example.invalid/api/v10/profiles", "https://discord.com.example.invalid/api/v10/profiles"] {
            assert_eq!(api("synthetic", "GET", target, None, online).unwrap_err(), "discord.request: invalid API target");
        }
        assert_eq!(
            api("synthetic\r\nHost: example.invalid", "GET", "https://discord.com/api/v10/profiles", None, online).unwrap_err(),
            "discord.request: invalid API target"
        );
        let cancelled = Online(online.0.wrapping_add(1));
        assert!(api("synthetic", "GET", "https://discord.com/api/v10/profiles", None, cancelled).unwrap_err().contains("cancelled"));
    }

    #[test]
    fn credentials_and_injected_lines_stay_home() {
        assert!(sendable("Accept", "text/plain"));
        assert!(!sendable("authorization", "x"));
        assert!(!sendable("Cookie", "x"));
        assert!(!sendable("Proxy-Authorization", "x"));
        assert!(!sendable("Host", "example.invalid"));
        assert!(!sendable("Content-Length", "0"));
        assert!(!sendable("Accept", "a\0b"));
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
        fetch(&test_paths(), "clear-urls", request, move |answer| {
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
        match fetch_now(&test_paths(), "clear-urls", request(), Duration::from_secs(10)) {
            Answer::Done { status, body } => assert!(status == 200 && body.contains("oneko")),
            Answer::Failed(error) => panic!("{error}"),
        }
        assert!(matches!(fetch_now(&test_paths(), "clear-urls", request(), Duration::from_millis(1)), Answer::Failed(error) if error == "timed out"));
        assert!(matches!(
            fetch_now(&test_paths(), "clear-urls", Request { url: "http://example.com".into(), ..request() }, Duration::from_secs(1)),
            Answer::Failed(_)
        ));
    }
}
