//! Bodies that get a thread of their own, and what that leaves for other requests. The bodies
//! come from the test, so each is exactly where the test put it.

use dekto_core::http::{BodyDemand, STREAM_WINDOW_BYTES};

use super::super::Owner;
use super::support::{Given, Opened, Sent, Tap, Taps, assert_stops_settled, last, lent, more};
use super::*;

fn client_of(taps: &Taps, most: Most) -> Client {
    Client::with_parts(Parts {
        open: taps.open(),
        most,
        ..parts()
    })
}

/// A stream of `taps` whose first part was read and whose thread waits for more, and that
/// thread's name.
fn stream(owner: &Owner, taps: &Taps) -> (Opened, Tap, String) {
    let tap = taps.tap();
    let (opened, thread) = Opened::with_head(owner, &tap.url);
    tap.wait_for_read();
    opened.ticket.read(BodyDemand::Next).unwrap();
    tap.send(b"first");
    assert_eq!(opened.given(), more(b"first"));
    tap.wait_for_read();
    (opened, tap, thread)
}

/// Asks for more of a stream of `tap`, and then ends it. The answer so comes from the body's
/// thread, which is done with it by then: asked afterwards, it could come from the ask while
/// that thread still counts as the body's.
fn last_asked(stream: &Opened, tap: Tap) -> Given {
    stream.ticket.read(BodyDemand::Next).unwrap();
    drop(tap);
    stream.given()
}

/// A request whose thread waits for its body, which nobody asked for.
fn running(owner: &Owner, taps: &Taps) -> (Opened, Tap, String) {
    let tap = taps.tap();
    let (opened, thread) = Opened::with_head(owner, &tap.url);
    tap.wait_for_read();
    (opened, tap, thread)
}

#[test]
fn six_held_bodies_leave_six_requests_running() {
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
    let held: Vec<(Opened, Tap)> = (0..MAX_WORKERS)
        .map(|_| {
            let tap = taps.sent(Sent::Announced(MAX_RESPONSE_BYTES + 1));
            let (opened, _) = Opened::with_head(&owner, &tap.url);
            tap.send(&vec![7; STREAM_WINDOW_BYTES]);
            (opened, tap)
        })
        .collect();
    for _ in &held {
        parks.recv_timeout(HANG).unwrap();
    }
    assert_eq!(lent(&client), (MAX_WORKERS, 0));
    let mut threads: Vec<String> = Vec::new();
    let others: Vec<_> = (0..MAX_WORKERS)
        .map(|_| {
            let (opened, tap, thread) = running(&owner, &taps);
            threads.push(thread);
            (opened, tap)
        })
        .collect();
    threads.sort_unstable();
    threads.dedup();
    assert_eq!(threads.len(), MAX_WORKERS);
    let seventh = taps.tap();
    let _queued = Opened::new(&owner, &seventh.url);
    assert_eq!(counts(&client), (MAX_WORKERS, 1));
    drop(others);
}

#[test]
fn the_thirty_third_stream_keeps_its_workers_place_until_another_ends() {
    let taps = Taps::default();
    let client = client_of(&taps, parts().most);
    let owner = client.owner();
    let mut streams: Vec<_> = (0..=MAX_STREAMS).map(|_| stream(&owner, &taps)).collect();
    assert_eq!(lent(&client), (MAX_STREAMS, 1));
    // It still streams.
    let (last_one, tap, _) = &streams[MAX_STREAMS];
    last_one.ticket.read(BodyDemand::Next).unwrap();
    tap.send(b"more");
    assert_eq!(last_one.given(), more(b"more"));

    let _others: Vec<_> = (1..MAX_WORKERS).map(|_| running(&owner, &taps)).collect();
    let waiting = taps.tap();
    let queued = Opened::new(&owner, &waiting.url);
    assert_eq!(counts(&client), (MAX_WORKERS, 1));

    // The thread of the stream that ends takes the place, and with it the queued request.
    let (ending, tap, thread) = streams.remove(0);
    drop(tap);
    assert_eq!(ending.next(), last(b""));
    assert_eq!(queued.head().1, thread);
    assert_eq!(lent(&client), (MAX_STREAMS, 0));
    assert_eq!(counts(&client), (MAX_WORKERS, 0));
}

/// Two streams and a place for one: ending the one that kept a worker's place gives that place
/// back, and lends nobody anything.
#[test]
fn a_stream_that_kept_its_workers_place_gives_it_back() {
    let taps = Taps::default();
    let most = Most {
        workers: 1,
        lent: 1,
    };
    let client = client_of(&taps, most);
    let owner = client.owner();
    let (_first, _first_tap, _) = stream(&owner, &taps);
    let (second, second_tap, thread) = stream(&owner, &taps);
    assert_eq!(lent(&client), (1, 1));
    assert_eq!(last_asked(&second, second_tap), last(b""));
    assert_eq!(lent(&client), (1, 0));
    let (_third, _third_tap, same_thread) = running(&owner, &taps);
    assert_eq!(same_thread, thread);
    assert_eq!(counts(&client), (1, 0));
}

#[test]
fn a_lent_thread_is_a_worker_again_when_there_is_a_place() {
    let taps = Taps::default();
    let client = client_of(
        &taps,
        Most {
            workers: 1,
            lent: 1,
        },
    );
    let owner = client.owner();
    let (opened, tap, thread) = stream(&owner, &taps);
    assert_eq!((counts(&client), lent(&client)), ((0, 0), (1, 0)));
    assert_eq!(last_asked(&opened, tap), last(b""));
    assert_eq!((counts(&client), lent(&client)), ((1, 0), (0, 0)));
    let (_next, _tap, same_thread) = running(&owner, &taps);
    assert_eq!(same_thread, thread);
}

#[test]
fn a_lent_thread_ends_when_its_place_was_taken_and_names_never_repeat() {
    let taps = Taps::default();
    let client = client_of(
        &taps,
        Most {
            workers: 1,
            lent: 1,
        },
    );
    let owner = client.owner();
    let queue_next = || {
        let tap = taps.tap();
        (Opened::new(&owner, &tap.url), tap)
    };
    let mut waiting = queue_next();
    waiting.1.wait_for_read();
    for round in 1..=3 {
        // The only worker reads `waiting` and the next one is queued, so the first ask, on
        // this thread, has to start the replacement.
        let (streamed, tap) = waiting;
        assert_eq!(streamed.head().1, format!("dekto-net-{round}"));
        waiting = queue_next();
        assert_eq!(counts(&client), (1, 1));
        streamed.ticket.read(BodyDemand::Next).unwrap();
        waiting.1.wait_for_read();
        assert_eq!((counts(&client), lent(&client)), ((1, 0), (1, 0)));

        // Its thread leaves for good: one worker and no body of its own.
        drop(tap);
        assert_eq!(streamed.given(), last(b""));
        assert_eq!((counts(&client), lent(&client)), ((1, 0), (0, 0)));
    }
    drop(waiting);
    assert_stops_settled(&client);
}
