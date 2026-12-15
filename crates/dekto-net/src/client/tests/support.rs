//! What the tests of opened responses share: a receiver that records, bodies that come from
//! the test instead of a server, and what the client's own state says.

use std::collections::HashMap;
use std::io::{self, Cursor, Read};

use dekto_core::http::{BodyDemand, BodyPart, HeadBody, HttpHead, HttpStatus};

use super::super::clock::{Sleep, Slept};
use super::super::queue::Account;
use super::super::{Owner, Receive, Ticket};
use super::*;
use crate::BodyReader;
use crate::body::Limits;
use crate::exchange::{self, Bound};

/// One call on a [`Recorder`].
pub(super) enum Event {
    /// The head, and the name of the thread it came on.
    Head(HttpHead, String),
    Part(BodyPart, Lease),
    Fail(HttpError),
}

/// Sends every call to the test. Dropped, with every clone, it disconnects.
#[derive(Clone)]
pub(super) struct Recorder(Sender<Event>);

impl Recorder {
    fn send(&self, event: Event) {
        // The test may have stopped listening.
        let _ = self.0.send(event);
    }
}

impl Receive for Recorder {
    fn head(&self, head: HttpHead) {
        let thread = std::thread::current().name().unwrap_or("").to_owned();
        self.send(Event::Head(head, thread));
    }

    fn part(&self, part: BodyPart, lease: Lease) {
        self.send(Event::Part(part, lease));
    }

    fn fail(&self, error: HttpError) {
        self.send(Event::Fail(error));
    }
}

/// A recorder and what it records.
pub(super) fn recorder() -> (Recorder, Receiver<Event>) {
    let (sender, events) = mpsc::channel();
    (Recorder(sender), events)
}

/// Asserts that the receiver behind `events` is there and was never called.
pub(super) fn assert_untouched(events: &Receiver<Event>) {
    assert!(matches!(events.try_recv().err(), Some(TryRecvError::Empty)));
}

/// What a receiver was given after the head.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Given {
    /// A part that others follow.
    More(Vec<u8>),
    /// The body's last part.
    Last(Vec<u8>),
    Failed(HttpError),
}

/// A response whose whole body came in one part.
pub(super) struct Whole {
    pub(super) bytes: Vec<u8>,
    pub(super) lease: Lease,
    /// The thread that brought the head.
    pub(super) thread: String,
}

impl Whole {
    pub(super) fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).unwrap()
    }
}

/// One opened request, as the app side sees it.
pub(super) struct Opened {
    pub(super) ticket: Ticket,
    events: Receiver<Event>,
}

impl Opened {
    /// Opens a GET of `url`.
    pub(super) fn new(owner: &Owner, url: &str) -> Self {
        let (recorder, events) = recorder();
        let ticket = owner.open(fetch(url), recorder).unwrap();
        Self { ticket, events }
    }

    /// What was opened with a receiver that records to `events`.
    pub(super) fn from_parts(ticket: Ticket, events: Receiver<Event>) -> Self {
        Self { ticket, events }
    }

    /// Opens a GET of `url` and waits for its head; gives the thread that brought it too.
    pub(super) fn with_head(owner: &Owner, url: &str) -> (Self, String) {
        let opened = Self::new(owner, url);
        let (_, thread) = opened.head();
        (opened, thread)
    }

    fn event(&self) -> Event {
        self.events.recv_timeout(HANG).unwrap()
    }

    pub(super) fn head(&self) -> (HttpHead, String) {
        match self.event() {
            Event::Head(head, thread) => (head, thread),
            Event::Part(..) => panic!("a part came before the head"),
            Event::Fail(error) => panic!("{error} came before the head"),
        }
    }

    /// The next part or failure, with the lease of a part.
    pub(super) fn leased(&self) -> (Given, Option<Lease>) {
        match self.event() {
            Event::Head(..) => panic!("a second head came"),
            Event::Part(BodyPart { bytes, end: true }, lease) => (Given::Last(bytes), Some(lease)),
            Event::Part(BodyPart { bytes, end: false }, lease) => (Given::More(bytes), Some(lease)),
            Event::Fail(error) => (Given::Failed(error), None),
        }
    }

