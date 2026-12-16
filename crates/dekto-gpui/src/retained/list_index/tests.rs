use super::*;

/// Indices that no mode gives: a native list's rows start with the extent of its mode.
impl RowIndex {
    /// Builds counts in O(n) with zero extents, for model tests of visibility, which need no
    /// geometry.
    pub(in crate::retained) fn build(rows: impl Iterator<Item = (NodeId, bool)>) -> Self {
        Self::build_extents(rows.map(|(id, visible)| (id, visible, 0.0)))
    }

    /// Builds counts and validated finite, nonnegative extents in O(n).
    pub(in crate::retained) fn build_extents(
        rows: impl Iterator<Item = (NodeId, bool, f64)>,
    ) -> Self {
        let rows = rows.map(|(id, visible, extent)| Row::unknown(id, visible, extent));
        Self::build_rows(rows, true)
    }
}

fn id(position: usize) -> NodeId {
    NodeId::new(u64::try_from(position + 2).expect("bounded test value"))
        .expect("bounded test value")
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() <= 1e-6, "{actual} != {expected}");
}

fn verify(index: &RowIndex, rows: &[(NodeId, bool, f64)], gap: f64) {
    let mut count = 0;
    let mut extent = 0.0;
    let padding = 3.25;
    let mut positive = Vec::new();
    for (position, &(identity, visible, height)) in rows.iter().enumerate() {
        assert_eq!(index.prefix(position), count);
        assert_eq!(index.rank(identity), count);
        let start = padding + extent + count_points(count) * gap;
        close(index.start(identity, gap, padding), start);
        close(
            index.end(identity, gap, padding),
            start + if visible { height } else { 0.0 },
        );
        if visible {
            assert_eq!(index.select(count), Some(identity));
            count += 1;
            extent += height;
            if height > 0.0 {
                positive.push((identity, start, start + height));
            }
        }
    }
    assert_eq!(index.prefix(rows.len()), count);
    assert_eq!(index.len(), count);
    assert_eq!(index.select(count), None);
    close(
        index.total(gap, padding, 2.5),
        padding + 2.5 + extent + count_points(count.saturating_sub(1)) * gap,
    );
    let expected: Vec<_> = rows.iter().filter(|row| row.1).map(|row| row.0).collect();
    for first in [0, count / 2, count, count + 1] {
        for length in [0, 1, 7, count + 1] {
            assert_eq!(
                index.range(first, length).collect::<Vec<_>>(),
                expected
                    .iter()
                    .copied()
                    .skip(first)
                    .take(length)
                    .collect::<Vec<_>>()
            );
        }
    }
    for offset in [
        -1.0,
        0.0,
        padding,
        extent / 2.0,
        extent + count_points(count) * gap + 10.0,
    ]
    .into_iter()
    .chain(
        positive
            .iter()
            .flat_map(|&(_, start, end)| [start, end, start.midpoint(end), end + gap / 2.0]),
    ) {
        let expected = positive
            .iter()
            .find(|&&(_, _, end)| end > offset)
            .map(|row| row.0);
        assert_eq!(
            index.seek(offset, gap, padding),
            expected,
            "offset {offset}, gap {gap}"
        );
    }
}

