//! Seeded model fuzz of the event log: design test #9.
//!
//! Two independent oracles watch every step. `Model` predicts what the log must hold and
//! when a budget must refuse; it keeps latest values as groups split by ordered events, a
//! shape unlike the log's chained positions. `Rules` sees only the full history of posts,
//! retires and pops, and checks the normative rules 1–5 of `docs/protocol.md`, Event
//! delivery, against it. Seeds are a fixed list, so every run walks the same sequences.
//!
//! Latest values go to two channels, `text` (`change_text`, variable payload) and `value`
//! (slider `value_change`, fixed payload), sometimes on the same node, so keys of one node
//! coalesce, seal and retire independently. Each value is a native change or a sync reply,
//! and the model checks that a replacement keeps `sync` only if both values had it.

use super::TestResult;
use crate::log::{Budgets, EventLog};
use crate::{ENTRY_OVERHEAD_BYTES, Error, QueueFullReason, StateResource};
use dekto_core::editing::Utf16Offset;
use dekto_core::{
    Event, EventKind, Key, Modifiers, NodeId, TextChange, TextSelection, ValueChange,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// Sequences per run. With `STEPS` this keeps the debug-build run to a few seconds.
const SEQUENCES: u64 = 2_000;

/// Operations per sequence.
const STEPS: usize = 300;

/// Nodes that carry latest values; a few, so keys collide, coalesce and seal often.
const NODES: u64 = 8;

/// A node no post ever names, so retiring it must change nothing.
const UNKNOWN_NODE: u64 = 1_000;

/// Fixed seed list: one seed per sequence, derived from its index only.
fn seeds() -> impl Iterator<Item = u64> {
    (0..SEQUENCES).map(|index| 0x7A45_D4F0_0000_0000 ^ index)
}

/// splitmix64: tiny, fully determined by its seed and good enough to mix operations.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A value in `low..=high`. Modulo bias is irrelevant for driving a fuzz.
    fn between(&mut self, low: usize, high: usize) -> usize {
        let span = (high - low) as u64 + 1;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the remainder is below `span`, which came from a usize, so it fits one"
        )]
        let offset = (self.next() % span) as usize;
        low + offset
    }

    /// True with probability `percent` / 100.
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }

    fn node(&mut self) -> u64 {
        1 + self.next() % NODES
    }
}

/// A refusal the model predicts, compared against the log's typed error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    Capacity,
    StateBudget,
    TailKeys,
    TailBytes,
}

fn refusal(error: &Error) -> Option<Refusal> {
    match error {
        Error::QueueFull {
            reason: QueueFullReason::Capacity,
        } => Some(Refusal::Capacity),
        Error::QueueFull {
            reason: QueueFullReason::StateBudget,
        } => Some(Refusal::StateBudget),
        Error::StateFull {
            resource: StateResource::TailKeys,
        } => Some(Refusal::TailKeys),
        Error::StateFull {
            resource: StateResource::TailBytes,
        } => Some(Refusal::TailBytes),
        _ => None,
    }
}

/// The latest channel a fuzzed value travels on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Stream {
    /// `change_text`, whose charge depends on its text.
    Text,
    /// Slider `value_change`, charged the entry overhead alone.
    Value,
}

/// One latest-value key in the fuzz's own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Slot {
    node: u64,
    stream: Stream,
}

/// What a popped event is, in the fuzz's own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Popped {
    /// An ordered event, named by the id in its key.
    Ordered(u64),
    /// A latest value; revisions are unique across the whole sequence and both channels.
    Latest {
        slot: Slot,
        revision: u64,
        sync: bool,
    },
}

fn ordered_event(node: u64, id: u64) -> Result<Event, Box<dyn std::error::Error>> {
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::KeyDown {
            key: Key::new(format!("o{id}"))?,
            modifiers: Modifiers::default(),
            repeat: false,
        },
    })
}

