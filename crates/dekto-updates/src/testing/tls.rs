//! This crate's HTTPS client configured to trust dekto-net's loopback HTTPS test server
//! (`dekto_net::testing::tls`), for this crate's TLS tests and, through the `test-support`
//! feature, the runner's. The server, its replies and the test-only root live in dekto-net.

use dekto_net::testing::tls::TEST_ROOT;

use crate::HttpsConfig;

/// [`HttpsConfig::default`]'s timeouts, trusting only dekto-net's test-only root, the one
/// `dekto_net::testing::tls::TlsServer`'s certificate is signed by.
#[must_use]
pub fn trusted() -> HttpsConfig {
    HttpsConfig::default().with_test_root(TEST_ROOT.to_vec())
}
