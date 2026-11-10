//! Engine-free event log between the GPUI main thread and the JS thread.
//!
//! The log holds owned `tansy_core` events in causal order and never touches the JS
//! engine, so the transport can lock it from the main thread for O(1) work. Ordered
//! entries are FIFO and bounded by a fixed capacity. The seal line records the newest
//! admitted ordered entry by absolute position; it is what later latest-value entries
//! compare against to decide whether they may be replaced in place.

use crate::Error;
use std::collections::VecDeque;
use tansy_core::Event;

/// Absolute position of an entry in one log.
///
/// Positions grow by one per push and are never reused, so a position recorded before
/// any number of pops still compares correctly against every later position.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Position(u64);

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
impl Position {
    fn next(self) -> Self {
        // Exhausting u64 at one push per nanosecond takes 584 years, so this cannot
        // overflow within a runtime.
        Self(self.0 + 1)
    }
}

/// One logged event. The variant is its delivery class.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
enum Entry {
    /// FIFO event, counted against the ordered capacity.
    Ordered(Event),
}

/// Entries in causal order, addressed by absolute position.
///
/// Invariant: the front entry has position `base` and each later entry is one position
/// further, so the held positions are exactly `base..end()`. Only `push` and `pop_front`
/// change the deque, and each keeps `base` in step with it.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
struct Entries {
    entries: VecDeque<Entry>,
    base: Position,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
impl Entries {
    fn new(capacity: usize) -> Self {
        let mut entries = VecDeque::new();
        // Pre-sizing only keeps steady-state posts from reallocating under the lock. If
        // the reservation fails the deque still grows on demand, so the result is unused.
        let _ = entries.try_reserve(capacity);
        Self {
            entries,
            base: Position(0),
        }
    }

    /// Position the next pushed entry receives.
    fn end(&self) -> Position {
        // A deque's length fits in u64 on every supported target.
        Position(self.base.0 + self.entries.len() as u64)
    }

    fn push(&mut self, entry: Entry) -> Position {
        let position = self.end();
        self.entries.push_back(entry);
        position
    }

    fn pop_front(&mut self) -> Option<Entry> {
        let entry = self.entries.pop_front()?;
        self.base = self.base.next();
        Some(entry)
    }

    #[cfg(test)]
    fn iter(&self) -> impl Iterator<Item = (Position, &Entry)> {
        (self.base.0..).map(Position).zip(&self.entries)
    }
}

/// Bounded log of native events awaiting delivery to JS.
///
/// Guarantees:
/// - entries pop in the order they were admitted;
/// - at most `capacity` ordered entries are held at once, and a refused post leaves the
///   log exactly as it was;
/// - the seal line is the position of the newest admitted ordered entry. It survives the
///   pop of that entry, and it never moves backwards.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
pub(crate) struct EventLog {
    entries: Entries,
    newest_ordered: Option<Position>,
    ordered_count: usize,
    capacity: usize,
}

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "D2 wires the log into the transport")
)]
impl EventLog {
    /// Creates an empty log that holds at most `capacity` ordered entries.
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            entries: Entries::new(capacity),
            newest_ordered: None,
            ordered_count: 0,
            capacity,
        }
    }

    /// Appends an ordered event and moves the seal line to it.
    ///
    /// # Errors
    /// Returns `QueueFull`, and drops the event without changing the log, when `capacity`
    /// ordered entries are already held.
    pub(crate) fn post_ordered(&mut self, event: Event) -> Result<(), Error> {
        if self.ordered_count >= self.capacity {
            return Err(Error::QueueFull);
        }
        self.newest_ordered = Some(self.entries.push(Entry::Ordered(event)));
        self.ordered_count += 1;
        Ok(())
    }

    /// Removes and returns the oldest entry, or `None` when the log is empty.
    pub(crate) fn pop(&mut self) -> Option<Event> {
        match self.entries.pop_front()? {
            Entry::Ordered(event) => {
                debug_assert!(self.ordered_count > 0, "popped an uncounted ordered entry");
                self.ordered_count -= 1;
                Some(event)
            }
        }
    }

    /// Current seal line, for tests that check positions are absolute.
    #[cfg(test)]
    pub(crate) fn seal_line(&self) -> Option<Position> {
        self.newest_ordered
    }

    /// Recomputes every counter and the seal line from the entries.
    ///
    /// # Errors
    /// Names the first stored value that disagrees with the entries.
    #[cfg(test)]
    pub(crate) fn audit(&self) -> Result<(), AuditError> {
        let mut ordered = 0;
        let mut newest = None;
        for (position, entry) in self.entries.iter() {
            match entry {
                Entry::Ordered(_) => {
                    ordered += 1;
                    newest = Some(position);
                }
            }
        }
        if ordered != self.ordered_count {
            return Err(AuditError::OrderedCount {
                stored: self.ordered_count,
                actual: ordered,
            });
        }
        // A seal line before `base` names a popped entry, so it must agree with "no ordered
        // entry held". A line at or past `end()` can never equal a held position.
        let held_line = self
            .newest_ordered
            .filter(|line| *line >= self.entries.base);
        if held_line != newest {
            return Err(AuditError::SealLine {
                stored: self.newest_ordered,
                actual: newest,
            });
        }
        Ok(())
    }

    /// Overwrites stored state so tests can prove `audit` detects each disagreement.
    #[cfg(test)]
    pub(crate) fn tamper(&mut self, tamper: Tamper) {
        match tamper {
            Tamper::OrderedCount(count) => self.ordered_count = count,
            Tamper::ForgetSealLine => self.newest_ordered = None,
        }
    }
}

/// A stored log value that disagrees with the entries it summarises.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum AuditError {
    /// The ordered counter differs from the number of ordered entries held.
    #[error("ordered count is {stored} but {actual} ordered entries are held")]
    OrderedCount {
        /// Counter value.
        stored: usize,
        /// Recounted value.
        actual: usize,
    },
    /// The seal line does not name the newest held ordered entry.
    #[error("seal line is {stored:?} but the newest held ordered entry is {actual:?}")]
    SealLine {
        /// Stored seal line.
        stored: Option<Position>,
        /// Position of the newest held ordered entry.
        actual: Option<Position>,
    },
}

/// Test-only corruption applied by `EventLog::tamper`.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum Tamper {
    /// Replace the ordered counter.
    OrderedCount(usize),
    /// Clear the seal line.
    ForgetSealLine,
}
