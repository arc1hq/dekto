// Test fixtures use bounded vector positions and exact binary fractions where possible.
#![allow(clippy::indexing_slicing)]
use super::*;
use tansy_core::MAX_MAGNITUDE;

#[derive(Clone, Debug)]
struct Row {
    key: RowKey,
    visible: bool,
    extent: f64,
    binding: Option<NodeId>,
}

fn key(value: u64) -> RowKey {
    RowKey(NodeId::new(value).unwrap_or_else(|_| unreachable!("nonzero fixture identity")))
}

fn rows(extents: &[f64]) -> Vec<Row> {
    extents
        .iter()
        .enumerate()
        .map(|(position, &extent)| Row {
            key: key(
                u64::try_from(position + 1).unwrap_or_else(|_| unreachable!("bounded fixture"))
            ),
            visible: true,
            extent,
            binding: None,
        })
        .collect()
}

fn index(rows: &[Row]) -> RowIndex {
    let mut index = RowIndex::build(rows.iter().map(|row| (row.key.0, row.visible)));
    for row in rows {
        assert!(index.set_extent(row.key.0, row.extent));
    }
    index
}

fn geometry() -> Geometry {
    Geometry {
        gap: 0.0,
        padding_start: 0.0,
        padding_end: 0.0,
        viewport: 5.0,
    }
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 1e-6, "{actual} != {expected}");
}

fn anchor(position: Position) -> Anchor {
    match position {
        Position::Row(anchor) => anchor,
        Position::Absolute(offset) => unreachable!("expected row, got absolute {offset}"),
    }
}

fn transition(
    old: &[Row],
    new: &[Row],
    before: Geometry,
    after: Geometry,
    offset: f64,
    change: Change,
) -> Restored {
    let old = index(old);
    let new = index(new);
    Position::capture(&old, before, offset).restore(&old, before, &new, after, change)
}

fn assert_position(result: &Restored, expected_key: u64, within: f64, offset: f64) {
    close(result.offset, offset);
    let actual = anchor(
        result
            .position
            .unwrap_or_else(|| unreachable!("list stays enabled")),
    );
    assert_eq!(actual.key, key(expected_key));
    close(actual.within_row_points, within);
}

#[test]
fn above_growth_shrink_and_estimate_correction_preserve_screen_position() {
    let old = rows(&[20.0, 20.0, 20.0, 100.0]);
    for extent in [3.25, 40.5, 20.0] {
        let mut new = old.clone();
        new[0].extent = extent;
        let result = transition(
            &old,
            &new,
            geometry(),
            geometry(),
            25.0,
            Change::GeometryOnly,
        );
        assert_position(&result, 2, 5.0, extent + 5.0);
    }
}

#[test]
fn anchor_growth_keeps_points_and_shrink_normalizes_exact_end() {
    let old = rows(&[20.0, 20.0, 100.0]);
    for (extent, shrank) in [(40.0, false), (12.0, true)] {
        let mut new = old.clone();
        new[1].extent = extent;
        assert_position(
            &transition(
                &old,
                &new,
                geometry(),
                geometry(),
                35.0,
                Change::GeometryOnly,
            ),
            if shrank { 3 } else { 2 },
            if shrank { 0.0 } else { 15.0 },
            if shrank { 32.0 } else { 35.0 },
        );
    }
    let mut new = old.clone();
    new[1].extent = 0.0;
    assert_position(
        &transition(
            &old,
            &new,
            geometry(),
            geometry(),
            25.0,
            Change::GeometryOnly,
        ),
        3,
        0.0,
        20.0,
    );
}

#[test]
fn edits_below_and_noop_leave_offset_unchanged() {
    let old = rows(&[20.0, 20.0, 100.0]);
    for extent in [1.0, 1000.0, 100.0] {
        let mut new = old.clone();
        new[2].extent = extent;
        assert_position(
            &transition(
                &old,
                &new,
                geometry(),
                geometry(),
                25.0,
                Change::GeometryOnly,
            ),
            2,
            5.0,
            25.0,
        );
    }
    // A rejected batch leaves the previously presented model intact.
    assert_position(
        &transition(&old, &old, geometry(), geometry(), 25.0, Change::Structural),
        2,
        5.0,
        25.0,
    );
}

#[test]
fn insert_delete_move_hide_unhide_above() {
    let old = rows(&[20.0, 20.0, 20.0, 100.0]);
    let mut inserted = old.clone();
    inserted.insert(
        0,
        Row {
            key: key(99),
            visible: true,
            extent: 7.5,
            binding: None,
        },
    );
    assert_position(
        &transition(
            &old,
            &inserted,
            geometry(),
            geometry(),
            45.0,
            Change::Structural,
        ),
        3,
        5.0,
        52.5,
    );
    let mut deleted = old.clone();
    deleted.remove(0);
    assert_position(
        &transition(
            &old,
            &deleted,
            geometry(),
            geometry(),
            45.0,
            Change::Structural,
        ),
        3,
        5.0,
        25.0,
    );
    let mut moved = old.clone();
    let first = moved.remove(0);
    moved.push(first);
    assert_position(
        &transition(
            &old,
            &moved,
            geometry(),
            geometry(),
            45.0,
            Change::Structural,
        ),
        3,
        5.0,
        25.0,
    );
    let mut hidden = old.clone();
    hidden[0].visible = false;
    assert_position(
        &transition(
            &old,
            &hidden,
            geometry(),
            geometry(),
            45.0,
            Change::GeometryOnly,
        ),
        3,
        5.0,
        25.0,
    );
    assert_position(
        &transition(
            &hidden,
            &old,
            geometry(),
            geometry(),
            25.0,
            Change::GeometryOnly,
        ),
        3,
        5.0,
        45.0,
    );
}

#[test]
fn atomic_changes_restore_once_against_final_geometry() {
    let old = rows(&[20.0, 20.0, 20.0, 100.0]);
    let mut new = old.clone();
    new[0].extent = 1.0;
    new[1].visible = false;
    new.insert(
        0,
        Row {
            key: key(88),
            visible: true,
            extent: 40.0,
            binding: None,
        },
    );
    new.swap(0, 1);
    assert_position(
        &transition(&old, &new, geometry(), geometry(), 45.0, Change::Structural),
        3,
        5.0,
        46.0,
    );
}

