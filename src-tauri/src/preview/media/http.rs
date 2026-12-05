//! The media server's HTTP side: one request per connection, answered with the
//! whole file, a byte range, a CORS preflight, or a plain-text error. Every
//! response closes the connection.

use std::fmt::Display;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use tauri::http::StatusCode;

use super::mime;
use super::server::Registry;

/// Requests bigger than this are read no further.
const REQUEST_MAX: usize = 64 * 1024;

/// Answers connections to `listener` on background threads, one per
/// connection, serving the files in `registry` to URLs that carry `token`.
pub(super) fn serve(listener: TcpListener, token: String, registry: Arc<Mutex<Registry>>) {
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let token = token.clone();
            let registry = registry.clone();

            thread::spawn(move || answer(stream, &token, &registry));
        }
    });
}

/// What the server reads of a request.
struct Request {
    method: String,
    /// The target without its query string.
    path: String,
    /// The last `Range` header's value.
    range: Option<String>,
}

impl Request {
    /// Reads up to the end of the headers, the end of the stream, or 64 KiB.
    /// A request line without a method or a target is invalid.
    fn read(stream: &mut TcpStream) -> io::Result<Self> {
        let mut raw = Vec::new();
        let mut chunk = [0_u8; 4096];

        loop {
            let count = stream.read(&mut chunk)?;

            if count == 0 {
                break;
            }

            raw.extend_from_slice(&chunk[..count]);

            if raw.windows(4).any(|window| window == b"\r\n\r\n") || raw.len() > REQUEST_MAX {
                break;
            }
        }

        let text = String::from_utf8_lossy(&raw);
        let mut lines = text.split("\r\n");
        let mut request_line = lines.next().unwrap_or_default().split_whitespace();
        let method = request_line.next().unwrap_or_default().to_string();
        let target = request_line.next().unwrap_or_default();
        let path = target.split('?').next().unwrap_or_default().to_string();
        let range = lines
            .filter_map(|line| line.split_once(':'))
            .filter(|(name, _)| name.eq_ignore_ascii_case("range"))
            .last()
            .map(|(_, value)| value.trim().to_string());

        if method.is_empty() || path.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid media stream request",
            ));
        }

        Ok(Self {
            method,
            path,
            range,
        })
    }

    /// The file id in a `/media/{token}/{id}[/…]` path, if the token is right
    /// and the id is alphanumeric.
    fn file_id(&self, token: &str) -> Option<&str> {
        let rest = self.path.strip_prefix(&format!("/media/{token}/"))?;
        let id = rest.split('/').next().unwrap_or_default();

        (!id.is_empty() && id.chars().all(|ch| ch.is_ascii_alphanumeric())).then_some(id)
    }
}

fn answer(mut stream: TcpStream, token: &str, registry: &Mutex<Registry>) {
    let Ok(request) = Request::read(&mut stream) else {
        let _ = send_error(&mut stream, StatusCode::BAD_REQUEST, "Bad request");
        return;
    };

    match request.method.as_str() {
        "OPTIONS" => {
            let _ = stream.write_all(preflight().as_bytes());
            return;
        }
        "GET" | "HEAD" => {}
        _ => {
            let _ = send_error(
                &mut stream,
                StatusCode::METHOD_NOT_ALLOWED,
                "Method not allowed",
            );
            return;
        }
    }

    let file = request.file_id(token).and_then(|id| {
        registry
            .lock()
            .ok()
            .and_then(|registry| registry.get(id).cloned())
    });
    let Some(file) = file else {
        let _ = send_error(&mut stream, StatusCode::NOT_FOUND, "Not found");
        return;
    };

    if let Err(error) = send_file(&mut stream, &request, &file.path) {
        eprintln!(
            "Unable to stream media preview {}: {error}",
            file.path.display()
        );
    }
}

