//! Outline wire storage, ordered delivery, and the apply rules: list config
//! conflicts, final row ownership at batch end, rollback and change flags.
#![cfg(feature = "serde")]
use serde_json::{Value, json};
use tansy_core::{
    ApplyError, Batch, ChangeSet, Delivery, Event, Kind, NodeChange, NodeId, NodeKind,
    PROTOCOL_VERSION, Priority, Props, PropsPatch, Reason, Tree,
};

/// The smallest list config outline accepts: vertical and selectable.
fn outline_list() -> Value {
    json!({"axis": "vertical", "item_extent": 20, "outline": true, "selection": {"mode": "single"}})
}

fn batch(ops: Value) -> Result<Batch, serde_json::Error> {
    serde_json::from_value(Value::Object(serde_json::Map::from_iter([
        (String::from("version"), json!(PROTOCOL_VERSION)),
        (String::from("ops"), ops),
    ])))
}

#[test]
fn declaration_storage_patches_and_rollback() -> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    let list = NodeId::new(65536)?;
    let node = NodeId::new(65537)?;
    let first = json!({"level": 1, "expandable": true, "expanded": false});
    tree.apply(batch(json!([
        {"op": "create", "id": list, "kind": {"view": {"list": outline_list()}}},
        {"op": "create", "id": node, "kind": {"view": {"outline_row": first}}},
        {"op": "append", "parent": list, "child": node},
        {"op": "list_rows", "id": list, "revision": 1, "count": 1,
         "mounted": [{"start": 0, "count": 1}], "splices": [{"at": 0, "remove": 0, "insert": 1}]}
    ]))?)?;
    let retained = |tree: &Tree| -> Option<tansy_core::OutlineRow> {
        match tree.get(node)?.kind() {
            NodeKind::Element(Kind::View(props)) => props.outline_row,
            _ => None,
        }
    };
    assert_eq!(retained(&tree).map(tansy_core::OutlineRow::level), Some(1));
    let before = tree.clone();
    let patch = json!({
        "op": "patch",
        "id": node,
        "props": {"outline_row": {"set": {
            "level": 4096, "expandable": true, "expanded": true
        }}}
    });
    assert!(
        tree.apply(batch(json!([patch, {"op": "destroy", "id": 70000}]))?)
            .is_err()
    );
    assert_eq!(tree, before);
    tree.apply(batch(json!([patch]))?)?;
    assert_eq!(
        retained(&tree).map(tansy_core::OutlineRow::level),
        Some(4096)
    );
    assert_eq!(
        retained(&tree).map(tansy_core::OutlineRow::expanded),
        Some(true)
    );
    let before = retained(&tree);
    tree.apply(batch(
        json!([{"op": "patch", "id": node, "props": {"outline_row": "keep"}}]),
    )?)?;
    assert_eq!(retained(&tree), before);
    let Some(NodeKind::Element(Kind::View(list_props))) =
        tree.get(list).map(tansy_core::NodeRef::kind)
    else {
        return Err("missing list".into());
    };
    assert!(list_props.list.as_ref().is_some_and(|list| list.outline));
    let Some(NodeKind::Element(Kind::View(props))) = tree.get(node).map(tansy_core::NodeRef::kind)
    else {
        return Err("missing View".into());
    };
    let serialized = serde_json::to_value(props)?;
    let decoded: Props = serde_json::from_value(serialized)?;
    assert_eq!(*props, decoded);
    tree.apply(batch(
        json!([{"op": "patch", "id": node, "props": {"outline_row": "reset"}}]),
    )?)?;
    assert_eq!(retained(&tree), None);
    Ok(())
}

#[test]
fn disclosure_is_ordered_discrete_and_fixed_size() -> Result<(), Box<dyn std::error::Error>> {
    let event: Event = serde_json::from_value(json!({
        "node": 65536,
        "kind": "disclosure",
        "rows_revision": 0,
        "index": 0,
        "action": "right",
        "recursive": false,
        "input": "keyboard",
        "priority": "discrete"
    }))?;
    assert_eq!(event.kind.priority(), Priority::Discrete);
    assert_eq!(event.kind.delivery(), Delivery::Ordered);
    assert_eq!(event.kind.payload_bytes(), 0);
    let reason = Reason::OutlineRow { id: event.node };
    assert_eq!(
        serde_json::to_value(&reason)?,
        json!({"code": "outline_row", "id": 65536})
    );
    assert_eq!(
        serde_json::from_value::<Reason>(serde_json::to_value(&reason)?)?,
        reason
    );
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    println!(
        "Props={} PropsPatch={}",
        size_of::<Props>(),
        size_of::<PropsPatch>()
    );
    Ok(())
}

