use super::*;

#[test]
fn sibling_handles_follow_moves_detaches_and_rollback() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let first = id(FIRST_NODE_ID);
    let middle = id(FIRST_NODE_ID + 1);
    let last = id(FIRST_NODE_ID + 2);
    let mut ops = Vec::new();
    for child in [first, middle, last] {
        ops.push(Op::Create {
            id: child,
            kind: Kind::View(Props::default()),
        });
        ops.push(Op::Append {
            parent: id(0),
            child,
        });
    }
    tree.apply(batch(ops)).unwrap();
    let neighbours = |tree: &Tree, node| {
        let node = tree.get(node).unwrap();
        (
            node.previous_sibling().map(NodeRef::id),
            node.next_sibling().map(NodeRef::id),
        )
    };
    assert_eq!(neighbours(&tree, first), (None, Some(middle)));
    assert_eq!(neighbours(&tree, middle), (Some(first), Some(last)));
    assert_eq!(neighbours(&tree, last), (Some(middle), None));
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            Op::Remove {
                parent: id(0),
                child: middle,
            },
            Op::Insert {
                parent: id(0),
                child: middle,
                before: first,
            },
            Op::Destroy { id: id(0) },
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    assert_eq!(neighbours(&tree, middle), (Some(first), Some(last)));
    tree.apply(batch(vec![Op::Remove {
        parent: id(0),
        child: middle,
    }]))
    .unwrap();
    assert_eq!(neighbours(&tree, middle), (None, None));
    assert_eq!(neighbours(&tree, first), (None, Some(last)));
    assert_eq!(neighbours(&tree, last), (Some(first), None));
    tree.apply(batch(vec![Op::Insert {
        parent: id(0),
        child: middle,
        before: first,
    }]))
    .unwrap();
    assert_eq!(neighbours(&tree, middle), (None, Some(first)));
    assert_eq!(neighbours(&tree, first), (Some(middle), Some(last)));
    invariants(&tree);
}

#[test]
fn unchanged_text_storage_survives_commit() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![
        Op::Create {
            id: id(FIRST_NODE_ID),
            kind: Kind::Raw("untouched".into()),
        },
        Op::Create {
            id: id(FIRST_NODE_ID + 1),
            kind: Kind::Raw("old".into()),
        },
    ]))
    .unwrap();
    let address = match tree.get(id(FIRST_NODE_ID)).unwrap().kind() {
        NodeKind::Element(Kind::Raw(value)) => value.as_ptr(),
        _ => std::ptr::null(),
    };
    tree.apply(batch(vec![Op::Text {
        id: id(FIRST_NODE_ID + 1),
        text: "new".into(),
    }]))
    .unwrap();
    let now = match tree.get(id(FIRST_NODE_ID)).unwrap().kind() {
        NodeKind::Element(Kind::Raw(value)) => value.as_ptr(),
        _ => std::ptr::null(),
    };
    assert_eq!(address, now);
}

#[test]
fn rollback_restores_destroyed_and_reused_slots() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id: id(FIRST_NODE_ID),
        kind: Kind::Raw("old".into()),
    }]))
    .unwrap();
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            Op::Destroy {
                id: id(FIRST_NODE_ID)
            },
            Op::Create {
                id: id(FIRST_NODE_ID + 1),
                kind: Kind::Raw("new".into())
            },
            Op::Destroy { id: id(0) }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
}

#[test]
fn deep_destroy_is_iterative() {
    let mut tree = Tree::new();
    let mut ops = Vec::new();
    for node in FIRST_NODE_ID..FIRST_NODE_ID + 20000 {
        ops.push(Op::Create {
            id: id(node),
            kind: Kind::View(Props::default()),
        });
        if node > FIRST_NODE_ID {
            ops.push(Op::Append {
                parent: id(node - 1),
                child: id(node),
            });
        }
    }
    tree.apply(batch(ops)).unwrap();
    tree.apply(batch(vec![Op::Destroy {
        id: id(FIRST_NODE_ID),
    }]))
    .unwrap();
    assert_eq!(tree.nodes().count(), 0);
}

