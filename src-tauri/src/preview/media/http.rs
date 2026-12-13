//! The media server's HTTP side: one request per connection, answered with the
//! whole file, a byte range, a CORS preflight, or a plain-text error. Every
//! response closes the connection. A remote file is read through its
//! provider, from the request's own thread. A Matroska file is sent with its
//! subtitle tracks left out, as [`matroska`] says why.

use std::fmt::Display;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use tauri::http::StatusCode;

use crate::provider::ReadFile;

use super::matroska::{self, Hiding};
use super::mime;
use super::remote::{self, RemoteFile};
use super::server::{Registry, Source};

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

    let sent = match &file.source {
        Source::Local(path) => send_local(&mut stream, &request, path, &file.subtitles),
        Source::Remote(remote) => send_remote(&mut stream, &request, remote, &file.subtitles),
    };

    match sent {
        // The player stopped listening, as it does when it seeks.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            ) => {}
        Err(error) => eprintln!(
            "Unable to stream media preview {}: {error}",
            file.describe()
        ),
        Ok(()) => {}
    }
}

/// Sends the file at `path`, as [`send_head`] says.
fn send_local(
    stream: &mut TcpStream,
    request: &Request,
    path: &Path,
    subtitles: &OnceLock<Vec<u64>>,
) -> io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();

    let Some(span) = send_head(stream, request, len, mime::content_type(path))? else {
        return Ok(());
    };

    let types = match subtitles.get() {
        Some(types) => types,
        None => {
            let found = local_subtitles(&mut file, path)?;
            subtitles.get_or_init(|| found)
        }
    };
    file.seek(SeekFrom::Start(*span.start()))?;
    let mut out = Hiding::new(stream, *span.start(), types);
    io::copy(&mut file.take(span.end() - span.start() + 1), &mut out).map(drop)
}

/// Where a local Matroska file's subtitle track types are.
fn local_subtitles(file: &mut File, path: &Path) -> io::Result<Vec<u64>> {
    if !matroska::is_matroska(path) {
        return Ok(Vec::new());
    }
    let mut head = Vec::new();
    Read::by_ref(file)
        .take(matroska::HEAD)
        .read_to_end(&mut head)?;
    Ok(matroska::subtitle_types(&head))
}

/// Sends a remote file through its provider, as [`send_head`] says. The file
/// is opened before anything is sent, so a failure gets a 502 rather than a
/// response cut short.
fn send_remote(
    stream: &mut TcpStream,
    request: &Request,
    file: &Arc<RemoteFile>,
    subtitles: &OnceLock<Vec<u64>>,
) -> io::Result<()> {
    tauri::async_runtime::block_on(async {
        let reader = match file.reader().await {
            Ok(reader) => reader,
            Err(error) => {
                send_error(stream, StatusCode::BAD_GATEWAY, &error.message)?;
                return Err(io::Error::other(error.message));
            }
        };

        let sent = match send_head(stream, request, file.size, mime::content_type(file.name())) {
            Ok(Some(span)) => match remote_subtitles(reader.as_ref(), file, subtitles).await {
                Ok(types) => {
                    let mut out = Hiding::new(&mut *stream, *span.start(), types);
                    remote::copy(reader.as_ref(), span, &mut out).await
                }
                Err(error) => Err(error),
            },
            other => other.map(drop),
        };
        file.keep(reader);
        sent
    })
}

/// Where a remote Matroska file's subtitle track types are, read through
/// `reader` the first time.
async fn remote_subtitles<'a>(
    reader: &dyn ReadFile,
    file: &RemoteFile,
    subtitles: &'a OnceLock<Vec<u64>>,
) -> io::Result<&'a [u64]> {
    if let Some(types) = subtitles.get() {
        return Ok(types);
    }
    let mut found = Vec::new();
    if matroska::is_matroska(file.name()) && file.size > 0 {
        let mut head = Vec::new();
        remote::copy(reader, 0..=matroska::HEAD.min(file.size) - 1, &mut head).await?;
        found = matroska::subtitle_types(&head);
    }
    Ok(subtitles.get_or_init(|| found))
}

/// Sends the head for a file of `len` bytes and returns the bytes to send
/// after it: the whole file, or the range asked for. A `HEAD` request gets
/// the head only, an empty file is sent whole whatever range was asked for,
/// and a range that can't be met gets 416.
fn send_head(
    stream: &mut TcpStream,
    request: &Request,
    len: u64,
    content_type: &str,
) -> io::Result<Option<RangeInclusive<u64>>> {
    if len == 0 {
        stream.write_all(media_head(StatusCode::OK, content_type, 0, None).as_bytes())?;
        return Ok(None);
    }

    let (status, span, content_range) = match request.range.as_deref() {
        None => (StatusCode::OK, 0..=len - 1, None),
        Some(header) => match parse_range(header, len) {
            Some(span) => {
                let content_range = format!("bytes {}-{}/{len}", span.start(), span.end());
                (StatusCode::PARTIAL_CONTENT, span, Some(content_range))
            }
            None => {
                stream.write_all(unsatisfiable(len).as_bytes())?;
                return Ok(None);
            }
        },
    };
    let length = span.end() - span.start() + 1;

    stream
        .write_all(media_head(status, content_type, length, content_range.as_deref()).as_bytes())?;

    Ok((request.method != "HEAD").then_some(span))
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
