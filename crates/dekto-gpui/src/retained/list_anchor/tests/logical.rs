//! Windowed lists: the same anchoring over logical rows, carried through splices, with
//! outline fallbacks and a seeded comparison against the naive reference.
use super::*;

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
    let mut running = u32::try_from(count).expect("bounded");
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
                let row = usize::try_from(actual.key.0.0).expect("u32");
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
