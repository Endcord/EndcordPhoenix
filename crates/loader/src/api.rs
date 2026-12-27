//! `ctx.discord.request`: sends a Discord API request as the signed-in user. Discord keeps the session token in its
//! own process memory; the host finds it there, adds the Authorization header outside JavaScript, and never exposes
//! the token to plugins.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use endcord_runtime::{ApiRequest, ApiResponse};
use serde_json::Value;

const API_BASE: &str = "https://discord.com/api/v10";
/// The middle and last segments of a current Discord user token (e.g. `id.timestamp.signature`).
const MIDDLE: usize = 6;
const SIGNATURE: usize = 38;
const MOST_CANDIDATES: usize = 16;
const MOST_SCAN_MAP: usize = 512 << 20;
const MOST_SCAN_BYTES: usize = 2 << 30;
const MOST_MATCHES: usize = 256;
const SCAN_TIME: Duration = Duration::from_secs(3);
const SCAN_INTERVAL: Duration = Duration::from_secs(30);
const SCAN_LIMIT: &str = "discord.request: session lookup reached its safety limit; try again later";

struct Session {
    user: Option<String>,
    tokens: Vec<Arc<SecretToken>>,
    last_used: Option<Instant>,
    last_scan: Option<Instant>,
}

static SESSION: Mutex<Session> = Mutex::new(Session { user: None, tokens: Vec::new(), last_used: None, last_scan: None });
const SESSION_IDLE: Duration = Duration::from_secs(300);

/// Avoid proliferating plaintext copies while requests share the cached credential. The last owner
/// wipes the initialized bytes before dropping its allocation.
#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct SecretToken(String);

impl SecretToken {
    fn as_str(&self) -> &str {
        &self.0
    }
}

