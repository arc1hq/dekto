//! The ureq transport both HTTP stacks run on: app fetch's [`Agent`](crate::Agent) and
//! dekto-updates' HTTPS source. One builder, one classification of ureq's errors and one
//! deadline, so the two cannot drift apart where they agree.
//!
//! Every setting that decides whom a client trusts or what it may send is a required field
//! of [`Settings`], with no default: the roots, whether plain `http://` is refused, the
//! `Accept-Encoding` offered. Neither crate can pick up the other's policy by leaving a field
//! out. What both always get: rustls with the ring provider, no proxy (ureq's default reads
//! `HTTPS_PROXY` from the environment), no redirect followed by ureq, every status handed
//! back, nothing decompressed by ureq (its `gzip` and `brotli` features stay off, unit
//! net-d), and a response head cap of
//! [`dekto_core::http::MAX_RESPONSE_HEAD_BYTES`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use dekto_core::http::MAX_RESPONSE_HEAD_BYTES;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

mod classify;

pub use classify::{Failure, Phase, Timeout, classify, classify_io};

/// Which URL schemes a client connects to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schemes {
    /// `https://` only: ureq refuses an `http://` URL before connecting
    /// (`RequireHttpsOnly`, classified [`Failure::Protocol`]).
    HttpsOnly,
    /// `https://` and plain `http://`; the caller's policy decides which URLs may use which.
    HttpsAndHttp,
}

/// The `Accept-Encoding` every request carries unless it sets its own. ureq decompresses
/// nothing either way; a caller that offers gzip inflates it itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// `identity`: the server is asked not to encode the body.
    Identity,
    /// `gzip`.
    Gzip,
}

/// Which request methods ureq sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Methods {
    /// Only the methods ureq knows (`GET`, `POST`, …).
    Standard,
    /// Any method token, as the caller checked it (`PROPFIND`, `patch`).
    Any,
}

/// Everything a caller decides about its client. There is no `Default`: each field is a
/// choice its caller writes out.
#[derive(Debug)]
pub struct Settings {
    /// The trust anchors certificates are verified against.
    pub roots: RootCerts,
    /// Whether plain `http://` is refused.
    pub schemes: Schemes,
    /// The `Accept-Encoding` offered.
    pub offer: Offer,
    /// The methods ureq sends.
    pub methods: Methods,
    /// The `User-Agent` every request carries unless it sets its own.
    pub user_agent: &'static str,
    /// The bound on each name lookup and, separately, each connect with its TLS handshake.
    pub connect_timeout: Duration,
    /// The bound on the wait between two reads or two writes of a connection.
    pub idle_timeout: Duration,
}

/// A ureq agent built from `settings`. Building it does no network or TLS work; the TLS
/// configuration is built at the first connection, on that request's thread.
#[must_use]
pub fn agent(settings: Settings) -> ureq::Agent {
    let Settings {
        roots,
        schemes,
        offer,
        methods,
        user_agent,
        connect_timeout,
        idle_timeout,
    } = settings;
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(roots)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    ureq::Agent::config_builder()
        .https_only(schemes == Schemes::HttpsOnly)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        // The default reads HTTPS_PROXY and the like from the environment.
        .proxy(None)
        .user_agent(user_agent)
        .accept_encoding(match offer {
            Offer::Identity => "identity",
            Offer::Gzip => "gzip",
        })
        .allow_non_standard_methods(methods == Methods::Any)
        // ureq's own default is the same 64 KiB; set here so it cannot change underneath.
        .max_response_header_size(MAX_RESPONSE_HEAD_BYTES)
        .timeout_resolve(Some(connect_timeout))
        .timeout_connect(Some(connect_timeout))
        .timeout_per_read(Some(idle_timeout))
        .timeout_per_write(Some(idle_timeout))
        .tls_config(tls)
        .build()
        .into()
}

/// A whole-exchange bound: `budget` after `start`, on whatever clock the caller reads.
/// Kept as a start and a length, so no instant is computed that could overflow.
#[derive(Debug, Clone, Copy)]
pub struct Deadline {
    start: Instant,
    budget: Duration,
}

impl Deadline {
    /// A bound of `budget` counted from `start`.
    #[must_use]
    pub fn new(start: Instant, budget: Duration) -> Self {
        Self { start, budget }
    }

    /// What is left of the budget at `now`, or `None` once it is spent. A `now` before the
    /// start counts as the start.
    #[must_use]
    pub fn remaining(self, now: Instant) -> Option<Duration> {
        self.budget
            .checked_sub(now.saturating_duration_since(self.start))
            .filter(|remaining| !remaining.is_zero())
    }
}

#[cfg(test)]
mod tests;
