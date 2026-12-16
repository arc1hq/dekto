use super::*;
use crate::http::{Header, HeaderName, HeaderValue};

fn headers(entries: &[(&str, &str)]) -> HeaderList {
    let mut list = HeaderList::new();
    for (name, value) in entries {
        list.push(Header {
            name: HeaderName::new(name).unwrap(),
            value: HeaderValue::new(value.as_bytes()).unwrap(),
        })
        .unwrap();
    }
    list
}

fn refused<'name>(names: impl IntoIterator<Item = &'name str>) -> bool {
    Subprotocols::new(names) == Err(HttpError::InvalidArgument)
}

#[test]
fn limits_are_pinned() {
    assert_eq!(MAX_SOCKETS, 16);
    assert_eq!(MAX_MESSAGE_BYTES, 16 * 1024 * 1024);
    assert_eq!(MAX_UNTAKEN_MESSAGES, 256);
    assert_eq!(MAX_UNTAKEN_MESSAGE_BYTES, 1024 * 1024);
    assert_eq!(MAX_SEND_QUEUE_BYTES, 16 * 1024 * 1024);
    assert_eq!(MAX_PROTOCOLS, 16);
    assert_eq!(MAX_PROTOCOL_BYTES, 1024);
    assert_eq!(MAX_CLOSE_REASON_BYTES, 123);
    assert_eq!(PING_AFTER, Duration::from_secs(30));
    assert_eq!(PONG_WAIT, Duration::from_secs(30));
    assert_eq!(CLOSE_WAIT, Duration::from_secs(5));
}

#[test]
fn subprotocols_keep_their_order_and_case() {
    let protocols = Subprotocols::new(["chat.v2", "Chat"]).unwrap();
    assert_eq!(protocols.iter().collect::<Vec<_>>(), ["chat.v2", "Chat"]);
    assert!(!protocols.is_empty());
    assert!(Subprotocols::new([]).unwrap().is_empty());
}

/// WPT Create-protocols-repeated and Create-protocols-repeated-case-insensitive.
#[test]
fn a_repeated_subprotocol_is_refused_in_any_letter_case() {
    assert!(refused(["echo", "echo"]));
    assert!(refused(["echo", "eCho"]));
    assert!(refused(["a", "b", "A"]));
}

/// WPT constructor/004 and 007, Create-protocol-with-space, Create-asciiSep-protocol-string
/// and Create-nonAscii-protocol-string; RFC 6455 §4.1 asks for tokens. A CR, LF or comma
/// here would let an app's value write more of the request head than one name.
#[test]
fn a_subprotocol_that_is_not_a_token_is_refused() {
    assert!(refused([""]));
    for code in (0..=0x20).chain(0x7F..0x100) {
        let name = format!("a{}b", char::from_u32(code).unwrap());
        assert!(refused([name.as_str()]), "{code:#x}");
    }
    for separator in "()<>@,;:\\\"/[]?={}".chars() {
        let name = format!("a{separator}b");
        assert!(refused([name.as_str()]), "{separator}");
    }
}

