//! The client's threads: started as requests need them, each owning one agent, each running
//! one request at a time until the client stops or the thread, lent to a body, finds its
//! place taken. And what each change of a body's pipe means to the rest of the client
//! ([`Shared::settle`]), whichever thread made it.

use std::sync::{Arc, PoisonError};
use std::time::Instant;

use dekto_core::http::{BodyDemand, HttpError};
use dekto_thread::Reservation;

use super::job::{AgentIs, Body, Job, Left, Want, Work};
use super::pipe::{Answer, Coding, Opening, Step, Writer};
use super::pool::{Then, ThreadNumber};
use super::receive::caught;
use super::{Held, Lease, Receive, Shared, State};
use crate::body::CHUNK_BYTES;
use crate::transport::Deadline;
use crate::{Agent, BodyReader, OpenResponse};

/// What a submit must do once the lock is released.
pub(super) enum Wake {
    /// Nothing more: a free worker was signalled, or every worker is busy and there are as
    /// many as there may be.
    Done,
    /// Start a worker.
    Spawn(Spawn),
    /// No worker exists or can start, so nothing would ever run the queue.
    Stranded,
}

/// A worker to start: its number, and its place in the client's threads.
pub(super) struct Spawn {
    number: ThreadNumber,
    reservation: Reservation,
}

/// What [`Shared::apply`] leaves to do once the client's lock is released.
#[derive(Default)]
struct After {
    spawn: Option<Spawn>,
    delivery: Option<Delivery>,
}

/// An answer on its way to the receiver.
struct Delivery {
    answer: Answer,
    /// `None` when the answer may not be delivered any more.
    lease: Option<Lease>,
}

impl Delivery {
    /// Whether the receiver gets nothing after it.
    fn is_last(&self) -> bool {
        is_last(&self.answer)
    }
}

fn is_last(answer: &Answer) -> bool {
    !matches!(answer, Ok(part) if !part.end)
}

impl Shared {
    /// After a request was queued: signals a free worker, and reserves a new one when the
    /// queue is longer than the free workers and fewer than the most run.
    pub(super) fn wake(&self, state: &mut State) -> Wake {
        if state.pool.idle() > 0 {
            self.startable.notify_one();
        }
        if let Some(spawn) = Self::hire(state) {
            return Wake::Spawn(spawn);
        }
        if state.pool.workers() == 0 {
            Wake::Stranded
        } else {
            Wake::Done
        }
    }

    /// Reserves a new worker if the queue needs one and there is a place for it.
    fn hire(state: &mut State) -> Option<Spawn> {
        let threads = state.threads.as_ref()?;
        let number = state.pool.hire(state.queue.len())?;
        Some(Spawn {
            number,
            reservation: threads.reserve(),
        })
    }

    /// Starts the worker `spawn` reserved, named `dekto-net-<n>`. If the thread cannot
    /// start and no other worker exists, the queued requests complete as `crashed`.
    pub(super) fn spawn(self: &Arc<Self>, spawn: Spawn) {
        let shared = Arc::clone(self);
        let ThreadNumber(number) = spawn.number;
        let started = spawn.reservation.spawn(
            std::thread::Builder::new().name(format!("dekto-net-{number}")),
            move || shared.run_worker(),
        );
        let mut state = self.lock();
        let state = &mut *state;
        match (started, &mut state.threads) {
            // Threads can end and later ones start for as long as the app streams, and the
            // group keeps what it adopts until the stop. So it adopts as many as can run at
            // once without streams, and only waits for the others.
            (Ok(worker), Some(threads)) => {
                if usize::try_from(number).is_ok_and(|number| number <= self.most.workers) {
                    threads.adopt(worker);
                }
                return;
            }
            // After a stop the thread is left alone; it sees the stop and ends.
            (Ok(_), None) => return,
            (Err(_), _) => state.pool.unhire(),
        }
        self.fail_stranded();
    }

    /// With no worker to run them, completes every queued request as `crashed`.
    pub(super) fn fail_stranded(&self) {
        let jobs = {
            let mut state = self.lock();
            if state.pool.workers() > 0 {
                return;
            }
            state.queue.drain()
        };
        for job in jobs {
            if let Left::Work(work) = job.cancel() {
                caught(move || work.receiver.fail(HttpError::Crashed));
            }
        }
    }

    /// One thread's life: requests in FIFO order, on an agent that is rebuilt after each
    /// shutdown and each panic.
    fn run_worker(self: Arc<Self>) {
        let mut agent = (self.agent)(&self.config);
        while let Some(job) = self.next() {
            let (agent_is, then) = self.run(&agent, &job);
            if then == Then::End {
                return;
            }
            if agent_is == AgentIs::Spent {
                agent = (self.agent)(&self.config);
            }
        }
    }

