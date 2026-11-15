//! Table container and cell declarations (protocol v39) and the batch-end shape rule
//! the tree checks for every table a batch touched.
//!
//! A table is a composition, not a node kind: a View declaring `table` whose direct
//! children are one row `split` (the header) and one vertical fixed-extent list (the
//! body). Body cells declare `table_cell` and stay inert unless they sit in a body row.
use crate::{Direction, ListAxis, ListConfig, ListExtent, MAX_SPLIT_PANES, Props, ValueError};

/// Largest `table_cell.column`: one below the most panes a header split may have.
pub const MAX_TABLE_COLUMN: u32 = 255;

// The column fits a byte exactly, and names every pane ordinal a header can have.
const _: () = assert!(MAX_TABLE_COLUMN as usize == MAX_SPLIT_PANES - 1);
const _: () = assert!(MAX_TABLE_COLUMN == u8::MAX as u32);

/// View-only table container declaration. `{}` is the all-default table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(from = "crate::protocol::MapOnly<TableWire>"))]
pub struct Table {
    /// Whether native paints alternating row backgrounds under the body; default false.
    pub alternating: bool,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TableWire {
    #[serde(default)]
    alternating: bool,
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<TableWire>> for Table {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<TableWire>) -> Self {
        Self {
            alternating: wire.alternating,
        }
    }
}

/// View-only body cell declaration: the header pane ordinal this cell is laid out
/// under. Construction guarantees `column <= MAX_TABLE_COLUMN`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<TableCellWire>")
)]
pub struct TableCell {
    column: u8,
}

impl TableCell {
    /// Accepts a column in `0..=MAX_TABLE_COLUMN`.
    ///
    /// # Errors
    /// Returns `OutOfRange` for a larger column.
    pub fn new(column: u32) -> Result<Self, ValueError> {
        u8::try_from(column)
            .map(|column| Self { column })
            .map_err(|_| ValueError::OutOfRange {
                value: f64::from(column),
                minimum: 0.0,
                maximum: f64::from(MAX_TABLE_COLUMN),
            })
    }

    /// The in-flow header pane ordinal this cell names.
    #[must_use]
    pub const fn column(self) -> u8 {
        self.column
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TableCellWire {
    column: u32,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<TableCellWire>> for TableCell {
    type Error = ValueError;

    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<TableCellWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.column)
    }
}

/// Whether a list config can be a table body: vertical, fixed extent, not an outline.
fn is_table_body(config: &ListConfig) -> bool {
    config.axis == ListAxis::Vertical
        && matches!(config.extent, ListExtent::Fixed(_))
        && !config.outline
}

#[cfg(test)]
thread_local! {
    // Direct children read by the shape rule; lets tests prove the work is bounded.
    pub(crate) static SHAPE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The v39 shape rule over a table's direct children, given as their common props
/// (`None` for a Raw child): exactly one child carries `split`, and it is a row split
/// (the header); exactly one carries `list`, and it is a table body. Other children
/// carry neither and are allowed. Reads each child once and stops at the first child
/// that makes the shape invalid.
pub(crate) fn shape_valid<'tree>(children: impl Iterator<Item = Option<&'tree Props>>) -> bool {
    let mut header = false;
    let mut body = false;
    for props in children {
        #[cfg(test)]
        SHAPE_VISITS.with(|visits| visits.set(visits.get() + 1));
        let Some(props) = props else {
            continue;
        };
        if let Some(split) = &props.split {
            if header || split.direction != Direction::Row {
                return false;
            }
            header = true;
        }
        // `conflict` keeps `split` and `list` off one View, so a child is at most one.
        if let Some(config) = props.list.as_deref() {
            if body || !is_table_body(config) {
                return false;
            }
            body = true;
        }
    }
    header && body
}

#[cfg(all(test, feature = "serde"))]
mod tests {
    use super::SHAPE_VISITS;
    use crate::{
        ApplyError, Batch, ChangeSet, Kind, NodeChange, NodeId, Op, PROTOCOL_VERSION, Props,
        PropsPatch, Reason, Table, TableCell, Tree, ViewDeclarations, ViewPatch,
    };
    use serde_json::{Value, json};