#[test]
fn deterministic_edit_stream_matches_naive() {
    let mut random = 0x14ab_8391_u64;
    let mut next = || {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(random >> 32).expect("bounded test value")
    };
    let mut rows: Vec<_> = (0..97)
        .map(|position| {
            (
                id(position),
                position % 3 != 0,
                f64::from(u32::try_from(position % 13).expect("bounded test value")) / 8.0,
            )
        })
        .collect();
    let mut index = RowIndex::build_extents(rows.iter().copied());
    for edit in 0..600 {
        let position = next() % rows.len().max(1);
        match next() % 5 {
            0 if !rows.is_empty() => {
                rows[position].1 = !rows[position].1;
                index.set_visible(rows[position].0, rows[position].1);
            }
            1 if !rows.is_empty() => {
                rows[position].2 =
                    f64::from(u32::try_from(next() % 97).expect("bounded test value")) / 8.0;
                assert!(index.set_extent(rows[position].0, rows[position].2));
                assert!(index.recomputations <= index.capacity.ilog2() as usize);
            }
            2 => {
                rows.insert(
                    position,
                    (
                        id(1000 + edit),
                        next() % 2 == 0,
                        f64::from(u32::try_from(next() % 17).expect("bounded test value")) / 8.0,
                    ),
                );
                index = RowIndex::build_extents(rows.iter().copied());
            }
            3 if !rows.is_empty() => {
                rows.remove(position);
                index = RowIndex::build_extents(rows.iter().copied());
            }
            _ if !rows.is_empty() => {
                let destination = next() % rows.len();
                rows.swap(position, destination);
                index = RowIndex::build_extents(rows.iter().copied());
            }
            _ => {}
        }
        verify(&index, &rows, if edit % 2 == 0 { 0.0 } else { 0.375 });
    }
}

#[test]
fn the_empty_rows_owed_a_measurement_are_those_a_walk_finds() {
    let mut random = 0x6c73_7436_u64;
    let mut below = |limit: usize| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        usize::try_from(random >> 33).expect("bounded test value") % limit
    };
    let mode = ExtentMode::Estimated(20.0);
    let mut order: Vec<_> = (0..40).map(id).collect();
    let mut index = RowIndex::rebuild(order.iter().map(|&row| (row, true)), mode, None);
    let mut owed_most = 0;
    for edit in 0..2_000 {
        let row = order[below(order.len())];
        match below(12) {
            0..4 => assert!(index.accept_measurement(row, 0.0)),
            4 => assert!(index.accept_measurement(row, 30.0)),
            5 => assert!(!index.accept_measurement(row, f64::NAN)),
            6..8 => index.invalidate(row),
            8 | 9 => index.set_visible(row, below(3) > 0),
            10 => index.constrain(Constraints {
                scale: u32::try_from(below(2)).expect("a bit"),
                ..Constraints::default()
            }),
            _ => {
                let at = below(order.len());
                order.swap(0, at);
                order[at] = id(100 + edit);
                let hidden = below(order.len());
                let rows = order.iter().copied().enumerate();
                index = RowIndex::rebuild(
                    rows.map(|(at, row)| (row, at != hidden)),
                    mode,
                    Some(&index),
                );
            }
        }
        let empty = |row: &NodeId| index.row_info(*row) == Some((true, 0.0));
        assert_eq!(
            index.empty.is_some(),
            order.iter().any(empty),
            "edit {edit}"
        );
        let owed = |row: &NodeId| empty(row) && !index.measured(*row);
        assert_eq!(
            index.owes_empty_rows(),
            order.iter().any(owed),
            "edit {edit}"
        );
        let from = below(order.len() + 1);
        let (before, after) = order.split_at(from);
        let walk = [after.iter().copied().filter(owed).collect::<Vec<_>>(), {
            before.iter().rev().copied().filter(owed).collect()
        }];
        let found = [true, false].map(|after| {
            let rows = index.owed_empty_rows(order.get(from).copied(), after);
            rows.collect::<Vec<_>>()
        });
        assert_eq!(found, walk, "edit {edit}");
        owed_most = owed_most.max(found.iter().map(Vec::len).sum());
    }
    assert!(owed_most > 10, "{owed_most} at most");
}

