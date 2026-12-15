//! The worker pool against the loopback server of [`crate::testing`]. Nothing here sleeps
//! to synchronise: a request is held by a server handler blocked on a channel (or by a
//! `Stall` reply) and released by the test, every wait is a channel receive, and the
//! receive timeout ([`HANG`]) only turns a hang into a failure. A completion that is
//! dropped uncalled shows as its channel disconnecting. What must not have happened yet is
//! asserted on the client's own state, never on time.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dekto_core::http::{
    HeaderList, HttpError, HttpRequest, HttpResponse, HttpUrl, MAX_RESPONSE_BYTES,
    MAX_UNTAKEN_BYTES, Method, RedirectMode,
};

use super::pool::Most;
use super::{
    Client, Lease, MAX_STREAMS, MAX_WORKERS, Open, Parts, Refusal, Reports, STOP_WAIT, Stopped,
};
use crate::exchange::{self, Bound};
use crate::testing::{Reply, Server};
use crate::transport::Deadline;
use crate::{Agent, Cancel, Config, OpenResponse};

mod clock;
mod endings;
mod lending;
mod opened;
mod support;

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(10);

/// What a completion hands the test: the result, its lease and the worker thread's name.
struct Delivered {
    result: Result<HttpResponse, HttpError>,
    lease: Lease,
    thread: String,
}

impl Delivered {
    /// The body of a successful result, as text.
    fn body(&self) -> String {
        let response = self.result.as_ref().unwrap();
        String::from_utf8(response.body.as_bytes().to_vec()).unwrap()
    }
}

/// A completion that sends what it is given to the returned receiver; the receiver
/// disconnects with nothing received when the completion is dropped uncalled.
fn completion() -> (
    impl FnOnce(Result<HttpResponse, HttpError>, Lease) + Send + 'static,
    Receiver<Delivered>,
) {
    let (sender, receiver) = mpsc::channel();
    let complete = move |result, lease| {
        let thread = std::thread::current().name().unwrap_or("").to_owned();
        sender
            .send(Delivered {
                result,
                lease,
                thread,
            })
            .unwrap();
    };
    (complete, receiver)
}

/// The one result `receiver` gets, waiting for it.
fn delivered(receiver: &Receiver<Delivered>) -> Delivered {
    receiver.recv_timeout(HANG).unwrap()
}

/// Asserts that the completion behind `receiver` is (or will be) dropped uncalled.
fn assert_dropped(receiver: &Receiver<Delivered>) {
    assert!(matches!(
        receiver.recv_timeout(HANG),
        Err(RecvTimeoutError::Disconnected)
    ));
}

/// A GET of `url` that follows redirects.
fn fetch(url: &str) -> HttpRequest {
    HttpRequest::new(
        Method::new("GET").unwrap(),
        HttpUrl::new(url.to_owned()).unwrap(),
        HeaderList::new(),
        None,
        RedirectMode::Follow,
    )
    .unwrap()
}

/// A client with `workers` workers that runs requests on real agents.
fn client_with(workers: usize) -> Client {
    client_running(workers, Box::new(exchange::open))
}

/// A client with `workers` workers that runs requests with `open`.
fn client_running(workers: usize, open: Box<Open>) -> Client {
    let most = Most {
        workers,
        lent: MAX_STREAMS,
    };
    Client::with_parts(Parts {
        most,
        open,
        ..parts()
    })
}

/// What [`Client::new`] is made of, for a test to change.
fn parts() -> Parts {
    Parts {
        config: Config::default(),
        most: Most {
            workers: MAX_WORKERS,
            lent: MAX_STREAMS,
        },
        agent: Agent::new,
        open: Box::new(exchange::open),
        reports: Reports::default(),
    }
}

/// `open` as a client holds it. Naming the bound here is what lets a closure meet it.
fn opening<Opens>(open: Opens) -> Box<Open>
where
    Opens: for<'cancel> Fn(
            &Agent,
            &HttpRequest,
            &'cancel Cancel,
            Deadline,
            Bound,
        ) -> Result<OpenResponse<'cancel>, HttpError>
        + Send
        + Sync
        + 'static,
{
    Box::new(open)
}

/// A server that answers `200 OK` with the request's path as the body, and records it.
fn echo() -> Server {
    Server::start(|request| Reply::ok(request.target.as_bytes())).unwrap()
}

