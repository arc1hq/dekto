//! A response opened at its head and read through its ticket, on the client's threads.

use std::io::Write;

use dekto_core::http::{BodyDemand, HeadBody, STREAM_WINDOW_BYTES};
use flate2::Compression;
use flate2::write::GzEncoder;

use super::super::AskError;
use super::support::{
    Given, Opened, Sent, Taps, account, assert_stops_settled, holding, last, more, recorder,
};
use super::*;
use crate::testing::Script;

/// A client that runs the bodies of `taps`.
fn client_of(taps: &Taps) -> Client {
    client_running(1, taps.open())
}

#[test]
fn the_head_comes_first_and_then_each_part_as_it_is_asked_for() {
    let script = Script::new(
        b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\n\r\n",
        vec![b"one".to_vec(), b"two".to_vec()],
    );
    let server = Server::start({
        let script = script.clone();
        move |_| Reply::Script(script.clone())
    })
    .unwrap();
    let client = Client::new(Config::default());
    let owner = client.owner();
    let opened = Opened::new(&owner, &server.url("/chat"));
    // Nothing of the body is released yet.
    let (head, thread) = opened.head();
    assert_eq!(head.status.get(), 200);
    assert_eq!(head.url.as_str(), server.url("/chat"));
    assert_eq!(head.body, HeadBody::Follows);
    assert_eq!(thread, "dekto-net-1");
    for piece in [b"one", b"two"] {
        opened.ticket.read(BodyDemand::Next).unwrap();
        opened.assert_quiet();
        assert!(script.cue().send_next());
        assert_eq!(opened.given(), more(piece));
    }
    assert_eq!(opened.next(), last(b""));
    opened.assert_dropped();
    // Asked once more, the body that is over says nothing.
    assert_eq!(opened.ticket.read(BodyDemand::Next), Ok(()));
    assert_stops_settled(&client);
}

#[test]
fn a_body_comes_whole_unasked_or_asked_for() {
    let taps = Taps::default();
    let client = client_of(&taps);
    let owner = client.owner();
    for asked in [false, true] {
        let tap = taps.tap();
        let (opened, _) = Opened::with_head(&owner, &tap.url);
        tap.wait_for_read();
        if asked {
            opened.ticket.read(BodyDemand::Rest).unwrap();
        }
        tap.send(b"one ");
        tap.send(b"two");
        drop(tap);
        assert_eq!(opened.given(), last(b"one two"), "asked: {asked}");
        opened.assert_dropped();
    }
    assert_stops_settled(&client);
}

#[test]
fn a_head_without_a_body_is_followed_by_an_empty_last_part() {
    let server = Server::start(|_| {
        Reply::Raw(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_vec())
    })
    .unwrap();
    let client = client_with(1);
    let owner = client.owner();
    let opened = Opened::new(&owner, &server.url("/"));
    assert_eq!(opened.head().0.body, HeadBody::None);
    assert_eq!(opened.given(), last(b""));
}

#[test]
fn a_request_that_fails_before_its_head_only_fails() {
    let client = client_running(1, opening(|_, _, _, _, _| Err(HttpError::Connect)));
    let owner = client.owner();
    let opened = Opened::new(&owner, "http://127.0.0.1/");
    assert_eq!(opened.given(), Given::Failed(HttpError::Connect));
    opened.assert_dropped();
    assert_eq!(opened.ticket.read(BodyDemand::Next), Err(AskError::NoBody));
    assert_stops_settled(&client);
}

#[test]
fn an_ask_that_makes_no_sense_is_refused_and_changes_nothing() {
    let taps = Taps::default();
    let client = client_of(&taps);
    let owner = client.owner();
    let tap = taps.tap();
    let (opened, _) = Opened::with_head(&owner, &tap.url);
    opened.ticket.read(BodyDemand::Next).unwrap();
    assert_eq!(opened.ticket.read(BodyDemand::Next), Err(AskError::Waiting));
    tap.send(b"one");
    assert_eq!(opened.given(), more(b"one"));
    assert_eq!(
        opened.ticket.read(BodyDemand::Rest),
        Err(AskError::Streaming)
    );
    tap.send(b"two");
    assert_eq!(opened.next(), more(b"two"));
}

