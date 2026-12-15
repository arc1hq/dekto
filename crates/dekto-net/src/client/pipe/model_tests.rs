//! Random schedules of everything that can happen to a pipe, against a model that keeps the
//! plain facts (all bytes ever written, how many were taken, what was asked, how it ended)
//! and works out from them after each step what JS is owed, what is charged, what the worker
//! may do and when the body is due. The pipe keeps none of that; it only moves from state to
//! state.

use proptest::prelude::*;

use super::*;

const SIZES: Sizes = Sizes {
    whole: 24,
    window: 5,
    gzip_read: 6,
};
/// [`Sizes::whole`] as a `Content-Length`.
const ANNOUNCED_CAP: u64 = 24;
const DEADLINE: u64 = 60;
const STREAM_IDLE: u64 = 25;

/// One thing that happens.
#[derive(Debug, Clone, Copy)]
enum Op {
    /// The worker asks for room and goes into a read.
    Grant,
    /// The read returns at most this many bytes, having taken this many more off the wire.
    Write(usize, usize),
    /// The reader ends.
    Finish(Result<(), HttpError>),
    Read(BodyDemand),
    Cancel,
    /// The clock acts, whether or not the body is due.
    Expire,
    /// Seconds pass.
    Wait(u64),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => Just(Op::Grant),
        10 => (1_usize..12, 0_usize..3).prop_map(|(bytes, extra)| Op::Write(bytes, extra)),
        1 => prop_oneof![Just(Ok(())), Just(Err(HttpError::Protocol))].prop_map(Op::Finish),
        7 => Just(Op::Read(BodyDemand::Next)),
        1 => Just(Op::Read(BodyDemand::Rest)),
        1 => Just(Op::Cancel),
        2 => Just(Op::Expire),
        2 => (0_u64..30).prop_map(Op::Wait),
    ]
}

/// The facts of one body.
struct Model {
    coding: Coding,
    /// The bytes at which it is held: under the cap when more than that was announced.
    hold: usize,
    /// Every byte the pipe accepted, and the bytes JS got or an ending dropped.
    written: Vec<u8>,
    gone: usize,
    wire: usize,
    /// What JS last asked for, which is the mode.
    demand: Option<BodyDemand>,
    /// That ask waits.
    asking: bool,
    held: bool,
    moved: u64,
    ending: Option<Result<(), HttpError>>,
    /// Nothing more is owed.
    over: bool,
}

impl Model {
    fn waiting(&self) -> &[u8] {
        &self.written[self.gone..]
    }

    fn streaming(&self) -> bool {
        self.demand == Some(BodyDemand::Next)
    }

    /// What JS is owed now, if anything.
    fn owed(&mut self) -> Option<Answer> {
        if self.over {
            return None;
        }
        if !self.streaming() {
            let too_large = self.written.len() > SIZES.whole
                || self.wire > SIZES.whole
                || self.hold < SIZES.whole;
            let outcome = if self.asking && too_large {
                Err(HttpError::TooLarge)
            } else {
                self.ending?.map(|()| BodyPart {
                    bytes: self.waiting().to_vec(),
                    end: true,
                })
            };
            self.over = true;
            return Some(outcome);
        }
        if !self.asking {
            return None;
        }
        let bytes: Vec<u8> = self.waiting().iter().copied().take(SIZES.window).collect();
        self.gone += bytes.len();
        let all = self.waiting().is_empty();
        let answer = match self.ending {
            Some(Ok(())) if all => Ok(BodyPart { bytes, end: true }),
            Some(Err(error)) if bytes.is_empty() => Err(error),
            None if bytes.is_empty() => return None,
            _ => Ok(BodyPart { bytes, end: false }),
        };
        self.over = matches!(answer, Ok(BodyPart { end: true, .. }) | Err(_));
        self.asking = false;
        Some(answer)
    }

    fn charged(&self) -> usize {
        match (self.over, self.streaming(), self.held) {
            (true, _, _) | (false, false, false) => 0,
            (false, true, _) => self.waiting().len().saturating_sub(SIZES.window),
            (false, false, true) => self.waiting().len(),
        }
    }

