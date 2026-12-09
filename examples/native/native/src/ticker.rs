//! `ticker`: a module that sends events on its own, from a thread it starts, after the call
//! that started it has returned.

use dekto_module::{
    Context, EmitError, EventName, Events, Functions, ModuleError, SendError, TypedModule,
};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The event the ticker's thread emits, with the number of ticks since `start` as its value.
const TICK: EventName<u32> = EventName::new("tick");

/// Counts: `start()` starts a thread that emits `tick` with the count (1, 2, 3, …) once a
/// period until `stop()`, and `running()` says whether that thread runs. Both `start` and
/// `stop` do nothing when there is nothing to do. The thread ends when the ticker stops it
/// and when the runner drops the module.
pub struct Ticker {
    period: Duration,
    clock: Option<Clock>,
}

/// The thread that ticks, and the sender whose drop ends it.
struct Clock {
    stop: Sender<()>,
    thread: JoinHandle<()>,
}

impl Ticker {
    /// A ticker whose thread ticks once per `period`.
    pub fn every(period: Duration) -> Self {
        Self {
            period,
            clock: None,
        }
    }

    fn start(&mut self, context: &Context) -> Result<(), ModuleError> {
        if self.clock.is_some() {
            return Ok(());
        }
        let (stop, stopped) = mpsc::channel::<()>();
        let period = self.period;
        let emitter = context.emitter();
        let thread = thread::Builder::new()
            .name("ticker-clock".to_owned())
            .spawn(move || {
                let mut count: u32 = 0;
                // Waiting on the channel is the clock: a timeout is one period, and the
                // sender's drop wakes the thread at once to end it.
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(period) {
                    count = count.saturating_add(1);
                    match emitter.send(TICK, count) {
                        // JS has not taken the ticks before this one yet, or no session
                        // takes events now (`dekto dev` is reloading): this tick is lost
                        // and the count goes on.
                        Ok(()) | Err(SendError::Emit(EmitError::Full | EmitError::NoSession)) => {}
                        Err(
                            error @ (SendError::Encode(_)
                            | SendError::Emit(
                                EmitError::InvalidName(_) | EmitError::TooLarge(_),
                            )),
                        ) => {
                            eprintln!("ticker: {error}; the ticker stops");
                            break;
                        }
                    }
                }
            })
            .map_err(|error| ModuleError::new("no_thread", error.to_string()))?;
        self.clock = Some(Clock { stop, thread });
        Ok(())
    }

    fn stop(&mut self, _context: &Context) -> Result<(), ModuleError> {
        self.stop_clock()
    }

    fn running(&mut self, _context: &Context) -> Result<bool, ModuleError> {
        Ok(self.clock.is_some())
    }

    /// Ends the thread, if any, and waits for it, so no tick follows.
    fn stop_clock(&mut self) -> Result<(), ModuleError> {
        let Some(Clock { stop, thread }) = self.clock.take() else {
            return Ok(());
        };
        drop(stop);
        thread
            .join()
            .map_err(|_| ModuleError::new("clock_panicked", "the ticker's thread panicked"))
    }
}

impl TypedModule for Ticker {
    const NAME: &'static str = "ticker";
    const VERSION: u32 = 1;

    fn declare(functions: &mut Functions<Self>, events: &mut Events) {
        functions
            .add("start", [], Self::start)
            .add("stop", [], Self::stop)
            .add("running", [], Self::running);
        events.add(TICK);
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        if let Err(error) = self.stop_clock() {
            eprintln!("ticker: {error}");
        }
    }
}

#[cfg(test)]
mod tests;
