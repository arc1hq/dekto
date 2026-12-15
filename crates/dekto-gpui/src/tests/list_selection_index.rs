//! Large skipped spans exercise the same retained item index used by key input.
use super::*;
use dekto_core::{
    Batch, ItemExtent, Kind, ListAxis, ListExtent, ListMetadata, ListRowKind, ListRowMetadata,
    ListRowsRequest, ListRun, ListSplice, Op, Props, SelectionConfig, SelectionHighlight,
    SelectionMode,
};

fn large_fixture() -> Result<(Tree, Renderer, NodeId), Box<dyn std::error::Error>> {
    let root = NodeId::new(0)?;
    let list = NodeId::new(65536)?;
    let metadata = (0..25_000)
        .map(|index| ListRowMetadata::new(index, ListRowKind::Header, false))
        .collect::<Result<Vec<_>, _>>()?;
    let mut tree = Tree::default();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                focusable: true.into(),
                list: Some(Box::new(ListConfig {
                    outline: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    windowed: true,
                    reorder: false,
                    overscan: None,
                    row_metadata: ListMetadata::new(&metadata)?,
                    selection: Some(SelectionConfig {
                        mode: SelectionMode::Multiple,
                        allow_empty: true,
                        highlight: SelectionHighlight::Native,
                    }),
                    stick_to_end: false,
                })),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for index in 25_000..75_000 {
        let row = NodeId::new(100_000 + index)?;
        ops.push(Op::Create {
            id: row,
            kind: Kind::View(Props {
                hidden: true,
                ..Props::default()
            }),
        });
        ops.push(Op::Append {
            parent: list,
            child: row,
        });
        if index == 49_999 {
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                list,
                1,
                100_000,
                vec![ListRun {
                    start: 25_000,
                    count: 25_000,
                }]
                .into(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 100_000,
                }]
                .into(),
            )?)));
            let changes = tree.apply(Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops: std::mem::take(&mut ops),
            })?;
            renderer.apply(&tree, &changes);
        }
    }
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        list,
        1,
        100_000,
        vec![ListRun {
            start: 25_000,
            count: 50_000,
        }]
        .into(),
        Box::default(),
    )?)));
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    Ok((tree, renderer, list))
}

#[test]
fn keyboard_selection_skips_fifty_thousand_hidden_rows_and_headers_with_bounded_queries()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut tree, mut renderer, list) = large_fixture()?;
    renderer.change_focus(&tree, Some(list), true);
    #[cfg(feature = "test-support")]
    let before = super::super::list_logical::tree_visits();
    assert!(renderer.key(
        &mut tree,
        "down",
        dekto_core::Modifiers::default(),
        true,
        false
    ));
    assert_eq!(
        tree.list_selection(list)
            .and_then(dekto_core::ListSelection::cursor),
        Some(75_000)
    );
    assert!(renderer.key(
        &mut tree,
        "up",
        dekto_core::Modifiers::default(),
        true,
        true
    ));
    assert_eq!(
        tree.list_selection(list)
            .and_then(dekto_core::ListSelection::cursor),
        Some(75_000)
    );
    #[cfg(feature = "test-support")]
    {
        let visits = super::super::list_logical::tree_visits() - before;
        assert!(visits < 256, "a key must not walk skipped rows: {visits}");
    }
    Ok(())
}

fn selectable_config(windowed: bool) -> Result<ListConfig, Box<dyn std::error::Error>> {
    Ok(ListConfig {
        outline: false,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
        windowed,
        reorder: false,
        overscan: None,
        row_metadata: ListMetadata::default(),
        selection: Some(SelectionConfig {
            mode: SelectionMode::Multiple,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        }),
        stick_to_end: false,
    })
}

fn declare_rows(
    list: NodeId,
    revision: u64,
    count: u32,
    splices: Vec<ListSplice>,
) -> Result<Op, Box<dyn std::error::Error>> {
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        list,
        revision,
        count,
        if count == 0 {
            Box::default()
        } else {
            vec![ListRun { start: 0, count }].into()
        },
        splices.into(),
    )?)))
}