#[test]
fn wrong_version_is_batch_error() {
    let mut tree = Tree::new();
    assert_eq!(
        tree.apply(Batch {
            version: 1,
            ops: vec![]
        }),
        Err(ApplyError::Batch {
            reason: Reason::Version {
                actual: 1,
                expected: dekto_core::PROTOCOL_VERSION
            }
        })
    );
}

#[test]
fn duplicate_native_root_is_rejected() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let before = tree.clone();
    assert!(matches!(tree.add_root(id(0)), Err(Reason::Id { .. })));
    assert_eq!(tree, before);
}

#[test]
fn js_range_cannot_register_native_root() {
    assert!(matches!(
        Tree::new().add_root(id(FIRST_NODE_ID)),
        Err(Reason::Id { .. })
    ));
}

#[test]
fn empty_commit_advances_revision() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![])).unwrap();
    assert_eq!(tree.revision(), 1);
}

fn assert_limit(ops: Vec<Op>, resource: Resource) {
    let mut tree = Tree::new();
    let before = tree.clone();
    let error = tree.apply(batch(ops)).unwrap_err();
    let reason = match error {
        ApplyError::Batch { reason } | ApplyError::Op { reason, .. } => reason,
    };
    assert!(matches!(reason,Reason::Limit{resource:root,..} if root==resource));
    assert_eq!(tree, before);
}

#[test]
fn op_count_limit_is_batch_error() {
    assert_limit(vec![Op::Destroy { id: id(0) }; MAX_OPS + 1], Resource::Ops);
}

#[test]
fn aggregate_batch_text_limit_precedes_missing_target() {
    assert_limit(
        (0..17)
            .map(|_| Op::Text {
                id: id(0),
                text: "x".repeat(MAX_TEXT_BYTES),
            })
            .collect(),
        Resource::BatchTextBytes,
    );
}

#[test]
fn raw_string_limit_rejects_create() {
    assert_limit(
        vec![Op::Create {
            id: id(FIRST_NODE_ID),
            kind: Kind::Raw("x".repeat(MAX_TEXT_BYTES + 1)),
        }],
        Resource::TextBytes,
    );
}

#[test]
fn node_limit_counts_roots_and_detached_nodes() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(
        (FIRST_NODE_ID..FIRST_NODE_ID + 99_999)
            .map(|node| Op::Create {
                id: id(node),
                kind: Kind::Raw(String::new()),
            })
            .collect(),
    ))
    .unwrap();
    let before = tree.clone();
    assert!(
        matches!(tree.apply(batch(vec![Op::Create{id:id(FIRST_NODE_ID+99_999),kind:Kind::Raw(String::new())}])),Err(ApplyError::Op{reason:Reason::Limit{resource,..},..}) if resource==Resource::Nodes)
    );
    assert_eq!(tree, before);
    assert!(matches!(tree.add_root(id(1)), Err(Reason::Limit { .. })));
}

#[test]
fn retained_text_limit_and_free_before_allocate() {
    let mut tree = Tree::new();
    tree.apply(batch(
        (0..16)
            .map(|node| Op::Create {
                id: id(FIRST_NODE_ID + node),
                kind: Kind::Raw("x".repeat(MAX_TEXT_BYTES)),
            })
            .collect(),
    ))
    .unwrap();
    let before = tree.clone();
    assert!(
        matches!(tree.apply(batch(vec![Op::Create{id:id(FIRST_NODE_ID+16),kind:Kind::Raw("x".into())}])),Err(ApplyError::Op{reason:Reason::Limit{resource,..},..}) if resource==Resource::TotalTextBytes)
    );
    assert_eq!(tree, before);
    tree.apply(batch(vec![
        Op::Text {
            id: id(FIRST_NODE_ID),
            text: String::new(),
        },
        Op::Create {
            id: id(FIRST_NODE_ID + 16),
            kind: Kind::Raw("x".repeat(MAX_TEXT_BYTES)),
        },
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
}

#[test]
fn walk_is_confined_and_preserves_sibling_order() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        Op::Create {
            id: id(FIRST_NODE_ID),
            kind: Kind::View(Props::default()),
        },
        Op::Create {
            id: id(FIRST_NODE_ID + 1),
            kind: Kind::View(Props::default()),
        },
        Op::Create {
            id: id(FIRST_NODE_ID + 2),
            kind: Kind::View(Props::default()),
        },
        Op::Append {
            parent: id(0),
            child: id(FIRST_NODE_ID),
        },
        Op::Append {
            parent: id(0),
            child: id(FIRST_NODE_ID + 1),
        },
        Op::Insert {
            parent: id(0),
            child: id(FIRST_NODE_ID + 2),
            before: id(FIRST_NODE_ID + 1),
        },
    ]))
    .unwrap();
    assert_eq!(
        tree.roots()
            .flat_map(NodeRef::walk)
            .map(NodeRef::id)
            .collect::<Vec<_>>(),
        vec![
            id(0),
            id(FIRST_NODE_ID),
            id(FIRST_NODE_ID + 2),
            id(FIRST_NODE_ID + 1)
        ]
    );
    assert_eq!(tree.get(id(FIRST_NODE_ID)).unwrap().walk().count(), 1);
}

