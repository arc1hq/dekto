//! Engine-free event log between the GPUI main thread and the JS thread.
//!
//! The log holds owned `dekto_core` events in causal order and never touches the JS
//! engine, so the transport can lock it from the main thread for O(1) work. It has two
//! entry classes, chosen by [`EventKind::delivery`](dekto_core::EventKind::delivery):
//!
//! - **Ordered** entries are FIFO and bounded by a fixed count.
//! - **Latest** entries are keyed by (node, channel). The seal line is the position of the
//!   newest admitted ordered entry. A latest post whose key's newest entry lies after the
//!   seal line replaces that value in place; otherwise it appends. So every ordered entry
//!   pops after the value each key had when it was posted, and between two ordered entries
//!   each key holds at most one entry. A replaced `change_text` or `value_change` keeps
//!   `sync` only if both values had it, so a reply never hides a native edit.
//!
//! Latest entries after the seal line form the *tail*; those before it are *sealed*. Sealed
//! bytes are capped by refusing the ordered post that would seal past the budget, so state
//! is never refused for that budget. The tail is bounded by the tree it mirrors; its caps
//! are a backstop that only a broken producer can reach.

use crate::{Error, QueueFullReason, StateResource};
use dekto_core::{Channel, Delivery, Event, EventKind, MAX_NODES, MAX_TOTAL_TEXT_BYTES, NodeId};
use std::collections::{HashMap, VecDeque};

/// Bytes charged per latest entry on top of its payload, covering the entry, its slot and
/// the fixed-size event fields. Measured at about 130 bytes per entry on a 64-bit target
/// (a 112-byte entry plus its 16-byte slot), so the charge is an honest bound rather
/// than a lower one.
pub const ENTRY_OVERHEAD_BYTES: usize = 128;

/// Largest fixed payload of a latest channel other than text or selection. Text is bounded by the tree's text
/// budget instead. Image lifecycle, slider values, list ranges, layout frames and at-end
/// values have fixed-size fields, which [`ENTRY_OVERHEAD_BYTES`] already covers: they report
/// no payload. One such payload per node in [`MAX_TAIL_BYTES`] is therefore pure headroom.
pub const MAX_FIXED_PAYLOAD_BYTES: usize = 128;

/// Most bytes of latest values held before the seal line. The ordered post that would seal
/// past it is refused with [`QueueFullReason::StateBudget`].
pub const SEALED_STATE_BYTES: usize = 8 * 1024 * 1024;

/// Latest channels one node can own at once. A windowed selectable list View owns the most:
/// `Range`, `Selection`, and `Layout` and `AtEnd` if it declares those interests (CTL-1).
/// A split View cannot carry a list, so it owns at most three, and every other kind has at
/// most one channel of its own beside `Layout`. Native posts `AtEnd` only for a View that
/// scrolls, which a list never does, but a value posted before the View became a list may
/// still be pending, so it counts.
const MAX_NODE_CHANNELS: usize = 4;

/// Most keys held after the seal line: every channel a node can own, for every node. Only
/// posting for destroyed nodes without retiring them reaches this cap.
pub const MAX_TAIL_KEYS: usize = MAX_NODE_CHANNELS * MAX_NODES;

/// Most bytes of latest values held after the seal line: a backstop like
/// [`MAX_TAIL_KEYS`].
pub const MAX_TAIL_BYTES: usize = MAX_TOTAL_TEXT_BYTES
    + MAX_TAIL_KEYS * ENTRY_OVERHEAD_BYTES
    + MAX_NODES * MAX_FIXED_PAYLOAD_BYTES
    + dekto_core::MAX_TOTAL_SELECTION_RANGES * size_of::<dekto_core::SelectionRange>()
    + MAX_NODES * size_of::<dekto_core::SplitPaneSnapshot>();

