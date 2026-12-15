//! Bodies: gzip inflated under the cap, the cap on the wire with and without a
//! `Content-Length`, and bodies that break off.

use std::io::Write;

use dekto_core::http::MAX_RESPONSE_BYTES;
use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;
use crate::testing::{Reply, Server};

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// A server answering every request with `body` under these headers.
fn serving(headers: &'static [(&'static str, &'static str)], body: Vec<u8>) -> Server {
    Server::start(move |_| Reply::new("200 OK", headers, &body)).unwrap()
}

#[test]
fn a_gzip_body_is_inflated_and_its_headers_stay_visible() {
    let text = b"hello hello hello hello".repeat(100);
    let compressed = gzip(&text);
    let length = compressed.len();
    let server = serving(&[("Content-Encoding", "gzip")], compressed);
    let response = run(&get(&server.url("/"))).unwrap();
    assert_eq!(response.body.as_bytes(), text);
    assert_eq!(
        header_lines(&response),
        [
            "content-encoding: gzip".to_owned(),
            format!("content-length: {length}"),
            "connection: close".to_owned(),
        ]
    );
}

#[test]
fn gzip_is_recognised_in_any_case_and_as_x_gzip() {
    for encoding in ["GZIP", "x-gzip", " gzip "] {
        let server = Server::start(move |_| {
            Reply::new("200 OK", &[("Content-Encoding", encoding)], &gzip(b"abc"))
        })
        .unwrap();
        assert_eq!(
            run(&get(&server.url("/"))).unwrap().body.as_bytes(),
            b"abc",
            "{encoding}"
        );
    }
}

#[test]
fn a_body_without_gzip_is_returned_as_sent() {
    let compressed = gzip(b"abc");
    for headers in [
        &[][..],
        &[("Content-Encoding", "identity")][..],
        &[("Content-Encoding", "br")][..],
        &[("Content-Encoding", "gzip, br")][..],
        &[("Content-Encoding", "gzip"), ("Content-Encoding", "gzip")][..],
    ] {
        let server = serving(headers, compressed.clone());
        let response = run(&get(&server.url("/"))).unwrap();
        assert_eq!(response.body.as_bytes(), compressed, "{headers:?}");
    }
}

#[test]
fn an_empty_gzip_body_is_empty() {
    let server = serving(&[("Content-Encoding", "gzip")], Vec::new());
    assert!(
        run(&get(&server.url("/")))
            .unwrap()
            .body
            .as_bytes()
            .is_empty()
    );
}

#[test]
fn a_gzip_body_that_inflates_to_exactly_the_cap_is_kept() {
    let server = serving(
        &[("Content-Encoding", "gzip")],
        gzip(&vec![0; MAX_RESPONSE_BYTES]),
    );
    let response = run(&get(&server.url("/"))).unwrap();
    assert_eq!(response.body.as_bytes().len(), MAX_RESPONSE_BYTES);
}

#[test]
fn a_gzip_bomb_is_too_large() {
    let bomb = gzip(&vec![0; MAX_RESPONSE_BYTES + 1]);
    assert!(bomb.len() < 64 * 1024, "{}", bomb.len());
    let server = serving(&[("Content-Encoding", "gzip")], bomb);
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::TooLarge));
}

#[test]
fn truncated_or_corrupt_gzip_is_a_protocol_error() {
    let compressed = gzip(&b"0123456789".repeat(1000));
    let truncated = compressed[..compressed.len() / 2].to_vec();
    let mut corrupt = compressed.clone();
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0xff;
    for (case, body) in [
        ("truncated", truncated),
        ("bad trailer", corrupt),
        ("not gzip", b"plain text".to_vec()),
    ] {
        let server = serving(&[("Content-Encoding", "gzip")], body);
        assert_eq!(
            run(&get(&server.url("/"))),
            Err(HttpError::Protocol),
            "{case}"
        );
    }
}

#[test]
fn a_body_of_exactly_the_cap_is_kept_with_or_without_a_length() {
    let server = serving(&[], vec![7; MAX_RESPONSE_BYTES]);
    assert_eq!(
        run(&get(&server.url("/"))).unwrap().body.as_bytes().len(),
        MAX_RESPONSE_BYTES
    );
    let server = Server::start(|_| {
        let mut reply = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        reply.resize(reply.len() + MAX_RESPONSE_BYTES, 7);
        Reply::Raw(reply)
    })
    .unwrap();
    assert_eq!(
        run(&get(&server.url("/"))).unwrap().body.as_bytes().len(),
        MAX_RESPONSE_BYTES
    );
}

#[test]
fn an_announced_length_over_the_cap_fails_before_any_body_is_read() {
    // The server sends the head and then nothing: reading even one byte of the body would
    // end in a timeout instead.
    let server = Server::start(|_| {
        Reply::Stall(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                MAX_RESPONSE_BYTES + 1
            )
            .into_bytes(),
        )
    })
    .unwrap();
    let result = execute(&get(&server.url("/")), &Cancel::new(), &impatient());
    assert_eq!(result, Err(HttpError::TooLarge));
}

#[test]
fn a_body_over_the_cap_without_a_length_is_too_large() {
    let close_delimited = Server::start(|_| {
        let mut reply = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        reply.resize(reply.len() + MAX_RESPONSE_BYTES + 1, 7);
        Reply::Raw(reply)
    })
    .unwrap();
    assert_eq!(
        run(&get(&close_delimited.url("/"))),
        Err(HttpError::TooLarge)
    );

    let chunked = Server::start(|_| {
        let chunk = vec![b'x'; 1 << 20];
        let mut reply =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..=MAX_RESPONSE_BYTES >> 20 {
            reply.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
            reply.extend_from_slice(&chunk);
            reply.extend_from_slice(b"\r\n");
        }
        reply.extend_from_slice(b"0\r\n\r\n");
        Reply::Raw(reply)
    })
    .unwrap();
    assert_eq!(run(&get(&chunked.url("/"))), Err(HttpError::TooLarge));
}

#[test]
fn a_connection_that_ends_before_the_body_does_is_broken_and_no_malformed_response() {
    let cut: [&[u8]; 4] = [
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n",
        // In the middle of a chunk, and between two.
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\na\r\nabc",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
    ];
    for (reply, error) in cut
        .map(|reply| (reply, HttpError::Broken))
        .into_iter()
        .chain([(
            // The server goes on, with what is no chunk.
            &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nno chunk\r\n\r\n"[..],
            HttpError::Protocol,
        )])
    {
        let bytes = reply.to_vec();
        let server = Server::start(move |_| Reply::Raw(bytes.clone())).unwrap();
        assert_eq!(
            run(&get(&server.url("/"))),
            Err(error),
            "{}",
            String::from_utf8_lossy(reply)
        );
    }
}

#[test]
fn a_body_longer_than_its_length_is_cut_at_the_length() {
    let server = Server::start(|_| {
        Reply::Raw(
            b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabcdef".to_vec(),
        )
    })
    .unwrap();
    assert_eq!(run(&get(&server.url("/"))).unwrap().body.as_bytes(), b"abc");
}