#[test]
fn raw_string_limit_rejects_text_update() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id: id(FIRST_NODE_ID),
        kind: Kind::Raw("old".into()),
    }]))
    .unwrap();
    let before = tree.clone();
    assert!(
        matches!(tree.apply(batch(vec![Op::Text{id:id(FIRST_NODE_ID),text:"x".repeat(MAX_TEXT_BYTES+1)}])),Err(ApplyError::Op{reason:Reason::Limit{resource,..},..}) if resource==Resource::TextBytes)
    );
    assert_eq!(tree, before);
}

#[test]
fn native_root_cannot_be_attached() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.add_root(id(1)).unwrap();
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(vec![Op::Append {
            parent: id(0),
            child: id(1)
        }])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: id(1) }
        })
    );
    assert_eq!(tree, before);
}

#[test]
fn maximum_js_identity_can_mount_but_cannot_reallocate() {
    let mut tree = Tree::new();
    tree.add_root(id(65535)).unwrap();
    tree.apply(batch(vec![
        Op::Create {
            id: id(MAX_ID),
            kind: Kind::View(Props::default()),
        },
        Op::Append {
            parent: id(65535),
            child: id(MAX_ID),
        },
    ]))
    .unwrap();
    let before = tree.clone();
    assert!(matches!(
        tree.apply(batch(vec![Op::Create {
            id: id(MAX_ID),
            kind: Kind::Raw(String::new())
        }])),
        Err(ApplyError::Op {
            reason: Reason::Id { .. },
            ..
        })
    ));
    assert_eq!(tree, before);
}

#[test]
fn allocation_diagnostics_omit_high_water_until_first_create() {
    let mut tree = Tree::new();
    let error = tree.add_root(id(FIRST_NODE_ID)).unwrap_err();
    assert_eq!(json!(error), json!({ "code": "id", "id": FIRST_NODE_ID }));
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            Op::Create {
                id: id(FIRST_NODE_ID),
                kind: Kind::View(Props::default())
            },
            Op::Destroy { id: id(MAX_ID) }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    assert_eq!(tree.add_root(id(FIRST_NODE_ID)).unwrap_err(), error);
    tree.apply(batch(vec![Op::Create {
        id: id(FIRST_NODE_ID),
        kind: Kind::View(Props::default()),
    }]))
    .unwrap();
    assert_eq!(
        json!(tree.add_root(id(FIRST_NODE_ID)).unwrap_err()),
        json!({ "code": "id", "id": FIRST_NODE_ID, "high_water": FIRST_NODE_ID })
    );
}

#[test]
fn children_allow_alternating_ends_without_repetition() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    for offset in 0..5 {
        tree.apply(batch(vec![
            Op::Create {
                id: id(FIRST_NODE_ID + offset),
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: id(0),
                child: id(FIRST_NODE_ID + offset),
            },
        ]))
        .unwrap();
    }
    let mut children = tree.get(id(0)).unwrap().children();
    assert_eq!(children.next().map(NodeRef::id), Some(id(FIRST_NODE_ID)));
    assert_eq!(
        children.next_back().map(NodeRef::id),
        Some(id(FIRST_NODE_ID + 4))
    );
    assert_eq!(
        children.next_back().map(NodeRef::id),
        Some(id(FIRST_NODE_ID + 3))
    );
    assert_eq!(
        children.next().map(NodeRef::id),
        Some(id(FIRST_NODE_ID + 1))
    );
    assert_eq!(
        children.next_back().map(NodeRef::id),
        Some(id(FIRST_NODE_ID + 2))
    );
    assert!(children.next().is_none());
    assert!(children.next_back().is_none());
}

