//! Sockets against the loopback server of [`crate::testing::socket`], plain and with TLS.
//! Nothing here sleeps: the socket's clock is the test's, every wait is a channel receive or a
//! read of the connection, and [`HANG`] only turns a hang into a failure. A thread says itself
//! when it is about to wait and when it has ended, and a receiver dropped without another call
//! shows as its channel disconnecting.

use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};

use dekto_core::http::{HeaderList, HttpUrl};
use dekto_core::socket::{
    CLOSE_WAIT, CloseReason, MAX_MESSAGE_BYTES, MessageData, PING_AFTER, SocketRequest,
    Subprotocols,
};

use super::thread::Parked;
use super::*;
use crate::client::{Client, Owner, Refused};
use crate::testing::socket::{ClientFrame, SocketPeer, SocketServer};
use crate::testing::tls::TEST_ROOT;
use crate::{Agent, Config};

mod connecting;
mod endings;
mod limits;
mod silence;
mod talking;

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(10);

/// One call on a [`Recorder`].
#[derive(Debug, PartialEq, Eq)]
enum Event {
    Open(Option<String>),
    Message(MessageData),
    Closed(SocketEnd),
}

/// Sends every call to the test. Dropped, it disconnects.
struct Recorder {
    events: Sender<Event>,
    /// Where the leases go; `None` for an app that takes each message at once.
    leases: Option<Sender<SocketLease>>,
}

impl Recorder {
    /// One that takes each message at once.
    fn new() -> (Self, Events) {
        let (sender, events) = mpsc::channel();
        let recorder = Self {
            events: sender,
            leases: None,
        };
        (recorder, Events(events))
    }
}

impl SocketReceive for Recorder {
    fn open(&mut self, protocol: Option<String>) {
        // The test may have stopped listening, here and below.
        let _ = self.events.send(Event::Open(protocol));
    }

    fn message(&mut self, message: SocketMessage, lease: SocketLease) {
        let _ = self.events.send(Event::Message(message.into_data()));
        // Last, so that a test that has the lease has the message too.
        if let Some(leases) = &self.leases {
            let _ = leases.send(lease);
        }
    }

    fn closed(self: Box<Self>, end: SocketEnd) {
        let _ = self.events.send(Event::Closed(end));
    }
}

/// What one socket's receiver was told.
struct Events(Receiver<Event>);

impl Events {
    fn next(&self) -> Event {
        self.0.recv_timeout(HANG).unwrap()
    }

    /// Asserts that the socket ended like this, and that nothing came before or after.
    fn assert_ended(&self, end: SocketEnd) {
        assert_eq!(self.next(), Event::Closed(end));
        self.assert_dropped();
    }

    fn assert_failed(&self, error: HttpError) {
        self.assert_ended(SocketEnd::Failed(error));
    }

    /// Asserts that the receiver is (or will be) dropped without another call.
    fn assert_dropped(&self) {
        assert_eq!(
            self.0.recv_timeout(HANG),
            Err(RecvTimeoutError::Disconnected)
        );
    }
}

/// Tells the test when the thread that holds it has ended, after everything else on it.
struct Exit(Sender<()>);

impl Drop for Exit {
    fn drop(&mut self) {
        // The test may have stopped listening.
        let _ = self.0.send(());
    }
}

thread_local! {
    static EXIT: RefCell<Option<Exit>> = const { RefCell::new(None) };
}

/// Makes the calling thread tell `exits` when it ends.
fn tell_exit(exits: &Mutex<Sender<()>>) {
    EXIT.with_borrow_mut(|exit| {
        exit.get_or_insert_with(|| Exit(exits.lock().unwrap().clone()));
    });
}

/// A client with one owner, and what its sockets' threads report. Its clock stands still until
/// the test moves it.
struct Bench {
    client: Arc<Client>,
    owner: Owner,
    time: Arc<Mutex<Instant>>,
    parks: Receiver<Parked>,
    exits: Receiver<()>,
}

impl Bench {
    /// One that trusts the test server's certificate.
    fn new() -> Self {
        Self::with(trusting, |_| {})
    }

    /// One with `agent`'s trust and a setup that `change` had its way with.
    fn with(agent: fn(&Config) -> Agent, change: impl FnOnce(&mut Setup)) -> Self {
        let (parking, parks) = mpsc::channel();
        let (exiting, exits) = mpsc::channel();
        let exiting = Mutex::new(exiting);
        let time = Arc::new(Mutex::new(Instant::now()));
        let mut setup = Setup {
            now: Box::new({
                let time = Arc::clone(&time);
                move || {
                    tell_exit(&exiting);
                    *time.lock().unwrap()
                }
            }),
            parks: Some(parking),
            ..Setup::default()
        };
        change(&mut setup);
        let client = Arc::new(Client::with_sockets(agent, setup));
        Self {
            owner: client.owner(),
            client,
            time,
            parks,
            exits,
        }
    }

