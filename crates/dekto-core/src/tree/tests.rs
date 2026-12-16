use super::*;

#[test]
fn child_change_tracking_only_visits_nonwindowed_selectable_lists()
-> Result<(), Box<dyn std::error::Error>> {
    let extent = crate::ListExtent::Fixed(crate::ItemExtent::new(28.0)?);
    let config = |windowed, selectable: bool| crate::ListConfig {
        outline: false,
        axis: crate::ListAxis::Vertical,
        extent,
        windowed,
        selection: selectable.then_some(crate::SelectionConfig {
            mode: crate::SelectionMode::Multiple,
            allow_empty: true,
            highlight: crate::SelectionHighlight::Native,
        }),
        overscan: None,
        reorder: false,
        row_metadata: crate::ListMetadata::default(),
        stick_to_end: false,
    };
    for declaration in [
        None,
        Some(config(false, false)),
        Some(config(true, false)),
        Some(config(true, true)),
        Some(config(false, true)),
    ] {
        let mut tree = Tree::new();
        let parent = NodeId::new(FIRST_NODE_ID)?;
        let child = NodeId::new(FIRST_NODE_ID + 1)?;
        let needs_tracking = declaration
            .as_ref()
            .is_some_and(|config| !config.windowed && config.selection.is_some());
        let tracks_edges = declaration
            .as_ref()
            .is_some_and(|config| config.selection.is_some());
        let props = Props {
            list: declaration.map(Box::new),
            ..Props::default()
        };
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: parent,
                    kind: Kind::View(props),
                },
                Op::Create {
                    id: child,
                    kind: Kind::View(Props::default()),
                },
            ],
        })?;
        let parent_slot = *tree.ids.get(&parent).ok_or("parent missing")?;
        let child_slot = *tree.ids.get(&child).ok_or("child missing")?;
        // Inspect before batch cleanup so an unnecessary insertion cannot be hidden.
        tree.link(parent_slot, child_slot, None);
        assert_eq!(
            tree.batch.touched.rows_children.contains(&parent),
            needs_tracking
        );
        assert_eq!(!tree.batch.outputs.selection_edges.is_empty(), tracks_edges);
        tree.batch.outputs.selection_edges.clear();
        tree.batch.touched.rows_children.clear();
        tree.detach(parent_slot, child_slot);
        assert_eq!(
            tree.batch.touched.rows_children.contains(&parent),
            needs_tracking
        );
        assert_eq!(!tree.batch.outputs.selection_edges.is_empty(), tracks_edges);
    }
    Ok(())
}

#[test]
fn selection_edges_are_commit_local_and_rollback_discards_them()
-> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    let parent = NodeId::new(FIRST_NODE_ID)?;
    let child = NodeId::new(FIRST_NODE_ID + 1)?;
    let batch = |ops| Batch {
        version: PROTOCOL_VERSION,
        ops,
    };
    tree.apply(batch(vec![
        Op::Create {
            id: parent,
            kind: Kind::View(Props {
                list: Some(Box::new(crate::ListConfig {
                    outline: false,
                    axis: crate::ListAxis::Vertical,
                    extent: crate::ListExtent::Fixed(crate::ItemExtent::new(20.0)?),
                    windowed: false,
                    reorder: false,
                    overscan: None,
                    row_metadata: crate::ListMetadata::default(),
                    selection: Some(crate::SelectionConfig {
                        mode: crate::SelectionMode::Multiple,
                        allow_empty: true,
                        highlight: crate::SelectionHighlight::Native,
                    }),
                    stick_to_end: false,
                })),
                ..Props::default()
            }),
        },
        Op::Create {
            id: child,
            kind: Kind::View(Props::default()),
        },
    ]))?;
    let attach = Op::Append { parent, child };
    assert!(
        tree.apply(batch(vec![attach.clone(), attach.clone()]))
            .is_err()
    );
    assert!(tree.batch.outputs.selection_edges.is_empty());
    assert!(tree.get(child).ok_or("child missing")?.parent().is_none());
    assert!(tree.apply(batch(Vec::new()))?.selection_edges.is_empty());
    let changes = tree.apply(batch(vec![
        attach,
        Op::ListRows(Box::new(crate::ListRowsRequest::new(
            parent,
            1,
            1,
            vec![crate::ListRun { start: 0, count: 1 }].into(),
            vec![crate::ListSplice {
                at: 0,
                remove: 0,
                insert: 1,
            }]
            .into(),
        )?)),
    ]))?;
    assert_eq!(
        changes.selection_edges,
        vec![SelectionEdge {
            list: parent,
            row: child
        }]
    );
    assert!(tree.batch.outputs.selection_edges.is_empty());
    assert!(tree.apply(batch(Vec::new()))?.selection_edges.is_empty());
    Ok(())
}

