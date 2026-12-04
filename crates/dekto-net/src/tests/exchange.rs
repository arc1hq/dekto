//! Round trips: what goes on the wire and what comes back.

use dekto_updates::testing::tls::{Reply as TlsReply, TEST_ROOT, TlsServer};

use super::*;
use crate::testing::{Reply, Server};
use crate::{Agent, USER_AGENT};

#[test]
fn a_get_carries_the_app_headers_and_returns_status_headers_and_body() {
    let server = Server::start(|_| {
        Reply::new(
            "201 Created",
            &[("X-One", "1"), ("Set-Cookie", "a=1"), ("Set-Cookie", "b=2")],
            b"hello",
        )
    })
    .unwrap();
    let url = server.url("/items?q=1");
    let response = run(&request(
        "get",
        &format!("{url}#fragment"),
        &[("X-Trace", " abc "), ("Accept", "application/json")],
        None,
        RedirectMode::Follow,
    ))
    .unwrap();

    let requests = server.requests();
    let [sent] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.target, "/items?q=1", "the fragment is never sent");
    assert_eq!(
        sent.header_lines(),
        [
            "accept-encoding: gzip".to_owned(),
            "accept: application/json".to_owned(),
            format!("host: {}", server.address()),
            format!("user-agent: {USER_AGENT}"),
            "x-trace: abc".to_owned(),
        ]
    );
    assert!(sent.body.is_empty());

    assert_eq!(response.status.get(), 201);
    assert_eq!(
        header_lines(&response),
        [
            "x-one: 1",
            "set-cookie: a=1",
            "set-cookie: b=2",
            "content-length: 5",
            "connection: close",
        ]
    );
    assert_eq!(response.body.as_bytes(), b"hello");
    assert_eq!(
        response.url.as_str(),
        url,
        "the response URL has no fragment"
    );
    assert!(!response.redirected);
}

#[test]
fn a_request_without_headers_gets_the_default_accept_and_user_agent() {
    let server = Server::start(|_| Reply::ok(b"")).unwrap();
    run(&get(&server.url("/"))).unwrap();
    assert_eq!(
        server.requests()[0].header_lines(),
        [
            "accept-encoding: gzip".to_owned(),
            "accept: */*".to_owned(),
            format!("host: {}", server.address()),
            format!("user-agent: {USER_AGENT}"),
        ]
    );
}

#[test]
fn the_app_user_agent_replaces_the_default() {
    let server = Server::start(|_| Reply::ok(b"")).unwrap();
    run(&request(
        "GET",
        &server.url("/"),
        &[("User-Agent", "my-app/2")],
        None,
        RedirectMode::Follow,
    ))
    .unwrap();
    let requests = server.requests();
    assert_eq!(requests[0].header("user-agent"), Some(&b"my-app/2"[..]));
}

#[test]
fn native_owned_headers_set_by_the_app_never_reach_the_wire() {
    let server = Server::start(|_| Reply::ok(b"")).unwrap();
    run(&request(
        "POST",
        &server.url("/"),
        &[
            ("Accept-Encoding", "br"),
            ("Content-Length", "999"),
            ("Host", "evil.example"),
            ("Connection", "upgrade"),
        ],
        Some(b"abc"),
        RedirectMode::Follow,
    ))
    .unwrap();
    let requests = server.requests();
    let sent = &requests[0];
    assert_eq!(sent.header("accept-encoding"), Some(&b"gzip"[..]));
    assert_eq!(sent.header("content-length"), Some(&b"3"[..]));
    assert_eq!(
        sent.header("host"),
        Some(server.address().to_string().as_bytes())
    );
    assert_eq!(sent.header("connection"), None);
    assert_eq!(sent.body, b"abc");
}

#[test]
fn a_post_sends_its_body_with_its_length_and_type() {
    let server = Server::start(|request| Reply::ok(&request.body)).unwrap();
    let body = b"{\"name\":\"\xc3\xa9\"}";
    let response = run(&request(
        "POST",
        &server.url("/echo"),
        &[("Content-Type", "application/json")],
        Some(body),
        RedirectMode::Follow,
    ))
    .unwrap();
    let requests = server.requests();
    let sent = &requests[0];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.body, body);
    assert_eq!(
        sent.header("content-length"),
        Some(body.len().to_string().as_bytes())
    );
    assert_eq!(sent.header("content-type"), Some(&b"application/json"[..]));
    assert_eq!(response.body.as_bytes(), body);
}

