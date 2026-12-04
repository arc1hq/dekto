//! Redirects followed in this crate: the method rule, the hop limit, the modes, the
//! policy on every target and the headers dropped on the way.

use std::sync::{Arc, OnceLock};

use dekto_updates::testing::tls::{Reply as TlsReply, TEST_ROOT, TlsServer};

use super::*;
use crate::Agent;
use crate::testing::{Reply, Request, Server};

/// Redirects `/from` to `/to` with `status`, and answers `/to` with `200 OK`.
fn redirecting(status: u16) -> Server {
    Server::start(move |request| match request.target.as_str() {
        "/from" => Reply::redirect(status, "/to"),
        _ => Reply::ok(b"arrived"),
    })
    .unwrap()
}

/// The method, body and content-type of the request that reached `/to`.
fn arrival(requests: &[Request]) -> (String, Vec<u8>, Option<Vec<u8>>) {
    let [_, arrived] = requests else {
        panic!("{requests:?}")
    };
    assert_eq!(arrived.target, "/to");
    (
        arrived.method.clone(),
        arrived.body.clone(),
        arrived.header("content-type").map(<[u8]>::to_vec),
    )
}

#[test]
fn every_redirect_status_follows_the_method_rule() {
    // (status, method sent, method and body that arrive): 301 and 302 turn only POST into
    // a GET, 303 turns everything but GET and HEAD into one, 307 and 308 keep both.
    let cases = [
        (301, "GET", "GET", false),
        (301, "HEAD", "HEAD", false),
        (301, "POST", "GET", false),
        (301, "PUT", "PUT", true),
        (301, "DELETE", "DELETE", true),
        (302, "GET", "GET", false),
        (302, "HEAD", "HEAD", false),
        (302, "POST", "GET", false),
        (302, "PUT", "PUT", true),
        (302, "patch", "patch", true),
        (303, "GET", "GET", false),
        (303, "HEAD", "HEAD", false),
        (303, "POST", "GET", false),
        (303, "PUT", "GET", false),
        (303, "DELETE", "GET", false),
        (307, "GET", "GET", false),
        (307, "HEAD", "HEAD", false),
        (307, "POST", "POST", true),
        (307, "PUT", "PUT", true),
        (308, "GET", "GET", false),
        (308, "POST", "POST", true),
        (308, "DELETE", "DELETE", true),
    ];
    for (status, sent, arrives, keeps_body) in cases {
        let server = redirecting(status);
        let carries_body = sent != "GET" && sent != "HEAD";
        let response = run(&request(
            sent,
            &server.url("/from"),
            &[
                ("Content-Type", "text/plain"),
                ("Content-Language", "en"),
                ("X-Kept", "yes"),
            ],
            carries_body.then_some(&b"payload"[..]),
            RedirectMode::Follow,
        ))
        .unwrap();
        let case = format!("{status} after {sent}");
        assert_eq!(response.status.get(), 200, "{case}");
        assert!(response.redirected, "{case}");
        assert_eq!(response.url.as_str(), server.url("/to"), "{case}");
        let requests = server.requests();
        let (method, body, content_type) = arrival(&requests);
        assert_eq!(method, arrives, "{case}");
        let arrived = &requests[1];
        assert_eq!(arrived.header("x-kept"), Some(&b"yes"[..]), "{case}");
        if keeps_body {
            assert_eq!(body, b"payload", "{case}");
            assert_eq!(content_type.as_deref(), Some(&b"text/plain"[..]), "{case}");
        } else {
            assert!(body.is_empty(), "{case}");
            if carries_body {
                // The request-body headers went with the body.
                assert_eq!(content_type, None, "{case}");
                assert_eq!(arrived.header("content-language"), None, "{case}");
            }
        }
    }
}

#[test]
fn statuses_that_are_not_redirects_are_the_result() {
    for status in [300, 304, 305, 306, 399] {
        let server = redirecting(status);
        let response = run(&get(&server.url("/from"))).unwrap();
        assert_eq!(response.status.get(), status);
        assert!(!response.redirected);
        assert_eq!(server.requests().len(), 1, "{status}");
    }
}

#[test]
fn a_redirect_without_a_location_is_the_result() {
    let server = Server::start(|_| Reply::new("302 Found", &[], b"nowhere")).unwrap();
    let response = run(&get(&server.url("/"))).unwrap();
    assert_eq!(response.status.get(), 302);
    assert_eq!(response.body.as_bytes(), b"nowhere");
    assert!(!response.redirected);
}

/// Redirects `/hop/<n>` to `/hop/<n + 1>` while `n` is under `hops`, then answers.
fn chain(hops: usize) -> Server {
    Server::start(move |request| {
        let hop: usize = request.target["/hop/".len()..].parse().unwrap();
        if hop < hops {
            Reply::redirect(302, &format!("/hop/{}", hop + 1))
        } else {
            Reply::ok(b"end")
        }
    })
    .unwrap()
}