#[test]
fn every_per_batch_field_counts_until_its_part_is_cleared() -> Result<(), Box<dyn std::error::Error>>
{
    let id = NodeId::new(FIRST_NODE_ID)?;
    let selection = crate::ListSelectionRequest {
        id,
        expected_revision: 0,
        ranges: Box::default(),
        anchor: None,
        cursor: None,
    };
    let scroll = crate::ListScroll {
        id,
        target: crate::ScrollTarget::End,
        animated: false,
    };
    let focus = crate::FocusRequest { id, focused: true };
    let edge = SelectionEdge { list: id, row: id };
    let marks: [&dyn Fn(&mut BatchState); 17] = [
        &|batch| _ = batch.requests.values.insert(id),
        &|batch| _ = batch.requests.scrolls.insert(id),
        &|batch| _ = batch.requests.selections.insert(id),
        &|batch| batch.requests.selection_queue.push(selection.clone()),
        &|batch| _ = batch.requests.splits.insert(id),
        &|batch| _ = batch.requests.rows.insert(id),
        &|batch| _ = batch.touched.splits.insert(id),
        &|batch| _ = batch.touched.tables.insert(id),
        &|batch| _ = batch.touched.outline_rows.insert(id),
        &|batch| _ = batch.touched.outline_lists.insert(id),
        &|batch| _ = batch.touched.rows_children.insert(id),
        &|batch| _ = batch.touched.metadata.insert(id),
        &|batch| _ = batch.touched.rows.insert(id),
        &|batch| batch.outputs.scrolls.push(scroll),
        &|batch| batch.outputs.focuses.push(focus),
        &|batch| batch.outputs.splits.push(PaneCommand { id, sized: true }),
        &|batch| batch.outputs.selection_edges.push(edge),
    ];
    for mark in marks {
        let mut batch = BatchState::default();
        mark(&mut batch);
        assert!(!batch.is_empty());
        batch.requests.clear();
        batch.touched.clear();
        batch.outputs.clear();
        assert!(batch.is_empty());
    }
    Ok(())
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "per-batch state survived the last apply")]
fn apply_asserts_that_no_per_batch_state_is_left_over() {
    let mut tree = Tree::new();
    // Any dirty field trips the assertion; `touched.metadata` stands in for all of them.
    tree.batch
        .touched
        .metadata
        .insert(NodeId::new(FIRST_NODE_ID).unwrap());
    let applied = tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: Vec::new(),
    });
    // Reached only if the assertion did not fire.
    assert!(applied.is_err(), "{applied:?}");
}

#[test]
fn sibling_navigation_is_linear_in_both_directions() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    let root = NodeId::new(0)?;
    tree.add_root(root)?;
    let count = 20_000;
    let mut ops = Vec::new();
    for offset in 0..count {
        let child = NodeId::new(FIRST_NODE_ID + offset)?;
        ops.push(Op::Create {
            id: child,
            kind: Kind::View(Props::default()),
        });
        ops.push(Op::Append {
            parent: root,
            child,
        });
    }
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops,
    })?;
    let root = tree.get(root).ok_or("root missing")?;
    assert!(root.next_sibling().is_none());
    assert!(root.previous_sibling().is_none());
    STORAGE_ACCESSES.with(|accesses| accesses.set(0));
    let mut cursor = root.children().next();
    for offset in 0..count {
        let node = cursor.ok_or("forward traversal ended early")?;
        assert_eq!(node.id(), NodeId::new(FIRST_NODE_ID + offset)?);
        cursor = node.next_sibling();
    }
    assert!(cursor.is_none());
    let forward = STORAGE_ACCESSES.with(std::cell::Cell::get);
    assert_eq!(forward, usize::try_from(count)?);
    STORAGE_ACCESSES.with(|accesses| accesses.set(0));
    cursor = root.children().next_back();
    for offset in (0..count).rev() {
        let node = cursor.ok_or("reverse traversal ended early")?;
        assert_eq!(node.id(), NodeId::new(FIRST_NODE_ID + offset)?);
        cursor = node.previous_sibling();
    }
    assert!(cursor.is_none());
    let reverse = STORAGE_ACCESSES.with(std::cell::Cell::get);
    assert_eq!(reverse, usize::try_from(count)?);
    Ok(())
}

