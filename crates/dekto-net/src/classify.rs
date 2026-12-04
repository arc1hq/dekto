//! Every ureq failure mapped to the [`HttpError`] class JS sees. Nothing is dropped: an
//! error that fits no narrower class is `Protocol` (the server sent something this client
//! does not accept) or, while connecting, `Connect`.

use std::io;

use dekto_core::http::HttpError;

/// Where in an exchange the error happened. An I/O error before the response head means
/// the server could not be reached or dropped the connection unanswered; once the head
/// has arrived, the same error means the body broke off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Connecting, sending the request and receiving the response head.
    Exchange,
    /// Reading the response body.
    Body,
}

/// The class of one of ureq's errors.
pub(crate) fn classify(error: &ureq::Error, phase: Phase) -> HttpError {
    match error {
        ureq::Error::Timeout(_) => HttpError::Timeout,
        ureq::Error::Io(error) => classify_io(error, phase),
        ureq::Error::Rustls(rustls::Error::InvalidCertificate(_)) => HttpError::Certificate,
        ureq::Error::Rustls(_)
        | ureq::Error::Tls(_)
        | ureq::Error::TlsRequired
        | ureq::Error::Pem(_) => HttpError::Tls,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => HttpError::Connect,
        // The request was built from validated parts, so ureq refusing it means a value
        // the `http` crate reads more strictly than dekto-core.
        ureq::Error::BadUri(_) | ureq::Error::Http(_) => HttpError::InvalidArgument,
        _ => HttpError::Protocol,
    }
}

/// The class of an I/O error from the transport or ureq's body reader.
pub(crate) fn classify_io(error: &io::Error, phase: Phase) -> HttpError {
    if matches!(
        error.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    ) {
        return HttpError::Timeout;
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
                rustls::Error::InvalidCertificate(_) => HttpError::Certificate,
                _ => HttpError::Tls,
            };
        }
    }
    match phase {
        Phase::Exchange => HttpError::Connect,
        Phase::Body => HttpError::Protocol,
    }
}