#[test]
fn deleted_hidden_successor_preserves_old_screen_coordinate_without_gap_bound() {
    let old = rows(&[30.0, 30.0, 30.0, 100.0]);
    let mut hidden = old.clone();
    hidden[1].visible = false;
    // Successor was 25 points below the leading edge; restoration preserves that.
    let result = transition(
        &old,
        &hidden,
        geometry(),
        geometry(),
        35.0,
        Change::GeometryOnly,
    );
    assert_position(&result, 1, 5.0, 5.0);
    let mut deleted = old.clone();
    deleted.remove(1);
    assert_position(
        &transition(
            &old,
            &deleted,
            geometry(),
            geometry(),
            35.0,
            Change::Structural,
        ),
        1,
        5.0,
        5.0,
    );
    // New order puts the old successor after a newly inserted row: old order wins.
    deleted.swap(1, 2);
    assert_position(
        &transition(
            &old,
            &deleted,
            geometry(),
            geometry(),
            35.0,
            Change::Structural,
        ),
        4,
        75.0,
        105.0,
    );
}

fn ordered(keys: &[u64]) -> Vec<Row> {
    keys.iter()
        .map(|&value| Row {
            key: key(value),
            visible: true,
            extent: 20.0,
            binding: None,
        })
        .collect()
}

fn stationary_flags(old: &[u64], new: &[u64]) -> Option<Vec<bool>> {
    match Stationary::compute(&index(&ordered(old)), &index(&ordered(new))) {
        Stationary::All => None,
        Stationary::Rows(rows) => Some(rows),
    }
}

#[test]
fn only_rows_outside_every_longest_kept_order_moved() {
    let old = [1, 2, 3, 4, 5, 6];
    // Inserting and removing rows moves none of the survivors.
    assert_eq!(stationary_flags(&old, &[7, 1, 2, 4, 5, 6, 8]), None);
    assert_eq!(stationary_flags(&old, &[]), None);
    assert_eq!(
        stationary_flags(&old, &[1, 2, 4, 5, 6, 3]),
        Some(vec![true, true, false, true, true, true])
    );
    // A removed row is not stationary even when others moved.
    assert_eq!(
        stationary_flags(&old, &[6, 2, 3, 4, 5]),
        Some(vec![false, true, true, true, true, false])
    );
    // Order cannot say which of two swapped rows moved, so neither did.
    assert_eq!(
        stationary_flags(&old, &[2, 1, 3, 4, 5, 6]),
        Some(vec![true; 6])
    );
    assert_eq!(
        stationary_flags(&old, &[6, 5, 4, 3, 2, 1]),
        Some(vec![true; 6])
    );
    assert_eq!(
        increasing_lengths([3, 1, 4, 2, 5].into_iter()),
        [1, 1, 2, 2, 3]
    );
}

