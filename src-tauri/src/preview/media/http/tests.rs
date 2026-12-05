//! Tests of range parsing, response heads, and a live server's answers to
//! every kind of request, byte for byte.

use super::super::tests::{exchange, live_server};
use super::*;

const NOT_FOUND_RESPONSE: &str = "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 9\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\nNot found";

#[test]
fn explicit_ranges_are_parsed() {
    assert_eq!(parse_range("bytes=0-1023", 10_000), Some(0..=1023));
    assert_eq!(parse_range("Bytes=500-", 10_000), Some(500..=9999));
    assert_eq!(
        parse_range("bytes=500-20", 10_000),
        None,
        "end before start is not satisfiable"
    );
    assert_eq!(
        parse_range("items=0-10", 10_000),
        None,
        "only byte ranges are supported"
    );
}

#[test]
fn suffix_ranges_are_parsed() {
    assert_eq!(parse_range("bytes=-500", 10_000), Some(9500..=9999));
    assert_eq!(parse_range("bytes=-15000", 10_000), Some(0..=9999));
    assert_eq!(parse_range("bytes=-0", 10_000), None);
}

#[test]
fn range_parsing_clamps_ends_and_rejects_malformed_specs() {
    assert_eq!(parse_range(" bytes=0-0 ", 10), Some(0..=0));
    assert_eq!(parse_range("bytes=9-", 10), Some(9..=9));
    assert_eq!(parse_range("bytes=10-", 10), None);
    assert_eq!(parse_range("bytes=5-500", 10), Some(5..=9));
    assert_eq!(parse_range("bytes=2-4, 6-8", 10), Some(2..=4));
    assert_eq!(parse_range("bytes=-", 10), None);
    assert_eq!(parse_range("bytes=a-4", 10), None);
    assert_eq!(parse_range("bytes=1-b", 10), None);
    assert_eq!(parse_range("bytes 0-4", 10), None);
}

#[test]
fn media_heads_are_valid_http_headers() {
    let head = media_head(
        StatusCode::PARTIAL_CONTENT,
        "video/mp4",
        1024,
        Some("bytes 0-1023/2048"),
    );

    assert!(head.starts_with("HTTP/1.1 206 Partial Content\r\n"));
    assert!(head.contains("\r\nContent-Type: video/mp4\r\n"));
    assert!(head.contains("\r\nContent-Range: bytes 0-1023/2048\r\n"));
    assert!(!head.contains("\r\n Content-Type"));
    assert!(head.ends_with("\r\n\r\n"));
}

#[test]
fn the_server_serves_a_byte_range() {
    let Some(server) = live_server(b"0123456789abcdef", "mp4") else {
        return;
    };
    let mut stream =
        TcpStream::connect(("127.0.0.1", server.port)).expect("connect to stream server");
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=4-7\r\nConnection: close\r\n\r\n",
        server.preview_path,
    );

    stream
        .write_all(request.as_bytes())
        .expect("write stream request");

    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("read stream response");
    let response = String::from_utf8_lossy(&response);

    assert!(response.starts_with("HTTP/1.1 206 Partial Content\r\n"));
    assert!(response.contains("\r\nContent-Type: video/mp4\r\n"));
    assert!(response.contains("\r\nContent-Range: bytes 4-7/16\r\n"));
    assert!(response.ends_with("4567"));
}

