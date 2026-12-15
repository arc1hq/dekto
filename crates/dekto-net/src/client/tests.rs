//! The worker pool against the loopback server of [`crate::testing`]. Nothing here sleeps
//! to synchronise: a request is held by a server handler blocked on a channel (or by a
//! `Stall` reply) and released by the test, every wait is a channel receive, and the
//! receive timeout ([`HANG`]) only turns a hang into a failure. A receiver that is dropped
//! without another call shows as its channel disconnecting. What must not have happened yet is
//! asserted on the client's own state, never on time.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use dekto_core::http::{
    HeaderList, HttpError, HttpRequest, HttpUrl, MAX_RESPONSE_BYTES, MAX_UNTAKEN_BYTES, Method,
    RedirectMode,
};

use super::pool::Most;
use super::{
    Client, Lease, MAX_STREAMS, MAX_WORKERS, Open, Parts, Refusal, Reports, STOP_WAIT, Stopped,
    open_to_head,
};
use crate::socket::Setup;
use crate::testing::{Reply, Server};
use crate::transport::Deadline;
use crate::{Agent, Cancel, Config, OpenResponse};

mod clock;
mod endings;
mod lending;
mod opened;
mod support;

use support::{Event, Given, Opened, assert_untouched, recorder};

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(10);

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
    client_running(workers, Box::new(open_to_head))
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
        open: Box::new(open_to_head),
        sockets: Setup::default(),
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
    let whole = Opened::new(&owner, &server.url("/a")).whole();
    assert_eq!(whole.text(), "/a");
    assert_eq!(whole.thread, "dekto-net-1");
    assert_eq!(counts(&client), (1, 0));
}

#[test]
fn requests_run_in_submission_order_over_every_owner() {
    let client = client_with(1);
    let (first, second) = (client.owner(), client.owner());
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"held"));
    let server = echo();
    let blocker = Opened::new(&first, &held.url());
    arrival(&arrivals);

    let (order, done) = recorder();
    for (owner, path) in [(&first, "/b"), (&second, "/c"), (&first, "/d")] {
        owner.open(fetch(&server.url(path)), order.clone()).unwrap();
    }
    assert_eq!(counts(&client), (1, 3));
    held.release();

    assert_eq!(blocker.whole().text(), "held");
    // Each ends, unasked since it is small, before the next one's head.
    for path in ["/b", "/c", "/d"] {
        assert!(matches!(
            done.recv_timeout(HANG),
            Ok(Event::Head(response, _)) if response.url.as_str() == server.url(path)
        ));
        assert!(matches!(
            done.recv_timeout(HANG),
            Ok(Event::Part(part, _)) if part.end && part.bytes == path.as_bytes()
        ));
    }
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
    let requests: Vec<Opened> = servers
        .iter()
        .map(|server| Opened::new(&owner, &server.url()))
        .collect();
    for _ in 0..MAX_WORKERS {
        arrival(&arrivals);
    }
    // Every worker is inside a request, so the seventh cannot have left the queue.
    assert_eq!(counts(&client), (MAX_WORKERS, 1));

    servers[0].release();
    let first = requests[0].whole();
    assert_eq!(first.text(), "done");
    arrival(&arrivals);
    assert_eq!(counts(&client), (MAX_WORKERS, 0));
    let mut threads = vec![first.thread];
    for (server, request) in servers.iter().zip(&requests).skip(1) {
        server.release();
        threads.push(request.whole().thread);
    }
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
    let blocker = Opened::new(&owner, &held.url());
    arrival(&arrivals);
    let cancelled = Opened::new(&owner, &server.url("/cancelled"));
    assert_eq!(counts(&client), (1, 1));

    cancelled.ticket.cancel();
    // The receiver goes with the cancel itself, before any worker sees the request.
    cancelled.assert_dropped_already();
    assert_eq!(counts(&client), (1, 0));
    cancelled.ticket.cancel();

    held.release();
    assert_eq!(blocker.whole().text(), "held");
    let receiver = Opened::new(&owner, &server.url("/next"));
    assert_eq!(receiver.whole().text(), "/next");
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/next"]);
}

