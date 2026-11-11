// Test vectors index locally bounded vectors and casts convert bounded test values.
#![allow(clippy::indexing_slicing, clippy::cast_possible_truncation)]
use super::*;
use crate::retained::list_logical::{LogicalRows, LogicalRowsError};

/// Deterministic splitmix64 stream, so every run replays the same declarations.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// Uniform in `[0, bound]`.
    fn through(&mut self, bound: u32) -> u32 {
        (self.next() % (u64::from(bound) + 1)) as u32
    }
}

fn steps() -> usize {
    SPAN_STEPS.with(std::cell::Cell::get)
}

fn node(position: u32) -> NodeId {
    NodeId::new(u64::from(position) + 2)
        .unwrap_or_else(|_| unreachable!("bounded test identities are valid"))
}

fn children(count: u32) -> impl Iterator<Item = NodeId> {
    (0..count).map(node)
}

fn run(start: u32, count: u32) -> ListRun {
    ListRun { start, count }
}

fn bind(count: u32, runs: &[ListRun]) -> Result<RunBinding, RunBindingError> {
    let mounted = runs.iter().map(|run| run.count).sum();
    RunBinding::new(count, runs, children(mounted))
}

/// Per logical row, the slot the concatenated runs give it: the naive model.
fn naive_slots(count: u32, runs: &[ListRun]) -> Vec<Option<u32>> {
    let mut slots = vec![None; count as usize];
    let mut next = 0;
    for run in runs {
        for row in run.start..run.start + run.count {
            slots[row as usize] = Some(next);
            next += 1;
        }
    }
    slots
}

/// Spans by grouping the naive per-row model.
fn naive_spans(slots: &[Option<u32>], first: u32, end: u32) -> Vec<RowSpan> {
    let mut spans = Vec::new();
    for row in first..end {
        match slots[row as usize] {
            Some(slot) => spans.push(RowSpan::Mounted {
                row: LogicalRow(row),
                slot: MountedSlot(slot),
            }),
            None => match spans.last_mut() {
                Some(RowSpan::Placeholder { count, .. }) => *count += 1,
                _ => spans.push(RowSpan::Placeholder {
                    first: LogicalRow(row),
                    count: 1,
                }),
            },
        }
    }
    spans
}

/// At most 16 ascending, disjoint, nonempty runs inside `count`, adjacent about a
/// quarter of the time.
fn random_runs(random: &mut Random, count: u32) -> Vec<ListRun> {
    let mut runs = Vec::new();
    let mut cursor = 0;
    let wanted = random.through(16);
    while runs.len() < wanted as usize && cursor < count {
        let gap = if random.through(3) == 0 {
            0
        } else {
            random.through((count / 8).max(1))
        };
        let length = 1 + random.through(count / 16);
        let Some(end) = (cursor + gap)
            .checked_add(length)
            .filter(|&end| end <= count)
        else {
            break;
        };
        runs.push(run(cursor + gap, length));
        cursor = end;
    }
    runs
}

fn check_against_naive(binding: &RunBinding, count: u32, runs: &[ListRun]) {
    let slots = naive_slots(count, runs);
    let mounted = runs.iter().map(|run| run.count).sum::<u32>();
    assert_eq!(binding.count(), count);
    assert_eq!(binding.mounted(), mounted);
    for (row, slot) in (0..).zip(&slots) {
        assert_eq!(
            binding.slot(LogicalRow(row)),
            slot.map(MountedSlot),
            "row {row}"
        );
        assert_eq!(binding.is_mounted(LogicalRow(row)), slot.is_some());
    }
    assert_eq!(binding.slot(LogicalRow(count)), None);
    assert_eq!(binding.slot(LogicalRow(u32::MAX)), None);
    let mut reverse = vec![None; mounted as usize];
    for (row, slot) in (0..).zip(&slots) {
        if let Some(slot) = slot {
            reverse[*slot as usize] = Some(LogicalRow(row));
        }
    }
    for (slot, row) in (0..).zip(&reverse) {
        assert_eq!(binding.row(MountedSlot(slot)), *row, "slot {slot}");
        assert_eq!(binding.node(MountedSlot(slot)), Some(node(slot)));
        let round = binding
            .row(MountedSlot(slot))
            .and_then(|row| binding.slot(row));
        assert_eq!(round, Some(MountedSlot(slot)));
    }
    assert_eq!(binding.row(MountedSlot(mounted)), None);
    assert_eq!(binding.node(MountedSlot(mounted)), None);
}

