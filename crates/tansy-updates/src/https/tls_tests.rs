//! The production client against real TLS on 127.0.0.1: certificates are verified, the
//! request carries only what the rules allow, a redirect is not followed, and a server that
//! stalls ends in a timeout. The server's certificate is test-only
//! (`testdata/tls/README.md`); nothing here reaches the network.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::*;
use crate::files;

const ROOT: &[u8] = include_bytes!("../../testdata/tls/root.der");

const LEAF: &[u8] = include_bytes!("../../testdata/tls/leaf.der");

const LEAF_KEY: &[u8] = include_bytes!("../../testdata/tls/leaf.key.der");

const LATEST: &[u8] = b"{\"format\":1,\"sequence\":7,\"path\":\"7\"}\n";

/// An HTTPS server on 127.0.0.1 with the test-only certificate, one request per connection.
/// It records each request's head and stops (and is joined) on drop.
struct TlsServer {
    address: SocketAddr,
    heads: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl TlsServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(LEAF.to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(LEAF_KEY.to_vec())),
            )
            .unwrap(),
        );
        let heads = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let heads = Arc::clone(&heads);
            let stop = Arc::clone(&stop);
            move || {
                for connection in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    // A client that refuses the certificate ends the handshake; that is
                    // one of the cases under test, not a server failure.
                    let _ = serve(connection.unwrap(), &config, &heads);
                }
            }
        });
        Self {
            address,
            heads,
            stop,
            thread: Some(thread),
        }
    }

    fn source(&self, config: HttpsConfig) -> HttpsSource {
        HttpsSource::new(&format!("https://{}/u", self.address), config).unwrap()
    }

    fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop so it sees the flag.
        drop(TcpStream::connect(self.address));
        self.thread.take().unwrap().join().unwrap();
    }
}

/// Answers one request: `/u/latest.json`, a redirect at `/u/moved`, a body that stalls
/// after three of its ten bytes at `/u/stall`, and 404 for anything else.
fn serve(
    tcp: TcpStream,
    config: &Arc<rustls::ServerConfig>,
    heads: &Mutex<Vec<String>>,
) -> std::io::Result<()> {
    let connection =
        rustls::ServerConnection::new(Arc::clone(config)).map_err(std::io::Error::other)?;
    let mut stream = rustls::StreamOwned::new(connection, tcp);
    let mut head = Vec::new();
    let mut byte = [0_u8];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 64 * 1024 {
        if stream.read(&mut byte)? == 0 {
            return Ok(());
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    heads.lock().unwrap().push(head);
    let response: Vec<u8> = match path.as_str() {
        "/u/latest.json" => [
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                LATEST.len()
            )
            .as_bytes(),
            LATEST,
        ]
        .concat(),
        "/u/moved" => b"HTTP/1.1 302 Found\r\nLocation: /u/latest.json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        "/u/stall" => {
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\nabc")?;
            stream.flush()?;
            // Says nothing more until the client gives up and closes the connection.
            while stream.read(&mut byte)? != 0 {}
            return Ok(());
        }
        _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
    };
    stream.write_all(&response)?;
    stream.flush()?;
    stream.conn.send_close_notify();
    stream.flush()
}

fn trusted() -> HttpsConfig {
    HttpsConfig::default().with_test_root(ROOT.to_vec())
}

#[test]
fn the_server_is_trusted_only_through_the_test_root() {
    let server = TlsServer::start();
    let source = server.source(trusted());
    let agent = Agent::new(source.config());
    let root = HttpsFiles::root(&agent, &source);
    assert_eq!(
        files::read_capped(&root, "latest.json", 1024).unwrap(),
        LATEST
    );

    // The production trust anchors (Mozilla's roots) do not include the test root.
    let source = server.source(HttpsConfig::default());
    let agent = Agent::new(source.config());
    let error =
        files::read_capped(&HttpsFiles::root(&agent, &source), "latest.json", 1024).unwrap_err();
    assert!(
        matches!(error, FileError::Fetch(FetchError::Certificate(_))),
        "{error:?}"
    );
    // The handshake failed before any request was sent.
    assert_eq!(server.heads().len(), 1);
}

#[test]
fn a_request_carries_only_the_path_and_generic_headers() {
    let server = TlsServer::start();
    let source = server.source(trusted());
    let agent = Agent::new(source.config());
    files::read_capped(&HttpsFiles::root(&agent, &source), "latest.json", 1024).unwrap();
    let heads = server.heads();
    let [head] = heads.as_slice() else {
        panic!("{heads:?}")
    };
    let lines: Vec<String> = head
        .trim_end()
        .split("\r\n")
        .map(str::to_ascii_lowercase)
        .collect();
    assert_eq!(lines[0], "get /u/latest.json http/1.1");
    let mut headers: Vec<&str> = lines[1..].iter().map(String::as_str).collect();
    headers.sort_unstable();
    assert_eq!(
        headers,
        [
            "accept-encoding: identity",
            "accept: */*",
            &format!("host: {}", server.address),
            &format!("user-agent: {}", USER_AGENT.to_ascii_lowercase()),
        ]
    );
}

#[test]
fn a_redirect_is_reported_and_not_followed() {
    let server = TlsServer::start();
    let source = server.source(trusted());
    let agent = Agent::new(source.config());
    let error = files::read_capped(&HttpsFiles::root(&agent, &source), "moved", 1024).unwrap_err();
    assert!(
        matches!(
            error,
            FileError::Fetch(FetchError::Redirect { status: 302 })
        ),
        "{error:?}"
    );
    assert_eq!(server.heads().len(), 1, "the Location was not requested");
}

/// What reading `latest.json` from a server that accepts and never answers ends in, with
/// these connect and read timeouts and check deadline.
fn silence(connect: Duration, read: Duration, deadline: Duration) -> FileError {
    // Connections complete in the kernel's backlog, but nothing ever accepts or answers.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("https://{}/u", silent.local_addr().unwrap());
    let config = trusted()
        .with_connect_timeout(connect)
        .with_read_timeout(read)
        .with_deadline(deadline);
    let source = HttpsSource::new(&url, config).unwrap();
    let agent = Agent::new(source.config());
    files::read_capped(&HttpsFiles::root(&agent, &source), "latest.json", 1024).unwrap_err()
}

#[test]
fn a_server_that_never_answers_times_out() {
    let short = Duration::from_millis(200);
    let long = Duration::from_secs(600);
    // The TLS handshake is part of connecting: a server silent from the first byte is
    // given up on at the connect timeout.
    let error = silence(short, long, long);
    assert!(
        matches!(
            error,
            FileError::Fetch(FetchError::Timeout(Timeout::Connect))
        ),
        "{error:?}"
    );
    // The same silence under long timeouts ends at the check's deadline.
    let error = silence(long, long, short);
    assert!(
        matches!(
            error,
            FileError::Fetch(FetchError::Timeout(Timeout::Deadline))
        ),
        "{error:?}"
    );
}

#[test]
fn a_body_that_stalls_ends_in_a_timeout() {
    let server = TlsServer::start();
    let source = server.source(trusted().with_read_timeout(Duration::from_millis(200)));
    let agent = Agent::new(source.config());
    let error = files::read_capped(&HttpsFiles::root(&agent, &source), "stall", 1024).unwrap_err();
    assert!(
        matches!(error, FileError::Fetch(FetchError::Timeout(Timeout::Read))),
        "{error:?}"
    );
}
