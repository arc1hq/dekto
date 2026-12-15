use super::*;

fn header(name: &str, value: &str) -> Header {
    Header {
        name: HeaderName::new(name).unwrap(),
        value: HeaderValue::new(value.as_bytes()).unwrap(),
    }
}

fn names(list: &HeaderList) -> Vec<&str> {
    list.iter().map(|header| header.name.as_str()).collect()
}

fn url(text: &str) -> HttpUrl {
    HttpUrl::new(text.to_owned()).unwrap()
}

fn body(bytes: &[u8]) -> RequestBody {
    RequestBody::new(bytes.to_vec()).unwrap()
}

/// Every variant, through a match that stops compiling when one is added.
fn every_error() -> Vec<HttpError> {
    let all = [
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
    for error in all {
        match error {
            HttpError::Timeout
            | HttpError::Connect
            | HttpError::Broken
            | HttpError::Tls
            | HttpError::Certificate
            | HttpError::Protocol
            | HttpError::Redirect
            | HttpError::TooLarge
            | HttpError::Denied
            | HttpError::Busy
            | HttpError::Stopped
            | HttpError::Reentrant
            | HttpError::TokenExhausted
            | HttpError::Unavailable
            | HttpError::InvalidArgument
            | HttpError::Crashed => {}
        }
    }
    all.to_vec()
}

#[test]
fn limits_are_pinned() {
    assert_eq!(MAX_URL_BYTES, 32_768);
    assert_eq!(MAX_METHOD_BYTES, 64);
    assert_eq!(MAX_REQUEST_HEADERS, 128);
    assert_eq!(MAX_REQUEST_HEADER_BYTES, 65_536);
    assert_eq!(MAX_RESPONSE_HEAD_BYTES, 65_536);
    assert_eq!(MAX_REQUEST_BODY_BYTES, 16 * 1024 * 1024);
    assert_eq!(MAX_RESPONSE_BYTES, 16 * 1024 * 1024);
    assert_eq!(MAX_REQUEST_BYTES_IN_FLIGHT, 32 * 1024 * 1024);
    assert_eq!(MAX_UNTAKEN_BYTES, 32 * 1024 * 1024);
    assert_eq!(MAX_IN_FLIGHT, 256);
    assert_eq!(MAX_REDIRECTS, 20);
    assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(15));
    assert_eq!(IDLE_TIMEOUT, Duration::from_secs(60));
    assert_eq!(REQUEST_DEADLINE, Duration::from_secs(300));
    assert_eq!(STREAM_IDLE_TIMEOUT, Duration::from_secs(300));
    assert_eq!(STREAM_WINDOW_BYTES, 256 * 1024);
    // Linking's crate-root limit is a different, smaller bound.
    assert_eq!(crate::MAX_URL_BYTES, 8192);
}

#[test]
fn error_codes_are_pinned() {
    let codes: Vec<(HttpError, &str)> = every_error()
        .into_iter()
        .map(|error| (error, error.code()))
        .collect();
    assert_eq!(
        codes,
        [
            (HttpError::Timeout, "timeout"),
            (HttpError::Connect, "connect"),
            (HttpError::Broken, "connect"),
            (HttpError::Tls, "tls"),
            (HttpError::Certificate, "certificate"),
            (HttpError::Protocol, "protocol"),
            (HttpError::Redirect, "redirect"),
            (HttpError::TooLarge, "too_large"),
            (HttpError::Denied, "denied"),
            (HttpError::Busy, "busy"),
            (HttpError::Stopped, "stopped"),
            (HttpError::Reentrant, "reentrant"),
            (HttpError::TokenExhausted, "token_exhausted"),
            (HttpError::Unavailable, "unavailable"),
            (HttpError::InvalidArgument, "invalid_argument"),
            (HttpError::Crashed, "crashed"),
        ]
    );
}

#[test]
fn error_messages_are_distinct_and_nonempty() {
    let messages: Vec<String> = every_error().iter().map(ToString::to_string).collect();
    for (index, message) in messages.iter().enumerate() {
        assert!(!message.is_empty());
        assert!(!messages[..index].contains(message), "{message}");
    }
}

#[test]
fn method_normalizes_the_six_fetch_names_in_any_case() {
    for (input, expected) in [
        ("GET", Method::GET),
        ("get", Method::GET),
        ("gEt", Method::GET),
        ("head", Method::HEAD),
        ("Post", Method::POST),
        ("put", Method::PUT),
        ("delete", Method::DELETE),
        ("oPtIoNs", Method::OPTIONS),
    ] {
        let method = Method::new(input).unwrap();
        assert_eq!(method, expected, "{input}");
        assert_eq!(method.as_str(), input.to_ascii_uppercase());
    }
}

