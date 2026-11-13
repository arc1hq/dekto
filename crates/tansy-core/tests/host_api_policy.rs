//! Native URL grammar/policy and deterministic admission limits.

use std::time::Duration;
use tansy_core::{
    HostApiError, HostApiPolicy, HostApiRateKind, HostApiRateLimiter, MAX_SESSION_URL_OPENS,
    MAX_URL_BYTES, UrlScheme, check_url,
};

#[test]
#[allow(clippy::unwrap_used)]
// Every successful parse in this fixed table is asserted by the test.
fn schemes_grants_and_exact_input() {
    let defaults = HostApiPolicy::default();
    let granted = HostApiPolicy {
        allow_http: true,
        allow_mailto: true,
        ..defaults.clone()
    };
    for (url, scheme, host, port) in [
        (
            "https://example.com",
            UrlScheme::Https,
            Some("example.com"),
            None,
        ),
        (
            "HtTpS://EXAMPLE.COM./a%20b?x=1#part",
            UrlScheme::Https,
            Some("EXAMPLE.COM."),
            None,
        ),
        (
            "https://127.0.0.1:0/",
            UrlScheme::Https,
            Some("127.0.0.1"),
            Some(0),
        ),
        (
            "https://[2001:db8::1]:65535/",
            UrlScheme::Https,
            Some("2001:db8::1"),
            Some(65535),
        ),
        (
            "https://[::ffff:192.0.2.1]/",
            UrlScheme::Https,
            Some("::ffff:192.0.2.1"),
            None,
        ),
        (
            "https://localhost/%250a",
            UrlScheme::Https,
            Some("localhost"),
            None,
        ),
        (
            "http://example.com:80",
            UrlScheme::Http,
            Some("example.com"),
            Some(80),
        ),
        (
            "MAILTO:alice.smith+tag@Example.com",
            UrlScheme::Mailto,
            None,
            None,
        ),
        (
            "mailto:/a!$&'*+-/=_~.b@example.com",
            UrlScheme::Mailto,
            None,
            None,
        ),
    ] {
        let parsed = check_url(url, &granted).unwrap();
        assert_eq!(parsed.as_str(), url);
        assert_eq!(parsed.scheme(), scheme);
        assert_eq!(parsed.host(), host);
        assert_eq!(parsed.port(), port);
        assert!(!format!("{parsed:?}").contains(url));
        if scheme == UrlScheme::Https {
            assert!(check_url(url, &defaults).is_ok());
        } else {
            assert_eq!(check_url(url, &defaults), Err(HostApiError::Denied));
        }
    }
    for url in [
        "file:///tmp/a",
        "javascript:alert(1)",
        "data:text/plain,hi",
        "custom:opaque",
        "httpsx://host",
    ] {
        assert_eq!(check_url(url, &granted), Err(HostApiError::Denied), "{url}");
    }
    let revoked = HostApiPolicy {
        allow_https: false,
        ..defaults
    };
    assert_eq!(
        check_url("https://host", &revoked),
        Err(HostApiError::Denied)
    );
}

