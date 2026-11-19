// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use super::*;
use serde_json::{Value, json};

const ROWS: u64 = 20_000;

const ROW_VISITS: usize = 20_000;

const LIST: u64 = 65536;

fn apply(tree: &mut Tree, ops: Vec<Value>) -> Result<ChangeSet, ApplyError> {
    let mut object = serde_json::Map::new();
    object.insert("version".into(), json!(PROTOCOL_VERSION));
    object.insert("ops".into(), Value::Array(ops));
    let batch = serde_json::from_value(Value::Object(object)).expect("valid test batch");
    tree.apply(batch)
}

fn visits() -> usize {
    OUTLINE_VALIDATIONS.with(|count| count.replace(0))
}

fn rows_op(revision: u64, count: u64, splice: [u64; 3]) -> Value {
    let [at, remove, insert] = splice;
    json!({"op":"list_rows","id":LIST,"revision":revision,"count":count,
        "mounted":[{"start":0,"count":count}],
        "splices":[{"at":at,"remove":remove,"insert":insert}]})
}

fn mount(outline: bool) -> Tree {
    let mut config = json!({"axis":"vertical","item_extent":20,"selection":{"mode":"single"}});
    let mut declaration = json!({});
    if outline {
        if let Some(object) = config.as_object_mut() {
            object.insert("outline".into(), json!(true));
        }
        declaration = json!({"outline_row":{"level":1,"expandable":false,"expanded":false}});
    }
    let mut ops = vec![json!({"op":"create","id":LIST,"kind":{"view":{"list":config}}})];
    for row in LIST + 1..=LIST + ROWS {
        ops.push(json!({"op":"create","id":row,"kind":{"view":declaration}}));
        ops.push(json!({"op":"append","parent":LIST,"child":row}));
    }
    ops.push(rows_op(1, ROWS, [0, 0, ROWS]));
    let mut tree = Tree::new();
    visits();
    assert!(apply(&mut tree, ops).is_ok());
    tree
}

#[test]
fn plain_lists_never_validate_outline_rows() {
    let mut tree = mount(false);
    assert_eq!(visits(), 0);
    let middle = LIST + ROWS / 2;
    assert!(
        apply(
            &mut tree,
            vec![
                json!({"op":"create","id":LIST + ROWS + 1,"kind":{"view":{}}}),
                json!({"op":"insert","parent":LIST,"child":LIST + ROWS + 1,"before":middle}),
                json!({"op":"remove","parent":LIST,"child":middle}),
                json!({"op":"destroy","id":middle}),
                rows_op(2, ROWS, [ROWS / 2 - 1, 1, 1]),
            ]
        )
        .is_ok()
    );
    assert_eq!(visits(), 0);
}

#[test]
fn outline_validation_is_linear_in_touched_rows_and_flag_removed_lists() {
    let mut tree = mount(true);
    assert_eq!(visits(), ROW_VISITS);
    let middle = LIST + ROWS / 2;
    // One row changes: one visit, not a scan of its 19,999 siblings.
    let declared = |level: u32| json!({"level":level,"expandable":true,"expanded":false});
    let set = |level: u32| json!({"outline_row":{"set":declared(level)}});
    assert!(
        apply(
            &mut tree,
            vec![json!({"op":"patch","id":middle,"props":set(2)})]
        )
        .is_ok()
    );
    assert_eq!(visits(), 1);
    // One row inserted in the middle, then one moved to the end.
    let inserted = LIST + ROWS + 1;
    assert!(
        apply(
            &mut tree,
            vec![
                json!({"op":"create","id":inserted,"kind":{"view":{"outline_row":declared(1)}}}),
                json!({"op":"insert","parent":LIST,"child":inserted,"before":middle}),
                rows_op(2, ROWS + 1, [ROWS / 2 - 1, 0, 1]),
            ]
        )
        .is_ok()
    );
    assert_eq!(visits(), 1);
    assert!(
        apply(
            &mut tree,
            vec![
                json!({"op":"remove","parent":LIST,"child":middle}),
                json!({"op":"append","parent":LIST,"child":middle}),
                json!({"op":"list_rows","id":LIST,"revision":3,"count":ROWS + 1,
                "mounted":[{"start":0,"count":ROWS + 1}],
                "splices":[
                    {"at":ROWS / 2,"remove":1,"insert":0},
                    {"at":ROWS,"remove":0,"insert":1}
                ]}),
            ]
        )
        .is_ok()
    );
    assert_eq!(visits(), 1);
    // Removed and destroyed rows, flag-keeping list patches and ordinary row
    // patches visit nothing.
    assert!(
        apply(
            &mut tree,
            vec![
                json!({"op":"remove","parent":LIST,"child":inserted}),
                json!({"op":"destroy","id":inserted}),
                json!({"op":"patch","id":LIST + 1,"props":{"hidden":{"set":true}}}),
                json!({"op":"patch","id":LIST,"props":{"list":{"set":{
                    "axis":"vertical","item_extent":24,"outline":true,
                    "selection":{"mode":"single"}
                }}}}),
                rows_op(4, ROWS, [ROWS / 2 - 1, 1, 0]),
            ]
        )
        .is_ok()
    );
    assert_eq!(visits(), 0);
    // Removing the flag twice in one batch scans the children once. A rejected
    // batch (one row left declared) and an accepted one (all reset) cost the same.
    let plain = json!({"list":{"set":{
        "axis":"vertical","item_extent":20,"selection":{"mode":"single"}
    }}});
    let mut ops = vec![
        json!({"op":"patch","id":LIST,"props":plain}),
        json!({"op":"patch","id":LIST,"props":plain}),
    ];
    ops.extend(
        (LIST + 2..=LIST + ROWS)
            .map(|row| json!({"op":"patch","id":row,"props":{"outline_row":"reset"}})),
    );
    let before = tree.clone();
    assert_eq!(
        apply(&mut tree, ops.clone()).err(),
        Some(ApplyError::Batch {
            reason: Reason::OutlineRow {
                id: NodeId::new(LIST + 1).unwrap()
            }
        })
    );
    assert_eq!(tree, before);
    assert_eq!(visits(), ROW_VISITS);
    ops.push(json!({"op":"patch","id":LIST + 1,"props":{"outline_row":"reset"}}));
    assert!(apply(&mut tree, ops).is_ok());
    assert_eq!(visits(), ROW_VISITS);
    // Rollback's inverse links must not leave touched scratch for the next batch.
    assert!(apply(&mut tree, Vec::new()).is_ok());
    assert_eq!(visits(), 0);
}