fn empty() -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops: vec![],
    }
}

#[test]
fn created_images_reports_only_commits_with_image_creates() -> Result<(), Box<dyn std::error::Error>>
{
    let mut tree = Tree::new();
    let raw = NodeId::new(FIRST_NODE_ID)?;
    let image = NodeId::new(FIRST_NODE_ID + 1)?;
    let create_image = Op::Create {
        id: image,
        kind: Kind::Image(Box::new(crate::ImageProps {
            props: Props::default(),
            source: std::sync::Arc::new(crate::ImageRequest {
                request: crate::ImageRequestId::new(1)?,
                value: crate::ImageSource::Bundle("test.png".into()),
            }),
            resize_mode: crate::ResizeMode::Contain,
            load_start: false,
            load: false,
            error: false,
        })),
    };
    let apply = |tree: &mut Tree, ops| {
        tree.apply(Batch {
            version: crate::PROTOCOL_VERSION,
            ops,
        })
    };
    assert!(
        !apply(
            &mut tree,
            vec![Op::Create {
                id: raw,
                kind: Kind::Raw("before".into()),
            }]
        )?
        .created_images
    );
    assert!(
        !apply(
            &mut tree,
            vec![Op::Text {
                id: raw,
                text: "after".into(),
            }]
        )?
        .created_images
    );
    let mut ephemeral = tree.clone();
    let changes = apply(
        &mut ephemeral,
        vec![create_image.clone(), Op::Destroy { id: image }],
    )?;
    assert!(changes.created_images);
    assert!(changes.live.is_empty());
    assert!(apply(&mut tree, vec![create_image])?.created_images);
    assert!(!apply(&mut tree, vec![])?.created_images);
    let before = tree.clone();
    assert!(
        apply(
            &mut tree,
            vec![Op::Destroy { id: image }, Op::Destroy { id: image }]
        )
        .is_err()
    );
    assert_eq!(tree, before);
    assert!(!apply(&mut tree, vec![])?.created_images);
    Ok(())
}

#[test]
fn rows_splice_validation_and_binding_do_not_scan_mounted_children()
-> Result<(), Box<dyn std::error::Error>> {
    let list = NodeId::new(FIRST_NODE_ID)?;
    let mut accesses_by_count = Vec::new();
    for count in [2_000_u32, 20_000] {
        let mut tree = Tree::new();
        let config = crate::ListConfig {
            outline: false,
            row_metadata: crate::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: true,
            axis: crate::ListAxis::Vertical,
            extent: crate::ListExtent::Fixed(crate::ItemExtent::new(40.0)?),
            overscan: None,
            stick_to_end: false,
        };
        let mut ops = vec![Op::Create {
            id: list,
            kind: Kind::View(Props {
                list: Some(Box::new(config.clone())),
                ..Props::default()
            }),
        }];
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + 1 + u64::from(offset))?;
            ops.push(Op::Create {
                id: child,
                kind: Kind::View(Props::default()),
            });
            ops.push(Op::Append {
                parent: list,
                child,
            });
        }
        let mounted: Box<[_]> = Box::new([crate::ListRun { start: 0, count }]);
        ops.push(Op::ListRows(Box::new(crate::ListRowsRequest::new(
            list,
            1,
            count,
            mounted.clone(),
            Box::new([crate::ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            }]),
        )?)));
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })?;
        let splices = (0..u32::try_from(crate::MAX_LIST_SPLICES)?)
            .map(|at| crate::ListSplice {
                at,
                remove: 1,
                insert: 1,
            })
            .collect();
        STORAGE_ACCESSES.with(|accesses| accesses.set(0));
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::ListRows(Box::new(crate::ListRowsRequest::new(
                list, 2, count, mounted, splices,
            )?))],
        })?;
        accesses_by_count.push(STORAGE_ACCESSES.with(std::cell::Cell::get));
    }
    assert_eq!(accesses_by_count.first(), accesses_by_count.last());
    assert!(accesses_by_count.into_iter().all(|accesses| accesses < 20));
    Ok(())
}

