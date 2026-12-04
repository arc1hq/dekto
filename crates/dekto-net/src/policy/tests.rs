use super::*;

fn verdict(url: &str) -> Result<(), HttpError> {
    check(&parse(&HttpUrl::new(url.to_owned()).unwrap())?)
}

#[test]
fn https_reaches_any_host() {
    for url in [
        "https://example.com/",
        "https://EXAMPLE.com:8443/a?b#c",
        "https://192.0.2.1/",
        "https://[2001:db8::1]/",
        "https://localhost/",
        "https://xn--nxasmq6b.example/",
    ] {
        assert_eq!(verdict(url), Ok(()), "{url}");
    }
}

#[test]
fn plain_http_reaches_loopback_literals_only() {
    for url in [
        "http://localhost/",
        "http://LOCALHOST:8080/",
        "http://127.0.0.1:1/",
        "http://127.1/",
        "http://127.255.255.254/",
        "http://0x7f.1/",
        "http://[::1]:3000/",
        "http://[0:0:0:0:0:0:0:1]/",
    ] {
        assert_eq!(verdict(url), Ok(()), "{url}");
    }
    for url in [
        "http://example.com/",
        "http://192.0.2.1/",
        "http://10.0.0.1/",
        "http://0.0.0.0/",
        "http://128.0.0.1/",
        "http://localhost./",
        "http://localhost.example/",
        "http://sub.localhost/",
        "http://127.0.0.1.nip.io/",
        "http://[::ffff:127.0.0.1]/",
        "http://[::]/",
        "http://[fe80::1]/",
    ] {
        assert_eq!(verdict(url), Err(HttpError::Denied), "{url}");
    }
}

#[test]
fn other_schemes_are_denied() {
    for url in [
        "file:///etc/passwd",
        "data:text/plain,hi",
        "blob:https://example.com/0f0e",
        "ftp://example.com/",
        "ws://localhost/",
        "wss://example.com/",
        "dekto://open",
        "javascript:alert(1)",
        "about:blank",
    ] {
        assert_eq!(verdict(url), Err(HttpError::Denied), "{url}");
    }
}

#[test]
fn credentials_in_the_url_are_denied() {
    for url in [
        "https://user@example.com/",
        "https://user:secret@example.com/",
        "https://:secret@example.com/",
        "http://user@localhost/",
    ] {
        assert_eq!(verdict(url), Err(HttpError::Denied), "{url}");
    }
}

#[test]
fn any_port_is_admitted() {
    for url in [
        "https://example.com:25/",
        "https://example.com:0/",
        "http://127.0.0.1:65535/",
    ] {
        assert_eq!(verdict(url), Ok(()), "{url}");
    }
}

#[test]
fn a_url_that_does_not_parse_is_an_invalid_argument() {
    for url in [
        "not a url",
        "/relative/path",
        "https://",
        "http://exa mple.com/",
        "https://example.com:99999/",
        "http://[::1/",
    ] {
        assert_eq!(
            parse(&HttpUrl::new(url.to_owned()).unwrap()),
            Err(HttpError::InvalidArgument),
            "{url}"
        );
    }
}

fn redirect_verdict(from: &str, to: &str) -> Result<(), HttpError> {
    let parsed = |url: &str| parse(&HttpUrl::new(url.to_owned()).unwrap()).unwrap();
    check_redirect(&parsed(from), &parsed(to))
}

/// Spellings of this machine a redirect target may use, over http and https.
const THIS_MACHINE: [&str; 18] = [
    "http://127.0.0.1/",
    "http://127.0.0.1:8080/admin",
    "https://127.0.0.1/",
    "https://127.1:9000/",
    "https://0x7f000001/",
    "http://localhost/",
    "https://localhost/",
    "https://LOCALHOST:3000/",
    "https://localhost./",
    "https://app.localhost/",
    "http://[::1]/",
    "https://[::1]:8443/",
    "https://0.0.0.0/",
    "https://[::]/",
    "https://[::ffff:127.0.0.1]/",
    "https://[::ffff:7f00:2]/",
    "https://[::ffff:0.0.0.0]/",
    "https://[::127.0.0.1]/",
];

#[test]
fn a_redirect_from_elsewhere_onto_this_machine_is_denied() {
    for from in [
        "https://example.com/",
        "https://192.0.2.1/login",
        "https://[2001:db8::1]/",
        "https://localhost.example/",
    ] {
        for to in THIS_MACHINE {
            assert_eq!(
                redirect_verdict(from, to),
                Err(HttpError::Denied),
                "{from} -> {to}"
            );
        }
    }
}

#[test]
fn a_redirect_from_this_machine_may_stay_on_it_or_leave_it() {
    for from in [
        "http://127.0.0.1:1/",
        "http://localhost/",
        "http://[::1]:3000/",
        "https://localhost/",
        "https://0.0.0.0/",
    ] {
        for to in THIS_MACHINE
            .into_iter()
            .chain(["https://example.com/", "https://192.0.2.1:8443/"])
        {
            assert_eq!(redirect_verdict(from, to), Ok(()), "{from} -> {to}");
        }
    }
}

#[test]
fn a_redirect_between_other_hosts_is_judged_by_the_target_alone() {
    for to in [
        "https://example.org/",
        "https://localhost.example/",
        "https://127.0.0.1.nip.io/",
        "https://notlocalhost/",
        "https://[fe80::1]/",
    ] {
        assert_eq!(redirect_verdict("https://example.com/", to), Ok(()), "{to}");
    }
    for to in [
        "http://example.org/",
        "https://user@example.org/",
        "file:///etc/passwd",
    ] {
        assert_eq!(
            redirect_verdict("https://example.com/", to),
            Err(HttpError::Denied),
            "{to}"
        );
        assert_eq!(
            redirect_verdict("http://localhost/", to),
            Err(HttpError::Denied),
            "{to}"
        );
    }
}
