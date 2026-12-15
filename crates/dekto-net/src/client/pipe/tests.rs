//! The pipe's rules one by one, without a socket. Nothing sleeps: the time is passed in, and
//! a test that needs a waiting worker first gets the worker's word that it is about to wait,
//! sent under the pipe's lock. [`HANG`] only turns a hang into a failure.

use std::io::{Cursor, Read, Write as _};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;
use crate::Cancel;
use crate::body::{BodyReader, Limits as ReaderLimits};

/// Long enough that only a hang reaches it.
const HANG: Duration = Duration::from_secs(30);

/// Sizes small enough to write out.
const SMALL: Sizes = Sizes {
    whole: 20,
    window: 4,
    gzip_read: 5,
};

const DEADLINE: Duration = Duration::from_secs(300);
const STREAM_IDLE: Duration = Duration::from_secs(50);

const TOO_LARGE: Answer = Err(HttpError::TooLarge);
const TIMEOUT: Answer = Err(HttpError::Timeout);
const PROTOCOL: Answer = Err(HttpError::Protocol);

/// One body, its worker played by the test, on a clock the test sets.
struct Rig {
    writer: Writer,
    pipe: Arc<Pipe>,
    start: Instant,
    now: Instant,
    /// Wire bytes so far, when they are not the body's own.
    wire: usize,
}

impl Rig {
    /// A body in the sizes of production.
    fn real(announced: Option<u64>, coding: Coding) -> Self {
        let start = Instant::now();
        Self::new(Writer::new(opening(announced, coding, start), start), start)
    }

    /// A body in [`SMALL`] sizes.
    fn of(announced: Option<u64>, coding: Coding) -> Self {
        let start = Instant::now();
        let opening = opening(announced, coding, start);
        Self::new(Writer::with_sizes(opening, SMALL, start), start)
    }

    fn new(writer: Writer, start: Instant) -> Self {
        Self {
            pipe: Arc::clone(writer.pipe()),
            writer,
            start,
            now: start,
            wire: 0,
        }
    }

    /// A plain body of unknown length, in small sizes.
    fn small() -> Self {
        Self::of(None, Coding::Identity)
    }

    /// One that became a stream when nothing had arrived, with that first ask waiting.
    fn asked() -> Self {
        let rig = Self::small();
        assert_eq!(rig.read(BodyDemand::Next), Ok(step(None, Gate::Same, true)));
        rig
    }

    /// A stream whose `bytes` wait for an ask.
    fn idle(bytes: &[u8]) -> Self {
        let mut rig = Self::asked();
        assert_eq!(
            rig.write(b"."),
            step(Some(Ok(part(b"."))), Gate::Same, false)
        );
        if !bytes.is_empty() {
            assert_eq!(rig.write(bytes), step(None, Gate::Same, false));
        }
        rig
    }

    /// An undecided body held at its cap.
    fn held() -> Self {
        let mut rig = Self::small();
        assert_eq!(rig.write(&[7; 20]), step(None, Gate::Charge(20), true));
        rig
    }

    /// The time `seconds` after the head arrived.
    fn at(&mut self, seconds: u64) -> &mut Self {
        self.now = self.start + Duration::from_secs(seconds);
        self
    }

    /// The worker reads and writes `bytes`, in one go.
    fn write(&mut self, bytes: &[u8]) -> Step {
        self.wire += bytes.len();
        assert_ne!(self.room(), Room::Full, "the worker would wait");
        let room = self.writer.room().unwrap().get();
        assert!(bytes.len() <= room, "{} over {room}", bytes.len());
        self.writer.write(bytes, self.wire, self.now)
    }

    fn read(&self, demand: BodyDemand) -> Result<Step, AskError> {
        self.pipe.read(demand, self.now)
    }

    fn next(&self) -> Step {
        self.read(BodyDemand::Next).unwrap()
    }

    fn expire(&self) -> Option<Step> {
        self.pipe.expire(self.now)
    }

    /// What the worker would find now, without waiting for it.
    fn room(&self) -> Room {
        self.pipe.lock().room()
    }

    /// How many seconds after the head the body is due.
    fn due(&self) -> Option<u64> {
        let due = self.now + self.pipe.due_in(self.now)?;
        Some((due - self.start).as_secs())
    }
}

fn opening(announced: Option<u64>, coding: Coding, start: Instant) -> Opening {
    Opening {
        announced,
        coding,
        deadline: Deadline::new(start, DEADLINE),
        stream_idle: STREAM_IDLE,
    }
}