#[test]
fn mode_toggle_child_scans_are_bounded_once_per_batch() -> Result<(), Box<dyn std::error::Error>> {
    let list = NodeId::new(FIRST_NODE_ID)?;
    for count in [100_u32, 2_000] {
        let config = crate::ListConfig {
            outline: false,
            row_metadata: crate::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: false,
            axis: crate::ListAxis::Vertical,
            extent: crate::ListExtent::Fixed(crate::ItemExtent::new(40.0)?),
            overscan: None,
            stick_to_end: false,
        };
        let mut tree = Tree::new();
        let mut ops = vec![Op::Create {
            id: list,
            kind: Kind::View(Props {
                list: Some(Box::new(config.clone())),
                ..Props::default()
            }),
        }];
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + 1 + u64::from(offset))?;
            ops.push(Op::Create {
                id: child,
                kind: Kind::View(Props::default()),
            });
            ops.push(Op::Append {
                parent: list,
                child,
            });
        }
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })?;
        let mut work = Vec::new();
        for toggles in [1_usize, 100] {
            let mut candidate = tree.clone();
            let mut ops = Vec::new();
            for _ in 0..toggles {
                for windowed in [true, false] {
                    ops.push(Op::Patch {
                        id: list,
                        props: crate::PropsPatch {
                            list: Some(Box::new(Patch::Set(crate::ListConfig {
                                reorder: false,
                                selection: None,
                                row_metadata: crate::ListMetadata::default(),
                                windowed,
                                ..config
                            }))),
                            ..Default::default()
                        },
                    });
                }
            }
            STORAGE_ACCESSES.with(|accesses| accesses.set(0));
            candidate.apply(Batch {
                version: PROTOCOL_VERSION,
                ops,
            })?;
            work.push(STORAGE_ACCESSES.with(std::cell::Cell::get));
        }
        let extra_toggles = work.get(1).ok_or("missing repeated work")?
            - work.first().ok_or("missing baseline work")?;
        // Repeated toggles may visit the list and its journal, never its children.
        assert!(extra_toggles < 100 * 100);
    }
    Ok(())
}

#[test]
fn equality_ignores_report_scratch() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0)?)?;
    tree.apply(empty())?;
    let mut other = tree.clone();
    other.marks = ReportMarks::default();
    assert_eq!(tree, other);
    Ok(())
}

#[test]
fn revision_exhaustion_preserves_tree() -> Result<(), crate::ValueError> {
    let mut tree = Tree {
        revision: u64::MAX,
        ..Tree::default()
    };
    let before = tree.clone();
    assert_eq!(
        tree.apply(empty()),
        Err(ApplyError::Batch {
            reason: Reason::Revision
        })
    );
    assert_eq!(tree, before);
    assert_eq!(tree.add_root(NodeId::new(0)?), Err(Reason::Revision));
    assert_eq!(tree, before);
    Ok(())
}

#[test]
fn exhausted_slider_requests_preserve_state_and_allow_echoes()
-> Result<(), Box<dyn std::error::Error>> {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id,
            kind: Kind::Slider(Box::new(crate::SliderProps {
                value: Some(0.0),
                ..crate::SliderProps::default()
            })),
        }],
    })?;
    let slot = tree.slot(id)?;
    let NodeKind::Element(Kind::Slider(slider)) = &mut tree.node_mut(slot).kind else {
        unreachable!("test created a slider");
    };
    slider.state.set_revision_for_test(crate::MAX_ID);
    let before = tree.clone();
    let request = |value| -> Result<Batch, crate::ValueError> {
        Ok(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![Op::SetSliderValue(Box::new(
                crate::SliderValueRequest::new(id, crate::MAX_ID, value)?,
            ))],
        })
    };
    assert_eq!(
        tree.apply(request(1.0)?),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::SliderRevision { id }
        })
    );
    assert_eq!(tree, before);
    let changes = tree.apply(request(0.0)?)?;
    assert!(changes.live.is_empty());
    assert!(changes.slider_events.is_empty());
    Ok(())
}