    /// Opens a socket to `url` that asks for nothing special.
    fn connect(&self, url: &str) -> (Socket, Events) {
        connect(&self.owner, request(url)).unwrap()
    }

    /// A socket to `server` that is open, its thread waiting for something to happen.
    fn opened(&self, server: &SocketServer) -> Opened {
        let (recorder, events) = Recorder::new();
        self.opened_to(server, recorder, events)
    }

    /// [`Bench::opened`] with `recorder`, which tells `events`.
    fn opened_to(&self, server: &SocketServer, recorder: Recorder, events: Events) -> Opened {
        let request = request(&server.url("/"));
        let socket = self.owner.connect(request, recorder).unwrap();
        let mut peer = server.accept(HANG).unwrap();
        peer.agree(&[], b"").unwrap();
        assert_eq!(events.next(), Event::Open(None));
        self.wait_until_idle();
        Opened {
            socket,
            events,
            peer,
        }
    }

    fn now(&self) -> Instant {
        *self.time.lock().unwrap()
    }

    /// Waits until a thread has nothing to do but to listen to a server it has just heard.
    fn wait_until_idle(&self) {
        let until = self.now() + PING_AFTER;
        self.wait_for_park(|parked| {
            parked.reading && !parked.writing && parked.until == Some(until)
        });
    }

    /// Waits until a thread is about to wait in the way `wanted` says.
    fn wait_for_park(&self, wanted: impl Fn(&Parked) -> bool) {
        let given_up = Instant::now() + HANG;
        while !wanted(&self.parks.recv_timeout(HANG).unwrap()) {
            assert!(Instant::now() < given_up, "no thread waits like that");
        }
    }

    /// Moves the clock and lets `socket`'s thread see it.
    fn pass(&self, time: Duration, socket: &Socket) {
        *self.time.lock().unwrap() += time;
        socket.link.wake();
    }

    /// Waits until one more socket's thread has ended.
    fn wait_for_exit(&self) {
        self.exits.recv_timeout(HANG).unwrap();
    }

    /// Asserts that the one socket there was has ended by itself and left nothing behind.
    fn assert_gone(&self) {
        self.wait_for_exit();
        assert_eq!(self.client.sockets(), 0);
    }

    /// Stops the client. It may wait for far longer than this does, so a thread that does not
    /// end for it fails the test.
    fn stop(&self) {
        let (stopping, stopped) = mpsc::channel();
        let client = Arc::clone(&self.client);
        std::thread::spawn(move || {
            let _ = client.stop(HANG * 100);
            // The test may have failed already.
            let _ = stopping.send(());
        });
        stopped.recv_timeout(HANG).unwrap();
    }

    /// Stops the client and asserts that every socket ended for it.
    fn assert_stops(&self) {
        self.stop();
        assert_eq!(self.client.sockets(), 0);
    }
}

/// An open socket and the server's end of it.
struct Opened {
    socket: Socket,
    events: Events,
    peer: SocketPeer,
}

fn trusting(config: &Config) -> Agent {
    Agent::with_test_root(config, TEST_ROOT)
}

/// The plain server and the one with TLS, for what has to hold on both.
fn servers() -> [SocketServer; 2] {
    [
        SocketServer::start().unwrap(),
        SocketServer::start_tls().unwrap(),
    ]
}

fn request(url: &str) -> SocketRequest {
    SocketRequest::new(
        HttpUrl::new(url.to_owned()).unwrap(),
        Subprotocols::default(),
        HeaderList::new(),
    )
}

fn connect(owner: &Owner, request: SocketRequest) -> Result<(Socket, Events), Refused<Recorder>> {
    let (recorder, events) = Recorder::new();
    let socket = owner.connect(request, recorder)?;
    Ok((socket, events))
}

fn text(text: &str) -> MessageData {
    MessageData::Text(text.to_owned())
}

fn message(data: MessageData) -> SocketMessage {
    SocketMessage::new(data).unwrap()
}

/// The longest message there is, far more than the system's buffers for a connection hold.
fn longest() -> SocketMessage {
    message(MessageData::Binary(vec![7; MAX_MESSAGE_BYTES]))
}

fn close(code: u16, reason: &str) -> SocketClose {
    SocketClose {
        code: dekto_core::socket::CloseCode::from_server(code).unwrap(),
        reason: CloseReason::new(reason).unwrap(),
    }
}

/// A server's close frame.
fn close_frame(code: u16, reason: &str) -> Vec<u8> {
    let length = u8::try_from(2 + reason.len()).unwrap();
    [&[0x88, length], &code.to_be_bytes(), reason.as_bytes()].concat()
}

/// Asserts that the client's next frame is a close frame that says this.
fn assert_closes(peer: &mut SocketPeer, code: u16, reason: &str) {
    let ClientFrame {
        first_byte,
        payload,
        ..
    } = peer.frame().unwrap();
    assert_eq!(first_byte, 0x88);
    assert_eq!(payload, [&code.to_be_bytes(), reason.as_bytes()].concat());
}