    /// The next request a worker may start, waiting for one; `None` once the client stops.
    fn next(&self) -> Option<Arc<Job>> {
        let mut state = self.lock();
        loop {
            if !state.open() {
                return None;
            }
            if let Some(job) = state.queue.pop() {
                return Some(job);
            }
            state.pool.rest();
            state = self
                .startable
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            state.pool.rouse();
        }
    }

    /// Runs `job` on `agent` until its body has ended, and says whether the agent can run
    /// another request and whether this thread should.
    fn run(self: &Arc<Self>, agent: &Agent, job: &Arc<Job>) -> (AgentIs, Then) {
        let Some(work) = job.start(&agent.agent) else {
            return (AgentIs::Usable, self.leave(&mut self.lock(), job));
        };
        let Work {
            request,
            receiver,
            want,
        } = *work;
        let deadline = Deadline::new(Instant::now(), self.config.deadline());
        let opened = caught(|| (self.open)(agent, &request, &job.cancel, deadline, want.bound()));
        drop(request);
        let panicked = opened.is_none();
        let error = match opened {
            Some(Ok(response)) if self.start_clock() => {
                return self.run_body(job, receiver, want, deadline, response);
            }
            Some(Err(error)) => error,
            Some(Ok(_)) | None => HttpError::Crashed,
        };
        let agent_is = job.end();
        let (admitted, then) = {
            let mut state = self.lock();
            (state.admits(job), self.leave(&mut state, job))
        };
        // A shutdown before the head is a cancel.
        if admitted && agent_is == AgentIs::Usable {
            caught(|| receiver.fail(error));
        }
        caught(move || drop(receiver));
        let agent_is = if panicked { AgentIs::Spent } else { agent_is };
        (agent_is, then)
    }

    /// [`Shared::run`] from the head on.
    fn run_body(
        self: &Arc<Self>,
        job: &Arc<Job>,
        receiver: Arc<dyn Receive>,
        want: Want,
        deadline: Deadline,
        response: OpenResponse<'_>,
    ) -> (AgentIs, Then) {
        let OpenResponse { head, body: reader } = response;
        let opening = Opening {
            announced: reader.announced(),
            coding: if reader.is_gzip() {
                Coding::Gzip
            } else {
                Coding::Identity
            },
            deadline,
            stream_idle: self.config.stream_idle_timeout(),
        };
        let mut writer = Writer::new(opening, Instant::now());
        #[cfg(test)]
        writer.report_parks(self.reports.parks.clone());
        let asked = match want {
            Want::Asked => None,
            Want::Whole => match writer.pipe().read(BodyDemand::Rest, Instant::now()) {
                Ok(step) => Some(step),
                Err(_) => unreachable!("nobody else has the pipe yet, so nothing was asked"),
            },
        };
        let body = Body::new(Arc::clone(writer.pipe()), reader.switch(), receiver);
        let body = match job.publish(body) {
            Ok(body) => body,
            Err(cancelled) => {
                drop(reader);
                let agent_is = job.end();
                let then = self.leave(&mut self.lock(), job);
                caught(move || drop(cancelled));
                return (agent_is, then);
            }
        };
        let admitted = self.lock().admits(job);
        if admitted && let Some(receiver) = body.receiver() {
            caught(move || receiver.head(head));
        }
        if let Some(step) = asked {
            self.settle(job, body, step);
        }
        self.lock().queue.reading(job);
        // Only now: JS may have asked since the head went out, and a change from here on
        // reaches the clock by itself.
        let now = Instant::now();
        if let Some(left) = body.pipe.due_in(now) {
            self.watch(&mut self.lock(), now.checked_add(left));
        }

        let read = caught(|| self.read_body(job, body, &mut writer, reader));
        let panicked = read.is_none();
        let agent_is = job.end();
        let step = writer.finish(read.unwrap_or(Err(HttpError::Crashed)));
        let (after, then) = {
            let mut state = self.lock();
            let after = self.apply(&mut state, job, step);
            (after, self.leave(&mut state, job))
        };
        self.carry_out(body, after);
        let agent_is = if panicked { AgentIs::Spent } else { agent_is };
        (agent_is, then)
    }