#[test]
fn input_damage_accessor_consumes_only_live_input_damage() -> Result<(), Box<dyn std::error::Error>>
{
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    assert_eq!(tree.take_input_damage(id), None);
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id,
            kind: Kind::TextInput(Box::new(crate::TextInputProps {
                default_value: "abc".into(),
                ..crate::TextInputProps::default()
            })),
        }],
    })?;
    assert_eq!(tree.take_input_damage(id), Some(0..3));
    assert_eq!(tree.take_input_damage(id), None);
    tree.edit_input(
        id,
        crate::editing::EditCommand::Replace {
            range: None,
            text: "x",
        },
    )?;
    assert_eq!(tree.take_input_damage(id), Some(3..4));
    assert_eq!(tree.take_input_damage(id), None);
    Ok(())
}

#[test]
fn a_rolled_back_controlled_request_widens_input_damage_to_the_whole_text()
-> Result<(), Box<dyn std::error::Error>> {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id,
            kind: Kind::TextInput(Box::new(crate::TextInputProps {
                value: Some("ab\ncd".into()),
                multiline: Some(crate::Multiline::new(crate::InputEnter::Newline, 1, None)?),
                ..crate::TextInputProps::default()
            })),
        }],
    })?;
    let slot = tree.slot(id)?;
    let damage = |tree: &mut Tree| -> Result<Option<std::ops::Range<usize>>, &str> {
        Ok(tree
            .node_mut(slot)
            .edit_state
            .as_deref_mut()
            .ok_or("input owns state")?
            .take_damage())
    };
    damage(&mut tree)?;
    let before = tree.clone();
    // The request applies, then the duplicate creation rejects the whole batch.
    let rejected = tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            Op::SetInputState(crate::InputStateRequest::new(
                id,
                0,
                Some("ab\nXd".into()),
                None,
            )?),
            Op::Create {
                id,
                kind: Kind::Raw("duplicate".into()),
            },
        ],
    });
    assert!(rejected.is_err());
    assert_eq!(tree, before);
    assert_eq!(damage(&mut tree)?, Some(0..5));
    // An accepted request reports only its own change.
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::SetInputState(crate::InputStateRequest::new(
            id,
            0,
            Some("ab\nXd".into()),
            None,
        )?)],
    })?;
    assert_eq!(damage(&mut tree)?, Some(3..4));
    Ok(())
}

#[test]
fn an_exhausted_edit_revision_rejects_only_changing_requests()
-> Result<(), Box<dyn std::error::Error>> {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id,
            kind: Kind::TextInput(Box::new(crate::TextInputProps {
                value: Some("a".into()),
                ..crate::TextInputProps::default()
            })),
        }],
    })?;
    let slot = tree.slot(id)?;
    let maximum = crate::editing::MAX_EDIT_REVISION;
    tree.node_mut(slot)
        .edit_state
        .as_deref_mut()
        .ok_or("input owns state")?
        .set_revision_for_test(maximum);
    let request = |text: &str| -> Result<Batch, crate::ValueError> {
        Ok(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: NodeId::new(FIRST_NODE_ID + 1)?,
                    kind: Kind::Raw("rolled back".into()),
                },
                Op::SetInputState(crate::InputStateRequest::new(
                    id,
                    maximum,
                    Some(text.into()),
                    None,
                )?),
            ],
        })
    };
    let before = tree.clone();
    assert_eq!(
        tree.apply(request("b")?),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::InputRevision { id },
        })
    );
    assert_eq!(tree, before);
    // An exact echo needs no new revision, so exhaustion does not refuse it.
    tree.apply(request("a")?)?;
    assert_eq!(
        tree.edit_state(id).map(crate::editing::EditState::text),
        Some("a")
    );
    Ok(())
}