/// Sends the file at `path`, whole or the range asked for; a `HEAD` request
/// gets the headers only. An empty file is sent whole whatever range was
/// asked for; a range that can't be met gets 416.
fn send_file(stream: &mut TcpStream, request: &Request, path: &Path) -> io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let content_type = mime::content_type(path);

    if len == 0 {
        return stream.write_all(media_head(StatusCode::OK, content_type, 0, None).as_bytes());
    }

    let (status, span, content_range) = match request.range.as_deref() {
        None => (StatusCode::OK, 0..=len - 1, None),
        Some(header) => match parse_range(header, len) {
            Some(span) => {
                let content_range = format!("bytes {}-{}/{len}", span.start(), span.end());
                (StatusCode::PARTIAL_CONTENT, span, Some(content_range))
            }
            None => return stream.write_all(unsatisfiable(len).as_bytes()),
        },
    };
    let length = span.end() - span.start() + 1;

    stream
        .write_all(media_head(status, content_type, length, content_range.as_deref()).as_bytes())?;

    if request.method == "HEAD" {
        return Ok(());
    }

    file.seek(SeekFrom::Start(*span.start()))?;

    match io::copy(&mut file.take(length), stream) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        copied => copied.map(drop),
    }
}

/// The first byte range of a `Range` header, clamped to a file of `len`
/// bytes: `start-end`, `start-` or the last `-count` bytes.
pub(super) fn parse_range(header: &str, len: u64) -> Option<RangeInclusive<u64>> {
    let (unit, spec) = header.trim().split_once('=')?;

    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }

    let (start, end) = spec.split(',').next()?.trim().split_once('-')?;
    let last = len.checked_sub(1)?;

    if start.is_empty() {
        let count = end.parse::<u64>().ok().filter(|count| *count > 0)?;
        return Some(len.saturating_sub(count)..=last);
    }

    let start = start.parse::<u64>().ok()?;
    let end = if end.is_empty() {
        last
    } else {
        end.parse::<u64>().ok()?.min(last)
    };

    (start < len && start <= end).then_some(start..=end)
}

/// A response head: the status line and headers in the order added, then the
/// blank line.
struct Head(String);

impl Head {
    fn new(status: StatusCode) -> Self {
        Self(format!("HTTP/1.1 {status}\r\n"))
    }

    fn header(mut self, name: &str, value: impl Display) -> Self {
        self.0.push_str(&format!("{name}: {value}\r\n"));
        self
    }

    fn end(mut self) -> String {
        self.0.push_str("\r\n");
        self.0
    }
}

/// The head of a 200 or 206 media response.
pub(super) fn media_head(
    status: StatusCode,
    content_type: &str,
    length: u64,
    content_range: Option<&str>,
) -> String {
    let head = Head::new(status)
        .header("Content-Type", content_type)
        .header("Content-Length", length)
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header(
            "Access-Control-Expose-Headers",
            "Accept-Ranges, Content-Length, Content-Range",
        )
        .header("Cache-Control", "no-store")
        .header("Connection", "close");

    match content_range {
        Some(range) => head.header("Content-Range", range),
        None => head,
    }
    .end()
}

fn unsatisfiable(len: u64) -> String {
    Head::new(StatusCode::RANGE_NOT_SATISFIABLE)
        .header("Content-Length", 0)
        .header("Content-Range", format!("bytes */{len}"))
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header("Connection", "close")
        .end()
}

fn preflight() -> String {
    Head::new(StatusCode::NO_CONTENT)
        .header("Content-Length", 0)
        .header("Access-Control-Allow-Origin", "*")
        .header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
        .header("Access-Control-Allow-Headers", "Range")
        .header("Access-Control-Max-Age", 86400)
        .header("Connection", "close")
        .end()
}

fn send_error(stream: &mut TcpStream, status: StatusCode, body: &str) -> io::Result<()> {
    let head = Head::new(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .header("Content-Length", body.len())
        .header("Access-Control-Allow-Origin", "*")
        .header("Connection", "close")
        .end();

    stream.write_all(format!("{head}{body}").as_bytes())
}

#[cfg(test)]
mod tests;
