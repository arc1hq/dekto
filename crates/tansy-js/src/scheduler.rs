use rquickjs::{Ctx, Function, Persistent};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Native,
    Immediate,
    Timer,
}
impl Source {
    pub(crate) fn next(self) -> Self {
        match self {
            Self::Native => Self::Immediate,
            Self::Immediate => Self::Timer,
            Self::Timer => Self::Native,
        }
    }
}
struct Task {
    callback: Persistent<Function<'static>>,
    interval: Option<Duration>,
}
#[derive(Clone, Copy)]
enum Location {
    Immediate,
    Timer(Duration),
}
#[derive(Default)]
pub(crate) struct Scheduler {
    next_id: u64,
    locations: BTreeMap<u64, Location>,
    immediates: BTreeMap<u64, Task>,
    timers: BTreeMap<(Duration, u64), Task>,
}
fn instant(milliseconds: f64) -> Duration {
    Duration::from_secs_f64(milliseconds / 1000.0)
}
impl Scheduler {
    pub(crate) fn schedule(
        &mut self,
        ctx: &Ctx<'_>,
        callback: Persistent<Function<'static>>,
        kind: u8,
        delay: f64,
        now: f64,
    ) -> rquickjs::Result<u64> {
        if self.next_id == tansy_core::MAX_ID {
            return Err(rquickjs::Exception::throw_message(
                ctx,
                "timer identities exhausted",
            ));
        }
        self.next_id += 1;
        let id = self.next_id;
        let delay = instant(if delay.is_nan() {
            0.0
        } else {
            delay.clamp(0.0, 2_147_483_647.0)
        });
        let task = Task {
            callback,
            interval: if kind == 2 { Some(delay) } else { None },
        };
        if kind == 0 {
            self.immediates.insert(id, task);
            self.locations.insert(id, Location::Immediate);
        } else {
            let due = instant(now) + delay;
            self.timers.insert((due, id), task);
            self.locations.insert(id, Location::Timer(due));
        }
        Ok(id)
    }
    pub(crate) fn clear(&mut self, id: u64) {
        match self.locations.remove(&id) {
            Some(Location::Immediate) => {
                self.immediates.remove(&id);
            }
            Some(Location::Timer(due)) => {
                self.timers.remove(&(due, id));
            }
            None => {}
        }
    }
    pub(crate) fn take(
        &mut self,
        source: Source,
        now: f64,
    ) -> Option<Persistent<Function<'static>>> {
        let (id, task) = match source {
            Source::Native => return None,
            Source::Immediate => self.immediates.pop_first()?,
            Source::Timer => {
                let (&(due, _), _) = self.timers.first_key_value()?;
                if due > instant(now) {
                    return None;
                }
                let ((_, id), task) = self.timers.pop_first()?;
                (id, task)
            }
        };
        self.locations.remove(&id);
        if let Some(interval) = task.interval {
            let due = instant(now) + interval;
            let callback = task.callback.clone();
            self.timers.insert((due, id), task);
            self.locations.insert(id, Location::Timer(due));
            Some(callback)
        } else {
            Some(task.callback)
        }
    }
    pub(crate) fn delay(&self, now: f64) -> Option<Duration> {
        if !self.immediates.is_empty() {
            return Some(Duration::ZERO);
        }
        self.timers
            .first_key_value()
            .map(|(&(due, _), _)| due.saturating_sub(instant(now)))
    }
}