// Every channel's value of every live node, each a copy of state the tree already bounds,
// must always fit. If this fails, a legitimate app could hit the backstop.
const _: () = assert!(
    MAX_TAIL_BYTES
        >= MAX_TOTAL_TEXT_BYTES
            + MAX_TAIL_KEYS * ENTRY_OVERHEAD_BYTES
            + MAX_NODES * MAX_FIXED_PAYLOAD_BYTES
            + dekto_core::MAX_TOTAL_SELECTION_RANGES * 8
            // Each snapshot lists current children, and a node has one parent.
            + MAX_NODES * 24
);

// A single maximal text must not by itself refuse every ordered event.
const _: () = assert!(SEALED_STATE_BYTES >= dekto_core::MAX_TEXT_BYTES + ENTRY_OVERHEAD_BYTES);

/// Every latest channel, for retiring all of a node's keys.
const CHANNELS: [Channel; 8] = [
    Channel::Text,
    Channel::Image,
    Channel::Value,
    Channel::Range,
    Channel::Selection,
    Channel::Split,
    Channel::Layout,
    Channel::AtEnd,
];

// A channel added to core fails this match; add it to `CHANNELS` too, or `retire` would
// leave that channel's values of destroyed nodes behind.
const _: fn(Channel) = |channel| match channel {
    Channel::Text
    | Channel::Image
    | Channel::Value
    | Channel::Range
    | Channel::Selection
    | Channel::Split
    | Channel::Layout
    | Channel::AtEnd => {}
};

/// Absolute position of an entry in one log.
///
/// Positions grow by one per push and are never reused, so a position recorded before
/// any number of pops still compares correctly against every later position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Position(u64);

impl Position {
    fn next(self) -> Self {
        // Exhausting u64 at one push per nanosecond takes 584 years, so this cannot
        // overflow within a runtime.
        Self(self.0 + 1)
    }
}

/// One latest-value stream: a node and one of its channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    node: NodeId,
    channel: Channel,
}

/// One logged event. The variant is its delivery class.
enum Entry {
    /// FIFO event, counted against the ordered capacity.
    Ordered(Event),
    /// Latest value of one key.
    Latest(Latest),
    /// Tombstone of a retired latest entry; it owns nothing and pops as nothing.
    Retired,
}

/// Latest value of `key`, charged `charge` bytes against the sealed or tail budget.
struct Latest {
    event: Event,
    key: Key,
    charge: usize,
    /// The key's previous entry, which may already have been popped.
    previous: Option<Position>,
}

/// Entries in causal order, addressed by absolute position.
///
/// Invariant: the front entry has position `base` and each later entry is one position
/// further, so the held positions are exactly `base..end()`. Only `push` and `pop_front`
/// change the deque's length, and each keeps `base` in step with it.
struct Entries {
    entries: VecDeque<Entry>,
    base: Position,
}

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

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether `position` is still held rather than popped.
    fn holds(&self, position: Position) -> bool {
        self.base <= position && position < self.end()
    }

    /// The entry at a held position.
    fn get_mut(&mut self, position: Position) -> &mut Entry {
        debug_assert!(self.holds(position), "{position:?} is not held");
        let offset = position.0 - self.base.0;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::indexing_slicing,
            reason = "`base <= position < end`: the cast cannot truncate and the index is in bounds"
        )]
        &mut self.entries[offset as usize]
    }

    /// The latest entry at a held position that a slot or a chain link names.
    ///
    /// `EventLog` keeps every slot and every held chain link pointing at a latest entry:
    /// only `retire` turns a latest entry into a tombstone, and it removes the key's slot
    /// and walks its whole chain first. A violation is a bug in this module, never input.
    fn latest_mut(&mut self, position: Position) -> &mut Latest {
        match self.get_mut(position) {
            Entry::Latest(latest) => latest,
            Entry::Ordered(_) | Entry::Retired => {
                unreachable!("slots and chain links name only latest entries")
            }
        }
    }

    /// Replaces the latest entry at a held position, as `latest_mut` names it, with a
    /// tombstone and returns it.
    fn retire(&mut self, position: Position) -> Latest {
        let entry = std::mem::replace(self.get_mut(position), Entry::Retired);
        match entry {
            Entry::Latest(latest) => latest,
            Entry::Ordered(_) | Entry::Retired => {
                unreachable!("slots and chain links name only latest entries")
            }
        }
    }

    fn push(&mut self, entry: Entry) -> Position {
        let position = self.end();
        self.entries.push_back(entry);
        position
    }

    fn pop_front(&mut self) -> Option<(Position, Entry)> {
        let entry = self.entries.pop_front()?;
        let position = self.base;
        self.base = self.base.next();
        Some((position, entry))
    }

    #[cfg(test)]
    fn iter(&self) -> impl Iterator<Item = (Position, &Entry)> {
        (self.base.0..).map(Position).zip(&self.entries)
    }
}

