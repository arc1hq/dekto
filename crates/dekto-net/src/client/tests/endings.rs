//! The four ways a body can be ended from outside its thread, each with the thread parked for
//! want of room and with it inside a read. The thread says itself where it is, so no test
//! guesses. Every one ends with the same thread running another request, and with nothing
//! left in the client's books.

use dekto_core::http::{BodyDemand, STREAM_WINDOW_BYTES};

use super::super::clock::Slept;
use super::support::{
    Given, Opened, Sent, Taps, account, assert_stops_settled, clock_idles, holding, last, more,
    open_telling,
};
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Cancel,
    Close,
    Stop,
    Clock,
}

const ENDINGS: [Ending; 4] = [Ending::Cancel, Ending::Close, Ending::Stop, Ending::Clock];

/// How long no byte may move in a test whose clock has to end something: short enough to wait
/// for, and long enough for the test to get there first on a busy machine.
const SHORT: Duration = Duration::from_secs(1);

/// One thread, which no body ever leaves: what runs next on it had to wait for its end.
const ONE_THREAD: Most = Most {
    workers: 1,
    lent: 0,
};

/// A client and what its threads report.
struct Watched {
    client: Client,
    parks: Receiver<()>,
    sleeps: Receiver<Slept>,
}

impl Watched {
    fn new(config: Config, open: Box<Open>) -> Self {
        let (parking, parks) = mpsc::channel();
        let (sleeping, sleeps) = mpsc::channel();
        Self {
            client: Client::with_parts(Parts {
                config,
                most: ONE_THREAD,
                open,
                reports: Reports {
                    parks: Some(parking),
                    sleeps: Some(sleeping),
                },
                ..parts()
            }),
            parks,
            sleeps,
        }
    }

    fn parked(&self) {
        self.parks.recv_timeout(HANG).unwrap();
    }

    /// Makes `ending` happen to `opened`, the only body there is; the clock's comes by
    /// itself.
    fn end(&self, ending: Ending, owner: &super::super::Owner, opened: &Opened) {
        match ending {
            Ending::Cancel => opened.ticket.cancel(),
            Ending::Close => owner.close(),
            Ending::Stop => {
                // The thread and the clock.
                let both = Stopped {
                    joined: 2,
                    detached: 0,
                };
                assert_eq!(self.client.stop(HANG), both);
            }
            Ending::Clock => {}
        }
    }
}

fn config(ending: Ending) -> Config {
    let config = Config::default().with_idle_timeout(HANG * 100);
    if ending == Ending::Clock {
        config.with_stream_idle_timeout(SHORT)
    } else {
        config
    }
}

#[test]
fn every_ending_ends_a_held_body_whose_thread_is_parked() {
    for ending in ENDINGS {
        let taps = Taps::default();
        let watched = Watched::new(config(ending), taps.open());
        let (owner, other) = (watched.client.owner(), watched.client.owner());
        let tap = taps.sent(Sent::Announced(MAX_RESPONSE_BYTES + 1));
        let (opened, thread) = Opened::with_head(&owner, &tap.url);
        tap.send(&vec![7; STREAM_WINDOW_BYTES]);
        watched.parked();
        if ending != Ending::Clock {
            assert_eq!(account(&owner), holding(STREAM_WINDOW_BYTES), "{ending:?}");
        }

        watched.end(ending, &owner, &opened);
        if ending == Ending::Clock {
            assert_eq!(opened.given(), Given::Failed(HttpError::Timeout));
        }
        opened.assert_dropped();
        assert_eq!(account(&owner), holding(0), "{ending:?}");
        if ending != Ending::Stop {
            let next = taps.tap();
            let (after, same_thread) = Opened::with_head(&other, &next.url);
            drop(next);
            assert_eq!(after.given(), last(b""), "{ending:?}");
            assert_eq!(same_thread, thread, "{ending:?}");
        }
        assert_stops_settled(&watched.client);
    }
}

#[test]
fn every_ending_ends_a_stream_whose_thread_is_parked() {
    for ending in ENDINGS {
        let taps = Taps::default();
        let watched = Watched::new(config(ending), taps.open());
        let (owner, other) = (watched.client.owner(), watched.client.owner());
        let tap = taps.tap();
        let (opened, thread) = Opened::with_head(&owner, &tap.url);
        opened.ticket.read(BodyDemand::Next).unwrap();
        tap.send(b"first");
        assert_eq!(opened.given(), more(b"first"));
        tap.send(&vec![7; STREAM_WINDOW_BYTES]);
        watched.parked();

        watched.end(ending, &owner, &opened);
        if ending == Ending::Clock {
            // Nobody asks, so only the clock's own state tells that it happened.
            clock_idles(&watched.client, &watched.sleeps);
            opened.assert_quiet();
            assert_eq!(opened.next(), Given::Failed(HttpError::Timeout));
        }
        opened.assert_dropped();
        assert_eq!(account(&owner), holding(0), "{ending:?}");
        if ending != Ending::Stop {
            let next = taps.tap();
            let (after, same_thread) = Opened::with_head(&other, &next.url);
            drop(next);
            assert_eq!(after.given(), last(b""), "{ending:?}");
            assert_eq!(same_thread, thread, "{ending:?}");
        }
        assert_stops_settled(&watched.client);
    }
}

