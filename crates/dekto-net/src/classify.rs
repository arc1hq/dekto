//! Every ureq failure as the [`HttpError`] class JS sees: the shared
//! [`transport::classify`], mapped the way app fetch has always
//! reported it. Where dekto-updates maps a class differently, [`Failure`] says so.

use std::io;

use dekto_core::http::HttpError;

use crate::transport::{self, Failure, Phase};

/// The class of one of ureq's errors.
pub(crate) fn classify(error: &ureq::Error, phase: Phase) -> HttpError {
    http_error(transport::classify(error, phase))
}

/// The class of an I/O error from the transport or ureq's body reader.
pub(crate) fn classify_io(error: &io::Error, phase: Phase) -> HttpError {
    http_error(transport::classify_io(error, phase))
}

fn http_error(failure: Failure) -> HttpError {
    match failure {
        Failure::Timeout(_) => HttpError::Timeout,
        Failure::Certificate => HttpError::Certificate,
        Failure::Tls => HttpError::Tls,
        Failure::Connect => HttpError::Connect,
        // A response whose body breaks off is not the response the server announced.
        Failure::BodyBroken | Failure::Protocol => HttpError::Protocol,
        // The request was built from validated parts, so ureq refusing it means a value
        // the `http` crate reads more strictly than dekto-core.
        Failure::Refused => HttpError::InvalidArgument,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two classes dekto-updates reports differently keep app fetch's mapping: a body
    /// that breaks off is `Protocol`, a request ureq refuses is `InvalidArgument`.
    #[test]
    fn the_classes_updates_maps_differently_keep_app_fetchs_mapping() {
        let reset = || io::Error::from(io::ErrorKind::ConnectionReset);
        assert_eq!(classify_io(&reset(), Phase::Body), HttpError::Protocol);
        assert_eq!(classify_io(&reset(), Phase::Exchange), HttpError::Connect);
        assert_eq!(
            classify(&ureq::Error::BadUri("x".to_owned()), Phase::Exchange),
            HttpError::InvalidArgument
        );
        assert_eq!(
            classify(&ureq::Error::Timeout(ureq::Timeout::Global), Phase::Body),
            HttpError::Timeout
        );
    }
}
