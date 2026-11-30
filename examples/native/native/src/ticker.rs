//! `ticker`: a module that sends events on its own, from a thread it starts, after the call
//! that started it has returned.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tansy_module::{Arguments, Context, EmitError, Emitter, Finite, Module, ModuleError, Value};

/// The event the ticker's thread emits, with the number of ticks since `start` as its value.
const TICK: &str = "tick";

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

    fn start(&mut self, emitter: Emitter) -> Result<(), ModuleError> {
        if self.clock.is_some() {
            return Ok(());
        }
        let (stop, stopped) = mpsc::channel::<()>();
        let period = self.period;
        let thread = thread::Builder::new()
            .name("ticker-clock".to_owned())
            .spawn(move || {
                let mut count: u32 = 0;
                // Waiting on the channel is the clock: a timeout is one period, and the
                // sender's drop wakes the thread at once to end it.
                while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(period) {
                    count = count.saturating_add(1);
                    match emitter.emit(TICK, Value::Number(Finite::from(count))) {
                        // JS has not taken the ticks before this one yet, or no session
                        // takes events now (`tansy dev` is reloading): this tick is lost
                        // and the count goes on.
                        Ok(()) | Err(EmitError::Full | EmitError::NoSession) => {}
                        Err(error @ (EmitError::InvalidName(_) | EmitError::TooLarge(_))) => {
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

    /// Ends the thread, if any, and waits for it, so no tick follows.
    fn stop(&mut self) -> Result<(), ModuleError> {
        let Some(Clock { stop, thread }) = self.clock.take() else {
            return Ok(());
        };
        drop(stop);
        thread
            .join()
            .map_err(|_| ModuleError::new("clock_panicked", "the ticker's thread panicked"))
    }
}

impl Module for Ticker {
    fn name(&self) -> &'static str {
        "ticker"
    }

    fn version(&self) -> u32 {
        1
    }

    fn functions(&self) -> &'static [&'static str] {
        &["start", "stop", "running"]
    }

    fn call(
        &mut self,
        function: &str,
        _arguments: Arguments,
        context: &Context,
    ) -> Result<Value, ModuleError> {
        match function {
            "start" => self.start(context.emitter()).map(|()| Value::Null),
            "stop" => self.stop().map(|()| Value::Null),
            "running" => Ok(Value::Bool(self.clock.is_some())),
            _ => Err(ModuleError::unknown_function()),
        }
    }
}

impl Drop for Ticker {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("ticker: {error}");
        }
    }
}

#[cfg(test)]
mod tests;
