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