fn apply_selection(
    tree: &mut Tree,
    renderer: &mut Renderer,
    ops: Vec<Op>,
) -> Result<(), Box<dyn std::error::Error>> {
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(tree, &changes);
    Ok(())
}

fn index_matches_rebuild(tree: &Tree, renderer: &Renderer, list: NodeId) {
    let expected = selection_index(tree, list);
    let actual = renderer
        .pointer_selection
        .as_ref()
        .and_then(|state| state.items.get(&list))
        .expect("fixture declares selectable list");
    assert_eq!(actual.count(), expected.count());
    assert_eq!(actual.visible_count(), expected.visible_count());
    for row in 0..expected.count() {
        assert_eq!(
            actual.row_info(LogicalRow(row)),
            expected.row_info(LogicalRow(row)),
            "row {row}"
        );
        assert_eq!(actual.rank(LogicalRow(row)), expected.rank(LogicalRow(row)));
    }
    for rank in 0..expected.visible_count() {
        assert_eq!(actual.select(rank), expected.select(rank));
    }
}

#[test]
fn untouched_selectable_list_does_no_index_work_and_twenty_thousand_row_insert_is_local()
-> Result<(), Box<dyn std::error::Error>> {
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                list: Some(Box::new(selectable_config(false)?)),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for index in 0..20_000 {
        let row = NodeId::new(100_000 + index)?;
        ops.push(Op::Create {
            id: row,
            kind: Kind::View(Props {
                hidden: index % 2 == 0,
                ..Props::default()
            }),
        });
        ops.push(Op::Append {
            parent: list,
            child: row,
        });
    }
    ops.push(declare_rows(
        list,
        1,
        20_000,
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 20_000,
        }],
    )?);
    apply_selection(&mut tree, &mut renderer, ops)?;
    let candidates = CANDIDATE_INSERTS.with(std::cell::Cell::get);
    let before = INDEX_WORK.with(std::cell::Cell::get);
    let chunks = super::super::list_logical::work_counters().chunk_steps;
    let mut unrelated = Vec::new();
    for index in 130_000..150_000 {
        unrelated.push(Op::Create {
            id: NodeId::new(index)?,
            kind: Kind::View(Props::default()),
        });
    }
    apply_selection(&mut tree, &mut renderer, unrelated)?;
    assert_eq!(CANDIDATE_INSERTS.with(std::cell::Cell::get), candidates);
    assert_eq!(INDEX_WORK.with(std::cell::Cell::get), before);
    assert_eq!(
        super::super::list_logical::work_counters().chunk_steps,
        chunks
    );
    let added = NodeId::new(160_000)?;
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: added,
                kind: Kind::View(Props {
                    hidden: true,
                    ..Props::default()
                }),
            },
            Op::Insert {
                parent: list,
                child: added,
                before: NodeId::new(110_000)?,
            },
            declare_rows(
                list,
                2,
                20_001,
                vec![ListSplice {
                    at: 10_000,
                    remove: 0,
                    insert: 1,
                }],
            )?,
        ],
    })?;
    let chunks = super::super::list_logical::work_counters().chunk_steps;
    // Isolate the selection index: the renderer's existing layout index has separate costs.
    renderer.refresh_selectable_lists(&tree, &changes);
    let touched = super::super::list_logical::work_counters().chunk_steps - chunks;
    assert!(touched < 16, "one insertion touched {touched} chunks");
    index_matches_rebuild(&tree, &renderer, list);
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "the generated transaction cases stay beside the shared revision and oracle checks"
)]
#[test]
fn deterministic_edits_match_full_rebuild_including_moves_visibility_and_metadata()
-> Result<(), Box<dyn std::error::Error>> {
    use dekto_core::{Patch, PropsPatch};
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut configuration = selectable_config(false)?;
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![
            Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(Box::new(configuration.clone())),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: list,
            },
            declare_rows(list, 0, 0, Vec::new())?,
        ],
    )?;
    let mut rows = Vec::new();
    let mut next_id = 100_000;
    let mut random = 7_u32;
    let mut revision = 0;
    for step in 0..240 {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let position = (random as usize) % rows.len().max(1);
        let mut ops = Vec::new();
        let mut splices = Vec::new();
        match if rows.is_empty() { 0 } else { step % 6 } {
            0 | 1 => {
                let added = NodeId::new(next_id)?;
                next_id += 1;
                ops.push(Op::Create {
                    id: added,
                    kind: Kind::View(Props {
                        hidden: step % 3 == 0,
                        ..Props::default()
                    }),
                });
                if let Some(before) = rows.get(position) {
                    ops.push(Op::Insert {
                        parent: list,
                        child: added,
                        before: *before,
                    });
                } else {
                    ops.push(Op::Append {
                        parent: list,
                        child: added,
                    });
                }
                rows.insert(position, added);
                splices.push(ListSplice {
                    at: u32::try_from(position)?,
                    remove: 0,
                    insert: 1,
                });
            }
            2 => {
                let removed = rows.remove(position);
                ops.extend([
                    Op::Remove {
                        parent: list,
                        child: removed,
                    },
                    Op::Destroy { id: removed },
                ]);
                splices.push(ListSplice {
                    at: u32::try_from(position)?,
                    remove: 1,
                    insert: 0,
                });
            }
            3 if rows.len() > 1 => {
                let moved = rows.remove(position);
                ops.push(Op::Remove {
                    parent: list,
                    child: moved,
                });
                // Move toward the end, so the canonical splices remain ascending.
                ops.push(Op::Append {
                    parent: list,
                    child: moved,
                });
                splices.push(ListSplice {
                    at: u32::try_from(position)?,
                    remove: 1,
                    insert: 0,
                });
                splices.push(ListSplice {
                    at: u32::try_from(rows.len())?,
                    remove: 0,
                    insert: 1,
                });
                rows.push(moved);
            }
            4 => ops.push(Op::Patch {
                id: *rows.get(position).ok_or("generated row position")?,
                props: PropsPatch {
                    hidden: Patch::Set(step % 12 == 4),
                    ..PropsPatch::default()
                },
            }),
            _ => {
                configuration.row_metadata = ListMetadata::new(&[ListRowMetadata::new(
                    u32::try_from(position)?,
                    ListRowKind::Header,
                    false,
                )?])?;
                ops.push(Op::Patch {
                    id: list,
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(configuration.clone()))),
                        ..PropsPatch::default()
                    },
                });
            }
        }
        // Reset metadata on structural edits, as declarative row producers do.
        if !splices.is_empty() {
            configuration.row_metadata = ListMetadata::default();
            ops.push(Op::Patch {
                id: list,
                props: PropsPatch {
                    list: Some(Box::new(Patch::Set(configuration.clone()))),
                    ..PropsPatch::default()
                },
            });
            revision += 1;
            ops.push(declare_rows(
                list,
                revision,
                u32::try_from(rows.len())?,
                splices,
            )?);
        }
        apply_selection(&mut tree, &mut renderer, ops)?;
        index_matches_rebuild(&tree, &renderer, list);
    }
    // Core permits mounted identity rebinding independent of the logical splice.
    // Contradictory identity/coordinate edits must rebuild, without underflowing.
    configuration.row_metadata = ListMetadata::default();
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![Op::Patch {
            id: list,
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(configuration))),
                ..PropsPatch::default()
            },
        }],
    )?;
    let rebound = NodeId::new(next_id)?;
    revision += 1;
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![
            Op::Create {
                id: rebound,
                kind: Kind::View(Props {
                    hidden: true,
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: list,
                child: rebound,
            },
            declare_rows(
                list,
                revision,
                u32::try_from(rows.len() + 1)?,
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 1,
                }],
            )?,
        ],
    )?;
    index_matches_rebuild(&tree, &renderer, list);
    revision += 1;
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![
            Op::Remove {
                parent: list,
                child: rebound,
            },
            Op::Destroy { id: rebound },
            declare_rows(
                list,
                revision,
                u32::try_from(rows.len())?,
                vec![ListSplice {
                    at: 0,
                    remove: 1,
                    insert: 0,
                }],
            )?,
        ],
    )?;
    index_matches_rebuild(&tree, &renderer, list);
    Ok(())
}

