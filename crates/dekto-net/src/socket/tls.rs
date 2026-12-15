//! A socket's TLS: the certificate check `fetch` makes, on a connection this crate drives
//! itself.

use std::sync::Arc;

use dekto_core::http::HttpError;
use rustls::client::Resumption;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ALL_VERSIONS, ClientConfig, ClientConnection, RootCertStore};
use rustls_platform_verifier::Verifier;
use ureq::tls::RootCerts;
use url::Host;

use super::codec::FRAME_BYTES;

/// Most plaintext rustls encrypts ahead of the connection taking it. It is handed one frame at
/// a time, so this is never what stops a write, and what rustls holds stays near one frame.
const SEND_BUFFER_BYTES: usize = 2 * FRAME_BYTES;

/// The client's side of a TLS connection to `host`, verified against `roots` the way ureq
/// verifies `fetch`'s: `roots` are the ones of the client's own [`Agent`](crate::Agent), so
/// the choice between them is made in one place for both. Nothing is sent yet.
///
/// # Errors
/// `Tls` for a host no certificate can name, for roots of a kind app traffic never uses, and
/// when rustls refuses the configuration.
pub(super) fn connection(
    roots: &RootCerts,
    host: &Host<String>,
) -> Result<ClientConnection, HttpError> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(ALL_VERSIONS)
        .map_err(|_| HttpError::Tls)?;
    let mut config = match roots {
        RootCerts::PlatformVerifier => {
            let verifier = Verifier::new(provider).map_err(|_| HttpError::Tls)?;
            // "Dangerous" is rustls' name for every verifier that is not its own.
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth()
        }
        RootCerts::Specific(certificates) => {
            let mut store = RootCertStore::empty();
            store.add_parsable_certificates(
                certificates
                    .iter()
                    .map(|certificate| CertificateDer::from(certificate.der())),
            );
            builder.with_root_certificates(store).with_no_client_auth()
        }
        // No other roots stand in for the ones that were asked for.
        _ => return Err(HttpError::Tls),
    };
    // One configuration per connection, so there is nothing to resume.
    config.resumption = Resumption::disabled();
    let name = match host {
        Host::Domain(name) => ServerName::try_from(name.clone()).map_err(|_| HttpError::Tls)?,
        Host::Ipv4(address) => ServerName::from(std::net::IpAddr::V4(*address)),
        Host::Ipv6(address) => ServerName::from(std::net::IpAddr::V6(*address)),
    };
    let mut connection =
        ClientConnection::new(Arc::new(config), name).map_err(|_| HttpError::Tls)?;
    connection.set_buffer_limit(Some(SEND_BUFFER_BYTES));
    Ok(connection)
}
