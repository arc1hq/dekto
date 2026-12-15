//! Loopback test servers on 127.0.0.1 for this crate's tests and, through the
//! `test-support` feature, other crates' (dekto-updates' and the runner's): a plain-HTTP
//! [`Server`], an HTTPS one with a test-only root ([`tls`]), a WebSocket one whose side of
//! each connection the test plays itself ([`socket`]), and the [`Loopback`] core they are
//! built on. [`Server`] is scripted per request: it reads the whole request (the head, then
//! a `Content-Length` body; chunked request bodies are not read, and this crate never sends
//! one), records it, and answers with what the handler returns for it. Nothing here reaches
//! the network, and nothing panics: failures are returned.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use dekto_core::http::{MAX_REQUEST_BODY_BYTES, MAX_REQUEST_HEADER_BYTES};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;

mod script;
pub mod socket;
#[cfg(test)]
mod tests;
pub mod tls;

use script::Scripts;
pub use script::{Cue, Script};

/// The longest request head the server reads (request line, headers and the blank line);
/// a longer one, like a body over [`MAX_REQUEST_BODY_BYTES`], is dropped unanswered.
const MAX_HEAD_BYTES: usize = 2 * MAX_REQUEST_HEADER_BYTES;

/// One request as the server read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The method exactly as sent.
    pub method: String,
    /// The request target, the path and query (`/a?b`).
    pub target: String,
    /// Each header line in order, the name lower-cased and the value trimmed.
    pub headers: Vec<(String, Vec<u8>)>,
    /// The body, empty when the request had none.
    pub body: Vec<u8>,
}

impl Request {
    /// The value of the one header line named `name` (lower-case), or `None` when there is
    /// none or more than one.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&[u8]> {
        let mut values = self
            .headers
            .iter()
            .filter(|(header, _)| header == name)
            .map(|(_, value)| value.as_slice());
        match (values.next(), values.next()) {
            (Some(value), None) => Some(value),
            _ => None,
        }
    }

    /// `name: value` for every header line, lower-cased, sorted: a request's head in a
    /// form a test can compare whole.
    #[must_use]
    pub fn header_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .headers
            .iter()
            .map(|(name, value)| format!("{name}: {}", String::from_utf8_lossy(value)))
            .collect();
        lines.sort_unstable();
        lines
    }
}

/// What the server answers one request with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// These bytes exactly (status line, headers and body), then the connection closes.
    Raw(Vec<u8>),
    /// These bytes, then nothing more until the client closes the connection or the server
    /// is dropped.
    Stall(Vec<u8>),
    /// A head, then each piece when the test releases it, then the connection closes.
    Script(Script),
}

impl Reply {
    /// A response with this status line tail (`"200 OK"`), these headers, the body's
    /// `Content-Length` and `Connection: close`, then the body.
    #[must_use]
    pub fn new(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Self {
        let mut head = format!("HTTP/1.1 {status}\r\n");
        for (name, value) in headers {
            head.push_str(name);
            head.push_str(": ");
            head.push_str(value);
            head.push_str("\r\n");
        }
        head.push_str("Content-Length: ");
        head.push_str(&body.len().to_string());
        head.push_str("\r\nConnection: close\r\n\r\n");
        Self::Raw([head.as_bytes(), body].concat())
    }

    /// `200 OK` with this body and no other header.
    #[must_use]
    pub fn ok(body: &[u8]) -> Self {
        Self::new("200 OK", &[], body)
    }

    /// A redirect with this status and `Location`, and an empty body.
    #[must_use]
    pub fn redirect(status: u16, location: &str) -> Self {
        Self::new(
            &format!("{status} Redirect"),
            &[("Location", location)],
            b"",
        )
    }
}

/// Answers each request.
type Handler = dyn Fn(&Request) -> Reply + Send + Sync;

/// A plain-HTTP server on `127.0.0.1:<free port>` serving one connection at a time, one
/// request per connection. It records every request it reads, counts the connections it
/// accepts, and on drop ends the connection it is serving, stops its thread and joins it.
pub struct Server {
    loopback: Loopback<Request>,
    scripts: Scripts,
}

impl Drop for Server {
    fn drop(&mut self) {
        // Before the loopback's own drop joins the thread.
        self.scripts.stop();
    }
}

impl Server {
    /// Starts a server that answers each request with what `handler` returns for it.
    ///
    /// # Errors
    /// Returns why the listener could not be bound or the thread started.
    pub fn start(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> io::Result<Self> {
        let handler: Box<Handler> = Box::new(handler);
        let scripts = Scripts::default();
        let loopback = Loopback::start("http-test-server", {
            let scripts = scripts.clone();
            move |stream, records| serve(stream, records, &*handler, &scripts)
        })?;
        Ok(Self { loopback, scripts })
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.loopback.address()
    }

    /// `http://<address><path>`; `path` starts with `/`.
    #[must_use]
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address())
    }