fn free(bytes: usize) -> Room {
    Room::Free(NonZeroUsize::new(bytes).unwrap())
}

fn step(answer: Option<Answer>, gate: Gate, lends: bool) -> Step {
    Step {
        answer,
        gate,
        lends,
    }
}

/// A step that only answers.
fn says(answer: Option<Answer>) -> Step {
    step(answer, Gate::Same, false)
}

/// A step in which nothing happened.
fn nothing() -> Step {
    says(None)
}

fn part(bytes: &[u8]) -> BodyPart {
    BodyPart {
        bytes: bytes.to_vec(),
        end: false,
    }
}

fn last(bytes: &[u8]) -> BodyPart {
    BodyPart {
        bytes: bytes.to_vec(),
        end: true,
    }
}

#[test]
fn a_body_nobody_asked_for_is_answered_once_whole_at_its_end() {
    let mut rig = Rig::small();
    assert_eq!(rig.write(b"one "), nothing());
    assert_eq!(rig.write(b"two"), nothing());
    let pipe = Arc::clone(&rig.pipe);
    assert_eq!(rig.writer.finish(Ok(())), says(Some(Ok(last(b"one two")))));
    // Both asks can cross that answer on its way, and get no second one.
    assert_eq!(pipe.read(BodyDemand::Rest, rig.now), Ok(nothing()));
    assert_eq!(pipe.read(BodyDemand::Next, rig.now), Ok(nothing()));
}

#[test]
fn a_body_nobody_asked_for_reports_its_failure_unasked_and_drops_its_bytes() {
    let mut rig = Rig::small();
    assert_eq!(rig.write(b"half"), nothing());
    let finished = rig.writer.finish(Err(HttpError::Protocol));
    assert_eq!(finished, says(Some(PROTOCOL)));

    let mut held = Rig::held();
    let expired = held.at(50).expire();
    assert_eq!(expired, Some(step(Some(TIMEOUT), Gate::Release(20), false)));
}

#[test]
fn an_ask_for_the_rest_is_answered_at_the_end() {
    let mut rig = Rig::small();
    assert_eq!(rig.write(b"one "), nothing());
    assert_eq!(rig.read(BodyDemand::Rest), Ok(nothing()));
    assert_eq!(rig.write(b"two"), nothing());
    assert_eq!(rig.writer.finish(Ok(())), says(Some(Ok(last(b"one two")))));
}

#[test]
fn a_stream_answers_each_ask_as_soon_as_there_is_a_byte() {
    let mut rig = Rig::asked();
    assert_eq!(rig.write(b"a"), says(Some(Ok(part(b"a")))));
    assert_eq!(rig.write(b"b"), nothing(), "nobody asked");
    assert_eq!(rig.write(b"c"), nothing());
    assert_eq!(rig.next(), says(Some(Ok(part(b"bc")))));
    assert_eq!(rig.next(), nothing(), "nothing is there yet");
    let pipe = Arc::clone(&rig.pipe);
    assert_eq!(rig.writer.finish(Ok(())), says(Some(Ok(last(b"")))));
    assert_eq!(pipe.read(BodyDemand::Next, rig.now), Ok(nothing()));
}

#[test]
fn a_streams_ending_waits_for_the_ask_after_its_bytes() {
    // The bytes are the last ones, so one answer carries both.
    let rig = Rig::idle(b"tail");
    let pipe = Arc::clone(&rig.pipe);
    assert_eq!(rig.writer.finish(Ok(())), nothing());
    assert_eq!(
        pipe.read(BodyDemand::Next, rig.now),
        Ok(says(Some(Ok(last(b"tail")))))
    );

    // A failure comes on its own, after what arrived before it.
    let rig = Rig::idle(b"tail");
    let pipe = Arc::clone(&rig.pipe);
    assert_eq!(rig.writer.finish(Err(HttpError::Protocol)), nothing());
    let next = || pipe.read(BodyDemand::Next, rig.now).unwrap();
    assert_eq!(next(), says(Some(Ok(part(b"tail")))));
    assert_eq!(next(), says(Some(PROTOCOL)));
    assert_eq!(next(), nothing());
}

#[test]
fn an_empty_write_answers_nothing() {
    // An empty part would tell JS that the body ended.
    let mut rig = Rig::asked();
    assert_eq!(rig.write(b""), nothing());
    assert_eq!(rig.write(b"x"), says(Some(Ok(part(b"x")))));
}

