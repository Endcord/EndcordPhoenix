//! HTTPS GET for the updater. On Windows through WinHTTP, so the system's proxy settings and certificate store apply and
//! nothing outside Windows is run. Elsewhere through curl, for development. A generic user agent and nothing about the
//! user.

use std::time::Duration;

pub const USER_AGENT: &str = "EndcordPhoenix-updater";

/// The body of a 2xx answer to `url`, at most `limit` bytes. Redirects are followed, never from https to http.
pub fn get(url: &str, accept: Option<&str>, limit: usize, timeout: Duration) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://")
        || !url.bytes().all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'\\' | b'#'))
        || url.strip_prefix("https://").and_then(|rest| rest.split(['/', '?']).next()).is_none_or(|host| host.is_empty() || host.contains('@'))
    {
        return Err("only https addresses are fetched".into());
    }
    let (status, body) = request(url, accept, limit, timeout)?;
    match status {
        200..=299 => Ok(body),
        404 => Err(format!("{url} answered 404")),
        _ => Err(format!("{url} answered {status}")),
    }
}

#[cfg(windows)]
fn request(url: &str, accept: Option<&str>, limit: usize, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    use std::ffi::c_void;

    use windows_sys::Win32::Networking::WinHttp::{
        URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_INTERNET_SCHEME_HTTPS, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData,
        WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    };

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: a handle WinHTTP returned and nothing else closes.
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    let url = wide(url);
    let mut host = vec![0u16; 256];
    let mut path = vec![0u16; 4096];
    let mut extra = vec![0u16; 4096];
    // SAFETY: URL_COMPONENTS is plain data; all zeros is its documented empty state.
    let mut parts: URL_COMPONENTS = unsafe { std::mem::zeroed() };
    parts.dwStructSize = size_of::<URL_COMPONENTS>() as u32;
    parts.lpszHostName = host.as_mut_ptr();
    parts.dwHostNameLength = host.len() as u32;
    parts.lpszUrlPath = path.as_mut_ptr();
    parts.dwUrlPathLength = path.len() as u32;
    parts.lpszExtraInfo = extra.as_mut_ptr();
    parts.dwExtraInfoLength = extra.len() as u32;
    // SAFETY: `url` is nul-terminated, and each buffer's length is the one WinHTTP is told.
    if unsafe { WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) } == 0 || parts.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS {
        return Err("not an https address".into());
    }
    host.truncate(parts.dwHostNameLength as usize);
    host.push(0);
    let mut target: Vec<u16> = path[..parts.dwUrlPathLength as usize].to_vec();
    target.extend_from_slice(&extra[..parts.dwExtraInfoLength as usize]);
    target.push(0);

    let agent = wide(USER_AGENT);
    // SAFETY: `agent` is nul-terminated; null proxy name and bypass list are allowed with automatic proxy.
    let session = Handle(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0) });
    if session.0.is_null() {
        return Err("WinHTTP didn't start".into());
    }
    let millis = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: `session` is open.
    unsafe { WinHttpSetTimeouts(session.0, millis, millis, millis, millis) };
    // SAFETY: `session` is open and `host` nul-terminated.
    let connection = Handle(unsafe { WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0) });
    if connection.0.is_null() {
        return Err("couldn't connect".into());
    }
    let method = wide("GET");
    // SAFETY: `connection` is open; verb and path are nul-terminated; null version, referrer and accept types are allowed.
    let handle = Handle(unsafe {
        WinHttpOpenRequest(connection.0, method.as_ptr(), target.as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)
    });
    if handle.0.is_null() {
        return Err("couldn't open the request".into());
    }
    let headers = wide(&accept.map(|accept| format!("Accept: {accept}\r\n")).unwrap_or_default());
    // SAFETY: `handle` is open; the headers are nul-terminated (length u32::MAX says so) and there is no body.
    let sent = unsafe { WinHttpSendRequest(handle.0, headers.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) };
    // SAFETY: `handle` is open and the request was sent.
    if sent == 0 || unsafe { WinHttpReceiveResponse(handle.0, std::ptr::null_mut()) } == 0 {
        return Err("no answer (offline, or blocked by a proxy or firewall)".into());
    }
    let mut status: u32 = 0;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `handle` has a response; `status` is a u32 and `size` says so, as WINHTTP_QUERY_FLAG_NUMBER needs.
    unsafe {
        WinHttpQueryHeaders(
            handle.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            (&raw mut status).cast(),
            &mut size,
            std::ptr::null_mut(),
        )
    };
    let mut body = Vec::new();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let mut read: u32 = 0;
        // SAFETY: `handle` has a response, and `chunk` holds as many bytes as WinHTTP is told.
        if unsafe { WinHttpReadData(handle.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) } == 0 {
            return Err("the download broke off".into());
        }
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read as usize]);
        if body.len() > limit {
            return Err(format!("the answer is larger than {} MB", limit >> 20));
        }
    }
    Ok((u16::try_from(status).unwrap_or(0), body))
}

#[cfg(not(windows))]
fn request(url: &str, accept: Option<&str>, limit: usize, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    use std::io::Read;
    use std::process::Stdio;

    let mut command = std::process::Command::new("/usr/bin/curl");
    command.env_clear();
    // Do not load user config or expand URL ranges; updates follow HTTPS redirects without credentials.
    command.args([
        "--disable",
        "--globoff",
        "--silent",
        "--show-error",
        "--location",
        "--max-redirs",
        "5",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--user-agent",
        USER_AGENT,
    ]);
    command.arg("--max-time").arg(timeout.as_secs().to_string()).arg("--max-filesize").arg(limit.to_string());
    if let Some(accept) = accept {
        command.arg("--header").arg(format!("Accept: {accept}"));
    }
    let mut child = command
        .args(["--write-out", "\n%{http_code}", "--url"])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("couldn't run curl: {error}"))?;
    let mut body = Vec::new();
    // Bound chunked responses too: `curl --max-filesize` only checks Content-Length.
    let cap = limit.saturating_add(32);
    if let Some(stdout) = child.stdout.take() {
        stdout.take(cap as u64 + 1).read_to_end(&mut body).map_err(|error| format!("couldn't read curl output: {error}"))?;
    }
    if body.len() > cap {
        _ = child.kill();
        _ = child.wait();
        return Err(format!("the answer is larger than {} MB", limit >> 20));
    }
    let output = child.wait_with_output().map_err(|error| format!("couldn't wait on curl: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let split = body.iter().rposition(|&byte| byte == b'\n').ok_or("curl gave no status")?;
    let status = std::str::from_utf8(&body[split + 1..]).ok().and_then(|code| code.trim().parse().ok()).ok_or("curl gave no status")?;
    body.truncate(split);
    if body.len() > limit {
        return Err(format!("the answer is larger than {} MB", limit >> 20));
    }
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_is_fetched() {
        assert!(get("http://example.com/", None, 1 << 20, Duration::from_secs(5)).is_err());
        assert!(get("file:///C:/Windows/win.ini", None, 1 << 20, Duration::from_secs(5)).is_err());
    }

    #[test]
    #[ignore = "needs the network"]
    fn github_answers() {
        let body = get("https://api.github.com/zen", Some("application/vnd.github+json"), 1 << 20, Duration::from_secs(20)).unwrap();
        assert!(!body.is_empty());
        assert!(get("https://api.github.com/repos/this-owner-does-not-exist-1/x/releases/latest", None, 1 << 20, Duration::from_secs(20)).is_err());
    }
}