#[test]
fn method_keeps_other_tokens_exactly() {
    let exact_64 = "X".repeat(MAX_METHOD_BYTES);
    for input in [
        "PATCH",
        "patch",
        "PropFind",
        "M-Search",
        "GETS",
        "CONNECTED",
        "!#$%&'*+-.^_`|~09azAZ",
        exact_64.as_str(),
    ] {
        let method = Method::new(input).unwrap();
        assert_eq!(method.as_str(), input);
        assert_ne!(method, Method::GET);
    }
}

#[test]
fn method_refuses_forbidden_names_in_any_case() {
    for input in ["CONNECT", "connect", "Trace", "TRACK", "tRaCk"] {
        assert_eq!(
            Method::new(input),
            Err(HttpError::InvalidArgument),
            "{input}"
        );
    }
}

#[test]
fn method_refuses_non_tokens() {
    for input in [
        "",
        " ",
        "GET ",
        " GET",
        "G T",
        "G\0T",
        "GET\r\nX-Injected: 1",
        "GET\n",
        "GET\t",
        "G\u{7f}T",
        "GÉT",
        "G\u{0130}T",
        "(GET)",
        "GET:",
        "G/T",
        "G\"T",
    ] {
        assert_eq!(
            Method::new(input),
            Err(HttpError::InvalidArgument),
            "{input:?}"
        );
    }
}

#[test]
fn method_length_is_checked_before_its_characters() {
    assert_eq!(
        Method::new(&"X".repeat(MAX_METHOD_BYTES + 1)),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        Method::new(&"\0".repeat(MAX_METHOD_BYTES + 1)),
        Err(HttpError::TooLarge)
    );
    // 32 two-byte characters are 64 bytes: within the limit, then refused as non-tokens.
    assert_eq!(
        Method::new(&"É".repeat(MAX_METHOD_BYTES / 2)),
        Err(HttpError::InvalidArgument)
    );
    assert_eq!(
        Method::new(&"É".repeat(MAX_METHOD_BYTES / 2 + 1)),
        Err(HttpError::TooLarge)
    );
}

#[test]
fn token_characters_are_exactly_rfc_9110_tchar() {
    let tchar = "!#$%&'*+-.^_`|~";
    for byte in 0..=0x7F_u8 {
        let character = char::from(byte);
        let expected = character.is_ascii_alphanumeric() || tchar.contains(character);
        let text = format!("A{character}B");
        assert_eq!(Method::new(&text).is_ok(), expected, "{byte:#04x}");
        assert_eq!(HeaderName::new(&text).is_ok(), expected, "{byte:#04x}");
    }
}

#[test]
fn header_name_is_lower_cased() {
    for (input, expected) in [
        ("Content-Type", "content-type"),
        ("X-Api-Key", "x-api-key"),
        ("set-cookie", "set-cookie"),
        ("!#$%&'*+-.^_`|~09AZ", "!#$%&'*+-.^_`|~09az"),
    ] {
        assert_eq!(HeaderName::new(input).unwrap().as_str(), expected);
    }
}

#[test]
fn header_name_refuses_non_tokens() {
    for input in [
        "",
        " ",
        "x-a ",
        " x-a",
        "x a",
        "x-a:",
        "x-a\0",
        "x-a\r\nx-injected",
        "x-a\n",
        "x-a\t",
        "x-\u{7f}",
        "x-é",
        "\u{212a}",
        "(x)",
        "x/y",
        "x\"y",
    ] {
        assert_eq!(
            HeaderName::new(input),
            Err(HttpError::InvalidArgument),
            "{input:?}"
        );
    }
}

#[test]
fn header_name_length_limit() {
    let exact = "a".repeat(MAX_REQUEST_HEADER_BYTES);
    assert_eq!(HeaderName::new(&exact).unwrap().as_str(), exact);
    assert_eq!(
        HeaderName::new(&"a".repeat(MAX_REQUEST_HEADER_BYTES + 1)),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        HeaderName::new(&"\0".repeat(MAX_REQUEST_HEADER_BYTES + 1)),
        Err(HttpError::TooLarge)
    );
}