    /// Every request read so far, in order.
    #[must_use]
    pub fn requests(&self) -> Vec<Request> {
        self.loopback.records()
    }

    /// How many connections it has accepted, whether or not a request was read on them.
    #[must_use]
    pub fn connections(&self) -> usize {
        self.loopback.connections()
    }
}

/// What a [`Loopback`] server's connection handler keeps of what it read, in order.
pub struct Records<Record>(Mutex<Vec<Record>>);

impl<Record> Records<Record> {
    /// Adds `record` after the others.
    pub fn push(&self, record: Record) {
        self.lock().push(record);
    }

    /// The records, whether or not a handler panicked holding the lock.
    fn lock(&self) -> MutexGuard<'_, Vec<Record>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The part every loopback test server shares, [`Server`], [`tls::TlsServer`] and
/// [`socket::SocketServer`]: a listener on `127.0.0.1:<free port>` whose thread hands each
/// accepted connection, one at a time, to the server's handler, a count of the connections,
/// the records the handler keeps, and a stop. On drop it shuts the connection being served
/// down on both sides (ending a stalled reply or a read waiting on the client), ends the
/// wait for the next one and joins the thread. The stop opens no connection, so it also
/// works when the system has no port left for one.
pub struct Loopback<Record> {
    address: SocketAddr,
    shared: Arc<Shared<Record>>,
    /// Shutting it down ends the thread's wait for a connection.
    stop: UnixStream,
    thread: Option<JoinHandle<()>>,
}

/// What a loopback server's thread and its owner share.
struct Shared<Record> {
    records: Records<Record>,
    connections: AtomicUsize,
    control: Mutex<Control>,
}

/// Whether the server is stopping, and the connection it is serving; one lock, so a
/// connection taken up after the stop is seen as stopped.
#[derive(Default)]
struct Control {
    stopping: bool,
    serving: Option<TcpStream>,
}

impl<Record> Shared<Record> {
    fn control(&self) -> MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<Record: Clone + Send + 'static> Loopback<Record> {
    /// Starts a thread named `name` that hands each connection to `serve`. An error `serve`
    /// returns ends that connection only: a client that gives up mid-request, or refuses a
    /// certificate, is a case under test, not a server failure.
    ///
    /// # Errors
    /// Returns why the listener could not be bound or the thread started.
    pub fn start(
        name: &str,
        serve: impl Fn(TcpStream, &Records<Record>) -> io::Result<()> + Send + 'static,
    ) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        // A connection can be gone between the poll and the accept, which must not wait then.
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let (stop, stopped) = UnixStream::pair()?;
        let shared = Arc::new(Shared {
            records: Records(Mutex::default()),
            connections: AtomicUsize::new(0),
            control: Mutex::default(),
        });
        let thread = std::thread::Builder::new().name(name.to_owned()).spawn({
            let shared = Arc::clone(&shared);
            move || {
                while let Some(stream) = next_connection(&listener, &stopped) {
                    // Without a second handle the drop could not end this connection.
                    let Ok(handle) = stream.try_clone() else {
                        break;
                    };
                    {
                        let mut control = shared.control();
                        if control.stopping {
                            break;
                        }
                        control.serving = Some(handle);
                    }
                    shared.connections.fetch_add(1, Ordering::SeqCst);
                    let _ = serve(stream, &shared.records);
                    shared.control().serving = None;
                }
            }
        })?;
        Ok(Self {
            address,
            shared,
            stop,
            thread: Some(thread),
        })
    }

    /// The address it listens on.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Every record the handler kept so far, in order.
    #[must_use]
    pub fn records(&self) -> Vec<Record> {
        self.shared.records.lock().clone()
    }

    /// How many connections it has accepted, whether or not anything was read on them.
    #[must_use]
    pub fn connections(&self) -> usize {
        self.shared.connections.load(Ordering::SeqCst)
    }
}