#[expect(
    clippy::too_many_lines,
    reason = "the mount/rebind lifecycle stays in one fixture so each transition is explicit"
)]
#[test]
fn windowed_placeholders_mount_rebinding_and_hidden_changes_match_rebuild()
-> Result<(), Box<dyn std::error::Error>> {
    use dekto_core::{Patch, PropsPatch};
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let first = NodeId::new(100_000)?;
    let second = NodeId::new(100_001)?;
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let rows = |revision,
                count,
                start,
                splices: Vec<ListSplice>|
     -> Result<Op, Box<dyn std::error::Error>> {
        Ok(Op::ListRows(Box::new(ListRowsRequest::new(
            list,
            revision,
            count,
            vec![ListRun { start, count: 2 }].into(),
            splices.into(),
        )?)))
    };
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![
            Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(Box::new(selectable_config(true)?)),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: list,
            },
            Op::Create {
                id: first,
                kind: Kind::View(Props {
                    hidden: true,
                    ..Props::default()
                }),
            },
            Op::Create {
                id: second,
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: list,
                child: first,
            },
            Op::Append {
                parent: list,
                child: second,
            },
            rows(
                1,
                12,
                3,
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 12,
                }],
            )?,
        ],
    )?;
    index_matches_rebuild(&tree, &renderer, list);
    for hidden in [false, true] {
        apply_selection(
            &mut tree,
            &mut renderer,
            vec![Op::Patch {
                id: first,
                props: PropsPatch {
                    hidden: Patch::Set(hidden),
                    ..PropsPatch::default()
                },
            }],
        )?;
        index_matches_rebuild(&tree, &renderer, list);
    }
    // Same row identities bind to different logical positions without hidden changes.
    apply_selection(&mut tree, &mut renderer, vec![rows(1, 12, 8, Vec::new())?])?;
    index_matches_rebuild(&tree, &renderer, list);
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![rows(
            2,
            14,
            10,
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 2,
            }],
        )?],
    )?;
    index_matches_rebuild(&tree, &renderer, list);
    let mut configuration = selectable_config(true)?;
    configuration.row_metadata =
        ListMetadata::new(&[ListRowMetadata::new(2, ListRowKind::Header, false)?])?;
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![Op::Patch {
            id: list,
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(configuration))),
                ..PropsPatch::default()
            },
        }],
    )?;
    index_matches_rebuild(&tree, &renderer, list);
    Ok(())
}