#[test]
fn remount_reuses_free_slots_without_growing_the_arena() -> Result<(), Box<dyn std::error::Error>> {
    let count = 5_000;
    let mut tree = Tree::new();
    let root = NodeId::new(0)?;
    tree.add_root(root)?;
    let mount = |base: u64| -> Result<Batch, crate::ValueError> {
        let mut ops = Vec::new();
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + base + offset)?;
            ops.push(Op::Create {
                id: child,
                kind: Kind::View(Props::default()),
            });
            ops.push(Op::Append {
                parent: root,
                child,
            });
        }
        Ok(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
    };
    let unmount = |base: u64| -> Result<Batch, crate::ValueError> {
        let mut ops = Vec::new();
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + base + offset)?;
            ops.push(Op::Remove {
                parent: root,
                child,
            });
            ops.push(Op::Destroy { id: child });
        }
        Ok(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })
    };
    tree.apply(mount(0)?)?;
    tree.apply(unmount(0)?)?;
    let capacity = tree.slots.0.capacity();
    assert!(capacity >= 5_001);
    tree.apply(mount(count)?)?;
    assert_eq!(
        tree.slots.0.capacity(),
        capacity,
        "free slots cover the remount"
    );
    // A mount larger than the free list grows the arena by the difference only.
    tree.apply(unmount(count)?)?;
    let mut larger = mount(2 * count)?;
    larger.ops.extend(mount(3 * count)?.ops);
    tree.apply(larger)?;
    assert!(tree.slots.0.capacity() >= 10_001);
    Ok(())
}

#[test]
fn sibling_mutations_touch_a_fixed_number_of_slots() -> Result<(), Box<dyn std::error::Error>> {
    let mut measured = Vec::new();
    for count in [2_000, 20_000] {
        let mut tree = Tree::new();
        let root = NodeId::new(0)?;
        tree.add_root(root)?;
        let mut ops = Vec::new();
        for offset in 0..count {
            let child = NodeId::new(FIRST_NODE_ID + offset)?;
            ops.push(Op::Create {
                id: child,
                kind: Kind::View(Props::default()),
            });
            ops.push(Op::Append {
                parent: root,
                child,
            });
        }
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops,
        })?;
        STORAGE_ACCESSES.with(|accesses| accesses.set(0));
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                Op::Remove {
                    parent: root,
                    child: NodeId::new(FIRST_NODE_ID)?,
                },
                Op::Insert {
                    parent: root,
                    child: NodeId::new(FIRST_NODE_ID)?,
                    before: NodeId::new(FIRST_NODE_ID + count - 1)?,
                },
            ],
        })?;
        measured.push(STORAGE_ACCESSES.with(std::cell::Cell::get));
    }
    assert_eq!(measured.first(), measured.last());
    assert!(measured.into_iter().all(|accesses| accesses < 40));
    Ok(())
}

#[test]
fn compact_arena_keeps_geometric_slack_below_doubling() {
    let mut storage = Storage(Vec::with_capacity(1_000));
    storage.0.resize_with(1_000, || None);
    storage.reserve(1);
    assert_eq!(storage.0.capacity(), 1_500);
    storage.0.resize_with(1_500, || None);
    storage.reserve(1);
    assert_eq!(storage.0.capacity(), 2_250);
    storage.reserve(4_000);
    assert_eq!(storage.0.capacity(), 5_500);
}

#[test]
fn node_record_size_stays_compact() {
    assert_eq!(size_of::<Node>(), 168);
    assert_eq!(size_of::<NodeChange>(), 32);
    println!(
        "Node={} NodeChange={}",
        size_of::<Node>(),
        size_of::<NodeChange>()
    );
}

#[test]
fn an_empty_piece_is_not_journaled_so_the_report_never_reads_the_text_for_it()
-> Result<(), Box<dyn std::error::Error>> {
    let raw = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(Batch {
        version: crate::PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id: raw,
            kind: Kind::Raw("held".into()),
        }],
    })?;
    let mut journal = Vec::new();
    for (text, entries) in [("", 0), ("x", 1), ("", 1)] {
        let piece = Op::AppendText {
            id: raw,
            text: text.into(),
        };
        tree.apply_op(piece, &mut journal)?;
        assert_eq!(journal.len(), entries);
    }
    Ok(())
}