#[test]
fn an_undecided_body_is_held_at_the_real_limits() {
    let gzip_hold = MAX_RESPONSE_BYTES - 2 * CHUNK_BYTES;
    let cap = u64::try_from(MAX_RESPONSE_BYTES).unwrap();
    // The announced length, the coding, the last counts that leave room and the first that
    // do not: bytes of the body, then bytes on the wire.
    for (announced, coding, (bytes, wire), (held_bytes, held_wire)) in [
        (
            None,
            Coding::Identity,
            (MAX_RESPONSE_BYTES - 1, MAX_RESPONSE_BYTES - 1),
            (MAX_RESPONSE_BYTES, MAX_RESPONSE_BYTES),
        ),
        (
            Some(cap),
            Coding::Identity,
            (MAX_RESPONSE_BYTES - 1, MAX_RESPONSE_BYTES - 1),
            (MAX_RESPONSE_BYTES, MAX_RESPONSE_BYTES),
        ),
        (
            Some(cap + 1),
            Coding::Identity,
            (STREAM_WINDOW_BYTES - 1, STREAM_WINDOW_BYTES - 1),
            (STREAM_WINDOW_BYTES, STREAM_WINDOW_BYTES),
        ),
        (
            Some(u64::MAX),
            Coding::Gzip,
            (STREAM_WINDOW_BYTES - 1, 100),
            (STREAM_WINDOW_BYTES, 101),
        ),
        (
            None,
            Coding::Gzip,
            (MAX_RESPONSE_BYTES - 1, 100),
            (MAX_RESPONSE_BYTES, 101),
        ),
        (None, Coding::Gzip, (1000, gzip_hold - 1), (1001, gzip_hold)),
    ] {
        let mut rig = Rig::real(announced, coding);
        rig.writer.room().unwrap();
        assert_eq!(rig.writer.write(&vec![1; bytes], wire, rig.now), nothing());
        assert!(matches!(rig.room(), Room::Free(_)), "{announced:?}");
        rig.writer.room().unwrap();
        assert_eq!(
            rig.writer.write(&[1], held_wire, rig.now),
            step(None, Gate::Charge(held_bytes), true)
        );
        assert_eq!(rig.room(), Room::Full, "{announced:?}");
    }
}

#[test]
fn the_rest_of_a_held_body_ends_at_the_cap_and_fails_one_byte_past_it() {
    let rig = Rig::held();
    assert_eq!(rig.read(BodyDemand::Rest), Ok(nothing()));
    assert_eq!(rig.room(), free(1), "to see whether it ends here");
    assert_eq!(
        rig.writer.finish(Ok(())),
        step(Some(Ok(last(&[7; 20]))), Gate::Release(20), false)
    );

    let mut rig = Rig::held();
    assert_eq!(rig.read(BodyDemand::Rest), Ok(nothing()));
    assert_eq!(
        rig.write(b"x"),
        step(Some(TOO_LARGE), Gate::Release(20), false)
    );
    assert_eq!(rig.writer.room(), None);
    assert_eq!(rig.next(), nothing());
}

#[test]
fn the_rest_of_a_body_fails_past_the_cap_on_the_wire() {
    let mut rig = Rig::of(None, Coding::Gzip);
    assert_eq!(rig.read(BodyDemand::Rest), Ok(nothing()));
    rig.wire = 18;
    assert_eq!(rig.write(b"ab"), nothing(), "20 on the wire is the cap");
    assert_eq!(rig.write(b"c"), says(Some(TOO_LARGE)));
}

#[test]
fn the_rest_of_a_body_known_to_be_too_large_fails_at_once() {
    // Announced over the cap, before and after a byte arrived.
    let rig = Rig::of(Some(21), Coding::Identity);
    assert_eq!(rig.read(BodyDemand::Rest), Ok(says(Some(TOO_LARGE))));
    assert_eq!(rig.room(), Room::Over);
    let mut rig = Rig::of(Some(21), Coding::Identity);
    assert_eq!(rig.write(b"four"), step(None, Gate::Charge(4), true));
    assert_eq!(
        rig.read(BodyDemand::Rest),
        Ok(step(Some(TOO_LARGE), Gate::Release(4), false))
    );

    // Over the cap on the wire already.
    let mut rig = Rig::of(None, Coding::Gzip);
    rig.wire = 20;
    assert_eq!(rig.write(b"x"), step(None, Gate::Charge(1), true));
    assert_eq!(
        rig.read(BodyDemand::Rest),
        Ok(step(Some(TOO_LARGE), Gate::Release(1), false))
    );
}