#[test]
fn local_splices_match_merge_pass_and_reject_invalid_batches_atomically()
-> Result<(), Box<dyn std::error::Error>> {
    let mut local = LogicalRows::new(257, 1.0)?;
    local.set_collapsed_many((0..257).step_by(3).map(|row| (LogicalRow(row), true)))?;
    let mut reference = local.clone();
    let mut random = 19_u32;
    for step in 0..400 {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let at = random % (local.count() + 1);
        let remove = (local.count() - at).min((random >> 8) % 9);
        let insert = 1 + (random >> 16) % 5;
        let splices = [Splice { at, remove, insert }];
        local.splice_local(&splices)?;
        reference.splice(&splices)?;
        assert_eq!(local.count(), reference.count());
        assert_eq!(local.visible_count(), reference.visible_count());
        for row in 0..local.count() {
            assert_eq!(
                local.row_info(LogicalRow(row))?,
                reference.row_info(LogicalRow(row))?,
                "step {step}, row {row}"
            );
        }
        let row = LogicalRow(random % local.count());
        local.set_collapsed_many([(row, step % 2 == 0)])?;
        reference.set_collapsed_many([(row, step % 2 == 0)])?;
    }
    let count = local.count();
    let before = local.visible_count();
    assert!(
        local
            .splice_local(&[
                Splice {
                    at: 0,
                    remove: 0,
                    insert: 1
                },
                Splice {
                    at: count + 2,
                    remove: 1,
                    insert: 0
                },
            ])
            .is_err()
    );
    assert_eq!(local.count(), count);
    assert_eq!(local.visible_count(), before);
    local.splice_local(&[Splice {
        at: 0,
        remove: count,
        insert: 0,
    }])?;
    assert_eq!(local.count(), 0);
    local.splice_local(&[Splice {
        at: 0,
        remove: 0,
        insert: 65,
    }])?;
    assert_eq!(local.visible_count(), 65);
    Ok(())
}