#[test]
fn non_view_patch_rejects_reset_and_set_but_accepts_keep() -> Result<(), Box<dyn std::error::Error>>
{
    for kind in [
        json!({"text": {}}),
        json!({"text_input": {}}),
        json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
        json!({"activity_indicator": {}}),
        json!({"slider": {}}),
    ] {
        let mut tree = Tree::new();
        tree.apply(batch(json!([{"op": "create", "id": 65536, "kind": kind}]))?)?;
        tree.apply(batch(
            json!([{"op": "patch", "id": 65536, "props": {"outline_row": "keep"}}]),
        )?)?;
        for patch in [
            json!("reset"),
            json!({"set": {"level": 1, "expandable": false, "expanded": false}}),
        ] {
            let before = tree.clone();
            let result = tree.apply(batch(
                json!([{"op": "patch", "id": 65536, "props": {"outline_row": patch}}]),
            )?);
            assert!(matches!(
                result,
                Err(tansy_core::ApplyError::Op {
                    reason: Reason::Kind { .. },
                    ..
                })
            ));
            assert_eq!(tree, before);
        }
    }
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0)?)?;
    let result = tree.apply(batch(
        json!([{"op": "patch", "id": 0, "props": {"outline_row": "reset"}}]),
    )?);
    assert!(matches!(
        result,
        Err(tansy_core::ApplyError::Op {
            reason: Reason::Kind { .. },
            ..
        })
    ));
    Ok(())
}

/// `object` with `key` inserted or replaced.
fn with(mut object: Value, key: &str, value: Value) -> Value {
    if let Some(map) = object.as_object_mut() {
        map.insert(key.into(), value);
    }
    object
}

fn row(level: u32) -> Value {
    json!({"level": level, "expandable": true, "expanded": false})
}

fn view(id: u64, props: &Value) -> Value {
    json!({"op": "create", "id": id, "kind": {"view": props}})
}

fn append(parent: u64, child: u64) -> Value {
    json!({"op": "append", "parent": parent, "child": child})
}

fn remove(parent: u64, child: u64) -> Value {
    json!({"op": "remove", "parent": parent, "child": child})
}

fn destroy(id: u64) -> Value {
    json!({"op": "destroy", "id": id})
}

fn patch(id: u64, props: &Value) -> Value {
    json!({"op": "patch", "id": id, "props": props})
}

fn reset_row() -> Value {
    json!({"outline_row": "reset"})
}

fn set_row(level: u32) -> Value {
    json!({"outline_row": {"set": row(level)}})
}

/// A selectable list config without the outline flag.
fn plain_list() -> Value {
    json!({"axis": "vertical", "item_extent": 20, "selection": {"mode": "single"}})
}

const LIST: u64 = 65536;

const OTHER_LIST: u64 = 65540;

const PLAIN_VIEW: u64 = 65541;

/// One `[at, remove, insert]` logical splice.
type Splice = [u32; 3];

/// The revision and logical count of one selectable list.
#[derive(Clone, Copy, Default)]
struct RowSpace {
    revision: u64,
    count: u32,
}

/// Row spaces a batch moves to if it is accepted, by list ID.
type PendingRows = Vec<(u64, RowSpace)>;

/// A tree plus the logical row space of each selectable list. Selectable lists need a
/// `list_rows` op in every batch that changes their children, so each batch names its
/// row edits and the session appends the ops, updating its model only on success.
struct Session {
    tree: Tree,
    rows: std::collections::HashMap<u64, RowSpace>,
}