    const TABLE: u64 = 65_536;
    const HEADER: u64 = 65_537;
    const BODY: u64 = 65_538;

    fn batch(ops: Value) -> Batch {
        let mut object = serde_json::Map::new();
        object.insert("version".into(), json!(PROTOCOL_VERSION));
        object.insert("ops".into(), ops);
        serde_json::from_value(Value::Object(object))
            .unwrap_or_else(|error| unreachable!("valid test batch: {error}"))
    }

    fn apply(tree: &mut Tree, ops: Value) -> Result<ChangeSet, ApplyError> {
        tree.apply(batch(ops))
    }

    fn id(value: u64) -> NodeId {
        NodeId::new(value).unwrap_or_else(|error| unreachable!("valid id: {error}"))
    }

    fn rooted() -> Tree {
        let mut tree = Tree::new();
        tree.add_root(id(0))
            .unwrap_or_else(|error| unreachable!("root: {error}"));
        tree
    }

    fn create(node: u64, view: &Value) -> Value {
        json!({"op": "create", "id": node, "kind": {"view": view}})
    }

    fn append(parent: u64, child: u64) -> Value {
        json!({"op": "append", "parent": parent, "child": child})
    }

    fn header() -> Value {
        json!({"split": {"direction": "row"}})
    }

    fn body() -> Value {
        json!({"list": {"axis": "vertical", "item_extent": 24}})
    }

    /// A rooted, valid table with a header (`HEADER`) and a body (`BODY`).
    fn mounted() -> Tree {
        let mut tree = rooted();
        let result = apply(
            &mut tree,
            json!([
                create(TABLE, &json!({"table": {}})),
                create(HEADER, &header()),
                create(BODY, &body()),
                append(TABLE, HEADER),
                append(TABLE, BODY),
                append(0, TABLE),
            ]),
        );
        assert!(result.is_ok(), "{result:?}");
        tree
    }

    fn rejects(tree: &mut Tree, ops: Value, expected: &ApplyError) {
        let before = tree.clone();
        let result = apply(tree, ops);
        assert_eq!(result.as_ref().err(), Some(expected), "{result:?}");
        assert_eq!(*tree, before, "a rejected batch rolls back");
    }

    fn table_error(node: u64) -> ApplyError {
        ApplyError::Batch {
            reason: Reason::Table { id: id(node) },
        }
    }

    fn change(changes: &ChangeSet, node: u64) -> Option<NodeChange> {
        changes
            .live
            .iter()
            .copied()
            .find(|change| change.id == id(node))
    }

    #[test]
    fn declarations_decode_exactly_and_serialize_every_field() {
        let table: Table = serde_json::from_value(json!({})).unwrap_or_default();
        assert_eq!(table, Table { alternating: false });
        assert_eq!(json!(table), json!({"alternating": false}));
        let table: Result<Table, _> = serde_json::from_value(json!({"alternating": true}));
        assert_eq!(table.ok(), Some(Table { alternating: true }));
        for invalid in [
            json!(null),
            json!([]),
            json!([true]),
            json!({"alternating": null}),
            json!({"alternating": 1}),
            json!({"alternating": "true"}),
            json!({"striped": true}),
        ] {
            assert!(
                serde_json::from_value::<Table>(invalid.clone()).is_err(),
                "{invalid}"
            );
        }
        for column in [0, 1, 255] {
            let cell: Result<TableCell, _> = serde_json::from_value(json!({"column": column}));
            assert_eq!(
                cell.as_ref().ok().map(|cell| u32::from(cell.column())),
                Some(column)
            );
            assert_eq!(
                cell.ok().map(|cell| json!(cell)),
                Some(json!({"column": column}))
            );
        }
        for invalid in [
            json!(null),
            json!([]),
            json!([0]),
            json!({}),
            json!({"column": 256}),
            json!({"column": -1}),
            json!({"column": 1.5}),
            json!({"column": "1"}),
            json!({"column": null}),
            json!({"column": 0, "row": 0}),
        ] {
            assert!(
                serde_json::from_value::<TableCell>(invalid.clone()).is_err(),
                "{invalid}"
            );
        }
        assert!(TableCell::new(256).is_err());
        assert_eq!(TableCell::new(255).map(TableCell::column), Ok(255));
    }