#[test]
fn detached_depth_is_unlimited_and_attachment_checks_deepest_node() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let mut ops = Vec::new();
    for offset in 0..300 {
        ops.push(Op::Create {
            id: id(FIRST_NODE_ID + offset),
            kind: Kind::View(Props::default()),
        });
        if offset > 0 {
            ops.push(Op::Append {
                parent: id(FIRST_NODE_ID + offset - 1),
                child: id(FIRST_NODE_ID + offset),
            });
        }
    }
    tree.apply(batch(ops)).unwrap();
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(vec![Op::Append {
            parent: id(0),
            child: id(FIRST_NODE_ID)
        }])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Limit {
                resource: Resource::Depth,
                limit: MAX_DEPTH,
                value: 300
            }
        })
    );
    assert_eq!(tree, before);
}

#[test]
fn text_never_holds_scroll() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let text = id(FIRST_NODE_ID);
    tree.apply(batch(vec![Op::Create {
        id: text,
        kind: Kind::Text(Props::default()),
    }]))
    .unwrap();
    let before = tree.clone();
    // Batches built in Rust bypass the decoder's Text shape; apply enforces the rule.
    let created = Props {
        scroll: Scroll::Vertical,
        ..Props::default()
    };
    assert_eq!(
        tree.apply(batch(vec![
            Op::Create {
                id: id(FIRST_NODE_ID + 1),
                kind: Kind::View(created.clone()),
            },
            Op::Create {
                id: id(FIRST_NODE_ID + 2),
                kind: Kind::Text(created),
            },
        ])),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::Kind {
                id: id(FIRST_NODE_ID + 2)
            }
        })
    );
    assert_eq!(tree, before);
    for scroll in [
        Patch::Set(Scroll::None),
        Patch::Set(Scroll::Both),
        Patch::Reset,
    ] {
        assert_eq!(
            tree.apply(batch(vec![Op::Patch {
                id: text,
                props: PropsPatch {
                    press: Patch::Set(true),
                    scroll,
                    ..PropsPatch::default()
                },
            }])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::Kind { id: text }
            })
        );
        assert_eq!(tree, before);
    }
    tree.apply(batch(vec![Op::Patch {
        id: text,
        props: PropsPatch {
            press: Patch::Set(true),
            ..PropsPatch::default()
        },
    }]))
    .unwrap();
}

#[test]
fn text_wire_shape_has_no_scroll() {
    let view: Kind = serde_json::from_value(json!({"view": {"scroll": "both"}})).unwrap();
    assert_eq!(
        view,
        Kind::View(Props {
            scroll: Scroll::Both,
            ..Props::default()
        })
    );
    assert!(serde_json::from_value::<Kind>(json!({"text": {"scroll": "none"}})).is_err());
    assert_eq!(
        json!(Kind::Text(Props::default())),
        json!({"text": {"style": {}, "press": false, "focusable": false, "hidden": false}})
    );
    let invalid = Kind::Text(Props {
        scroll: Scroll::Horizontal,
        ..Props::default()
    });
    assert!(serde_json::to_value(invalid).is_err());
}