#[test]
fn a_refused_open_hands_the_receiver_back() {
    let client = client_with(1);
    let closed = client.owner();
    closed.close();
    let (receiver, events) = recorder();
    let refused = closed
        .open(fetch("http://127.0.0.1/"), receiver)
        .unwrap_err();
    assert_eq!(refused.reason, Refusal::Closed);
    assert!(matches!(events.try_recv().err(), Some(TryRecvError::Empty)));

    let owner = client.owner();
    let _ = client.stop(HANG);
    let refused = owner
        .open(fetch("http://127.0.0.1/"), refused.completion)
        .unwrap_err();
    assert_eq!(refused.reason, Refusal::Stopped);
    assert!(matches!(events.try_recv().err(), Some(TryRecvError::Empty)));
}

/// A request wanted whole has no head to wait for, so ureq can hold all of it to the deadline
/// as before; an opened one may become a stream, which such a limit would cut off.
#[test]
fn only_a_submitted_request_is_held_to_its_deadline_by_ureq() {
    let (seen, bounds) = mpsc::channel();
    let open = opening(move |_, _, _, _, bound| {
        seen.send(bound).unwrap();
        Err(HttpError::Connect)
    });
    let client = client_running(1, open);
    let owner = client.owner();
    let (complete, receiver) = completion();
    let _submitted = owner.submit(fetch("http://127.0.0.1/"), complete).unwrap();
    assert_eq!(delivered(&receiver).result, Err(HttpError::Connect));
    assert_eq!(bounds.recv_timeout(HANG), Ok(Bound::Exchange));
    let opened = Opened::new(&owner, "http://127.0.0.1/");
    assert_eq!(opened.given(), Given::Failed(HttpError::Connect));
    assert_eq!(bounds.recv_timeout(HANG), Ok(Bound::Head));
}

#[test]
fn a_parts_lease_holds_its_bytes_longer_than_its_request() {
    let taps = Taps::default();
    let client = client_of(&taps);
    let owner = client.owner();
    let tap = taps.tap();
    let (opened, _) = Opened::with_head(&owner, &tap.url);
    opened.ticket.read(BodyDemand::Next).unwrap();
    tap.send(b"first");
    let (_, first) = opened.leased();
    opened.ticket.read(BodyDemand::Next).unwrap();
    tap.send(b"then");
    let (_, then) = opened.leased();
    assert_eq!(account(&owner).leased, 9);
    drop(tap);
    assert_eq!(opened.next(), last(b""));
    drop(opened);
    assert_eq!(account(&owner).leased, 9);
    drop(first);
    assert_eq!(account(&owner).leased, 4);

    // Closing the owner leaves them to the lease too, which ends the owner's books.
    owner.close();
    assert_eq!(account(&owner).leased, 4);
    drop(then);
    assert_eq!(account(&owner).leased, 0);
    assert_stops_settled(&client);
}

#[test]
fn held_bodies_close_the_gate_and_reading_one_opens_it() {
    let taps = Taps::default();
    let (parking, parks) = mpsc::channel();
    let client = Client::with_parts(Parts {
        open: taps.open(),
        reports: Reports {
            parks: Some(parking),
            ..Reports::default()
        },
        ..parts()
    });
    let owner = client.owner();
    let held: Vec<(Opened, support::Tap)> = (0..2)
        .map(|_| {
            let tap = taps.tap();
            let (opened, _) = Opened::with_head(&owner, &tap.url);
            tap.send(&vec![7; MAX_RESPONSE_BYTES]);
            parks.recv_timeout(HANG).unwrap();
            (opened, tap)
        })
        .collect();
    assert_eq!(account(&owner), holding(MAX_UNTAKEN_BYTES));
    let (receiver, _events) = recorder();
    let refused = owner.open(fetch("http://127.0.0.1/"), receiver);
    assert_eq!(refused.unwrap_err().reason, Refusal::Busy);

    // A part moves its bytes from the pipe to its lease, and the window is not counted.
    let (opened, _tap) = &held[0];
    opened.ticket.read(BodyDemand::Next).unwrap();
    let (part, lease) = opened.leased();
    assert_eq!(part, more(&vec![7; STREAM_WINDOW_BYTES]));
    let account_now = account(&owner);
    assert_eq!(account_now.leased, STREAM_WINDOW_BYTES);
    assert_eq!(
        account_now.held,
        (MAX_UNTAKEN_BYTES - 2 * STREAM_WINDOW_BYTES).cast_signed()
    );
    let next = taps.tap();
    let (_next, _) = Opened::with_head(&owner, &next.url);
    drop(lease);
}