#[test]
fn a_post_or_put_without_a_body_sends_a_zero_length_and_others_send_none() {
    let server = Server::start(|_| Reply::ok(b"")).unwrap();
    for method in ["POST", "PUT", "DELETE", "OPTIONS"] {
        run(&request(
            method,
            &server.url("/"),
            &[],
            None,
            RedirectMode::Follow,
        ))
        .unwrap();
    }
    let lengths: Vec<(String, Option<Vec<u8>>)> = server
        .requests()
        .into_iter()
        .map(|sent| {
            let length = sent.header("content-length").map(<[u8]>::to_vec);
            (sent.method, length)
        })
        .collect();
    assert_eq!(
        lengths,
        [
            ("POST".to_owned(), Some(b"0".to_vec())),
            ("PUT".to_owned(), Some(b"0".to_vec())),
            ("DELETE".to_owned(), None),
            ("OPTIONS".to_owned(), None),
        ]
    );
}

#[test]
fn extension_methods_are_sent_as_written() {
    let server = Server::start(|request| Reply::ok(&request.body)).unwrap();
    for method in ["patch", "PROPFIND", "Report"] {
        let response = run(&request(
            method,
            &server.url("/"),
            &[],
            Some(b"x"),
            RedirectMode::Follow,
        ))
        .unwrap();
        assert_eq!(response.body.as_bytes(), b"x", "{method}");
    }
    let methods: Vec<String> = server
        .requests()
        .into_iter()
        .map(|sent| sent.method)
        .collect();
    assert_eq!(methods, ["patch", "PROPFIND", "Report"]);
}

#[test]
fn head_and_bodiless_statuses_read_no_body_whatever_the_headers_say() {
    let server = Server::start(|request| {
        let status = match request.target.as_str() {
            "/204" => "204 No Content",
            "/304" => "304 Not Modified",
            _ => "200 OK",
        };
        Reply::Raw(
            format!(
                "HTTP/1.1 {status}\r\nContent-Encoding: gzip\r\nContent-Length: 999999999999\r\nConnection: close\r\n\r\n"
            )
            .into_bytes(),
        )
    })
    .unwrap();
    let response = run(&request(
        "HEAD",
        &server.url("/head"),
        &[],
        None,
        RedirectMode::Follow,
    ))
    .unwrap();
    assert_eq!(response.status.get(), 200);
    assert!(response.body.as_bytes().is_empty());
    assert!(header_lines(&response).contains(&"content-length: 999999999999".to_owned()));
    for status in [204, 304] {
        let response = run(&get(&server.url(&format!("/{status}")))).unwrap();
        assert_eq!(response.status.get(), status);
        assert!(response.body.as_bytes().is_empty(), "{status}");
    }
}

#[test]
fn an_error_status_is_a_response() {
    let server = Server::start(|_| Reply::new("503 Service Unavailable", &[], b"later")).unwrap();
    let response = run(&get(&server.url("/"))).unwrap();
    assert_eq!(response.status.get(), 503);
    assert_eq!(response.body.as_bytes(), b"later");
}

#[test]
fn localhost_and_ipv4_loopback_names_reach_the_server() {
    let server = Server::start(|_| Reply::ok(b"here")).unwrap();
    let port = server.address().port();
    for url in [
        format!("http://localhost:{port}/"),
        format!("http://127.1:{port}/"),
    ] {
        // `localhost` may resolve to ::1 first; ureq tries each address it resolves to.
        assert_eq!(run(&get(&url)).unwrap().body.as_bytes(), b"here", "{url}");
    }
}

#[test]
fn an_https_server_signed_by_a_trusted_root_answers_over_tls() {
    let server =
        TlsServer::start(|path| TlsReply::Body(format!("secret at {path}").into_bytes())).unwrap();
    let agent = Agent::with_test_root(&Config::default(), TEST_ROOT);
    let response = agent
        .execute(&get(&server.url("/over/tls?q=1")), &Cancel::new())
        .unwrap();
    assert_eq!(response.status.get(), 200);
    assert_eq!(response.body.as_bytes(), b"secret at /over/tls?q=1");
    assert_eq!(response.url.as_str(), server.url("/over/tls?q=1"));
    let heads = server.heads();
    let [head] = heads.as_slice() else {
        panic!("{heads:?}")
    };
    assert!(head.starts_with("GET /over/tls?q=1 HTTP/1.1\r\n"), "{head}");
}
