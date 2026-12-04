//! Which URLs a request may reach, judged on a parsed WHATWG URL for the request's URL and
//! again for every redirect target.
//!
//! - `https://` to any host.
//! - `http://` only to loopback, written as a literal: `localhost`, an IPv4 address in
//!   127.0.0.0/8 (`127.1` parses to `127.0.0.1`) or `[::1]`. A name that resolves to
//!   loopback does not count, nor does `localhost.` with a trailing dot or the IPv4-mapped
//!   `[::ffff:127.0.0.1]`: what is not on that list is refused. Nothing in clear text
//!   leaves the machine.
//! - Every other scheme (`file:`, `data:`, `blob:`, `ftp:`, custom ones) is refused.
//! - A URL that names a user or a password is refused: credentials go in headers.
//!
//! No port is refused: the app's own code chooses its URLs, so the Fetch standard's bad-port
//! list, which protects other origins from a hostile page, has no page to protect against.

use std::net::Ipv6Addr;

use dekto_core::http::{HttpError, HttpUrl};
use url::{Host, Url};

#[cfg(test)]
mod tests;

/// Parses a request's URL as a WHATWG URL. It does not apply the policy; [`check`] does.
///
/// # Errors
/// `InvalidArgument` when `url` does not parse.
pub fn parse(url: &HttpUrl) -> Result<Url, HttpError> {
    Url::parse(url.as_str()).map_err(|_| HttpError::InvalidArgument)
}

/// Whether the policy admits `url`.
///
/// # Errors
/// `Denied` for a scheme other than `http` and `https`, for `http` to a host that is not a
/// loopback literal, and for a URL with a user name or password.
pub fn check(url: &Url) -> Result<(), HttpError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(HttpError::Denied);
    }
    let admitted = match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("http", Some(host)) => is_loopback_literal(&host),
        _ => false,
    };
    if admitted {
        Ok(())
    } else {
        Err(HttpError::Denied)
    }
}

/// `localhost`, 127.0.0.0/8 or `::1`, exactly as the URL parser normalised the host.
fn is_loopback_literal(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => *name == "localhost",
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => *address == Ipv6Addr::LOCALHOST,
    }
}
