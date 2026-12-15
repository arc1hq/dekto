use std::fmt::Write as _;

use dekto_core::http::{Header, HeaderList, HeaderName, HeaderValue, HttpUrl};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::*;

/// RFC 6455 §1.3's example: the nonce `the sample nonce`, its key and the accept value.
const NONCE: [u8; 16] = *b"the sample nonce";
const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";
const ACCEPT: &str = "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

fn request(url: &str, protocols: &[&str], headers: &[(&str, &str)]) -> SocketRequest {
    let mut list = HeaderList::new();
    for (name, value) in headers {
        list.push(Header {
            name: HeaderName::new(name).unwrap(),
            value: HeaderValue::new(value.as_bytes()).unwrap(),
        })
        .unwrap();
    }
    SocketRequest::new(
        HttpUrl::new(url.to_owned()).unwrap(),
        offered(protocols),
        list,
    )
}

fn offered(protocols: &[&str]) -> Subprotocols {
    Subprotocols::new(protocols.iter().copied()).unwrap()
}

/// The head sent for a request, as text.
fn head(url: &str, protocols: &[&str], headers: &[(&str, &str)]) -> String {
    let request = request(url, protocols, headers);
    let url = Url::parse(request.url().as_str()).unwrap();
    let head = request_head(&url, &request, &HandshakeKey::new(NONCE)).unwrap();
    String::from_utf8(head).unwrap()
}

/// An accepted answer.
#[derive(Debug, PartialEq, Eq)]
struct Agreed {
    protocol: Option<String>,
    /// The bytes after its head.
    left: Vec<u8>,
}

/// What an answer that arrives in `pieces` comes to; `None` when its head does not end.
fn read_pieces<'bytes>(
    protocols: &[&str],
    pieces: impl IntoIterator<Item = &'bytes [u8]>,
) -> Result<Option<Agreed>, HttpError> {
    let mut answer = Answer::new(&HandshakeKey::new(NONCE), offered(protocols));
    let mut pieces = pieces.into_iter();
    while let Some(mut input) = pieces.next() {
        match answer.read(&mut input)? {
            Reading::More(more) => {
                assert_eq!(input, [], "More means that all of the input was read");
                answer = more;
            }
            Reading::Accepted(protocol) => {
                let left = [input, &pieces.collect::<Vec<_>>().concat()].concat();
                return Ok(Some(Agreed { protocol, left }));
            }
        }
    }
    Ok(None)
}

/// The subprotocol an answer that arrives at once agrees to.
fn read(protocols: &[&str], answer: &str) -> Result<Option<String>, HttpError> {
    let read = read_pieces(protocols, [answer.as_bytes()])?;
    let agreed = read.expect("the head ends");
    assert_eq!(agreed.left, []);
    Ok(agreed.protocol)
}

/// A 101 with `headers`, one per line.
fn answer(headers: &[&str]) -> String {
    let mut answer = "HTTP/1.1 101 Switching Protocols\r\n".to_owned();
    for header in headers {
        write!(answer, "{header}\r\n").unwrap();
    }
    answer + "\r\n"
}

const UPGRADE: &str = "Upgrade: websocket";
const CONNECTION: &str = "Connection: Upgrade";
const ACCEPTED: &str = "Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=";

#[test]
fn rfc_1_3_the_example_key_gives_the_example_accept_value() {
    let key = HandshakeKey::new(NONCE);
    assert_eq!(key.0, KEY);
    assert_eq!(key.accept(), ACCEPT);
}

#[test]
fn rfc_4_1_the_request_head_byte_for_byte() {
    assert_eq!(
        head(
            "wss://chat.example.com/room/1?lang=en#part",
            &["chat", "superchat"],
            &[("Authorization", "Bearer key"), ("Cookie", "")],
        ),
        format!(
            "GET /room/1?lang=en HTTP/1.1\r\n\
             Host: chat.example.com\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: {KEY}\r\n\
             Sec-WebSocket-Protocol: chat, superchat\r\n\
             User-Agent: {USER_AGENT}\r\n\
             authorization: Bearer key\r\n\
             cookie: \r\n\
             \r\n"
        )
    );
}