fn wipe(bytes: &mut [u8]) {
    for byte in bytes {
        // SAFETY: each byte is initialized and exclusively borrowed.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

impl Drop for SecretToken {
    fn drop(&mut self) {
        // SAFETY: wipe leaves the string valid UTF-8 (zero bytes).
        wipe(unsafe { self.0.as_mut_vec() });
    }
}

struct ScanBuffer(Vec<u8>);

impl Drop for ScanBuffer {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

struct ScanBudget {
    online: crate::net::Online,
    deadline: Instant,
    remaining: usize,
}

impl ScanBudget {
    fn new(online: crate::net::Online) -> Self {
        Self { online, deadline: Instant::now() + SCAN_TIME, remaining: MOST_SCAN_BYTES }
    }

    fn check(&self) -> Result<(), String> {
        self.online.check()?;
        if Instant::now() >= self.deadline { Err(SCAN_LIMIT.into()) } else { Ok(()) }
    }

    fn read(&mut self, length: usize) -> Result<(), String> {
        self.check()?;
        self.remaining = self.remaining.checked_sub(length).ok_or(SCAN_LIMIT)?;
        Ok(())
    }
}

impl Session {
    fn begin_scan(&mut self, now: Instant) -> Result<(), String> {
        if self.last_scan.is_some_and(|last| now.saturating_duration_since(last) < SCAN_INTERVAL) {
            return Err("discord.request: session lookup is cooling down; try again later".into());
        }
        self.last_scan = Some(now);
        Ok(())
    }
}

fn clear(session: &mut Session) {
    session.tokens.clear();
    session.user = None;
    session.last_used = None;
}

pub(crate) fn clear_session() {
    let mut session = SESSION.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    clear(&mut session);
}

/// Called from the regular loader tick, never while a credential lookup is holding the lock.
pub(crate) fn expire_idle() {
    if let Ok(mut session) = SESSION.try_lock()
        && (session.last_used.is_some_and(|last| last.elapsed() >= SESSION_IDLE) || session.user != crate::running::me_id())
    {
        clear(&mut session);
    }
}

/// Sends one request. The token lookup and network call always happen on a worker thread.
pub(crate) fn call(request: &ApiRequest) -> Result<ApiResponse, String> {
    let online = crate::net::Online::current()?;
    request.validate_profiles_route().map_err(str::to_owned)?;
    let user = crate::running::me_id().ok_or_else(|| "discord.request: Discord isn't signed in yet".to_owned())?;
    let method = method(request)?;
    let url = url(request)?;
    let body = request.body.as_ref().map(serde_json::to_string).transpose().map_err(|error| format!("discord.request: {error}"))?;

    let mut last_unauthorized = None;
    let tokens = tokens_for(&user, online)?;
    online.check()?;
    if tokens.is_empty() {
        return Err("discord.request: signed-in session unavailable; try again later".into());
    }
    for token in &tokens {
        online.check()?;
        check_user(&user)?;
        let (status, bytes) = crate::net::api(token.as_str(), &method, &url, body.as_deref(), online).map_err(|error| format!("discord.request: {error}"))?;
        check_user(&user)?;
        if status == 401 {
            last_unauthorized = Some(parse_response(status, bytes));
            continue;
        }
        set_active(&user, token.as_str());
        return Ok(parse_response(status, bytes));
    }
    clear_session();
    Ok(last_unauthorized.unwrap_or(ApiResponse { status: 401, body: Value::Null }))
}

fn check_user(user: &str) -> Result<(), String> {
    if crate::running::me_id().as_deref() == Some(user) { Ok(()) } else { Err("discord.request: signed-in user changed".into()) }
}

fn method(request: &ApiRequest) -> Result<String, String> {
    let method = if request.method.trim().is_empty() { "GET".to_owned() } else { request.method.trim().to_ascii_uppercase() };
    match method.as_str() {
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" => Ok(method),
        _ => Err(format!("discord.request: {method} isn't allowed")),
    }
}

fn url(request: &ApiRequest) -> Result<String, String> {
    let path = &request.path;
    if !path.starts_with('/') || path.starts_with("//") || path.len() > 2048 {
        return Err("discord.request: path must start with / and be under the API".into());
    }
    if path.bytes().any(|byte| byte <= b' ' || byte == 0x7f || byte == b'\\' || byte == b'#') || path.contains("..") {
        return Err("discord.request: path has characters it can't carry".into());
    }
    Ok(format!("{API_BASE}{path}"))
}

fn parse_response(status: u16, bytes: Vec<u8>) -> ApiResponse {
    let mut body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        // Retry metadata, never arbitrary error strings or account data.
        if let Some(object) = body.as_object_mut() {
            object.retain(|key, value| matches!(key.as_str(), "retry_after" | "global" | "code") && (value.is_number() || value.is_boolean()));
        } else {
            body = Value::Null;
        }
    }
    endcord_runtime::sanitize_plugin_value(&mut body);
    ApiResponse { status, body }
}

fn tokens_for(user: &str, online: crate::net::Online) -> Result<Vec<Arc<SecretToken>>, String> {
    let mut session = SESSION.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    online.check()?;
    check_user(user)?;
    let expired = session.last_used.is_some_and(|last| last.elapsed() >= SESSION_IDLE);
    if expired || session.user.as_deref() != Some(user) || session.tokens.is_empty() {
        clear(&mut session);
        session.begin_scan(Instant::now())?;
        let tokens: Vec<_> = candidates_for(user, online)?.into_iter().map(Arc::new).collect();
        online.check()?;
        check_user(user)?;
        session.user = Some(user.to_owned());
        session.tokens = tokens;
    }
    session.last_used = Some(Instant::now());
    Ok(session.tokens.clone())
}

fn set_active(user: &str, token: &str) {
    let mut session = SESSION.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if session.user.as_deref() != Some(user) || crate::net::is_offline() {
        return;
    }
    // Keep only the successful candidate; the rest wipe when the worker releases its copies.
    if let Some(active) = session.tokens.iter().find(|known| known.as_str() == token).cloned() {
        session.tokens = vec![active];
        session.last_used = Some(Instant::now());
    }
}

fn candidates_for(user: &str, online: crate::net::Online) -> Result<Vec<SecretToken>, String> {
    let prefix = token_prefix(user);
    let mut found = Vec::new();
    let mut budget = ScanBudget::new(online);
    scan_process(prefix.as_bytes(), &mut found, &mut budget)?;
    budget.check()?;
    if found.len() >= MOST_MATCHES {
        return Err(SCAN_LIMIT.into());
    }
    let mut counts: BTreeMap<SecretToken, usize> = BTreeMap::new();
    for token in found {
        *counts.entry(token).or_default() += 1;
    }
    let mut ranked: Vec<_> = counts.into_iter().collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(ranked.into_iter().take(MOST_CANDIDATES).map(|(token, _)| token).collect())
}

/// The base64 form of the user id that every user token starts with
fn token_prefix(user: &str) -> String {
    base64_no_pad(user.as_bytes())
}

fn base64_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[(value >> 18) as usize & 63] as char);
        out.push(TABLE[(value >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(value >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[value as usize & 63] as char);
        }
    }
    out
}

fn token_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+' | b'/' | b'=')
}