impl<Record> Drop for Loopback<Record> {
    fn drop(&mut self) {
        {
            let mut control = self.shared.control();
            control.stopping = true;
            if let Some(serving) = control.serving.take() {
                // Ends a stalled reply or a read waiting on the client, on both sides.
                let _ = serving.shutdown(Shutdown::Both);
            }
        }
        // Not a close, which does nothing while a process a test started holds a copy.
        let _ = self.stop.shutdown(Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            // A server thread that panicked has nothing left to stop.
            let _ = thread.join();
        }
    }
}

/// Waits for the next connection. `None` once the other end of `stopped` is shut down, and
/// when the listener fails.
fn next_connection(listener: &TcpListener, stopped: &UnixStream) -> Option<TcpStream> {
    loop {
        let mut waits = [
            PollFd::new(listener, PollFlags::IN),
            PollFd::new(stopped, PollFlags::IN),
        ];
        if poll(&mut waits, None).is_err_and(|error| error != Errno::INTR) {
            return None;
        }
        let [_, stop] = &waits;
        if !stop.revents().is_empty() {
            return None;
        }
        match listener.accept() {
            // Some systems hand the listener's mode on to its connections.
            Ok((stream, _)) if stream.set_nonblocking(false).is_ok() => return Some(stream),
            Ok(_) => {}
            Err(error) => match error.kind() {
                io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionAborted => {}
                _ => return None,
            },
        }
    }
}

/// Reads one request, records it, and answers it as `handler` says.
fn serve(
    mut stream: TcpStream,
    records: &Records<Request>,
    handler: &Handler,
    scripts: &Scripts,
) -> io::Result<()> {
    let Some(head) = read_head(&mut stream, MAX_HEAD_BYTES)? else {
        return Ok(());
    };
    let Some(mut request) = parse_head(&head) else {
        return Ok(());
    };
    let length = match request.header("content-length") {
        None => 0,
        Some(value) => match std::str::from_utf8(value)
            .ok()
            .and_then(|text| text.parse().ok())
        {
            Some(length) if length <= MAX_REQUEST_BODY_BYTES => length,
            _ => return Ok(()),
        },
    };
    request.body = vec![0; length];
    stream.read_exact(&mut request.body)?;
    let reply = handler(&request);
    records.push(request);
    match reply {
        Reply::Raw(bytes) => {
            stream.write_all(&bytes)?;
            stream.flush()
        }
        Reply::Stall(bytes) => {
            stream.write_all(&bytes)?;
            stream.flush()?;
            until_closed(&mut stream)
        }
        Reply::Script(script) => {
            scripts.play(&script, &mut stream, |piece| Ok(piece.to_vec()))?;
            if script.stalls {
                until_closed(&mut stream)?;
            }
            Ok(())
        }
    }
}

/// Says nothing more until the client closes the connection or the server's drop shuts it.
fn until_closed(stream: &mut TcpStream) -> io::Result<()> {
    let mut byte = [0_u8];
    while stream.read(&mut byte)? != 0 {}
    Ok(())
}

/// The request head up to and including the blank line, read a byte at a time so nothing
/// past it is consumed, or `None` when the client closed first or sent `limit` bytes
/// without one.
///
/// # Errors
/// Returns the stream's read error.
pub fn read_head(stream: &mut impl Read, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut head = Vec::new();
    let mut byte = [0_u8];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= limit || stream.read(&mut byte)? == 0 {
            return Ok(None);
        }
        head.extend_from_slice(&byte);
    }
    Ok(Some(head))
}

/// The request line and headers of `head`, or `None` when it is not an HTTP/1.1 head.
fn parse_head(head: &[u8]) -> Option<Request> {
    let text = head.strip_suffix(b"\r\n\r\n")?;
    let mut lines = text
        .split(|&byte| byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
    let request_line = std::str::from_utf8(lines.next()?).ok()?;
    let mut parts = request_line.split(' ');
    let (method, target) = (parts.next()?.to_owned(), parts.next()?.to_owned());
    let mut headers = Vec::new();
    for line in lines {
        let colon = line.iter().position(|&byte| byte == b':')?;
        let (name, value) = line.split_at(colon);
        let name = std::str::from_utf8(name).ok()?.to_ascii_lowercase();
        let value = value.get(1..)?.trim_ascii().to_vec();
        headers.push((name, value));
    }
    Some(Request {
        method,
        target,
        headers,
        body: Vec::new(),
    })
}