/// The policy judges the URL as http or https, so the head is the same under either name,
/// and a scheme's own port is not written (§4.1 points 4 and 5).
#[test]
fn rfc_4_1_the_host_has_its_port_only_when_it_is_not_the_schemes() {
    for (url, host) in [
        ("wss://example.com", "example.com"),
        ("wss://example.com:443/", "example.com"),
        ("https://example.com:443/", "example.com"),
        ("wss://example.com:80/", "example.com:80"),
        ("ws://localhost:80/", "localhost"),
        ("ws://127.0.0.1:8080/", "127.0.0.1:8080"),
        ("http://[::1]:8080/", "[::1]:8080"),
        ("wss://bücher.example/", "xn--bcher-kva.example"),
        ("wss://user:secret@example.com/", "example.com"),
    ] {
        let head = head(url, &[], &[]);
        let expected = format!("GET / HTTP/1.1\r\nHost: {host}\r\n");
        assert!(head.starts_with(&expected), "{url}: {head}");
        assert!(!head.contains("secret"));
        assert!(!head.contains("Sec-WebSocket-Protocol"));
        assert!(!head.contains("Origin"));
    }
}

/// Nothing an app passes can add a line of its own or change one of the handshake's.
#[test]
fn an_app_cannot_write_into_the_head() {
    let head = head(
        "wss://example.com/a b\r\nx: 1\t/\u{0}é?q=1 HTTP/1.1\r\nEvil: 1",
        &["chat"],
        &[
            ("Host", "elsewhere"),
            ("Sec-WebSocket-Key", "mine"),
            ("Sec-WebSocket-Extensions", "permessage-deflate"),
            ("User-Agent", "App/1"),
        ],
    );
    let lines: Vec<&str> = head.split("\r\n").collect();
    assert_eq!(
        lines,
        [
            "GET /a%20bx:%201/%00%C3%A9?q=1%20HTTP/1.1Evil:%201 HTTP/1.1",
            "Host: example.com",
            "Upgrade: websocket",
            "Connection: Upgrade",
            "Sec-WebSocket-Version: 13",
            &format!("Sec-WebSocket-Key: {KEY}"),
            "Sec-WebSocket-Protocol: chat",
            "user-agent: App/1",
            "",
            "",
        ]
    );
}

#[test]
fn a_url_without_a_host_has_no_head() {
    let url = Url::parse("mailto:someone").unwrap();
    let request = request("mailto:someone", &[], &[]);
    assert_eq!(
        request_head(&url, &request, &HandshakeKey::new(NONCE)),
        Err(HttpError::InvalidArgument)
    );
}

/// What §4.1 accepts, which is wider than the words most servers send.
#[test]
fn rfc_4_1_a_valid_101_is_accepted() {
    for (headers, why) in [
        (vec![UPGRADE, CONNECTION, ACCEPTED], "as usual"),
        (
            vec!["upgrade:WebSocket", "CONNECTION: upgrade ", ACCEPTED],
            "letter case and spaces",
        ),
        (
            vec![UPGRADE, "Connection: keep-alive, Upgrade", ACCEPTED],
            "a list of options",
        ),
        (
            vec![
                UPGRADE,
                "Connection: keep-alive",
                "Connection: ,Upgrade\t,",
                ACCEPTED,
            ],
            "a list over two lines",
        ),
        (
            // WPT handlers/simple_handshake_wsh.py.
            vec![
                CONNECTION,
                UPGRADE,
                "Set-Cookie: ws_test=test",
                "Sec-WebSocket-Origin: x",
                ACCEPTED,
            ],
            "headers that say nothing to the handshake",
        ),
    ] {
        assert_eq!(read(&[], &answer(&headers)), Ok(None), "{why}");
    }
}

