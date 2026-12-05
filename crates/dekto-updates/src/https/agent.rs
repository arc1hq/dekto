//! The production [`Transport`]: dekto-net's ureq agent over rustls (ring), built with this
//! crate's own rules and verifying certificates against Mozilla's root set (webpki-roots).
//! dekto-net's builder hands every status back, follows no redirect, uses no proxy and
//! decompresses nothing; this file chooses the rest: `https://` only, `Accept-Encoding:
//! identity`, this crate's `User-Agent` and its roots, named here rather than left to
//! ureq's default (APP-FETCH).

use std::io::{self, Read};
use std::time::{Duration, Instant};

use dekto_net::transport::{self, Failure, Methods, Offer, Phase, Schemes, Settings};
use ureq::tls::RootCerts;

use super::{FetchError, HttpsConfig, Response, Timeout, Transport, TransportError, USER_AGENT};

/// An HTTP client for one check. Building it does no network or TLS work; the TLS
/// configuration is built at the first connection, on the check's thread.
pub(crate) struct Agent {
    pub(super) agent: ureq::Agent,
}

impl Agent {
    /// A client with `config`'s timeouts and trust anchors.
    pub(crate) fn new(config: &HttpsConfig) -> Self {
        let agent = transport::agent(Settings {
            roots: roots(config),
            schemes: Schemes::HttpsOnly,
            // A package is verified byte for byte against its signed size and hash.
            offer: Offer::Identity,
            methods: Methods::Standard,
            user_agent: USER_AGENT,
            connect_timeout: config.connect_timeout,
            idle_timeout: config.read_timeout,
        });
        Self { agent }
    }
}

/// Mozilla's roots, or in a test build the test's own root when it set one.
fn roots(config: &HttpsConfig) -> RootCerts {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(root) = &config.test_root {
        return RootCerts::new_with_certs(&[ureq::tls::Certificate::from_der(root).to_owned()]);
    }
    let _ = config;
    RootCerts::WebPki
}

impl Transport for Agent {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn get(&self, url: &str, remaining: Duration) -> Result<Response, FetchError> {
        let response = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(remaining))
            .build()
            .call()
            .map_err(|error| fetch_error(error, Phase::Exchange))?;
        let values = |name| {
            response
                .headers()
                .get_all(name)
                .iter()
                .map(|value| value.as_bytes().to_vec())
                .collect()
        };
        let content_length = values(ureq::http::header::CONTENT_LENGTH);
        let content_encoding = values(ureq::http::header::CONTENT_ENCODING);
        Ok(Response {
            status: response.status().as_u16(),
            content_length,
            content_encoding,
            body: Box::new(Body(response.into_body().into_reader())),
        })
    }
}

/// A response body whose read errors carry the [`FetchError`] they stand for, as the error
/// inside the `io::Error`, so a timeout or a broken connection while a file streams is
/// reported as one (`files::read_failure` takes it back out).
struct Body(ureq::BodyReader<'static>);

impl Read for Body {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(|error| {
            let kind = error.kind();
            io::Error::new(kind, fetch_error(ureq::Error::from(error), Phase::Body))
        })
    }
}

/// The [`FetchError`] for one of ureq's errors, by dekto-net's shared classes. Where this
/// crate maps a class differently from app fetch, [`Failure`] documents the difference.
fn fetch_error(error: ureq::Error, phase: Phase) -> FetchError {
    let failure = transport::classify(&error, phase);
    let opaque = TransportError(Box::new(error));
    match failure {
        Failure::Timeout(transport::Timeout::Connect) => FetchError::Timeout(Timeout::Connect),
        Failure::Timeout(transport::Timeout::Read) => FetchError::Timeout(Timeout::Read),
        Failure::Timeout(transport::Timeout::Deadline) => FetchError::Timeout(Timeout::Deadline),
        Failure::Certificate => FetchError::Certificate(opaque),
        Failure::Tls => FetchError::Tls(opaque),
        // A connection that breaks partway through a file is reported as one that could
        // not be kept, as it was before the classes were shared.
        Failure::Connect | Failure::BodyBroken => FetchError::Connect(opaque),
        Failure::Refused | Failure::Protocol => FetchError::Protocol(opaque),
    }
}

#[cfg(test)]
mod tests {
    use ureq::config::AutoHeaderValue;

    use super::*;

    /// The production agent's trust, as ureq holds it: Mozilla's roots named explicitly,
    /// `https://` only, identity offered. dekto-net pins the opposite choices for app fetch.
    #[test]
    fn the_built_agent_trusts_mozillas_roots_over_https_only() {
        let agent = Agent::new(&HttpsConfig::default());
        let config = agent.agent.config();
        assert!(
            matches!(config.tls_config().root_certs(), RootCerts::WebPki),
            "{:?}",
            config.tls_config().root_certs()
        );
        assert!(config.https_only());
        assert!(
            matches!(config.accept_encoding(), AutoHeaderValue::Provided(value) if value.as_str() == "identity"),
            "{:?}",
            config.accept_encoding()
        );
    }

    /// The two classes this crate reports differently from app fetch keep their old
    /// mapping: a body that breaks off is `Connect`, a request ureq refuses is `Protocol`.
    #[test]
    fn the_classes_app_fetch_maps_differently_keep_this_crates_mapping() {
        let reset = || ureq::Error::Io(io::Error::from(io::ErrorKind::ConnectionReset));
        assert!(matches!(
            fetch_error(reset(), Phase::Body),
            FetchError::Connect(_)
        ));
        assert!(matches!(
            fetch_error(reset(), Phase::Exchange),
            FetchError::Connect(_)
        ));
        assert!(matches!(
            fetch_error(ureq::Error::BadUri("x".to_owned()), Phase::Exchange),
            FetchError::Protocol(_)
        ));
        assert!(matches!(
            fetch_error(ureq::Error::Timeout(ureq::Timeout::Global), Phase::Body),
            FetchError::Timeout(Timeout::Deadline)
        ));
    }
}