/// A server whose every request to `/held` waits, after announcing itself on `arrived`,
/// until the test releases it, and then gets `reply`. Until then the client has sent its
/// request and waits for the head with nothing to read, so only a shutdown of its agent
/// can end the wait early. Other paths get `200 OK` with the path as the body. It serves
/// one connection at a time, so another request is answered only once the held one's
/// connection has ended. `release` comes first so that dropping a `Held` releases its
/// handler before the server's drop joins the thread.
struct Held {
    release: Sender<()>,
    server: Server,
}

impl Held {
    fn start(arrived: &Sender<()>, reply: Reply) -> Self {
        let (release, released) = mpsc::channel::<()>();
        let released = Mutex::new(released);
        let arrived = Mutex::new(arrived.clone());
        let server = Server::start(move |request| {
            if request.target != "/held" {
                return Reply::ok(request.target.as_bytes());
            }
            // The test may have stopped listening.
            let _ = arrived.lock().unwrap().send(());
            // A dropped sender releases every later request too.
            let _ = released.lock().unwrap().recv();
            reply.clone()
        })
        .unwrap();
        Self { release, server }
    }

    /// Like [`Held::start`], answering with a head and part of a body and then holding the
    /// connection until the client closes it.
    fn stalling(arrived: &Sender<()>) -> Self {
        let partial = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\npartial";
        Self::start(arrived, Reply::Stall(partial.to_vec()))
    }

    fn url(&self) -> String {
        self.server.url("/held")
    }

    fn release(&self) {
        self.release.send(()).unwrap();
    }
}

/// Waits for one announcement on `arrived`.
fn arrival(arrived: &Receiver<()>) {
    arrived.recv_timeout(HANG).unwrap();
}

/// How many workers the client started, and how many requests are queued.
fn counts(client: &Client) -> (usize, usize) {
    let state = client.shared.lock();
    (state.pool.workers(), state.queue.len())
}

#[test]
fn a_client_starts_no_thread_before_the_first_request() {
    let client = Client::new(Config::default());
    assert_eq!(counts(&client), (0, 0));
    let server = echo();
    let owner = client.owner();
    let (complete, receiver) = completion();
    let _ticket = owner.submit(fetch(&server.url("/a")), complete).unwrap();
    let delivered = delivered(&receiver);
    assert_eq!(delivered.body(), "/a");
    assert_eq!(delivered.thread, "dekto-net-1");
    assert_eq!(counts(&client), (1, 0));
}

#[test]
fn requests_run_in_submission_order_over_every_owner() {
    let client = client_with(1);
    let (first, second) = (client.owner(), client.owner());
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"held"));
    let server = echo();
    let (complete, blocker) = completion();
    let _blocking = first.submit(fetch(&held.url()), complete).unwrap();
    arrival(&arrivals);

    let (order, done) = mpsc::channel();
    for (owner, path) in [(&first, "/b"), (&second, "/c"), (&first, "/d")] {
        let order = order.clone();
        let complete = move |result: Result<HttpResponse, HttpError>, _lease: Lease| {
            let body = result.unwrap().body.as_bytes().to_vec();
            order.send(String::from_utf8(body).unwrap()).unwrap();
        };
        let _ticket = owner.submit(fetch(&server.url(path)), complete).unwrap();
    }
    assert_eq!(counts(&client), (1, 3));
    held.release();

    assert_eq!(delivered(&blocker).body(), "held");
    let finished: Vec<String> = (0..3).map(|_| done.recv_timeout(HANG).unwrap()).collect();
    assert_eq!(finished, ["/b", "/c", "/d"]);
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/b", "/c", "/d"]);
}

#[test]
fn six_requests_run_at_once_and_the_seventh_waits_for_a_worker() {
    let client = Client::new(Config::default());
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let servers: Vec<Held> = (0..=MAX_WORKERS)
        .map(|_| Held::start(&arrived, Reply::ok(b"done")))
        .collect();
    let mut receivers = Vec::new();
    for server in &servers {
        let (complete, receiver) = completion();
        let _ticket = owner.submit(fetch(&server.url()), complete).unwrap();
        receivers.push(receiver);
    }
    for _ in 0..MAX_WORKERS {
        arrival(&arrivals);
    }
    // Every worker is inside a request, so the seventh cannot have left the queue.
    assert_eq!(counts(&client), (MAX_WORKERS, 1));

    servers[0].release();
    let first = delivered(&receivers[0]);
    assert_eq!(first.body(), "done");
    arrival(&arrivals);
    assert_eq!(counts(&client), (MAX_WORKERS, 0));
    // Results from here on may be errors: a dropped server cuts its connection.
    drop(servers);
    let mut threads: Vec<String> = receivers[1..]
        .iter()
        .map(|receiver| delivered(receiver).thread)
        .collect();
    threads.push(first.thread);
    threads.sort_unstable();
    threads.dedup();
    let names: Vec<String> = (1..=MAX_WORKERS)
        .map(|n| format!("dekto-net-{n}"))
        .collect();
    assert_eq!(threads, names);
}