#[test]
fn ordinary_twenty_thousand_row_first_mount_performs_zero_selection_tree_lookups()
-> Result<(), Box<dyn std::error::Error>> {
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut configuration = selectable_config(false)?;
    configuration.selection = None;
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                list: Some(Box::new(configuration)),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for index in 0..20_000 {
        let row = NodeId::new(100_000 + index)?;
        ops.extend([
            Op::Create {
                id: row,
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: list,
                child: row,
            },
        ]);
    }
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    let lookups = TREE_LOOKUPS.with(std::cell::Cell::get);
    let candidates = CANDIDATE_INSERTS.with(std::cell::Cell::get);
    let work = INDEX_WORK.with(std::cell::Cell::get);
    renderer.refresh_selectable_lists(&tree, &changes);
    assert_eq!(TREE_LOOKUPS.with(std::cell::Cell::get), lookups);
    assert_eq!(CANDIDATE_INSERTS.with(std::cell::Cell::get), candidates);
    assert_eq!(INDEX_WORK.with(std::cell::Cell::get), work);
    assert!(renderer.pointer_selection.is_none());
    Ok(())
}
#[test]
fn review_rebinding_survivors_matches_rebuild() -> Result<(), Box<dyn std::error::Error>> {
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let rows = [
        NodeId::new(70_000)?,
        NodeId::new(70_001)?,
        NodeId::new(70_002)?,
        NodeId::new(70_003)?,
    ];
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                list: Some(Box::new(selectable_config(false)?)),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for (index, row) in rows.into_iter().enumerate() {
        ops.push(Op::Create {
            id: row,
            kind: Kind::View(Props {
                hidden: index == 1,
                ..Props::default()
            }),
        });
        ops.push(Op::Append {
            parent: list,
            child: row,
        });
    }
    ops.push(declare_rows(
        list,
        1,
        4,
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 4,
        }],
    )?);
    apply_selection(&mut tree, &mut renderer, ops)?;
    // Rebind [A,B(hidden),C,D] to [C,B(hidden),D,A], while declaring A's move.
    apply_selection(
        &mut tree,
        &mut renderer,
        vec![
            Op::Remove {
                parent: list,
                child: rows[0],
            },
            Op::Append {
                parent: list,
                child: rows[0],
            },
            Op::Remove {
                parent: list,
                child: rows[2],
            },
            Op::Insert {
                parent: list,
                child: rows[2],
                before: rows[1],
            },
            declare_rows(
                list,
                2,
                4,
                vec![
                    ListSplice {
                        at: 0,
                        remove: 1,
                        insert: 0,
                    },
                    ListSplice {
                        at: 3,
                        remove: 0,
                        insert: 1,
                    },
                ],
            )?,
        ],
    )?;
    index_matches_rebuild(&tree, &renderer, list);
    Ok(())
}