/// WPT constructor/010 to 012: the choice is one of ours, in our spelling.
#[test]
fn rfc_4_1_the_subprotocol_is_one_that_was_offered() {
    let with = |lines: &[&str]| answer(&[&[UPGRADE, CONNECTION, ACCEPTED], lines].concat());
    let chosen = "Sec-WebSocket-Protocol: foobar";
    assert_eq!(
        read(&["other", "foobar"], &with(&[chosen])),
        Ok(Some("foobar".to_owned()))
    );
    for (protocols, lines, why) in [
        (&[][..], &[chosen][..], "none was offered"),
        (&["FOOBAR"], &[chosen], "another letter case"),
        (&["foobar"], &[], "no choice (the WebSocket standard)"),
        (&["foobar"], &["Sec-WebSocket-Protocol:"], "an empty choice"),
        (
            &["foobar"],
            &[chosen, chosen],
            "two choices (RFC 6455 §11.3.4)",
        ),
        (
            &["foobar", "other"],
            &["Sec-WebSocket-Protocol: foobar, other"],
            "a list",
        ),
    ] {
        let result = read(protocols, &with(lines));
        assert_eq!(result, Err(HttpError::Protocol), "{why}");
    }
}

#[test]
fn rfc_4_1_any_other_answer_is_refused() {
    let valid = answer(&[UPGRADE, CONNECTION, ACCEPTED]);
    let status = |line: &str| valid.replacen("HTTP/1.1 101 Switching Protocols", line, 1);
    let long_accept = format!("{ACCEPTED}=");
    for (answer, why) in [
        // WPT opening-handshake/001 and received-301-code.
        ("FOO BAR BAZ\r\n\r\n".to_owned(), "not HTTP"),
        (
            status("HTTP/1.1 301 Moved Permanently\r\nLocation: ws://localhost/"),
            "a redirect",
        ),
        (status("HTTP/1.1 200 OK"), "a status that is not 101"),
        (status("HTTP/1.1 100 Continue"), "an interim response"),
        (status("HTTP/1.0 101 Switching Protocols"), "HTTP/1.0"),
        (status("HTTP/2 101 Switching Protocols"), "HTTP/2"),
        (format!("\r\n{valid}"), "an empty line first"),
        (answer(&[CONNECTION, ACCEPTED]), "no Upgrade"),
        (
            answer(&["Upgrade: h2c", CONNECTION, ACCEPTED]),
            "another Upgrade",
        ),
        (
            answer(&["Upgrade: websocket, h2c", CONNECTION, ACCEPTED]),
            "a list of upgrades",
        ),
        (
            answer(&[UPGRADE, UPGRADE, CONNECTION, ACCEPTED]),
            "Upgrade twice",
        ),
        (answer(&[UPGRADE, ACCEPTED]), "no Connection"),
        (
            answer(&[UPGRADE, "Connection: keep-alive", ACCEPTED]),
            "another Connection",
        ),
        (
            answer(&[UPGRADE, "Connection: no-upgrade", ACCEPTED]),
            "an option that contains it",
        ),
        (answer(&[UPGRADE, CONNECTION]), "no accept value"),
        (
            // WPT security/001.
            answer(&[
                UPGRADE,
                CONNECTION,
                "Sec-WebSocket-Accept: thisisawrongacceptkey",
            ]),
            "a wrong accept value",
        ),
        (
            answer(&[UPGRADE, CONNECTION, &ACCEPTED.to_ascii_lowercase()]),
            "the accept value in another letter case",
        ),
        (
            answer(&[UPGRADE, CONNECTION, &long_accept]),
            "more than the accept value",
        ),
        (
            answer(&[UPGRADE, CONNECTION, ACCEPTED, ACCEPTED]),
            "the accept value twice (RFC 6455 §11.3.3)",
        ),
        (
            answer(&[
                UPGRADE,
                CONNECTION,
                ACCEPTED,
                "Sec-WebSocket-Extensions: permessage-deflate",
            ]),
            "an extension nobody offered",
        ),
        (
            answer(&[UPGRADE, CONNECTION, ACCEPTED, "X : y"]),
            "a space in a name",
        ),
        (
            answer(&[UPGRADE, CONNECTION, ACCEPTED, "X: y", " folded"]),
            "a folded line",
        ),
        (
            answer(&[UPGRADE, CONNECTION, ACCEPTED, "X: \u{0}"]),
            "a NUL",
        ),
    ] {
        assert_eq!(read(&[], &answer), Err(HttpError::Protocol), "{why}");
    }
}