    // `Node` stays 168 bytes: `tree::tests::node_record_size_stays_compact`.
    #[test]
    fn record_sizes_hold() {
        assert_eq!(size_of::<Props>(), 64);
        assert_eq!(size_of::<NodeChange>(), 32);
    }

    #[test]
    fn rust_built_non_views_reject_both_declarations_with_kind() {
        for (wire, table) in [
            json!({"text": {}}),
            json!({"text_input": {}}),
            json!({"image": {"source": {"request": 1, "value": {"bundle": "a.png"}}}}),
            json!({"activity_indicator": {}}),
            json!({"slider": {}}),
            json!({"stepper": {}}),
        ]
        .into_iter()
        .flat_map(|wire| [(wire.clone(), true), (wire, false)])
        {
            let mut kind: Kind = serde_json::from_value(wire.clone())
                .unwrap_or_else(|error| unreachable!("{wire}: {error}"));
            let props = match &mut kind {
                Kind::Text(props) => props,
                Kind::TextInput(input) => &mut input.props,
                Kind::Image(image) => &mut image.props,
                Kind::ActivityIndicator(indicator) => &mut indicator.props,
                Kind::Stepper(stepper) => &mut stepper.props,
                Kind::Slider(slider) => &mut slider.props,
                Kind::View(_) | Kind::Raw(_) => unreachable!("only non-Views with props"),
            };
            **props = ViewDeclarations {
                table: table.then_some(Table::default()),
                table_cell: (!table).then(|| TableCell::new(0).unwrap_or_else(|_| unreachable!())),
                ..ViewDeclarations::default()
            };
            {
                let mut tree = rooted();
                let result = tree.apply(Batch {
                    version: PROTOCOL_VERSION,
                    ops: vec![Op::Create {
                        id: id(TABLE),
                        kind,
                    }],
                });
                assert_eq!(
                    result.err(),
                    Some(ApplyError::Op {
                        op: 0,
                        reason: Reason::Kind { id: id(TABLE) }
                    })
                );
            }
        }
        // A non-keep patch on a Text, a Raw or a root fails with `kind` and rolls back.
        let mut tree = rooted();
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op": "create", "id": TABLE, "kind": {"text": {}}},
                    {"op": "create", "id": HEADER, "kind": {"raw": "x"}},
                ])
            )
            .is_ok()
        );
        for target in [TABLE, HEADER, 0] {
            for props in [
                json!({"table": {"set": {}}}),
                json!({"table": "reset"}),
                json!({"table_cell": {"set": {"column": 0}}}),
                json!({"table_cell": "reset"}),
            ] {
                rejects(
                    &mut tree,
                    json!([
                        {"op": "patch", "id": TABLE, "props": {"hidden": {"set": true}}},
                        {"op": "patch", "id": target, "props": props},
                    ]),
                    &ApplyError::Op {
                        op: 1,
                        reason: Reason::Kind { id: id(target) },
                    },
                );
            }
        }
        // `keep` is accepted everywhere.
        assert!(
            apply(
                &mut tree,
                json!([{"op": "patch", "id": TABLE, "props": {"table": "keep", "table_cell": "keep"}}])
            )
            .is_ok()
        );
    }

    #[test]
    fn table_conflicts_with_list_scroll_and_split_on_create_and_patch() {
        for (key, value) in [
            ("list", json!({"axis": "vertical", "item_extent": 24})),
            ("scroll", json!("vertical")),
            ("split", json!({})),
        ] {
            let declare = |entries: &[(&str, Value)]| {
                Value::Object(
                    entries
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), value.clone()))
                        .collect(),
                )
            };
            let mut tree = rooted();
            rejects(
                &mut tree,
                json!([
                    create(TABLE, &json!({})),
                    create(
                        HEADER,
                        &declare(&[(key, value.clone()), ("table", json!({}))])
                    ),
                ]),
                &ApplyError::Op {
                    op: 1,
                    reason: Reason::Conflict { id: id(HEADER) },
                },
            );
            // Adding the other declaration to a table, or a table to the other.
            let mut tree = mounted();
            rejects(
                &mut tree,
                json!([{"op": "patch", "id": TABLE, "props": declare(&[(key, json!({"set": value}))])}]),
                &ApplyError::Op {
                    op: 0,
                    reason: Reason::Conflict { id: id(TABLE) },
                },
            );
            let mut tree = rooted();
            assert!(
                apply(
                    &mut tree,
                    json!([create(HEADER, &declare(&[(key, value.clone())]))])
                )
                .is_ok()
            );
            rejects(
                &mut tree,
                json!([{"op": "patch", "id": HEADER, "props": {"table": {"set": {}}}}]),
                &ApplyError::Op {
                    op: 0,
                    reason: Reason::Conflict { id: id(HEADER) },
                },
            );
            // Replacing the other declaration with a table in one patch is no conflict;
            // the detached table then fails its shape at batch end.
            rejects(
                &mut tree,
                json!([{
                    "op": "patch",
                    "id": HEADER,
                    "props": declare(&[(key, json!("reset")), ("table", json!({"set": {}}))]),
                }]),
                &table_error(HEADER),
            );
        }
    }

    #[test]
    fn shape_rule_rejects_every_malformed_table() {
        let column = json!({"split": {"direction": "column"}});
        let horizontal = json!({"list": {"axis": "horizontal", "item_extent": 24}});
        let estimated = json!({"list": {"axis": "vertical", "estimated_item_extent": 24}});
        let outline = json!({"list": {"axis": "vertical", "item_extent": 24, "outline": true, "selection": {"mode": "single"}}});
        let cases: [&[Value]; 9] = [
            &[],
            &[header()],
            &[body()],
            &[header(), header(), body()],
            &[header(), body(), body()],
            &[column.clone(), body()],
            &[header(), horizontal],
            &[header(), estimated],
            &[header(), outline],
        ];
        for children in cases {
            let mut tree = rooted();
            let mut ops = vec![create(TABLE, &json!({"table": {}}))];
            for (offset, child) in (1..).zip(children) {
                ops.push(create(TABLE + offset, child));
                ops.push(append(TABLE, TABLE + offset));
            }
            rejects(&mut tree, ops.into(), &table_error(TABLE));
        }
        // A header with a column split beside a row header is still a second split.
        let mut tree = rooted();
        rejects(
            &mut tree,
            json!([
                create(TABLE, &json!({"table": {}})),
                create(HEADER, &header()),
                create(BODY, &body()),
                create(BODY + 1, &column),
                append(TABLE, HEADER),
                append(TABLE, BODY),
                append(TABLE, BODY + 1),
            ]),
            &table_error(TABLE),
        );
        // Other children, in any order, are allowed; a detached table is checked too.
        let mut tree = rooted();
        let result = apply(
            &mut tree,
            json!([
                create(TABLE, &json!({"table": {"alternating": true}})),
                create(HEADER, &header()),
                create(BODY, &body()),
                create(BODY + 1, &json!({"scroll": "vertical"})),
                {"op": "create", "id": BODY + 2, "kind": {"text": {}}},
                append(TABLE, BODY + 1),
                append(TABLE, BODY),
                append(TABLE, BODY + 2),
                append(TABLE, HEADER),
            ]),
        );
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn shape_rule_sees_the_final_state_of_the_batch() {
        // A header removed by a later op.
        let mut tree = mounted();
        rejects(
            &mut tree,
            json!([{"op": "remove", "parent": TABLE, "child": HEADER}]),
            &table_error(TABLE),
        );
        // A header whose split becomes a column split, or is reset.
        for split in [json!({"set": {"direction": "column"}}), json!("reset")] {
            rejects(
                &mut tree,
                json!([{"op": "patch", "id": HEADER, "props": {"split": split}}]),
                &table_error(TABLE),
            );
        }
        // A body whose list becomes horizontal or estimated, or is reset.
        for list in [
            json!({"set": {"axis": "horizontal", "item_extent": 24}}),
            json!({"set": {"axis": "vertical", "estimated_item_extent": 24}}),
            json!("reset"),
        ] {
            rejects(
                &mut tree,
                json!([{"op": "patch", "id": BODY, "props": {"list": list}}]),
                &table_error(TABLE),
            );
        }
        // A plain child that becomes a second body.
        assert!(
            apply(
                &mut tree,
                json!([create(BODY + 1, &json!({})), append(TABLE, BODY + 1)])
            )
            .is_ok()
        );
        rejects(
            &mut tree,
            json!([{"op": "patch", "id": BODY + 1, "props": {"list": {"set": {"axis": "vertical", "item_extent": 24}}}}]),
            &table_error(TABLE),
        );
        // A header moved to another table in the same batch: the source loses its
        // header, the destination gains a second one; the smaller ID is reported.
        let other = BODY + 10;
        assert!(
            apply(
                &mut tree,
                json!([
                    create(other, &json!({"table": {}})),
                    create(other + 1, &header()),
                    create(other + 2, &body()),
                    append(other, other + 1),
                    append(other, other + 2),
                ])
            )
            .is_ok()
        );
        rejects(
            &mut tree,
            json!([
                {"op": "remove", "parent": TABLE, "child": HEADER},
                append(other, HEADER),
            ]),
            &table_error(TABLE),
        );
        // Swapping the headers keeps both tables valid.
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op": "remove", "parent": TABLE, "child": HEADER},
                    {"op": "remove", "parent": other, "child": other + 1},
                    append(other, HEADER),
                    append(TABLE, other + 1),
                ])
            )
            .is_ok()
        );
        // A removed header repaired later in the batch passes.
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op": "remove", "parent": TABLE, "child": other + 1},
                    create(other + 3, &header()),
                    append(TABLE, other + 3),
                ])
            )
            .is_ok()
        );
    }

    #[test]
    fn reset_and_set_follow_the_final_declaration() {
        let mut tree = mounted();
        // Reset alone lifts the rule, so the former table may lose its header.
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op": "patch", "id": TABLE, "props": {"table": "reset"}},
                    {"op": "remove", "parent": TABLE, "child": HEADER},
                ])
            )
            .is_ok()
        );
        // A reset followed by a set in one batch is checked against the final children.
        let mut restored = tree.clone();
        rejects(
            &mut tree,
            json!([
                {"op": "patch", "id": TABLE, "props": {"table": "reset"}},
                {"op": "patch", "id": TABLE, "props": {"table": {"set": {}}}},
            ]),
            &table_error(TABLE),
        );
        assert!(
            apply(
                &mut restored,
                json!([
                    {"op": "patch", "id": TABLE, "props": {"table": "reset"}},
                    {"op": "patch", "id": TABLE, "props": {"table": {"set": {"alternating": true}}}},
                    append(TABLE, HEADER),
                ])
            )
            .is_ok()
        );
        // A table destroyed in the batch that broke it is not checked.
        let mut tree = mounted();
        assert!(
            apply(
                &mut tree,
                json!([
                    {"op": "remove", "parent": 0, "child": TABLE},
                    {"op": "remove", "parent": TABLE, "child": HEADER},
                    {"op": "destroy", "id": TABLE},
                ])
            )
            .is_ok()
        );
    }

    #[test]
    fn failed_batches_restore_declarations() {
        let mut tree = mounted();
        assert!(
            apply(
                &mut tree,
                json!([
                    create(BODY + 1, &json!({"table_cell": {"column": 3}})),
                    append(BODY, BODY + 1)
                ])
            )
            .is_ok()
        );
        let before = tree.clone();
        let result = apply(
            &mut tree,
            json!([
                {"op": "patch", "id": TABLE, "props": {"table": {"set": {"alternating": true}}}},
                {"op": "patch", "id": BODY + 1, "props": {"table_cell": {"set": {"column": 7}}}},
                {"op": "remove", "parent": TABLE, "child": BODY},
            ]),
        );
        assert_eq!(result.err(), Some(table_error(TABLE)));
        assert_eq!(tree, before);
        let declared = |node: u64| match tree.get(id(node)).map(crate::NodeRef::kind) {
            Some(crate::NodeKind::Element(Kind::View(props))) => (props.table, props.table_cell),
            _ => (None, None),
        };
        assert_eq!(declared(TABLE), (Some(Table { alternating: false }), None));
        assert_eq!(declared(BODY + 1).1.map(TableCell::column), Some(3));
    }

    #[test]
    fn change_bit_reports_net_declaration_changes() {
        let mut tree = rooted();
        let changes = apply(
            &mut tree,
            json!([
                create(TABLE, &json!({"table": {}})),
                create(HEADER, &header()),
                create(BODY, &body()),
                create(BODY + 1, &json!({"table_cell": {"column": 0}})),
                create(BODY + 2, &json!({})),
                append(TABLE, HEADER),
                append(TABLE, BODY),
                append(BODY, BODY + 2),
                append(BODY + 2, BODY + 1),
            ]),
        )
        .unwrap_or_else(|error| unreachable!("{error}"));
        // Created declarations report the bit; a created plain View does not.
        for node in [TABLE, BODY + 1] {
            assert!(change(&changes, node).is_some_and(|change| change.created && change.table()));
        }
        assert!(change(&changes, BODY + 2).is_some_and(|change| !change.table()));
        let flagged = |tree: &mut Tree, ops: Value, node: u64| {
            let changes = apply(tree, ops).unwrap_or_else(|error| unreachable!("{error}"));
            change(&changes, node).is_some_and(|change| change.table() && change.split())
        };
        let set = |node: u64, key: &str, value: Value| {
            let mut props = serde_json::Map::new();
            props.insert(key.into(), value);
            json!({"op": "patch", "id": node, "props": props})
        };
        assert!(flagged(
            &mut tree,
            json!([set(TABLE, "table", json!({"set": {"alternating": true}}))]),
            TABLE
        ));
        // Equal re-declarations, including `{}` against the full default form.
        assert!(!flagged(
            &mut tree,
            json!([set(TABLE, "table", json!({"set": {"alternating": true}}))]),
            TABLE
        ));
        assert!(!flagged(
            &mut tree,
            json!([set(BODY + 1, "table_cell", json!({"set": {"column": 0}}))]),
            BODY + 1
        ));
        assert!(flagged(
            &mut tree,
            json!([set(BODY + 1, "table_cell", json!({"set": {"column": 1}}))]),
            BODY + 1
        ));
        assert!(flagged(
            &mut tree,
            json!([set(BODY + 1, "table_cell", json!("reset"))]),
            BODY + 1
        ));
        // Changes reverted within the batch report nothing.
        assert!(!flagged(
            &mut tree,
            json!([
                set(TABLE, "table", json!({"set": {}})),
                set(TABLE, "table", json!({"set": {"alternating": true}})),
                set(BODY + 2, "table_cell", json!({"set": {"column": 2}})),
                set(BODY + 2, "table_cell", json!("reset")),
            ]),
            TABLE
        ));
        let changes = apply(
            &mut tree,
            json!([
                set(BODY + 2, "table_cell", json!({"set": {"column": 2}})),
                set(BODY + 2, "table_cell", json!("reset")),
            ]),
        )
        .unwrap_or_else(|error| unreachable!("{error}"));
        assert!(change(&changes, BODY + 2).is_none_or(|change| !change.table()));
        // A Rust-built patch carries the same semantics as the wire form.
        let changes = tree
            .apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Patch {
                    id: id(TABLE),
                    props: PropsPatch {
                        view: ViewPatch {
                            table: crate::Patch::Set(Table { alternating: false }),
                            ..ViewPatch::default()
                        }
                        .into(),
                        ..PropsPatch::default()
                    },
                }],
            })
            .unwrap_or_else(|error| unreachable!("{error}"));
        assert!(change(&changes, TABLE).is_some_and(NodeChange::table));
    }

    #[test]
    fn cells_are_never_shape_checked() {
        // Cells anywhere (under a plain View, a detached View, nested below a cell)
        // are inert, so row churn never fails a batch.
        let mut tree = mounted();
        let result = apply(
            &mut tree,
            json!([
                create(BODY + 1, &json!({"table_cell": {"column": 255}})),
                create(BODY + 2, &json!({"table_cell": {"column": 0}})),
                create(BODY + 3, &json!({"table_cell": {"column": 1}})),
                append(BODY + 1, BODY + 2),
                append(HEADER, BODY + 3),
            ]),
        );
        assert!(result.is_ok(), "{result:?}");
        SHAPE_VISITS.with(|visits| visits.set(0));
        let result = apply(
            &mut tree,
            json!([
                {"op": "patch", "id": BODY + 2, "props": {"table_cell": {"set": {"column": 9}}}},
                {"op": "remove", "parent": BODY + 1, "child": BODY + 2},
            ]),
        );
        assert!(result.is_ok(), "{result:?}");
        SHAPE_VISITS.with(|visits| assert_eq!(visits.get(), 0));
    }

    #[test]
    fn shape_work_is_bounded_by_affected_tables_with_a_20k_row_body() {
        const ROWS: u64 = 20_000;
        let first_row = BODY + 1;
        let mut tree = rooted();
        let mut ops = vec![
            create(TABLE, &json!({"table": {}})),
            create(HEADER, &header()),
            create(BODY, &body()),
            append(TABLE, HEADER),
            append(TABLE, BODY),
            append(0, TABLE),
        ];
        for row in first_row..first_row + ROWS {
            ops.push(create(row, &json!({})));
            ops.push(append(BODY, row));
        }
        SHAPE_VISITS.with(|visits| visits.set(0));
        let result = apply(&mut tree, ops.into());
        assert!(result.is_ok(), "{result:?}");
        // The mount reads the table's two children, not the body's rows.
        SHAPE_VISITS.with(|visits| assert_eq!(visits.replace(0), 2));
        let cell = first_row + ROWS;
        let unaffected = [
            json!([
                create(cell, &json!({"table_cell": {"column": 0}})),
                append(first_row, cell)
            ]),
            json!([{"op": "patch", "id": first_row, "props": {"hidden": {"set": true}}}]),
            json!([{"op": "remove", "parent": BODY, "child": first_row + 1}]),
            json!([{"op": "insert", "parent": BODY, "child": first_row + 1, "before": first_row}]),
            json!([{"op": "patch", "id": BODY, "props": {"style": {"set": {"grow": 1}}}}]),
            json!([{"op": "patch", "id": HEADER, "props": {"hidden": {"set": true}}}]),
        ];
        for ops in unaffected {
            let result = apply(&mut tree, ops.clone());
            assert!(result.is_ok(), "{ops}: {result:?}");
            SHAPE_VISITS.with(|visits| assert_eq!(visits.replace(0), 0, "{ops}"));
        }
        // Touching the table, a header or the body's list reads only the two children.
        let affected = [
            json!([{"op": "patch", "id": TABLE, "props": {"table": {"set": {"alternating": true}}}}]),
            json!([{"op": "patch", "id": HEADER, "props": {"split": {"set": {"thickness": 2}}}}]),
            json!([{"op": "patch", "id": BODY, "props": {"list": {"set": {"axis": "vertical", "item_extent": 28}}}}]),
        ];
        for ops in affected {
            let result = apply(&mut tree, ops.clone());
            assert!(result.is_ok(), "{ops}: {result:?}");
            SHAPE_VISITS.with(|visits| assert_eq!(visits.replace(0), 2, "{ops}"));
        }
    }
}