impl Session {
    /// Outline list 65536 under root 0 with declared rows 65537..=65539, plus an empty
    /// outline list 65540 and a plain View 65541 under the root.
    fn mounted() -> Result<Self, Box<dyn std::error::Error>> {
        let mut session = Self {
            tree: Tree::new(),
            rows: std::collections::HashMap::new(),
        };
        session.tree.add_root(NodeId::new(0)?)?;
        let mut ops = vec![
            view(LIST, &json!({"list": outline_list()})),
            append(0, LIST),
        ];
        for id in 65537..=65539 {
            ops.extend([view(id, &json!({"outline_row": row(1)})), append(LIST, id)]);
        }
        ops.extend([
            view(OTHER_LIST, &json!({"list": outline_list()})),
            append(0, OTHER_LIST),
            view(PLAIN_VIEW, &json!({})),
            append(0, PLAIN_VIEW),
        ]);
        session.apply(ops, &[(LIST, &[[0, 0, 3]])])?;
        Ok(session)
    }

    fn batch(
        &self,
        mut ops: Vec<Value>,
        edits: &[(u64, &[Splice])],
    ) -> Result<(Batch, PendingRows), Box<dyn std::error::Error>> {
        let mut next = Vec::new();
        for (list, splices) in edits {
            let RowSpace {
                revision,
                mut count,
            } = self.rows.get(list).copied().unwrap_or_default();
            for [_, removed, inserted] in *splices {
                count = count - removed + inserted;
            }
            let revision = revision + u64::from(!splices.is_empty());
            let mut op = json!({
                "op": "list_rows",
                "id": list,
                "revision": revision,
                "count": count,
                "mounted": if count == 0 {
                    json!([])
                } else {
                    json!([{"start": 0, "count": count}])
                }
            });
            if !splices.is_empty() {
                op = with(
                    op,
                    "splices",
                    json!(
                        splices
                            .iter()
                            .map(|[at, removed, inserted]| {
                                json!({"at": at, "remove": removed, "insert": inserted})
                            })
                            .collect::<Vec<_>>()
                    ),
                );
            }
            ops.push(op);
            next.push((*list, RowSpace { revision, count }));
        }
        Ok((batch(Value::Array(ops))?, next))
    }

    fn apply(
        &mut self,
        ops: Vec<Value>,
        edits: &[(u64, &[Splice])],
    ) -> Result<ChangeSet, Box<dyn std::error::Error>> {
        let (batch, next) = self.batch(ops, edits)?;
        let changes = self.tree.apply(batch)?;
        self.rows.extend(next);
        Ok(changes)
    }

    /// Asserts the batch fails with `expected` and leaves the whole tree, including
    /// revision, budgets and row spaces, unchanged.
    fn rejects(
        &mut self,
        ops: Vec<Value>,
        edits: &[(u64, &[Splice])],
        expected: &ApplyError,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let before = self.tree.clone();
        let (batch, _) = self.batch(ops, edits)?;
        let result = self.tree.apply(batch);
        assert_eq!(result.as_ref().err(), Some(expected), "{result:?}");
        assert_eq!(self.tree, before);
        Ok(())
    }

    /// Applies to a copy, so one starting state can try several accepted batches.
    fn accepts(
        &self,
        ops: Vec<Value>,
        edits: &[(u64, &[Splice])],
    ) -> Result<ChangeSet, Box<dyn std::error::Error>> {
        let mut copy = Self {
            tree: self.tree.clone(),
            rows: self.rows.clone(),
        };
        copy.apply(ops, edits)
    }
}

fn outline_row_error(id: u64) -> Result<ApplyError, Box<dyn std::error::Error>> {
    Ok(ApplyError::Batch {
        reason: Reason::OutlineRow {
            id: NodeId::new(id)?,
        },
    })
}

fn conflict(op: usize, id: u64) -> Result<ApplyError, Box<dyn std::error::Error>> {
    Ok(ApplyError::Op {
        op,
        reason: Reason::Conflict {
            id: NodeId::new(id)?,
        },
    })
}

