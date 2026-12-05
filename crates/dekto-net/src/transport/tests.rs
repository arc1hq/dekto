use std::io;

use ureq::config::AutoHeaderValue;

use super::*;

fn settings(roots: RootCerts, schemes: Schemes, offer: Offer, methods: Methods) -> Settings {
    Settings {
        roots,
        schemes,
        offer,
        methods,
        user_agent: "test/1",
        connect_timeout: Duration::from_secs(3),
        idle_timeout: Duration::from_secs(5),
    }
}

/// Each field reaches ureq as written, and the settings every caller shares are set.
#[test]
fn the_agent_carries_each_setting() {
    let agent = agent(settings(
        RootCerts::WebPki,
        Schemes::HttpsOnly,
        Offer::Identity,
        Methods::Standard,
    ));
    let config = agent.config();
    assert!(matches!(
        config.tls_config().root_certs(),
        RootCerts::WebPki
    ));
    assert!(config.https_only());
    assert!(
        matches!(config.accept_encoding(), AutoHeaderValue::Provided(value) if value.as_str() == "identity")
    );
    assert!(!config.allow_non_standard_methods());
    assert!(
        matches!(config.user_agent(), AutoHeaderValue::Provided(value) if value.as_str() == "test/1")
    );
    let timeouts = config.timeouts();
    assert_eq!(timeouts.resolve, Some(Duration::from_secs(3)));
    assert_eq!(timeouts.connect, Some(Duration::from_secs(3)));
    assert_eq!(config.timeout_per_read(), Some(Duration::from_secs(5)));
    assert_eq!(config.timeout_per_write(), Some(Duration::from_secs(5)));
    assert!(config.proxy().is_none());
    assert_eq!(config.max_redirects(), 0);
    assert!(!config.max_redirects_will_error());
    assert!(!config.http_status_as_error());
    assert_eq!(config.max_response_header_size(), MAX_RESPONSE_HEAD_BYTES);

    let agent = agent_with_platform();
    let config = agent.config();
    assert!(matches!(
        config.tls_config().root_certs(),
        RootCerts::PlatformVerifier
    ));
    assert!(!config.https_only());
    assert!(
        matches!(config.accept_encoding(), AutoHeaderValue::Provided(value) if value.as_str() == "gzip")
    );
    assert!(config.allow_non_standard_methods());
}

fn agent_with_platform() -> ureq::Agent {
    agent(settings(
        RootCerts::PlatformVerifier,
        Schemes::HttpsAndHttp,
        Offer::Gzip,
        Methods::Any,
    ))
}

#[test]
fn a_deadline_counts_down_from_its_start_and_ends_at_zero() {
    let start = Instant::now();
    let deadline = Deadline::new(start, Duration::from_secs(10));
    assert_eq!(deadline.remaining(start), Some(Duration::from_secs(10)));
    assert_eq!(
        deadline.remaining(start + Duration::from_secs(4)),
        Some(Duration::from_secs(6))
    );
    assert_eq!(deadline.remaining(start + Duration::from_secs(10)), None);
    assert_eq!(deadline.remaining(start + Duration::from_secs(11)), None);
    // A clock read before the start is the start, not more time.
    let later = Deadline::new(start + Duration::from_secs(1), Duration::from_secs(10));
    assert_eq!(later.remaining(start), Some(Duration::from_secs(10)));
    assert_eq!(Deadline::new(start, Duration::ZERO).remaining(start), None);
}

/// The same I/O failure is `Connect` before the head and `BodyBroken` after it; what the
/// error holds decides before the phase does.
#[test]
fn an_io_error_is_classified_by_what_it_holds_then_by_phase() {
    let reset = || io::Error::from(io::ErrorKind::ConnectionReset);
    assert_eq!(classify_io(&reset(), Phase::Exchange), Failure::Connect);
    assert_eq!(classify_io(&reset(), Phase::Body), Failure::BodyBroken);
    assert_eq!(
        classify(&ureq::Error::Io(reset()), Phase::Body),
        Failure::BodyBroken
    );
    for kind in [io::ErrorKind::TimedOut, io::ErrorKind::WouldBlock] {
        assert_eq!(
            classify_io(&io::Error::from(kind), Phase::Body),
            Failure::Timeout(Timeout::Read)
        );
    }
    // ureq's body reader wraps its own errors, a deadline included.
    let wrapped = ureq::Error::Timeout(ureq::Timeout::Global).into_io();
    assert_eq!(
        classify_io(&wrapped, Phase::Body),
        Failure::Timeout(Timeout::Deadline)
    );
    let certificate = io::Error::other(rustls::Error::InvalidCertificate(
        rustls::CertificateError::UnknownIssuer,
    ));
    assert_eq!(
        classify_io(&certificate, Phase::Exchange),
        Failure::Certificate
    );
    let tls = io::Error::other(rustls::Error::DecryptError);
    assert_eq!(classify_io(&tls, Phase::Body), Failure::Tls);
}

#[test]
fn ureq_errors_map_to_their_classes() {
    let cases = [
        (
            ureq::Error::Timeout(ureq::Timeout::Resolve),
            Failure::Timeout(Timeout::Connect),
        ),
        (
            ureq::Error::Timeout(ureq::Timeout::Connect),
            Failure::Timeout(Timeout::Connect),
        ),
        (
            ureq::Error::Timeout(ureq::Timeout::PerCall),
            Failure::Timeout(Timeout::Deadline),
        ),
        (
            ureq::Error::Timeout(ureq::Timeout::RecvBody),
            Failure::Timeout(Timeout::Read),
        ),
        (ureq::Error::TlsRequired, Failure::Tls),
        (ureq::Error::HostNotFound, Failure::Connect),
        (ureq::Error::ConnectionFailed, Failure::Connect),
        (ureq::Error::BadUri("x".to_owned()), Failure::Refused),
        (ureq::Error::BodyExceedsLimit(1), Failure::Protocol),
        (
            ureq::Error::RequireHttpsOnly("http://x/".to_owned()),
            Failure::Protocol,
        ),
    ];
    for (error, failure) in cases {
        assert_eq!(classify(&error, Phase::Exchange), failure, "{error:?}");
    }
}