fn latest_event(
    slot: Slot,
    revision: u64,
    bytes: usize,
    sync: bool,
) -> Result<Event, Box<dyn std::error::Error>> {
    let kind = match slot.stream {
        Stream::Text => {
            let caret = TextSelection {
                anchor: Utf16Offset(0),
                head: Utf16Offset(0),
            };
            EventKind::ChangeText(
                TextChange::new("x".repeat(bytes), revision, caret, None)?.with_sync(sync),
            )
        }
        Stream::Value => {
            #[expect(
                clippy::cast_precision_loss,
                reason = "fuzz revisions stay far below 2^52, so the conversion is exact"
            )]
            let number = revision as f64;
            EventKind::ValueChange(ValueChange::new(number, revision)?.with_sync(sync))
        }
    };
    Ok(Event {
        node: NodeId::new(slot.node)?,
        kind,
    })
}

fn identify(event: &Event) -> Result<Popped, String> {
    match &event.kind {
        EventKind::KeyDown { key, .. } => key
            .as_str()
            .strip_prefix('o')
            .and_then(|id| id.parse().ok())
            .map(Popped::Ordered)
            .ok_or_else(|| format!("foreign ordered event {event:?}")),
        EventKind::ChangeText(change) => Ok(Popped::Latest {
            slot: Slot {
                node: event.node.get(),
                stream: Stream::Text,
            },
            revision: change.revision(),
            sync: change.sync(),
        }),
        EventKind::ValueChange(change) => {
            // A value carries its revision as its number, so the two must agree exactly.
            #[expect(
                clippy::cast_precision_loss,
                clippy::float_cmp,
                reason = "fuzz revisions stay far below 2^52, so the conversion and the identity are exact"
            )]
            let consistent = change.value() == change.revision() as f64;
            if !consistent {
                return Err(format!("value and revision disagree in {event:?}"));
            }
            Ok(Popped::Latest {
                slot: Slot {
                    node: event.node.get(),
                    stream: Stream::Value,
                },
                revision: change.revision(),
                sync: change.sync(),
            })
        }
        _ => Err(format!("the fuzz never posts {event:?}")),
    }
}