#[test]
fn empty_zero_hidden_boundary_and_gap_cases() {
    for length in [0, 1, 2, 3, 8, 97] {
        for mask in 0..16 {
            let rows: Vec<_> = (0..length)
                .map(|position| {
                    (
                        id(position),
                        mask & 1 == 0 || position % 3 != 0,
                        if mask & 2 == 0 || position % 4 == 0 {
                            2.0
                        } else {
                            0.0
                        },
                    )
                })
                .collect();
            let index = RowIndex::build_extents(rows.iter().copied());
            verify(&index, &rows, if mask & 4 == 0 { 0.0 } else { 1.0 });
        }
    }
    let rows = [(id(0), true, 0.0), (id(1), false, 50.0), (id(2), true, 0.0)];
    verify(&RowIndex::build_extents(rows.into_iter()), &rows, 2.0);
}

#[test]
fn invalid_measurements_do_not_poison_and_hidden_hints_survive() {
    let mut index = RowIndex::build_extents([(id(0), false, 7.0)].into_iter());
    for invalid in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.0,
        MAX_MAGNITUDE + 1.0,
    ] {
        assert!(!index.set_extent(id(0), invalid));
        assert_eq!(
            index.row(RowPosition(0)).extent.to_bits(),
            7.0_f64.to_bits()
        );
    }
    assert!(index.set_extent(id(0), 9.5));
    close(index.total(0.0, 0.0, 0.0), 0.0);
    index.set_visible(id(0), true);
    close(index.total(0.0, 0.0, 0.0), 9.5);
    assert_eq!(index.seek(f64::NAN, 0.0, 0.0), None);
}

#[test]
fn fifty_thousand_precision_and_history_independent_updates() {
    // Numerators / 7 are an exact rational reference independent of float summation.
    let numerators: Vec<u32> = (0..50_000_u32)
        .map(|position| 1 + position * 7919 % 997)
        .collect();
    let mut index = RowIndex::build_extents(
        numerators
            .iter()
            .enumerate()
            .map(|(position, &numerator)| (id(position), true, f64::from(numerator) / 7.0)),
    );
    assert_eq!(index.capacity, 65_536);
    assert_eq!(size_of::<Summary>(), 16);
    assert_eq!(size_of::<TreeNode>(), 24);
    assert_eq!(index.nodes.len() * size_of::<TreeNode>(), 3_145_728);
    assert_eq!(index.nodes.len() * size_of::<Summary>(), 2_097_152);
    for end in [0, 1, 2, 127, 1023, 32767, 49999, 50_000] {
        let numerator: u64 = numerators[..end]
            .iter()
            .map(|&value| u64::from(value))
            .sum();
        // This integer is < 2^53, so the conversion and rational division are exact
        // up to a single final f64 rounding, not an accumulated naive sum.
        let rational = f64::from(u32::try_from(numerator).expect("bounded test value")) / 7.0;
        close(index.prefix_summary(RowPosition(end)).extent_sum, rational);
    }
    let original: Vec<_> = index
        .nodes
        .iter()
        .map(|summary| summary.summary.extent_sum.to_bits())
        .collect();
    let extent = index.row(RowPosition(23456)).extent;
    for iteration in 0..200_000 {
        assert!(index.set_extent(id(23456), if iteration % 2 == 0 { 0.3 } else { extent }));
        assert_eq!(index.recomputations, 16);
    }
    assert_eq!(
        index
            .nodes
            .iter()
            .map(|summary| summary.summary.extent_sum.to_bits())
            .collect::<Vec<_>>(),
        original
    );
    for position in [0, 1, 127, 32000, 49999] {
        let identity = id(position);
        assert_eq!(index.select(position), Some(identity));
        assert_eq!(
            index.seek(
                index.start(identity, 0.0, 0.0) + index.row(RowPosition(position)).extent / 2.0,
                0.0,
                0.0
            ),
            Some(identity)
        );
    }
    let mut large =
        RowIndex::build_extents([(id(0), true, MAX_MAGNITUDE), (id(1), true, 10.0)].into_iter());
    close(large.total(2.0, 1.0, 1.0), MAX_MAGNITUDE + 14.0);
    assert!(large.start(id(1), 2.0, 1.0) > MAX_MAGNITUDE);
    assert_eq!(large.seek(MAX_MAGNITUDE, 2.0, 1.0), Some(id(0)));
    assert_eq!(large.seek(MAX_MAGNITUDE + 3.0, 2.0, 1.0), Some(id(1)));
    large.set_visible(id(0), false);
    close(large.total(2.0, 1.0, 1.0), 12.0);
}