#[test]
fn a_held_body_becomes_a_stream_that_reads_on_once_under_its_window() {
    let mut rig = Rig::small();
    let body: Vec<u8> = (0..20).collect();
    assert_eq!(rig.write(&body), step(None, Gate::Charge(20), true));
    // What is over the window stays charged until JS takes it.
    assert_eq!(
        rig.next(),
        step(Some(Ok(part(&body[..4]))), Gate::Release(8), false)
    );
    for (from, gate) in [
        (4, Gate::Release(4)),
        (8, Gate::Release(4)),
        (12, Gate::Release(4)),
    ] {
        assert_eq!(rig.room(), Room::Full, "{from}");
        let taken = Some(Ok(part(&body[from..from + 4])));
        assert_eq!(rig.next(), step(taken, gate, false), "{from}");
    }
    assert_eq!(rig.room(), Room::Full, "a full window waits");
    assert_eq!(rig.next(), says(Some(Ok(part(&body[16..])))));
    assert_eq!(rig.room(), free(4));
    assert_eq!(rig.write(b"more"), nothing());
    assert_eq!(rig.room(), Room::Full);
}

#[test]
fn a_write_allowed_before_the_switch_is_kept_and_charged() {
    let mut rig = Rig::small();
    assert_eq!(rig.write(b"abcdef"), nothing());
    let room = rig.writer.room().unwrap().get();
    assert_eq!(room, 14);
    // JS asks while the worker is in its read.
    assert_eq!(rig.next(), step(Some(Ok(part(b"abcd"))), Gate::Same, true));
    assert_eq!(
        rig.writer.write(b"ghijklmnop", 16, rig.now),
        step(None, Gate::Charge(8), false)
    );
    assert_eq!(
        rig.next(),
        step(Some(Ok(part(b"efgh"))), Gate::Release(4), false)
    );

    // The same with the ask still waiting: a part is never longer than the window.
    let mut rig = Rig::small();
    rig.writer.room().unwrap();
    assert_eq!(rig.next(), step(None, Gate::Same, true));
    assert_eq!(
        rig.writer.write(b"abcdefghij", 10, rig.now),
        step(Some(Ok(part(b"abcd"))), Gate::Charge(2), false)
    );
}

#[test]
fn refused_asks_change_nothing() {
    use BodyDemand::{Next, Rest};
    let rest = {
        let rig = Rig::small();
        assert_eq!(rig.read(Rest), Ok(nothing()));
        rig
    };
    for demand in [Next, Rest] {
        assert_eq!(rest.read(demand), Err(AskError::Waiting));
    }
    assert_eq!(rest.writer.finish(Ok(())), says(Some(Ok(last(b"")))));

    let asked = Rig::asked();
    for demand in [Next, Rest] {
        assert_eq!(asked.read(demand), Err(AskError::Waiting));
    }
    assert_eq!(asked.writer.finish(Ok(())), says(Some(Ok(last(b"")))));

    // A stream never becomes a body to read whole, going on or ended.
    let idle = Rig::idle(b"tail");
    assert_eq!(idle.read(Rest), Err(AskError::Streaming));
    assert_eq!(idle.next(), says(Some(Ok(part(b"tail")))));
    let pipe = Arc::clone(&idle.pipe);
    assert_eq!(idle.writer.finish(Ok(())), nothing());
    assert_eq!(pipe.read(Rest, idle.now), Err(AskError::Streaming));
    assert_eq!(pipe.read(Next, idle.now), Ok(says(Some(Ok(last(b""))))));
}

/// The four ways a body ends, as calls on its pipe.
#[derive(Debug, Clone, Copy)]
enum Ending {
    End,
    Failure,
    Cancel,
    Timeout,
}

const ENDINGS: [Ending; 4] = [
    Ending::End,
    Ending::Failure,
    Ending::Cancel,
    Ending::Timeout,
];

