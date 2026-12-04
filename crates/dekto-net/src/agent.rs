//! The ureq agent app requests run on: rustls with the ring provider, no proxy, no
//! redirects followed by ureq (every 3xx comes back to [`crate::exchange`], which applies
//! the policy per hop), every status handed back, an explicit response head cap, and
//! `Accept-Encoding: gzip` with the inflation done here rather than by ureq. Certificates
//! are verified against the macOS trust store (net-d Q3).

use std::sync::Arc;

use dekto_core::http::{HttpError, HttpRequest, HttpResponse, MAX_RESPONSE_HEAD_BYTES};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::exchange::{self, Deadline};
use crate::{Cancel, Config, USER_AGENT};

/// An HTTP client. Building it does no network or TLS work; the TLS configuration is built
/// at the first connection, on that request's thread. It keeps idle keep-alive connections
/// between requests run on it.
pub struct Agent {
    pub(crate) agent: ureq::Agent,
    pub(crate) config: Config,
}

impl Agent {
    /// A client with `config`'s timeouts, trusting what the macOS trust store trusts: the
    /// system's roots and any the user or an administrator installed, verified by `SecTrust`.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self::with_roots(config, root_certs())
    }

    /// A client like [`Agent::new`]'s that trusts only `root`, a DER certificate, and none
    /// of the system's roots. Test builds only: an injected root is checked by webpki
    /// (ureq's `RootCerts::Specific`), so it proves the HTTPS exchange, not `SecTrust`.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_test_root(config: &Config, root: &[u8]) -> Self {
        let root = ureq::tls::Certificate::from_der(root).to_owned();
        Self::with_roots(config, RootCerts::new_with_certs(&[root]))
    }

    fn with_roots(config: &Config, roots: RootCerts) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(roots)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .build();
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            // The default reads HTTPS_PROXY and the like from the environment.
            .proxy(None)
            .user_agent(USER_AGENT)
            .accept_encoding("gzip")
            // Methods are checked by dekto-core; ureq would refuse `patch` or `PROPFIND`.
            .allow_non_standard_methods(true)
            .max_response_header_size(MAX_RESPONSE_HEAD_BYTES)
            .timeout_resolve(Some(config.connect_timeout()))
            .timeout_connect(Some(config.connect_timeout()))
            .timeout_per_read(Some(config.idle_timeout()))
            .timeout_per_write(Some(config.idle_timeout()))
            .tls_config(tls)
            .build()
            .into();
        Self {
            agent,
            config: *config,
        }
    }

    /// Runs `request` to completion on the calling thread: the policy on its URL, each hop
    /// with the policy again on its target, then the whole body, inflated if the server
    /// sent gzip. The deadline counts from this call.
    ///
    /// # Errors
    /// `InvalidArgument` when the URL does not parse; `Denied` when the policy refuses it
    /// or a redirect target; `Redirect` for a redirect under redirect mode `error` or past
    /// [`MAX_REDIRECTS`](dekto_core::http::MAX_REDIRECTS); `TooLarge` for a body over
    /// [`MAX_RESPONSE_BYTES`](dekto_core::http::MAX_RESPONSE_BYTES) on the wire or
    /// inflated, or a redirect target over the URL limit; `Protocol` for a malformed or
    /// unsupported response (a head over its cap, a 101, a truncated or corrupt body, a
    /// `Location` that does not parse); `Timeout`, `Connect`, `Tls` and `Certificate` as
    /// [`HttpError`] says; `Stopped` once `cancel` is set (see [`Cancel`]).
    pub fn execute(
        &self,
        request: &HttpRequest,
        cancel: &Cancel,
    ) -> Result<HttpResponse, HttpError> {
        let deadline = Deadline::start(self.config.deadline());
        exchange::run(self, request, cancel, &deadline)
    }
}

/// The trust anchors for app traffic: the platform verifier, so a certificate the Mac
/// trusts (an enterprise CA, a TLS-inspecting proxy's root) is trusted here too, unlike
/// dekto-updates, which keeps Mozilla's roots. The one place that chooses them.
fn root_certs() -> RootCerts {
    RootCerts::PlatformVerifier
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_traffic_is_verified_by_the_platform() {
        assert!(matches!(root_certs(), RootCerts::PlatformVerifier));
    }
}