#[test]
fn outline_lists_reject_conflicting_config_on_create_and_set()
-> Result<(), Box<dyn std::error::Error>> {
    let with = |key: &str, value: Value| with(outline_list(), key, value);
    let mut no_selection = outline_list();
    if let Some(object) = no_selection.as_object_mut() {
        object.remove("selection");
    }
    let conflicting = [
        with("axis", json!("horizontal")),
        no_selection,
        with("reorder", json!(true)),
        with(
            "row_metadata",
            json!([{"index": 0, "kind": "item", "sticky": true}]),
        ),
        with("row_metadata", json!([{"index": 0, "kind": "header"}])),
        with(
            "row_metadata",
            json!([{"index": 0, "kind": "header", "sticky": true}]),
        ),
        with("row_metadata", json!([{"index": 0, "kind": "decoration"}])),
    ];
    let mut session = Session::mounted()?;
    for config in &conflicting {
        // Create: the second op conflicts, so the first op rolls back too.
        session.rejects(
            vec![
                view(70000, &json!({})),
                view(70001, &json!({"list": config})),
            ],
            &[],
            &conflict(1, 70001)?,
        )?;
        // A whole config set on a live outline list, after a valid declaration patch.
        session.rejects(
            vec![
                patch(65537, &set_row(2)),
                patch(LIST, &json!({"list": {"set": config}})),
            ],
            &[],
            &conflict(1, LIST)?,
        )?;
        // Without the flag the same config passes the conflict check.
        let mut plain = config.clone();
        if let Some(object) = plain.as_object_mut() {
            object.remove("outline");
        }
        let result = Tree::new().apply(batch(json!([view(LIST, &json!({"list": plain}))]))?);
        assert!(
            !matches!(
                result,
                Err(ApplyError::Op {
                    reason: Reason::Conflict { .. },
                    ..
                })
            ),
            "{result:?}"
        );
    }
    // Every other combination is accepted: estimated sizing, windowed, multiple selection.
    for windowed in [false, true] {
        let mut config = outline_list();
        if let Some(object) = config.as_object_mut() {
            object.remove("item_extent");
            object.insert("estimated_item_extent".into(), json!(28));
            object.insert("selection".into(), json!({"mode": "multiple"}));
            if windowed {
                object.insert("windowed".into(), json!(true));
            }
        }
        Tree::new().apply(batch(json!([view(LIST, &json!({"list": config}))]))?)?;
    }
    Ok(())
}

#[test]
fn outline_rows_must_end_the_batch_on_a_direct_outline_list_child()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::mounted()?;
    let declared = json!({"outline_row": row(3)});
    // Detached, under a plain View, under the root, under a plain selectable list, and
    // one level below an outline row.
    for (ops, edits) in [
        (vec![view(70000, &declared)], vec![]),
        (
            vec![view(70000, &declared), append(PLAIN_VIEW, 70000)],
            vec![],
        ),
        (vec![view(70000, &declared), append(0, 70000)], vec![]),
        (vec![view(70000, &declared), append(65537, 70000)], vec![]),
        (
            vec![
                view(69999, &json!({"list": plain_list()})),
                append(0, 69999),
                view(70000, &declared),
                append(69999, 70000),
            ],
            vec![(69999, &[[0, 0, 1]][..])],
        ),
    ] {
        session.rejects(ops, &edits, &outline_row_error(70000)?)?;
    }
    // A set on a live but misplaced View fails the same way.
    session.rejects(
        vec![patch(PLAIN_VIEW, &set_row(1))],
        &[],
        &outline_row_error(PLAIN_VIEW)?,
    )?;
    // The smallest failing ID wins regardless of op order.
    session.rejects(
        vec![
            view(70000, &json!({})),
            view(70001, &declared),
            append(PLAIN_VIEW, 70001),
            patch(70000, &set_row(1)),
        ],
        &[],
        &outline_row_error(70000)?,
    )?;
    // Created and destroyed in the same batch, created and appended, created and
    // inserted: accepted.
    session.accepts(
        vec![
            view(70000, &declared),
            destroy(70000),
            view(70001, &declared),
            append(OTHER_LIST, 70001),
            view(70002, &declared),
            json!({"op": "insert", "parent": LIST, "child": 70002, "before": 65538}),
        ],
        &[(OTHER_LIST, &[[0, 0, 1]]), (LIST, &[[1, 0, 1]])],
    )?;
    Ok(())
}