#[test]
fn a_cancelled_queued_request_never_reaches_its_server() {
    let client = client_with(1);
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"held"));
    let server = echo();
    let (complete, blocker) = completion();
    let _blocking = owner.submit(fetch(&held.url()), complete).unwrap();
    arrival(&arrivals);
    let (complete, cancelled) = completion();
    let ticket = owner
        .submit(fetch(&server.url("/cancelled")), complete)
        .unwrap();
    assert_eq!(counts(&client), (1, 1));

    ticket.cancel();
    // The completion goes with the cancel itself, before any worker sees the request.
    assert_eq!(cancelled.try_recv().err(), Some(TryRecvError::Disconnected));
    assert_eq!(counts(&client), (1, 0));
    ticket.cancel();

    held.release();
    assert_eq!(delivered(&blocker).body(), "held");
    let (complete, receiver) = completion();
    let _next = owner.submit(fetch(&server.url("/next")), complete).unwrap();
    assert_eq!(delivered(&receiver).body(), "/next");
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/next"]);
}

#[test]
fn cancelling_a_running_request_closes_its_connection_and_delivers_nothing() {
    let client = client_with(1);
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::stalling(&arrived);
    let (complete, cancelled) = completion();
    let ticket = owner.submit(fetch(&held.url()), complete).unwrap();
    arrival(&arrivals);

    // Nothing was sent back, so the worker ends the request before the server answers
    // only because its connection was shut down.
    ticket.cancel();
    assert_dropped(&cancelled);
    ticket.cancel();

    // Answered, the stall holds the connection until the client side is closed; the server
    // takes the next connection only after that, and the worker runs it on a rebuilt agent.
    held.release();
    let (complete, receiver) = completion();
    let _after = owner
        .submit(fetch(&held.server.url("/after")), complete)
        .unwrap();
    assert_eq!(delivered(&receiver).body(), "/after");
}

#[test]
fn a_cancel_after_completion_changes_nothing() {
    let client = client_with(1);
    let owner = client.owner();
    let server = echo();
    let (complete, receiver) = completion();
    let ticket = owner.submit(fetch(&server.url("/a")), complete).unwrap();
    assert_eq!(delivered(&receiver).body(), "/a");
    ticket.cancel();
    ticket.cancel();
    // Delivered exactly once: the completion is gone.
    assert_dropped(&receiver);
    let (complete, receiver) = completion();
    let _next = owner.submit(fetch(&server.url("/b")), complete).unwrap();
    assert_eq!(delivered(&receiver).body(), "/b");
}

/// THE RACE (unit net-d, §4.2): a late cancel of A, which the worker finished, must not
/// shut down the agent the same worker now runs B on.
#[test]
fn a_late_cancel_never_reaches_the_next_request_on_the_same_worker() {
    let client = client_with(1);
    let owner = client.owner();
    let server = echo();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"b"));
    let (complete, first) = completion();
    let ticket = owner.submit(fetch(&server.url("/a")), complete).unwrap();
    let (complete, second) = completion();
    let _second = owner.submit(fetch(&held.url()), complete).unwrap();

    assert_eq!(delivered(&first).body(), "/a");
    arrival(&arrivals);
    ticket.cancel();
    held.release();
    assert_eq!(delivered(&second).body(), "b");
}