#[test]
fn subprotocols_are_held_to_their_count_and_bytes() {
    let names: Vec<String> = (0..=MAX_PROTOCOLS)
        .map(|index| format!("p{index}"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    assert!(Subprotocols::new(names[..MAX_PROTOCOLS].iter().copied()).is_ok());
    assert!(refused(names.iter().copied()));

    let half = MAX_PROTOCOL_BYTES / 2;
    let (first, second) = ("a".repeat(half), "b".repeat(half));
    assert!(Subprotocols::new([first.as_str(), second.as_str()]).is_ok());
    assert!(refused([first.as_str(), second.as_str(), "c"]));
}

/// The app's headers follow fetch's rules, and the handshake's own are not the app's to set,
/// however it spells them.
#[test]
fn a_request_drops_the_headers_the_client_owns() {
    let request = SocketRequest::new(
        HttpUrl::new("wss://example.com/".to_owned()).unwrap(),
        Subprotocols::default(),
        headers(&[
            ("Authorization", "Bearer key"),
            ("Host", "elsewhere"),
            ("Connection", "close"),
            ("UPGRADE", "h2c"),
            ("Content-Length", "5"),
            ("Sec-WebSocket-Key", "mine"),
            ("sec-websocket-accept", "mine"),
            ("SEC-WebSocket-PROTOCOL", "mine"),
            ("Sec-WebSocket-Version", "8"),
            ("Sec-WebSocket-Extensions", "permessage-deflate"),
            ("X-Sec-WebSocket-Key", "kept"),
            ("Origin", "https://example.com"),
        ]),
    );
    let names: Vec<&str> = request
        .headers()
        .iter()
        .map(|header| header.name.as_str())
        .collect();
    assert_eq!(names, ["authorization", "x-sec-websocket-key", "origin"]);
}

#[test]
fn a_message_holds_at_most_its_limit() {
    let data = |bytes| MessageData::Binary(vec![0; bytes]);
    assert!(SocketMessage::new(data(MAX_MESSAGE_BYTES)).is_ok());
    assert_eq!(
        SocketMessage::new(data(MAX_MESSAGE_BYTES + 1)),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        SocketMessage::check_len(MAX_MESSAGE_BYTES + 1),
        Err(HttpError::TooLarge)
    );
    let text = SocketMessage::new(MessageData::Text("é".to_owned())).unwrap();
    assert_eq!(text.data().as_bytes(), [0xC3, 0xA9]);
    assert_eq!(text.into_data(), MessageData::Text("é".to_owned()));
}

/// RFC 6455 §7.4: every code a close frame may hold, and none of the others.
#[test]
fn a_servers_close_code_is_one_a_frame_may_hold() {
    for code in 0..=u16::MAX {
        let allowed = matches!(code, 1000..=1003 | 1007..=1014) || (3000..5000).contains(&code);
        assert_eq!(
            CloseCode::from_server(code).map(CloseCode::get),
            if allowed {
                Ok(code)
            } else {
                Err(HttpError::Protocol)
            },
            "{code}"
        );
    }
    for code in [
        CloseCode::NORMAL,
        CloseCode::GOING_AWAY,
        CloseCode::PROTOCOL_ERROR,
        CloseCode::INVALID_DATA,
        CloseCode::TOO_BIG,
    ] {
        assert_eq!(CloseCode::from_server(code.get()), Ok(code));
    }
}

/// WPT close-invalid, Close-2999-reason, Close-3000-verify-code and Close-4999-reason.
#[test]
fn an_app_closes_with_1000_or_3000_to_4999() {
    for code in [1000, 3000, 4999] {
        assert_eq!(CloseCode::from_app(code).map(CloseCode::get), Ok(code));
    }
    for code in [0, 500, 999, 1001, 1005, 1006, 1011, 2999, 5000, u16::MAX] {
        assert_eq!(
            CloseCode::from_app(code),
            Err(HttpError::InvalidArgument),
            "{code}"
        );
    }
}

/// WPT Close-Reason-124Bytes. The limit counts UTF-8 bytes, not characters.
#[test]
fn a_close_reason_holds_at_most_123_bytes() {
    assert_eq!(
        CloseReason::new(&"0".repeat(123)).unwrap().as_str().len(),
        123
    );
    assert_eq!(CloseReason::new(&"0".repeat(124)), Err(HttpError::TooLarge));
    assert_eq!(CloseReason::new(&"é".repeat(62)), Err(HttpError::TooLarge));
}

/// The codes of the `close` event; WPT stream/tentative/remote-close has the same for its
/// "no body" and "abrupt" cases.
#[test]
fn an_end_gives_the_close_events_code_and_reason() {
    let close = SocketClose {
        code: CloseCode::from_server(4000).unwrap(),
        reason: CloseReason::new("robot").unwrap(),
    };
    let closed = SocketEnd::Closed(Some(close));
    assert_eq!((closed.code(), closed.reason()), (4000, "robot"));
    let silent = SocketEnd::Closed(None);
    assert_eq!((silent.code(), silent.reason()), (1005, ""));
    let failed = SocketEnd::Failed(HttpError::Protocol);
    assert_eq!((failed.code(), failed.reason()), (1006, ""));
}

#[test]
fn debug_shows_no_content() {
    let request = SocketRequest::new(
        HttpUrl::new("wss://example.com/secret".to_owned()).unwrap(),
        Subprotocols::default(),
        headers(&[("authorization", "secret")]),
    );
    let message = SocketMessage::new(MessageData::Text("secret".to_owned())).unwrap();
    let reason = CloseReason::new("secret").unwrap();
    for shown in [
        format!("{request:?}"),
        format!("{message:?}"),
        format!("{reason:?}"),
    ] {
        assert!(!shown.contains("secret"), "{shown}");
    }
}

/// Every failure has words of its own kind, none of them about a request.
#[test]
fn a_failure_is_told_in_the_words_of_a_socket() {
    let failures = [
        HttpError::Timeout,
        HttpError::Connect,
        HttpError::Broken,
        HttpError::Tls,
        HttpError::Certificate,
        HttpError::Protocol,
        HttpError::Redirect,
        HttpError::TooLarge,
        HttpError::Denied,
        HttpError::Busy,
        HttpError::Stopped,
        HttpError::Reentrant,
        HttpError::TokenExhausted,
        HttpError::Unavailable,
        HttpError::InvalidArgument,
        HttpError::Crashed,
    ];
    for (index, failure) in failures.into_iter().enumerate() {
        let text = failure_text(failure);
        for word in ["request", "response", "fetch", "redirect", "body"] {
            assert!(!text.contains(word), "{failure:?}: {text}");
        }
        for other in &failures[..index] {
            // Only what has one code for an app, or cannot happen to a socket, shares words.
            let shared = matches!(
                (other, failure),
                (HttpError::Connect, HttpError::Broken)
                    | (HttpError::Protocol, HttpError::Redirect)
            );
            assert_eq!(
                failure_text(*other) == text,
                shared,
                "{other:?} {failure:?}"
            );
        }
    }
}