#[test]
fn same_batch_reparent_removal_and_reset_are_judged_at_batch_end()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::mounted()?;
    let out: &[Splice] = &[[1, 1, 0]];
    // Leaving the outline list for a plain View, the root, nowhere, or another outline
    // list and then nowhere, fails.
    for (ops, edits) in [
        (
            vec![remove(LIST, 65538), append(PLAIN_VIEW, 65538)],
            vec![(LIST, out)],
        ),
        (
            vec![remove(LIST, 65538), append(0, 65538)],
            vec![(LIST, out)],
        ),
        (vec![remove(LIST, 65538)], vec![(LIST, out)]),
        (
            vec![
                remove(LIST, 65538),
                append(OTHER_LIST, 65538),
                remove(OTHER_LIST, 65538),
            ],
            vec![(LIST, out), (OTHER_LIST, &[][..])],
        ),
        (
            vec![remove(LIST, 65539), remove(LIST, 65538)],
            vec![(LIST, &[[1, 2, 0]][..])],
        ),
    ] {
        session.rejects(ops, &edits, &outline_row_error(65538)?)?;
    }
    // A reset followed by a set while detached fails again.
    session.rejects(
        vec![
            remove(LIST, 65538),
            patch(65538, &reset_row()),
            patch(65538, &set_row(1)),
        ],
        &[(LIST, out)],
        &outline_row_error(65538)?,
    )?;
    // Each of these ends valid: moved to another outline list, moved via a plain View
    // and back, removed and reset, reset and moved, removed and destroyed.
    for (ops, edits) in [
        (
            vec![remove(LIST, 65538), append(OTHER_LIST, 65538)],
            vec![(LIST, out), (OTHER_LIST, &[[0, 0, 1]][..])],
        ),
        (
            vec![
                remove(LIST, 65538),
                append(PLAIN_VIEW, 65538),
                remove(PLAIN_VIEW, 65538),
                append(LIST, 65538),
            ],
            vec![(LIST, &[[1, 1, 0], [2, 0, 1]][..])],
        ),
        (
            vec![remove(LIST, 65538), patch(65538, &reset_row())],
            vec![(LIST, out)],
        ),
        (
            vec![
                patch(65538, &reset_row()),
                remove(LIST, 65538),
                append(PLAIN_VIEW, 65538),
            ],
            vec![(LIST, out)],
        ),
        (vec![remove(LIST, 65538), destroy(65538)], vec![(LIST, out)]),
    ] {
        session.accepts(ops, &edits)?;
    }
    // Destroying the whole list destroys its rows: nothing is left to own.
    session.apply(vec![remove(0, LIST), destroy(LIST)], &[])?;
    assert!(session.tree.get(NodeId::new(65537)?).is_none());
    Ok(())
}

#[test]
fn removing_the_list_flag_requires_resetting_or_removing_rows()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::mounted()?;
    for (list_patch, still_selectable) in [
        (json!({"list": {"set": plain_list()}}), true),
        (json!({"list": "reset"}), false),
    ] {
        // Only a selectable list still owns a row space to edit.
        let edit = |splices: &'static [Splice]| -> Vec<(u64, &'static [Splice])> {
            if still_selectable {
                vec![(LIST, splices)]
            } else {
                vec![]
            }
        };
        // Orphaned rows fail with the smallest one, here below a new misplaced row.
        session.rejects(
            vec![
                view(70000, &json!({"outline_row": row(1)})),
                patch(LIST, &list_patch),
            ],
            &[],
            &outline_row_error(65537)?,
        )?;
        session.rejects(
            vec![patch(LIST, &list_patch), patch(65537, &reset_row())],
            &[],
            &outline_row_error(65538)?,
        )?;
        // A row removed after the flag went away still has to be dealt with.
        session.rejects(
            vec![
                patch(LIST, &list_patch),
                patch(65537, &reset_row()),
                patch(65539, &reset_row()),
                remove(LIST, 65538),
            ],
            &edit(&[[1, 1, 0]]),
            &outline_row_error(65538)?,
        )?;
        // Every row reset, or reset or removed and destroyed: accepted.
        session.accepts(
            vec![
                patch(LIST, &list_patch),
                patch(65537, &reset_row()),
                patch(65538, &reset_row()),
                patch(65539, &reset_row()),
            ],
            &[],
        )?;
        session.accepts(
            vec![
                patch(65537, &reset_row()),
                remove(LIST, 65538),
                destroy(65538),
                patch(LIST, &list_patch),
                remove(LIST, 65539),
                destroy(65539),
            ],
            &edit(&[[1, 2, 0]]),
        )?;
    }
    // Removing and restoring the flag in one batch leaves the rows valid. The restored
    // selectable list starts a fresh row space, so it declares its rows again.
    session.tree.clone().apply(batch(json!([
        patch(LIST, &json!({"list": "reset"})),
        patch(LIST, &json!({"list": {"set": outline_list()}})),
        {"op": "list_rows", "id": LIST, "revision": 1, "count": 3,
         "mounted": [{"start": 0, "count": 3}], "splices": [{"at": 0, "remove": 0, "insert": 3}]}
    ]))?)?;
    // A list patch that keeps the flag needs nothing from the rows.
    let wider = with(outline_list(), "item_extent", json!(24));
    session.apply(vec![patch(LIST, &json!({"list": {"set": wider}}))], &[])?;
    Ok(())
}

