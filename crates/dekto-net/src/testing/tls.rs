//! An HTTPS server on 127.0.0.1 with a test-only certificate (`testdata/tls/README.md`), for
//! this crate's TLS tests and, through the `test-support` feature, dekto-updates' and the
//! runner's. It is the [`Loopback`] server with TLS and path-scripted replies on top. A
//! client trusts it only when a test injects [`TEST_ROOT`] (`Agent::with_test_root` here,
//! `HttpsConfig::with_test_root` in dekto-updates); under any production roots its
//! certificate is refused. Nothing here reaches the network, and nothing panics: failures
//! are returned.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::script::Scripts;
use super::{Loopback, Records, Script, read_head};

/// The test-only root certificate (DER) the server's certificate is signed by.
pub const TEST_ROOT: &[u8] = include_bytes!("../../testdata/tls/root.der");

const LEAF: &[u8] = include_bytes!("../../testdata/tls/leaf.der");

const LEAF_KEY: &[u8] = include_bytes!("../../testdata/tls/leaf.key.der");

/// The longest request head the server reads; a longer one is dropped unanswered.
const MAX_HEAD_BYTES: usize = 64 * 1024;

/// The most plaintext given to rustls before its records are taken out: one full record,
/// well within the 64 KiB rustls buffers.
const RECORD_BYTES: usize = 16 * 1024;

/// What the server answers one request with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// `200 OK` with this body and its `Content-Length`.
    Body(Vec<u8>),
    /// These bytes exactly (status line, headers and body), then the connection closes.
    Raw(Vec<u8>),
    /// These bytes, then nothing more until the client closes the connection or the server
    /// is dropped.
    Stall(Vec<u8>),
    /// A head, then each piece when the test releases it, then the connection closes.
    Script(Script),
}

impl Reply {
    /// `404 Not Found` with no body.
    #[must_use]
    pub fn not_found() -> Self {
        Self::Raw(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        )
    }
}

/// Answers each request by its path (`/u/latest.json`).
type Handler = dyn Fn(&str) -> Reply + Send + Sync;

/// An HTTPS server on `127.0.0.1:<free port>` serving one connection at a time, one request
/// per connection. It records each request's head, counts the connections it accepts, and
/// on drop ends the connection it is serving and stops its thread, which it joins.
pub struct TlsServer {
    loopback: Loopback<String>,
    scripts: Scripts,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        // Before the loopback's own drop joins the thread.
        self.scripts.stop();
    }
}

impl TlsServer {
    /// Starts a server that answers each request with what `handler` returns for its path.
    ///
    /// # Errors
    /// Returns why the listener could not be bound, the TLS configuration built, or the
    /// thread started.
    pub fn start(handler: impl Fn(&str) -> Reply + Send + Sync + 'static) -> io::Result<Self> {
        let config = server_config()?;
        let handler: Box<Handler> = Box::new(handler);
        let scripts = Scripts::default();
        let loopback = Loopback::start("tls-test-server", {
            let scripts = scripts.clone();
            move |tcp, heads| serve(tcp, &config, heads, &*handler, &scripts)
        })?;
        Ok(Self { loopback, scripts })
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.loopback.address()
    }

    /// `https://<address><path>`; `path` starts with `/`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("https://{}{path}", self.address())
    }

    /// The head of every request received so far, in order.
    #[must_use]
    pub fn heads(&self) -> Vec<String> {
        self.loopback.records()
    }

    /// How many connections it has accepted, whether or not their handshake completed.
    #[must_use]
    pub fn connections(&self) -> usize {
        self.loopback.connections()
    }
}

/// What a test server does TLS with: the certificate [`TEST_ROOT`] signed, and no client
/// authentication.
pub(super) fn server_config() -> io::Result<Arc<rustls::ServerConfig>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(LEAF.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(LEAF_KEY.to_vec())),
        )
        .map_err(io::Error::other)?;
    Ok(Arc::new(config))
}

/// Reads one request head over TLS, records it, and answers it as `handler` says.
fn serve(
    tcp: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    heads: &Records<String>,
    handler: &Handler,
    scripts: &Scripts,
) -> io::Result<()> {
    let connection = rustls::ServerConnection::new(Arc::clone(config)).map_err(io::Error::other)?;
    let mut stream = rustls::StreamOwned::new(connection, tcp);
    let Some(head) = read_head(&mut stream, MAX_HEAD_BYTES)? else {
        return Ok(());
    };
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    heads.push(head);
    let response = match handler(&path) {
        Reply::Body(body) => [
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .into_bytes(),
            body,
        ]
        .concat(),
        Reply::Raw(bytes) => bytes,
        Reply::Stall(bytes) => {
            stream.write_all(&bytes)?;
            stream.flush()?;
            // Says nothing more until the client closes or the drop shuts the socket.
            let mut byte = [0_u8];
            while stream.read(&mut byte)? != 0 {}
            return Ok(());
        }
        Reply::Script(script) => {
            let rustls::StreamOwned { conn, sock } = &mut stream;
            scripts.play(&script, sock, |piece| seal(conn, piece))?;
            Vec::new()
        }
    };
    stream.write_all(&response)?;
    stream.flush()?;
    stream.conn.send_close_notify();
    stream.flush()
}

/// The TLS records that carry `plain`, with any the connection still had to send before
/// them.
fn seal(connection: &mut rustls::ServerConnection, plain: &[u8]) -> io::Result<Vec<u8>> {
    let mut records = Vec::new();
    for part in plain.chunks(RECORD_BYTES) {
        connection.writer().write_all(part)?;
        while connection.wants_write() {
            connection.write_tls(&mut records)?;
        }
    }
    Ok(records)
}