#[test]
fn sparse_window_cursor_bypasses_unary_paths() {
    let mut index =
        RowIndex::build((0..50_000).map(|position| (id(position), position % 4001 == 0)));
    for toggled in [1, 4001, 9000, 49999] {
        index.set_visible(id(toggled), true);
        let expected: Vec<_> = index
            .rows
            .iter()
            .filter(|row| row.visible)
            .map(|row| row.id)
            .collect();
        for first in 0..expected.len() {
            index.cursor_visits.set(0);
            let window: Vec<_> = index.range(first, 7).collect();
            assert_eq!(
                window,
                expected
                    .iter()
                    .copied()
                    .skip(first)
                    .take(7)
                    .collect::<Vec<_>>()
            );
            assert!(
                index.cursor_visits.get() <= 2 * window.len() + index.capacity.ilog2() as usize
            );
        }
        index.set_visible(id(toggled), false);
    }
}

#[test]
fn seek_skips_fifty_thousand_zero_extent_rows() {
    let index = RowIndex::build_extents((0..50_000).map(|position| {
        (
            id(position),
            true,
            if position == 49_999 { 1.0 } else { 0.0 },
        )
    }));
    assert_eq!(index.len(), 50_000);
    assert_eq!(index.seek(0.0, 0.0, 0.0), Some(id(49_999)));
    assert_eq!(index.seek(1.0, 0.0, 0.0), None);
    assert_eq!(index.seek(0.0, 0.25, 0.0), Some(id(49_999)));
    assert_eq!(index.seek(12_499.75, 0.25, 0.0), Some(id(49_999)));
}

#[test]
fn invalid_measurements_keep_the_hint_and_queue_typed_bounded_diagnostics() {
    let mut index = RowIndex::build_extents((0..300).map(|rank| (id(rank), true, 20.0)));
    index.estimate(20.0);
    for (rank, extent) in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -1.0,
        MAX_MAGNITUDE + 1.0,
    ]
    .into_iter()
    .enumerate()
    {
        assert!(!index.accept_measurement(id(rank), extent));
        assert_eq!(index.row_info(id(rank)), Some((true, 20.0)));
        assert!(index.measured(id(rank)));
        assert_eq!(
            index.diagnostics().back(),
            Some(&ExtentDiagnostic::InvalidExtent { row: id(rank) })
        );
    }
    close(index.total(0.0, 0.0, 0.0), 6000.0);
    assert!(index.accept_measurement(id(0), 45.0));
    assert!(!index.accept_measurement(id(0), f64::NAN));
    assert_eq!(index.row_info(id(0)), Some((true, 45.0)));
    for rank in 5..300 {
        assert!(!index.accept_measurement(id(rank), f64::NAN));
    }
    assert_eq!(index.diagnostics().len(), 256);
    assert!(index.accept_measurement(id(1), 0.0));
    assert_eq!(index.rank(id(1)), 1);
    assert_eq!(index.select(1), Some(id(1)));
    assert_eq!(index.seek(45.0, 0.0, 0.0), Some(id(2)));
}

#[test]
fn structural_metadata_retains_only_surviving_measurements() {
    let mut old = RowIndex::build_extents((0..4).map(|rank| (id(rank), true, 20.0)));
    old.estimate(20.0);
    assert!(old.accept_measurement(id(1), 33.0));
    let mut rebuilt = RowIndex::build_extents([id(4), id(1), id(2)].into_iter().map(|row| {
        (
            row,
            true,
            old.row_info(row).map_or(20.0, |(_, extent)| extent),
        )
    }));
    rebuilt.mode = old.mode;
    rebuilt.retain_measurements(&old);
    assert!(rebuilt.measured(id(1)));
    assert!(!rebuilt.measured(id(4)));
    assert!(!rebuilt.measured(id(2)));
    assert_eq!(rebuilt.row_info(id(1)), Some((true, 33.0)));
    assert_eq!(rebuilt.row_info(id(0)), None);
}