#[test]
fn a_moved_anchor_falls_back_to_rows_that_stayed() {
    let old = ordered(&[1, 2, 3, 4, 5, 6]);
    // Anchor 3, 5 points in; row 4 is 15 points below the leading edge.
    let moved = ordered(&[1, 2, 4, 5, 6, 3]);
    let result = transition(
        &old,
        &moved,
        geometry(),
        geometry(),
        45.0,
        Change::Structural,
    );
    close(result.offset, 25.0);
    // Its successor moved as well, so row 5, 35 points down, holds its place.
    let longer = ordered(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let both = ordered(&[1, 2, 5, 6, 7, 8, 3, 4]);
    let result = transition(
        &longer,
        &both,
        geometry(),
        geometry(),
        45.0,
        Change::Structural,
    );
    close(result.offset, 5.0);
    // Without stationary successors, the nearest stationary predecessor is used:
    // row 2, 25 points above the edge, asks for 65, clamped to the end.
    let tail = ordered(&[3, 1, 2]);
    let result = transition(
        &ordered(&[1, 2, 3]),
        &tail,
        geometry(),
        geometry(),
        45.0,
        Change::Structural,
    );
    close(result.offset, 55.0);
}

#[test]
fn nearest_predecessor_fallback_and_bounds_clamp() {
    let old = rows(&[30.0, 30.0, 30.0]);
    let mut new = old.clone();
    new[2].visible = false;
    assert_position(
        &transition(
            &old,
            &new,
            geometry(),
            geometry(),
            65.0,
            Change::GeometryOnly,
        ),
        2,
        25.0,
        55.0,
    );
    new.remove(2);
    assert_position(
        &transition(&old, &new, geometry(), geometry(), 65.0, Change::Structural),
        2,
        25.0,
        55.0,
    );
}

#[test]
fn all_deleted_replaced_or_hidden_resets_start() {
    let old = rows(&[20.0, 30.0]);
    let mut replaced = rows(&[100.0]);
    replaced[0].key = key(99);
    let result = transition(
        &old,
        &replaced,
        geometry(),
        geometry(),
        25.0,
        Change::Structural,
    );
    assert_position(&result, 99, 0.0, 0.0);
    for new in [
        Vec::new(),
        old.iter()
            .cloned()
            .map(|mut row| {
                row.visible = false;
                row
            })
            .collect(),
    ] {
        let result = transition(&old, &new, geometry(), geometry(), 25.0, Change::Structural);
        close(result.offset, 0.0);
        assert_eq!(result.position, Some(Position::Absolute(0.0)));
    }
}

#[test]
fn gap_and_padding_capture_and_edit_bounds() {
    let old = rows(&[20.0, 20.0, 100.0]);
    let before = Geometry {
        gap: 10.0,
        padding_start: 12.0,
        padding_end: 30.0,
        ..geometry()
    };
    let source = index(&old);
    for (offset, expected, within) in [
        (3.0, 1, -9.0),
        (32.0, 2, -10.0),
        (37.0, 2, -5.0),
        (42.0, 2, 0.0),
        (62.0, 3, -10.0),
    ] {
        let captured = anchor(Position::capture(&source, before, offset));
        assert_eq!(captured.key, key(expected));
        close(captured.within_row_points, within);
    }
    let after = Geometry {
        gap: 2.0,
        padding_start: 4.0,
        ..before
    };
    assert_position(
        &transition(&old, &old, before, after, 37.0, Change::GeometryOnly),
        2,
        -2.0,
        24.0,
    );
    assert_position(
        &transition(&old, &old, before, after, 3.0, Change::GeometryOnly),
        1,
        -4.0,
        0.0,
    );
    let after = Geometry {
        gap: 20.0,
        padding_start: 22.0,
        ..before
    };
    assert_position(
        &transition(&old, &old, before, after, 47.0, Change::GeometryOnly),
        2,
        5.0,
        67.0,
    );
}

#[test]
fn trailing_padding_and_end_append_do_not_follow_tail() {
    let old = rows(&[20.0, 20.0]);
    let before = Geometry {
        padding_end: 30.0,
        ..geometry()
    };
    let after = Geometry {
        padding_end: 3.0,
        ..before
    };
    assert_position(
        &transition(&old, &old, before, after, 55.0, Change::GeometryOnly),
        2,
        18.0,
        38.0,
    );
    let mut new = old.clone();
    new.push(Row {
        key: key(3),
        visible: true,
        extent: 100.0,
        binding: None,
    });
    assert_position(
        &transition(&old, &new, geometry(), geometry(), 35.0, Change::Structural),
        2,
        15.0,
        35.0,
    );
    let same = transition(&old, &old, before, before, 55.0, Change::GeometryOnly);
    assert_position(&same, 2, 35.0, 55.0);
}

#[test]
fn zero_rows_exact_boundaries_and_short_content() {
    let model = rows(&[0.0, 20.0, 0.0, 20.0, 0.0]);
    let source = index(&model);
    assert_eq!(
        anchor(Position::capture(&source, geometry(), 20.0)).key,
        key(4)
    );
    let spaced = Geometry {
        gap: 5.0,
        ..geometry()
    };
    let captured = anchor(Position::capture(&source, spaced, 27.0));
    assert_eq!(captured.key, key(4));
    close(captured.within_row_points, -8.0);
    let zeros = index(&rows(&[0.0, 0.0, 0.0]));
    assert_eq!(
        Position::capture(&zeros, spaced, 7.0),
        Position::Absolute(5.0)
    );
    let short = Geometry {
        viewport: 100.0,
        ..geometry()
    };
    close(
        transition(
            &model,
            &model,
            geometry(),
            short,
            25.0,
            Change::GeometryOnly,
        )
        .offset,
        0.0,
    );
    let empty = index(&[]);
    assert_eq!(
        Position::capture(&empty, geometry(), 100.0),
        Position::Absolute(0.0)
    );
}

#[test]
fn cap_crossing_and_fractional_large_prefixes() {
    let old = rows(&[MAX_MAGNITUDE - 100.25, 70.125, 300.0]);
    let mut new = old.clone();
    new[0].extent += 40.0625;
    let result = transition(
        &old,
        &new,
        geometry(),
        geometry(),
        MAX_MAGNITUDE - 90.125,
        Change::GeometryOnly,
    );
    assert_position(&result, 2, 10.125, MAX_MAGNITUDE - 50.0625);
    new[0].extent = MAX_MAGNITUDE;
    close(
        transition(
            &old,
            &new,
            geometry(),
            geometry(),
            MAX_MAGNITUDE - 90.125,
            Change::GeometryOnly,
        )
        .offset,
        MAX_MAGNITUDE + 10.125,
    );
    let model = rows(&vec![1000.0 / 7.0; 50_000]);
    let source = index(&model);
    let offset = 49_990.0 * 1000.0 / 7.0 + 0.125;
    let captured = Position::capture(&source, geometry(), offset);
    let result = captured.restore(
        &source,
        geometry(),
        &source,
        geometry(),
        Change::GeometryOnly,
    );
    close(result.offset, offset);
    close(anchor(captured).within_row_points, 0.125);
}

#[test]
fn mode_axis_and_list_removal_reset() {
    let source = index(&rows(&[20.0, 100.0]));
    let original = Configuration {
        axis: ListAxis::Vertical,
        mode: Mode::Fixed,
    };
    assert!(reset(Some(original), Some(original), &source, geometry()).is_none());
    for config in [
        None,
        Some(Configuration {
            axis: ListAxis::Horizontal,
            ..original
        }),
        Some(Configuration {
            mode: Mode::Measured,
            ..original
        }),
    ] {
        let result = reset(Some(original), config, &source, geometry())
            .unwrap_or_else(|| unreachable!("configuration changed"));
        close(result.offset, 0.0);
        assert_eq!(result.position.is_some(), config.is_some());
    }
}

#[test]
fn logical_key_survives_missing_mounted_binding() {
    let mut model = rows(&[20.0, 30.0, 100.0]);
    model[1].binding = Some(key(99).0);
    let mut unmounted = model.clone();
    unmounted[1].binding = None;
    assert_position(
        &transition(
            &model,
            &unmounted,
            geometry(),
            geometry(),
            25.0,
            Change::GeometryOnly,
        ),
        2,
        5.0,
        25.0,
    );
    unmounted[1].binding = Some(key(100).0);
    close(
        index(&model).total(0.0, 0.0, 0.0),
        index(&unmounted).total(0.0, 0.0, 0.0),
    );
    assert_position(
        &transition(
            &model,
            &unmounted,
            geometry(),
            geometry(),
            25.0,
            Change::GeometryOnly,
        ),
        2,
        5.0,
        25.0,
    );
    unmounted.remove(1);
    assert_position(
        &transition(
            &model,
            &unmounted,
            geometry(),
            geometry(),
            25.0,
            Change::Structural,
        ),
        1,
        0.0,
        0.0,
    );
}

#[test]
fn newest_user_delta_wins_between_corrections_and_zero_viewport_retains_position() {
    let old = rows(&[20.0, 30.0, 100.0]);
    let mut current = old.clone();
    let mut offset = 25.0;
    for delta in [1.25, 0.625, -0.25, 0.125] {
        offset += delta;
        let mut next = current.clone();
        next[0].extent += 2.5;
        let result = transition(
            &current,
            &next,
            geometry(),
            geometry(),
            offset,
            Change::GeometryOnly,
        );
        close(result.offset, offset + 2.5);
        offset = result.offset;
        current = next;
    }
    let source = index(&current);
    let persistent = Position::capture(&source, geometry(), offset);
    // Hiding the viewport retains this value; no capture is requested until shown.
    let zero = Geometry {
        viewport: 0.0,
        ..geometry()
    };
    let result = persistent.restore(&source, geometry(), &source, zero, Change::GeometryOnly);
    assert_eq!(result.position, Some(persistent));
    close(result.offset, offset);
    let shown = persistent.restore(&source, zero, &source, geometry(), Change::GeometryOnly);
    close(shown.offset, offset);
    // Logical anchoring is independent of device scale; narrowing belongs to placement.
    for scale in [1.0, 1.25, 2.0] {
        let screen = (geometry().start(&source, key(2)) - offset) * scale;
        close(screen / scale, -anchor(persistent).within_row_points);
    }
}

// Reference geometry is a linear walk and never invokes any RowIndex query.
fn boxes(model: &[Row], geometry: Geometry) -> Vec<(RowKey, f64, f64)> {
    let mut start = geometry.padding_start;
    let mut output = Vec::new();
    for row in model.iter().filter(|row| row.visible) {
        output.push((row.key, start, start + row.extent));
        start += row.extent + geometry.gap;
    }
    output
}

fn reference_clamp(model: &[Row], geometry: Geometry, offset: f64) -> f64 {
    let boxes = boxes(model, geometry);
    let end = boxes.last().map_or(geometry.padding_start, |row| row.2);
    let total = (end + geometry.padding_end).min(MAX_MAGNITUDE);
    offset.max(0.0).min((total - geometry.viewport).max(0.0))
}

fn reference_capture(model: &[Row], geometry: Geometry, offset: f64) -> Position {
    let offset = reference_clamp(model, geometry, offset);
    let positive: Vec<_> = boxes(model, geometry)
        .into_iter()
        .filter(|row| row.2 > row.1)
        .collect();
    match positive
        .iter()
        .find(|row| row.2 > offset)
        .or_else(|| positive.last())
    {
        Some(&(key, start, _)) => Position::Row(Anchor {
            key,
            within_row_points: offset - start,
        }),
        None => Position::Absolute(offset),
    }
}

/// Per old row: whether it survives on some longest order-kept subsequence, by
/// quadratic dynamic programming rather than patience sorting.
fn reference_stationary(old: &[Row], new: &[Row]) -> Vec<bool> {
    let positions: Vec<Option<usize>> = old
        .iter()
        .map(|row| new.iter().position(|entry| entry.key == row.key))
        .collect();
    let longest_through = |index: usize, forward: bool| {
        let mut lengths = vec![0_usize; positions.len()];
        let order: Vec<usize> = if forward {
            (0..positions.len()).collect()
        } else {
            (0..positions.len()).rev().collect()
        };
        for &current in &order {
            let Some(value) = positions[current] else {
                continue;
            };
            let mut best = 0;
            for &earlier in order.iter().take_while(|&&earlier| earlier != current) {
                if let Some(other) = positions[earlier]
                    && ((forward && other < value) || (!forward && other > value))
                {
                    best = best.max(lengths[earlier]);
                }
            }
            lengths[current] = best + 1;
        }
        lengths[index]
    };
    let lengths: Vec<usize> = (0..positions.len())
        .map(|index| {
            if positions[index].is_some() {
                longest_through(index, true) + longest_through(index, false) - 1
            } else {
                0
            }
        })
        .collect();
    let longest = lengths.iter().copied().max().unwrap_or(0);
    lengths
        .iter()
        .map(|&length| length > 0 && length == longest)
        .collect()
}

fn reference_restore(
    old: &[Row],
    new: &[Row],
    before: Geometry,
    after: Geometry,
    offset: f64,
) -> (f64, Position) {
    let old_boxes = boxes(old, before);
    let new_boxes = boxes(new, after);
    let position = reference_capture(old, before, offset);
    let requested = match position {
        Position::Absolute(offset) => offset,
        Position::Row(anchor) => {
            let old_box = old_boxes
                .iter()
                .find(|row| row.0 == anchor.key)
                .unwrap_or_else(|| unreachable!("captured row exists"));
            let stationary = reference_stationary(old, new);
            let stayed = |key: RowKey| {
                old.iter()
                    .position(|row| row.key == key)
                    .is_some_and(|position| stationary[position])
            };
            if let Some(new_box) = new_boxes
                .iter()
                .find(|row| row.0 == anchor.key && stayed(row.0))
            {
                let within = anchor.within_row_points;
                let distance = if within < 0.0 {
                    let previous_end = new_boxes
                        .iter()
                        .take_while(|row| row.0 != anchor.key)
                        .filter(|row| row.2 > row.1)
                        .last()
                        .map_or(0.0, |row| row.2);
                    within.max(previous_end - new_box.1)
                } else if within < old_box.2 - old_box.1 {
                    within.min(new_box.2 - new_box.1)
                } else {
                    new_box.2 - new_box.1
                        + (within - (old_box.2 - old_box.1)).min(after.padding_end)
                };
                new_box.1 + distance
            } else {
                let anchor_position = old
                    .iter()
                    .position(|row| row.key == anchor.key)
                    .unwrap_or_else(|| unreachable!("captured identity"));
                let eligible = |row: &&Row| {
                    stayed(row.key)
                        && new_boxes
                            .iter()
                            .any(|entry| entry.0 == row.key && entry.2 > entry.1)
                };
                let fallback = old
                    .iter()
                    .skip(anchor_position + 1)
                    .find(eligible)
                    .or_else(|| old.iter().take(anchor_position).rev().find(eligible));
                fallback.map_or(0.0, |row| {
                    let old_start = old_boxes
                        .iter()
                        .find(|entry| entry.0 == row.key)
                        .map_or_else(
                            || {
                                // A previously hidden row still has its old prefix coordinate.
                                let prefix: Vec<_> = old
                                    .iter()
                                    .take_while(|entry| entry.key != row.key)
                                    .cloned()
                                    .collect();
                                let prefix_boxes = boxes(&prefix, before);
                                prefix_boxes
                                    .last()
                                    .map_or(before.padding_start, |entry| entry.2 + before.gap)
                            },
                            |entry| entry.1,
                        );
                    let new_start = new_boxes
                        .iter()
                        .find(|entry| entry.0 == row.key)
                        .unwrap_or_else(|| unreachable!("eligible fallback"))
                        .1;
                    new_start - (old_start - offset)
                })
            }
        }
    };
    let offset = reference_clamp(new, after, requested);
    (offset, reference_capture(new, after, offset))
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        u32::try_from(self.0 >> 32).unwrap_or_else(|_| unreachable!("upper 32 bits"))
    }

    fn position(&mut self, length: usize) -> usize {
        usize::try_from(self.next()).unwrap_or_else(|_| unreachable!("u32 fits usize")) % length
    }

    /// Binary fractions keep every prefix sum exact, so the sequential reference and
    /// the summary tree agree on which row an offset at a row end falls into.
    fn points(&mut self) -> f64 {
        f64::from(self.next() % 1000) / 8.0
    }
}