/// The body goes on until the connection closes, so the shutdown that ends the read looks like
/// its clean end: whoever ends it has to end the pipe first.
const UNTIL_CLOSED: &[u8] = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\npartial";

#[test]
fn every_ending_ends_a_body_whose_thread_is_inside_a_read() {
    for ending in ENDINGS {
        for streamed in [false, true] {
            let silent = Server::start(|_| Reply::Stall(UNTIL_CLOSED.to_vec())).unwrap();
            let server = echo();
            let (reading, reads) = mpsc::channel();
            let config = if streamed || ending != Ending::Clock {
                config(ending)
            } else {
                // Long enough for the head to arrive.
                config(ending).with_deadline(2 * SHORT)
            };
            let watched = Watched::new(config, open_telling(&reading));
            let (owner, other) = (watched.client.owner(), watched.client.owner());
            let (opened, thread) = Opened::with_head(&owner, &silent.url("/"));
            // The first read got all there is.
            arrival(&reads);
            arrival(&reads);
            if streamed {
                assert_eq!(opened.next(), more(b"partial"));
                opened.ticket.read(BodyDemand::Next).unwrap();
            }

            watched.end(ending, &owner, &opened);
            if ending == Ending::Clock {
                assert_eq!(opened.given(), Given::Failed(HttpError::Timeout));
            }
            opened.assert_dropped();
            assert_eq!(account(&owner), holding(0), "{ending:?}");
            if ending != Ending::Stop {
                // The agent that was shut down was replaced.
                let (after, same_thread) = Opened::with_head(&other, &server.url("/after"));
                assert_eq!(after.given(), last(b"/after"), "{ending:?}");
                assert_eq!(same_thread, thread, "{ending:?}");
            }
            assert_stops_settled(&watched.client);
        }
    }
}

#[test]
fn a_request_cancelled_while_its_head_is_out_is_never_called_back() {
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::stalling(&arrived);
    let client = client_with(1);
    let owner = client.owner();
    let opened = Opened::new(&owner, &held.url());
    arrival(&arrivals);
    opened.ticket.cancel();
    opened.assert_dropped();
    assert_stops_settled(&client);
}

/// A stream whose end the app has not read outlives its thread's work, so cancelling it can
/// come while that thread runs another request.
#[test]
fn a_late_cancel_of_an_ended_stream_leaves_the_threads_next_request_alone() {
    let script = crate::testing::Script::new(UNTIL_CLOSED, vec![b"!".to_vec()]);
    let first = Server::start({
        let script = script.clone();
        move |_| Reply::Script(script.clone())
    })
    .unwrap();
    let (arrived, arrivals) = mpsc::channel();
    let held = Held::start(&arrived, Reply::ok(b"second"));
    let client = Client::with_parts(Parts {
        most: ONE_THREAD,
        ..parts()
    });
    let owner = client.owner();
    let (ended, thread) = Opened::with_head(&owner, &first.url("/"));
    assert_eq!(ended.next(), more(b"partial"));
    assert!(script.cue().send_next());
    let second = Opened::new(&owner, &held.url());
    // The only thread is inside the second request, so it is done with the first.
    arrival(&arrivals);
    ended.ticket.cancel();
    ended.assert_dropped();
    held.release();
    assert_eq!(second.head().1, thread);
    assert_eq!(second.given(), last(b"second"));
}

/// Parks one body, streams another, queues a third and has the clock running.
#[test]
fn stop_ends_every_kind_of_body_inside_its_wait() {
    let silent = Server::start(|_| Reply::Stall(UNTIL_CLOSED.to_vec())).unwrap();
    let large = Server::start(|_| {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            MAX_RESPONSE_BYTES + 1
        );
        Reply::Raw([head.as_bytes(), &vec![7; MAX_RESPONSE_BYTES + 1]].concat())
    })
    .unwrap();
    let (arrived, arrivals) = mpsc::channel();
    let waiting = Held::stalling(&arrived);
    let (parking, parks) = mpsc::channel();
    let client = Client::with_parts(Parts {
        most: Most {
            workers: 1,
            lent: 2,
        },
        reports: Reports {
            parks: Some(parking),
            ..Reports::default()
        },
        ..parts()
    });
    let owner = client.owner();
    let (held, _) = Opened::with_head(&owner, &large.url("/"));
    parks.recv_timeout(HANG).unwrap();
    let (stream, _) = Opened::with_head(&owner, &silent.url("/"));
    assert_eq!(stream.next(), more(b"partial"));
    stream.ticket.read(BodyDemand::Next).unwrap();
    let before_head = Opened::new(&owner, &waiting.url());
    arrival(&arrivals);
    let queued = Opened::new(&owner, &waiting.url());
    assert_eq!(support::lent(&client), (2, 0));
    assert_eq!(counts(&client), (1, 1));

    // Three threads and the clock; two of the threads came after the first worker.
    let stopped = client.stop(HANG);
    assert_eq!(
        stopped,
        Stopped {
            joined: 2,
            detached: 0
        }
    );
    for opened in [&held, &stream, &before_head, &queued] {
        opened.assert_dropped();
    }
    // Every thread let go of the client: what is left is its own, the owner's and the tickets'.
    assert_eq!(Arc::strong_count(&client.shared), 1 + 1 + 4);
    assert_eq!(account(&owner), holding(0));
    assert!(client.shared.lock().queue.is_settled());
}
