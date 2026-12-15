//! The clock: what no read ends by itself, when the clock sleeps, and what it leaves alone.

use dekto_core::http::{BodyDemand, BodyPart, HttpHead, STREAM_WINDOW_BYTES};

use super::super::Receive;
use super::super::clock::{Sleep, Slept};
use super::support::{
    Given, Opened, Recorder, Taps, account, assert_stops_settled, clock_idles, holding, last, more,
    recorder,
};
use super::*;
use crate::testing::tls::{Reply as TlsReply, TEST_ROOT, TlsServer};
use crate::testing::{Cue, Script};

/// How a body is read in a test of a server that never ends one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Undecided,
    Rest,
    Stream,
}

/// Releases `cue`'s pieces one after another, slowly enough that the body outlasts
/// [`HANG`], until the client or the server is gone. The pace is the server's, and nothing
/// waits for it.
fn keep_sending(cue: Cue) {
    std::thread::spawn(move || {
        while cue.send_next() {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

/// Reads the body at `url`, which sends without end and yields nothing after `b"first"`, and
/// asserts that the clock ends it and that its thread can be used again. Every other limit is
/// far beyond [`HANG`].
fn assert_clock_ends(url: &str, cue: Cue, read: Read) {
    let config = Config::default().with_idle_timeout(HANG * 100);
    let config = match read {
        Read::Stream => config.with_stream_idle_timeout(Duration::from_secs(1)),
        // Long enough for the head to arrive.
        Read::Undecided | Read::Rest => config.with_deadline(Duration::from_secs(2)),
    };
    let client = Client::with_parts(Parts {
        config,
        most: Most {
            workers: 1,
            lent: 0,
        },
        agent: |config| Agent::with_test_root(config, TEST_ROOT),
        ..parts()
    });
    let owner = client.owner();
    let (opened, thread) = Opened::with_head(&owner, url);
    keep_sending(cue);
    match read {
        Read::Undecided => {}
        Read::Rest => opened.ticket.read(BodyDemand::Rest).unwrap(),
        Read::Stream => {
            assert_eq!(opened.next(), more(b"first"));
            opened.ticket.read(BodyDemand::Next).unwrap();
        }
    }
    assert_eq!(
        opened.given(),
        Given::Failed(HttpError::Timeout),
        "{read:?}"
    );
    opened.assert_dropped();
    let server = echo();
    let (next, same_thread) = Opened::with_head(&owner, &server.url("/next"));
    assert_eq!(next.given(), last(b"/next"));
    assert_eq!(same_thread, thread);
    assert_stops_settled(&client);
}

const CHUNKED_FIRST: &[u8] = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n";

#[test]
fn chunk_trailers_without_end_time_out_however_the_body_is_read() {
    each_read(|read| {
        let mut pieces = vec![b"0\r\n".to_vec()];
        pieces.resize(10_000, b"a: b\r\n".to_vec());
        let script = Script::new(CHUNKED_FIRST, pieces);
        let server = Server::start({
            let script = script.clone();
            move |_| Reply::Script(script.clone())
        })
        .unwrap();
        assert_clock_ends(&server.url("/"), script.cue(), read);
    });
}

#[test]
fn a_tls_record_sent_a_byte_at_a_time_times_out_however_the_body_is_read() {
    each_read(|read| {
        let record = [&b"4000\r\n"[..], &[7; 0x3000]].concat();
        let script = Script::new(CHUNKED_FIRST, vec![record]).byte_by_byte();
        let server = TlsServer::start({
            let script = script.clone();
            move |_| TlsReply::Script(script.clone())
        })
        .unwrap();
        assert_clock_ends(&server.url("/"), script.cue(), read);
    });
}

/// Runs `check` for each way to read a body, at the same time: each waits for a limit.
fn each_read(check: impl Fn(Read) + Sync) {
    std::thread::scope(|scope| {
        for read in [Read::Undecided, Read::Rest, Read::Stream] {
            let check = &check;
            scope.spawn(move || check(read));
        }
    });
}

/// A client that runs the bodies of `taps`, and what its clock reports.
fn clocked(taps: &Taps, config: Config) -> (Client, Receiver<Slept>) {
    let (sleeping, sleeps) = mpsc::channel();
    let client = Client::with_parts(Parts {
        config,
        open: taps.open(),
        reports: Reports {
            sleeps: Some(sleeping),
            ..Reports::default()
        },
        ..parts()
    });
    (client, sleeps)
}

#[test]
fn the_clock_starts_with_the_first_body_and_is_not_woken_while_none_is_read() {
    let taps = Taps::default();
    let (client, sleeps) = clocked(&taps, Config::default());
    let owner = client.owner();
    let being_read = || client.shared.lock().queue.being_read().count();
    assert!(!client.shared.lock().clock.has_started());
    // A request that ends before its head has no body.
    let refusing = client_running(1, opening(|_, _, _, _| Err(HttpError::Connect)));
    let refused = refusing.owner();
    let failed = Opened::new(&refused, "http://127.0.0.1/");
    assert_eq!(failed.given(), Given::Failed(HttpError::Connect));
    assert!(!refusing.shared.lock().clock.has_started());

    let tap = taps.tap();
    let (opened, _) = Opened::with_head(&owner, &tap.url);
    tap.wait_for_read();
    assert_eq!(being_read(), 1);
    assert!(client.shared.lock().clock.has_started());
    drop(tap);
    assert_eq!(opened.given(), last(b""));
    // Whatever it was doing, the end of the body makes it sleep without a time.
    clock_idles(&client, &sleeps);
    assert_eq!(client.shared.lock().clock.sleep(), Sleep::Idle);
    assert_eq!(being_read(), 0);

    // Nothing but a body wakes it.
    let changes = client.shared.lock().clock.changes();
    client.owner().close();
    drop(owner);
    assert_eq!(client.shared.lock().clock.changes(), changes);
    assert_stops_settled(&client);
}

/// The last body can end after the clock saw it and before the clock sleeps, which would then
/// be until a body is due that is gone.
#[test]
fn a_clock_that_is_looking_is_told_when_the_last_body_ends() {
    let client = client_with(1);
    let mut state = client.shared.lock();
    assert_eq!(state.clock.sleep(), Sleep::No);
    let changes = state.clock.changes();
    client.shared.unwatch(&mut state);
    assert_eq!(state.clock.changes(), changes + 1);
}

#[test]
fn a_body_due_later_does_not_wake_the_clock() {
    let taps = Taps::default();
    let (client, sleeps) = clocked(&taps, Config::default());
    let owner = client.owner();
    let first = taps.tap();
    let (_opened, _) = Opened::with_head(&owner, &first.url);
    until_a_body_is_due(&sleeps);
    let changes = client.shared.lock().clock.changes();
    let second = taps.tap();
    let (opened, _) = Opened::with_head(&owner, &second.url);
    second.wait_for_read();
    drop(second);
    assert_eq!(opened.given(), last(b""));
    assert_eq!(client.shared.lock().clock.changes(), changes);
}

/// Waits until the clock sleeps for a body.
fn until_a_body_is_due(sleeps: &Receiver<Slept>) {
    while !matches!(sleeps.recv_timeout(HANG).unwrap().sleep, Sleep::Until(_)) {}
}

/// Records, and keeps the thread that brings the head until the test lets go of it.
struct SlowHead {
    recorder: Recorder,
    go: Mutex<Receiver<()>>,
}

impl Receive for SlowHead {
    fn head(&self, head: HttpHead) {
        self.recorder.head(head);
        self.go.lock().unwrap().recv_timeout(HANG).unwrap();
    }

    fn part(&self, part: BodyPart, lease: Lease) {
        self.recorder.part(part, lease);
    }

    fn fail(&self, error: HttpError) {
        self.recorder.fail(error);
    }
}

/// JS can ask as soon as it has the head, before the body counts as being read. The clock is
/// asleep for an older body by then, which is due long after this one.
#[test]
fn a_body_made_a_stream_while_its_head_goes_out_wakes_the_clock() {
    let taps = Taps::default();
    let config = Config::default().with_stream_idle_timeout(Duration::from_millis(300));
    let (client, sleeps) = clocked(&taps, config);
    let owner = client.owner();
    let older = taps.tap();
    let (_older, _) = Opened::with_head(&owner, &older.url);
    until_a_body_is_due(&sleeps);

    let tap = taps.tap();
    let (recorder, events) = recorder();
    let (go, going) = mpsc::channel();
    let slow = SlowHead {
        recorder,
        go: Mutex::new(going),
    };
    let ticket = owner.open(fetch(&tap.url), slow).unwrap();
    let opened = Opened::from_parts(ticket, events);
    opened.head();
    opened.ticket.read(BodyDemand::Next).unwrap();
    // It looked because of the ask, and found the older body only.
    until_a_body_is_due(&sleeps);
    go.send(()).unwrap();
    assert_eq!(opened.given(), Given::Failed(HttpError::Timeout));
}

/// The app takes its first part and stops. The last bytes and the end came meanwhile.
fn ended_unread(client: &Client, taps: &Taps, owner: &super::super::Owner) -> Opened {
    let tap = taps.tap();
    let (opened, _) = Opened::with_head(owner, &tap.url);
    tap.wait_for_read();
    // Read ahead of any ask, so that more than a window waits.
    tap.send(&vec![7; 3 * STREAM_WINDOW_BYTES]);
    tap.wait_for_read();
    assert_eq!(opened.next(), more(&vec![7; STREAM_WINDOW_BYTES]));
    assert_eq!(client.shared.lock().queue.being_read().count(), 1);
    drop(tap);
    opened
}

#[test]
fn a_stream_that_has_ended_waits_for_its_reader_without_a_limit() {
    let taps = Taps::default();
    let (client, sleeps) = clocked(&taps, Config::default());
    let owner = client.owner();
    let opened = ended_unread(&client, &taps, &owner);
    // The clock has nothing to look at: no time that passes can end this body.
    clock_idles(&client, &sleeps);
    assert_eq!(account(&owner), holding(STREAM_WINDOW_BYTES));
    assert_eq!(opened.next(), more(&vec![7; STREAM_WINDOW_BYTES]));
    assert_eq!(account(&owner), holding(0));
    assert_eq!(opened.next(), last(&vec![7; STREAM_WINDOW_BYTES]));
    opened.assert_dropped();
    assert_stops_settled(&client);
}

#[test]
fn closing_the_owner_gives_an_unread_streams_bytes_back() {
    let taps = Taps::default();
    let (client, sleeps) = clocked(&taps, Config::default());
    let owner = client.owner();
    let opened = ended_unread(&client, &taps, &owner);
    clock_idles(&client, &sleeps);
    assert_eq!(account(&owner), holding(STREAM_WINDOW_BYTES));
    owner.close();
    assert_eq!(account(&owner), holding(0));
    opened.assert_dropped();
    // The pipe let go of them too, not only the books.
    let pipe = &opened.ticket.job.body().unwrap().pipe;
    assert!(pipe.cancel().is_nothing());
    // The thread that read the body may still be on its way out, and its entry goes with it.
    assert_stops_settled(&client);
}