#[test]
fn invalid_url_table() {
    let policy = HostApiPolicy {
        allow_http: true,
        allow_mailto: true,
        ..HostApiPolicy::default()
    };
    for url in [
        "",
        "garbage",
        "/relative",
        "//host/path",
        "1https://host",
        ":x",
        "https:host",
        "https:///path",
        "https://",
        "https://:443",
        "https://user@host",
        "https://user:pass@host",
        "https://user%40host",
        "https://host:",
        "https://host:-1",
        "https://host:+1",
        "https://host:65536",
        "https://host:1:2",
        "https://host:99999999999999999999999999999999",
        "https://host:１２",
        "https://[::1",
        "https://[]",
        "https://[invalid]",
        "https://[::1]tail",
        "https://::1",
        "https://[fe80::1%25en0]",
        "https://[::1]:",
        "https://[::1]:65536",
        "https://a..b",
        "https://-host",
        "https://host-",
        "https://host_",
        "https://.",
        "https://127.1",
        "https://0x7f000001",
        "https://127.0.0.0x1",
        "https://0127.0.0.1",
        "https://256.0.0.1",
        "https://123",
        "https://host/\\x",
        "https://host/a b",
        "https://host/\0",
        "https://host/\u{7f}",
        "https://host/\u{85}",
        "https://host/\u{9f}",
        "https://host/\u{a0}",
        "https://host/\u{feff}",
        "https://host/%",
        "https://host/%0",
        "https://host/%GG",
        "https://host/%00",
        "https://host/%1f",
        "https://host/%7F",
        "https://host/<x>",
        "https://host/\"",
        "https://host/#a#b",
        "https://éxample.com",
        "https://host/é",
        "mailto:",
        "mailto:alice",
        "mailto:@host",
        "mailto:alice@",
        "mailto:alice@host?subject=x",
        "mailto:alice@host#x",
        "mailto:alice@host@other",
        "mailto:alice%3Fsubject=x@host",
        "mailto:a..b@host",
        "mailto:.alice@host",
        "mailto:alice.@host",
        "mailto:alice,bob@host",
        "mailto:alice@host:25",
        "mailto:alice@host/path",
        "mailto:\"alice\"@host",
        // Foundation percent-encodes these atext characters, so core rejects them too.
        "mailto:a`b@host",
        "mailto:a{b@host",
        "mailto:a|b@host",
        "mailto:a}b@host",
        "mailto:a^b@host",
        // Foundation reads a leading `//` as an authority, not a local part.
        "mailto://x@host",
        "MAILTO://x@host",
    ] {
        assert_eq!(
            check_url(url, &policy),
            Err(HostApiError::InvalidArgument),
            "{url}"
        );
    }
}

#[test]
fn controls_escapes_and_disabled_invalid_schemes() {
    let policy = HostApiPolicy::default();
    // Known schemes are parsed before grants, so malformed HTTP/mailto still reject syntax.
    for url in ["http://host:65536", "mailto:alice@host?subject=x"] {
        assert_eq!(
            check_url(url, &HostApiPolicy::default()),
            Err(HostApiError::InvalidArgument)
        );
    }
    for value in 0..=31 {
        let url = format!("https://host/%{value:02X}");
        assert_eq!(check_url(&url, &policy), Err(HostApiError::InvalidArgument));
    }
    for value in (0_u8..=31).chain(127..=159) {
        let control = char::from(value);
        let url = format!("https://host/{control}");
        assert_eq!(check_url(&url, &policy), Err(HostApiError::InvalidArgument));
    }
    assert!(check_url("https://host/%20%80%ff", &policy).is_ok());
}

#[test]
fn byte_and_host_bounds() {
    let policy = HostApiPolicy::default();
    let prefix = "https://host/";
    let url = format!("{prefix}{}", "a".repeat(MAX_URL_BYTES - prefix.len()));
    assert!(check_url(&url, &policy).is_ok());
    assert_eq!(
        check_url(&(url + "a"), &policy),
        Err(HostApiError::TooLarge)
    );
    for (length, valid) in [(63, true), (64, false)] {
        assert_eq!(
            check_url(&format!("https://{}.com", "a".repeat(length)), &policy).is_ok(),
            valid
        );
    }
    let host = format!(
        "{}.{}.{}.{}",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61)
    );
    assert_eq!(host.len(), 253);
    assert!(check_url(&format!("https://{host}"), &policy).is_ok());
    assert!(check_url(&format!("https://{host}."), &policy).is_ok());
    assert!(check_url(&format!("https://{host}d"), &policy).is_err());
    assert_eq!(
        check_url("https://secret:bad", &policy).map_err(|error| error.to_string()),
        Err("host API: invalid_argument".to_owned())
    );
}

