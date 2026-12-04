//! The ureq agent app requests run on: rustls with the ring provider, no proxy, no
//! redirects followed by ureq (every 3xx comes back to [`crate::exchange`], which applies
//! the policy per hop), every status handed back, an explicit response head cap, and
//! `Accept-Encoding: gzip` with the inflation done here rather than by ureq.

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
    /// A client with `config`'s timeouts, trusting Mozilla's root certificates.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(root_certs())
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

/// The trust anchors for app traffic: Mozilla's roots from webpki-roots, as dekto-updates
/// uses. The one place that chooses them.
fn root_certs() -> RootCerts {
    RootCerts::WebPki
}