#[test]
fn a_queued_request_starts_when_a_held_body_gives_its_bytes_back() {
    let taps = Taps::default();
    let (parking, parks) = mpsc::channel();
    let client = Client::with_parts(Parts {
        open: taps.open(),
        most: Most {
            workers: 2,
            lent: 0,
        },
        reports: Reports {
            parks: Some(parking),
            ..Reports::default()
        },
        ..parts()
    });
    let owner = client.owner();
    let taps_held = [taps.tap(), taps.tap()];
    let held = [0, 1].map(|index: usize| Opened::with_head(&owner, &taps_held[index].url).0);
    // Queued while the gate is open; both threads are taken.
    let queued = taps.tap();
    let waiting = Opened::new(&owner, &queued.url);
    for tap in &taps_held {
        tap.send(&vec![7; MAX_RESPONSE_BYTES]);
        parks.recv_timeout(HANG).unwrap();
    }
    // One thread is free, but the other body and a lease fill the gate.
    held[0].ticket.read(BodyDemand::Rest).unwrap();
    let [first, _second] = taps_held;
    drop(first);
    let (whole, lease) = held[0].leased();
    assert_eq!(whole, last(&vec![7; MAX_RESPONSE_BYTES]));
    assert_eq!(counts(&client), (2, 1));
    waiting.assert_quiet();

    // Its thread goes on reading, so only the open gate tells the free one.
    held[1].ticket.read(BodyDemand::Next).unwrap();
    waiting.head();
    drop(lease);
}

#[test]
fn a_held_body_leaves_its_requests_limits_behind() {
    let taps = Taps::default();
    let (parking, parks) = mpsc::channel();
    let client = Client::with_parts(Parts {
        open: taps.open(),
        reports: Reports {
            parks: Some(parking),
            ..Reports::default()
        },
        ..parts()
    });
    let owner = client.owner();
    let tap = taps.tap();
    let (opened, _) = Opened::with_head(&owner, &tap.url);
    tap.wait_for_read();
    let switch = &opened.ticket.job.body().unwrap().switch;
    assert!(!switch.is_streaming());
    tap.send(&vec![7; MAX_RESPONSE_BYTES]);
    parks.recv_timeout(HANG).unwrap();
    // Not JS: the hold did it.
    assert!(switch.is_streaming());
    opened.ticket.read(BodyDemand::Rest).unwrap();
    tap.wait_for_read();
    tap.send(b"!");
    assert_eq!(opened.given(), Given::Failed(HttpError::TooLarge));
}

/// Its reader would fail for good at 16 MiB on the wire, which is sooner than 16 MiB inflated.
/// So the hold goes by the wire, where the pipe has to be told how far the reader is.
#[test]
fn gzip_that_does_not_compress_is_held_before_its_reader_fails() {
    let taps = Taps::default();
    let (parking, parks) = mpsc::channel();
    let client = Client::with_parts(Parts {
        open: taps.open(),
        reports: Reports {
            parks: Some(parking),
            ..Reports::default()
        },
        ..parts()
    });
    let owner = client.owner();
    let tap = taps.sent(Sent::Gzip);
    let (opened, _) = Opened::with_head(&owner, &tap.url);
    let mut encoder = GzEncoder::new(Vec::new(), Compression::none());
    encoder.write_all(&vec![7; MAX_RESPONSE_BYTES]).unwrap();
    // A size that does not divide the cap, as a network would.
    for piece in encoder.finish().unwrap().chunks(50_001) {
        tap.send(piece);
    }
    parks.recv_timeout(HANG).unwrap();
    assert!(account(&owner).held < MAX_RESPONSE_BYTES.cast_signed());
    assert_eq!(opened.next(), more(&vec![7; STREAM_WINDOW_BYTES]));
}

/// The answer comes from inside `read`, while the body's thread waits for the network.
#[test]
fn a_rest_that_is_too_large_frees_the_thread_that_still_reads() {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\nsome",
        MAX_RESPONSE_BYTES + 1
    );
    let large = Server::start(move |_| Reply::Stall(head.clone().into_bytes())).unwrap();
    let small = echo();
    let client = client_with(1);
    let owner = client.owner();
    let (opened, thread) = Opened::with_head(&owner, &large.url("/"));
    opened.ticket.read(BodyDemand::Rest).unwrap();
    assert_eq!(opened.given(), Given::Failed(HttpError::TooLarge));
    opened.assert_dropped();
    let (next, same_thread) = Opened::with_head(&owner, &small.url("/next"));
    assert_eq!(next.given(), last(b"/next"));
    assert_eq!(same_thread, thread);
}