    /// Moves `reader`'s bytes into the pipe as there is room for them, and returns how the
    /// body ended.
    fn read_body(
        self: &Arc<Self>,
        job: &Arc<Job>,
        body: &Body,
        writer: &mut Writer,
        mut reader: BodyReader<'_>,
    ) -> Result<(), HttpError> {
        let mut chunk = vec![0; CHUNK_BYTES];
        while let Some(room) = writer.room() {
            let size = room.get().min(chunk.len());
            let Some(buffer) = chunk.get_mut(..size) else {
                unreachable!("the size is at most the chunk's")
            };
            let count = reader.read(buffer)?;
            if count == 0 {
                return Ok(());
            }
            let Some(read) = buffer.get(..count) else {
                unreachable!("BodyReader::read returns at most the buffer's length")
            };
            let step = writer.write(read, reader.wire(), Instant::now());
            self.settle(job, body, step);
        }
        // The pipe has its ending, which wins over this one.
        Err(HttpError::Stopped)
    }

    /// The thread that ran `job` is done with it: what it does next.
    fn leave(&self, state: &mut State, job: &Job) -> Then {
        state.queue.finish(job);
        self.unwatch(state);
        state.pool.finish(job.sequence)
    }

    /// Acts on what one call on the pipe of `job` changed. The caller holds no lock; if the
    /// call ended the body, it has shut the agent down first.
    pub(super) fn settle(self: &Arc<Self>, job: &Arc<Job>, body: &Body, step: Step) {
        if step.lends {
            body.switch.stream();
        }
        // Most writes change nothing here.
        if !step.is_nothing() {
            let after = self.apply(&mut self.lock(), job, step);
            self.carry_out(body, after);
        }
    }

    /// The part of [`Shared::settle`] under the client's lock, in one go: an answer's bytes
    /// are charged as its pipe's are released, so the owner's gate never opens in between.
    fn apply(self: &Arc<Self>, state: &mut State, job: &Job, step: Step) -> After {
        let Step {
            answer,
            gate,
            lends,
        } = step;
        let was_ready = state.queue.is_ready(job.owner);
        let mut after = After::default();
        if let Some(answer) = answer {
            let bytes = answer.as_ref().map_or(0, |part| part.bytes.len());
            let admitted = state.open() && state.queue.charge(job.owner, bytes);
            let held = (admitted && bytes > 0).then(|| Held {
                shared: Arc::clone(self),
                owner: job.owner,
                bytes,
            });
            let delivery = Delivery {
                answer,
                lease: admitted.then_some(Lease { held }),
            };
            if delivery.is_last() {
                state.queue.over(job);
                self.unwatch(state);
            }
            after.delivery = Some(delivery);
        }
        state.queue.hold(job.owner, gate);
        if state.queue.is_ready(job.owner) && !was_ready {
            self.startable.notify_all();
        }
        // The body may have ended since, and its thread gone on to another.
        if lends && state.queue.has_thread(job) {
            state.pool.lend(job.sequence);
            after.spawn = Self::hire(state);
            self.look_again(state);
        }
        after
    }

    /// The part of [`Shared::settle`] outside every lock.
    fn carry_out(self: &Arc<Self>, body: &Body, after: After) {
        let After { spawn, delivery } = after;
        if let Some(spawn) = spawn {
            self.spawn(spawn);
        }
        let Some(delivery) = delivery else {
            return;
        };
        let receiver = if delivery.is_last() {
            body.take_receiver()
        } else {
            body.receiver()
        };
        // None once the request was cancelled, after which nothing is delivered.
        let Some(receiver) = receiver else {
            return;
        };
        let Delivery { answer, lease } = delivery;
        caught(|| match (answer, lease) {
            (Ok(part), Some(lease)) => receiver.part(part, lease),
            (Err(error), Some(_)) => receiver.fail(error),
            (_, None) => {}
        });
        caught(move || drop(receiver));
    }

    /// Cancels `job`, wherever it is: a queued request never starts; one waiting for its head
    /// has its agent shut down; a body ends in its pipe first and has its agent shut down
    /// after that. Its receiver is dropped, here or by its thread. Idempotent; never waits on
    /// I/O.
    pub(super) fn cancel(self: &Arc<Self>, job: &Arc<Job>) {
        match job.cancel() {
            Left::Nothing => {}
            Left::Work(work) => {
                self.lock().queue.remove(job);
                // The request and its receiver go outside every lock.
                drop(work);
            }
            Left::Body(body) => {
                let step = body.pipe.cancel();
                job.shut_down();
                let receiver = body.take_receiver();
                let after = {
                    let mut state = self.lock();
                    let after = self.apply(&mut state, job, step);
                    state.queue.over(job);
                    self.unwatch(&mut state);
                    after
                };
                self.carry_out(body, after);
                caught(move || drop(receiver));
            }
        }
    }
}
