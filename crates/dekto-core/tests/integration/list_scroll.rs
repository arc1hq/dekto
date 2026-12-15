//! One-shot scroll requests, for lists and for Views that scroll one axis (CTL-1),
//! validate atomically against the final tree.
use crate::support::{id, wire::batch};
use dekto_core::{
    ApplyError, Batch, IndexTarget, ListScroll, MAX_SCROLL_OFFSET, NodeChange, Op,
    PROTOCOL_VERSION, Reason, ScrollError, ScrollOffset, ScrollTarget, Tree,
};
use serde_json::{Value, json};

fn list(node: u64, windowed: bool) -> Value {
    let mut config = json!({"axis":"vertical","item_extent":40});
    if windowed {
        config["windowed"] = json!(true);
    }
    json!({"op":"create","id":node,"kind":{"view":{"list":config}}})
}

fn scroll(node: u64) -> Value {
    json!({"op":"scroll_list","id":node,"end":true})
}

fn initial() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(
        json!([list(65536, false), {"op":"create","id":65537,"kind":{"raw":"old"}}]),
    ))
    .unwrap();
    tree
}

fn rejected(tree: &mut Tree, ops: Value, expected: ApplyError) {
    let before = tree.clone();
    assert_eq!(tree.apply(batch(ops)), Err(expected));
    assert_eq!(*tree, before);
    let changes = tree.apply(batch(json!([]))).unwrap();
    assert!(changes.list_scrolls.is_empty());
}

#[test]
fn sizes_and_constructors_preserve_bounds() {
    assert!(size_of::<ListScroll>() <= 40);
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<NodeChange>(), 32);
    assert_eq!(IndexTarget::new(1 << 24, 0.0, 0.0), Err(ScrollError::Row));
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -0.1, 1.1] {
        assert_eq!(
            IndexTarget::new(0, value, 0.0),
            Err(ScrollError::ViewPosition)
        );
    }
    for value in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        16_777_217.0,
        -16_777_217.0,
    ] {
        assert_eq!(
            IndexTarget::new(0, 0.0, value),
            Err(ScrollError::ViewOffset)
        );
    }
    for value in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -0.5,
        1_125_899_906_842_625.0,
    ] {
        assert_eq!(ScrollOffset::new(value), Err(ScrollError::Offset));
    }
    assert_eq!(
        ScrollOffset::new(-0.0).unwrap(),
        ScrollOffset::new(0.0).unwrap()
    );
}

#[test]
fn scroll_only_revision_and_text_fast_path_deliver_once() {
    let mut tree = initial();
    let revision = tree.revision();
    let changes = tree.apply(batch(json!([scroll(65536)]))).unwrap();
    assert_eq!(tree.revision(), revision + 1);
    assert!(changes.live.is_empty());
    assert_eq!(
        changes.list_scrolls,
        vec![ListScroll {
            id: id(65536),
            target: ScrollTarget::End,
            animated: false
        }]
    );
    let changes = tree
        .apply(batch(
            json!([{"op":"text","id":65537,"text":"new"},scroll(65536)]),
        ))
        .unwrap();
    assert_eq!(changes.list_scrolls.len(), 1);
    assert!(changes.live.iter().any(|change| change.text));
    assert!(
        tree.apply(batch(json!([])))
            .unwrap()
            .list_scrolls
            .is_empty()
    );
}

#[test]
fn op_errors_and_final_target_errors_rollback_and_clear_scratch() {
    let mut tree = initial();
    rejected(
        &mut tree,
        json!([scroll(65536), scroll(65536)]),
        ApplyError::Op {
            op: 1,
            reason: Reason::ScrollRequest { id: id(65536) },
        },
    );
    rejected(
        &mut tree,
        json!([scroll(99999)]),
        ApplyError::Op {
            op: 0,
            reason: Reason::Missing { id: id(99999) },
        },
    );
    for ops in [
        json!([scroll(0)]),
        json!([scroll(65537)]),
        json!([scroll(65536),{"op":"destroy","id":65536}]),
        json!([scroll(65536),{"op":"patch","id":65536,"props":{"list":"reset"}}]),
        json!([{"op":"patch","id":65536,"props":{"style":{"set":{"opacity":0.5}}}},{"op":"scroll_list","id":65536,"index":0}]),
    ] {
        let target = if ops[0]["id"] == 0 {
            id(0)
        } else if ops[0]["id"] == 65537 {
            id(65537)
        } else {
            id(65536)
        };
        rejected(
            &mut tree,
            ops,
            ApplyError::Batch {
                reason: Reason::ScrollRequest { id: target },
            },
        );
    }
    rejected(
        &mut tree,
        json!([{"op":"create","id":65538,"kind":{"view":{}}},scroll(65538),{"op":"destroy","id":65538}]),
        ApplyError::Batch {
            reason: Reason::ScrollRequest { id: id(65538) },
        },
    );
    rejected(
        &mut tree,
        json!([scroll(65537), scroll(0)]),
        ApplyError::Batch {
            reason: Reason::ScrollRequest { id: id(0) },
        },
    );
}