#[test]
fn twenty_redirects_are_followed_and_the_twenty_first_fails() {
    let server = chain(20);
    let response = run(&get(&server.url("/hop/0"))).unwrap();
    assert_eq!(response.body.as_bytes(), b"end");
    assert_eq!(response.url.as_str(), server.url("/hop/20"));
    assert_eq!(server.requests().len(), 21);

    let server = chain(21);
    assert_eq!(run(&get(&server.url("/hop/0"))), Err(HttpError::Redirect));
    assert_eq!(
        server.requests().len(),
        21,
        "the 21st target is never requested"
    );
}

#[test]
fn redirect_mode_error_fails_and_manual_returns_the_redirect() {
    let server = redirecting(301);
    let error = run(&request(
        "GET",
        &server.url("/from"),
        &[],
        None,
        RedirectMode::Error,
    ));
    assert_eq!(error, Err(HttpError::Redirect));

    let response = run(&request(
        "GET",
        &server.url("/from"),
        &[],
        None,
        RedirectMode::Manual,
    ))
    .unwrap();
    assert_eq!(response.status.get(), 301);
    assert!(!response.redirected);
    assert_eq!(response.url.as_str(), server.url("/from"));
    assert!(header_lines(&response).contains(&"location: /to".to_owned()));
    assert_eq!(server.requests().len(), 2, "neither mode requested /to");

    // Mode `error` refuses a redirect status even without a Location.
    let bare = Server::start(|_| Reply::new("307 Temporary Redirect", &[], b"")).unwrap();
    let error = run(&request(
        "GET",
        &bare.url("/"),
        &[],
        None,
        RedirectMode::Error,
    ));
    assert_eq!(error, Err(HttpError::Redirect));
}

#[test]
fn locations_resolve_against_the_current_url() {
    let server = Server::start(|request| match request.target.as_str() {
        "/a/b" => Reply::redirect(302, "c?x=1#frag"),
        "/a/c?x=1" => Reply::redirect(302, "../d"),
        _ => Reply::ok(b""),
    })
    .unwrap();
    let response = run(&get(&server.url("/a/b"))).unwrap();
    assert_eq!(response.url.as_str(), server.url("/d"));
    let targets: Vec<String> = server
        .requests()
        .into_iter()
        .map(|sent| sent.target)
        .collect();
    assert_eq!(
        targets,
        ["/a/b", "/a/c?x=1", "/d"],
        "the fragment is never sent"
    );

    let server = Server::start(|request| match request.target.as_str() {
        "/loop" => Reply::redirect(302, ""),
        _ => Reply::ok(b""),
    })
    .unwrap();
    // An empty Location is the current URL itself, so this loops to the limit.
    assert_eq!(run(&get(&server.url("/loop"))), Err(HttpError::Redirect));
}

#[test]
fn a_location_that_does_not_parse_or_repeats_is_a_protocol_error() {
    let server = Server::start(|request| match request.target.as_str() {
        "/bad" => Reply::redirect(302, "http://[::1"),
        "/twice" => Reply::Raw(
            b"HTTP/1.1 302 Found\r\nLocation: /a\r\nLocation: /b\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec(),
        ),
        "/binary" => Reply::Raw(
            b"HTTP/1.1 302 Found\r\nLocation: /\xff\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec(),
        ),
        _ => Reply::ok(b""),
    })
    .unwrap();
    for path in ["/bad", "/twice", "/binary"] {
        assert_eq!(
            run(&get(&server.url(path))),
            Err(HttpError::Protocol),
            "{path}"
        );
    }
    assert_eq!(server.requests().len(), 3);
}

#[test]
fn a_redirect_to_a_refused_url_is_denied_before_it_is_requested() {
    for location in [
        "http://192.0.2.1/",
        "http://example.com/",
        "file:///etc/passwd",
        "data:text/plain,hi",
        "ftp://127.0.0.1/",
        "https://user:pass@example.com/",
        "http://localhost./",
    ] {
        let target = location.to_owned();
        let server = Server::start(move |_| Reply::redirect(302, &target)).unwrap();
        // Any connection to 192.0.2.1 would hang to the connect timeout; the policy ends it
        // first.
        let response = execute(&get(&server.url("/")), &Cancel::new(), &impatient());
        assert_eq!(response, Err(HttpError::Denied), "{location}");
        assert_eq!(server.requests().len(), 1, "{location}");
    }
}

/// The target of a redirect from `base` with these `Location` values.
fn target(base: &str, locations: &[&str]) -> Result<Option<String>, HttpError> {
    let mut headers = ureq::http::HeaderMap::new();
    for value in locations {
        headers.append("location", value.parse().unwrap());
    }
    crate::exchange::location(&headers, &url::Url::parse(base).unwrap())
        .map(|next| next.map(String::from))
}

