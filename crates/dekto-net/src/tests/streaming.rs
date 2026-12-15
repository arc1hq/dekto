//! Responses opened at their head and read piece by piece, plain and over TLS, and reads
//! that go on after the idle limit (NET-STREAM). The server sends each piece only when the
//! test releases it, so what arrived before what is decided here, never by time.

use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Instant;

use dekto_core::http::{HeadBody, MAX_REQUEST_BODY_BYTES, MAX_RESPONSE_BYTES};
use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;
use crate::Agent;
use crate::body::{BodyReader, Limits, StreamSwitch};
use crate::exchange::{Bound, follow};
use crate::testing::tls::{Reply as TlsReply, TEST_ROOT, TlsServer};
use crate::testing::{Cue, Reply, Script, Server};
use crate::transport::Deadline;

const CHUNKED: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(10);

/// `bytes` as one chunk of a chunked body.
fn chunk(bytes: &[u8]) -> Vec<u8> {
    [format!("{:x}\r\n", bytes.len()).as_bytes(), bytes, b"\r\n"].concat()
}

/// A plain server that answers its one request with `script`.
fn plain(script: &Script) -> Server {
    let script = script.clone();
    Server::start(move |_| Reply::Script(script.clone())).unwrap()
}

/// A TLS server that answers its one request with `script`.
fn tls(script: &Script) -> TlsServer {
    let script = script.clone();
    TlsServer::start(move |_| TlsReply::Script(script.clone())).unwrap()
}

/// What one read of `body` yields, as text; empty at the end.
fn next(body: &mut BodyReader<'_>) -> Result<String, HttpError> {
    let mut buffer = [0; 1024];
    let count = body.read(&mut buffer)?;
    Ok(String::from_utf8(buffer[..count].to_vec()).unwrap())
}

/// All that is left of `body`, as text.
fn rest(body: &mut BodyReader<'_>) -> Result<String, HttpError> {
    let mut text = String::new();
    loop {
        match next(body)? {
            piece if piece.is_empty() => return Ok(text),
            piece => text.push_str(&piece),
        }
    }
}

#[test]
fn the_head_arrives_before_the_body_and_each_piece_as_it_is_sent() {
    let pieces = || vec![chunk(b"one"), chunk(b"two"), b"0\r\n\r\n".to_vec()];
    let (over_http, over_tls) = (
        Script::new(CHUNKED, pieces()),
        Script::new(CHUNKED, pieces()),
    );
    let (server, tls_server) = (plain(&over_http), tls(&over_tls));
    let agent = Agent::with_test_root(&Config::default(), TEST_ROOT);
    for (url, cue) in [
        (server.url("/chat"), over_http.cue()),
        (tls_server.url("/chat"), over_tls.cue()),
    ] {
        let cancel = Cancel::new();
        // Nothing of the body is released, so waiting for any of it would time out.
        let mut response = agent.open(&get(&url), &cancel).unwrap();
        assert_eq!(response.head.status.get(), 200);
        assert_eq!(response.head.url.as_str(), url);
        assert!(!response.head.redirected);
        assert_eq!(response.head.headers.iter().count(), 1);
        assert_eq!(response.head.body, HeadBody::Follows);
        for piece in ["one", "two"] {
            assert!(cue.send_next());
            assert_eq!(next(&mut response.body), Ok(piece.to_owned()), "{url}");
        }
        assert!(cue.send_next());
        for _ in 0..2 {
            assert_eq!(next(&mut response.body), Ok(String::new()), "{url}");
        }
        assert!(!cue.send_next(), "every piece was sent");
    }
}

#[test]
fn a_followed_redirect_shows_in_the_head() {
    let server = Server::start(|request| match request.target.as_str() {
        "/old" => Reply::redirect(302, "/new"),
        _ => Reply::ok(b"here"),
    })
    .unwrap();
    let cancel = Cancel::new();
    let agent = Agent::new(&Config::default());
    let mut response = agent.open(&get(&server.url("/old")), &cancel).unwrap();
    assert!(response.head.redirected);
    assert_eq!(response.head.url.as_str(), server.url("/new"));
    assert_eq!(response.body.announced(), Some(4));
    assert_eq!(rest(&mut response.body), Ok("here".to_owned()));
}