    /// The next part or failure; its lease is dropped.
    pub(super) fn given(&self) -> Given {
        self.leased().0
    }

    /// Asks for the next bytes and waits for them.
    pub(super) fn next(&self) -> Given {
        self.ticket.read(BodyDemand::Next).unwrap();
        self.given()
    }

    /// Waits for the head, asks for all of the body, as `fetch` does, and waits for it.
    pub(super) fn whole(&self) -> Whole {
        let (_, thread) = self.head();
        self.ticket.read(BodyDemand::Rest).unwrap();
        match self.event() {
            Event::Part(BodyPart { bytes, end: true }, lease) => Whole {
                bytes,
                lease,
                thread,
            },
            Event::Part(..) => panic!("a body asked for at once came in parts"),
            Event::Head(..) => panic!("a second head came"),
            Event::Fail(error) => panic!("{error} came after the head"),
        }
    }

    /// Asserts that nothing has come that was not looked at.
    pub(super) fn assert_quiet(&self) {
        assert_untouched(&self.events);
    }

    /// Asserts that the receiver is gone by now, without another call.
    pub(super) fn assert_dropped_already(&self) {
        assert!(matches!(
            self.events.try_recv().err(),
            Some(TryRecvError::Disconnected)
        ));
    }

    /// Asserts that the receiver is (or will be) dropped without another call.
    pub(super) fn assert_dropped(&self) {
        assert!(matches!(
            self.events.recv_timeout(HANG),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}

/// `bytes` as a part that is the body's last.
pub(super) fn last(bytes: &[u8]) -> Given {
    Given::Last(bytes.to_vec())
}

/// `bytes` as a part that others follow.
pub(super) fn more(bytes: &[u8]) -> Given {
    Given::More(bytes.to_vec())
}

/// The bodies of made-up URLs, each fed by its [`Tap`]. No shutdown reaches such a body, so
/// one whose thread waits for its next piece ends with its tap.
#[derive(Clone, Default)]
pub(super) struct Taps(Arc<Mutex<Bodies>>);

/// The bodies no request was opened for yet, by URL.
#[derive(Default)]
struct Bodies {
    waiting: HashMap<String, Fed>,
    next: usize,
}

/// The test's side of one body: what it sends, the body's reader gets. Dropping it is the
/// body's end.
pub(super) struct Tap {
    pub(super) url: String,
    pieces: Sender<Vec<u8>>,
    reading: Receiver<()>,
}

struct Fed {
    wire: FedWire,
    sent: Sent,
}

/// How a fed body says it is sent.
#[derive(Clone, Copy)]
pub(super) enum Sent {
    /// As it is, of unknown length.
    Plain,
    /// With this `Content-Length`.
    Announced(usize),
    Gzip,
}

struct FedWire {
    pieces: Receiver<Vec<u8>>,
    piece: Cursor<Vec<u8>>,
    reading: Sender<()>,
}

impl Read for FedWire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.piece.read(buffer)?;
        if count > 0 {
            return Ok(count);
        }
        // The test may have stopped listening.
        let _ = self.reading.send(());
        match self.pieces.recv() {
            Ok(piece) => {
                self.piece = Cursor::new(piece);
                self.piece.read(buffer)
            }
            Err(_) => Ok(0),
        }
    }
}

impl Taps {
    /// A body for one request to the URL in the tap.
    pub(super) fn sent(&self, sent: Sent) -> Tap {
        let (pieces, piece_receiver) = mpsc::channel();
        let (reading_sender, reading) = mpsc::channel();
        let mut bodies = self.0.lock().unwrap();
        // No request leaves the process; the path only tells the URLs apart.
        bodies.next += 1;
        let url = format!("http://127.0.0.1/{}", bodies.next);
        bodies.waiting.insert(
            url.clone(),
            Fed {
                wire: FedWire {
                    pieces: piece_receiver,
                    piece: Cursor::default(),
                    reading: reading_sender,
                },
                sent,
            },
        );
        Tap {
            url,
            pieces,
            reading,
        }
    }