/// What every ending does to a body in one state, then what the next ask gets.
#[test]
fn each_ending_answers_the_ask_that_waits_and_drops_what_nobody_can_get() {
    /// How a body gets into the state, then (ending, its step, what an ask gets after it).
    type Case = (
        &'static str,
        fn() -> Rig,
        [(Ending, Step, Option<Answer>); 4],
    );
    let held = |answer| step(answer, Gate::Release(20), false);
    let cases: [Case; 5] = [
        (
            "undecided",
            Rig::small,
            [
                (Ending::End, says(Some(Ok(last(b"")))), None),
                (Ending::Failure, says(Some(PROTOCOL)), None),
                (Ending::Cancel, nothing(), None),
                (Ending::Timeout, says(Some(TIMEOUT)), None),
            ],
        ),
        (
            "rest, held before",
            || {
                let rig = Rig::held();
                assert_eq!(rig.read(BodyDemand::Rest), Ok(nothing()));
                rig
            },
            [
                (Ending::End, held(Some(Ok(last(&[7; 20])))), None),
                (Ending::Failure, held(Some(PROTOCOL)), None),
                (Ending::Cancel, held(None), None),
                (Ending::Timeout, held(Some(TIMEOUT)), None),
            ],
        ),
        (
            "stream, asked",
            Rig::asked,
            [
                (Ending::End, says(Some(Ok(last(b"")))), None),
                (Ending::Failure, says(Some(PROTOCOL)), None),
                (Ending::Cancel, nothing(), None),
                (Ending::Timeout, says(Some(TIMEOUT)), None),
            ],
        ),
        (
            "stream, bytes waiting",
            || Rig::idle(b"tail"),
            [
                (Ending::End, nothing(), Some(Ok(last(b"tail")))),
                (Ending::Failure, nothing(), Some(Ok(part(b"tail")))),
                (Ending::Cancel, nothing(), None),
                (Ending::Timeout, nothing(), Some(TIMEOUT)),
            ],
        ),
        (
            "stream, nothing waiting",
            || Rig::idle(b""),
            [
                (Ending::End, nothing(), Some(Ok(last(b"")))),
                (Ending::Failure, nothing(), Some(PROTOCOL)),
                (Ending::Cancel, nothing(), None),
                (Ending::Timeout, nothing(), Some(TIMEOUT)),
            ],
        ),
    ];
    for (state, start, endings) in cases {
        for (ending, expected, after) in endings {
            let mut rig = start();
            rig.at(300);
            let (pipe, now) = (Arc::clone(&rig.pipe), rig.now);
            let ended = match ending {
                Ending::End => rig.writer.finish(Ok(())),
                Ending::Failure => rig.writer.finish(Err(HttpError::Protocol)),
                Ending::Cancel => pipe.cancel(),
                Ending::Timeout => pipe.expire(now).unwrap(),
            };
            assert_eq!(ended, expected, "{state}, {ending:?}");
            assert_eq!(pipe.due_in(now), None, "{state}, {ending:?}");
            let next = pipe.read(BodyDemand::Next, now);
            assert_eq!(next, Ok(says(after)), "{state}, {ending:?}");
        }
    }
}

#[test]
fn the_first_ending_wins() {
    for first in ENDINGS {
        for later in ENDINGS {
            // No ask waits and no bytes do, so what the first ending left is what an ask
            // gets at the very end.
            let mut rig = Rig::idle(b"");
            rig.at(300);
            let Rig {
                writer, pipe, now, ..
            } = rig;
            let mut writer = Some(writer);
            let mut end = |ending| match ending {
                Ending::End => writer.take().map(|writer| writer.finish(Ok(()))),
                Ending::Failure => writer
                    .take()
                    .map(|writer| writer.finish(Err(HttpError::Protocol))),
                Ending::Cancel => Some(pipe.cancel()),
                Ending::Timeout => pipe.expire(now),
            };
            assert_eq!(end(first), Some(nothing()), "{first:?}");
            let second = end(later);
            assert!(
                second.is_none() || second == Some(nothing()),
                "{first:?} then {later:?}"
            );
            let wins = match (first, later) {
                // JS gave up what it would have got.
                (_, Ending::Cancel) | (Ending::Cancel, _) => None,
                (Ending::End, _) => Some(Ok(last(b""))),
                (Ending::Failure, _) => Some(PROTOCOL),
                (Ending::Timeout, _) => Some(TIMEOUT),
            };
            assert_eq!(
                pipe.read(BodyDemand::Next, now),
                Ok(says(wins)),
                "{first:?} then {later:?}"
            );
        }
    }
}