#[test]
fn seeded_atomic_mutation_stream_matches_naive_key_and_screen_offset() {
    let mut random = Random(0x8123_7712_1111_0913);
    let mut model = rows(&[20.0, 30.0, 40.0, 50.0, 60.0]);
    let mut before = geometry();
    let mut offset = 25.0;
    let mut identity = 100;
    for step in 0..4000 {
        let mut next = model.clone();
        let mut after = before;
        // Multiple edits form one atomic update, with no intermediate restore.
        for _ in 0..=random.position(5) {
            let position = random.position(next.len().max(1));
            match random.next() % 9 {
                0 => {
                    identity += 1;
                    next.insert(
                        position,
                        Row {
                            key: key(identity),
                            visible: true,
                            extent: random.points(),
                            binding: None,
                        },
                    );
                }
                1 if !next.is_empty() => {
                    next.remove(position);
                }
                2 if !next.is_empty() => next[position].visible = !next[position].visible,
                3 if !next.is_empty() => next[position].extent = random.points(),
                4 if !next.is_empty() => {
                    let other = random.position(next.len());
                    next.swap(position, other);
                }
                5 => after.gap = random.points() / 16.0,
                6 => after.padding_start = random.points(),
                7 => after.padding_end = random.points(),
                _ => after.viewport = random.points(),
            }
        }
        // Explicit user/navigation position always captures the newest presented geometry.
        offset = reference_clamp(&model, before, offset + random.points() - 65.0);
        let expected = reference_restore(&model, &next, before, after, offset);
        let result = transition(&model, &next, before, after, offset, Change::Structural);
        assert!(
            (result.offset - expected.0).abs() <= 1e-6,
            "step {step}: {result:?}, expected {expected:?}"
        );
        match (result.position, expected.1) {
            (Some(Position::Row(actual)), Position::Row(expected)) => {
                assert_eq!(actual.key, expected.key, "step {step}");
                // The row's screen-leading coordinate is -within.
                close(-actual.within_row_points, -expected.within_row_points);
            }
            (Some(Position::Absolute(actual)), Position::Absolute(expected)) => {
                close(actual, expected);
            }
            mismatch => unreachable!("step {step}: position mismatch {mismatch:?}"),
        }
        offset = result.offset;
        model = next;
        before = after;
    }
}

