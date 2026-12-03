//! A tiny HTTP/1.1 server on the loopback interface. No dependencies: Endcord's control panel is a local page, served
//! only to this machine, so a handful of std sockets is the whole web stack. One thread per connection, each closed
//! when its one request is answered.

use std::io::{self, BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::Arc;

/// A parsed request: enough of one for a local control panel
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub body: Vec<u8>,
    /// The browser's Origin header, when present: used to refuse cross-site requests to the mutating endpoints
    pub origin: Option<String>,
}

/// A response to write back
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl Response {
    pub fn json(status: u16, body: Vec<u8>) -> Self {
        Response { status, content_type: "application/json; charset=utf-8", body }
    }

    pub fn html(body: &str) -> Self {
        Response { status: 200, content_type: "text/html; charset=utf-8", body: body.as_bytes().to_vec() }
    }

    pub fn text(status: u16, body: &str) -> Self {
        Response { status, content_type: "text/plain; charset=utf-8", body: body.as_bytes().to_vec() }
    }
}

pub type Handler = dyn Fn(&Request) -> Response + Send + Sync;

/// Binds the first free port in `ports` on 127.0.0.1. A port of 0 means "any free one".
pub fn bind(ports: &[u16]) -> io::Result<TcpListener> {
    let mut last = None;
    for &port in ports {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => return Ok(listener),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no ports given")))
}

/// Serves until the process ends. Each connection runs the handler once and closes.
pub fn serve(listener: TcpListener, handler: Arc<Handler>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let handler = handler.clone();
        std::thread::spawn(move || {
            _ = handle(stream, &*handler);
        });
    }
}

fn handle(stream: TcpStream, handler: &Handler) -> io::Result<()> {
    let mut reader = BufReader::new(&stream);
    let Some(request) = parse_request(&mut reader)? else { return Ok(()) };
    let response = handler(&request);
    let mut out = &stream;
    write!(out, "HTTP/1.1 {} {}\r\n", response.status, reason(response.status))?;
    write!(out, "Content-Type: {}\r\n", response.content_type)?;
    write!(out, "Content-Length: {}\r\n", response.body.len())?;
    out.write_all(b"Connection: close\r\n\r\n")?;
    out.write_all(&response.body)?;
    out.flush()
}

/// Parses the request line, headers and (by Content-Length) the body. Returns None on an empty connection.
pub fn parse_request(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    if method.is_empty() || path.is_empty() {
        return Ok(None);
    }

    let mut content_length = 0usize;
    let mut origin = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            break;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let name = name.trim();
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case("origin") {
                origin = Some(value.trim().to_owned());
            }
        }
    }

    // A control panel's requests are small; cap the body so a stray client can't ask us to allocate the world
    content_length = content_length.min(1 << 20);
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body)?;
    Ok(Some(Request { method, path, body, origin }))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &[u8]) -> Option<Request> {
        parse_request(&mut BufReader::new(raw)).unwrap()
    }

    #[test]
    fn parses_a_get_without_a_body() {
        let request = parse(b"GET /api/state HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap();
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/api/state");
        assert!(request.body.is_empty());
    }

    #[test]
    fn reads_the_body_by_content_length_ignoring_header_case() {
        let request = parse(b"POST /api/plugin HTTP/1.1\r\nContent-Length: 11\r\nX: y\r\n\r\nhello world").unwrap();
        assert_eq!(request.method, "POST");
        assert_eq!(request.body, b"hello world");
        let same = parse(b"POST / HTTP/1.1\r\ncontent-length:11\r\n\r\nhello world").unwrap();
        assert_eq!(same.body, b"hello world");
    }

    #[test]
    fn an_empty_connection_is_no_request() {
        assert_eq!(parse(b""), None);
    }
}