#[test]
fn bytes_read_after_a_cancel_or_a_timeout_are_dropped() {
    let mut rig = Rig::asked();
    rig.writer.room().unwrap();
    assert_eq!(rig.pipe.cancel(), nothing());
    assert_eq!(rig.writer.write(b"late", 4, rig.now), nothing());
    assert_eq!(rig.next(), nothing());
    assert_eq!(rig.writer.room(), None);

    let mut rig = Rig::idle(b"ta");
    rig.writer.room().unwrap();
    rig.at(50);
    assert_eq!(rig.expire(), Some(nothing()));
    assert_eq!(rig.writer.write(b"il", 5, rig.now), nothing());
    assert_eq!(rig.writer.room(), None);
    assert_eq!(rig.next(), says(Some(TIMEOUT)));
}

#[test]
fn giving_up_an_ended_stream_releases_what_it_kept() {
    let mut rig = Rig::small();
    assert_eq!(rig.write(&[7; 12]), nothing());
    assert_eq!(
        rig.next(),
        step(Some(Ok(part(&[7; 4]))), Gate::Charge(4), true)
    );
    let pipe = Arc::clone(&rig.pipe);
    assert_eq!(rig.writer.finish(Ok(())), nothing(), "still JS's to take");
    assert_eq!(pipe.cancel(), step(None, Gate::Release(4), false));
    assert_eq!(pipe.cancel(), nothing());
}

#[test]
fn the_deadline_bounds_a_body_until_it_is_held_or_a_stream() {
    let mut rig = Rig::small();
    assert_eq!(rig.due(), Some(300));
    assert_eq!(rig.at(100).write(b"abc"), nothing());
    assert_eq!(rig.due(), Some(300), "a byte does not move the deadline");
    assert_eq!(rig.read(BodyDemand::Rest), Ok(nothing()));
    assert_eq!(rig.due(), Some(300));
    assert_eq!(rig.at(299).expire(), None);
    assert_eq!(rig.at(300).expire(), Some(says(Some(TIMEOUT))));
    assert_eq!(rig.due(), None);

    // Held at 100 s, then asked for whole: silence bounds it from its last byte on.
    let mut rig = Rig::small();
    assert_eq!(
        rig.at(100).write(&[7; 20]),
        step(None, Gate::Charge(20), true)
    );
    assert_eq!(rig.due(), Some(150));
    assert_eq!(rig.at(140).read(BodyDemand::Rest), Ok(nothing()));
    assert_eq!(rig.due(), Some(150), "an ask moves no byte");
}

#[test]
fn a_stream_is_due_once_no_byte_moved_in_or_out() {
    let mut rig = Rig::small();
    rig.at(10);
    assert_eq!(rig.next(), step(None, Gate::Same, true));
    assert_eq!(rig.due(), Some(50), "from the head's arrival");
    assert_eq!(rig.at(20).write(b"a"), says(Some(Ok(part(b"a")))));
    assert_eq!(rig.due(), Some(70), "a byte in");
    assert_eq!(rig.at(30).write(b"b"), nothing());
    assert_eq!(rig.at(60).next(), says(Some(Ok(part(b"b")))));
    assert_eq!(rig.due(), Some(110), "a byte out");
    assert_eq!(rig.at(70).next(), nothing());
    assert_eq!(rig.due(), Some(110), "an ask moves no byte");
    assert_eq!(rig.at(80).write(b""), nothing());
    assert_eq!(rig.due(), Some(110));

    // The clock looked, then a byte moved before it acted.
    assert_eq!(rig.at(109).write(b"c"), says(Some(Ok(part(b"c")))));
    assert_eq!(rig.at(110).expire(), None);
    assert_eq!(rig.at(159).expire(), Some(nothing()));
}

#[test]
fn a_time_read_before_another_threads_does_not_turn_the_clock_back() {
    let mut rig = Rig::asked();
    assert_eq!(rig.at(20).write(b"a"), says(Some(Ok(part(b"a")))));
    assert_eq!(rig.at(19).write(b"b"), nothing());
    assert_eq!(rig.at(20).due(), Some(70));
}

/// A worker that has run out of room and waits, on its own thread.
struct Parked {
    pipe: Arc<Pipe>,
    now: Instant,
    parks: Receiver<()>,
    woken: Receiver<Option<NonZeroUsize>>,
}