#[test]
fn rollback_after_valid_outline_patches_restores_everything()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::mounted()?;
    let multiple = with(outline_list(), "selection", json!({"mode": "multiple"}));
    let valid = vec![
        patch(65537, &set_row(4096)),
        patch(65538, &reset_row()),
        patch(LIST, &json!({"list": {"set": multiple}})),
        view(70000, &json!({"outline_row": row(2)})),
        append(OTHER_LIST, 70000),
        remove(LIST, 65539),
        append(OTHER_LIST, 65539),
    ];
    let edits: [(u64, &[Splice]); 2] = [(LIST, &[[2, 1, 0]]), (OTHER_LIST, &[[0, 0, 2]])];
    // An op error after the valid patches.
    let mut ops = valid.clone();
    ops.push(destroy(80000));
    session.rejects(
        ops,
        &edits,
        &ApplyError::Op {
            op: valid.len(),
            reason: Reason::Missing {
                id: NodeId::new(80000)?,
            },
        },
    )?;
    // A batch-end outline error after the same valid patches.
    let mut ops = valid.clone();
    ops.push(remove(OTHER_LIST, 70000));
    session.rejects(
        ops,
        &[(LIST, &[[2, 1, 0]]), (OTHER_LIST, &[[0, 0, 1]])],
        &outline_row_error(70000)?,
    )?;
    // Touched scratch from the rejected batches does not leak into the next one.
    assert!(session.apply(vec![], &[])?.live.is_empty());
    session.apply(valid, &edits)?;
    Ok(())
}

fn live(changes: &ChangeSet, id: u64) -> Option<NodeChange> {
    changes
        .live
        .iter()
        .copied()
        .find(|change| change.id.get() == id)
}

#[test]
fn only_real_declaration_and_flag_changes_set_change_flags()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::mounted()?;
    // Equal re-declaration of a row and of the list flag reports nothing.
    let changes = session.apply(
        vec![
            patch(65537, &set_row(1)),
            patch(LIST, &json!({"list": {"set": outline_list()}})),
        ],
        &[],
    )?;
    assert_eq!(live(&changes, 65537), None);
    assert_eq!(live(&changes, LIST), None);
    // A changed field, and a reset, set the outline row bit; equal values do not.
    for (props, expected) in [
        (
            json!({"outline_row": {"set": {"level": 1, "expandable": true, "expanded": true}}}),
            true,
        ),
        (set_row(2), true),
        (set_row(2), false),
        (reset_row(), true),
    ] {
        let changes = session.apply(vec![patch(65537, &props)], &[])?;
        let change = live(&changes, 65537);
        assert_eq!(change.is_some_and(NodeChange::outline_row), expected);
        assert!(change.is_none_or(|change| !change.style && !change.list && !change.children));
    }
    // A change reverted within the batch reports nothing.
    let changes = session.apply(
        vec![patch(65538, &set_row(7)), patch(65538, &set_row(1))],
        &[],
    )?;
    assert_eq!(live(&changes, 65538), None);
    // Ordinary patches leave the bit clear.
    let changes = session.apply(vec![patch(65538, &json!({"hidden": {"set": true}}))], &[])?;
    assert!(live(&changes, 65538).is_some_and(|change| change.hidden && !change.outline_row()));
    // The list flag reports through `list` both ways, once its rows are reset.
    let changes = session.apply(
        vec![
            patch(65538, &reset_row()),
            patch(65539, &reset_row()),
            patch(LIST, &json!({"list": {"set": plain_list()}})),
        ],
        &[],
    )?;
    assert!(live(&changes, LIST).is_some_and(|change| change.list && !change.outline_row()));
    let changes = session.apply(
        vec![patch(LIST, &json!({"list": {"set": outline_list()}}))],
        &[],
    )?;
    assert!(live(&changes, LIST).is_some_and(|change| change.list));
    Ok(())
}