/// Byte and key caps for latest entries. Tests shrink them; the runtime uses `DEFAULT`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Budgets {
    pub(crate) sealed_bytes: usize,
    pub(crate) tail_keys: usize,
    pub(crate) tail_bytes: usize,
}

impl Budgets {
    pub(crate) const DEFAULT: Self = Self {
        sealed_bytes: SEALED_STATE_BYTES,
        tail_keys: MAX_TAIL_KEYS,
        tail_bytes: MAX_TAIL_BYTES,
    };
}

/// Bounded log of native events awaiting delivery to JS.
///
/// Guarantees:
/// - ordered entries pop in the order they were admitted, and at most `capacity` are held;
/// - every ordered entry pops after the value each key had when it was posted, and a key's
///   values pop in post order;
/// - the newest value of every key is held until it pops or is retired;
/// - sealed bytes never exceed `Budgets::sealed_bytes`, tail keys and tail bytes never
///   exceed their caps, and every refused post leaves the log exactly as it was;
/// - the seal line survives the pop of its entry and never moves backwards;
/// - posts and pops cost O(1) amortized; a retire costs O(entries it removes).
pub(crate) struct EventLog {
    entries: Entries,
    newest_ordered: Option<Position>,
    /// Newest entry of each key that has one held.
    slots: HashMap<Key, Position>,
    ordered_count: usize,
    tail_keys: usize,
    tail_bytes: usize,
    sealed_bytes: usize,
    capacity: usize,
    budgets: Budgets,
    idle: bool,
    /// Slot lookups made by `retire`, so tests can observe its fast path.
    #[cfg(test)]
    retire_lookups: usize,
}

impl EventLog {
    /// Creates an empty log that holds at most `capacity` ordered entries.
    pub(crate) fn new(capacity: usize) -> Self {
        Self::with_budgets(capacity, Budgets::DEFAULT)
    }

    /// Creates an empty log with explicit latest-value caps.
    pub(crate) fn with_budgets(capacity: usize, budgets: Budgets) -> Self {
        Self {
            entries: Entries::new(capacity.saturating_add(64)),
            newest_ordered: None,
            slots: HashMap::new(),
            ordered_count: 0,
            tail_keys: 0,
            tail_bytes: 0,
            sealed_bytes: 0,
            capacity,
            budgets,
            idle: false,
            #[cfg(test)]
            retire_lookups: 0,
        }
    }

    /// Admits an event by its kind's delivery class.
    ///
    /// Returns the value an in-place replacement displaced, so the caller can drop it
    /// after releasing its lock.
    ///
    /// # Errors
    /// Ordered: `QueueFull` with `Capacity` when `capacity` ordered entries are held, or
    /// with `StateBudget` when sealing the tail would exceed the sealed budget. Latest:
    /// `StateFull` when a tail cap would be exceeded. A refused event is dropped and the
    /// log is unchanged.
    pub(crate) fn post(&mut self, event: Event) -> Result<Option<Event>, Error> {
        match event.kind.delivery() {
            Delivery::Ordered => self.post_ordered(event).map(|()| None),
            Delivery::Latest(channel) => self.post_latest(event, channel),
        }
    }

