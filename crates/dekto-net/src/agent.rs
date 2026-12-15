//! The ureq agent app requests run on, built by [`crate::transport`]: plain `http://`
//! allowed (the policy admits it to loopback only), any method token dekto-core accepted,
//! and `Accept-Encoding: gzip` with the inflation done here rather than by ureq. Every 3xx
//! comes back to [`crate::exchange`], which applies the policy per hop. Certificates are
//! verified against the macOS trust store (net-d Q3).

use std::time::Instant;

use dekto_core::http::{HttpError, HttpRequest, HttpResponse};
use ureq::tls::RootCerts;

use crate::exchange::{self, Bound, OpenResponse};
use crate::transport::{self, Deadline, Methods, Offer, Schemes, Settings};
use crate::{Cancel, Config, USER_AGENT, body};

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
        let agent = transport::agent(Settings {
            roots,
            // The policy, not ureq, decides where plain http may go.
            schemes: Schemes::HttpsAndHttp,
            offer: Offer::Gzip,
            // Methods are checked by dekto-core; ureq would refuse `patch` or `PROPFIND`.
            methods: Methods::Any,
            user_agent: USER_AGENT,
            connect_timeout: config.connect_timeout(),
            idle_timeout: config.idle_timeout(),
        });
        Self {
            agent,
            config: *config,
        }
    }

    /// The roots its certificates are checked against, for the connections this crate makes
    /// without ureq.
    pub(crate) fn roots(&self) -> &RootCerts {
        self.agent.config().tls_config().root_certs()
    }

    /// Runs `request` on the calling thread until its final response's head has arrived: the
    /// policy on its URL, then each hop with the policy again on its target. The body stays on
    /// the connection for the caller to read. The deadline counts from this call and bounds
    /// the body too until it is a stream (see [`StreamSwitch`](crate::StreamSwitch)).
    ///
    /// Each phase before the head (the name lookup, the connect, sending the head, sending
    /// the body, receiving the head) is held to what was left of the deadline when its hop
    /// began, not their sum. So a server that uses up several of them can keep this call
    /// waiting past the deadline; the body then fails `Timeout` at its first read unless it
    /// is a stream.
    ///
    /// # Errors
    /// As [`Agent::execute`] up to the head. A body's size is not judged here, whatever its
    /// `Content-Length` announces.
    pub fn open<'cancel>(
        &self,
        request: &HttpRequest,
        cancel: &'cancel Cancel,
    ) -> Result<OpenResponse<'cancel>, HttpError> {
        let deadline = Deadline::new(Instant::now(), self.config.deadline());
        exchange::open(self, request, cancel, deadline, Bound::Head)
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
    /// unsupported response (a head over its cap, a 101, a corrupt body, a `Location` that
    /// does not parse); `Broken` for a connection that ends before the body does;
    /// `Timeout`, `Connect`, `Tls` and `Certificate` as [`HttpError`] says; `Stopped` once
    /// `cancel` is set (see [`Cancel`]).
    pub fn execute(
        &self,
        request: &HttpRequest,
        cancel: &Cancel,
    ) -> Result<HttpResponse, HttpError> {
        let deadline = Deadline::new(Instant::now(), self.config.deadline());
        let OpenResponse { head, body } =
            exchange::open(self, request, cancel, deadline, Bound::Exchange)?;
        Ok(HttpResponse {
            status: head.status,
            headers: head.headers,
            url: head.url,
            redirected: head.redirected,
            body: body::read_whole(body)?,
        })
    }
}

/// The trust anchors for app traffic, requests and sockets ([`Agent::roots`]): the platform
/// verifier, so a certificate the Mac trusts (an enterprise CA, a TLS-inspecting proxy's root)
/// is trusted here too, unlike dekto-updates, which keeps Mozilla's roots. The one place that
/// chooses them.
fn root_certs() -> RootCerts {
    RootCerts::PlatformVerifier
}

#[cfg(test)]
mod tests {
    use ureq::config::AutoHeaderValue;

    use super::*;

    #[test]
    fn app_traffic_is_verified_by_the_platform() {
        assert!(matches!(root_certs(), RootCerts::PlatformVerifier));
    }

    /// The production agent's trust, as ureq holds it: the platform verifier, plain http
    /// left to the policy, gzip offered. dekto-updates pins the opposite choices on its own.
    #[test]
    fn the_built_agent_trusts_the_platform_and_offers_gzip() {
        let agent = Agent::new(&Config::default());
        let config = agent.agent.config();
        assert!(
            matches!(
                config.tls_config().root_certs(),
                RootCerts::PlatformVerifier
            ),
            "{:?}",
            config.tls_config().root_certs()
        );
        assert!(!config.https_only());
        assert!(
            matches!(config.accept_encoding(), AutoHeaderValue::Provided(value) if value.as_str() == "gzip"),
            "{:?}",
            config.accept_encoding()
        );
    }
}
