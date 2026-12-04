//! Each failure class, from a policy refusal before any connection to a certificate that
//! does not verify.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use dekto_core::http::MAX_RESPONSE_HEAD_BYTES;
use dekto_updates::testing::tls::{Reply as TlsReply, TlsServer};

use super::*;
use crate::testing::{Reply, Server};

#[test]
fn urls_the_policy_refuses_fail_before_connecting() {
    for url in [
        "http://192.0.2.1/",
        "http://example.com/",
        "file:///etc/passwd",
        "data:text/plain,hi",
        "https://user:secret@example.com/",
        "http://[::ffff:127.0.0.1]/",
    ] {
        // A connection to 192.0.2.1 or example.com would take the connect timeout or the
        // network; the refusal comes first.
        let result = execute(&get(url), &Cancel::new(), &impatient());
        assert_eq!(result, Err(HttpError::Denied), "{url}");
    }
    assert_eq!(run(&get("no scheme")), Err(HttpError::InvalidArgument));
}

#[test]
fn malformed_responses_are_protocol_errors() {
    let replies: [&[u8]; 8] = [
        b"HTTP/1.1 abc OK\r\nContent-Length: 0\r\n\r\n",
        b"hello\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nBad Header Line\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: x\r\n\r\n",
        b"HTTP/2 200 OK\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 600 Beyond\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nX-Control: a\x01b\r\nContent-Length: 0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nX-Delete: a\x7fb\r\nContent-Length: 0\r\n\r\n",
    ];
    for reply in replies {
        let bytes = reply.to_vec();
        let server = Server::start(move |_| Reply::Raw(bytes.clone())).unwrap();
        assert_eq!(
            run(&get(&server.url("/"))),
            Err(HttpError::Protocol),
            "{}",
            String::from_utf8_lossy(reply)
        );
    }
}

#[test]
fn a_switching_protocols_response_is_a_protocol_error() {
    let server = Server::start(|_| {
        Reply::Raw(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n".to_vec())
    })
    .unwrap();
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::Protocol));
}

#[test]
fn interim_responses_are_skipped() {
    let server = Server::start(|_| {
        Reply::Raw(
            b"HTTP/1.1 103 Early Hints\r\nLink: </a>\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"
                .to_vec(),
        )
    })
    .unwrap();
    let response = run(&get(&server.url("/"))).unwrap();
    assert_eq!(response.status.get(), 200);
    assert_eq!(response.body.as_bytes(), b"ok");
}

#[test]
fn a_head_over_its_cap_is_a_protocol_error() {
    let mut head = b"HTTP/1.1 200 OK\r\n".to_vec();
    while head.len() <= MAX_RESPONSE_HEAD_BYTES {
        head.extend_from_slice(b"X-Filler: 0123456789012345678901234567890123456789\r\n");
    }
    head.extend_from_slice(b"Content-Length: 0\r\nConnection: close\r\n\r\n");
    let server = Server::start(move |_| Reply::Raw(head.clone())).unwrap();
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::Protocol));
}

#[test]
fn more_than_128_response_headers_are_a_protocol_error() {
    // ureq-proto parses at most 128; dekto-core's list holds as many, so this pins the
    // parser's bound rather than the list's.
    let headers: Vec<(String, String)> = (0..129)
        .map(|index| (format!("X-{index}"), "v".to_owned()))
        .collect();
    let server = Server::start(move |_| {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        Reply::new("200 OK", &pairs, b"")
    })
    .unwrap();
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::Protocol));
}

#[test]
fn a_refused_connection_is_a_connect_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    assert_eq!(
        run(&get(&format!("http://{address}/"))),
        Err(HttpError::Connect)
    );
}

#[test]
fn a_server_that_closes_without_answering_is_a_connect_error() {
    let server = Server::start(|_| Reply::Raw(Vec::new())).unwrap();
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::Connect));
}

#[test]
fn silence_before_the_head_or_in_the_body_times_out() {
    for stalled in [
        &b""[..],
        b"HTTP/1.1 200 OK\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 100\r\n\r\n\x1f\x8b\x08",
    ] {
        let bytes = stalled.to_vec();
        let server = Server::start(move |_| Reply::Stall(bytes.clone())).unwrap();
        let result = execute(&get(&server.url("/")), &Cancel::new(), &impatient());
        assert_eq!(
            result,
            Err(HttpError::Timeout),
            "{}",
            String::from_utf8_lossy(stalled)
        );
    }
}

#[test]
fn the_deadline_bounds_a_request_whose_reads_never_go_idle() {
    // Each read is well within the idle limit, but the whole request is not: the deadline
    // passes first while the server holds the body open.
    let server = Server::start(|_| {
        Reply::Stall(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc".to_vec())
    })
    .unwrap();
    let config = Config::default().with_deadline(Duration::from_millis(200));
    let result = execute(&get(&server.url("/")), &Cancel::new(), &config);
    assert_eq!(result, Err(HttpError::Timeout));
}

#[test]
fn a_cancelled_request_stops_at_its_next_check() {
    let cancel = Cancel::new();
    cancel.cancel();
    let server = Server::start(|_| Reply::ok(b"")).unwrap();
    assert_eq!(
        execute(&get(&server.url("/")), &cancel, &Config::default()),
        Err(HttpError::Stopped)
    );
    assert_eq!(server.connections(), 0, "nothing was sent");

    // Cancelled while the server answers: the body and any next hop are not read.
    for reply in [Reply::ok(b"body"), Reply::redirect(302, "/next")] {
        let cancel = Arc::new(Cancel::new());
        let server = Server::start({
            let cancel = Arc::clone(&cancel);
            move |_| {
                cancel.cancel();
                reply.clone()
            }
        })
        .unwrap();
        assert_eq!(
            execute(&get(&server.url("/")), &cancel, &Config::default()),
            Err(HttpError::Stopped)
        );
        assert_eq!(server.requests().len(), 1);
    }
}

/// The production agent, so the platform verifier (`SecTrust`) refuses the test root, which
/// no keychain holds.
#[test]
fn a_certificate_the_platform_does_not_trust_is_a_certificate_error() {
    let server = TlsServer::start(|_| TlsReply::Body(b"secret".to_vec())).unwrap();
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::Certificate));
    assert!(server.heads().is_empty(), "no request was sent");
}

#[test]
fn a_server_that_does_not_speak_tls_is_a_tls_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut hello = [0_u8; 5];
        stream.read_exact(&mut hello).unwrap();
        stream
            .write_all(
                b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
    });
    assert_eq!(
        run(&get(&format!("https://{address}/"))),
        Err(HttpError::Tls)
    );
    thread.join().unwrap();
}