/// Every test server is on 127.0.0.1, so a redirect from elsewhere is judged here on its
/// head alone: the URL that redirected is what the rule compares with.
#[test]
fn a_redirect_from_elsewhere_onto_this_machine_is_denied_and_one_on_it_is_followed() {
    for location in [
        "http://127.0.0.1:8080/admin",
        "https://localhost/",
        "http://[::1]/",
        "https://0.0.0.0/",
    ] {
        assert_eq!(
            target("https://api.example.com/v1", &[location]),
            Err(HttpError::Denied),
            "{location}"
        );
        assert_eq!(
            target("http://127.0.0.1:3000/v1", &[location]),
            Ok(Some(url::Url::parse(location).unwrap().into())),
            "{location}"
        );
    }
    assert_eq!(
        target(
            "http://localhost:3000/v1",
            &["https://api.example.com/next#top"]
        ),
        Ok(Some("https://api.example.com/next".to_owned()))
    );
    assert_eq!(
        target("https://api.example.com/v1", &["/v2"]),
        Ok(Some("https://api.example.com/v2".to_owned()))
    );
    assert_eq!(target("https://api.example.com/v1", &[]), Ok(None));
}

/// Only the local half of the rule that a redirect may not move a request onto this machine
/// from elsewhere can run end to end: every test server is on 127.0.0.1.
#[test]
fn an_https_server_on_this_machine_may_redirect_to_plain_http_on_it() {
    let landing = Server::start(|_| Reply::ok(b"landed")).unwrap();
    let landing_url = landing.url("/landing");
    let origin = TlsServer::start(move |_| {
        TlsReply::Raw(
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {landing_url}\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            )
            .into_bytes(),
        )
    })
    .unwrap();
    let agent = Agent::with_test_root(&Config::default(), TEST_ROOT);
    let response = agent
        .execute(&get(&origin.url("/start")), &Cancel::new())
        .unwrap();
    assert_eq!(response.body.as_bytes(), b"landed");
    assert_eq!(response.url.as_str(), landing.url("/landing"));
    assert!(response.redirected);
    assert_eq!(origin.heads().len(), 1);
    assert_eq!(landing.requests().len(), 1);
}

#[test]
fn a_redirect_target_over_the_url_limit_is_too_large() {
    let long = format!("/{}", "a".repeat(dekto_core::http::MAX_URL_BYTES));
    let server = Server::start(move |_| Reply::redirect(302, &long)).unwrap();
    assert_eq!(run(&get(&server.url("/"))), Err(HttpError::TooLarge));
}

#[test]
fn credentials_are_dropped_when_a_redirect_leaves_the_origin_and_stay_dropped() {
    let other = Server::start(|_| Reply::ok(b"other")).unwrap();
    let other_url = other.url("/landing");
    let origin = Server::start(move |request| match request.target.as_str() {
        "/same" => Reply::redirect(307, "/cross"),
        "/cross" => Reply::redirect(307, &other_url),
        _ => Reply::ok(b""),
    })
    .unwrap();
    let response = run(&request(
        "POST",
        &origin.url("/same"),
        &[
            ("Authorization", "Bearer secret"),
            ("Cookie", "session=1"),
            ("Proxy-Authorization", "Basic eA=="),
            ("X-Api-Key", "kept"),
        ],
        Some(b"body"),
        RedirectMode::Follow,
    ))
    .unwrap();
    assert_eq!(response.body.as_bytes(), b"other");
    assert_eq!(response.url.as_str(), other.url("/landing"));

    // The same-origin hop kept them.
    let requests = origin.requests();
    let [_, same_origin] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert_eq!(
        same_origin.header("authorization"),
        Some(&b"Bearer secret"[..])
    );
    assert_eq!(same_origin.header("cookie"), Some(&b"session=1"[..]));

    // Another port is another origin.
    let requests = other.requests();
    let [arrived] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert_eq!(arrived.header("authorization"), None);
    assert_eq!(arrived.header("cookie"), None);
    assert_eq!(arrived.header("proxy-authorization"), None);
    assert_eq!(arrived.header("x-api-key"), Some(&b"kept"[..]));
    assert_eq!(arrived.body, b"body", "307 resends the body");

    // A hop back to the first origin does not bring them back.
    let away_url = Arc::new(OnceLock::<String>::new());
    let start = Server::start({
        let away_url = Arc::clone(&away_url);
        move |request| match (request.target.as_str(), away_url.get()) {
            ("/", Some(away)) => Reply::redirect(302, away),
            _ => Reply::ok(b""),
        }
    })
    .unwrap();
    let back_url = start.url("/back");
    let away = Server::start(move |_| Reply::redirect(302, &back_url)).unwrap();
    away_url.set(away.url("/")).unwrap();
    run(&request(
        "GET",
        &start.url("/"),
        &[("Authorization", "Bearer secret")],
        None,
        RedirectMode::Follow,
    ))
    .unwrap();
    let requests = start.requests();
    let [first, back] = requests.as_slice() else {
        panic!("{requests:?}")
    };
    assert_eq!(first.header("authorization"), Some(&b"Bearer secret"[..]));
    assert_eq!(back.target, "/back");
    assert_eq!(back.header("authorization"), None);
}