#[test]
fn header_value_trims_http_whitespace_only_at_the_ends() {
    for (input, expected) in [
        (&b"a"[..], &b"a"[..]),
        (b" a ", b"a"),
        (b"\t\ta\t", b"a"),
        (b"\r\na\r\n", b"a"),
        (b" \t\r\n a b\tc \n\r\t ", b"a b\tc"),
        (b"", b""),
        (b" \t\r\n", b""),
    ] {
        assert_eq!(
            HeaderValue::new(input).unwrap().as_bytes(),
            expected,
            "{input:?}"
        );
    }
    // Form feed and vertical tab are not HTTP whitespace, so they stay and are refused.
    assert_eq!(HeaderValue::new(b"\x0ca"), Err(HttpError::InvalidArgument));
    assert_eq!(HeaderValue::new(b"a\x0b"), Err(HttpError::InvalidArgument));
}

#[test]
fn header_value_refuses_injection_and_controls_inside() {
    for input in [
        &b"a\r\nx-injected: 1"[..],
        b"a\rb",
        b"a\nb",
        b"a\0b",
        b"\0",
        b"a\x7fb",
        b"a\x1bb",
    ] {
        assert_eq!(
            HeaderValue::new(input),
            Err(HttpError::InvalidArgument),
            "{input:?}"
        );
    }
}

#[test]
fn header_value_bytes_are_exactly_rfc_9110_field_content() {
    for byte in 0..=u8::MAX {
        let expected = byte == b'\t' || (byte >= 0x20 && byte != 0x7F);
        assert_eq!(
            HeaderValue::new(&[b'a', byte, b'b']).is_ok(),
            expected,
            "{byte:#04x}"
        );
    }
}

#[test]
fn header_value_keeps_non_ascii_bytes() {
    let utf8 = "café ☕".as_bytes();
    assert_eq!(HeaderValue::new(utf8).unwrap().as_bytes(), utf8);
    let latin1 = [b'c', b'a', b'f', 0xE9];
    assert_eq!(HeaderValue::new(&latin1).unwrap().as_bytes(), latin1);
}

#[test]
fn header_value_length_counts_the_untrimmed_value() {
    let exact = vec![b'v'; MAX_REQUEST_HEADER_BYTES];
    assert_eq!(HeaderValue::new(&exact).unwrap().as_bytes(), exact);
    assert_eq!(
        HeaderValue::new(&vec![b'v'; MAX_REQUEST_HEADER_BYTES + 1]),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        HeaderValue::new(&vec![b' '; MAX_REQUEST_HEADER_BYTES + 1]),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        HeaderValue::new(&vec![0; MAX_REQUEST_HEADER_BYTES + 1]),
        Err(HttpError::TooLarge)
    );
}

#[test]
fn header_list_keeps_order_and_repeated_names() {
    let mut list = HeaderList::new();
    assert!(list.is_empty());
    for (name, value) in [("Set-Cookie", "a=1"), ("x-b", "2"), ("set-cookie", "c=3")] {
        list.push(header(name, value)).unwrap();
    }
    assert_eq!(names(&list), ["set-cookie", "x-b", "set-cookie"]);
    let values: Vec<&[u8]> = (&list)
        .into_iter()
        .map(|header| header.value.as_bytes())
        .collect();
    assert_eq!(values, [&b"a=1"[..], b"2", b"c=3"]);
    assert_eq!(list.len(), 3);
}

#[test]
fn header_list_count_limit() {
    let mut list = HeaderList::new();
    for _ in 0..MAX_REQUEST_HEADERS {
        list.push(header("x", "")).unwrap();
    }
    let full = list.clone();
    assert_eq!(list.push(header("x", "")), Err(HttpError::TooLarge));
    assert_eq!(list, full);
    assert_eq!(list.len(), MAX_REQUEST_HEADERS);
}

#[test]
fn header_list_byte_limit_counts_names_and_values() {
    let mut list = HeaderList::new();
    list.push(header("ab", &"v".repeat(MAX_REQUEST_HEADER_BYTES - 4)))
        .unwrap();
    // Two bytes left: a one-byte name with a one-byte value fits exactly.
    let before = list.clone();
    assert_eq!(list.push(header("c", "vv")), Err(HttpError::TooLarge));
    assert_eq!(list.push(header("cd", "v")), Err(HttpError::TooLarge));
    assert_eq!(list, before);
    list.push(header("c", "v")).unwrap();
    assert_eq!(list.push(header("d", "")), Err(HttpError::TooLarge));
}

#[test]
fn header_list_keeps_native_owned_headers_outside_a_request() {
    // A response's headers reach JS as received, framing headers included.
    let mut list = HeaderList::new();
    for name in ["content-length", "content-encoding", "transfer-encoding"] {
        list.push(header(name, "1")).unwrap();
    }
    assert_eq!(
        names(&list),
        ["content-length", "content-encoding", "transfer-encoding"]
    );
}