#[test]
fn review_many_sibling_lists_scan_work_is_linear() -> Result<(), Box<dyn std::error::Error>> {
    const COUNT: u64 = 64;
    use dekto_core::{Patch, PropsPatch};
    let root = NodeId::new(0)?;
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut ops = Vec::new();
    for index in 0..COUNT {
        let list = NodeId::new(65_536 + 2 * index)?;
        let row = NodeId::new(65_537 + 2 * index)?;
        ops.extend([
            Op::Create {
                id: list,
                kind: Kind::View(Props {
                    list: Some(Box::new(selectable_config(false)?)),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: root,
                child: list,
            },
            Op::Create {
                id: row,
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: list,
                child: row,
            },
            declare_rows(
                list,
                1,
                1,
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 1,
                }],
            )?,
        ]);
    }
    apply_selection(&mut tree, &mut renderer, ops)?;
    COMMIT_VISITS.with(|visits| visits.set(0));
    let mut ops = Vec::new();
    for index in 0..COUNT {
        ops.push(Op::Patch {
            id: NodeId::new(65_537 + 2 * index)?,
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        });
    }
    apply_selection(&mut tree, &mut renderer, ops)?;
    let visits = COMMIT_VISITS.with(std::cell::Cell::get);
    assert!(
        visits <= 16 * usize::try_from(COUNT)?,
        "visibility edits scanned {visits} live changes for {COUNT} sibling lists"
    );
    assert_eq!(visits, usize::try_from(COUNT)?);
    COMMIT_VISITS.with(|visits| visits.set(0));
    let mut ops = Vec::new();
    for index in 0..COUNT {
        let list = NodeId::new(65_536 + 2 * index)?;
        let row = NodeId::new(70_000 + index)?;
        ops.extend([
            Op::Create {
                id: row,
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: list,
                child: row,
            },
            declare_rows(
                list,
                2,
                2,
                vec![ListSplice {
                    at: 1,
                    remove: 0,
                    insert: 1,
                }],
            )?,
        ]);
    }
    apply_selection(&mut tree, &mut renderer, ops)?;
    let visits = COMMIT_VISITS.with(std::cell::Cell::get);
    assert!(
        visits <= 16 * usize::try_from(COUNT)?,
        "splice edits scanned {visits} commit entries for {COUNT} lists"
    );
    for index in 0..COUNT {
        index_matches_rebuild(&tree, &renderer, NodeId::new(65_536 + 2 * index)?);
    }
    Ok(())
}

#[test]
fn all_small_identity_rebindings_match_rebuild() -> Result<(), Box<dyn std::error::Error>> {
    use dekto_core::{Patch, PropsPatch};
    let root = NodeId::new(0)?;
    let list = NodeId::new(65_536)?;
    let rows = [
        NodeId::new(70_000)?,
        NodeId::new(70_001)?,
        NodeId::new(70_002)?,
        NodeId::new(70_003)?,
    ];
    let mut tree = Tree::new();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                list: Some(Box::new(selectable_config(false)?)),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for row in rows {
        ops.extend([
            Op::Create {
                id: row,
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: list,
                child: row,
            },
        ]);
    }
    ops.push(declare_rows(
        list,
        1,
        4,
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: 4,
        }],
    )?);
    apply_selection(&mut tree, &mut renderer, ops)?;
    let mut revision = 1;
    // Exhaust every order and hidden subset. The logical edit always moves the
    // first logical row to the end; independent identity edits need not agree.
    for hidden in 0..16 {
        for order in four_row_orders() {
            let mut ops = Vec::new();
            for index in order {
                let row = *rows.get(index).ok_or("bounded permutation")?;
                ops.extend([
                    Op::Remove {
                        parent: list,
                        child: row,
                    },
                    Op::Append {
                        parent: list,
                        child: row,
                    },
                    Op::Patch {
                        id: row,
                        props: PropsPatch {
                            hidden: Patch::Set(hidden & (1 << index) != 0),
                            ..PropsPatch::default()
                        },
                    },
                ]);
            }
            revision += 1;
            ops.push(declare_rows(
                list,
                revision,
                4,
                vec![
                    ListSplice {
                        at: 0,
                        remove: 1,
                        insert: 0,
                    },
                    ListSplice {
                        at: 3,
                        remove: 0,
                        insert: 1,
                    },
                ],
            )?);
            apply_selection(&mut tree, &mut renderer, ops)?;
            index_matches_rebuild(&tree, &renderer, list);
        }
    }
    Ok(())
}

fn four_row_orders() -> Vec<[usize; 4]> {
    let mut orders = Vec::new();
    for first in 0..4 {
        for second in 0..4 {
            for third in 0..4 {
                for fourth in 0..4 {
                    let order = [first, second, third, fourth];
                    if BTreeSet::from(order).len() == 4 {
                        orders.push(order);
                    }
                }
            }
        }
    }
    orders
}
