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
    shaped_transition(old, new, (before, after), offset, change, Shape::Flat)
}

fn shaped_transition(
    old: &[Row],
    new: &[Row],
    (before, after): (Geometry, Geometry),
    offset: f64,
    change: Change,
    shape: Shape,
) -> Restored {
    let old = index(old);
    let new = index(new);
    Position::capture(&old, before, offset).restore(&old, before, &new, after, change, shape)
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
fn all_replaced_keeps_offset_and_deleted_or_hidden_clamps_to_start() {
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
    assert_position(&result, 99, 25.0, 25.0);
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
        Shape::Flat,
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
    let result = persistent.restore(
        &source,
        geometry(),
        &source,
        zero,
        Change::GeometryOnly,
        Shape::Flat,
    );
    assert_eq!(result.position, Some(persistent));
    close(result.offset, offset);
    let shown = persistent.restore(
        &source,
        zero,
        &source,
        geometry(),
        Change::GeometryOnly,
        Shape::Flat,
    );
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
                fallback.map_or(old_box.1 + anchor.within_row_points, |row| {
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
    let result = captured.restore(
        &source,
        padded,
        &source,
        reduced,
        Change::GeometryOnly,
        Shape::Flat,
    );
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
            Shape::Flat,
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
        self.restore_shaped(before, after, offset, Shape::Flat)
    }

    fn restore_shaped(
        &self,
        before: Geometry,
        after: Geometry,
        offset: f64,
        shape: Shape,
    ) -> Restored<LogicalRow> {
        Position::capture(&self.old, before, offset)
            .restore_spliced(&self.old, before, &self.new, after, &self.map, shape)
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
fn an_outline_pins_the_row_before_a_removed_anchor_to_the_leading_edge()
-> Result<(), LogicalRowsError> {
    let model = rows(&[20.0; 10]);
    // Offset 45 is 5 points into row 2. Collapsing row 1 removes rows 2 and 3, so
    // row 1, 25 points above the leading edge, is pinned to it: offset 20.
    let collapse = LogicalTransition::new(&model, 20.0, &[remove(2, 2)])?;
    assert_logical(
        &collapse.restore_shaped(geometry(), geometry(), 45.0, Shape::Outline),
        1,
        0.0,
        20.0,
    );
    // A plain list keeps old row 4 (now row 2, at 40) 35 points below the edge.
    assert_logical(&collapse.restore(geometry(), geometry(), 45.0), 0, 5.0, 5.0);
    // Mounted rows, by identity: the same collapse removes keys 3 and 4.
    let mut collapsed = model.clone();
    collapsed.drain(2..4);
    let both = (geometry(), geometry());
    let outline = shaped_transition(
        &model,
        &collapsed,
        both,
        45.0,
        Change::Structural,
        Shape::Outline,
    );
    assert_position(&outline, 2, 0.0, 20.0);
    let flat = transition(
        &model,
        &collapsed,
        geometry(),
        geometry(),
        45.0,
        Change::Structural,
    );
    assert_position(&flat, 1, 5.0, 5.0);
    // Offset 65 is 5 points into row 3. Removing rows 3 and 4 with row 2 hidden
    // skips row 2 for row 1, pinned at 20; a plain list keeps old row 5 35 points
    // down, at offset 5.
    let mut hidden = LogicalTransition::new(&model, 20.0, &[remove(3, 2)])?;
    hidden.new.set_collapsed(LogicalRow(2), true)?;
    assert_logical(
        &hidden.restore_shaped(geometry(), geometry(), 65.0, Shape::Outline),
        1,
        0.0,
        20.0,
    );
    close(hidden.restore(geometry(), geometry(), 65.0).offset, 5.0);
    Ok(())
}

#[test]
fn an_outline_fallback_already_in_view_keeps_its_screen_start() -> Result<(), LogicalRowsError> {
    // A captured anchor is the row at the leading edge, so the row before it never
    // starts in view; a position whose anchor lies 30 points below the edge, as a
    // hand-built one can, shows the other half of the rule. Row 3 starts at 60, so
    // the offset is 30 and row 2 (at 40) starts 10 points into the viewport.
    let model = rows(&[20.0; 10]);
    let wide = Geometry {
        viewport: 50.0,
        ..geometry()
    };
    let below = Position::Row(Anchor {
        key: RowKey(LogicalRow(3)),
        within_row_points: -30.0,
    });
    // Removing rows 3 and 4 keeps row 2 10 points into the viewport: offset 30, not
    // the 40 that pinning it would give.
    let removed = LogicalTransition::new(&model, 20.0, &[remove(3, 2)])?;
    let outline = below.restore_spliced(
        &removed.old,
        wide,
        &removed.new,
        wide,
        &removed.map,
        Shape::Outline,
    );
    close(outline.offset, 30.0);
    // A plain list keeps old row 5 70 points down: offset -10, clamped to 0.
    let flat = below.restore_spliced(
        &removed.old,
        wide,
        &removed.new,
        wide,
        &removed.map,
        Shape::Flat,
    );
    close(flat.offset, 0.0);
    let mounted_below = Position::Row(Anchor {
        key: key(4),
        within_row_points: -30.0,
    });
    let mut collapsed = model.clone();
    collapsed.drain(3..5);
    let (old, new) = (index(&model), index(&collapsed));
    let mounted = mounted_below.restore(&old, wide, &new, wide, Change::Structural, Shape::Outline);
    close(mounted.offset, 30.0);
    Ok(())
}

#[test]
fn an_outline_without_a_surviving_row_before_a_removed_anchor_falls_back_as_a_plain_list()
-> Result<(), LogicalRowsError> {
    // With 100 points of leading padding, offset 145 is 5 points into row 2. Removing
    // rows 0 to 2 leaves no row before it, so old row 3 keeps its screen start 15:
    // offset 85, where pinning it would give 100.
    let model = rows(&[20.0; 10]);
    let padded = Geometry {
        padding_start: 100.0,
        ..geometry()
    };
    let deleted = LogicalTransition::new(&model, 20.0, &[remove(0, 3)])?;
    for shape in [Shape::Outline, Shape::Flat] {
        assert_logical(
            &deleted.restore_shaped(padded, padded, 145.0, shape),
            0,
            -15.0,
            85.0,
        );
        let mounted = shaped_transition(
            &model,
            &model[3..],
            (padded, padded),
            145.0,
            Change::Structural,
            shape,
        );
        close(mounted.offset, 85.0);
    }
    Ok(())
}

#[test]
fn an_outline_anchor_that_is_only_hidden_or_moved_falls_back_as_a_plain_list()
-> Result<(), LogicalRowsError> {
    // Offset 45 is 5 points into row 2; row 1 starts 25 above the edge, row 3 15
    // below it. Every case keeps row 3 still (offset 25); taking row 1 would give 20.
    let model = rows(&[20.0; 10]);
    let mut hidden = LogicalTransition::new(&model, 20.0, &[])?;
    hidden.new.set_collapsed(LogicalRow(2), true)?;
    let mut hidden_rows = model.clone();
    hidden_rows[2].visible = false;
    let moved = ordered(&[1, 2, 4, 5, 6, 7, 8, 9, 10, 3]);
    for shape in [Shape::Outline, Shape::Flat] {
        close(
            hidden
                .restore_shaped(geometry(), geometry(), 45.0, shape)
                .offset,
            25.0,
        );
        for change in [Change::GeometryOnly, Change::Structural] {
            let result = shaped_transition(
                &model,
                &hidden_rows,
                (geometry(), geometry()),
                45.0,
                change,
                shape,
            );
            close(result.offset, 25.0);
        }
        let result = shaped_transition(
            &ordered(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
            &moved,
            (geometry(), geometry()),
            45.0,
            Change::Structural,
            shape,
        );
        close(result.offset, 25.0);
    }
    Ok(())
}

#[test]
fn removing_every_logical_row_clamps_to_start_and_replacing_keeps_offset()
-> Result<(), LogicalRowsError> {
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
    assert_logical(&result, 2, 5.0, 45.0);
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
            Shape::Flat,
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

// In-place restores: a commit edits the rows it restores across (splices, estimate,
// collapses), and must restore exactly as the restore over a copy of the rows before
// it does.

/// Which branch of the restore a step took, so the stream proves it covers them all.
#[derive(Debug, Default)]
struct EditedTally {
    start: usize,
    absolute: usize,
    kept: usize,
    /// The fallback was found after the anchor, and how many of those had to step
    /// past a row the edits collapse.
    after: usize,
    stepped: usize,
    /// Fallbacks (either way) on a row that the edits make visible.
    unhidden: usize,
    before: usize,
    none: usize,
    /// Steps whose commit splices, and among them the branches they took.
    spliced: SplicedTally,
}

/// Branches of commits with splices.
#[derive(Debug, Default)]
struct SplicedTally {
    commits: usize,
    start: usize,
    absolute: usize,
    /// The anchor survived and stays visible.
    kept: usize,
    /// The anchor survived and an edit hides it.
    hidden: usize,
    /// A splice removed the anchor, or moved it (a removal plus an insertion).
    removed: usize,
    moved: usize,
    /// The nearest positive row next to the anchor was removed, so the fallback
    /// search jumped over a removed range.
    jumped: usize,
    after: usize,
    before: usize,
    unhidden: usize,
    none: usize,
    /// A splice removed the anchor and a positive row before it survives: the row
    /// an outline falls back to.
    preceded: usize,
}

impl EditedTally {
    fn add(&mut self, other: &Self) {
        self.start += other.start;
        self.absolute += other.absolute;
        self.kept += other.kept;
        self.after += other.after;
        self.stepped += other.stepped;
        self.unhidden += other.unhidden;
        self.before += other.before;
        self.none += other.none;
        let (mine, theirs) = (&mut self.spliced, &other.spliced);
        mine.commits += theirs.commits;
        mine.start += theirs.start;
        mine.absolute += theirs.absolute;
        mine.kept += theirs.kept;
        mine.hidden += theirs.hidden;
        mine.removed += theirs.removed;
        mine.moved += theirs.moved;
        mine.jumped += theirs.jumped;
        mine.after += theirs.after;
        mine.before += theirs.before;
        mine.unhidden += theirs.unhidden;
        mine.none += theirs.none;
        mine.preceded += theirs.preceded;
    }

    fn note(&mut self, rows: &LogicalRows, commit: &EditedCommit, offset: f64) -> EditedResult {
        let pending = rows.pending(&commit.map, &commit.collapses, commit.estimate)?;
        let spliced = commit.splices > 0;
        if spliced {
            self.spliced.commits += 1;
        }
        let row = match commit.position {
            _ if offset == 0.0 => {
                self.start += 1;
                self.spliced.start += usize::from(spliced);
                return Ok(());
            }
            Position::Absolute(_) => {
                self.absolute += 1;
                self.spliced.absolute += usize::from(spliced);
                return Ok(());
            }
            Position::Row(anchor) if pending.kept(anchor.key.0).is_some() => {
                self.kept += 1;
                self.spliced.kept += usize::from(spliced);
                return Ok(());
            }
            Position::Row(anchor) => anchor.key.0,
        };
        if spliced {
            match commit.map.map_row(row) {
                Mapped::Kept(_) => self.spliced.hidden += 1,
                Mapped::Removed { .. } if commit.moved => self.spliced.moved += 1,
                Mapped::Removed { .. } => self.spliced.removed += 1,
            }
            if matches!(commit.map.map_row(row), Mapped::Removed { .. })
                && pending.positive_survivor(row, false).is_some()
            {
                self.spliced.preceded += 1;
            }
        }
        let (found, after) = if let Some(found) = pending.positive_survivor(row, true) {
            (found, true)
        } else if let Some(found) = pending.positive_survivor(row, false) {
            (found, false)
        } else {
            self.none += 1;
            self.spliced.none += usize::from(spliced);
            return Ok(());
        };
        let neighbor = rows.positive_neighbor(row, after)?;
        if after {
            self.after += 1;
            self.spliced.after += usize::from(spliced);
            if neighbor != Some(found.old) {
                self.stepped += 1;
            }
        } else {
            self.before += 1;
            self.spliced.before += usize::from(spliced);
        }
        if neighbor
            .is_some_and(|neighbor| matches!(commit.map.map_row(neighbor), Mapped::Removed { .. }))
        {
            self.spliced.jumped += 1;
        }
        if !rows.row_info(found.old)?.visible {
            self.unhidden += 1;
            self.spliced.unhidden += usize::from(spliced);
        }
        Ok(())
    }
}

type EditedResult = Result<(), LogicalRowsError>;

/// One random commit of the in-place restore stream, before it applies.
struct EditedCommit {
    position: Position<LogicalRow>,
    splices: usize,
    map: SpliceMap,
    /// Whether a splice moved the anchor row: removed it and inserted rows elsewhere.
    moved: bool,
    collapses: Vec<(LogicalRow, bool)>,
    estimate: f64,
    shape: Shape,
}

/// One random hunk in old coordinates: remove `remove` rows at `at`, insert `insert`.
#[derive(Clone, Copy)]
struct Hunk {
    at: u32,
    remove: u32,
    insert: u32,
}

/// A commit's splices, in running coordinates, from up to four hunks around `anchor`
/// (an old row) and anywhere: inserts, removals and replacements near the anchor,
/// removals that take the anchor (sometimes to an end of the list), moves of a run
/// that holds the anchor, near it or far from it, and on small lists now and then a
/// replacement of every row. Returns the splices and whether a move took the anchor.
/// Removals leave at least `floor` rows, and inserts stop at `3 floor` rows.
fn random_splices(random: &mut Random, count: u32, anchor: u32, floor: u32) -> (Vec<Splice>, bool) {
    if count <= 4096 && random.next().is_multiple_of(48) {
        let splice = Splice {
            at: 0,
            remove: count,
            insert: floor * 2,
        };
        return (vec![splice], false);
    }
    let mut hunks = Vec::new();
    let mut moved = false;
    let mut budget = count.saturating_sub(floor);
    let grow = count < floor * 3;
    let size = |random: &mut Random| 1 + random.next() % 32;
    let take = |budget: &mut u32, rows: u32| {
        let rows = rows.min(*budget);
        *budget -= rows;
        rows
    };
    for _ in 0..=random.position(4) {
        let near = anchor
            .saturating_add(random.next() % 96)
            .saturating_sub(48)
            .min(count - 1);
        match random.next() % 8 {
            0 | 1 if grow => hunks.push(Hunk {
                at: near + random.next() % 2,
                remove: 0,
                insert: size(random),
            }),
            2 | 3 => {
                // Removes the anchor itself, and at times everything to one end of a
                // small list, or a few thousand rows of a large one.
                let reach = if count <= 4096 { count } else { 4096 };
                let (at, rows) = match random.next() % 4 {
                    0 => (anchor, (count - anchor).min(reach)),
                    1 => {
                        let rows = (anchor + 1).min(reach);
                        (anchor + 1 - rows, rows)
                    }
                    _ => {
                        let before = random.next() % 8;
                        let at = anchor.saturating_sub(before);
                        (at, (before + size(random)).min(count - at))
                    }
                };
                hunks.push(Hunk {
                    at,
                    remove: take(&mut budget, rows),
                    insert: 0,
                });
            }
            4 => {
                let (removal, insertion) = random_move(random, count, anchor, near);
                moved |= removal.at + removal.remove > anchor;
                hunks.extend([removal, insertion]);
            }
            5 => hunks.push(Hunk {
                at: near,
                remove: take(&mut budget, size(random).min(count - near)),
                insert: if grow { size(random) } else { 0 },
            }),
            _ => {
                let at = random.next() % count;
                hunks.push(Hunk {
                    at,
                    remove: take(&mut budget, size(random).min(count - at)),
                    insert: if grow { size(random) } else { 0 },
                });
            }
        }
    }
    (running_splices(hunks), moved)
}

/// A move of a run of rows, usually holding `anchor`, to `near` or anywhere: its
/// removal and its insertion, in old rows.
fn random_move(random: &mut Random, count: u32, anchor: u32, near: u32) -> (Hunk, Hunk) {
    let at = anchor.saturating_sub(random.next() % 4);
    let rows = (1 + random.next() % 8).min(count - at);
    let to = if random.next().is_multiple_of(2) {
        near
    } else {
        random.next() % count
    };
    let to = if (at..at + rows).contains(&to) {
        at + rows
    } else {
        to
    };
    (
        Hunk {
            at,
            remove: rows,
            insert: 0,
        },
        Hunk {
            at: to,
            remove: 0,
            insert: rows,
        },
    )
}

/// Splices in running coordinates from hunks in old ones, which must be ascending
/// and disjoint: a later overlapping hunk shrinks to start at the previous one's
/// end, and empty ones go.
fn running_splices(mut hunks: Vec<Hunk>) -> Vec<Splice> {
    hunks.sort_by_key(|hunk| (hunk.at, hunk.remove));
    let mut splices = Vec::new();
    let mut cursor = 0;
    let mut shift = 0_i64;
    for mut hunk in hunks {
        if hunk.at < cursor {
            hunk.remove = hunk.remove.saturating_sub(cursor - hunk.at);
            hunk.at = cursor;
        }
        if hunk.remove == 0 && hunk.insert == 0 {
            continue;
        }
        cursor = hunk.at + hunk.remove;
        let at = u32::try_from(i64::from(hunk.at) + shift)
            .unwrap_or_else(|_| unreachable!("running rows are nonnegative"));
        shift += i64::from(hunk.insert) - i64::from(hunk.remove);
        splices.push(Splice {
            at,
            remove: hunk.remove,
            insert: hunk.insert,
        });
    }
    splices
}

/// Extents whose f64 sums depend on their order (non-dyadic, tiny next to large,
/// zero), so a restore that derived old starts from new ones by deltas would not
/// match the snapshot restore bit for bit.
fn awkward_extent(random: &mut Random) -> f64 {
    match random.next() % 8 {
        0 => 0.0,
        1 => f64::from(random.next() % 1000) / 7.0,
        2 => 1e-3 * f64::from(random.next() % 97),
        3 => 4096.0 + f64::from(random.next() % 1000) / 3.0,
        _ => random.points(),
    }
}

/// A commit's collapse edits, ascending and distinct: mostly rows around `anchor`
/// (the anchor row itself half the time, and runs after and before it so fallbacks
/// step past several collapsed rows), some anywhere, and now and then everything
/// from the anchor to one end.
fn random_collapses(random: &mut Random, count: u32, anchor: u32) -> Vec<(LogicalRow, bool)> {
    let mut edits = std::collections::BTreeMap::new();
    let collapse_bias = random.next() % 4;
    let pick = |random: &mut Random| random.next() % 4 >= collapse_bias.min(2);
    if random.next().is_multiple_of(2) {
        edits.insert(anchor, true);
    }
    for _ in 0..random.position(24) {
        let distance = random.next() % 48;
        let row = if random.next().is_multiple_of(3) {
            anchor.saturating_sub(distance)
        } else {
            anchor.saturating_add(distance).min(count - 1)
        };
        let collapsed = pick(random);
        edits.insert(row, collapsed);
    }
    for _ in 0..random.position(4) {
        let collapsed = pick(random);
        edits.insert(random.next() % count, collapsed);
    }
    if count <= 4096 && random.next().is_multiple_of(16) {
        let rows = if random.next().is_multiple_of(2) {
            anchor..count
        } else {
            0..anchor + 1
        };
        for row in rows {
            edits.insert(row, true);
        }
    }
    edits
        .into_iter()
        .map(|(row, collapsed)| (LogicalRow(row), collapsed))
        .collect()
}

fn random_estimate(random: &mut Random) -> f64 {
    match random.next() % 6 {
        0 => 0.0,
        1 => f64::from(random.next() % 1000) / 7.0,
        _ => random.points(),
    }
}

/// Offset bits and anchor bits, so -0.0 and 0.0 differ.
fn restored_bits(restored: &Restored<LogicalRow>) -> (u64, Option<(Option<u32>, u64)>) {
    (
        restored.offset.to_bits(),
        restored.position.map(|position| match position {
            Position::Row(anchor) => (Some(anchor.key.0.0), anchor.within_row_points.to_bits()),
            Position::Absolute(offset) => (None, offset.to_bits()),
        }),
    )
}

/// One step's random geometry and offset (written to `offset`), measurements around
/// the viewport and far from it, an eviction now and then, and the commit's estimate.
fn edited_step(
    random: &mut Random,
    rows: &mut LogicalRows,
    offset: &mut f64,
    count: u32,
) -> Result<(Geometry, u32, f64), LogicalRowsError> {
    let geometry = Geometry {
        gap: [0.0, 4.0, 0.3][random.position(3)],
        padding_start: [0.0, 12.0, 1.0 / 3.0][random.position(3)],
        padding_end: [0.0, 8.0][random.position(2)],
        viewport: [0.0, 240.0, 600.0][random.position(3)],
    };
    let total_points = rows.total(geometry.gap, geometry.padding_start, geometry.padding_end);
    *offset = match random.next() % 10 {
        0 => 0.0,
        1 => total_points,
        2 => total_points * f64::from(random.next() % 1000) / 1000.0,
        _ => *offset + random.points() * 16.0 - 1000.0,
    };
    let viewport = rows
        .seek(*offset, geometry.gap, geometry.padding_start)
        .map_or(0, |row| row.0);
    // Measure a window around the viewport and a far one, so Dense chunks,
    // store growth and order-dependent sums accumulate; sometimes evict.
    let mut measured = std::collections::BTreeMap::new();
    for far in [viewport, random.next() % count] {
        let first = far.saturating_sub(random.next() % 64);
        for row in first..(first + random.next() % 96).min(count) {
            measured.insert(row, awkward_extent(random));
        }
    }
    let measured: Vec<(LogicalRow, f64)> = measured
        .into_iter()
        .map(|(row, extent)| (LogicalRow(row), extent))
        .collect();
    rows.set_extents(&measured)?;
    if random.next().is_multiple_of(8) {
        rows.enforce_cap(LogicalRow(viewport), 16 << random.position(10));
    }
    let estimate = if random.next().is_multiple_of(3) {
        random_estimate(random)
    } else {
        rows.estimate()
    };
    Ok((geometry, viewport, estimate))
}

/// The rows' state after `commit` as [`Position::restore_spliced`] sees it: the copy
/// it reads as the old rows, and a copy edited as the commit edits.
fn copied_restore(
    rows: &LogicalRows,
    geometry: Geometry,
    commit: &EditedCommit,
    splices: &[Splice],
) -> Result<(Restored<LogicalRow>, LogicalRows), LogicalRowsError> {
    let old = rows.clone();
    let mut new = rows.clone();
    new.splice(splices)?;
    new.set_estimate(commit.estimate)?;
    new.set_collapsed_many(commit.collapses.iter().copied())?;
    let restored =
        commit
            .position
            .restore_spliced(&old, geometry, &new, geometry, &commit.map, commit.shape);
    Ok((restored, new))
}

/// Where collapse edits of a commit cluster, in new rows: the anchor's new row, or
/// where its removal left a gap.
fn new_anchor(map: &SpliceMap, anchor: u32) -> u32 {
    match map.map_row(LogicalRow(anchor)) {
        Mapped::Kept(row) => row.0,
        Mapped::Removed { next, previous } => {
            next.or(previous).map_or(0, |survivor| survivor.new.0)
        }
    }
}

/// One random commit at `anchor` (an old row): two in five splice, with their
/// collapse edits and estimate in the same commit; the rest edit in place without
/// splices. Returns it with its splices.
fn random_edited_commit(
    random: &mut Random,
    rows: &LogicalRows,
    position: Position<LogicalRow>,
    anchor: u32,
    estimate: f64,
    (floor, shape): (u32, Shape),
) -> Result<(EditedCommit, Vec<Splice>), LogicalRowsError> {
    // Two commits in five splice, with their collapse edits and estimate in
    // the same commit; the rest edit in place without splices.
    let (splices, moved) = if random.position(5) < 2 {
        random_splices(random, rows.count(), anchor, floor)
    } else {
        (Vec::new(), false)
    };
    let map = rows.splice_map(&splices)?;
    let mut collapses = if random.next().is_multiple_of(4) {
        Vec::new()
    } else {
        random_collapses(random, map.new_count(), new_anchor(&map, anchor))
    };
    // A removed anchor's surviving neighbours, if hidden, are the nearest
    // rows an unhide can make the fallback, on either side.
    if let Mapped::Removed { next, previous } = map.map_row(LogicalRow(anchor)) {
        for survivor in [next, previous].into_iter().flatten() {
            if random.next().is_multiple_of(2) {
                let at = collapses.partition_point(|&(row, _)| row < survivor.new);
                if collapses
                    .get(at)
                    .is_some_and(|&(row, _)| row == survivor.new)
                {
                    collapses.remove(at);
                }
                collapses.insert(at, (survivor.new, false));
            }
        }
    }
    let commit = EditedCommit {
        position,
        splices: splices.len(),
        map,
        moved,
        collapses,
        estimate,
        shape,
    };
    Ok((commit, splices))
}

/// Runs `steps` random commits over `count` rows from `seed`, each restored in place
/// and over a copy, and checks both agree bit for bit. Returns what the stream did
/// and how many rows it ends with.
fn edited_stream(
    seed: u64,
    count: u32,
    steps: u32,
    shape: Shape,
) -> Result<(EditedTally, LogicalRows), LogicalRowsError> {
    let mut random = Random(seed);
    let mut rows = LogicalRows::new(count, 25.0)?;
    let mut tally = EditedTally::default();
    // Small lists may lose half their rows, so whole ends go; large ones stay
    // near their size.
    let floor = if count <= 4096 {
        count / 2
    } else {
        count - count / 8
    };
    let mut offset = 0.0;
    for step in 0..steps {
        let current = rows.count();
        let (geometry, viewport, estimate) =
            edited_step(&mut random, &mut rows, &mut offset, current)?;
        let position = Position::capture(&rows, geometry, offset);
        let anchor = match position {
            Position::Row(anchor) => anchor.key.0.0,
            Position::Absolute(_) => viewport,
        };
        let (commit, splices) = random_edited_commit(
            &mut random,
            &rows,
            position,
            anchor,
            estimate,
            (floor, shape),
        )?;
        let old_offset = match position {
            Position::Absolute(offset) => offset,
            Position::Row(anchor) => {
                ListRows::start(&rows, anchor.key.0, geometry.gap, geometry.padding_start)
                    + anchor.within_row_points
            }
        };
        tally.note(&rows, &commit, old_offset)?;
        let (expected, new) = copied_restore(&rows, geometry, &commit, &splices)?;
        let actual = position.restore_edited(
            &mut rows,
            geometry,
            &commit.map,
            &commit.collapses,
            estimate,
            shape,
        )?;
        assert_eq!(
            restored_bits(&actual),
            restored_bits(&expected),
            "count {count} step {step}: {actual:?} against {expected:?}"
        );
        assert_eq!(
            rows.total(geometry.gap, geometry.padding_start, geometry.padding_end)
                .to_bits(),
            new.total(geometry.gap, geometry.padding_start, geometry.padding_end)
                .to_bits()
        );
        assert_eq!(
            (rows.count(), rows.visible_count()),
            (new.count(), new.visible_count())
        );
        offset = actual.offset;
    }
    Ok((tally, rows))
}

#[test]
fn seeded_edited_restores_match_the_snapshot_restore_bit_for_bit() -> Result<(), LogicalRowsError> {
    let mut total = EditedTally::default();
    for (seed, count, steps) in [
        (0x00c1_8a11_0000_0200_u64, 200_u32, 2000),
        (0x00c1_8a11_0001_0000, 10_000, 1500),
        (0x00c1_8a11_0010_0000, 100_000, 800),
        (0x00c1_8a11_0100_0000, 1_000_000, 800),
    ] {
        let (tally, rows) = edited_stream(seed, count, steps, Shape::Flat)?;
        let spliced = &tally.spliced;
        assert!(
            tally.kept > 100
                && tally.after > 100
                && tally.before > 0
                && spliced.kept > 30
                && spliced.removed + spliced.moved > 20
                && spliced.after > 20,
            "count {count}: {tally:?}"
        );
        eprintln!("count {count} (ends at {}): {tally:?}", rows.count());
        total.add(&tally);
    }
    // The stream reaches every branch, at every size.
    let spliced = &total.spliced;
    assert!(
        total.start > 300
            && total.absolute > 0
            && total.kept > 1000
            && total.after > 600
            && total.stepped > 100
            && total.unhidden > 20
            && total.before > 20
            && total.none > 0,
        "{total:?}"
    );
    assert!(
        spliced.start > 0
            && spliced.kept > 0
            && spliced.hidden > 0
            && spliced.removed > 0
            && spliced.moved > 0
            && spliced.jumped > 0
            && spliced.after > 0
            && spliced.before > 0
            && spliced.unhidden > 0
            && spliced.none > 0,
        "{spliced:?}"
    );
    eprintln!("total: {total:?}");
    Ok(())
}

/// Restores an anchor 3 points into row 10 of 20 rows, some hidden first, across
/// one commit in place and over a copy; checks both agree bit for bit and returns
/// the fallback the pending edits chose. The estimate doubles in the commit and the
/// trailing padding is large, so a wrong fallback row moves the clamped offset.
fn spliced_fallback_case(
    hidden: &[u32],
    splices: &[Splice],
    collapses: &[(u32, bool)],
    shape: Shape,
) -> Result<Option<(u32, u32)>, LogicalRowsError> {
    let geometry = Geometry {
        gap: 0.0,
        padding_start: 0.0,
        padding_end: 1000.0,
        viewport: 30.0,
    };
    let mut rows = LogicalRows::new(20, 10.0)?;
    rows.set_extent(LogicalRow(3), 7.0)?;
    rows.set_collapsed_many(hidden.iter().map(|&row| (LogicalRow(row), true)))?;
    let offset = ListRows::start(&rows, LogicalRow(10), 0.0, 0.0) + 3.0;
    let position = Position::capture(&rows, geometry, offset);
    assert!(matches!(position, Position::Row(anchor) if anchor.key.0 == LogicalRow(10)));
    let commit = EditedCommit {
        position,
        splices: splices.len(),
        map: rows.splice_map(splices)?,
        moved: false,
        collapses: collapses
            .iter()
            .map(|&(row, collapsed)| (LogicalRow(row), collapsed))
            .collect(),
        estimate: 20.0,
        shape,
    };
    let pending = rows.pending(&commit.map, &commit.collapses, commit.estimate)?;
    assert_eq!(pending.kept(LogicalRow(10)), None);
    let fallback = Spliced::order(shape, &commit.map, LogicalRow(10), |after| {
        pending.positive_survivor(LogicalRow(10), after)
    })
    .map(|(survivor, _)| (survivor.old.0, survivor.new.0));
    let (expected, _) = copied_restore(&rows, geometry, &commit, splices)?;
    let actual = position.restore_edited(
        &mut rows,
        geometry,
        &commit.map,
        &commit.collapses,
        commit.estimate,
        shape,
    )?;
    assert_eq!(restored_bits(&actual), restored_bits(&expected));
    Ok(fallback)
}

#[test]
fn spliced_fallbacks_jump_removed_ranges_and_take_unhidden_survivors() -> EditedResult {
    let remove = |at, remove| Splice {
        at,
        remove,
        insert: 0,
    };
    // Removing the anchor and the two rows after it lands on the next survivor, not
    // one past it.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(10, 3)], &[], Shape::Flat)?,
        Some((13, 10))
    );
    // With every row from 8 on removed, the fallback is the survivor just before the
    // removed range.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(8, 12)], &[], Shape::Flat)?,
        Some((7, 7))
    );
    // A hidden survivor next to the removed range that the commit unhides is
    // nearer than any row its edits leave alone, on either side.
    assert_eq!(
        spliced_fallback_case(&[7], &[remove(8, 12)], &[(7, false)], Shape::Flat)?,
        Some((7, 7))
    );
    assert_eq!(
        spliced_fallback_case(&[13], &[remove(10, 3)], &[(10, false)], Shape::Flat)?,
        Some((13, 10))
    );
    // A moved anchor is removed; the rows it moved to are inserted and never count.
    // Here the moved rows land right after the next survivor (old 12, new 10), which
    // the commit hides, so the fallback passes them to old row 13.
    assert_eq!(
        spliced_fallback_case(
            &[],
            &[
                remove(10, 2),
                Splice {
                    at: 11,
                    remove: 0,
                    insert: 2,
                },
            ],
            &[(10, true)],
            Shape::Flat,
        )?,
        Some((13, 13))
    );
    // An anchor the commit hides, with rows inserted right after it, falls back to
    // the first survivor past them.
    assert_eq!(
        spliced_fallback_case(
            &[],
            &[Splice {
                at: 11,
                remove: 0,
                insert: 5,
            }],
            &[(10, true)],
            Shape::Flat,
        )?,
        Some((11, 16))
    );
    Ok(())
}

#[test]
fn outline_spliced_fallbacks_take_the_row_before_a_removed_anchor() -> EditedResult {
    let remove = |at, remove| Splice {
        at,
        remove,
        insert: 0,
    };
    // The row before the removed range, whatever survives after it.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(10, 3)], &[], Shape::Outline)?,
        Some((9, 9))
    );
    // A hidden row before it is passed for the next positive one, unless the commit
    // unhides it.
    assert_eq!(
        spliced_fallback_case(&[9], &[remove(10, 3)], &[], Shape::Outline)?,
        Some((8, 8))
    );
    assert_eq!(
        spliced_fallback_case(&[9], &[remove(10, 3)], &[(9, false)], Shape::Outline)?,
        Some((9, 9))
    );
    // Removing everything before the anchor too leaves the plain list's fallback.
    assert_eq!(
        spliced_fallback_case(&[], &[remove(0, 13)], &[], Shape::Outline)?,
        Some((13, 0))
    );
    // An anchor the commit only hides keeps the plain list's fallback.
    assert_eq!(
        spliced_fallback_case(&[], &[], &[(10, true)], Shape::Outline)?,
        Some((11, 11))
    );
    Ok(())
}

#[test]
fn seeded_outline_edited_restores_match_the_snapshot_restore_bit_for_bit() -> EditedResult {
    let mut preceded = 0;
    for (seed, count, steps) in [
        (0x00c1_8a11_0e00_0200_u64, 200_u32, 2000),
        (0x00c1_8a11_0e01_0000, 10_000, 1500),
    ] {
        let (tally, rows) = edited_stream(seed, count, steps, Shape::Outline)?;
        eprintln!("count {count} (ends at {}): {tally:?}", rows.count());
        preceded += tally.spliced.preceded;
    }
    // The outline order, not only the plain list's, decides many fallbacks.
    assert!(preceded > 200, "{preceded}");
    Ok(())
}

#[test]
fn no_survivor_keeps_offset_clamped_for_mounted_fixed_and_measured_rows() {
    for extents in [[20.0; 6], [10.0, 30.0, 15.0, 25.0, 18.0, 22.0]] {
        let old = rows(&extents);
        for shape in [Shape::Flat, Shape::Outline] {
            for (count, expected) in [(6, 45.0), (2, 35.0), (0, 0.0)] {
                let mut new = rows(&vec![20.0; count]);
                for (index, row) in new.iter_mut().enumerate() {
                    row.key = key(100
                        + u64::try_from(index).unwrap_or_else(|_| unreachable!("bounded fixture")));
                }
                let result = shaped_transition(
                    &old,
                    &new,
                    (geometry(), geometry()),
                    45.0,
                    Change::Structural,
                    shape,
                );
                close(result.offset, expected);
            }
        }
    }
}

#[test]
fn no_survivor_splices_keep_offset_for_fixed_and_estimated_rows() -> Result<(), LogicalRowsError> {
    for extents in [[20.0; 6], [10.0, 30.0, 15.0, 25.0, 18.0, 22.0]] {
        let model = rows(&extents);
        for shape in [Shape::Flat, Shape::Outline] {
            for (count, expected) in [(6, 45.0), (2, 35.0), (0, 0.0)] {
                // A reverse permutation arrives as the same full replacement splice
                // as all-new keys: moved rows are not surviving anchors.
                let transition = LogicalTransition::new(
                    &model,
                    20.0,
                    &[Splice {
                        at: 0,
                        remove: 6,
                        insert: count,
                    }],
                )?;
                let position = Position::capture(&transition.old, geometry(), 45.0);
                close(
                    transition
                        .restore_shaped(geometry(), geometry(), 45.0, shape)
                        .offset,
                    expected,
                );
                let mut edited = transition.old.clone();
                close(
                    position
                        .restore_edited(&mut edited, geometry(), &transition.map, &[], 20.0, shape)?
                        .offset,
                    expected,
                );
            }
        }
    }
    Ok(())
}
