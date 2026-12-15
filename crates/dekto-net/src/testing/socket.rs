//! A WebSocket server on 127.0.0.1, plain or with the test-only certificate of
//! [`tls`](super::tls). It decides nothing by itself: each connection comes to the test as a
//! [`SocketPeer`], and the test says byte by byte what the server does. The protocol here is
//! written from RFC 6455 and shares no code with the client, so that the two can disagree.
//! Nothing here reaches the network, and nothing panics: failures are returned.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

use super::{Loopback, read_head, tls};

/// The longest request head [`SocketPeer::request`] reads.
const MAX_HEAD_BYTES: usize = 64 * 1024;

/// Most bytes of one frame [`SocketPeer::frame`] reads; the client's are far shorter.
const MAX_FRAME_BYTES: u64 = 1024 * 1024;

/// A listener on `127.0.0.1:<free port>` that takes any number of connections at once and
/// hands each to the test. On drop it stops listening; the connections stay the test's.
pub struct SocketServer {
    loopback: Loopback<()>,
    accepted: Mutex<Receiver<TcpStream>>,
    tls: Option<Arc<ServerConfig>>,
}

impl SocketServer {
    /// A server of `ws://` URLs.
    ///
    /// # Errors
    /// Returns why the listener could not be bound or its thread started.
    pub fn start() -> io::Result<Self> {
        Self::with(None)
    }

    /// A server of `wss://` URLs, whose certificate only a client with
    /// [`TEST_ROOT`](tls::TEST_ROOT) accepts.
    ///
    /// # Errors
    /// Returns why the listener could not be bound, TLS set up or the thread started.
    pub fn start_tls() -> io::Result<Self> {
        Self::with(Some(tls::server_config()?))
    }

    fn with(tls: Option<Arc<ServerConfig>>) -> io::Result<Self> {
        let (accepting, accepted) = mpsc::channel();
        let loopback = Loopback::start("socket-test-server", move |stream, _| {
            // The test may have stopped listening.
            let _ = accepting.send(stream);
            Ok(())
        })?;
        Ok(Self {
            loopback,
            accepted: Mutex::new(accepted),
            tls,
        })
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.loopback.address()
    }

    /// `ws://<address><path>`, or `wss://` with TLS; `path` starts with `/`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        let scheme = if self.tls.is_some() { "wss" } else { "ws" };
        format!("{scheme}://{}{path}", self.address())
    }

    /// How many connections it has accepted.
    #[must_use]
    pub fn connections(&self) -> usize {
        self.loopback.connections()
    }

    /// The next connection. Nothing was read from it or written to it yet, not even TLS's
    /// handshake, which goes with the first read. `wait` bounds this call, and then each read
    /// and write of the connection.
    ///
    /// # Errors
    /// `TimedOut` when no client connected in time, and the system's error.
    pub fn accept(&self, wait: Duration) -> io::Result<SocketPeer> {
        let accepted = self.accepted.lock().unwrap_or_else(PoisonError::into_inner);
        let tcp = accepted
            .recv_timeout(wait)
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?;
        tcp.set_read_timeout(Some(wait))?;
        tcp.set_write_timeout(Some(wait))?;
        let stream = match &self.tls {
            None => Stream::Plain(tcp),
            Some(config) => {
                let connection =
                    ServerConnection::new(Arc::clone(config)).map_err(io::Error::other)?;
                Stream::Tls(Box::new(StreamOwned::new(connection, tcp)))
            }
        };
        Ok(SocketPeer(stream))
    }
}

/// One frame of a client (RFC 6455 §5.2), unmasked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientFrame {
    /// FIN, the reserved bits and the opcode.
    pub first_byte: u8,
    /// The masking key it came with.
    pub key: [u8; 4],
    /// The payload as the client meant it.
    pub payload: Vec<u8>,
}

/// The server's end of one connection. Dropping it closes the connection.
pub struct SocketPeer(Stream);

enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ServerConnection, TcpStream>>),
}

impl SocketPeer {
    /// Reads the request head and returns it as it came.
    ///
    /// # Errors
    /// `UnexpectedEof` when the client closed first, and the connection's error.
    pub fn request(&mut self) -> io::Result<String> {
        let head = read_head(&mut self.reader(), MAX_HEAD_BYTES)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        String::from_utf8(head).map_err(io::Error::other)
    }