    fn room(&self) -> Room {
        if self.over || self.ending.is_some() {
            return Room::Over;
        }
        let waiting = self.waiting().len();
        let free = if self.streaming() {
            SIZES.window.saturating_sub(waiting)
        } else if self.asking {
            SIZES.whole + 1 - waiting
        } else if self.held {
            0
        } else {
            self.hold - waiting
        };
        NonZeroUsize::new(free).map_or(Room::Full, Room::Free)
    }

    /// The second at which the body is due.
    fn due(&self) -> Option<u64> {
        if self.over || self.ending.is_some() {
            None
        } else if self.streaming() || self.held {
            Some(self.moved + STREAM_IDLE)
        } else {
            Some(DEADLINE)
        }
    }
}

/// One body, the model beside it, and what the steps have added up to.
struct Run {
    /// `None` once the reader ended.
    writer: Option<Writer>,
    pipe: Arc<Pipe>,
    model: Model,
    start: Instant,
    now: u64,
    /// Room the worker took and has not used, so that its write comes after other things.
    granted: Option<usize>,
    charged: isize,
    lent: usize,
    received: Vec<u8>,
}

impl Run {
    fn new(announced: Option<u64>, coding: Coding) -> Self {
        let start = Instant::now();
        let opening = Opening {
            announced,
            coding,
            deadline: Deadline::new(start, Duration::from_secs(DEADLINE)),
            stream_idle: Duration::from_secs(STREAM_IDLE),
        };
        let writer = Writer::with_sizes(opening, SIZES, start);
        Self {
            pipe: Arc::clone(writer.pipe()),
            writer: Some(writer),
            model: Model {
                coding,
                hold: if announced.is_some_and(|bytes| bytes > ANNOUNCED_CAP) {
                    SIZES.window
                } else {
                    SIZES.whole
                },
                written: Vec::new(),
                gone: 0,
                wire: 0,
                demand: None,
                asking: false,
                held: false,
                moved: 0,
                ending: None,
                over: false,
            },
            start,
            now: 0,
            granted: None,
            charged: 0,
            lent: 0,
            received: Vec::new(),
        }
    }

    fn instant(&self) -> Instant {
        self.start + Duration::from_secs(self.now)
    }

    fn apply(&mut self, op: Op) -> Result<(), TestCaseError> {
        let now = self.instant();
        let step = match op {
            Op::Grant => {
                self.grant();
                None
            }
            Op::Write(bytes, extra) => self.write(bytes, extra),
            Op::Finish(ending) => self.writer.take().map(|writer| {
                if !self.model.over && self.model.ending.is_none() {
                    self.model.ending = Some(ending);
                }
                writer.finish(ending)
            }),
            Op::Read(demand) => self.read(demand)?,
            Op::Cancel => {
                self.model.over = true;
                Some(self.pipe.cancel())
            }
            Op::Expire => {
                let expired = self.pipe.expire(now);
                let due = self.model.due().is_some_and(|due| due <= self.now);
                prop_assert_eq!(expired.is_some(), due);
                if due {
                    self.model.ending = Some(Err(HttpError::Timeout));
                    self.model.gone = self.model.written.len();
                }
                expired
            }
            Op::Wait(seconds) => {
                self.now += seconds;
                None
            }
        };
        self.check(step)
    }

    /// The worker asks for room, if it would not have to wait.
    fn grant(&mut self) {
        if self.granted.is_none()
            && self.model.room() != Room::Full
            && let Some(writer) = &mut self.writer
        {
            self.granted = writer.room().map(NonZeroUsize::get);
        }
    }

