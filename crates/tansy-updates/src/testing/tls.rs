//! An HTTPS server on 127.0.0.1 with a test-only certificate (`testdata/tls/README.md`), for
//! this crate's TLS tests and, through the `test-support` feature, the runner's. A client
//! trusts it only through [`trusted`]; under Mozilla's roots its certificate is refused.
//! Nothing here reaches the network, and nothing panics: failures are returned.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::HttpsConfig;

/// The test-only root certificate (DER) the server's certificate is signed by.
pub const TEST_ROOT: &[u8] = include_bytes!("../../testdata/tls/root.der");

const LEAF: &[u8] = include_bytes!("../../testdata/tls/leaf.der");

const LEAF_KEY: &[u8] = include_bytes!("../../testdata/tls/leaf.key.der");

/// The longest request head the server reads; a longer one is dropped unanswered.
const MAX_HEAD_BYTES: usize = 64 * 1024;

/// [`HttpsConfig::default`]'s timeouts, trusting only [`TEST_ROOT`].
#[must_use]
pub fn trusted() -> HttpsConfig {
    HttpsConfig::default().with_test_root(TEST_ROOT.to_vec())
}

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
/// on drop ends a stalled reply and stops its thread, which it joins.
pub struct TlsServer {
    address: SocketAddr,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// What the server's thread and its owner share.
struct Shared {
    heads: Mutex<Vec<String>>,
    connections: AtomicUsize,
    control: Mutex<Control>,
}

/// Whether the server is stopping, and the connection a [`Reply::Stall`] holds open; one
/// lock, so a stall registered after the stop is seen by neither side as running.
#[derive(Default)]
struct Control {
    stopping: bool,
    stalled: Option<TcpStream>,
}

impl Shared {
    fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn heads(&self) -> MutexGuard<'_, Vec<String>> {
        self.heads.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl TlsServer {
    /// Starts a server that answers each request with what `handler` returns for its path.
    ///
    /// # Errors
    /// Returns why the listener could not be bound, the TLS configuration built, or the
    /// thread started.
    pub fn start(handler: impl Fn(&str) -> Reply + Send + Sync + 'static) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(LEAF.to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(LEAF_KEY.to_vec())),
            )
            .map_err(io::Error::other)?,
        );
        let shared = Arc::new(Shared {
            heads: Mutex::default(),
            connections: AtomicUsize::new(0),
            control: Mutex::default(),
        });
        let handler: Box<Handler> = Box::new(handler);
        let thread = std::thread::Builder::new()
            .name("tls-test-server".into())
            .spawn({
                let shared = Arc::clone(&shared);
                move || {
                    for connection in listener.incoming() {
                        let Ok(tcp) = connection else { break };
                        if shared.control().stopping {
                            break;
                        }
                        shared.connections.fetch_add(1, Ordering::SeqCst);
                        // A client that refuses the certificate ends the handshake; that is
                        // a case under test, not a server failure.
                        let _ = serve(tcp, &config, &shared, &*handler);
                    }
                }
            })?;
        Ok(Self {
            address,
            shared,
            thread: Some(thread),
        })
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// `https://<address><path>`; `path` starts with `/`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("https://{}{path}", self.address)
    }

    /// The head of every request received so far, in order.
    #[must_use]
    pub fn heads(&self) -> Vec<String> {
        self.shared.heads().clone()
    }

    /// How many connections it has accepted, whether or not their handshake completed.
    #[must_use]
    pub fn connections(&self) -> usize {
        self.shared.connections.load(Ordering::SeqCst)
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        {
            let mut control = self.shared.control();
            control.stopping = true;
            if let Some(stalled) = control.stalled.take() {
                // Ends the stalled reply's wait for the client, on both sides.
                let _ = stalled.shutdown(Shutdown::Both);
            }
        }
        // Wakes the accept loop so it sees the stop.
        drop(TcpStream::connect(self.address));
        if let Some(thread) = self.thread.take() {
            // A server thread that panicked has nothing left to stop.
            let _ = thread.join();
        }
    }
}

/// Reads one request head over TLS, records it, and answers it as `handler` says.
fn serve(
    tcp: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    shared: &Shared,
    handler: &Handler,
) -> io::Result<()> {
    let socket = tcp.try_clone()?;
    let connection = rustls::ServerConnection::new(Arc::clone(config)).map_err(io::Error::other)?;
    let mut stream = rustls::StreamOwned::new(connection, tcp);
    let mut head = Vec::new();
    let mut byte = [0_u8];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX_HEAD_BYTES || stream.read(&mut byte)? == 0 {
            return Ok(());
        }
        let [value] = byte;
        head.push(value);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    shared.heads().push(head);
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
            {
                let mut control = shared.control();
                if control.stopping {
                    return Ok(());
                }
                control.stalled = Some(socket);
            }
            stream.write_all(&bytes)?;
            stream.flush()?;
            // Says nothing more until the client closes or the drop shuts the socket.
            while stream.read(&mut byte)? != 0 {}
            shared.control().stalled = None;
            return Ok(());
        }
    };
    stream.write_all(&response)?;
    stream.flush()?;
    stream.conn.send_close_notify();
    stream.flush()
}
