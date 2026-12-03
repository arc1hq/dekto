use super::*;

#[test]
fn overflow_bridges_rightmost_insertions_first() -> Result<(), ValueError> {
    let id = NodeId::new(65536)?;
    let mut selection = ListSelection::new(SelectionMode::Multiple);
    let request = ListSelectionRequest::new(
        id,
        0,
        Box::new([SelectionRange {
            start: 0,
            count: 10,
        }]),
        None,
        None,
    )?;
    assert!(selection.replace(&request).is_ok());
    assert!(
        selection
            .remap(
                id,
                &[
                    ListSplice {
                        at: 2,
                        remove: 0,
                        insert: 1
                    },
                    ListSplice {
                        at: 5,
                        remove: 0,
                        insert: 1
                    },
                ],
                2
            )
            .is_ok()
    );
    assert_eq!(
        selection.ranges(),
        &[
            SelectionRange { start: 0, count: 2 },
            SelectionRange { start: 3, count: 9 },
        ]
    );
    Ok(())
}

#[test]
fn append_after_selection_reuses_ranges_without_visiting_them() -> Result<(), ValueError> {
    let mut selection = ListSelection::new(SelectionMode::Multiple);
    selection.ranges = (0..4096)
        .map(|index| SelectionRange {
            start: index * 2,
            count: 1,
        })
        .collect();
    let previous = selection.clone();
    SELECTION_REMAP_VISITS.with(|visits| visits.set(0));
    assert!(
        selection
            .remap(
                NodeId::new(65536)?,
                &[ListSplice {
                    at: 100_000,
                    remove: 0,
                    insert: 1
                }],
                MAX_SELECTION_RANGES,
            )
            .is_ok()
    );
    assert_eq!(SELECTION_REMAP_VISITS.with(std::cell::Cell::get), 0);
    assert!(std::sync::Arc::ptr_eq(&selection.ranges, &previous.ranges));
    Ok(())
}

#[test]
fn remap_visits_ranges_and_splices_without_expanding_rows() -> Result<(), ValueError> {
    let mut selection = ListSelection::new(SelectionMode::Multiple);
    selection.ranges = (0..4096)
        .map(|index| SelectionRange {
            start: index * 20,
            count: 10,
        })
        .collect();
    let splices: Vec<_> = (0..256)
        .map(|index| ListSplice {
            at: index * 21 + 10,
            remove: 0,
            insert: 1,
        })
        .collect();
    SELECTION_REMAP_VISITS.with(|visits| visits.set(0));
    assert!(
        selection
            .remap(NodeId::new(65536)?, &splices, MAX_SELECTION_RANGES)
            .is_ok()
    );
    assert!(SELECTION_REMAP_VISITS.with(std::cell::Cell::get) <= 4096 + 256);
    assert_eq!(selection.ranges().len(), 4096);
    Ok(())
}

#[test]
fn exhausted_selection_revision_refuses_real_change_but_accepts_echo() -> Result<(), ValueError> {
    let id = NodeId::new(65536)?;
    let mut selection = ListSelection::new(SelectionMode::Multiple);
    selection.revision = MAX_ID;
    let echo = ListSelectionRequest::new(id, MAX_ID, Box::default(), None, None)?;
    assert_eq!(selection.replace(&echo), Ok(false));
    let request = ListSelectionRequest::new(
        id,
        MAX_ID,
        Box::new([SelectionRange { start: 1, count: 1 }]),
        None,
        None,
    )?;
    let before = selection.clone();
    assert_eq!(
        selection.replace(&request),
        Err(Reason::ListSelection { id })
    );
    assert_eq!(selection, before);
    Ok(())
}

#[test]
fn interval_remap_matches_row_model_for_all_small_single_edits() -> Result<(), ValueError> {
    let id = NodeId::new(65536)?;
    for bits in 0_u32..256 {
        for at in 0..=8 {
            for remove in 0..=8 - at {
                for insert in 0..=2 {
                    let mut selection = ListSelection::new(SelectionMode::Multiple);
                    let mut ranges = Vec::<SelectionRange>::new();
                    let mut rows = Vec::new();
                    for index in 0..8 {
                        let selected = bits & (1 << index) != 0;
                        rows.push(selected);
                        if selected {
                            if let Some(previous) = ranges
                                .last_mut()
                                .filter(|range| range.start + range.count == index)
                            {
                                previous.count += 1;
                            } else {
                                ranges.push(SelectionRange {
                                    start: index,
                                    count: 1,
                                });
                            }
                        }
                    }
                    selection.ranges = ranges.into();
                    selection.anchor = Some(3);
                    selection.cursor = Some(6);
                    let splice = ListSplice { at, remove, insert };
                    assert!(selection.remap(id, &[splice], MAX_SELECTION_RANGES).is_ok());
                    rows.splice(
                        at as usize..(at + remove) as usize,
                        std::iter::repeat_n(false, insert as usize),
                    );
                    for (index, expected) in rows.into_iter().enumerate() {
                        assert_eq!(
                            selection.contains(
                                u32::try_from(index).map_err(|_| ValueError::ListSelection)?
                            ),
                            expected,
                            "bits={bits} splice={splice:?}"
                        );
                    }
                    assert!(selection_ranges_valid(selection.ranges()));
                    assert_eq!(selection.revision(), 0);
                    let endpoint = |index| {
                        if index < at {
                            Some(index)
                        } else if index < at + remove {
                            None
                        } else {
                            Some(index - remove + insert)
                        }
                    };
                    assert_eq!(selection.anchor(), endpoint(3));
                    assert_eq!(selection.cursor(), endpoint(6));
                }
            }
        }
    }
    Ok(())
}