#[test]
fn shrink_to_zero_and_to_exact_end_with_gap_recanonicalize() {
    let old = rows(&[20.0, 20.0, 100.0]);
    let spaced = Geometry {
        gap: 10.0,
        ..geometry()
    };
    let mut new = old.clone();
    new[1].extent = 0.0;
    assert_position(
        &transition(&old, &new, spaced, spaced, 35.0, Change::GeometryOnly),
        3,
        -10.0,
        30.0,
    );
    new[1].extent = 5.0;
    assert_position(
        &transition(&old, &new, spaced, spaced, 45.0, Change::GeometryOnly),
        3,
        -10.0,
        35.0,
    );
}

#[test]
fn positive_neighbors_skip_long_hidden_zero_runs_in_both_directions() {
    let mut model = rows(&vec![0.0; 50_000]);
    model[0].extent = 10.0;
    model[49_999].extent = 20.0;
    for row in model.iter_mut().skip(1).take(20_000) {
        row.visible = false;
    }
    let source = index(&model);
    assert_eq!(
        source.positive_neighbor(key(25_000).0, false),
        Some(key(1).0)
    );
    assert_eq!(
        source.positive_neighbor(key(25_000).0, true),
        Some(key(50_000).0)
    );
    assert_eq!(source.positive_neighbor(key(1).0, false), None);
    assert_eq!(source.positive_neighbor(key(50_000).0, true), None);
    assert_eq!(source.last_positive(), Some(key(50_000).0));
    let source = index(&rows(&vec![0.0; 50_000]));
    assert_eq!(source.last_positive(), None);
    assert_eq!(source.positive_neighbor(key(25_000).0, true), None);
    assert_eq!(source.positive_neighbor(key(25_000).0, false), None);
}

#[test]
fn predecessor_fallback_preserves_screen_position_without_tail_clamping() {
    let old = rows(&[30.0, 30.0, 30.0]);
    let mut new = old.clone();
    new[2].visible = false;
    let padded = Geometry {
        padding_end: 100.0,
        ..geometry()
    };
    assert_position(
        &transition(&old, &new, padded, padded, 65.0, Change::GeometryOnly),
        2,
        35.0,
        65.0,
    );
    new.remove(2);
    new.push(Row {
        key: key(99),
        visible: true,
        extent: 200.0,
        binding: None,
    });
    // The new row cannot be a fallback: only old survivors qualify. The predecessor
    // stays at -35 points and the final canonical anchor happens to be the new row.
    assert_position(
        &transition(&old, &new, geometry(), geometry(), 65.0, Change::Structural),
        99,
        5.0,
        65.0,
    );
}

#[test]
fn empty_absolute_offset_is_clamped_then_recanonicalized_when_rows_arrive() {
    let empty = Vec::new();
    let padded = Geometry {
        padding_start: 50.0,
        padding_end: 50.0,
        ..geometry()
    };
    let result = transition(
        &empty,
        &rows(&[100.0]),
        padded,
        padded,
        40.0,
        Change::Structural,
    );
    assert_position(&result, 1, -10.0, 40.0);
    let source = index(&[]);
    let captured = Position::capture(&source, padded, 80.0);
    let reduced = Geometry {
        padding_start: 10.0,
        padding_end: 10.0,
        ..geometry()
    };
    let result = captured.restore(&source, padded, &source, reduced, Change::GeometryOnly);
    assert_eq!(result.position, Some(Position::Absolute(15.0)));
    close(result.offset, 15.0);
}