#[test]
fn every_target_without_one_main_axis_fails_at_batch_end() {
    for kind in [
        json!({"view":{}}),
        json!({"view":{"scroll":"both"}}),
        json!({"text":{}}),
        json!({"text_input":{}}),
        json!({"slider":{}}),
        json!({"activity_indicator":{}}),
        json!({"raw":"x"}),
        json!({"image":{"source":{"request":1,"value":{"bundle":"x.png"}}}}),
    ] {
        let mut tree = Tree::new();
        rejected(
            &mut tree,
            json!([{"op":"create","id":65536,"kind":kind},scroll(65536)]),
            ApplyError::Batch {
                reason: Reason::ScrollRequest { id: id(65536) },
            },
        );
    }
}

#[test]
fn final_config_and_logical_count_win_in_either_order() {
    for scroll_first in [false, true] {
        let mut tree = Tree::new();
        let request = json!({"op":"scroll_list","id":65536,"index":9});
        let rows = json!({"op":"list_rows","id":65536,"revision":1,"count":10,"mounted":[],"splices":[{"at":0,"remove":0,"insert":10}]});
        let mut ops = vec![list(65536, true)];
        if scroll_first {
            ops.extend([request, rows]);
        } else {
            ops.extend([rows, request]);
        }
        assert_eq!(tree.apply(batch(json!(ops))).unwrap().list_scrolls.len(), 1);
    }
    let mut tree = Tree::new();
    let changes = tree
        .apply(batch(json!([
            {"op":"create","id":65536,"kind":{"view":{}}},scroll(65536),
            {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40}}}}
        ])))
        .unwrap();
    assert_eq!(changes.list_scrolls.len(), 1);
}

#[test]
fn row_and_metadata_failures_precede_scroll_validation() {
    let mut tree = Tree::new();
    rejected(
        &mut tree,
        json!([
            list(65536,true),scroll(65536),
            {"op":"list_rows","id":65536,"revision":1,"count":1,"mounted":[{"start":0,"count":1}],"splices":[{"at":0,"remove":0,"insert":1}]},
            {"op":"scroll_list","id":65536,"index":3}
        ]),
        ApplyError::Op {
            op: 3,
            reason: Reason::ScrollRequest { id: id(65536) },
        },
    );
    rejected(
        &mut tree,
        json!([
            list(65536,true),{"op":"scroll_list","id":65536,"index":3},
            {"op":"list_rows","id":65536,"revision":1,"count":1,"mounted":[{"start":0,"count":1}],"splices":[{"at":0,"remove":0,"insert":1}]}
        ]),
        ApplyError::Batch {
            reason: Reason::ListRows { id: id(65536) },
        },
    );
    rejected(
        &mut tree,
        json!([
            list(65536,false),{"op":"scroll_list","id":65536,"index":3},
            {"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":40,"row_metadata":[{"index":0,"kind":"header"}]}}}}
        ]),
        ApplyError::Batch {
            reason: Reason::ListMetadata { id: id(65536) },
        },
    );
}

#[test]
fn requests_keep_op_order_and_use_final_mounted_children() {
    let mut tree = Tree::new();
    let changes = tree
        .apply(batch(json!([
            list(65536,false),list(65537,false),scroll(65537),
            {"op":"scroll_list","id":65536,"index":0},
            {"op":"create","id":65538,"kind":{"view":{"hidden":true}}},
            {"op":"append","parent":65536,"child":65538}
        ])))
        .unwrap();
    assert_eq!(
        changes
            .list_scrolls
            .iter()
            .map(|request| request.id)
            .collect::<Vec<_>>(),
        vec![id(65537), id(65536)]
    );
}

#[test]
fn hostile_duplicate_stream_stops_at_second_op() {
    let mut tree = initial();
    let before = tree.clone();
    let request = Op::ScrollList(ListScroll {
        id: id(65536),
        target: ScrollTarget::End,
        animated: false,
    });
    assert_eq!(
        tree.apply(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![request; 100_000]
        }),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::ScrollRequest { id: id(65536) }
        })
    );
    assert_eq!(tree, before);
    assert!(
        tree.apply(batch(json!([])))
            .unwrap()
            .list_scrolls
            .is_empty()
    );
}