#[test]
fn created_rows_report_outline_bit_only_for_final_declarations()
-> Result<(), Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    let row = json!({"level":1,"expandable":false,"expanded":false});
    let changes = tree.apply(batch(json!([
        {"op":"create","id":65536,"kind":{"view":{"list":outline_list()}}},
        {"op":"create","id":65537,"kind":{"view":{"outline_row":row}}},
        {"op":"append","parent":65536,"child":65537},
        {"op":"create","id":65538,"kind":{"view":{}}},
        {"op":"patch","id":65538,"props":{"outline_row":{"set":row}}},
        {"op":"append","parent":65536,"child":65538},
        {"op":"create","id":65539,"kind":{"view":{"outline_row":row}}},
        {"op":"patch","id":65539,"props":{"outline_row":"reset"}},
        {"op":"append","parent":65536,"child":65539},
        {"op":"create","id":65540,"kind":{"view":{}}},
        {"op":"create","id":65541,"kind":{"text":{}}},
        {"op":"create","id":65542,"kind":{"view":{"outline_row":row}}},
        {"op":"destroy","id":65542},
        {"op":"list_rows","id":65536,"revision":1,"count":3,
         "mounted":[{"start":0,"count":3}],"splices":[{"at":0,"remove":0,"insert":3}]}
    ]))?)?;
    for id in 65536..=65541 {
        let change = live(&changes, id).ok_or("missing created node")?;
        assert!(change.created);
        assert_eq!(change.outline_row(), matches!(id, 65537 | 65538));
        assert_eq!(change.split(), change.outline_row());
    }
    assert!(live(&changes, 65542).is_none());
    Ok(())
}

#[test]
fn trailing_failure_restores_outline_rows_and_selection_without_ack()
-> Result<(), Box<dyn std::error::Error>> {
    let mut session = Session::mounted()?;
    session.apply(
        vec![json!({
            "op": "set_list_selection", "id": LIST, "expected_revision": 0,
            "ranges": [{"start": 1, "count": 1}], "anchor": 1, "cursor": 1
        })],
        &[],
    )?;
    let before = session.tree.clone();
    let request = json!({
        "op": "set_list_selection", "id": LIST, "expected_revision": 1,
        "ranges": [{"start": 0, "count": 1}], "anchor": 0, "cursor": 0
    });
    let ops = vec![patch(65537, &set_row(4)), request];
    let (mut rejected, _) = session.batch(ops.clone(), &[(LIST, &[[0, 1, 1]])])?;
    rejected.ops.push(tansy_core::Op::Destroy {
        id: NodeId::new(80000)?,
    });
    assert!(session.tree.apply(rejected).is_err());
    assert_eq!(session.tree, before);
    let quiet = session.apply(vec![], &[])?;
    assert!(quiet.selection_events.is_empty());
    assert!(quiet.live.is_empty());
    // The rejected request must not consume its expected revision or suppress its ack.
    let accepted = session.apply(ops, &[])?;
    assert_eq!(accepted.selection_events.len(), 1);
    assert_eq!(
        session
            .tree
            .list_selection(NodeId::new(LIST)?)
            .ok_or("selection")?
            .cursor(),
        Some(0)
    );
    Ok(())
}