#[test]
fn suspended_viewport_retains_anchor_until_geometry_is_presented_again() {
    let old = rows(&[20.0, 30.0, 100.0]);
    let source = index(&old);
    let persistent = Position::capture(&source, geometry(), 25.0);
    let mut changed = old.clone();
    changed[0].extent = 40.0;
    let destination = index(&changed);
    // Hidden/zero viewports do not capture or normalize: the caller holds the same
    // position and last-presented index until it can present the corrected content.
    assert_eq!(anchor(persistent).key, key(2));
    close(anchor(persistent).within_row_points, 5.0);
    assert_position(
        &persistent.restore(
            &source,
            geometry(),
            &destination,
            geometry(),
            Change::GeometryOnly,
        ),
        2,
        5.0,
        45.0,
    );
}

// Windowed lists: the same anchoring over logical rows, carried through splices.

use super::super::list_logical::{LogicalRowsError, Splice};

fn logical_row(index: usize) -> LogicalRow {
    LogicalRow(u32::try_from(index).unwrap_or_else(|_| unreachable!("bounded fixture")))
}

/// A logical index holding the model: every row remembered at its extent, hidden
/// rows collapsed. Rows inserted later take `estimate`.
fn logical(model: &[Row], estimate: f64) -> Result<LogicalRows, LogicalRowsError> {
    let count = u32::try_from(model.len()).unwrap_or_else(|_| unreachable!("bounded fixture"));
    let mut index = LogicalRows::new(count, estimate)?;
    for (position, row) in model.iter().enumerate() {
        index.set_extent(logical_row(position), row.extent)?;
        index.set_collapsed(logical_row(position), !row.visible)?;
    }
    Ok(index)
}

/// What the commit's splices make of the model; inserted rows get fresh keys.
fn spliced_model(model: &[Row], splices: &[Splice], estimate: f64, identity: &mut u64) -> Vec<Row> {
    let mut next = model.to_vec();
    for splice in splices {
        let at = splice.at as usize;
        let inserted: Vec<Row> = (0..splice.insert)
            .map(|_| {
                *identity += 1;
                Row {
                    key: key(*identity),
                    visible: true,
                    extent: estimate,
                    binding: None,
                }
            })
            .collect();
        next.splice(at..at + splice.remove as usize, inserted);
    }
    next
}

struct LogicalTransition {
    old: LogicalRows,
    new: LogicalRows,
    map: SpliceMap,
}

impl LogicalTransition {
    /// `old` spliced into `new` through the real `LogicalRows::splice`.
    fn new(model: &[Row], estimate: f64, splices: &[Splice]) -> Result<Self, LogicalRowsError> {
        let old = logical(model, estimate)?;
        let map = old.splice_map(splices)?;
        let mut new = old.clone();
        new.splice(splices)?;
        Ok(Self { old, new, map })
    }

    fn restore(&self, before: Geometry, after: Geometry, offset: f64) -> Restored<LogicalRow> {
        Position::capture(&self.old, before, offset)
            .restore_spliced(&self.old, before, &self.new, after, &self.map)
    }
}

fn logical_anchor(result: &Restored<LogicalRow>) -> Anchor<LogicalRow> {
    match result.position {
        Some(Position::Row(anchor)) => anchor,
        other => unreachable!("expected a row anchor, got {other:?}"),
    }
}

fn assert_logical(result: &Restored<LogicalRow>, row: u32, within: f64, offset: f64) {
    close(result.offset, offset);
    let anchor = logical_anchor(result);
    assert_eq!(anchor.key, RowKey(LogicalRow(row)));
    close(anchor.within_row_points, within);
}

fn insert(at: u32, insert: u32) -> Splice {
    Splice {
        at,
        remove: 0,
        insert,
    }
}

fn remove(at: u32, remove: u32) -> Splice {
    Splice {
        at,
        remove,
        insert: 0,
    }
}

#[test]
fn logical_prepend_and_remove_above_keep_visible_content_still() -> Result<(), LogicalRowsError> {
    let model = rows(&[10.0, 30.0, 20.0, 20.0, 20.0, 20.0, 20.0, 20.0]);
    // Offset 65 is 5 points into row 3 (start 60).
    for estimate in [20.0, 7.25, 0.0] {
        let prepended = LogicalTransition::new(&model, estimate, &[insert(0, 3)])?;
        assert_logical(
            &prepended.restore(geometry(), geometry(), 65.0),
            6,
            5.0,
            65.0 + 3.0 * estimate,
        );
    }
    // Removing rows 0 and 1 above shifts by exactly their 40 points.
    let removed = LogicalTransition::new(&model, 20.0, &[remove(0, 2)])?;
    assert_logical(&removed.restore(geometry(), geometry(), 65.0), 1, 5.0, 25.0);
    // Moving row 0 below the anchor is a removal above plus an insertion below; the
    // moved row comes back unmeasured at the estimate.
    let moved = LogicalTransition::new(&model, 20.0, &[remove(0, 1), insert(5, 1)])?;
    assert_logical(&moved.restore(geometry(), geometry(), 65.0), 2, 5.0, 55.0);
    Ok(())
}

#[test]
fn logical_splices_below_the_anchor_change_nothing() -> Result<(), LogicalRowsError> {
    let model = rows(&[20.0; 10]);
    let spaced = Geometry {
        gap: 2.5,
        padding_start: 4.0,
        padding_end: 6.0,
        viewport: 5.0,
    };
    let base = LogicalTransition::new(&model, 20.0, &[])?;
    let expected = base.restore(spaced, spaced, 51.0);
    for splices in [
        vec![remove(3, 7)],
        vec![insert(3, 100)],
        vec![
            remove(4, 1),
            insert(6, 2),
            Splice {
                at: 9,
                remove: 2,
                insert: 1,
            },
        ],
    ] {
        let below = LogicalTransition::new(&model, 13.0, &splices)?;
        let result = below.restore(spaced, spaced, 51.0);
        assert_eq!(
            result.offset.to_bits(),
            expected.offset.to_bits(),
            "{splices:?}"
        );
        assert_eq!(result.position, expected.position, "{splices:?}");
    }
    // Row 2 (start 49 with padding and gaps) holds offset 51.
    assert_logical(&expected, 2, 2.0, 51.0);
    Ok(())
}