#[test]
fn cancelling_a_running_request_closes_its_connection_and_delivers_nothing() {
    let client = client_with(1);
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::stalling(&arrived);
    let cancelled = Opened::new(&owner, &held.url());
    arrival(&arrivals);

    // Nothing was sent back, so the worker ends the request before the server answers
    // only because its connection was shut down.
    cancelled.ticket.cancel();
    cancelled.assert_dropped();
    cancelled.ticket.cancel();

    // Answered, the stall holds the connection until the client side is closed; the server
    // takes the next connection only after that, and the worker runs it on a rebuilt agent.
    held.release();
    let receiver = Opened::new(&owner, &held.server.url("/after"));
    assert_eq!(receiver.whole().text(), "/after");
}

#[test]
fn a_cancel_after_completion_changes_nothing() {
    let client = client_with(1);
    let owner = client.owner();
    let server = echo();
    let receiver = Opened::new(&owner, &server.url("/a"));
    assert_eq!(receiver.whole().text(), "/a");
    receiver.ticket.cancel();
    receiver.ticket.cancel();
    // Delivered exactly once: the receiver is gone.
    receiver.assert_dropped();
    let receiver = Opened::new(&owner, &server.url("/b"));
    assert_eq!(receiver.whole().text(), "/b");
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
    let first = Opened::new(&owner, &server.url("/a"));
    let second = Opened::new(&owner, &held.url());

    assert_eq!(first.whole().text(), "/a");
    arrival(&arrivals);
    first.ticket.cancel();
    held.release();
    assert_eq!(second.whole().text(), "b");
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
    let closing_running = Opened::new(&closing, &closing_held.url());
    let staying_running = Opened::new(&staying, &staying_held.url());
    arrival(&arrivals);
    arrival(&arrivals);
    let closing_queued = Opened::new(&closing, &server.url("/closing"));
    let staying_queued = Opened::new(&staying, &server.url("/staying"));
    assert_eq!(counts(&client), (2, 2));

    closing.close();
    closing_queued.assert_dropped_already();
    closing_running.assert_dropped();
    closing.close();
    let (receiver, events) = recorder();
    let refused = closing
        .open(fetch(&server.url("/late")), receiver)
        .unwrap_err();
    assert_eq!(refused.reason, Refusal::Closed);
    // Handed back unused: nothing called or dropped it.
    assert_untouched(&events);

    staying_held.release();
    assert_eq!(staying_running.whole().text(), "staying");
    assert_eq!(staying_queued.whole().text(), "/staying");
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
    let running = Opened::new(&owner, &held.url());
    arrival(&arrivals);
    let queued = Opened::new(&owner, &server.url("/queued"));

    drop(owner);
    queued.assert_dropped_already();
    running.assert_dropped();

    let other = client.owner();
    let receiver = Opened::new(&other, &server.url("/other"));
    assert_eq!(receiver.whole().text(), "/other");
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
        let whole = Opened::new(&owner, &large.url("/large")).whole();
        assert_eq!(whole.lease.bytes(), MAX_RESPONSE_BYTES);
        leases.push(whole.lease);
    }

    let (receiver, events) = recorder();
    let refused = owner
        .open(fetch(&server.url("/busy")), receiver)
        .unwrap_err();
    assert_eq!(refused.reason, Refusal::Busy);
    assert_untouched(&events);
    // The gate is the owner's alone.
    let receiver = Opened::new(&other, &server.url("/other"));
    assert_eq!(receiver.whole().text(), "/other");

    drop(leases.pop());
    let receiver = Opened::new(&owner, &server.url("/after"));
    assert_eq!(receiver.whole().text(), "/after");
}