fn tokens_in(data: &[u8], prefix: &[u8], out: &mut Vec<SecretToken>) {
    let total = prefix.len() + 1 + MIDDLE + 1 + SIGNATURE;
    if data.len() < total || prefix.is_empty() {
        return;
    }
    let first = prefix[0];
    let mut at = 0;
    while at + prefix.len() <= data.len() && out.len() < MOST_MATCHES {
        let Some(found) = data[at..=data.len() - prefix.len()].iter().position(|&byte| byte == first) else { break };
        let start = at + found;
        if data[start..start + prefix.len()] != *prefix {
            at = start + 1;
            continue;
        }
        if start + total <= data.len() {
            let middle = start + prefix.len() + 1;
            let signature = middle + MIDDLE + 1;
            if data[start + prefix.len()] == b'.'
                && data[middle + MIDDLE] == b'.'
                && data[middle..middle + MIDDLE].iter().all(|&byte| token_char(byte))
                && data[signature..signature + SIGNATURE].iter().all(|&byte| token_char(byte))
                && let Ok(text) = std::str::from_utf8(&data[start..start + total])
            {
                out.push(SecretToken(text.to_owned()));
            }
        }
        at = start + 1;
    }
}

#[cfg(target_os = "linux")]
fn scan_process(prefix: &[u8], out: &mut Vec<SecretToken>, budget: &mut ScanBudget) -> Result<(), String> {
    use std::io::{Read, Seek, SeekFrom};

    const MOST_MAP_BYTES: usize = 8 << 20;
    let mut maps = String::new();
    std::fs::File::open("/proc/self/maps")
        .and_then(|file| file.take(MOST_MAP_BYTES as u64 + 1).read_to_string(&mut maps))
        .map_err(|_| "discord.request: session lookup unavailable")?;
    if maps.len() > MOST_MAP_BYTES {
        return Err(SCAN_LIMIT.into());
    }
    let mut memory = std::fs::File::open("/proc/self/mem").map_err(|_| "discord.request: session lookup unavailable")?;
    let span = prefix.len() + 1 + MIDDLE + 1 + SIGNATURE;
    let overlap = span.saturating_sub(1).max(1);
    const CHUNK: usize = 4 << 20;
    let mut buffer = ScanBuffer(vec![0u8; CHUNK]);
    for line in maps.lines() {
        budget.check()?;
        let mut parts = line.split_whitespace();
        let (Some(range), Some(perms)) = (parts.next(), parts.next()) else { continue };
        if !perms.starts_with("rw") {
            continue;
        }
        let Some((start, end)) = range.split_once('-').and_then(|(a, b)| Some((usize::from_str_radix(a, 16).ok()?, usize::from_str_radix(b, 16).ok()?))) else {
            continue;
        };
        if start >= end || end - start > MOST_SCAN_MAP {
            continue;
        }
        let mut position = start;
        while position < end {
            let length = (end - position).min(CHUNK);
            budget.read(length)?;
            if memory.seek(SeekFrom::Start(position as u64)).is_err() {
                break;
            }
            let mut filled = 0;
            while filled < length {
                budget.check()?;
                match memory.read(&mut buffer.0[filled..length]) {
                    Ok(0) => break,
                    Ok(read) => filled += read,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            if filled == 0 {
                break;
            }
            tokens_in(&buffer.0[..filled], prefix, out);
            if out.len() >= MOST_MATCHES {
                return Err(SCAN_LIMIT.into());
            }
            if position + filled >= end {
                break;
            }
            let advance = filled.saturating_sub(overlap);
            if advance == 0 {
                break;
            }
            position += advance;
        }
    }
    Ok(())
}

#[cfg(windows)]
fn scan_process(prefix: &[u8], out: &mut Vec<SecretToken>, budget: &mut ScanBudget) -> Result<(), String> {
    use std::mem::size_of;
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY,
        PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    // SAFETY: GetCurrentProcess takes no arguments and always returns this process's pseudo handle.
    let process = unsafe { GetCurrentProcess() };
    let span = prefix.len() + 1 + MIDDLE + 1 + SIGNATURE;
    let overlap = span.saturating_sub(1).max(1);
    const CHUNK: usize = 4 << 20;
    let mut buffer = ScanBuffer(vec![0u8; CHUNK]);
    let mut address = 0usize;
    while address < 0x0000_7fff_ffff_ffffusize {
        budget.check()?;
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: VirtualQuery takes any address and writes only `info`, whose size it is given.
        let queried = unsafe { VirtualQuery(address as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) };
        if queried == 0 {
            break;
        }
        let region_start = info.BaseAddress as usize;
        let region_end = region_start.saturating_add(info.RegionSize);
        let readable = info.State == MEM_COMMIT
            && info.Protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
            && info.Protect & (PAGE_READONLY | PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY) != 0;
        if readable && region_start < region_end && region_end - region_start <= MOST_SCAN_MAP {
            let mut position = region_start;
            while position < region_end {
                let length = (region_end - position).min(CHUNK);
                budget.read(length)?;
                let mut read = 0usize;
                // SAFETY: `position..position+length` is a committed readable range in our own process, and `buffer`
                // has room for `length` bytes. The handle belongs to this process.
                let ok = unsafe { ReadProcessMemory(process, position as *const _, buffer.0.as_mut_ptr().cast(), length, &mut read) };
                if ok == 0 || read == 0 {
                    break;
                }
                tokens_in(&buffer.0[..read], prefix, out);
                if out.len() >= MOST_MATCHES {
                    return Err(SCAN_LIMIT.into());
                }
                if position + read >= region_end {
                    break;
                }
                let advance = read.saturating_sub(overlap);
                if advance == 0 {
                    break;
                }
                position += advance;
            }
        }
        address = region_end.max(address.saturating_add(1));
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn scan_process(_prefix: &[u8], _out: &mut Vec<SecretToken>, _budget: &mut ScanBudget) -> Result<(), String> {
    Err("discord.request: session lookup unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn user_id_becomes_the_token_prefix() {
        assert_eq!(token_prefix("1390609041897554050"), "MTM5MDYwOTA0MTg5NzU1NDA1MA");
        assert_eq!(token_prefix("42"), "NDI");
    }

    #[test]
    fn finds_tokens_without_trailing_memory_noise() {
        let prefix = token_prefix("1390609041897554050");
        let token = format!("{prefix}.G69Pwa.{}", "A".repeat(SIGNATURE));
        let noise = format!("xx{token}q{token}e\x00");
        let mut found = Vec::new();
        tokens_in(noise.as_bytes(), prefix.as_bytes(), &mut found);
        assert_eq!(found.iter().map(SecretToken::as_str).collect::<Vec<_>>(), [token.as_str(), token.as_str()]);
        found.clear();
        tokens_in(format!("{prefix}.short.{}", "A".repeat(SIGNATURE)).as_bytes(), prefix.as_bytes(), &mut found);
        assert!(found.is_empty(), "not a token shape");
        found.clear();
        tokens_in(format!("{prefix}.G69Pwa.{}", "A".repeat(SIGNATURE - 1)).as_bytes(), prefix.as_bytes(), &mut found);
        assert!(found.is_empty(), "a cut-off signature doesn't match");
    }

    #[test]
    fn synthetic_matches_are_bounded() {
        let prefix = token_prefix("42");
        let fixture = format!("{prefix}.AAAAAA.{}\n", "A".repeat(SIGNATURE)).repeat(MOST_MATCHES + 10);
        let mut found = Vec::new();
        tokens_in(fixture.as_bytes(), prefix.as_bytes(), &mut found);
        assert_eq!(found.len(), MOST_MATCHES);
        tokens_in(fixture.as_bytes(), prefix.as_bytes(), &mut found);
        assert_eq!(found.len(), MOST_MATCHES);
    }

    #[test]
    fn scan_limits_apply_before_reading() {
        let online = crate::net::Online::current().unwrap();
        let mut budget = ScanBudget { online, deadline: Instant::now() + SCAN_TIME, remaining: 8 };
        assert!(budget.read(4).is_ok());
        assert_eq!(budget.read(5).unwrap_err(), SCAN_LIMIT);
        assert_eq!(budget.remaining, 4);
        budget.deadline = Instant::now();
        assert_eq!(budget.read(1).unwrap_err(), SCAN_LIMIT);
    }

    #[test]
    fn clearing_or_failing_a_session_does_not_skip_scan_cooldown() {
        let mut session = Session { user: None, tokens: Vec::new(), last_used: None, last_scan: None };
        let now = Instant::now();
        session.begin_scan(now).unwrap();
        assert!(session.begin_scan(now + Duration::from_secs(1)).is_err());
        clear(&mut session);
        assert!(session.begin_scan(now + SCAN_INTERVAL - Duration::from_millis(1)).is_err());
        session.begin_scan(now + SCAN_INTERVAL).unwrap();
    }

    #[test]
    fn wiping_scan_bytes_leaves_no_fixture_data() {
        let mut buffer = b"synthetic private data".to_vec();
        wipe(&mut buffer);
        assert!(buffer.iter().all(|&byte| byte == 0));
    }

    #[test]
    fn api_paths_and_methods_are_limited() {
        let request = |method: &str, path: &str| ApiRequest { method: method.into(), path: path.into(), body: None };
        assert_eq!(method(&request("", "/x")).unwrap(), "GET");
        assert_eq!(method(&request("post", "/x")).unwrap(), "POST");
        assert!(method(&request("CONNECT", "/x")).is_err());
        assert_eq!(url(&request("GET", "/channels/1/messages?limit=100")).unwrap(), "https://discord.com/api/v10/channels/1/messages?limit=100");
        for bad in ["channels/1", "//evil", "https://evil", "/x\r\nAuthorization: bad", "/a/../b", "/a b"] {
            assert!(url(&request("GET", bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn responses_filter_sensitive_fields_and_non_json_errors() {
        assert_eq!(parse_response(200, br#"{"ok":true}"#.to_vec()).body, json!({ "ok": true }));
        assert_eq!(parse_response(204, Vec::new()).body, Value::Null);
        assert_eq!(parse_response(502, b"bad gateway".to_vec()).body, Value::Null);
        assert_eq!(parse_response(200, br#"{"email":"hidden","nested":{"token":"hidden","id":"1"}}"#.to_vec()).body, json!({"nested":{"id":"1"}}));
    }
}
