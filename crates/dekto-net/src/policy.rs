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
//! - A redirect never moves a request onto this machine from elsewhere. A target that names
//!   this machine (loopback, `0.0.0.0` or `localhost`, however spelled) is refused unless
//!   the URL that answered with the redirect names it too, over http or https and on any
//!   port. So a server elsewhere cannot steer an app's request at a local service: a request
//!   reaches one only when the app asked for a local URL and every hop since stayed local.
//!
//! No port is refused: the app's own code chooses its URLs, so the Fetch standard's bad-port
//! list, which protects other origins from a hostile page, has no page to protect against.
//! The redirect rule above covers the one case where a server, not the app, picks the port.

use std::net::{Ipv4Addr, Ipv6Addr};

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

/// Whether the policy admits a redirect from `from`, the URL whose response redirected, to
/// `to`: [`check`] on `to`, and `to` may name this machine only if `from` does.
///
/// # Errors
/// `Denied` when [`check`] refuses `to`, or when `to` names this machine and `from` does
/// not.
pub fn check_redirect(from: &Url, to: &Url) -> Result<(), HttpError> {
    check(to)?;
    if names_this_machine(to) && !names_this_machine(from) {
        return Err(HttpError::Denied);
    }
    Ok(())
}

/// Whether `url`'s host is this machine, as far as the URL alone says: `localhost` and
/// names under it, with or without a trailing dot; 127.0.0.0/8 and 0.0.0.0, which a
/// connect sends to this machine; `::1`, and IPv6 forms of those IPv4 addresses (`::`,
/// `[::ffff:127.0.0.1]`). Wider than the list plain http may reach, so that an https
/// redirect cannot use a spelling that list refuses. A public name that resolves to
/// loopback is not seen here: no name is resolved.
fn names_this_machine(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.strip_suffix('.').unwrap_or(name);
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(Host::Ipv4(address)) => is_local_ipv4(address),
        // `::` is the IPv4-compatible form of 0.0.0.0, so `to_ipv4` covers it; `::1` would
        // map to 0.0.0.1 and is named on its own.
        Some(Host::Ipv6(address)) => {
            address.is_loopback() || address.to_ipv4().is_some_and(is_local_ipv4)
        }
        None => false,
    }
}

/// 127.0.0.0/8 or 0.0.0.0.
fn is_local_ipv4(address: Ipv4Addr) -> bool {
    address.is_loopback() || address.is_unspecified()
}

/// `localhost`, 127.0.0.0/8 or `::1`, exactly as the URL parser normalised the host.
fn is_loopback_literal(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => *name == "localhost",
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => *address == Ipv6Addr::LOCALHOST,
    }
}