#[test]
fn one_run_binds_its_children_in_order() -> Result<(), RunBindingError> {
    let binding = bind(100, &[run(10, 5)])?;
    assert_eq!(binding.slot(LogicalRow(9)), None);
    assert_eq!(binding.slot(LogicalRow(10)), Some(MountedSlot(0)));
    assert_eq!(binding.slot(LogicalRow(14)), Some(MountedSlot(4)));
    assert_eq!(binding.slot(LogicalRow(15)), None);
    assert_eq!(binding.row(MountedSlot(3)), Some(LogicalRow(13)));
    assert_eq!(binding.node(MountedSlot(3)), Some(node(3)));
    check_against_naive(&binding, 100, &[run(10, 5)]);
    Ok(())
}

#[test]
fn several_runs_concatenate_in_core_order() -> Result<(), RunBindingError> {
    // A pinned focus row before the reservoir, then two adjacent runs.
    let runs = [run(2, 1), run(40, 3), run(43, 2), run(90, 10)];
    let binding = bind(100, &runs)?;
    assert_eq!(binding.slot(LogicalRow(2)), Some(MountedSlot(0)));
    assert_eq!(binding.slot(LogicalRow(40)), Some(MountedSlot(1)));
    assert_eq!(binding.slot(LogicalRow(43)), Some(MountedSlot(4)));
    assert_eq!(binding.slot(LogicalRow(99)), Some(MountedSlot(15)));
    assert_eq!(binding.row(MountedSlot(6)), Some(LogicalRow(90)));
    check_against_naive(&binding, 100, &runs);
    Ok(())
}

#[test]
fn empty_declarations_bind_nothing() -> Result<(), RunBindingError> {
    for count in [0, 1, 1_000_000] {
        let binding = bind(count, &[])?;
        assert_eq!(binding.mounted(), 0);
        assert_eq!(binding.slot(LogicalRow(0)), None);
        assert_eq!(binding.row(MountedSlot(0)), None);
        assert_eq!(binding.node(MountedSlot(0)), None);
    }
    Ok(())
}

#[test]
fn a_child_count_mismatch_is_a_typed_error() {
    for children_count in [0, 4, 6] {
        assert_eq!(
            RunBinding::new(100, &[run(10, 5)], children(children_count)).err(),
            Some(RunBindingError::ChildCount {
                runs: 5,
                children: children_count as usize,
            })
        );
    }
    assert_eq!(
        RunBinding::new(100, &[], children(1)).err(),
        Some(RunBindingError::ChildCount {
            runs: 0,
            children: 1
        })
    );
}

#[test]
fn invalid_runs_are_typed_errors_before_children_are_read() {
    let invalid = RunBindingError::InvalidRun { run: 1, count: 100 };
    for runs in [
        [run(0, 5), run(10, 0)],
        [run(0, 5), run(4, 2)],
        [run(10, 5), run(0, 2)],
        [run(0, 5), run(95, 6)],
        [run(0, 5), run(u32::MAX, 2)],
    ] {
        let mut read = 0;
        let counted = children(64).inspect(|_| read += 1);
        assert_eq!(RunBinding::new(100, &runs, counted).err(), Some(invalid));
        assert_eq!(read, 0);
    }
}

#[test]
fn random_bindings_round_trip_against_a_naive_reference() -> Result<(), RunBindingError> {
    let mut random = Random(0x5eed_c5a0);
    for _ in 0..2_000 {
        let count = random.through(3_000);
        let runs = random_runs(&mut random, count);
        assert!(runs.len() <= 16);
        let binding = bind(count, &runs)?;
        check_against_naive(&binding, count, &runs);
    }
    Ok(())
}

#[test]
fn spans_match_a_naive_per_row_reference() -> Result<(), LogicalRowsError> {
    let mut random = Random(0x5ba5_c5a1);
    let mut placeholders = 0;
    let mut edges_in_runs = 0;
    for _ in 0..2_000 {
        let count = random.through(600);
        let runs = random_runs(&mut random, count);
        let binding = bind(count, &runs)
            .unwrap_or_else(|error| unreachable!("random runs are valid: {error}"));
        let rows = LogicalRows::new(count, 10.0)?;
        let slots = naive_slots(count, &runs);
        for _ in 0..8 {
            let first = random.through(count);
            let end = first + random.through(count - first);
            let spans: Vec<_> = rows
                .spans(&binding, LogicalRow(first)..LogicalRow(end))?
                .collect();
            assert_eq!(
                spans,
                naive_spans(&slots, first, end),
                "{runs:?} {first}..{end}"
            );
            placeholders += spans
                .iter()
                .filter(|span| matches!(span, RowSpan::Placeholder { .. }))
                .count();
            let inside = |row: u32| slots.get(row as usize).is_some_and(Option::is_some);
            edges_in_runs += usize::from(inside(first)) + usize::from(end > 0 && inside(end - 1));
        }
    }
    // The stream exercised range edges inside runs as well as inside gaps.
    assert!(placeholders > 1_000 && edges_in_runs > 1_000);
    Ok(())
}