    /// A plain body of unknown length.
    pub(super) fn tap(&self) -> Tap {
        self.sent(Sent::Plain)
    }

    /// Opens the fed bodies, in place of a server.
    pub(super) fn open(&self) -> Box<Open> {
        let taps = self.clone();
        opening(move |agent, request, cancel, deadline| {
            let url = request.url();
            let fed = taps.0.lock().unwrap().waiting.remove(url.as_str()).unwrap();
            let limits = Limits::new(cancel, deadline, agent.config.stream_idle_timeout());
            let (gzip, announced) = match fed.sent {
                Sent::Plain => (false, None),
                Sent::Announced(length) => (false, u64::try_from(length).ok()),
                Sent::Gzip => (true, None),
            };
            Ok(OpenResponse {
                head: HttpHead {
                    status: HttpStatus::new(200)?,
                    headers: HeaderList::new(),
                    url: url.clone(),
                    redirected: false,
                    body: HeadBody::Follows,
                },
                body: BodyReader::new(fed.wire, gzip, announced, limits),
            })
        })
    }
}

impl Tap {
    pub(super) fn send(&self, piece: &[u8]) {
        self.pieces.send(piece.to_vec()).unwrap();
    }

    /// Waits until the body's thread has read every piece sent and waits for another. Once
    /// per wait.
    pub(super) fn wait_for_read(&self) {
        self.reading.recv_timeout(HANG).unwrap();
    }
}

/// Opens as production does, and tells `reading` each time the thread is about to read the
/// connection.
pub(super) fn open_telling(reading: &Sender<()>) -> Box<Open> {
    let reading = reading.clone();
    opening(move |agent, request, cancel, deadline| {
        let response = exchange::follow(agent, request, cancel, &deadline, Bound::Head)?.response;
        let limits = Limits::new(cancel, deadline, agent.config.stream_idle_timeout());
        Ok(OpenResponse {
            head: HttpHead {
                status: HttpStatus::new(response.status().as_u16())?,
                headers: HeaderList::new(),
                url: request.url().clone(),
                redirected: false,
                body: HeadBody::Follows,
            },
            body: BodyReader::new(
                Telling {
                    wire: response.into_body().into_reader(),
                    reading: reading.clone(),
                },
                false,
                None,
                limits,
            ),
        })
    })
}

struct Telling<Wire> {
    wire: Wire,
    reading: Sender<()>,
}

impl<Wire: Read> Read for Telling<Wire> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // The test may have stopped listening.
        let _ = self.reading.send(());
        self.wire.read(buffer)
    }
}

/// How many bodies have a thread of their own, and how many wait for one.
pub(super) fn lent(client: &Client) -> (usize, usize) {
    client.shared.lock().pool.lent()
}

/// What `owner` has against its gate.
pub(super) fn account(owner: &Owner) -> Account {
    owner.shared.lock().queue.account(owner.id)
}

/// An account with nothing delivered and `held` bytes in pipes.
pub(super) fn holding(held: usize) -> Account {
    Account {
        leased: 0,
        held: held.cast_signed(),
    }
}

/// Stops `client`, asserts that every thread ended for it, and that no byte, request or
/// closed owner is left in its books.
pub(super) fn assert_stops_settled(client: &Client) {
    assert_eq!(client.stop(HANG).detached, 0);
    assert!(client.shared.lock().queue.is_settled());
}

/// Waits until the clock sleeps without a time and has seen every change there was.
pub(super) fn clock_idles(client: &Client, sleeps: &Receiver<Slept>) {
    loop {
        let slept = sleeps.recv_timeout(HANG).unwrap();
        if slept.sleep == Sleep::Idle && slept.seen == client.shared.lock().clock.changes() {
            return;
        }
    }
}