#[test]
fn a_removed_or_moved_logical_anchor_falls_back_to_surviving_rows() -> Result<(), LogicalRowsError>
{
    let model = rows(&[20.0; 10]);
    // Offset 45 is 5 points into row 2; row 3's leading edge is 15 points below it
    // and row 4's 35. Removing rows 2 and 3 keeps row 4 (now row 2, start 40) still.
    let successor = LogicalTransition::new(&model, 20.0, &[remove(2, 2)])?;
    assert_logical(
        &successor.restore(geometry(), geometry(), 45.0),
        0,
        5.0,
        5.0,
    );
    let successor = LogicalTransition::new(&model, 20.0, &[remove(2, 1)])?;
    assert_logical(
        &successor.restore(geometry(), geometry(), 45.0),
        1,
        5.0,
        25.0,
    );
    // Replacing the anchor: inserted rows are never fallbacks, so old row 3 (now
    // row 4) keeps its screen position.
    let replaced = LogicalTransition::new(
        &model,
        20.0,
        &[Splice {
            at: 2,
            remove: 1,
            insert: 2,
        }],
    )?;
    let result = replaced.restore(geometry(), geometry(), 45.0);
    close(result.offset, 65.0);
    // An insertion touching the removal, from a second splice, is stepped over too.
    let touching = LogicalTransition::new(&model, 20.0, &[remove(2, 1), insert(2, 2)])?;
    close(touching.restore(geometry(), geometry(), 45.0).offset, 65.0);
    // Moving the anchor row down counts as removing it, as in v17: the next row
    // stays still instead of the viewport following the moved row.
    let moved = LogicalTransition::new(&model, 20.0, &[remove(2, 1), insert(7, 1)])?;
    close(moved.restore(geometry(), geometry(), 45.0).offset, 25.0);
    // A collapsed successor is skipped for the next positive survivor: old row 4,
    // now row 3 at 40 because collapsed row 2 takes no space.
    let mut collapsed = LogicalTransition::new(&model, 20.0, &[remove(2, 1)])?;
    collapsed.new.set_collapsed(LogicalRow(2), true)?;
    close(collapsed.restore(geometry(), geometry(), 45.0).offset, 5.0);
    // When the walk past a collapsed successor lands on inserted rows, it steps over
    // them to old row 4, now row 5 at 80 behind two inserted rows.
    let mut inserted = LogicalTransition::new(&model, 20.0, &[remove(2, 1), insert(3, 2)])?;
    inserted.new.set_collapsed(LogicalRow(2), true)?;
    close(inserted.restore(geometry(), geometry(), 45.0).offset, 45.0);
    Ok(())
}

#[test]
fn a_removed_logical_tail_anchor_falls_back_to_its_predecessor() -> Result<(), LogicalRowsError> {
    let model = rows(&[20.0; 10]);
    let padded = Geometry {
        padding_end: 100.0,
        ..geometry()
    };
    // Offset 165 is 5 points into row 8; row 7 starts 25 points above the screen.
    let tail = LogicalTransition::new(&model, 20.0, &[remove(8, 2)])?;
    let result = tail.restore(padded, padded, 165.0);
    close(result.offset, 165.0);
    assert_eq!(logical_anchor(&result).key, RowKey(LogicalRow(7)));
    // Surviving rows after the anchor that take no space do not count: the walk
    // goes back to the predecessor.
    let mut hidden_after = LogicalTransition::new(&model, 20.0, &[remove(8, 1)])?;
    hidden_after.new.set_collapsed(LogicalRow(8), true)?;
    close(hidden_after.restore(padded, padded, 165.0).offset, 165.0);
    // Inserted rows past the end are not successors either.
    let replaced_tail = LogicalTransition::new(
        &model,
        20.0,
        &[Splice {
            at: 8,
            remove: 2,
            insert: 4,
        }],
    )?;
    close(replaced_tail.restore(padded, padded, 165.0).offset, 165.0);
    Ok(())
}

#[test]
fn removing_every_logical_row_resets_to_the_start() -> Result<(), LogicalRowsError> {
    let model = rows(&[20.0; 6]);
    let emptied = LogicalTransition::new(&model, 20.0, &[remove(0, 6)])?;
    let result = emptied.restore(geometry(), geometry(), 45.0);
    close(result.offset, 0.0);
    assert_eq!(result.position, Some(Position::Absolute(0.0)));
    // Replacing every row leaves no survivor to keep still either.
    let replaced = LogicalTransition::new(
        &model,
        20.0,
        &[Splice {
            at: 0,
            remove: 6,
            insert: 9,
        }],
    )?;
    let result = replaced.restore(geometry(), geometry(), 45.0);
    close(result.offset, 0.0);
    assert_logical(&result, 0, 0.0, 0.0);
    // An empty list captures absolutely and stays at zero when rows arrive.
    let arriving = LogicalTransition::new(&[], 20.0, &[insert(0, 5)])?;
    let result = arriving.restore(geometry(), geometry(), 30.0);
    assert_logical(&result, 0, 0.0, 0.0);
    Ok(())
}

#[test]
fn a_logical_list_at_its_start_stays_at_its_start() -> Result<(), LogicalRowsError> {
    let model = rows(&[20.0; 6]);
    let padded = Geometry {
        padding_start: 8.0,
        gap: 2.0,
        ..geometry()
    };
    for geometry in [geometry(), padded] {
        let prepended = LogicalTransition::new(&model, 20.0, &[insert(0, 3)])?;
        let result = prepended.restore(geometry, geometry, 0.0);
        assert_eq!(result.offset.to_bits(), 0.0_f64.to_bits());
        // The inserted rows are now at the top, and the recapture names them.
        assert_eq!(logical_anchor(&result).key, RowKey(LogicalRow(0)));
    }
    // One point away from the start, the anchor holds the content still instead.
    let prepended = LogicalTransition::new(&model, 20.0, &[insert(0, 3)])?;
    assert_logical(
        &prepended.restore(geometry(), geometry(), 1.0),
        3,
        1.0,
        61.0,
    );
    Ok(())
}