#[test]
fn spans_at_range_edges_split_runs_and_gaps() -> Result<(), LogicalRowsError> {
    let runs = [run(10, 5), run(15, 2), run(30, 3)];
    let binding = bind(40, &runs).unwrap_or_else(|error| unreachable!("valid runs: {error}"));
    let rows = LogicalRows::new(40, 10.0)?;
    let walk = |first: u32, end: u32| -> Result<Vec<RowSpan>, LogicalRowsError> {
        Ok(rows
            .spans(&binding, LogicalRow(first)..LogicalRow(end))?
            .collect())
    };
    let mounted = |row: u32, slot: u32| RowSpan::Mounted {
        row: LogicalRow(row),
        slot: MountedSlot(slot),
    };
    let placeholder = |first: u32, count: u32| RowSpan::Placeholder {
        first: LogicalRow(first),
        count,
    };
    // Starts inside a run, crosses an adjacent run, ends inside a gap.
    assert_eq!(
        walk(13, 20)?,
        vec![
            mounted(13, 3),
            mounted(14, 4),
            mounted(15, 5),
            mounted(16, 6),
            placeholder(17, 3)
        ]
    );
    // Starts inside a gap, ends inside a run.
    assert_eq!(walk(20, 31)?, vec![placeholder(20, 10), mounted(30, 7)]);
    // Entirely inside one gap, and empty ranges.
    assert_eq!(walk(34, 40)?, vec![placeholder(34, 6)]);
    assert_eq!(walk(0, 0)?, vec![]);
    assert_eq!(walk(12, 12)?, vec![]);
    assert_eq!(walk(40, 40)?, vec![]);
    Ok(())
}

#[test]
fn spans_reject_inverted_or_overlong_ranges() -> Result<(), LogicalRowsError> {
    let binding = bind(40, &[run(10, 5)]).unwrap_or_else(|error| unreachable!("{error}"));
    let rows = LogicalRows::new(40, 10.0)?;
    assert_eq!(
        rows.spans(&binding, LogicalRow(5)..LogicalRow(41)).err(),
        Some(LogicalRowsError::RangeOutOfRange {
            first: 5,
            end: 41,
            count: 40
        })
    );
    #[allow(clippy::reversed_empty_ranges)] // The inverted range is the input under test.
    let inverted = LogicalRow(6)..LogicalRow(5);
    assert_eq!(
        rows.spans(&binding, inverted).err(),
        Some(LogicalRowsError::RangeOutOfRange {
            first: 6,
            end: 5,
            count: 40
        })
    );
    Ok(())
}

#[test]
fn a_span_walk_over_a_million_rows_touches_runs_and_mounted_rows_only()
-> Result<(), LogicalRowsError> {
    const ROWS: u32 = 1_000_000;
    let binding = bind(ROWS, &[run(500_000, 50)]).unwrap_or_else(|error| unreachable!("{error}"));
    let rows = LogicalRows::new(ROWS, 24.0)?;
    let before = steps();
    let spans: Vec<_> = rows
        .spans(&binding, LogicalRow(0)..LogicalRow(ROWS))?
        .collect();
    let touched = steps() - before;
    assert_eq!(spans.len(), 52);
    assert_eq!(
        spans.first(),
        Some(&RowSpan::Placeholder {
            first: LogicalRow(0),
            count: 500_000
        })
    );
    assert_eq!(
        spans.last(),
        Some(&RowSpan::Placeholder {
            first: LogicalRow(500_050),
            count: 499_950
        })
    );
    // One step per item, plus the O(log R) search for the first run.
    assert!(touched <= 52 + 2, "touched {touched}");
    // A walk that starts deep inside a gap does no more.
    let before = steps();
    let tail = rows
        .spans(&binding, LogicalRow(700_000)..LogicalRow(ROWS))?
        .count();
    assert_eq!(tail, 1);
    assert!(steps() - before <= 1 + 2);
    Ok(())
}