    fn post_ordered(&mut self, event: Event) -> Result<(), Error> {
        if self.ordered_count >= self.capacity {
            return Err(Error::QueueFull {
                reason: QueueFullReason::Capacity,
            });
        }
        if self.sealed_bytes + self.tail_bytes > self.budgets.sealed_bytes {
            return Err(Error::QueueFull {
                reason: QueueFullReason::StateBudget,
            });
        }
        self.newest_ordered = Some(self.entries.push(Entry::Ordered(event)));
        self.ordered_count += 1;
        // Moving the seal line seals the whole tail at once, so no key is visited.
        self.sealed_bytes += self.tail_bytes;
        self.tail_bytes = 0;
        self.tail_keys = 0;
        Ok(())
    }

    fn post_latest(&mut self, event: Event, channel: Channel) -> Result<Option<Event>, Error> {
        let key = Key {
            node: event.node,
            channel,
        };
        let charge = ENTRY_OVERHEAD_BYTES + event.kind.payload_bytes();
        let previous = self.slots.get(&key).copied();
        if let Some(position) = previous
            && self.is_tail(position)
        {
            let tail_bytes = self.tail_bytes;
            let held = self.entries.latest_mut(position);
            let tail_bytes = tail_bytes - held.charge + charge;
            if tail_bytes > self.budgets.tail_bytes {
                return Err(Error::StateFull {
                    resource: StateResource::TailBytes,
                });
            }
            held.charge = charge;
            let event = coalesced(&held.event.kind, event);
            let displaced = std::mem::replace(&mut held.event, event);
            self.tail_bytes = tail_bytes;
            return Ok(Some(displaced));
        }
        if self.tail_keys >= self.budgets.tail_keys {
            return Err(Error::StateFull {
                resource: StateResource::TailKeys,
            });
        }
        if self.tail_bytes + charge > self.budgets.tail_bytes {
            return Err(Error::StateFull {
                resource: StateResource::TailBytes,
            });
        }
        let position = self.entries.push(Entry::Latest(Latest {
            event,
            key,
            charge,
            previous,
        }));
        self.slots.insert(key, position);
        self.tail_keys += 1;
        self.tail_bytes += charge;
        Ok(None)
    }

    /// Whether a held latest entry lies after the seal line.
    fn is_tail(&self, position: Position) -> bool {
        self.newest_ordered.is_none_or(|line| position > line)
    }

    /// Releases the bytes of a latest entry that is leaving the log.
    fn release(&mut self, position: Position, charge: usize) {
        if self.is_tail(position) {
            debug_assert!(self.tail_keys > 0 && self.tail_bytes >= charge);
            self.tail_keys -= 1;
            self.tail_bytes -= charge;
        } else {
            debug_assert!(self.sealed_bytes >= charge);
            self.sealed_bytes -= charge;
        }
    }

    /// Removes and returns the oldest live entry, or `None` when none is held.
    pub(crate) fn pop(&mut self) -> Option<Event> {
        loop {
            let (position, entry) = self.entries.pop_front()?;
            match entry {
                Entry::Ordered(event) => {
                    debug_assert!(self.ordered_count > 0, "popped an uncounted ordered entry");
                    self.ordered_count -= 1;
                    return Some(event);
                }
                Entry::Latest(latest) => {
                    if self.slots.get(&latest.key) == Some(&position) {
                        self.slots.remove(&latest.key);
                    }
                    self.release(position, latest.charge);
                    return Some(latest.event);
                }
                // Each tombstone is skipped once, so the loop is amortized by `retire`.
                Entry::Retired => {}
            }
        }
    }

    /// Turns every held latest entry of each node into a tombstone, frees its budget and
    /// returns the removed events so the caller can drop them after releasing its lock.
    ///
    /// Unknown nodes and nodes with no held entry are ignored. Costs O(1) when no latest
    /// entry is held, else O(nodes × channels + entries removed).
    pub(crate) fn retire(&mut self, nodes: &[NodeId]) -> Vec<Event> {
        let mut retired = Vec::new();
        if self.slots.is_empty() {
            return retired;
        }
        for &node in nodes {
            for channel in CHANNELS {
                #[cfg(test)]
                {
                    self.retire_lookups += 1;
                }
                let mut next = self.slots.remove(&Key { node, channel });
                // Chains run newest to oldest; positions before `base` were popped.
                while let Some(position) = next.filter(|position| self.entries.holds(*position)) {
                    let latest = self.entries.retire(position);
                    self.release(position, latest.charge);
                    retired.push(latest.event);
                    next = latest.previous;
                }
            }
        }
        retired
    }