fn ensure(condition: bool, message: impl FnOnce() -> String) -> Result<(), String> {
    if condition { Ok(()) } else { Err(message()) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Value {
    revision: u64,
    charge: usize,
    sync: bool,
}

/// Latest values posted after one ordered event (or the start) and before the next.
#[derive(Default)]
struct Group {
    latest: BTreeMap<Slot, Value>,
    /// The ordered event that closes the group; `None` only for the last, open group.
    ordered: Option<u64>,
}

impl Group {
    fn bytes(&self) -> usize {
        self.latest.values().map(|value| value.charge).sum()
    }
}

/// Reference contents of the log. The open group is the tail; every other group is
/// sealed behind its ordered event.
struct Model {
    groups: VecDeque<Group>,
    capacity: usize,
    budgets: Budgets,
    idle: bool,
}

/// Counters the model derives, compared with the log's stored ones.
#[derive(Debug, PartialEq, Eq)]
struct Counters {
    ordered: usize,
    sealed_bytes: usize,
    tail_keys: usize,
    tail_bytes: usize,
}

impl Model {
    fn new(capacity: usize, budgets: Budgets) -> Self {
        Self {
            groups: VecDeque::from([Group::default()]),
            capacity,
            budgets,
            idle: false,
        }
    }

    fn tail(&self) -> Result<&Group, String> {
        self.groups
            .back()
            .ok_or_else(|| "model lost its open group".into())
    }

    fn counters(&self) -> Result<Counters, String> {
        let tail = self.tail()?;
        let all: usize = self.groups.iter().map(Group::bytes).sum();
        Ok(Counters {
            ordered: self
                .groups
                .iter()
                .filter(|group| group.ordered.is_some())
                .count(),
            sealed_bytes: all - tail.bytes(),
            tail_keys: tail.latest.len(),
            tail_bytes: tail.bytes(),
        })
    }

    fn is_empty(&self) -> bool {
        self.groups.len() == 1 && self.groups.iter().all(|group| group.latest.is_empty())
    }

    /// Admits or refuses an ordered post, as the bounds in the design's §3 require.
    fn post_ordered(&mut self, id: u64) -> Result<Result<(), Refusal>, String> {
        let counters = self.counters()?;
        if counters.ordered >= self.capacity {
            return Ok(Err(Refusal::Capacity));
        }
        if counters.sealed_bytes + counters.tail_bytes > self.budgets.sealed_bytes {
            return Ok(Err(Refusal::StateBudget));
        }
        let tail = self
            .groups
            .back_mut()
            .ok_or_else(|| "model lost its open group".to_owned())?;
        tail.ordered = Some(id);
        self.groups.push_back(Group::default());
        Ok(Ok(()))
    }

    /// Admits or refuses a latest post; an admitted one returns the value it replaced
    /// in place, if any. A replacement is a sync reply only if both values were.
    fn post_latest(
        &mut self,
        slot: Slot,
        value: Value,
    ) -> Result<Result<Option<Value>, Refusal>, String> {
        let budgets = self.budgets;
        let tail = self
            .groups
            .back_mut()
            .ok_or_else(|| "model lost its open group".to_owned())?;
        let bytes = tail.bytes();
        if let Some(old) = tail.latest.get(&slot).copied() {
            if bytes - old.charge + value.charge > budgets.tail_bytes {
                return Ok(Err(Refusal::TailBytes));
            }
            let sync = old.sync && value.sync;
            tail.latest.insert(slot, Value { sync, ..value });
            return Ok(Ok(Some(old)));
        }
        if tail.latest.len() >= budgets.tail_keys {
            return Ok(Err(Refusal::TailKeys));
        }
        if bytes + value.charge > budgets.tail_bytes {
            return Ok(Err(Refusal::TailBytes));
        }
        tail.latest.insert(slot, value);
        Ok(Ok(None))
    }

    /// Checks one real pop against the front group and removes what it delivered.
    fn pop(&mut self, popped: Option<Popped>) -> Result<(), String> {
        let front = self
            .groups
            .front_mut()
            .ok_or_else(|| "model lost its open group".to_owned())?;
        if front.latest.is_empty() {
            let Some(id) = front.ordered else {
                return ensure(popped.is_none(), || {
                    format!("popped {popped:?} from an empty log")
                });
            };
            ensure(popped == Some(Popped::Ordered(id)), || {
                format!("popped {popped:?}, but ordered {id} is next")
            })?;
            self.groups.pop_front();
            return Ok(());
        }
        let Some(Popped::Latest {
            slot,
            revision,
            sync,
        }) = popped
        else {
            return Err(format!(
                "popped {popped:?} while values {:?} precede it",
                front.latest
            ));
        };
        let held = front.latest.remove(&slot);
        ensure(
            held.map(|value| (value.revision, value.sync)) == Some((revision, sync)),
            || {
                format!(
                    "popped revision {revision} sync {sync} of {slot:?}, but the front group \
                     holds {held:?}"
                )
            },
        )
    }

    /// Removes every value of the nodes, on every channel, and returns them as
    /// (slot, revision), sorted.
    fn retire(&mut self, nodes: &[u64]) -> Vec<(Slot, u64)> {
        let mut removed = Vec::new();
        for group in &mut self.groups {
            group.latest.retain(|slot, value| {
                let retired = nodes.contains(&slot.node);
                if retired {
                    removed.push((*slot, value.revision));
                }
                !retired
            });
        }
        removed.sort_unstable();
        removed
    }
}

/// A latest post that was admitted: its key and the step it was posted at.
#[derive(Debug, Clone, Copy)]
struct Admitted {
    slot: Slot,
    step: usize,
}

/// A key's newest admitted value when some ordered event was posted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Posted {
    revision: u64,
    step: usize,
}

/// History-only checker for the normative delivery rules.
#[derive(Default)]
struct Rules {
    admitted: HashMap<u64, Admitted>,
    delivered: HashSet<u64>,
    newest_posted: BTreeMap<Slot, Posted>,
    newest_delivered: BTreeMap<Slot, u64>,
    last_retired: BTreeMap<u64, usize>,
    /// Admitted ordered events not yet popped, each with every key's value at its post.
    pending: VecDeque<(u64, BTreeMap<Slot, Posted>)>,
}

impl Rules {
    fn admit_ordered(&mut self, id: u64) {
        self.pending.push_back((id, self.newest_posted.clone()));
    }

    fn admit_latest(&mut self, slot: Slot, revision: u64, step: usize) {
        self.admitted.insert(revision, Admitted { slot, step });
        self.newest_posted.insert(slot, Posted { revision, step });
    }

    fn retire(&mut self, nodes: &[u64], step: usize) {
        for node in nodes {
            self.last_retired.insert(*node, step);
        }
    }

    /// Whether `node` was retired after the post at `step`; its value may then be gone.
    fn retired_since(&self, node: u64, step: usize) -> bool {
        self.last_retired
            .get(&node)
            .is_some_and(|retired| *retired > step)
    }

    fn pop(&mut self, popped: Popped) -> Result<(), String> {
        match popped {
            Popped::Ordered(id) => {
                let (expected, snapshot) = self
                    .pending
                    .pop_front()
                    .ok_or_else(|| format!("rule 1: ordered {id} popped but none is pending"))?;
                ensure(id == expected, || {
                    format!("rule 1: ordered {id} popped before {expected}")
                })?;
                for (slot, posted) in snapshot {
                    if self.retired_since(slot.node, posted.step) {
                        continue;
                    }
                    let seen = self.newest_delivered.get(&slot).copied();
                    ensure(seen == Some(posted.revision), || {
                        format!(
                            "rule 2: ordered {id} popped after {slot:?} revision {seen:?}, \
                             but it was posted at revision {}",
                            posted.revision
                        )
                    })?;
                }
                Ok(())
            }
            Popped::Latest { slot, revision, .. } => {
                let admitted = self
                    .admitted
                    .get(&revision)
                    .copied()
                    .ok_or_else(|| format!("revision {revision} popped but never admitted"))?;
                ensure(admitted.slot == slot, || {
                    format!(
                        "revision {revision} popped for {slot:?}, posted for {:?}",
                        admitted.slot
                    )
                })?;
                ensure(self.delivered.insert(revision), || {
                    format!("revision {revision} popped twice")
                })?;
                ensure(!self.retired_since(slot.node, admitted.step), || {
                    format!(
                        "revision {revision} popped after node {} was retired",
                        slot.node
                    )
                })?;
                let previous = self.newest_delivered.insert(slot, revision);
                ensure(previous.is_none_or(|previous| previous < revision), || {
                    format!("rule 4: {slot:?} revision {revision} popped after {previous:?}")
                })
            }
        }
    }

    /// Rules 1 and 3 once the log has drained.
    fn drained(&self) -> Result<(), String> {
        ensure(self.pending.is_empty(), || {
            format!(
                "rule 1: {} admitted ordered events never popped",
                self.pending.len()
            )
        })?;
        for (slot, posted) in &self.newest_posted {
            if self.retired_since(slot.node, posted.step) {
                continue;
            }
            let seen = self.newest_delivered.get(slot).copied();
            ensure(seen == Some(posted.revision), || {
                format!(
                    "rule 3: {slot:?} drained at {seen:?}, newest posted is {}",
                    posted.revision
                )
            })?;
        }
        Ok(())
    }
}

/// How often each interesting path was reached, so the run proves it covered them.
#[derive(Debug, Default)]
struct Coverage {
    refusals: BTreeMap<&'static str, usize>,
    replaced: usize,
    /// Replacements of a native change by a sync reply, which must stay a change.
    reply_kept_change: usize,
    retired_values: usize,
    parked: usize,
    parked_behind_tombstones: usize,
    ordered_popped: usize,
    text_popped: usize,
    value_popped: usize,
}

impl Coverage {
    fn refused(&mut self, refusal: Refusal) {
        let name = match refusal {
            Refusal::Capacity => "capacity",
            Refusal::StateBudget => "state budget",
            Refusal::TailKeys => "tail keys",
            Refusal::TailBytes => "tail bytes",
        };
        *self.refusals.entry(name).or_default() += 1;
    }
}

/// One sequence's log, its two oracles and the next ids to hand out.
struct Fuzz {
    log: EventLog,
    model: Model,
    rules: Rules,
    step: usize,
    next_id: u64,
}

impl Fuzz {
    fn new(rng: &mut Rng) -> Self {
        let capacity = rng.between(1, 6);
        // Small enough that every bound is reached: a few hundred bytes against payloads
        // of up to 600.
        let budgets = Budgets {
            sealed_bytes: ENTRY_OVERHEAD_BYTES * rng.between(1, 8) + rng.between(0, 400),
            tail_keys: rng.between(1, 9),
            tail_bytes: ENTRY_OVERHEAD_BYTES * rng.between(1, 6) + rng.between(0, 600),
        };
        Self {
            log: EventLog::with_budgets(capacity, budgets),
            model: Model::new(capacity, budgets),
            rules: Rules::default(),
            step: 0,
            next_id: 1,
        }
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn step(&mut self, rng: &mut Rng, coverage: &mut Coverage) -> TestResult {
        match rng.between(0, 99) {
            0..=39 => self.post_latest(rng, coverage)?,
            40..=59 => self.post_ordered(rng, coverage)?,
            60..=84 => {
                for _ in 0..rng.between(1, 3) {
                    self.pop(coverage)?;
                }
            }
            85..=91 => self.retire(rng, coverage)?,
            _ => self.park(coverage)?,
        }
        self.check()?;
        self.step += 1;
        Ok(())
    }

    /// Stored counters must equal the model's and the log must audit clean.
    fn check(&self) -> Result<(), String> {
        self.log
            .audit()
            .map_err(|error| format!("audit: {error}"))?;
        let usage = self.log.usage();
        let stored = Counters {
            ordered: usage.ordered,
            sealed_bytes: usage.sealed_bytes,
            tail_keys: usage.tail_keys,
            tail_bytes: usage.tail_bytes,
        };
        let expected = self.model.counters()?;
        ensure(stored == expected, || {
            format!("log counters {stored:?}, model {expected:?}")
        })
    }

    /// After a successful post the idle flag is consumed exactly as the model predicts.
    fn take_idle(&mut self) -> Result<(), String> {
        let idle = self.log.take_idle();
        ensure(idle == self.model.idle, || {
            format!("take_idle {idle}, model idle {}", self.model.idle)
        })?;
        self.model.idle = false;
        Ok(())
    }

    /// A refusal must be the predicted one and must leave the log exactly as it was.
    fn refused(
        &self,
        error: &Error,
        expected: Refusal,
        before: &(crate::log::Usage, Option<crate::log::Position>),
    ) -> Result<(), String> {
        ensure(refusal(error) == Some(expected), || {
            format!("refused with {error:?}, model expected {expected:?}")
        })?;
        let after = (self.log.usage(), self.log.seal_line());
        ensure(after == *before, || {
            format!("refusal changed {before:?} to {after:?}")
        })
    }

    fn post_ordered(&mut self, rng: &mut Rng, coverage: &mut Coverage) -> TestResult {
        let id = self.id();
        let event = ordered_event(rng.node(), id)?;
        let before = (self.log.usage(), self.log.seal_line());
        let expected = self.model.post_ordered(id)?;
        match (expected, self.log.post(event)) {
            (Ok(()), Ok(None)) => {
                self.rules.admit_ordered(id);
                self.take_idle()?;
            }
            (Err(expected), Err(error)) => {
                self.refused(&error, expected, &before)?;
                coverage.refused(expected);
            }
            (expected, actual) => {
                return Err(format!("ordered {id}: model {expected:?}, log {actual:?}").into());
            }
        }
        Ok(())
    }

    fn post_latest(&mut self, rng: &mut Rng, coverage: &mut Coverage) -> TestResult {
        let slot = Slot {
            node: rng.node(),
            stream: if rng.chance(50) {
                Stream::Text
            } else {
                Stream::Value
            },
        };
        let revision = self.id();
        let bytes = match (slot.stream, rng.between(0, 99)) {
            (Stream::Value, _) => 0,
            (Stream::Text, 0..=69) => rng.between(0, 15),
            (Stream::Text, 70..=94) => rng.between(16, 200),
            (Stream::Text, _) => rng.between(201, 600),
        };
        let value = Value {
            revision,
            charge: ENTRY_OVERHEAD_BYTES + bytes,
            sync: rng.chance(50),
        };
        let event = latest_event(slot, revision, bytes, value.sync)?;
        let before = (self.log.usage(), self.log.seal_line());
        let expected = self.model.post_latest(slot, value)?;
        match (expected, self.log.post(event)) {
            (Ok(replaced), Ok(displaced)) => {
                let displaced = displaced.as_ref().map(identify).transpose()?;
                let replaced = replaced.map(|old| Popped::Latest {
                    slot,
                    revision: old.revision,
                    sync: old.sync,
                });
                ensure(displaced == replaced, || {
                    format!("post displaced {displaced:?}, model replaced {replaced:?}")
                })?;
                if let Some(Popped::Latest { sync: false, .. }) = replaced
                    && value.sync
                {
                    coverage.reply_kept_change += 1;
                }
                if replaced.is_some() {
                    coverage.replaced += 1;
                }
                self.rules.admit_latest(slot, revision, self.step);
                self.take_idle()?;
            }
            (Err(expected), Err(error)) => {
                self.refused(&error, expected, &before)?;
                coverage.refused(expected);
            }
            (expected, actual) => {
                return Err(format!(
                    "value {revision} for {slot:?}: model {expected:?}, log {actual:?}"
                )
                .into());
            }
        }
        Ok(())
    }

    fn pop(&mut self, coverage: &mut Coverage) -> TestResult {
        let popped = self.log.pop().as_ref().map(identify).transpose()?;
        self.model.pop(popped)?;
        if let Some(popped) = popped {
            self.rules.pop(popped)?;
            match popped {
                Popped::Ordered(_) => coverage.ordered_popped += 1,
                Popped::Latest {
                    slot:
                        Slot {
                            stream: Stream::Text,
                            ..
                        },
                    ..
                } => coverage.text_popped += 1,
                Popped::Latest {
                    slot:
                        Slot {
                            stream: Stream::Value,
                            ..
                        },
                    ..
                } => coverage.value_popped += 1,
            }
        }
        Ok(())
    }

    fn retire(&mut self, rng: &mut Rng, coverage: &mut Coverage) -> TestResult {
        let mut nodes: Vec<u64> = (0..rng.between(1, 2)).map(|_| rng.node()).collect();
        if rng.chance(20) {
            nodes.push(UNKNOWN_NODE);
        }
        let ids: Vec<NodeId> = nodes
            .iter()
            .map(|node| NodeId::new(*node))
            .collect::<Result<_, _>>()?;
        let mut retired = self
            .log
            .retire(&ids)
            .iter()
            .map(|event| match identify(event)? {
                Popped::Latest { slot, revision, .. } => Ok((slot, revision)),
                Popped::Ordered(id) => Err(format!("retire removed ordered {id}")),
            })
            .collect::<Result<Vec<_>, String>>()?;
        retired.sort_unstable();
        let expected = self.model.retire(&nodes);
        ensure(retired == expected, || {
            format!("retire {nodes:?} removed {retired:?}, model {expected:?}")
        })?;
        coverage.retired_values += retired.len();
        self.rules.retire(&nodes, self.step);
        Ok(())
    }

    fn park(&mut self, coverage: &mut Coverage) -> TestResult {
        if self.log.park() {
            ensure(self.model.is_empty(), || {
                "parked with values pending".into()
            })?;
            self.model.idle = true;
            coverage.parked += 1;
            return Ok(());
        }
        if self.model.is_empty() {
            // Only tombstones are held: one pop discards them all, then parking succeeds.
            ensure(self.log.pop().is_none(), || {
                "tombstones popped as an event".into()
            })?;
            ensure(self.log.park(), || {
                "park refused after tombstones drained".into()
            })?;
            self.model.idle = true;
            coverage.parked_behind_tombstones += 1;
        }
        Ok(())
    }

    fn drain(&mut self, coverage: &mut Coverage) -> TestResult {
        loop {
            self.pop(coverage)?;
            self.check()?;
            if self.model.is_empty() {
                break;
            }
        }
        ensure(self.log.pop().is_none(), || {
            "log not empty after model drained".into()
        })?;
        self.rules.drained()?;
        Ok(())
    }
}

fn run_sequence(seed: u64, coverage: &mut Coverage) -> TestResult {
    let mut rng = Rng(seed);
    let mut fuzz = Fuzz::new(&mut rng);
    for _ in 0..STEPS {
        fuzz.step(&mut rng, coverage)
            .map_err(|error| format!("step {}: {error}", fuzz.step))?;
    }
    fuzz.drain(coverage)
        .map_err(|error| format!("final drain: {error}"))?;
    Ok(())
}

#[test]
fn seeded_model_fuzz_upholds_the_delivery_rules_and_budgets() -> TestResult {
    let mut coverage = Coverage::default();
    for seed in seeds() {
        run_sequence(seed, &mut coverage).map_err(|error| format!("seed {seed:#018x}: {error}"))?;
    }
    // Every refusal path, every replacement and both park outcomes must have been reached,
    // or the budgets above stopped exercising what they exist for.
    for name in ["capacity", "state budget", "tail keys", "tail bytes"] {
        let count = coverage.refusals.get(name).copied().unwrap_or(0);
        assert!(
            count > 100,
            "{name} refused only {count} times: {coverage:?}"
        );
    }
    assert!(coverage.replaced > 1_000, "{coverage:?}");
    assert!(coverage.retired_values > 1_000, "{coverage:?}");
    assert!(coverage.parked > 1_000, "{coverage:?}");
    assert!(coverage.parked_behind_tombstones > 10, "{coverage:?}");
    assert!(coverage.reply_kept_change > 1_000, "{coverage:?}");
    assert!(coverage.ordered_popped > 10_000, "{coverage:?}");
    assert!(coverage.text_popped > 5_000, "{coverage:?}");
    assert!(coverage.value_popped > 5_000, "{coverage:?}");
    Ok(())
}

// The oracles must reject what they exist to catch; otherwise a passing fuzz proves nothing.

const TEXT: Slot = Slot {
    node: 1,
    stream: Stream::Text,
};

const SLIDER: Slot = Slot {
    node: 1,
    stream: Stream::Value,
};

fn latest(slot: Slot, revision: u64) -> Popped {
    Popped::Latest {
        slot,
        revision,
        sync: false,
    }
}

#[test]
fn rules_reject_an_ordered_event_that_overtakes_the_value_before_it() {
    for slot in [TEXT, SLIDER] {
        let mut rules = Rules::default();
        rules.admit_latest(slot, 1, 0);
        rules.admit_ordered(2);
        let verdict = rules.pop(Popped::Ordered(2));
        assert!(verdict.is_err_and(|message| message.starts_with("rule 2")));
    }
}

/// Rule 2 is per key: a node's delivered text does not stand in for its slider value.
#[test]
fn rules_track_the_two_channels_of_one_node_apart() -> Result<(), String> {
    let mut rules = Rules::default();
    rules.admit_latest(TEXT, 1, 0);
    rules.admit_latest(SLIDER, 2, 1);
    rules.admit_ordered(3);
    rules.pop(latest(TEXT, 1))?;
    assert!(
        rules
            .pop(Popped::Ordered(3))
            .is_err_and(|message| message.starts_with("rule 2"))
    );
    assert!(rules.pop(latest(TEXT, 2)).is_err());
    Ok(())
}

#[test]
fn rules_reject_reordered_ordered_events_and_stale_values() -> Result<(), String> {
    let mut rules = Rules::default();
    rules.admit_ordered(1);
    rules.admit_ordered(2);
    assert!(
        rules
            .pop(Popped::Ordered(2))
            .is_err_and(|message| message.starts_with("rule 1"))
    );

    for slot in [TEXT, SLIDER] {
        let mut rules = Rules::default();
        rules.admit_latest(slot, 1, 0);
        rules.admit_latest(slot, 2, 1);
        rules.pop(latest(slot, 2))?;
        assert!(
            rules
                .pop(latest(slot, 1))
                .is_err_and(|message| message.starts_with("rule 4"))
        );
    }
    Ok(())
}

#[test]
fn rules_reject_a_drain_that_misses_the_newest_value_unless_the_node_was_retired()
-> Result<(), String> {
    let mut rules = Rules::default();
    rules.admit_latest(SLIDER, 1, 0);
    rules.admit_latest(SLIDER, 2, 1);
    rules.pop(latest(SLIDER, 1))?;
    assert!(
        rules
            .drained()
            .is_err_and(|message| message.starts_with("rule 3"))
    );

    // Retiring the node excuses the missing value but forbids delivering it.
    rules.retire(&[1], 2);
    rules.drained()?;
    assert!(rules.pop(latest(SLIDER, 2)).is_err());
    Ok(())
}

#[test]
fn model_predicts_each_refusal_and_rejects_an_out_of_order_pop() -> Result<(), String> {
    let budgets = Budgets {
        sealed_bytes: ENTRY_OVERHEAD_BYTES,
        tail_keys: 1,
        tail_bytes: ENTRY_OVERHEAD_BYTES + 4,
    };
    let value = |revision, bytes| Value {
        revision,
        charge: ENTRY_OVERHEAD_BYTES + bytes,
        sync: false,
    };
    let other = Slot {
        node: 2,
        stream: Stream::Text,
    };
    let mut model = Model::new(1, budgets);
    assert_eq!(model.post_latest(TEXT, value(1, 0))?, Ok(None));
    assert_eq!(
        model.post_latest(other, value(2, 0))?,
        Err(Refusal::TailKeys)
    );
    // The same node's slider value is a second key.
    assert_eq!(
        model.post_latest(SLIDER, value(2, 0))?,
        Err(Refusal::TailKeys)
    );
    assert_eq!(
        model.post_latest(TEXT, value(3, 5))?,
        Err(Refusal::TailBytes)
    );
    assert_eq!(model.post_latest(TEXT, value(4, 4))?, Ok(Some(value(1, 0))));
    assert_eq!(model.post_ordered(5)?, Err(Refusal::StateBudget));
    assert_eq!(model.pop(Some(latest(TEXT, 4))), Ok(()));
    assert_eq!(model.post_ordered(6)?, Ok(()));
    assert_eq!(model.post_ordered(7)?, Err(Refusal::Capacity));
    assert_eq!(model.post_latest(TEXT, value(8, 0))?, Ok(None));
    assert!(model.pop(Some(latest(TEXT, 8))).is_err());
    Ok(())
}

/// The model keeps a native change when a reply replaces it, and only then: it accepts
/// the AND of the two flags and rejects the other flag.
#[test]
fn model_coalesces_sync_with_and() -> Result<(), String> {
    let value = |revision, sync| Value {
        revision,
        charge: ENTRY_OVERHEAD_BYTES,
        sync,
    };
    let survivor = |sync| Popped::Latest {
        slot: SLIDER,
        revision: 2,
        sync,
    };
    for older in [false, true] {
        for newer in [false, true] {
            let expected = older && newer;
            for (sync, accepted) in [(expected, true), (!expected, false)] {
                let mut model = Model::new(1, Budgets::DEFAULT);
                for (revision, flag) in [(1, older), (2, newer)] {
                    model
                        .post_latest(SLIDER, value(revision, flag))?
                        .map_err(|refusal| format!("{refusal:?}"))?;
                }
                assert_eq!(
                    model.pop(Some(survivor(sync))).is_ok(),
                    accepted,
                    "older {older}, newer {newer}, popped sync {sync}"
                );
            }
        }
    }
    Ok(())
}