#[test]
fn rust_text_cannot_carry_or_patch_list() {
    let node = id(65536);
    let config = ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(40.0).unwrap()),
        overscan: None,
        stick_to_end: false,
    };
    let mut tree = Tree::new();
    let result = tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id: node,
            kind: Kind::Text(Props {
                list: Some(Box::new(config.clone())),
                ..Props::default()
            }),
        }],
    });
    assert_eq!(
        result,
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Kind { id: node }
        })
    );
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id: node,
            kind: Kind::Text(Props::default()),
        }],
    })
    .unwrap();
    for list in [Patch::Set(config), Patch::Reset] {
        let before = tree.clone();
        assert_eq!(
            tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Patch {
                    id: node,
                    props: PropsPatch {
                        list: Some(Box::new(list)),
                        ..PropsPatch::default()
                    }
                }]
            }),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::Kind { id: node }
            })
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn estimated_mode_switch_rolls_back_and_preserves_conflict_precedence() {
    let mut tree = Tree::new();
    tree.apply(
        serde_json::from_value(json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[
            {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":40}}}}
        ]}))
        .unwrap(),
    )
    .unwrap();
    let before = tree.clone();
    let switched: Batch = serde_json::from_value(json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[
        {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","estimated_item_extent":40}}}},
        {"op":"patch","id":65536,"props":{"scroll":{"set":"vertical"}}}
    ]})).unwrap();
    assert_eq!(
        tree.apply(switched),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::Conflict { id: id(65536) }
        })
    );
    assert_eq!(tree, before);
    let conflict: Batch = serde_json::from_value(json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[
        {"op":"create","id":65537,"kind":{"view":{"list":{"axis":"vertical","estimated_item_extent":40},"scroll":"vertical"}}}
    ]})).unwrap();
    assert_eq!(
        tree.apply(conflict),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::Conflict { id: id(65537) }
        })
    );
    assert_eq!(tree, before);
}

/// A tree with raw text of `lengths` bytes each, detached, from `FIRST_NODE_ID` up.
fn raws(lengths: &[usize]) -> Tree {
    let mut tree = Tree::new();
    tree.apply(batch(
        (FIRST_NODE_ID..)
            .zip(lengths)
            .map(|(node, length)| Op::Create {
                id: id(node),
                kind: Kind::Raw("x".repeat(*length)),
            })
            .collect(),
    ))
    .unwrap();
    tree
}

fn append_text(node: u64, text: impl Into<String>) -> Op {
    Op::AppendText {
        id: id(node),
        text: text.into(),
    }
}

#[test]
fn appended_text_meets_the_cap_of_one_string_with_what_is_there() {
    let mut tree = raws(&[MAX_TEXT_BYTES - 3]);
    let before = tree.clone();
    // Each piece is far below the cap; the second takes the string over it.
    assert_eq!(
        tree.apply(batch(vec![
            append_text(FIRST_NODE_ID, "ab"),
            append_text(FIRST_NODE_ID, "cd"),
        ])),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::Limit {
                resource: Resource::TextBytes,
                limit: MAX_TEXT_BYTES,
                value: MAX_TEXT_BYTES + 1,
            },
        })
    );
    assert_eq!(tree, before);
    tree.apply(batch(vec![append_text(FIRST_NODE_ID, "abc")]))
        .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TEXT_BYTES);
}

#[test]
fn appended_text_counts_once_in_the_retained_total() {
    let mut lengths = [MAX_TEXT_BYTES; 17];
    lengths[0] = 10;
    lengths[1] = MAX_TEXT_BYTES - 12;
    let mut tree = raws(&lengths);
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 2);
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(vec![
            append_text(FIRST_NODE_ID, "é"),
            append_text(FIRST_NODE_ID, "x"),
        ])),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::Limit {
                resource: Resource::TotalTextBytes,
                limit: MAX_TOTAL_TEXT_BYTES,
                value: MAX_TOTAL_TEXT_BYTES + 1,
            },
        })
    );
    assert_eq!(tree, before);
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 2);
    tree.apply(batch(vec![append_text(FIRST_NODE_ID, "é")]))
        .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    // Destroying the grown text gives back all it grew to.
    tree.apply(batch(vec![Op::Destroy {
        id: id(FIRST_NODE_ID),
    }]))
    .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 12);
}

#[test]
fn a_batch_is_charged_for_the_pieces_and_not_for_the_texts_they_grow() {
    assert_limit(
        (0..17)
            .map(|_| append_text(0, "x".repeat(MAX_TEXT_BYTES)))
            .collect(),
        Resource::BatchTextBytes,
    );
    // Forty times half the cap of one string would be over the batch's limit.
    let mut tree = raws(&[MAX_TEXT_BYTES / 2]);
    tree.apply(batch(
        (0..40).map(|_| append_text(FIRST_NODE_ID, "x")).collect(),
    ))
    .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TEXT_BYTES / 2 + 40);
}
