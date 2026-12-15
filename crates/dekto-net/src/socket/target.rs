//! Where a socket connects to, judged by `fetch`'s policy.

use dekto_core::http::{HttpError, HttpUrl};
use url::{Host, Url};

use crate::policy;

/// A URL the policy admitted for a socket.
pub(super) struct Target {
    /// The URL under `fetch`'s name for its scheme.
    pub(super) url: Url,
    pub(super) host: Host<String>,
    pub(super) port: u16,
    /// Whether the connection is over TLS.
    pub(super) secure: bool,
}

impl Target {
    /// Judges `url` as [`policy::check`] judges the same URL with `https` for `wss` and `http`
    /// for `ws`. The two schemes of `fetch` are taken too, as the WebSocket standard has it.
    ///
    /// # Errors
    /// `InvalidArgument` for a URL that does not parse or has a fragment, and `Denied` as the
    /// policy says.
    pub(super) fn new(url: &HttpUrl) -> Result<Self, HttpError> {
        let mut url = policy::parse(url)?;
        if url.fragment().is_some() {
            return Err(HttpError::InvalidArgument);
        }
        let scheme = match url.scheme() {
            "wss" => Some("https"),
            "ws" => Some("http"),
            _ => None,
        };
        if let Some(scheme) = scheme {
            url.set_scheme(scheme)
                .map_err(|()| HttpError::InvalidArgument)?;
        }
        policy::check(&url)?;
        let (Some(host), Some(port)) = (url.host(), url.port_or_known_default()) else {
            return Err(HttpError::InvalidArgument);
        };
        Ok(Self {
            host: host.to_owned(),
            port,
            secure: url.scheme() == "https",
            url,
        })
    }
}