#[test]
fn signatures_invalidate_lazily_and_keep_provisional_extents() {
    let mut index = RowIndex::build_extents((0..50_000).map(|rank| (id(rank), true, 20.0)));
    index.mode = ExtentMode::Estimated(20.0);
    assert!(index.accept_measurement(id(0), 35.0));
    assert!(index.accept_measurement(id(49_999), 45.0));
    let work = index.recomputations;
    for constraints in [
        Constraints {
            cross: 200.0_f32.to_bits(),
            ..Constraints::default()
        },
        Constraints {
            cross: 100.0_f32.to_bits(),
            ..Constraints::default()
        },
        Constraints {
            scale: 2.0_f32.to_bits(),
            ..Constraints::default()
        },
        Constraints {
            axis: Some(ListAxis::Horizontal),
            ..Constraints::default()
        },
        Constraints {
            inherited: vec![Style {
                font_size: Some(dekto_core::NonNegative::new(30.0).expect("test font")),
                ..Style::default()
            }],
            ..Constraints::default()
        },
    ] {
        index.constrain(constraints.clone());
        assert!(!index.measured(id(0)));
        assert!(!index.measured(id(49_999)));
        assert_eq!(index.row_info(id(0)), Some((true, 35.0)));
        assert_eq!(index.recomputations, work);
        // Only the admitted window changes status; omitted rows stay stale.
        assert!(index.accept_measurement(id(0), 35.0));
        index.constrain(constraints);
        assert!(index.measured(id(0)));
    }
}

#[test]
fn row_revisions_cross_constraints_and_frame_retry_preserve_hints() {
    let mut index = RowIndex::build_extents([(id(0), true, 20.0)].into_iter());
    assert!(index.needs_measurement(id(0), 100.0, 1));
    index.attempted(id(0), 1);
    assert!(index.accept_measurement(id(0), 42.0));
    index.invalidate(id(0));
    assert!(!index.measured(id(0)));
    assert!(!index.needs_measurement(id(0), 100.0, 1));
    assert!(index.needs_measurement(id(0), 100.0, 2));
    assert_eq!(index.row_info(id(0)), Some((true, 42.0)));
    assert!(index.accept_measurement(id(0), 42.0));
    assert!(!index.needs_measurement(id(0), 100.0, 3));
    assert!(index.needs_measurement(id(0), 99.0, 3));
    index.set_visible(id(0), false);
    assert_eq!(index.row_info(id(0)), Some((false, 42.0)));
    index.set_visible(id(0), true);
    assert_eq!(index.row_info(id(0)), Some((true, 42.0)));
}

#[test]
fn structural_rebuild_prunes_removed_measurements_and_diagnostics() {
    let mut old = RowIndex::build_extents([(id(0), true, 20.0), (id(1), true, 20.0)].into_iter());
    assert!(old.accept_measurement(id(0), 42.0));
    assert!(!old.accept_measurement(id(1), f64::NAN));
    let mut rebuilt = RowIndex::build_extents([(id(0), true, 42.0)].into_iter());
    rebuilt.retain_measurements(&old);
    assert!(rebuilt.measured(id(0)));
    assert!(rebuilt.row_info(id(1)).is_none());
    assert!(rebuilt.diagnostics().is_empty());
}