#[test]
fn the_head_says_whether_a_body_follows() {
    for (method, head, follows, body) in [
        ("GET", "200 OK\r\nContent-Length: 2", true, "ok"),
        ("GET", "200 OK\r\nConnection: close", true, "ok"),
        ("GET", "205 Reset Content\r\nContent-Length: 2", true, "ok"),
        ("GET", "200 OK\r\nContent-Length: 0", false, ""),
        ("GET", "205 Reset Content\r\nContent-Length: 0", false, ""),
        ("GET", "204 No Content\r\nContent-Length: 2", false, ""),
        ("GET", "304 Not Modified\r\nContent-Length: 2", false, ""),
        ("HEAD", "200 OK\r\nContent-Length: 2", false, ""),
    ] {
        let server =
            Server::start(move |_| Reply::Raw(format!("HTTP/1.1 {head}\r\n\r\nok").into_bytes()))
                .unwrap();
        let cancel = Cancel::new();
        let mut response = Agent::new(&Config::default())
            .open(
                &request(method, &server.url("/"), &[], None, RedirectMode::Follow),
                &cancel,
            )
            .unwrap();
        assert_eq!(
            response.head.body,
            if follows {
                HeadBody::Follows
            } else {
                HeadBody::None
            },
            "{method} {head}"
        );
        assert_eq!(
            rest(&mut response.body).as_deref(),
            Ok(body),
            "{method} {head}"
        );
    }
}

#[test]
fn a_chunked_body_announced_empty_still_follows() {
    let server = Server::start(|_| {
        Reply::Raw(
            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n"
                .to_vec(),
        )
    })
    .unwrap();
    let cancel = Cancel::new();
    let mut response = Agent::new(&Config::default())
        .open(&get(&server.url("/")), &cancel)
        .unwrap();
    assert_eq!(response.head.body, HeadBody::Follows);
    assert_eq!(rest(&mut response.body), Ok("ok".to_owned()));
}

#[test]
fn an_announced_length_over_the_cap_opens() {
    let length = MAX_RESPONSE_BYTES + 1;
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
    let script = Script::new(head.as_bytes(), vec![b"first".to_vec()]);
    let server = plain(&script);
    let cancel = Cancel::new();
    let mut response = Agent::new(&Config::default())
        .open(&get(&server.url("/")), &cancel)
        .unwrap();
    assert_eq!(response.body.announced(), u64::try_from(length).ok());
    assert!(script.cue().send_next());
    assert_eq!(next(&mut response.body), Ok("first".to_owned()));
}

/// Gives up waiting for the network after this long at a time, in the tests that need a
/// read to time out. Connecting and receiving the head have to fit in it too.
const TICK: Duration = Duration::from_millis(500);

/// ureq's body reader with a script's cue tied to its idle timeouts: each one releases the
/// next piece, so every piece arrives only after a read has timed out waiting for it, and
/// after the read that followed took everything sent before.
struct ReleaseOnTimeout<Wire> {
    wire: Wire,
    cue: Cue,
    /// Made a stream at the first timeout, when the reader above has not seen it yet.
    switch: Option<StreamSwitch>,
}

impl<Wire: Read> Read for ReleaseOnTimeout<Wire> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let result = self.wire.read(buffer);
        if result.is_err() {
            if let Some(switch) = self.switch.take() {
                switch.stream();
            }
            // False once every piece is out: the error is then the test's result.
            let _ = self.cue.send_next();
        }
        result
    }
}

/// When a body under [`read_released_by_timeouts`] becomes a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Switched {
    BeforeReading,
    WhileTheFirstReadWaits,
    Never,
}

/// The whole body `url` answers with under `script`, opened as [`Agent::open`] opens it, on a
/// deadline that has passed by the second timeout, and read with every piece held back until a
/// read has timed out.
fn read_released_by_timeouts(
    url: &str,
    script: &Script,
    switched: Switched,
) -> Result<String, HttpError> {
    let config = Config::default()
        .with_idle_timeout(TICK)
        .with_deadline(TICK * 2);
    let agent = Agent::with_test_root(&config, TEST_ROOT);
    let cancel = Cancel::new();
    let deadline = Deadline::new(Instant::now(), config.deadline());
    let response = follow(&agent, &get(url), &cancel, &deadline, Bound::Head)?.response;
    let limits = Limits::new(&cancel, deadline, config.stream_idle_timeout());
    let switch = limits.switch();
    if switched == Switched::BeforeReading {
        switch.stream();
    }
    let wire = ReleaseOnTimeout {
        wire: response.into_body().into_reader(),
        cue: script.cue(),
        switch: (switched == Switched::WhileTheFirstReadWaits).then_some(switch),
    };
    rest(&mut BodyReader::new(wire, false, None, limits))
}

