use super::{HostApiError, HostApiPolicy, validate_url};
use std::net::{Ipv4Addr, Ipv6Addr};

/// One of the only schemes native policy can grant in v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlScheme {
    /// Encrypted web URL.
    Https,
    /// Unencrypted web URL, requiring native opt-in.
    Http,
    /// Single address, requiring native opt-in.
    Mailto,
}

/// A policy-checked URI borrowing the exact input; diagnostics redact its contents.
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedUrl<'a> {
    original: &'a str,
    scheme: UrlScheme,
    host: Option<&'a str>,
    port: Option<u16>,
}

impl std::fmt::Debug for ParsedUrl<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ParsedUrl(<redacted>)")
    }
}

impl ParsedUrl<'_> {
    /// Exact checked input, without normalization or decoding.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.original
    }

    /// Case-insensitively recognized, exactly matched scheme.
    #[must_use]
    pub const fn scheme(&self) -> UrlScheme {
        self.scheme
    }

    /// Original HTTP(S) host (brackets excluded for IPv6); absent for mailto.
    #[must_use]
    pub const fn host(&self) -> Option<&str> {
        self.host
    }

    /// Explicit HTTP(S) port, including zero; absent when omitted or for mailto.
    #[must_use]
    pub const fn port(&self) -> Option<u16> {
        self.port
    }
}

/// Checks the closed v1 URI grammar and native grants without allocation or OS work.
///
/// HTTP(S) accepts ASCII DNS names, canonical dotted IPv4, or bracketed IPv6,
/// optional decimal u16 ports, and RFC 3986 ASCII path/query/fragment characters.
/// Mailto accepts one ASCII dot-atom addr-spec whose local part uses only letters, digits
/// and `` !$&'*+-/=_~. `` (never a leading `//`), with a DNS/IPv4 domain and no escapes.
/// Unsupported schemes need only pass the wire lexical grammar and are denied.
///
/// # Errors
/// Returns `TooLarge`, `InvalidArgument`, or `Denied`; errors never contain input.
pub fn check_url<'a>(url: &'a str, policy: &HostApiPolicy) -> Result<ParsedUrl<'a>, HostApiError> {
    validate_url(url)?;
    let (scheme_text, rest) = url.split_once(':').ok_or(HostApiError::InvalidArgument)?;
    let (scheme, allowed) = if scheme_text.eq_ignore_ascii_case("https") {
        (UrlScheme::Https, policy.allow_https)
    } else if scheme_text.eq_ignore_ascii_case("http") {
        (UrlScheme::Http, policy.allow_http)
    } else if scheme_text.eq_ignore_ascii_case("mailto") {
        (UrlScheme::Mailto, policy.allow_mailto)
    } else {
        return Err(HostApiError::Denied);
    };
    let (host, port) = if scheme == UrlScheme::Mailto {
        validate_mailto(rest)?;
        (None, None)
    } else {
        let authority_and_tail = rest
            .strip_prefix("//")
            .ok_or(HostApiError::InvalidArgument)?;
        let authority_end = authority_and_tail
            .find(['/', '?', '#'])
            .unwrap_or(authority_and_tail.len());
        let (authority, tail) = authority_and_tail.split_at(authority_end);
        validate_tail(tail)?;
        let (host, port) = parse_authority(authority)?;
        (Some(host), port)
    };
    if !allowed {
        return Err(HostApiError::Denied);
    }
    Ok(ParsedUrl {
        original: url,
        scheme,
        host,
        port,
    })
}

fn parse_authority(authority: &str) -> Result<(&str, Option<u16>), HostApiError> {
    let (host, port_text) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, remainder) = bracketed
            .split_once(']')
            .ok_or(HostApiError::InvalidArgument)?;
        host.parse::<Ipv6Addr>()
            .map_err(|_| HostApiError::InvalidArgument)?;
        let port = if remainder.is_empty() {
            None
        } else {
            Some(
                remainder
                    .strip_prefix(':')
                    .ok_or(HostApiError::InvalidArgument)?,
            )
        };
        (host, port)
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(host, port)| (host, Some(port)));
        validate_host(host)?;
        (host, port)
    };
    let port = port_text
        .map(|text| {
            if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(HostApiError::InvalidArgument);
            }
            text.parse::<u16>()
                .map_err(|_| HostApiError::InvalidArgument)
        })
        .transpose()?;
    Ok((host, port))
}

fn validate_host(host: &str) -> Result<(), HostApiError> {
    let name = host.strip_suffix('.').unwrap_or(host);
    if name.is_empty() || name.len() > 253 {
        return Err(HostApiError::InvalidArgument);
    }
    // Numeric-ending names can be interpreted as legacy IPv4 by platform parsers.
    if name.rsplit('.').next().is_some_and(|label| {
        label.bytes().all(|byte| byte.is_ascii_digit())
            || label
                .strip_prefix("0x")
                .or_else(|| label.strip_prefix("0X"))
                .is_some_and(|digits| {
                    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
    }) {
        return name
            .parse::<Ipv4Addr>()
            .map(|_| ())
            .map_err(|_| HostApiError::InvalidArgument);
    }
    for label in name.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return Err(HostApiError::InvalidArgument);
        }
    }
    Ok(())
}

fn validate_tail(tail: &str) -> Result<(), HostApiError> {
    let mut fragment = false;
    for byte in tail.bytes() {
        if byte == b'#' {
            if fragment {
                return Err(HostApiError::InvalidArgument);
            }
            fragment = true;
        } else if !byte.is_ascii_alphanumeric() && !b"-._~!$&'()*+,;=:@/%?".contains(&byte) {
            return Err(HostApiError::InvalidArgument);
        }
    }
    Ok(())
}

fn validate_mailto(address: &str) -> Result<(), HostApiError> {
    let (local, domain) = address
        .split_once('@')
        .ok_or(HostApiError::InvalidArgument)?;
    // The local-part set is the RFC 5322 atext subset that Foundation keeps unchanged:
    // it percent-encodes `` ` { | } ^ ``, and reads a leading `//` as an authority.
    // Accepting either would admit, and charge, a request the adapter must refuse.
    if local.is_empty()
        || local.starts_with('.')
        || local.starts_with("//")
        || local.ends_with('.')
        || local.contains("..")
        || !local
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!$&'*+-/=_~.".contains(&byte))
    {
        return Err(HostApiError::InvalidArgument);
    }
    validate_host(domain)
}
