//! Every ureq failure mapped to a [`Failure`], the one classification app fetch and
//! dekto-updates share. Nothing is dropped: an error that fits no narrower class is
//! [`Failure::Protocol`] or, while connecting, [`Failure::Connect`].

use std::io;

/// What a ureq error stands for, before either crate names it.
///
/// Where app fetch (`dekto_core::http::HttpError`) and dekto-updates (`FetchError`) agree, a
/// variant is one class for both. Where they disagree, the variant exists so that each
/// keeps what it has always reported; this table is the one place the differences are
/// written down, and neither crate's mapping has a catch-all arm:
///
/// | Failure                | app fetch         | dekto-updates                        |
/// | ---------------------- | ----------------- | ------------------------------------ |
/// | `Timeout(_)`           | `Timeout`         | `Timeout(Connect / Read / Deadline)` |
/// | [`Failure::BodyBroken`] | `Broken`          | `Connect`                            |
/// | [`Failure::Refused`]    | `InvalidArgument` | `Protocol`                           |
///
/// Every other variant maps to the class of the same name in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// A name lookup or connect, a read or write, or the whole exchange ran out of time.
    Timeout(Timeout),
    /// The server's certificate did not verify against the trust anchors.
    Certificate,
    /// The TLS connection failed for another reason.
    Tls,
    /// The host was not found or refused the connection, or the connection broke before the
    /// response head arrived.
    Connect,
    /// The connection broke or ended early while the body was being read: a reset, or a
    /// close before the `Content-Length` or the last chunk. ureq gives one error for all of
    /// them, so nothing here tells a reset from a clean close. App fetch reports a broken
    /// connection (`Broken`); dekto-updates reports the source as unreachable (`Connect`).
    BodyBroken,
    /// ureq refused to build the request from its parts (`BadUri`, `Http`). App fetch built
    /// them from validated values, so it reports `InvalidArgument`: a value the `http` crate
    /// reads more strictly than dekto-core. dekto-updates sends only URLs its own rule
    /// accepted and reports `Protocol`.
    Refused,
    /// The server sent something ureq does not accept (a malformed or oversized head, a
    /// broken chunk, an unsupported version), or anything else ureq reports, an `http://` URL
    /// under [`Schemes::HttpsOnly`](super::Schemes::HttpsOnly) included.
    Protocol,
}

/// Which limit a [`Failure::Timeout`] reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timeout {
    /// A name lookup or a connect, its TLS handshake included.
    Connect,
    /// The wait for one read or write.
    Read,
    /// The whole exchange's deadline.
    Deadline,
}

/// Where in an exchange an error happened. An I/O error before the response head means the
/// server could not be reached or dropped the connection unanswered; once the head has
/// arrived, the same error means the body broke off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Connecting, sending the request and receiving the response head.
    Exchange,
    /// Reading the response body.
    Body,
}

/// The class of one of ureq's errors.
#[must_use]
pub fn classify(error: &ureq::Error, phase: Phase) -> Failure {
    match error {
        ureq::Error::Timeout(ureq::Timeout::Resolve | ureq::Timeout::Connect) => {
            Failure::Timeout(Timeout::Connect)
        }
        ureq::Error::Timeout(ureq::Timeout::Global | ureq::Timeout::PerCall) => {
            Failure::Timeout(Timeout::Deadline)
        }
        ureq::Error::Timeout(_) => Failure::Timeout(Timeout::Read),
        ureq::Error::Io(error) => classify_io(error, phase),
        ureq::Error::Rustls(rustls::Error::InvalidCertificate(_)) => Failure::Certificate,
        ureq::Error::Rustls(_)
        | ureq::Error::Tls(_)
        | ureq::Error::TlsRequired
        | ureq::Error::Pem(_) => Failure::Tls,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => Failure::Connect,
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => Failure::Refused,
        _ => Failure::Protocol,
    }
}

/// The class of an I/O error from the transport or ureq's body reader.
#[must_use]
pub fn classify_io(error: &io::Error, phase: Phase) -> Failure {
    if matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) {
        return Failure::Timeout(Timeout::Read);
    }
    if let Some(inner) = error.get_ref() {
        // ureq's body reader wraps its own errors in an I/O error.
        if let Some(ureq) = inner.downcast_ref::<ureq::Error>() {
            return classify(ureq, phase);
        }
        // rustls reports a failed handshake, a certificate that does not verify included,
        // as an I/O error holding its own error.
        if let Some(tls) = inner.downcast_ref::<rustls::Error>() {
            return match tls {
                rustls::Error::InvalidCertificate(_) => Failure::Certificate,
                _ => Failure::Tls,
            };
        }
    }
    match phase {
        Phase::Exchange => Failure::Connect,
        Phase::Body => Failure::BodyBroken,
    }
}