#[test]
fn logical_mixed_commits_restore_once_like_mounted_rows() -> Result<(), LogicalRowsError> {
    // Above, at and below the anchor in one commit: remove 1 above, insert 2 above,
    // grow nothing, delete below. Offset 105 is 5 points into row 5 (start 100).
    let model = rows(&[20.0; 12]);
    let splices = [
        remove(1, 1),
        insert(2, 2),
        Splice {
            at: 8,
            remove: 3,
            insert: 1,
        },
    ];
    let transition = LogicalTransition::new(&model, 10.0, &splices)?;
    assert_logical(
        &transition.restore(geometry(), geometry(), 105.0),
        6,
        5.0,
        105.0,
    );
    Ok(())
}

/// One random windowed commit: presented rows, the commit's splices, then
/// visibility and extent edits of the spliced rows in the same batch.
struct Commit {
    model: Vec<Row>,
    next: Vec<Row>,
    transition: LogicalTransition,
    splices: Vec<Splice>,
}

fn random_rows(random: &mut Random, identity: &mut u64) -> Vec<Row> {
    (0..random.position(24))
        .map(|_| {
            *identity += 1;
            Row {
                key: key(*identity),
                visible: !random.next().is_multiple_of(5),
                extent: if random.next().is_multiple_of(6) {
                    0.0
                } else {
                    random.points()
                },
                binding: None,
            }
        })
        .collect()
}

/// Up to four ascending splices, often touching, in running coordinates.
fn random_logical_splices(random: &mut Random, count: usize) -> Vec<Splice> {
    let mut splices = Vec::new();
    let mut running = u32::try_from(count).unwrap_or_else(|_| unreachable!("bounded"));
    let mut cursor = 0;
    for _ in 0..random.position(5) {
        let at = cursor + random.next() % (running - cursor + 1).min(4);
        let remove = random.next() % (running - at + 1).min(4);
        let insert = random.next() % 3 + u32::from(remove == 0);
        splices.push(Splice { at, remove, insert });
        running = running - remove + insert;
        cursor = at + insert;
    }
    splices
}

fn random_commit(random: &mut Random, identity: &mut u64) -> Result<Commit, LogicalRowsError> {
    let model = random_rows(random, identity);
    let estimate = if random.next().is_multiple_of(5) {
        0.0
    } else {
        random.points()
    };
    let splices = random_logical_splices(random, model.len());
    let mut next = spliced_model(&model, &splices, estimate, identity);
    let mut transition = LogicalTransition::new(&model, estimate, &splices)?;
    for _ in 0..random.position(3) {
        if next.is_empty() {
            break;
        }
        let position = random.position(next.len());
        if random.next().is_multiple_of(2) {
            next[position].visible = !next[position].visible;
            transition
                .new
                .set_collapsed(logical_row(position), !next[position].visible)?;
        } else {
            next[position].extent = random.points();
            transition
                .new
                .set_extent(logical_row(position), next[position].extent)?;
        }
    }
    Ok(Commit {
        model,
        next,
        transition,
        splices,
    })
}

fn random_geometries(random: &mut Random) -> (Geometry, Geometry) {
    let before = Geometry {
        gap: random.points() / 16.0,
        padding_start: random.points() / 4.0,
        padding_end: random.points() / 4.0,
        viewport: random.points(),
    };
    let after = if random.next().is_multiple_of(2) {
        before
    } else {
        Geometry {
            gap: random.points() / 16.0,
            ..before
        }
    };
    (before, after)
}

/// Whether the presented offset was the list's start, which the logical restore keeps.
fn captured_at_start(rows: &LogicalRows, geometry: Geometry, offset: f64) -> bool {
    match Position::capture(rows, geometry, offset) {
        Position::Absolute(offset) => offset == 0.0,
        Position::Row(anchor) => {
            ListRows::start(rows, anchor.key.0, geometry.gap, geometry.padding_start)
                + anchor.within_row_points
                == 0.0
        }
    }
}

#[test]
fn seeded_logical_commits_match_the_naive_reference_and_mounted_rows()
-> Result<(), LogicalRowsError> {
    let mut random = Random(0x5911_ce00_7a11_4c04);
    let mut identity = 10_000;
    let (mut kept, mut fallbacks) = (0, 0);
    for step in 0..3000 {
        let commit = random_commit(&mut random, &mut identity)?;
        let (before, after) = random_geometries(&mut random);
        let offset = reference_clamp(&commit.model, before, random.points() * 4.0 - 20.0);
        let result = commit.transition.restore(before, after, offset);
        if captured_at_start(&commit.transition.old, before, offset) {
            assert_eq!(result.offset.to_bits(), 0.0_f64.to_bits(), "step {step}");
            continue;
        }
        if let Position::Row(anchor) = Position::capture(&commit.transition.old, before, offset) {
            match commit.transition.map.map_row(anchor.key.0) {
                Mapped::Kept(_) => kept += 1,
                Mapped::Removed { .. } => fallbacks += 1,
            }
        }
        // The mounted-list path over the same rows, keyed by identity.
        let (old, new) = (index(&commit.model), index(&commit.next));
        let mounted = Position::capture(&old, before, offset).restore(
            &old,
            before,
            &new,
            after,
            Change::Structural,
        );
        let (expected_offset, expected_position) =
            reference_restore(&commit.model, &commit.next, before, after, offset);
        assert!(
            (result.offset - expected_offset).abs() <= 1e-6,
            "step {step}: {result:?}, expected {expected_offset} via {:?}",
            commit.splices
        );
        assert_eq!(
            result.offset.to_bits(),
            mounted.offset.to_bits(),
            "step {step}"
        );
        match (result.position, expected_position, mounted.position) {
            (
                Some(Position::Row(actual)),
                Position::Row(expected),
                Some(Position::Row(mounted)),
            ) => {
                let row = usize::try_from(actual.key.0.0).unwrap_or_else(|_| unreachable!("u32"));
                assert_eq!(commit.next[row].key, expected.key, "step {step}");
                assert_eq!(mounted.key, expected.key, "step {step}");
                close(actual.within_row_points, expected.within_row_points);
            }
            (
                Some(Position::Absolute(actual)),
                Position::Absolute(expected),
                Some(Position::Absolute(_)),
            ) => close(actual, expected),
            mismatch => unreachable!("step {step}: position mismatch {mismatch:?}"),
        }
    }
    // The stream exercises both paths, not only one of them.
    assert!(
        kept > 500 && fallbacks > 200,
        "kept {kept}, fallbacks {fallbacks}"
    );
    Ok(())
}