#[test]
fn the_server_answers_options_with_cors_preflight_headers_for_any_path() {
    let Some(server) = live_server(b"0123456789abcdef", "mp4") else {
        return;
    };
    let expected = "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, HEAD, OPTIONS\r\nAccess-Control-Allow-Headers: Range\r\nAccess-Control-Max-Age: 86400\r\nConnection: close\r\n\r\n";

    for path in [server.preview_path.as_str(), "/media/wrong-token/x", "/"] {
        assert_eq!(
            exchange(
                server.port,
                &format!("OPTIONS {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            ),
            expected,
            "{path}"
        );
    }
}

#[test]
fn the_server_refuses_other_methods_before_checking_the_token() {
    let Some(server) = live_server(b"0123456789abcdef", "mp4") else {
        return;
    };
    let expected = "HTTP/1.1 405 Method Not Allowed\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 18\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\nMethod not allowed";

    for (method, path) in [
        ("POST", server.preview_path.as_str()),
        ("PUT", "/media/wrong-token/x"),
        ("DELETE", server.preview_path.as_str()),
        ("get", server.preview_path.as_str()),
    ] {
        assert_eq!(
            exchange(
                server.port,
                &format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            ),
            expected,
            "{method} {path}"
        );
    }
}

#[test]
fn the_server_answers_404_for_bad_tokens_and_unknown_ids() {
    let Some(server) = live_server(b"0123456789abcdef", "mp4") else {
        return;
    };
    let token = &server.token;
    let id = server.preview_path.split('/').nth(3).expect("file id");

    for path in [
        format!("/media/{}/{id}/preview.mp4", "x".repeat(32)),
        format!("/media/{token}/{}/preview.mp4", "z".repeat(32)),
        format!("/media/{token}/bad-id/preview.mp4"),
        format!("/media/{token}/"),
        format!("/media/{token}"),
        format!("/other/{token}/{id}/preview.mp4"),
        "/".to_string(),
    ] {
        assert_eq!(
            exchange(
                server.port,
                &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            ),
            NOT_FOUND_RESPONSE,
            "{path}"
        );
    }
}

#[test]
fn the_server_answers_400_for_an_unparseable_request() {
    let Some(server) = live_server(b"0123456789abcdef", "mp4") else {
        return;
    };
    let expected = "HTTP/1.1 400 Bad Request\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 11\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\nBad request";

    for request in ["", "\r\n\r\n", "GET\r\n\r\n"] {
        assert_eq!(exchange(server.port, request), expected, "{request:?}");
    }
}

#[test]
fn the_server_serves_whole_files_and_head_requests_and_ignores_the_path_tail() {
    let Some(server) = live_server(b"0123456789abcdef", "mp4") else {
        return;
    };
    let head = media_head(StatusCode::OK, "video/mp4", 16, None);
    let full = format!("{head}0123456789abcdef");
    let token = &server.token;
    let id = server.preview_path.split('/').nth(3).expect("file id");

    assert_eq!(
        exchange(
            server.port,
            &format!("GET {} HTTP/1.1\r\n\r\n", server.preview_path)
        ),
        full
    );
    assert_eq!(
        exchange(
            server.port,
            &format!("GET {}?t=1&x=2 HTTP/1.1\r\n\r\n", server.preview_path)
        ),
        full
    );
    assert_eq!(
        exchange(
            server.port,
            &format!("GET /media/{token}/{id} HTTP/1.1\r\n\r\n")
        ),
        full
    );
    assert_eq!(
        exchange(
            server.port,
            &format!("GET /media/{token}/{id}/other.name HTTP/1.1\r\n\r\n")
        ),
        full
    );
    assert_eq!(
        exchange(
            server.port,
            &format!("HEAD {} HTTP/1.1\r\n\r\n", server.preview_path)
        ),
        head
    );
}

#[test]
fn the_server_answers_ranges_and_416_for_unsatisfiable_ones() {
    let Some(server) = live_server(b"0123456789abcdef", "mp3") else {
        return;
    };
    let request = |range: &str| {
        exchange(
            server.port,
            &format!("GET {} HTTP/1.1\r\n{range}\r\n\r\n", server.preview_path),
        )
    };
    let partial = |length: u64, range: &str, body: &str| {
        format!(
            "{}{body}",
            media_head(
                StatusCode::PARTIAL_CONTENT,
                "audio/mpeg",
                length,
                Some(range)
            )
        )
    };
    let unsatisfiable = "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nContent-Range: bytes */16\r\nAccept-Ranges: bytes\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n";

    assert_eq!(
        request("Range: bytes=10-"),
        partial(6, "bytes 10-15/16", "abcdef")
    );
    assert_eq!(
        request("range:bytes=0-3,8-9"),
        partial(4, "bytes 0-3/16", "0123")
    );
    assert_eq!(
        request("Range: bytes=-2"),
        partial(2, "bytes 14-15/16", "ef")
    );
    assert_eq!(
        request("Range: bytes=12-99"),
        partial(4, "bytes 12-15/16", "cdef")
    );
    assert_eq!(request("Range: bytes=100-200"), unsatisfiable);
    assert_eq!(request("Range: items=0-1"), unsatisfiable);
    assert_eq!(request("Range: bytes=-0"), unsatisfiable);
    assert_eq!(request("Range: garbage"), unsatisfiable);
    assert_eq!(
        exchange(
            server.port,
            &format!(
                "HEAD {} HTTP/1.1\r\nRange: bytes=4-7\r\n\r\n",
                server.preview_path
            )
        ),
        partial(4, "bytes 4-7/16", "")
    );
}

#[test]
fn the_server_answers_an_empty_file_with_200_even_for_a_range() {
    let Some(server) = live_server(b"", "png") else {
        return;
    };

    assert_eq!(
        exchange(
            server.port,
            &format!(
                "GET {} HTTP/1.1\r\nRange: bytes=0-10\r\n\r\n",
                server.preview_path
            )
        ),
        media_head(StatusCode::OK, "application/octet-stream", 0, None)
    );
}