#[test]
fn native_owned_headers_are_exactly_the_framing_and_hop_by_hop_set() {
    for name in [
        "Host",
        "content-length",
        "Transfer-Encoding",
        "connection",
        "keep-alive",
        "upgrade",
        "TE",
        "trailer",
        "expect",
        "proxy-connection",
        "Accept-Encoding",
    ] {
        assert!(HeaderName::new(name).unwrap().is_native_owned(), "{name}");
    }
    for name in [
        "user-agent",
        "authorization",
        "cookie",
        "proxy-authorization",
        "content-type",
        "content-encoding",
        "accept",
        "hosts",
        "x-host",
        "tes",
    ] {
        assert!(!HeaderName::new(name).unwrap().is_native_owned(), "{name}");
    }
}

#[test]
fn request_drops_native_owned_headers_and_keeps_the_rest_in_order() {
    let mut headers = HeaderList::new();
    for (name, value) in [
        ("Host", "evil.example"),
        ("Accept", "*/*"),
        ("Content-Length", "999"),
        ("x-trace", "1"),
        ("Transfer-Encoding", "chunked"),
        ("Accept-Encoding", "br"),
        ("Authorization", "Bearer t"),
        ("connection", "upgrade"),
        ("upgrade", "websocket"),
    ] {
        headers.push(header(name, value)).unwrap();
    }
    let request = HttpRequest::new(
        Method::POST,
        url("https://example.com/"),
        headers,
        Some(body(b"{}")),
        RedirectMode::Follow,
    )
    .unwrap();
    assert_eq!(
        names(request.headers()),
        ["accept", "x-trace", "authorization"]
    );
    // The byte total shrinks with the drop, so only kept headers count afterwards.
    assert_eq!(
        format!("{:?}", request.headers()),
        "HeaderList { len: 3, bytes: 38 }"
    );
}

#[test]
fn get_and_head_refuse_a_body_even_an_empty_one() {
    for method in [Method::GET, Method::HEAD] {
        for bytes in [&b""[..], b"x"] {
            assert_eq!(
                HttpRequest::new(
                    method.clone(),
                    url("https://example.com/"),
                    HeaderList::new(),
                    Some(body(bytes)),
                    RedirectMode::Follow,
                ),
                Err(HttpError::InvalidArgument)
            );
        }
        let request = HttpRequest::new(
            method.clone(),
            url("https://example.com/"),
            HeaderList::new(),
            None,
            RedirectMode::Manual,
        )
        .unwrap();
        assert_eq!(request.method(), &method);
        assert_eq!(request.body(), None);
        assert_eq!(request.redirect(), RedirectMode::Manual);
    }
}

#[test]
fn other_methods_may_carry_a_body() {
    for method in [
        Method::POST,
        Method::PUT,
        Method::DELETE,
        Method::OPTIONS,
        Method::new("PATCH").unwrap(),
    ] {
        let request = HttpRequest::new(
            method,
            url("https://example.com/upload"),
            HeaderList::new(),
            Some(body(b"payload")),
            RedirectMode::Error,
        )
        .unwrap();
        assert_eq!(request.body().unwrap().as_bytes(), b"payload");
        assert_eq!(request.url().as_str(), "https://example.com/upload");
    }
}

#[test]
fn debug_never_shows_urls_header_values_or_bodies() {
    let mut headers = HeaderList::new();
    headers
        .push(header("authorization", "Bearer secret-token"))
        .unwrap();
    let request = HttpRequest::new(
        Method::POST,
        url("https://example.com/?key=secret-query"),
        headers.clone(),
        Some(body(b"secret-body")),
        RedirectMode::Follow,
    )
    .unwrap();
    let response = HttpResponse {
        status: HttpStatus::new(200).unwrap(),
        headers,
        url: url("https://example.com/?key=secret-query"),
        redirected: false,
        body: ResponseBody::new(b"secret-body".to_vec()).unwrap(),
    };
    let head = HttpHead {
        status: response.status,
        headers: response.headers.clone(),
        url: response.url.clone(),
        redirected: response.redirected,
        body: HeadBody::Follows,
    };
    let part = BodyPart {
        bytes: b"secret-body".to_vec(),
        end: true,
    };
    for text in [
        format!("{request:?}"),
        format!("{response:?}"),
        format!("{head:?}"),
    ] {
        assert!(!text.contains("secret"), "{text}");
    }
    assert_eq!(format!("{part:?}"), "BodyPart { bytes: 11, end: true }");
}