#[test]
fn a_chunked_read_goes_on_after_a_timeout_in_a_chunk_size_and_in_its_data() {
    // Read afresh after the timeout, the size would be 0 and the body would end early.
    let script = Script::new(
        CHUNKED,
        vec![
            b"1".to_vec(),
            b"0\r\nsixteen".to_vec(),
            b" letters.\r\n0\r\n\r\n".to_vec(),
        ],
    );
    let server = plain(&script);
    assert_eq!(
        read_released_by_timeouts(&server.url("/"), &script, Switched::BeforeReading),
        Ok("sixteen letters.".to_owned())
    );
}

#[test]
fn a_read_of_a_known_length_goes_on_after_a_timeout() {
    let script = Script::new(
        b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n",
        vec![b"one".to_vec(), b"two".to_vec(), b"three".to_vec()],
    );
    let server = plain(&script);
    assert_eq!(
        read_released_by_timeouts(&server.url("/"), &script, Switched::BeforeReading),
        Ok("onetwothree".to_owned())
    );
}

#[test]
fn a_read_over_tls_goes_on_after_a_timeout_inside_a_record() {
    let script = Script::new(
        CHUNKED,
        vec![chunk(b"one"), [&chunk(b"two")[..], b"0\r\n\r\n"].concat()],
    )
    .cut_after(7);
    let server = tls(&script);
    assert_eq!(
        read_released_by_timeouts(&server.url("/"), &script, Switched::BeforeReading),
        Ok("onetwo".to_owned())
    );
}

#[test]
fn a_body_made_a_stream_while_a_read_waits_outlives_that_wait() {
    for (switched, expected) in [
        (Switched::WhileTheFirstReadWaits, Ok("late".to_owned())),
        (Switched::Never, Err(HttpError::Timeout)),
    ] {
        let script = Script::new(CHUNKED, vec![[&chunk(b"late")[..], b"0\r\n\r\n"].concat()]);
        let server = plain(&script);
        assert_eq!(
            read_released_by_timeouts(&server.url("/"), &script, switched),
            expected,
            "{switched:?}"
        );
    }
}

#[test]
fn a_silent_server_ends_a_stream_at_its_idle_limit() {
    let server = Server::start(|_| Reply::Stall(CHUNKED.to_vec())).unwrap();
    let config = Config::default()
        .with_idle_timeout(TICK)
        .with_stream_idle_timeout(Duration::from_millis(1));
    let request = get(&server.url("/"));
    let read = within_hang(move || {
        let cancel = Cancel::new();
        let mut response = Agent::new(&config).open(&request, &cancel).unwrap();
        response.body.switch().stream();
        next(&mut response.body)
    });
    assert_eq!(read, Err(HttpError::Timeout));
}

/// The chunks of a gzip body flushed after each of `texts`, and the one that ends it.
fn gzip_chunks(texts: &[&str]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    let flushed = texts
        .iter()
        .map(|text| {
            encoder.write_all(text.as_bytes()).unwrap();
            encoder.flush().unwrap();
            chunk(&std::mem::take(encoder.get_mut()))
        })
        .collect();
    (flushed, chunk(&encoder.finish().unwrap()))
}

const GZIP_CHUNKED: &[u8] =
    b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\n\r\n";

#[test]
fn each_flushed_piece_of_gzip_is_inflated_as_it_arrives() {
    let texts = ["data: one\n\n", "data: two\n\n", "data: three\n\n"];
    let (mut pieces, end) = gzip_chunks(&texts);
    pieces.push([&end[..], b"0\r\n\r\n"].concat());
    let script = Script::new(GZIP_CHUNKED, pieces);
    let server = plain(&script);
    let cancel = Cancel::new();
    let mut response = Agent::new(&Config::default())
        .open(&get(&server.url("/")), &cancel)
        .unwrap();
    for text in texts {
        assert!(script.cue().send_next());
        assert_eq!(next(&mut response.body), Ok(text.to_owned()));
    }
    assert!(script.cue().send_next());
    assert_eq!(next(&mut response.body), Ok(String::new()));
}