impl Parked {
    /// Moves the worker of `rig` to a thread and returns once it waits: it says so under the
    /// pipe's lock, so whatever the test calls next comes after the wait began.
    fn new(rig: Rig) -> Self {
        let Rig {
            mut writer,
            pipe,
            now,
            ..
        } = rig;
        let (parking, parks) = mpsc::channel();
        writer.parks = Some(parking);
        let (wake, woken) = mpsc::channel();
        std::thread::spawn(move || wake.send(writer.room()).unwrap());
        parks.recv_timeout(HANG).unwrap();
        Self {
            pipe,
            now,
            parks,
            woken,
        }
    }

    fn woken(&self) -> Option<usize> {
        self.woken
            .recv_timeout(HANG)
            .expect("the worker wakes")
            .map(NonZeroUsize::get)
    }
}

#[test]
fn a_parked_worker_wakes_when_js_makes_room() {
    let parked = Parked::new(Rig::idle(b"full"));
    let taken = parked.pipe.read(BodyDemand::Next, parked.now);
    assert_eq!(taken, Ok(says(Some(Ok(part(b"full"))))));
    assert_eq!(parked.woken(), Some(4));
}

#[test]
fn a_parked_worker_waits_again_while_the_window_is_full() {
    let parked = Parked::new(Rig::held());
    for _ in 0..4 {
        assert!(parked.pipe.read(BodyDemand::Next, parked.now).is_ok());
        parked.parks.recv_timeout(HANG).unwrap();
    }
    assert!(parked.pipe.read(BodyDemand::Next, parked.now).is_ok());
    assert_eq!(parked.woken(), Some(4));
}

#[test]
fn a_parked_worker_wakes_when_the_mode_changes() {
    // Held at the cap, and JS wants the rest.
    let parked = Parked::new(Rig::held());
    assert_eq!(
        parked.pipe.read(BodyDemand::Rest, parked.now),
        Ok(nothing())
    );
    assert_eq!(parked.woken(), Some(1));

    // Held at the window, and JS makes it a stream.
    let mut rig = Rig::of(Some(21), Coding::Identity);
    assert_eq!(rig.write(b"four"), step(None, Gate::Charge(4), true));
    let parked = Parked::new(rig);
    assert_eq!(
        parked.pipe.read(BodyDemand::Next, parked.now),
        Ok(step(Some(Ok(part(b"four"))), Gate::Release(4), false))
    );
    assert_eq!(parked.woken(), Some(4));
}

#[test]
fn a_parked_worker_wakes_on_every_ending() {
    // Waiting as a held body and as a stream with a full window.
    for start in [Rig::held as fn() -> Rig, || Rig::idle(b"full")] {
        let parked = Parked::new(start());
        let _ = parked.pipe.cancel();
        assert_eq!(parked.woken(), None, "cancelled");

        let parked = Parked::new(start());
        assert!(parked.pipe.expire(parked.now + STREAM_IDLE).is_some());
        assert_eq!(parked.woken(), None, "timed out");
    }

    // The rest of a body announced over the cap fails at once.
    let mut rig = Rig::of(Some(21), Coding::Identity);
    assert_eq!(rig.write(b"four"), step(None, Gate::Charge(4), true));
    let parked = Parked::new(rig);
    assert!(parked.pipe.read(BodyDemand::Rest, parked.now).is_ok());
    assert_eq!(parked.woken(), None, "too large");
}

#[test]
fn a_stream_crosses_two_threads_whole_and_in_order() {
    let body: Vec<u8> = (0..=255).cycle().take(10_000).collect();
    let mut writer = Rig::small().writer;
    let pipe = Arc::clone(writer.pipe());
    let (answers, answered) = mpsc::channel();
    let deliver = answers.clone();
    let sent = body.clone();
    let worker = std::thread::spawn(move || {
        let mut rest = sent.as_slice();
        let mut wire = 0;
        while !rest.is_empty() {
            let room = writer.room().unwrap().get();
            // Pieces of every size the room allows, so the window fills up too.
            let (piece, later) = rest.split_at(room.min(1 + wire % 5).min(rest.len()));
            wire += piece.len();
            rest = later;
            if let Some(answer) = writer.write(piece, wire, Instant::now()).answer {
                deliver.send(answer).unwrap();
            }
        }
        if let Some(answer) = writer.finish(Ok(())).answer {
            deliver.send(answer).unwrap();
        }
    });
    let mut received = Vec::new();
    loop {
        let asked = pipe.read(BodyDemand::Next, Instant::now()).unwrap();
        if let Some(answer) = asked.answer {
            answers.send(answer).unwrap();
        }
        let part = answered.recv_timeout(HANG).unwrap().unwrap();
        assert!(part.end || !part.bytes.is_empty());
        received.extend(part.bytes);
        if part.end {
            break;
        }
    }
    worker.join().unwrap();
    assert_eq!(received, body);
}