    /// Arms a wake only if the log is still empty under the caller's lock.
    ///
    /// Tombstones count as entries here; the next pop discards them and parks again.
    pub(crate) fn park(&mut self) -> bool {
        if !self.entries.is_empty() {
            return false;
        }
        self.idle = true;
        true
    }

    /// Consumes the idle flag after a successful post, allowing one wake per park.
    pub(crate) fn take_idle(&mut self) -> bool {
        std::mem::take(&mut self.idle)
    }

    /// Current seal line, for tests that check positions are absolute.
    #[cfg(test)]
    pub(crate) fn seal_line(&self) -> Option<Position> {
        self.newest_ordered
    }

    /// Stored counters, for tests that check budgets.
    #[cfg(test)]
    pub(crate) fn usage(&self) -> Usage {
        Usage {
            ordered: self.ordered_count,
            sealed_bytes: self.sealed_bytes,
            tail_keys: self.tail_keys,
            tail_bytes: self.tail_bytes,
            entries: self.entries.entries.len(),
        }
    }

    /// Slot lookups made by every `retire` so far.
    #[cfg(test)]
    pub(crate) fn retire_lookups(&self) -> usize {
        self.retire_lookups
    }

    /// Recomputes every counter, the seal line and every key's chain from the entries.
    ///
    /// # Errors
    /// Names the first stored value that disagrees with the entries.
    #[cfg(test)]
    pub(crate) fn audit(&self) -> Result<(), AuditError> {
        let mut ordered = 0;
        let mut newest = None;
        let mut latest = Vec::new();
        for (position, entry) in self.entries.iter() {
            match entry {
                Entry::Ordered(_) => {
                    ordered += 1;
                    newest = Some(position);
                }
                Entry::Latest(entry) => {
                    if entry.charge != ENTRY_OVERHEAD_BYTES + entry.event.kind.payload_bytes()
                        || entry.event.node != entry.key.node
                        || entry.event.kind.delivery() != Delivery::Latest(entry.key.channel)
                    {
                        return Err(AuditError::Entry { position });
                    }
                    latest.push((position, entry.key, entry.charge, entry.previous));
                }
                Entry::Retired => {}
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
        let mut sealed_bytes = 0;
        let mut tail_bytes = 0;
        let mut tail_keys = 0;
        let mut newest_by_key: HashMap<Key, (Position, Option<Position>)> = HashMap::new();
        for &(position, key, charge, previous) in &latest {
            if self.is_tail(position) {
                tail_keys += 1;
                tail_bytes += charge;
            } else {
                sealed_bytes += charge;
            }
            // Each entry must link to the key's held entry before it, or to a popped one.
            let expected = newest_by_key.get(&key).map(|(held, _)| *held);
            let linked = previous.filter(|link| self.entries.holds(*link));
            if linked != expected {
                return Err(AuditError::Chain { position });
            }
            newest_by_key.insert(key, (position, previous));
        }
        let counters = [
            (Counter::SealedBytes, self.sealed_bytes, sealed_bytes),
            (Counter::TailBytes, self.tail_bytes, tail_bytes),
            (Counter::TailKeys, self.tail_keys, tail_keys),
        ];
        for (counter, stored, actual) in counters {
            if stored != actual {
                return Err(AuditError::Counter {
                    counter,
                    stored,
                    actual,
                });
            }
        }
        let slots: HashMap<Key, Position> = newest_by_key
            .into_iter()
            .map(|(key, (position, _))| (key, position))
            .collect();
        if slots != self.slots {
            return Err(AuditError::Slots);
        }
        if tail_keys > self.budgets.tail_keys
            || tail_bytes > self.budgets.tail_bytes
            || sealed_bytes > self.budgets.sealed_bytes
        {
            return Err(AuditError::Budget);
        }
        Ok(())
    }

    /// Overwrites stored state so tests can prove `audit` detects each disagreement.
    #[cfg(test)]
    pub(crate) fn tamper(&mut self, tamper: Tamper) {
        match tamper {
            Tamper::OrderedCount(count) => self.ordered_count = count,
            Tamper::ForgetSealLine => self.newest_ordered = None,
            Tamper::SealedBytes(bytes) => self.sealed_bytes = bytes,
            Tamper::TailBytes(bytes) => self.tail_bytes = bytes,
            Tamper::TailKeys(keys) => self.tail_keys = keys,
            Tamper::ForgetSlots => self.slots.clear(),
            Tamper::CutChains => {
                for entry in &mut self.entries.entries {
                    if let Entry::Latest(latest) = entry {
                        latest.previous = None;
                    }
                }
            }
        }
    }
}

/// The value a latest post stores when it replaces the undelivered `older` value of the
/// same key: `newer`, except that a `change_text` or `value_change` survivor is a sync
/// reply only if both were, so a reply never hides a native edit.
///
/// Text follows the rule of [`TextChange::coalesce`](dekto_core::TextChange::coalesce)
/// but reads `older` by reference instead of calling it, because `coalesce` consumes the
/// older snapshot and would free its text under the log lock; the caller frees it after
/// releasing the lock. The test `replacement_applies_text_change_coalesce` ties the two
/// together. A [`ValueChange`](dekto_core::ValueChange) owns no heap data, so its own
/// `coalesce` is called directly.
fn coalesced(older: &EventKind, newer: Event) -> Event {
    let Event { node, kind } = newer;
    let kind = match (older, kind) {
        (EventKind::ChangeText(older), EventKind::ChangeText(next)) => {
            let sync = older.sync() && next.sync();
            EventKind::ChangeText(next.with_sync(sync))
        }
        (EventKind::ValueChange(older), EventKind::ValueChange(next)) => {
            EventKind::ValueChange(older.coalesce(next))
        }
        (EventKind::SelectionChange(older), EventKind::SelectionChange(mut next)) => {
            next.sync &= older.sync;
            EventKind::SelectionChange(next)
        }
        (_, kind) => kind,
    };
    Event { node, kind }
}

/// Stored log counters.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Usage {
    pub(crate) ordered: usize,
    pub(crate) sealed_bytes: usize,
    pub(crate) tail_keys: usize,
    pub(crate) tail_bytes: usize,
    /// Held entries, tombstones included.
    pub(crate) entries: usize,
}

/// A byte or key counter that `audit` recomputes.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counter {
    /// Bytes of latest entries before the seal line.
    SealedBytes,
    /// Bytes of latest entries after the seal line.
    TailBytes,
    /// Latest entries after the seal line.
    TailKeys,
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
    /// A latest entry's charge, node or channel disagrees with its event.
    #[error("latest entry at {position:?} disagrees with its event")]
    Entry {
        /// Position of the entry.
        position: Position,
    },
    /// A latest entry does not link to its key's previous held entry.
    #[error("latest entry at {position:?} breaks its key's chain")]
    Chain {
        /// Position of the entry.
        position: Position,
    },
    /// A byte or key counter differs from the entries.
    #[error("{counter:?} is {stored} but the entries add up to {actual}")]
    Counter {
        /// Which counter.
        counter: Counter,
        /// Counter value.
        stored: usize,
        /// Recounted value.
        actual: usize,
    },
    /// The slot map does not name exactly each key's newest held entry.
    #[error("slots do not name each key's newest held entry")]
    Slots,
    /// A recounted total exceeds its budget.
    #[error("latest entries exceed a budget")]
    Budget,
}

/// Test-only corruption applied by `EventLog::tamper`.
#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) enum Tamper {
    /// Replace the ordered counter.
    OrderedCount(usize),
    /// Clear the seal line.
    ForgetSealLine,
    /// Replace the sealed byte counter.
    SealedBytes(usize),
    /// Replace the tail byte counter.
    TailBytes(usize),
    /// Replace the tail key counter.
    TailKeys(usize),
    /// Empty the slot map.
    ForgetSlots,
    /// Clear every latest entry's link to its previous entry.
    CutChains,
}