#[test]
fn closing_an_owner_cancels_only_its_own_requests() {
    let client = client_with(2);
    let (closing, staying) = (client.owner(), client.owner());
    let (arrived, arrivals) = mpsc::channel();
    let (closing_held, staying_held) = (
        Held::start(&arrived, Reply::ok(b"closing")),
        Held::start(&arrived, Reply::ok(b"staying")),
    );
    let server = echo();
    let (complete, closing_running) = completion();
    let _a = closing
        .submit(fetch(&closing_held.url()), complete)
        .unwrap();
    let (complete, staying_running) = completion();
    let _b = staying
        .submit(fetch(&staying_held.url()), complete)
        .unwrap();
    arrival(&arrivals);
    arrival(&arrivals);
    let (complete, closing_queued) = completion();
    let _c = closing
        .submit(fetch(&server.url("/closing")), complete)
        .unwrap();
    let (complete, staying_queued) = completion();
    let _d = staying
        .submit(fetch(&server.url("/staying")), complete)
        .unwrap();
    assert_eq!(counts(&client), (2, 2));

    closing.close();
    assert_eq!(
        closing_queued.try_recv().err(),
        Some(TryRecvError::Disconnected)
    );
    assert_dropped(&closing_running);
    closing.close();
    let (complete, refused) = completion();
    let refusal = closing
        .submit(fetch(&server.url("/late")), complete)
        .unwrap_err();
    assert_eq!(refusal.reason, Refusal::Closed);
    // Handed back unused: nothing called or dropped it.
    assert_eq!(refused.try_recv().err(), Some(TryRecvError::Empty));

    staying_held.release();
    assert_eq!(delivered(&staying_running).body(), "staying");
    assert_eq!(delivered(&staying_queued).body(), "/staying");
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/staying"]);
}

#[test]
fn dropping_an_owner_cancels_its_requests() {
    let client = client_with(1);
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"held"));
    let server = echo();
    let (complete, running) = completion();
    let _a = owner.submit(fetch(&held.url()), complete).unwrap();
    arrival(&arrivals);
    let (complete, queued) = completion();
    let _b = owner
        .submit(fetch(&server.url("/queued")), complete)
        .unwrap();

    drop(owner);
    assert_eq!(queued.try_recv().err(), Some(TryRecvError::Disconnected));
    assert_dropped(&running);

    let other = client.owner();
    let (complete, receiver) = completion();
    let _c = other
        .submit(fetch(&server.url("/other")), complete)
        .unwrap();
    assert_eq!(delivered(&receiver).body(), "/other");
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/other"]);
}

/// A server that answers every request with a body of [`MAX_RESPONSE_BYTES`].
fn largest() -> Server {
    let body = vec![b'x'; MAX_RESPONSE_BYTES];
    Server::start(move |_request| Reply::ok(&body)).unwrap()
}

#[test]
fn the_byte_gate_refuses_busy_until_a_lease_is_dropped() {
    // Two of the largest bodies fill the gate exactly.
    assert_eq!(2 * MAX_RESPONSE_BYTES, MAX_UNTAKEN_BYTES);
    let client = client_with(1);
    let (owner, other) = (client.owner(), client.owner());
    let large = largest();
    let server = echo();
    let mut leases = Vec::new();
    for _ in 0..2 {
        let (complete, receiver) = completion();
        let _ticket = owner.submit(fetch(&large.url("/large")), complete).unwrap();
        let delivered = delivered(&receiver);
        assert_eq!(delivered.lease.bytes(), MAX_RESPONSE_BYTES);
        leases.push(delivered.lease);
    }

    let (complete, refused) = completion();
    let refusal = owner
        .submit(fetch(&server.url("/busy")), complete)
        .unwrap_err();
    assert_eq!(refusal.reason, Refusal::Busy);
    assert_eq!(refused.try_recv().err(), Some(TryRecvError::Empty));
    // The gate is the owner's alone.
    let (complete, receiver) = completion();
    let _other = other
        .submit(fetch(&server.url("/other")), complete)
        .unwrap();
    assert_eq!(delivered(&receiver).body(), "/other");

    drop(leases.pop());
    let (complete, receiver) = completion();
    let _after = owner
        .submit(fetch(&server.url("/after")), complete)
        .unwrap();
    assert_eq!(delivered(&receiver).body(), "/after");
}

#[test]
fn a_gated_owner_starts_no_queued_request_until_a_lease_is_dropped() {
    let client = client_with(1);
    let (owner, other) = (client.owner(), client.owner());
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"held"));
    let large = largest();
    let server = echo();
    let (complete, blocker) = completion();
    let _blocking = owner.submit(fetch(&held.url()), complete).unwrap();
    arrival(&arrivals);
    let (complete, first) = completion();
    let _a = owner.submit(fetch(&large.url("/a")), complete).unwrap();
    let (complete, second) = completion();
    let _b = owner.submit(fetch(&large.url("/b")), complete).unwrap();
    let (complete, gated) = completion();
    let _c = owner
        .submit(fetch(&server.url("/gated")), complete)
        .unwrap();
    let (complete, others) = completion();
    let _d = other
        .submit(fetch(&server.url("/other")), complete)
        .unwrap();

    held.release();
    assert_eq!(delivered(&blocker).body(), "held");
    let first = delivered(&first);
    let _second = delivered(&second);
    // Submitted after the gated request, yet it runs first: the gate closed when the
    // second large body was charged, before the worker looked for its next request.
    assert_eq!(delivered(&others).body(), "/other");
    assert_eq!(counts(&client), (1, 1));
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/other"]);

    drop(first);
    assert_eq!(delivered(&gated).body(), "/gated");
}

