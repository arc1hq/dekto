//! dekto-updates refuses any response with a `Content-Encoding` other than `identity`, so
//! it must see that header and the bytes as sent. Cargo unifies ureq's features across
//! every crate that depends on it, so if this crate (or any other) turned on ureq's `gzip`
//! or `brotli` feature, ureq would inflate such bodies itself and strip both headers for
//! dekto-updates too, with nothing in its own tests noticing: they use a fake transport.
//! This test runs a bare ureq agent from the same build and fails if ureq decodes anything.

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;

use crate::testing::{Reply, Server};

#[test]
fn ureq_itself_decodes_no_content_encoding() {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(b"compressed").unwrap();
    let compressed = encoder.finish().unwrap();
    let length = compressed.len().to_string();
    let sent = compressed.clone();
    let server =
        Server::start(move |_| Reply::new("200 OK", &[("Content-Encoding", "gzip")], &sent))
            .unwrap();

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = agent.get(&server.url("/")).call().unwrap();
    let headers = response.headers();
    assert_eq!(
        headers
            .get(ureq::http::header::CONTENT_ENCODING)
            .map(ureq::http::HeaderValue::as_bytes),
        Some(&b"gzip"[..])
    );
    assert_eq!(
        headers
            .get(ureq::http::header::CONTENT_LENGTH)
            .map(ureq::http::HeaderValue::as_bytes),
        Some(length.as_bytes())
    );
    assert_eq!(response.body_mut().read_to_vec().unwrap(), compressed);
    // ureq offers no encoding of its own either.
    assert_eq!(server.requests()[0].header("accept-encoding"), None);
}