#[test]
fn raw_json_integer_spelling_and_precision_match_live_numbers() {
    for spelling in ["0", "-0", "0.0", "-0.0", "0e5", "16777215.0"] {
        let decoded: Op = serde_json::from_str(&format!(r#"{{"op":"scroll_list","id":65536,"index":{spelling},"view_position":0.30000000000000004,"view_offset":-0.000000000001}}"#)).unwrap();
        let Op::ScrollList(ListScroll {
            target: ScrollTarget::Index(target),
            ..
        }) = decoded
        else {
            unreachable!()
        };
        assert_eq!(
            target.view_position().to_bits(),
            0.300_000_000_000_000_04_f64.to_bits()
        );
        assert_eq!(
            target.view_offset().to_bits(),
            (-0.000_000_000_001_f64).to_bits()
        );
        assert_eq!(
            serde_json::from_value::<Op>(json!(decoded)).unwrap(),
            decoded
        );
    }
}

#[test]
fn scroll_offset_accepts_the_named_limit_and_rejects_the_next_value() {
    assert_eq!(
        ScrollOffset::new(MAX_SCROLL_OFFSET).map(ScrollOffset::get),
        Ok(MAX_SCROLL_OFFSET)
    );
    assert_eq!(
        ScrollOffset::new(MAX_SCROLL_OFFSET.next_up()),
        Err(ScrollError::Offset)
    );
}

/// A View that scrolls `scroll`, created as 65536 with `request` beside it.
fn scrolling_view(scroll: &str, request: &Value) -> Value {
    json!([{"op":"create","id":65536,"kind":{"view":{"scroll":scroll}}}, request])
}

#[test]
fn a_view_with_one_scroll_axis_takes_offset_and_end_requests() {
    let offset = ScrollTarget::Offset(ScrollOffset::new(120.5).unwrap());
    for scroll in ["vertical", "horizontal"] {
        for (request, target, animated) in [
            (
                json!({"op":"scroll_list","id":65536,"end":true}),
                ScrollTarget::End,
                false,
            ),
            (
                json!({"op":"scroll_list","id":65536,"offset":120.5}),
                offset,
                false,
            ),
            (
                json!({"op":"scroll_list","id":65536,"offset":120.5,"animated":false}),
                offset,
                false,
            ),
            (
                json!({"op":"scroll_list","id":65536,"end":true,"animated":true}),
                ScrollTarget::End,
                true,
            ),
        ] {
            let mut tree = Tree::new();
            let changes = tree.apply(batch(scrolling_view(scroll, &request))).unwrap();
            assert_eq!(
                changes.list_scrolls,
                [ListScroll {
                    id: id(65536),
                    target,
                    animated
                }],
                "{scroll}: {request}"
            );
        }
    }
}

#[test]
fn a_view_request_is_judged_by_its_final_axes() {
    let patch = |scroll: &str| json!({"op":"patch","id":65536,"props":{"scroll":{"set":scroll}}});
    for (first, last, accepted) in [
        ("none", "vertical", true),
        ("both", "horizontal", true),
        ("vertical", "both", false),
        ("horizontal", "none", false),
    ] {
        let mut tree = Tree::new();
        let mut ops = scrolling_view(first, &scroll(65536));
        ops.as_array_mut().unwrap().push(patch(last));
        let result = tree.apply(batch(ops));
        if accepted {
            assert_eq!(result.unwrap().list_scrolls.len(), 1, "{first} to {last}");
        } else {
            assert_eq!(
                result,
                Err(ApplyError::Batch {
                    reason: Reason::ScrollRequest { id: id(65536) }
                }),
                "{first} to {last}"
            );
        }
    }
}

#[test]
fn a_view_without_rows_refuses_an_index_and_a_list_refuses_animation() {
    let mut tree = Tree::new();
    for ops in [
        scrolling_view(
            "vertical",
            &json!({"op":"scroll_list","id":65536,"index":0}),
        ),
        json!([list(65536, false), {"op":"scroll_list","id":65536,"end":true,"animated":true}]),
        json!([list(65536, false), {"op":"scroll_list","id":65536,"offset":4,"animated":true}]),
        json!([list(65536, true), {"op":"scroll_list","id":65536,"end":true,"animated":true}]),
    ] {
        rejected(
            &mut tree,
            ops,
            ApplyError::Batch {
                reason: Reason::ScrollRequest { id: id(65536) },
            },
        );
    }
    // A View is bound by the one-request rule as a list is.
    rejected(
        &mut tree,
        json!([
            {"op":"create","id":65536,"kind":{"view":{"scroll":"vertical"}}},
            scroll(65536),
            scroll(65536)
        ]),
        ApplyError::Op {
            op: 2,
            reason: Reason::ScrollRequest { id: id(65536) },
        },
    );
}

#[test]
fn animated_is_an_optional_boolean_beside_every_target_and_false_is_omitted() {
    for target in [json!({"index":3}), json!({"offset":4}), json!({"end":true})] {
        let wire = |animated: Option<Value>| {
            let mut op = json!({"op":"scroll_list","id":65536});
            let fields = op.as_object_mut().unwrap();
            fields.extend(target.as_object().unwrap().clone());
            fields.extend(animated.map(|value| ("animated".to_owned(), value)));
            op
        };
        for (animated, expected) in [(None, false), (Some(false), false), (Some(true), true)] {
            let op: Op = serde_json::from_value(wire(animated.map(Value::from))).unwrap();
            let Op::ScrollList(request) = &op else {
                unreachable!()
            };
            assert_eq!(request.animated, expected);
            assert_eq!(
                json!(op).get("animated").cloned(),
                expected.then(|| json!(true))
            );
            assert_eq!(serde_json::from_value::<Op>(json!(op)).unwrap(), op);
        }
        for hostile in [json!(null), json!(1), json!("true")] {
            assert!(
                serde_json::from_value::<Op>(wire(Some(hostile.clone()))).is_err(),
                "{target}: {hostile}"
            );
        }
    }
}