#[test]
fn invalid_extents_queue_once_per_row_and_signature() {
    let invalid = |row| ExtentDiagnostic::InvalidExtent { row: id(row) };
    let mut index = RowIndex::build_extents((0..2).map(|rank| (id(rank), true, 20.0)));
    index.estimate(20.0);
    assert!(!index.accept_measurement(id(0), f64::NAN));
    index.invalidate(id(0));
    assert!(!index.accept_measurement(id(0), f64::INFINITY));
    assert!(index.accept_measurement(id(1), 30.0));
    assert_eq!(index.drain_diagnostics().collect::<Vec<_>>(), [invalid(0)]);
    assert!(index.diagnostics().is_empty(), "draining empties the queue");
    // A cross constraint change is a new signature for that row alone.
    assert!(index.needs_measurement(id(0), 99.0, 1));
    assert!(!index.accept_measurement(id(0), f64::NAN));
    // A list-wide constraint change is a new signature for every row.
    index.constrain(Constraints {
        scale: 2.0_f32.to_bits(),
        ..Constraints::default()
    });
    assert!(!index.accept_measurement(id(0), -1.0));
    assert!(!index.accept_measurement(id(1), -1.0));
    assert_eq!(
        index.drain_diagnostics().collect::<Vec<_>>(),
        [invalid(0), invalid(0), invalid(1)]
    );
}

#[test]
fn rebuilds_keep_reported_signatures_only_for_surviving_rows() {
    let mut old = RowIndex::build_extents((0..2).map(|rank| (id(rank), true, 20.0)));
    assert!(!old.accept_measurement(id(0), f64::NAN));
    assert!(!old.accept_measurement(id(1), f64::NAN));
    old.drain_diagnostics().for_each(drop);
    let mut survivor = RowIndex::build_extents([(id(0), true, 20.0)].into_iter());
    survivor.retain_measurements(&old);
    assert_eq!(
        survivor.reported_rows(),
        1,
        "removed rows hold no dedup state"
    );
    assert!(!survivor.accept_measurement(id(0), f64::NAN));
    assert!(
        survivor.diagnostics().is_empty(),
        "a survivor stays deduplicated"
    );
    // A removed identity that returns is a new row and reports again.
    let mut returned = RowIndex::build_extents((0..2).map(|rank| (id(rank), true, 20.0)));
    returned.retain_measurements(&survivor);
    assert!(!returned.accept_measurement(id(1), f64::NAN));
    assert_eq!(
        returned.diagnostics().back(),
        Some(&ExtentDiagnostic::InvalidExtent { row: id(1) })
    );
}

#[test]
fn a_rebuild_finds_the_empty_row_that_was_hidden_and_then_forgets_it() {
    let mode = ExtentMode::Estimated(20.0);
    let rows = |shown: bool| (0..8).map(move |row| (id(row), shown || row != 3));
    let mut index = RowIndex::rebuild(rows(true), mode, None);
    assert!(!index.zero_extents);
    assert!(index.accept_measurement(id(3), 0.0));
    index.invalidate(id(3));
    for (shown, owed) in [(false, vec![]), (false, vec![]), (true, vec![id(3)])] {
        index = RowIndex::rebuild(rows(shown), mode, Some(&index));
        assert!(index.zero_extents, "shown {shown}");
        let found: Vec<_> = index.owed_empty_rows(None, false).collect();
        assert_eq!(found, owed, "shown {shown}");
    }
    assert!(index.accept_measurement(id(3), 30.0));
    index = RowIndex::rebuild(rows(true), mode, Some(&index));
    assert!(!index.zero_extents && !index.owes_empty_rows());
    // Back to the estimate, every row has room again.
    assert!(index.accept_measurement(id(3), 0.0));
    index.estimate(25.0);
    assert!(index.empty.is_none() && !index.zero_extents && !index.measured(id(3)));
    close(index.total(0.0, 0.0, 0.0), 200.0);
    // A list whose own extent is zero has nothing but empty rows.
    let empty = RowIndex::rebuild(rows(false), ExtentMode::Estimated(0.0), None);
    assert_eq!(empty.owed_empty_rows(None, false).count(), 7);
}
