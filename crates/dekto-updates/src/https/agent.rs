//! The production [`Transport`]: ureq 3 over rustls (ring), verifying certificates against
//! Mozilla's root set (webpki-roots). The only production file that names an HTTP or TLS
//! crate; the other is the test server, `testing::tls`, built only for tests. ureq is told
//! to hand every status back, follow no redirect, use no proxy, send
//! `Accept-Encoding: identity` and this crate's `User-Agent`, and decompress nothing (its
//! gzip and brotli features are off).

use std::io::{self, Read};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use super::{FetchError, HttpsConfig, Response, Timeout, Transport, TransportError, USER_AGENT};

/// An HTTP client for one check. Building it does no network or TLS work; the TLS
/// configuration is built at the first connection, on the check's thread.
pub(crate) struct Agent {
    pub(super) agent: ureq::Agent,
}

impl Agent {
    /// A client with `config`'s timeouts and trust anchors.
    pub(crate) fn new(config: &HttpsConfig) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(roots(config))
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            // The default reads HTTPS_PROXY and the like from the environment.
            .proxy(None)
            .user_agent(USER_AGENT)
            .accept_encoding("identity")
            .timeout_resolve(Some(config.connect_timeout))
            .timeout_connect(Some(config.connect_timeout))
            .timeout_per_read(Some(config.read_timeout))
            .timeout_per_write(Some(config.read_timeout))
            .tls_config(tls)
            .build()
            .into();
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
            .map_err(fetch_error)?;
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

/// A response body whose read errors carry the [`FetchError`] they stand for, so a timeout
/// or a broken connection while a file streams is reported as one.
struct Body(ureq::BodyReader<'static>);

impl Read for Body {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer).map_err(|error| {
            let kind = error.kind();
            io::Error::new(kind, fetch_error(ureq::Error::from(error)))
        })
    }
}

/// The [`FetchError`] for one of ureq's errors.
fn fetch_error(error: ureq::Error) -> FetchError {
    let kind = classify(&error);
    let opaque = TransportError(Box::new(error));
    match kind {
        Kind::Timeout(timeout) => FetchError::Timeout(timeout),
        Kind::Certificate => FetchError::Certificate(opaque),
        Kind::Tls => FetchError::Tls(opaque),
        Kind::Connect => FetchError::Connect(opaque),
        Kind::Protocol => FetchError::Protocol(opaque),
    }
}

/// What a ureq error stands for.
enum Kind {
    Timeout(Timeout),
    Certificate,
    Tls,
    Connect,
    Protocol,
}

fn classify(error: &ureq::Error) -> Kind {
    // rustls reports a failed handshake (a certificate that does not verify included) as
    // an I/O error holding its own error, which ureq passes on as `Error::Io`.
    let tls = |error: &io::Error| {
        error
            .get_ref()
            .and_then(|inner| inner.downcast_ref::<rustls::Error>())
            .map(|tls| matches!(tls, rustls::Error::InvalidCertificate(_)))
    };
    match error {
        ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => {
            Kind::Timeout(Timeout::Connect)
        }
        ureq::Error::Timeout(ureq::Timeout::Global | ureq::Timeout::PerCall) => {
            Kind::Timeout(Timeout::Deadline)
        }
        ureq::Error::Timeout(_) => Kind::Timeout(Timeout::Read),
        ureq::Error::Io(error)
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Kind::Timeout(Timeout::Read)
        }
        ureq::Error::Rustls(rustls::Error::InvalidCertificate(_)) => Kind::Certificate,
        ureq::Error::Io(error) if tls(error) == Some(true) => Kind::Certificate,
        ureq::Error::Io(error) if tls(error) == Some(false) => Kind::Tls,
        ureq::Error::Rustls(_)
        | ureq::Error::Tls(_)
        | ureq::Error::TlsRequired
        | ureq::Error::Pem(_) => Kind::Tls,
        ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => {
            Kind::Connect
        }
        _ => Kind::Protocol,
    }
}