#[test]
fn a_gated_owner_starts_no_queued_request_until_a_lease_is_dropped() {
    // A body held until it is asked for keeps the one worker, so the order is the queue's.
    let client = Client::with_parts(Parts {
        most: Most {
            workers: 1,
            lent: 0,
        },
        ..parts()
    });
    let (owner, other) = (client.owner(), client.owner());
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"held"));
    let large = largest();
    let server = echo();
    let blocker = Opened::new(&owner, &held.url());
    arrival(&arrivals);
    let first = Opened::new(&owner, &large.url("/a"));
    let second = Opened::new(&owner, &large.url("/b"));
    let gated = Opened::new(&owner, &server.url("/gated"));
    let others = Opened::new(&other, &server.url("/other"));

    held.release();
    assert_eq!(blocker.whole().text(), "held");
    let first = first.whole();
    let _second = second.whole();
    // Submitted after the gated request, yet it runs first: the gate closed when the
    // second large body was charged, before the worker looked for its next request.
    assert_eq!(others.whole().text(), "/other");
    assert_eq!(counts(&client), (1, 1));
    let targets: Vec<String> = server.requests().into_iter().map(|r| r.target).collect();
    assert_eq!(targets, ["/other"]);

    drop(first);
    assert_eq!(gated.whole().text(), "/gated");
}

#[test]
fn a_panicking_request_completes_crashed_and_the_worker_survives() {
    let open = opening(|agent, request, cancel, deadline| {
        assert!(
            !request.url().as_str().ends_with("/panic"),
            "a request that panics"
        );
        open_to_head(agent, request, cancel, deadline)
    });
    let client = client_running(1, open);
    let owner = client.owner();
    let server = echo();
    let receiver = Opened::new(&owner, &server.url("/panic"));
    assert_eq!(receiver.given(), Given::Failed(HttpError::Crashed));
    let whole = Opened::new(&owner, &server.url("/fine")).whole();
    assert_eq!(whole.text(), "/fine");
    assert_eq!(whole.thread, "dekto-net-1");
    assert_eq!(counts(&client), (1, 0));
}

#[test]
fn stop_cancels_a_stalled_request_returns_and_refuses_later_submits() {
    let client = Client::new(Config::default());
    let owner = client.owner();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::stalling(&arrived);
    let running = Opened::new(&owner, &held.url());
    arrival(&arrivals);

    let stopped = client.stop(STOP_WAIT);
    assert_eq!(stopped.joined + stopped.detached, 1);
    running.assert_dropped();
    let (receiver, events) = recorder();
    let refused = owner.open(fetch(&held.url()), receiver).unwrap_err();
    assert_eq!(refused.reason, Refusal::Stopped);
    assert_untouched(&events);
    assert_eq!(client.stop(STOP_WAIT), Stopped::default());
}

#[test]
fn a_request_that_ends_after_stop_is_not_delivered() {
    let (started, starts) = mpsc::channel();
    let (finish, finishing) = mpsc::channel::<()>();
    let (started, finishing) = (Mutex::new(started), Mutex::new(finishing));
    // A request no shutdown interrupts, like one inside a TCP connect.
    let open = opening(move |_, _, _, _| {
        started.lock().unwrap().send(()).unwrap();
        let _ = finishing.lock().unwrap().recv();
        Err(HttpError::Timeout)
    });
    let client = client_running(1, open);
    let owner = client.owner();
    let running = Opened::new(&owner, "http://127.0.0.1:9/never");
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
    running.assert_dropped();
}

#[test]
fn requests_no_worker_can_run_complete_crashed() {
    let client = client_with(0);
    let owner = client.owner();
    let receiver = Opened::new(&owner, "http://127.0.0.1:9/never");
    assert_eq!(receiver.given(), Given::Failed(HttpError::Crashed));
    assert_eq!(counts(&client), (0, 0));
}

#[test]
fn a_dropped_client_stops() {
    let client = client_with(1);
    let owner = client.owner();
    let shared = Arc::clone(&client.shared);
    drop(client);
    assert!(!shared.lock().open());
    let (receiver, _events) = recorder();
    let refused = owner
        .open(fetch("http://127.0.0.1:9/never"), receiver)
        .unwrap_err();
    assert_eq!(refused.reason, Refusal::Stopped);
}