    /// Reads the request head, agrees to it with a valid 101 that also has the header lines
    /// `headers`, and sends `early` in the same write. Returns the request head.
    ///
    /// # Errors
    /// As [`SocketPeer::request`], and `InvalidData` for a request without a key.
    pub fn agree(&mut self, headers: &[&str], early: &[u8]) -> io::Result<String> {
        let request = self.request()?;
        let key = request
            .lines()
            .find_map(|line| line.strip_prefix("Sec-WebSocket-Key: "))
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
        // §4.2.2 point 5.4.
        let hashed = format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
        let accept = STANDARD.encode(digest(&SHA1_FOR_LEGACY_USE_ONLY, hashed.as_bytes()));
        let mut answer = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\n"
        );
        for header in headers {
            answer.push_str(header);
            answer.push_str("\r\n");
        }
        answer.push_str("\r\n");
        self.send(&[answer.as_bytes(), early].concat())?;
        Ok(request)
    }

    /// Sends `bytes` as they are, in one write, and in one record with TLS if they fit.
    ///
    /// # Errors
    /// The connection's error.
    pub fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        let writer: &mut dyn Write = match &mut self.0 {
            Stream::Plain(tcp) => tcp,
            Stream::Tls(stream) => stream,
        };
        writer.write_all(bytes)?;
        writer.flush()
    }

    /// Sends `bytes` below TLS, where the client expects a record. The same as
    /// [`SocketPeer::send`] without TLS.
    ///
    /// # Errors
    /// The connection's error.
    pub fn send_below_tls(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.tcp().write_all(bytes)
    }

    /// Reads exactly `count` bytes.
    ///
    /// # Errors
    /// `UnexpectedEof` when the client closed first, and the connection's error.
    pub fn bytes(&mut self, count: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; count];
        self.reader().read_exact(&mut bytes)?;
        Ok(bytes)
    }

    /// Reads one frame.
    ///
    /// # Errors
    /// `InvalidData` for a frame without a mask or of more than 1 MiB, and as
    /// [`SocketPeer::bytes`].
    pub fn frame(&mut self) -> io::Result<ClientFrame> {
        let [first_byte, second_byte] = self.array()?;
        let length = match second_byte & 0x7F {
            126 => u64::from(u16::from_be_bytes(self.array()?)),
            127 => u64::from_be_bytes(self.array()?),
            short => u64::from(short),
        };
        if second_byte & 0x80 == 0 || length > MAX_FRAME_BYTES {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let key: [u8; 4] = self.array()?;
        let mut payload = self.bytes(usize::try_from(length).map_err(io::Error::other)?)?;
        for (byte, mask) in payload.iter_mut().zip(key.iter().cycle()) {
            *byte ^= mask;
        }
        Ok(ClientFrame {
            first_byte,
            key,
            payload,
        })
    }

    /// Waits for the client to end its side in good order, after `close_notify` with TLS.
    ///
    /// # Errors
    /// `InvalidData` when something else came first, and the connection's error.
    pub fn end(&mut self) -> io::Result<()> {
        if self.reader().read(&mut [0])? == 0 {
            Ok(())
        } else {
            Err(io::ErrorKind::InvalidData.into())
        }
    }

    /// Ends this side of the connection in good order, and still reads the other one.
    ///
    /// # Errors
    /// The connection's error.
    pub fn finish(&mut self) -> io::Result<()> {
        if let Stream::Tls(stream) = &mut self.0 {
            stream.conn.send_close_notify();
            stream.flush()?;
        }
        self.tcp().shutdown(Shutdown::Write)
    }

    fn array<const COUNT: usize>(&mut self) -> io::Result<[u8; COUNT]> {
        let mut bytes = [0; COUNT];
        self.reader().read_exact(&mut bytes)?;
        Ok(bytes)
    }

    fn reader(&mut self) -> &mut dyn Read {
        match &mut self.0 {
            Stream::Plain(tcp) => tcp,
            Stream::Tls(stream) => stream,
        }
    }

    fn tcp(&mut self) -> &mut TcpStream {
        match &mut self.0 {
            Stream::Plain(tcp) => tcp,
            Stream::Tls(stream) => &mut stream.sock,
        }
    }
}