    fn write(&mut self, bytes: usize, extra: usize) -> Option<Step> {
        self.grant();
        let granted = self.granted.take()?;
        let now = self.instant();
        let first = self.model.written.len();
        let bytes: Vec<u8> = (first..first + bytes.min(granted))
            .map(|index| u8::try_from(index % 251).unwrap())
            .collect();
        let model = &mut self.model;
        let (extra, hold_wire) = match model.coding {
            Coding::Identity => (0, SIZES.whole),
            Coding::Gzip => (extra, SIZES.whole - SIZES.gzip_read),
        };
        model.wire += bytes.len() + extra;
        if !model.over && model.ending.is_none() {
            model.written.extend(&bytes);
            model.moved = self.now;
            if model.demand.is_none() {
                model.held |= model.written.len() >= model.hold || model.wire >= hold_wire;
            }
        }
        let wire = model.wire;
        self.writer
            .as_mut()
            .map(|writer| writer.write(&bytes, wire, now))
    }

    fn read(&mut self, demand: BodyDemand) -> Result<Option<Step>, TestCaseError> {
        let read = self.pipe.read(demand, self.instant());
        let model = &mut self.model;
        let refusal = if model.over {
            None
        } else if model.asking {
            Some(AskError::Waiting)
        } else if model.streaming() && demand == BodyDemand::Rest {
            Some(AskError::Streaming)
        } else {
            None
        };
        prop_assert_eq!(read.as_ref().err(), refusal.as_ref());
        if refusal.is_none() && !model.over {
            model.demand = Some(demand);
            model.asking = true;
            if demand == BodyDemand::Next && !model.waiting().is_empty() {
                model.moved = self.now;
            }
        }
        Ok(read.ok())
    }

    /// Holds `step` and the pipe as it now is against what follows from the facts.
    fn check(&mut self, step: Option<Step>) -> Result<(), TestCaseError> {
        let owed = self.model.owed();
        if let Some(step) = step {
            prop_assert_eq!(&step.answer, &owed);
            match step.gate {
                Gate::Same => {}
                Gate::Charge(bytes) => self.charged += isize::try_from(bytes).unwrap(),
                Gate::Release(bytes) => self.charged -= isize::try_from(bytes).unwrap(),
            }
            self.lent += usize::from(step.lends);
            match step.answer {
                Some(Ok(part)) => {
                    prop_assert!(part.end || !part.bytes.is_empty());
                    self.received.extend(part.bytes);
                    if part.end {
                        prop_assert_eq!(&self.received, &self.model.written);
                    }
                }
                // What arrived before a stream broke off is not lost.
                Some(Err(HttpError::Protocol)) if self.model.streaming() => {
                    prop_assert_eq!(&self.received, &self.model.written);
                }
                Some(Err(_)) | None => {}
            }
        } else {
            prop_assert_eq!(owed, None);
        }
        let model = &self.model;
        prop_assert_eq!(self.charged, isize::try_from(model.charged()).unwrap());
        if !model.over {
            let lent = model.streaming() || model.held;
            prop_assert_eq!(self.lent, usize::from(lent));
        }
        prop_assert!(self.lent <= 1);
        prop_assert_eq!(self.pipe.lock().room(), model.room());
        let left = model.due().map(|due| due.saturating_sub(self.now));
        let due_in = self.pipe.due_in(self.instant());
        prop_assert_eq!(due_in, left.map(Duration::from_secs));
        prop_assert!(model.written.starts_with(&self.received));
        Ok(())
    }

    /// Lets the reader end well and JS take everything, which ends any body.
    fn settle(&mut self) -> Result<(), TestCaseError> {
        self.apply(Op::Finish(Ok(())))?;
        while !self.model.over {
            self.apply(Op::Read(BodyDemand::Next))?;
        }
        prop_assert_eq!(self.charged, 0);
        Ok(())
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 2000,
        rng_seed: proptest::test_runner::RngSeed::Fixed(0x7374_7232),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn any_schedule_gives_js_what_the_facts_say_and_gives_back_every_charge(
        announced in prop_oneof![3 => Just(None), 1 => (20_u64..30).prop_map(Some)],
        coding in prop_oneof![Just(Coding::Identity), Just(Coding::Gzip)],
        ops in proptest::collection::vec(op(), 0..60),
    ) {
        let mut run = Run::new(announced, coding);
        for op in ops {
            run.apply(op)?;
        }
        run.settle()?;
    }
}