#[test]
fn url_length_limit() {
    assert_eq!(HttpUrl::new(String::new()), Err(HttpError::InvalidArgument));
    assert_eq!(HttpUrl::check_len(0), Err(HttpError::InvalidArgument));
    let exact = "a".repeat(MAX_URL_BYTES);
    assert_eq!(HttpUrl::new(exact.clone()).unwrap().as_str(), exact);
    assert_eq!(HttpUrl::check_len(MAX_URL_BYTES), Ok(()));
    assert_eq!(
        HttpUrl::new("a".repeat(MAX_URL_BYTES + 1)),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        HttpUrl::check_len(MAX_URL_BYTES + 1),
        Err(HttpError::TooLarge)
    );
    assert_eq!(HttpUrl::check_len(usize::MAX), Err(HttpError::TooLarge));
}

#[test]
fn url_text_is_kept_exactly() {
    for text in [
        "https://例え.jp/パス?q=☕",
        "http://127.0.0.1:8080",
        " x\0\r\n",
    ] {
        assert_eq!(url(text).as_str(), text);
    }
}

#[test]
fn body_length_limits() {
    assert_eq!(RequestBody::check_len(0), Ok(()));
    assert_eq!(RequestBody::check_len(MAX_REQUEST_BODY_BYTES), Ok(()));
    assert_eq!(
        RequestBody::check_len(MAX_REQUEST_BODY_BYTES + 1),
        Err(HttpError::TooLarge)
    );
    assert_eq!(RequestBody::check_len(usize::MAX), Err(HttpError::TooLarge));
    assert_eq!(
        RequestBody::new(vec![0; MAX_REQUEST_BODY_BYTES])
            .unwrap()
            .as_bytes()
            .len(),
        MAX_REQUEST_BODY_BYTES
    );
    assert_eq!(
        RequestBody::new(vec![0; MAX_REQUEST_BODY_BYTES + 1]),
        Err(HttpError::TooLarge)
    );

    assert_eq!(ResponseBody::check_len(MAX_RESPONSE_BYTES), Ok(()));
    assert_eq!(
        ResponseBody::check_len(MAX_RESPONSE_BYTES + 1),
        Err(HttpError::TooLarge)
    );
    assert_eq!(
        ResponseBody::new(vec![0; MAX_RESPONSE_BYTES])
            .unwrap()
            .as_bytes()
            .len(),
        MAX_RESPONSE_BYTES
    );
    assert_eq!(
        ResponseBody::new(vec![0; MAX_RESPONSE_BYTES + 1]),
        Err(HttpError::TooLarge)
    );
}

#[test]
fn status_range() {
    for code in [0, 1, 99, 600, 999, u16::MAX] {
        assert_eq!(HttpStatus::new(code), Err(HttpError::Protocol), "{code}");
    }
    for code in [100, 101, 200, 304, 599] {
        assert_eq!(HttpStatus::new(code).unwrap().get(), code);
    }
}

#[test]
fn redirect_mode_names_match_exactly() {
    assert_eq!(RedirectMode::default(), RedirectMode::Follow);
    for mode in [
        RedirectMode::Follow,
        RedirectMode::Error,
        RedirectMode::Manual,
    ] {
        assert_eq!(RedirectMode::from_name(mode.name()), Ok(mode));
    }
    assert_eq!(
        [
            RedirectMode::Follow.name(),
            RedirectMode::Error.name(),
            RedirectMode::Manual.name()
        ],
        ["follow", "error", "manual"]
    );
    for name in ["", "Follow", "MANUAL", " follow", "follow\0", "follows"] {
        assert_eq!(
            RedirectMode::from_name(name),
            Err(HttpError::InvalidArgument),
            "{name:?}"
        );
    }
}

#[test]
fn redirect_method_table_for_every_status_and_method() {
    use RedirectMethod::{Get, Keep};
    let methods = [
        "GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS", "PATCH", "post", "PROPFIND",
    ];
    // Rows follow `methods`; "post" normalizes to POST.
    let table: [(u16, [RedirectMethod; 9]); 5] = [
        (301, [Keep, Keep, Get, Keep, Keep, Keep, Keep, Get, Keep]),
        (302, [Keep, Keep, Get, Keep, Keep, Keep, Keep, Get, Keep]),
        (303, [Keep, Keep, Get, Get, Get, Get, Get, Get, Get]),
        (307, [Keep; 9]),
        (308, [Keep; 9]),
    ];
    for code in 100..=599 {
        let status = HttpStatus::new(code).unwrap();
        let row = table.iter().find(|(redirect, _)| *redirect == code);
        for (index, name) in methods.iter().enumerate() {
            let method = Method::new(name).unwrap();
            let expected = row.map(|(_, actions)| actions[index]);
            assert_eq!(redirect_method(status, &method), expected, "{code} {name}");
        }
    }
}