#[test]
fn a_head_is_held_to_its_bytes_and_its_headers() {
    let many = |count: usize| {
        let mut headers = vec![UPGRADE, CONNECTION, ACCEPTED];
        headers.resize(count, "X: y");
        answer(&headers)
    };
    assert_eq!(read(&[], &many(MAX_REQUEST_HEADERS)), Ok(None));
    assert_eq!(
        read(&[], &many(MAX_REQUEST_HEADERS + 1)),
        Err(HttpError::Protocol)
    );

    let sized = |bytes: usize| {
        let shortest = answer(&[UPGRADE, CONNECTION, ACCEPTED, "X: "]).len();
        let padding = format!("X: {}", "y".repeat(bytes - shortest));
        let answer = answer(&[UPGRADE, CONNECTION, ACCEPTED, &padding]);
        assert_eq!(answer.len(), bytes);
        answer
    };
    assert_eq!(read(&[], &sized(MAX_RESPONSE_HEAD_BYTES)), Ok(None));
    assert_eq!(
        read(&[], &sized(MAX_RESPONSE_HEAD_BYTES + 1)),
        Err(HttpError::Protocol)
    );
    // A line that never ends is refused once it is over the limit, and not kept until then.
    let endless = vec![b'y'; MAX_RESPONSE_HEAD_BYTES];
    assert_eq!(read_pieces(&[], [&endless[..]]), Ok(None));
    assert_eq!(
        read_pieces(&[], [&endless[..], b"y"]),
        Err(HttpError::Protocol)
    );
}

/// WPT opening-handshake/005: the first frame can come in the same packet as the head.
#[test]
fn the_bytes_after_the_head_are_left_for_the_frames() {
    let head = answer(&[UPGRADE, CONNECTION, ACCEPTED]);
    let frames = b"\x88\x06\x03\xE9PASS";
    let packet = [head.as_bytes(), frames].concat();
    let agreed = || {
        Ok(Some(Agreed {
            protocol: None,
            left: frames.to_vec(),
        }))
    };
    assert_eq!(read_pieces(&[], [&packet[..]]), agreed());
    // Line feeds alone end lines too, as for every HTTP response here.
    let bare = [head.replace("\r\n", "\n").as_bytes(), frames].concat();
    assert_eq!(read_pieces(&[], [&bare[..]]), agreed());
}

/// Heads near the rules' edges, followed by some bytes.
fn suspect_answer() -> impl Strategy<Value = Vec<u8>> {
    let line = prop::sample::select(vec![
        UPGRADE,
        CONNECTION,
        ACCEPTED,
        "Sec-WebSocket-Protocol: chat",
        "Set-Cookie: a=b",
        "\r",
        "no colon",
        "",
    ]);
    (
        prop::bool::weighted(0.9),
        prop::collection::vec(line, 0..5),
        prop::collection::vec(any::<u8>(), 0..20),
        prop::option::weighted(0.2, (any::<prop::sample::Index>(), any::<u8>())),
    )
        .prop_map(|(valid, lines, after, change)| {
            let mut headers = vec![];
            if valid {
                headers.extend([
                    UPGRADE,
                    CONNECTION,
                    ACCEPTED,
                    "Sec-WebSocket-Protocol: chat",
                ]);
            }
            headers.extend(lines);
            let mut bytes = [answer(&headers).as_bytes(), &after].concat();
            if let Some((place, byte)) = change {
                let place = place.index(bytes.len());
                bytes[place] = byte;
            }
            bytes
        })
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1000,
        rng_seed: RngSeed::Fixed(0x7773_3133),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// How an answer was split on the way changes nothing, and no bytes panic.
    #[test]
    fn any_split_of_an_answer_is_read_the_same(
        bytes in prop_oneof![
            suspect_answer(),
            prop::collection::vec(any::<u8>(), 0..300),
            prop::collection::vec(prop::sample::select(b"\r\n\rH: ".to_vec()), 0..40),
        ],
        size in 1_usize..40,
    ) {
        prop_assert_eq!(
            read_pieces(&["chat"], bytes.chunks(size)),
            read_pieces(&["chat"], [&bytes[..]])
        );
    }
}
