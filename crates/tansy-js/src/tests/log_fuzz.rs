//! Seeded model fuzz of the event log: design test #9.
//!
//! Two independent oracles watch every step. `Model` predicts what the log must hold and
//! when a budget must refuse; it keeps latest values as groups split by ordered events, a
//! shape unlike the log's chained positions. `Rules` sees only the full history of posts,
//! retires and pops, and checks the normative rules 1–5 of `docs/protocol.md`, Event
//! delivery, against it. Seeds are a fixed list, so every run walks the same sequences.

use super::TestResult;
use crate::log::{Budgets, EventLog};
use crate::{ENTRY_OVERHEAD_BYTES, Error, QueueFullReason, StateResource};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use tansy_core::editing::Utf16Offset;
use tansy_core::{Event, EventKind, Key, Modifiers, NodeId, TextChange, TextSelection};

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
        // The remainder is below `span`, which came from a usize, so it fits one.
        #[allow(clippy::cast_possible_truncation)]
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

/// What a popped event is, in the fuzz's own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Popped {
    /// An ordered event, named by the id in its key.
    Ordered(u64),
    /// A text value; revisions are unique across the whole sequence.
    Text { node: u64, revision: u64 },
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

fn text_event(node: u64, revision: u64, bytes: usize) -> Result<Event, Box<dyn std::error::Error>> {
    let caret = TextSelection {
        anchor: Utf16Offset(0),
        head: Utf16Offset(0),
    };
    Ok(Event {
        node: NodeId::new(node)?,
        kind: EventKind::ChangeText(TextChange::new("x".repeat(bytes), revision, caret, None)?),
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
        EventKind::ChangeText(change) => Ok(Popped::Text {
            node: event.node.get(),
            revision: change.revision(),
        }),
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
}

/// Latest values posted after one ordered event (or the start) and before the next.
#[derive(Default)]
struct Group {
    latest: BTreeMap<u64, Value>,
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

    /// Admits or refuses a latest post; an admitted one returns the revision it
    /// replaced in place, if any.
    fn post_latest(
        &mut self,
        node: u64,
        value: Value,
    ) -> Result<Result<Option<u64>, Refusal>, String> {
        let budgets = self.budgets;
        let tail = self
            .groups
            .back_mut()
            .ok_or_else(|| "model lost its open group".to_owned())?;
        let bytes = tail.bytes();
        if let Some(old) = tail.latest.get(&node).copied() {
            if bytes - old.charge + value.charge > budgets.tail_bytes {
                return Ok(Err(Refusal::TailBytes));
            }
            tail.latest.insert(node, value);
            return Ok(Ok(Some(old.revision)));
        }
        if tail.latest.len() >= budgets.tail_keys {
            return Ok(Err(Refusal::TailKeys));
        }
        if bytes + value.charge > budgets.tail_bytes {
            return Ok(Err(Refusal::TailBytes));
        }
        tail.latest.insert(node, value);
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
        let Some(Popped::Text { node, revision }) = popped else {
            return Err(format!(
                "popped {popped:?} while values {:?} precede it",
                front.latest
            ));
        };
        let held = front.latest.remove(&node);
        ensure(held.map(|value| value.revision) == Some(revision), || {
            format!("popped revision {revision} of node {node}, but the front group holds {held:?}")
        })
    }

    /// Removes every value of the nodes and returns them as (node, revision), sorted.
    fn retire(&mut self, nodes: &[u64]) -> Vec<(u64, u64)> {
        let mut removed = Vec::new();
        for group in &mut self.groups {
            for node in nodes {
                if let Some(value) = group.latest.remove(node) {
                    removed.push((*node, value.revision));
                }
            }
        }
        removed.sort_unstable();
        removed
    }
}

/// A text post that was admitted: its node and the step it was posted at.
#[derive(Debug, Clone, Copy)]
struct Admitted {
    node: u64,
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
    newest_posted: BTreeMap<u64, Posted>,
    newest_delivered: BTreeMap<u64, u64>,
    last_retired: BTreeMap<u64, usize>,
    /// Admitted ordered events not yet popped, each with every key's value at its post.
    pending: VecDeque<(u64, BTreeMap<u64, Posted>)>,
}

impl Rules {
    fn admit_ordered(&mut self, id: u64) {
        self.pending.push_back((id, self.newest_posted.clone()));
    }

    fn admit_text(&mut self, node: u64, revision: u64, step: usize) {
        self.admitted.insert(revision, Admitted { node, step });
        self.newest_posted.insert(node, Posted { revision, step });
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
                for (node, posted) in snapshot {
                    if self.retired_since(node, posted.step) {
                        continue;
                    }
                    let seen = self.newest_delivered.get(&node).copied();
                    ensure(seen == Some(posted.revision), || {
                        format!(
                            "rule 2: ordered {id} popped after node {node} revision {seen:?}, \
                             but it was posted at revision {}",
                            posted.revision
                        )
                    })?;
                }
                Ok(())
            }
            Popped::Text { node, revision } => {
                let admitted = self
                    .admitted
                    .get(&revision)
                    .copied()
                    .ok_or_else(|| format!("revision {revision} popped but never admitted"))?;
                ensure(admitted.node == node, || {
                    format!(
                        "revision {revision} popped for node {node}, posted for {}",
                        admitted.node
                    )
                })?;
                ensure(self.delivered.insert(revision), || {
                    format!("revision {revision} popped twice")
                })?;
                ensure(!self.retired_since(node, admitted.step), || {
                    format!("revision {revision} popped after node {node} was retired")
                })?;
                let previous = self.newest_delivered.insert(node, revision);
                ensure(previous.is_none_or(|previous| previous < revision), || {
                    format!("rule 4: node {node} revision {revision} popped after {previous:?}")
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
        for (node, posted) in &self.newest_posted {
            if self.retired_since(*node, posted.step) {
                continue;
            }
            let seen = self.newest_delivered.get(node).copied();
            ensure(seen == Some(posted.revision), || {
                format!(
                    "rule 3: node {node} drained at {seen:?}, newest posted is {}",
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
    retired_values: usize,
    parked: usize,
    parked_behind_tombstones: usize,
    ordered_popped: usize,
    text_popped: usize,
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
            0..=39 => self.post_text(rng, coverage)?,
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

    fn post_text(&mut self, rng: &mut Rng, coverage: &mut Coverage) -> TestResult {
        let node = rng.node();
        let revision = self.id();
        let bytes = match rng.between(0, 99) {
            0..=69 => rng.between(0, 15),
            70..=94 => rng.between(16, 200),
            _ => rng.between(201, 600),
        };
        let value = Value {
            revision,
            charge: ENTRY_OVERHEAD_BYTES + bytes,
        };
        let event = text_event(node, revision, bytes)?;
        let before = (self.log.usage(), self.log.seal_line());
        let expected = self.model.post_latest(node, value)?;
        match (expected, self.log.post(event)) {
            (Ok(replaced), Ok(displaced)) => {
                let displaced = displaced.as_ref().map(identify).transpose()?;
                let replaced = replaced.map(|revision| Popped::Text { node, revision });
                ensure(displaced == replaced, || {
                    format!("post displaced {displaced:?}, model replaced {replaced:?}")
                })?;
                if replaced.is_some() {
                    coverage.replaced += 1;
                }
                self.rules.admit_text(node, revision, self.step);
                self.take_idle()?;
            }
            (Err(expected), Err(error)) => {
                self.refused(&error, expected, &before)?;
                coverage.refused(expected);
            }
            (expected, actual) => {
                return Err(format!(
                    "text {revision} for node {node}: model {expected:?}, log {actual:?}"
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
                Popped::Text { .. } => coverage.text_popped += 1,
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
                Popped::Text { node, revision } => Ok((node, revision)),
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
    assert!(coverage.ordered_popped > 10_000, "{coverage:?}");
    assert!(coverage.text_popped > 10_000, "{coverage:?}");
    Ok(())
}

// The oracles must reject what they exist to catch; otherwise a passing fuzz proves nothing.

#[test]
fn rules_reject_an_ordered_event_that_overtakes_the_text_before_it() {
    let mut rules = Rules::default();
    rules.admit_text(1, 1, 0);
    rules.admit_ordered(2);
    let verdict = rules.pop(Popped::Ordered(2));
    assert!(verdict.is_err_and(|message| message.starts_with("rule 2")));
}

#[test]
fn rules_reject_reordered_ordered_events_and_stale_text() -> Result<(), String> {
    let mut rules = Rules::default();
    rules.admit_ordered(1);
    rules.admit_ordered(2);
    assert!(
        rules
            .pop(Popped::Ordered(2))
            .is_err_and(|message| message.starts_with("rule 1"))
    );

    let mut rules = Rules::default();
    rules.admit_text(1, 1, 0);
    rules.admit_text(1, 2, 1);
    rules.pop(Popped::Text {
        node: 1,
        revision: 2,
    })?;
    assert!(
        rules
            .pop(Popped::Text {
                node: 1,
                revision: 1
            })
            .is_err_and(|message| message.starts_with("rule 4"))
    );
    Ok(())
}

#[test]
fn rules_reject_a_drain_that_misses_the_newest_value_unless_the_node_was_retired()
-> Result<(), String> {
    let mut rules = Rules::default();
    rules.admit_text(1, 1, 0);
    rules.admit_text(1, 2, 1);
    rules.pop(Popped::Text {
        node: 1,
        revision: 1,
    })?;
    assert!(
        rules
            .drained()
            .is_err_and(|message| message.starts_with("rule 3"))
    );

    // Retiring the node excuses the missing value but forbids delivering it.
    rules.retire(&[1], 2);
    rules.drained()?;
    assert!(
        rules
            .pop(Popped::Text {
                node: 1,
                revision: 2
            })
            .is_err()
    );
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
    };
    let mut model = Model::new(1, budgets);
    assert_eq!(model.post_latest(1, value(1, 0))?, Ok(None));
    assert_eq!(model.post_latest(2, value(2, 0))?, Err(Refusal::TailKeys));
    assert_eq!(model.post_latest(1, value(3, 5))?, Err(Refusal::TailBytes));
    assert_eq!(model.post_latest(1, value(4, 4))?, Ok(Some(1)));
    assert_eq!(model.post_ordered(5)?, Err(Refusal::StateBudget));
    assert_eq!(
        model.pop(Some(Popped::Text {
            node: 1,
            revision: 4
        })),
        Ok(())
    );
    assert_eq!(model.post_ordered(6)?, Ok(()));
    assert_eq!(model.post_ordered(7)?, Err(Refusal::Capacity));
    assert_eq!(model.post_latest(1, value(8, 0))?, Ok(None));
    assert!(
        model
            .pop(Some(Popped::Text {
                node: 1,
                revision: 8
            }))
            .is_err()
    );
    Ok(())
}