/// Held, it would wait for an ask that never comes.
#[test]
fn a_submitted_body_is_kept_to_the_cap_and_never_held() {
    let taps = Taps::default();
    let client = client_of(&taps);
    let owner = client.owner();
    for over in [0, 1] {
        let tap = taps.tap();
        let (complete, receiver) = completion();
        let _ticket = owner.submit(fetch(&tap.url), complete).unwrap();
        tap.send(&vec![7; MAX_RESPONSE_BYTES + over]);
        drop(tap);
        let result = delivered(&receiver).result;
        if over == 0 {
            assert_eq!(result.unwrap().body.as_bytes().len(), MAX_RESPONSE_BYTES);
        } else {
            assert_eq!(result, Err(HttpError::TooLarge));
        }
    }
    assert_eq!(support::lent(&client), (0, 0));
}

/// The owner counts as closed before the close has cancelled its requests one by one.
#[test]
fn nothing_is_delivered_once_the_owner_counts_as_closed() {
    for head_is_out in [false, true] {
        let taps = Taps::default();
        let (arrived, arrivals) = mpsc::channel();
        let (answer, answering) = mpsc::channel::<()>();
        let answering = Mutex::new(answering);
        let open_tap = taps.open();
        let open = opening(move |agent, request, cancel, deadline, bound| {
            arrived.send(()).unwrap();
            answering.lock().unwrap().recv_timeout(HANG).unwrap();
            open_tap(agent, request, cancel, deadline, bound)
        });
        let client = client_running(1, open);
        let owner = client.owner();
        let tap = taps.tap();
        let opened = Opened::new(&owner, &tap.url);
        arrival(&arrivals);
        if head_is_out {
            answer.send(()).unwrap();
            opened.head();
        }
        // What `Owner::close` does first.
        let running = client.shared.lock().queue.close(owner.id);
        assert_eq!(running.len(), 1);
        if !head_is_out {
            answer.send(()).unwrap();
        }
        tap.send(b"some");
        drop(tap);
        opened.assert_dropped();
        assert_eq!(account(&owner), holding(0));
        assert_stops_settled(&client);
    }
}

/// A wire that panics when it is read.
struct Panics;

impl std::io::Read for Panics {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        panic!("a read that panics");
    }
}

#[test]
fn a_panic_while_a_body_is_read_ends_it_crashed_and_the_thread_goes_on() {
    let server = echo();
    let open = opening(|agent, request, cancel, deadline, bound| {
        let mut response = exchange::open(agent, request, cancel, deadline, bound)?;
        if request.url().as_str().ends_with("/panic") {
            let limits = crate::body::Limits::new(cancel, deadline, HANG);
            response.body = crate::BodyReader::new(Panics, false, None, limits);
        }
        Ok(response)
    });
    let client = client_running(1, open);
    let owner = client.owner();
    let (opened, thread) = Opened::with_head(&owner, &server.url("/panic"));
    assert_eq!(opened.given(), Given::Failed(HttpError::Crashed));
    opened.assert_dropped();
    let (next, same_thread) = Opened::with_head(&owner, &server.url("/next"));
    assert_eq!(next.given(), last(b"/next"));
    assert_eq!(same_thread, thread);
    assert_stops_settled(&client);
}

/// Panics at every call.
struct PanickingReceiver;

impl super::super::Receive for PanickingReceiver {
    fn head(&self, _: dekto_core::http::HttpHead) {
        panic!("a head that panics");
    }

    fn part(&self, _: dekto_core::http::BodyPart, _: Lease) {
        panic!("a part that panics");
    }

    fn fail(&self, _: HttpError) {
        panic!("a failure that panics");
    }
}

#[test]
fn a_panicking_receiver_ends_no_thread_and_keeps_no_byte() {
    let server = echo();
    let client = client_with(1);
    let owner = client.owner();
    let _ticket = owner
        .open(fetch(&server.url("/a")), PanickingReceiver)
        .unwrap();
    let (next, thread) = Opened::with_head(&owner, &server.url("/b"));
    assert_eq!(next.given(), last(b"/b"));
    assert_eq!(thread, "dekto-net-1");
    assert_eq!(account(&owner), holding(0));
    assert_stops_settled(&client);
}