/// Counts what is read through it, and gives it out in pieces of a size that does not divide
/// the cap, as a network would.
struct Counted {
    inner: Cursor<Vec<u8>>,
    count: Arc<AtomicUsize>,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let piece = buffer.len().min(50_001);
        let count = self.inner.read(&mut buffer[..piece])?;
        self.count.fetch_add(count, Ordering::SeqCst);
        Ok(count)
    }
}

/// Gzip that does not compress is longer on the wire than inflated, so its reader would fail
/// `TooLarge` there while the pipe still had room. The hold comes first, and JS can still
/// make the body a stream.
#[test]
fn gzip_that_does_not_compress_is_held_before_its_reader_fails() {
    let body: Vec<u8> = (0..=250).cycle().take(MAX_RESPONSE_BYTES + 1000).collect();
    let mut encoder = GzEncoder::new(Vec::new(), Compression::none());
    encoder.write_all(&body).unwrap();
    let taken = Arc::new(AtomicUsize::new(0));
    let sent = Counted {
        inner: Cursor::new(encoder.finish().unwrap()),
        count: Arc::clone(&taken),
    };
    let cancel = Cancel::new();
    let limits = ReaderLimits::new(&cancel, Deadline::new(Instant::now(), HANG), HANG);
    let mut reader = BodyReader::new(sent, true, None, limits);
    let mut rig = Rig::real(None, Coding::Gzip);
    let mut received = Vec::new();
    let mut chunk = vec![0; CHUNK_BYTES];
    loop {
        // JS asks only when the worker is stuck, so the first time is the hold.
        while rig.room() == Room::Full {
            received.extend(rig.next().answer.unwrap().unwrap().bytes);
        }
        let wanted = rig.writer.room().unwrap().get().min(CHUNK_BYTES);
        let count = reader.read(&mut chunk[..wanted]).unwrap();
        if count == 0 {
            break;
        }
        let wire = taken.load(Ordering::SeqCst);
        let wrote = rig.writer.write(&chunk[..count], wire, rig.now);
        assert_eq!(wrote.answer, None);
        if wrote.lends {
            reader.switch().stream();
        }
    }
    let pipe = Arc::clone(&rig.pipe);
    assert_eq!(rig.writer.finish(Ok(())), nothing());
    let rest = pipe.read(BodyDemand::Next, rig.now).unwrap();
    let rest = rest.answer.unwrap().unwrap();
    assert!(rest.end);
    received.extend(rest.bytes);
    assert!(received == body, "{} of {}", received.len(), body.len());
}

#[test]
fn the_buffer_grows_by_doubling_up_to_the_cap() {
    let mut buffer = Buffer::default();
    buffer.append(&vec![0; 10 << 20], MAX_RESPONSE_BYTES);
    assert_eq!(buffer.0.capacity(), 10 << 20);
    buffer.append(&[1], MAX_RESPONSE_BYTES);
    assert_eq!(buffer.0.capacity(), MAX_RESPONSE_BYTES);
    let mut buffer = Buffer::default();
    buffer.append(&[0; 100], MAX_RESPONSE_BYTES);
    buffer.append(&[0; 1], MAX_RESPONSE_BYTES);
    assert_eq!(buffer.0.capacity(), 200);
}

#[test]
fn a_stream_gives_back_the_memory_it_read_ahead_in() {
    let mut rig = Rig::real(None, Coding::Identity);
    assert_eq!(rig.write(&vec![1; 4 * STREAM_WINDOW_BYTES]), nothing());
    let capacity = |rig: &Rig| match &rig.pipe.lock().state {
        State::Stream(Stream::Idle(buffer)) => buffer.0.capacity(),
        _ => unreachable!("the body is a stream with no ask waiting"),
    };
    for parts in 1..4 {
        assert!(rig.next().answer.is_some());
        let expected = if parts < 3 { 4 } else { 1 } * STREAM_WINDOW_BYTES;
        assert_eq!(capacity(&rig), expected, "{parts}");
    }
}