#[test]
fn a_panicking_request_completes_crashed_and_the_worker_survives() {
    let open = opening(|agent, request, cancel, deadline, bound| {
        assert!(
            !request.url().as_str().ends_with("/panic"),
            "a request that panics"
        );
        exchange::open(agent, request, cancel, deadline, bound)
    });
    let client = client_running(1, open);
    let owner = client.owner();
    let server = echo();
    let (complete, receiver) = completion();
    let _a = owner
        .submit(fetch(&server.url("/panic")), complete)
        .unwrap();
    assert_eq!(delivered(&receiver).result.unwrap_err(), HttpError::Crashed);
    let (complete, receiver) = completion();
    let _b = owner.submit(fetch(&server.url("/fine")), complete).unwrap();
    let delivered = delivered(&receiver);
    assert_eq!(delivered.body(), "/fine");
    assert_eq!(delivered.thread, "dekto-net-1");
    assert_eq!(counts(&client), (1, 0));
}

#[test]
fn a_panicking_completion_does_not_end_its_worker() {
    let client = client_with(1);
    let owner = client.owner();
    let server = echo();
    let complete = |_result: Result<HttpResponse, HttpError>, _lease: Lease| {
        panic!("a completion that panics");
    };
    let _a = owner.submit(fetch(&server.url("/a")), complete).unwrap();
    let (complete, receiver) = completion();
    let _b = owner.submit(fetch(&server.url("/b")), complete).unwrap();
    assert_eq!(delivered(&receiver).body(), "/b");
    assert_eq!(counts(&client), (1, 0));
}

#[test]
fn stop_cancels_a_stalled_request_returns_and_refuses_later_submits() {
    let client = Client::new(Config::default());
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::stalling(&arrived);
    let (complete, running) = completion();
    let _a = owner.submit(fetch(&held.url()), complete).unwrap();
    arrival(&arrivals);

    let stopped = client.stop(STOP_WAIT);
    assert_eq!(stopped.joined + stopped.detached, 1);
    assert_dropped(&running);
    let (complete, refused) = completion();
    let refusal = owner.submit(fetch(&held.url()), complete).unwrap_err();
    assert_eq!(refusal.reason, Refusal::Stopped);
    assert_eq!(refused.try_recv().err(), Some(TryRecvError::Empty));
    assert_eq!(client.stop(STOP_WAIT), Stopped::default());
}

#[test]
fn a_request_that_ends_after_stop_is_not_delivered() {
    let (started, starts) = mpsc::channel();
    let (finish, finishing) = mpsc::channel::<()>();
    let (started, finishing) = (Mutex::new(started), Mutex::new(finishing));
    // A request no shutdown interrupts, like one inside a TCP connect.
    let open = opening(move |_, _, _, _, _| {
        started.lock().unwrap().send(()).unwrap();
        let _ = finishing.lock().unwrap().recv();
        Err(HttpError::Timeout)
    });
    let client = client_running(1, open);
    let owner = client.owner();
    let (complete, running) = completion();
    let _a = owner
        .submit(fetch("http://127.0.0.1:9/never"), complete)
        .unwrap();
    arrival(&starts);

    let stopped = client.stop(Duration::ZERO);
    assert_eq!(
        stopped,
        Stopped {
            joined: 0,
            detached: 1
        }
    );
    finish.send(()).unwrap();
    assert_dropped(&running);
}

#[test]
fn requests_no_worker_can_run_complete_crashed() {
    let client = client_with(0);
    let owner = client.owner();
    let (complete, receiver) = completion();
    let _a = owner
        .submit(fetch("http://127.0.0.1:9/never"), complete)
        .unwrap();
    assert_eq!(delivered(&receiver).result.unwrap_err(), HttpError::Crashed);
    assert_eq!(counts(&client), (0, 0));
}

#[test]
fn a_dropped_client_stops() {
    let client = client_with(1);
    let owner = client.owner();
    let shared = Arc::clone(&client.shared);
    drop(client);
    assert!(!shared.lock().open());
    let (complete, _receiver) = completion();
    let refusal = owner
        .submit(fetch("http://127.0.0.1:9/never"), complete)
        .unwrap_err();
    assert_eq!(refusal.reason, Refusal::Stopped);
}