#[test]
fn independent_buckets_refill_at_exact_nanosecond_boundary() {
    let mut limiter = HostApiRateLimiter::new(Duration::ZERO);
    for kind in [HostApiRateKind::Clipboard, HostApiRateKind::CanOpenUrl] {
        for _ in 0..2 {
            assert_eq!(limiter.admit(kind, Duration::ZERO, Ok(())), Ok(()));
        }
        assert_eq!(
            limiter.admit(kind, Duration::ZERO, Ok(())),
            Err(HostApiError::RateLimited)
        );
        assert_eq!(
            limiter.admit(kind, Duration::from_nanos(99_999_999), Ok(())),
            Err(HostApiError::RateLimited)
        );
        assert_eq!(
            limiter.admit(kind, Duration::from_millis(100), Ok(())),
            Ok(())
        );
    }
    let open = HostApiRateKind::OpenUrl;
    assert_eq!(limiter.admit(open, Duration::ZERO, Ok(())), Ok(()));
    assert_eq!(
        limiter.admit(open, Duration::from_nanos(999_999_999), Ok(())),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(limiter.admit(open, Duration::from_secs(1), Ok(())), Ok(()));
}

#[test]
fn prerequisites_never_charge_and_os_failures_do_not_refund() {
    let mut limiter = HostApiRateLimiter::new(Duration::ZERO);
    for kind in [
        HostApiRateKind::Clipboard,
        HostApiRateKind::CanOpenUrl,
        HostApiRateKind::OpenUrl,
    ] {
        for error in [
            HostApiError::Busy,
            HostApiError::InvalidArgument,
            HostApiError::Denied,
            HostApiError::Submission,
            HostApiError::WindowClosed,
        ] {
            assert_eq!(limiter.admit(kind, Duration::ZERO, Err(error)), Err(error));
        }
        assert_eq!(limiter.accepted_opens(), 0);
        assert_eq!(limiter.admit(kind, Duration::ZERO, Ok(())), Ok(()));
    }
    assert_eq!(limiter.accepted_opens(), 1);
    // Backend refusal happens after admission; no refund entry point exists.
    assert_eq!(
        limiter.admit(HostApiRateKind::OpenUrl, Duration::ZERO, Ok(())),
        Err(HostApiError::RateLimited)
    );
}

#[test]
fn capped_refill_clock_regression_and_session_ceiling() {
    let query = HostApiRateKind::CanOpenUrl;
    let mut limiter = HostApiRateLimiter::new(Duration::from_secs(10));
    for _ in 0..2 {
        assert_eq!(limiter.admit(query, Duration::ZERO, Ok(())), Ok(()));
    }
    assert_eq!(
        limiter.admit(query, Duration::from_secs(10), Ok(())),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(limiter.admit(query, Duration::MAX, Ok(())), Ok(()));
    assert_eq!(limiter.admit(query, Duration::MAX, Ok(())), Ok(()));
    assert_eq!(
        limiter.admit(query, Duration::MAX, Ok(())),
        Err(HostApiError::RateLimited)
    );
    let mut limiter = HostApiRateLimiter::new(Duration::ZERO);
    for ordinal in 1..=MAX_SESSION_URL_OPENS {
        assert_eq!(limiter.check_open_session_limit(), Ok(()));
        assert_eq!(
            limiter.admit(
                HostApiRateKind::OpenUrl,
                Duration::from_secs(u64::from(ordinal)),
                Ok(())
            ),
            Ok(())
        );
        assert_eq!(limiter.accepted_opens(), ordinal);
    }
    assert_eq!(
        limiter.check_open_session_limit(),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(
        limiter.admit(HostApiRateKind::OpenUrl, Duration::MAX, Ok(())),
        Err(HostApiError::RateLimited)
    );
    assert_eq!(limiter.accepted_opens(), 60);
    assert_eq!(limiter.admit(query, Duration::MAX, Ok(())), Ok(()));
}