#[test]
fn gzip_cut_off_fails_after_the_pieces_that_arrived() {
    let (pieces, _) = gzip_chunks(&["data: one\n\n"]);
    // The body ends and its gzip does not, or the connection ends.
    for (ending, error) in [
        (&b"0\r\n\r\n"[..], HttpError::Protocol),
        (b"", HttpError::Broken),
    ] {
        let script = Script::new(GZIP_CHUNKED, vec![pieces[0].clone(), ending.to_vec()]);
        let server = plain(&script);
        let cancel = Cancel::new();
        let mut response = Agent::new(&Config::default())
            .open(&get(&server.url("/")), &cancel)
            .unwrap();
        assert!(script.cue().send_next());
        assert_eq!(next(&mut response.body), Ok("data: one\n\n".to_owned()));
        assert!(script.cue().send_next());
        for _ in 0..2 {
            assert_eq!(next(&mut response.body), Err(error), "{ending:?}");
        }
    }
}

/// What `work` returns, on a thread of its own so that a limit that never ends it is a
/// failure rather than a hang.
fn within_hang<Out: Send + 'static>(work: impl FnOnce() -> Out + Send + 'static) -> Out {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        // The test has given up if nobody receives.
        let _ = sender.send(work());
    });
    receiver
        .recv_timeout(HANG)
        .expect("no limit ended the request")
}

/// What `run` fails with for `request` on a short deadline, with the idle and connect
/// limits far beyond [`HANG`]: the deadline alone has to end it.
fn deadline_failure(
    request: HttpRequest,
    run: impl FnOnce(&Agent, &HttpRequest) -> Option<HttpError> + Send + 'static,
) -> Option<HttpError> {
    let config = Config::default()
        .with_connect_timeout(HANG * 100)
        .with_idle_timeout(HANG * 100)
        .with_deadline(Duration::from_millis(200));
    within_hang(move || run(&Agent::new(&config), &request))
}

fn open_failure(agent: &Agent, request: &HttpRequest) -> Option<HttpError> {
    agent.open(request, &Cancel::new()).err()
}

/// A listener that accepts nothing: the system still completes the TCP connect, and then
/// nothing is ever read or written.
fn deaf() -> TcpListener {
    TcpListener::bind("127.0.0.1:0").unwrap()
}

#[test]
fn the_deadline_bounds_the_wait_for_the_head() {
    let server = Server::start(|_| Reply::Stall(b"HTTP/1.1 200 OK\r\n".to_vec())).unwrap();
    assert_eq!(
        deadline_failure(get(&server.url("/")), open_failure),
        Some(HttpError::Timeout)
    );
}

#[test]
fn the_deadline_bounds_the_connect_with_its_handshake() {
    let listener = deaf();
    let url = format!("https://{}/", listener.local_addr().unwrap());
    assert_eq!(
        deadline_failure(get(&url), open_failure),
        Some(HttpError::Timeout)
    );
}

#[test]
fn the_deadline_bounds_the_sending_of_the_body() {
    // More than the socket's buffers hold.
    let body = vec![0; MAX_REQUEST_BODY_BYTES];
    let listener = deaf();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let request = request("POST", &url, &[], Some(&body), RedirectMode::Follow);
    assert_eq!(
        deadline_failure(request, open_failure),
        Some(HttpError::Timeout)
    );
}

#[test]
fn the_deadline_of_a_whole_request_ends_a_read_in_the_middle_of_its_wait() {
    let server = Server::start(|_| Reply::Stall(CHUNKED.to_vec())).unwrap();
    assert_eq!(
        deadline_failure(get(&server.url("/")), |agent, request| {
            agent.execute(request, &Cancel::new()).err()
        }),
        Some(HttpError::Timeout)
    );
}

#[test]
fn a_server_dropped_while_a_script_waits_ends_it() {
    let script = Script::new(CHUNKED, vec![chunk(b"never")]);
    let over_tls = Script::new(CHUNKED, vec![chunk(b"never")]);
    let (server, tls_server) = (plain(&script), tls(&over_tls));
    let agent = Agent::with_test_root(&Config::default(), TEST_ROOT);
    let cancel = Cancel::new();
    let mut response = agent.open(&get(&server.url("/")), &cancel).unwrap();
    let mut tls_response = agent.open(&get(&tls_server.url("/")), &cancel).unwrap();
    drop(server);
    drop(tls_server);
    assert!(!script.cue().send_next());
    assert!(!over_tls.cue().send_next());
    assert_eq!(next(&mut response.body), Err(HttpError::Broken));
    assert_eq!(next(&mut tls_response.body), Err(HttpError::Broken));
}
