//! Stepper native state, numeric rule, patches, requests, rollback and events.
#![cfg(feature = "serde")]
// Test construction and assertions intentionally panic on failure.
#![allow(clippy::unwrap_used)]
// Exact numeric outputs and revision identity are the stepper contract.
#![allow(clippy::float_cmp)]
use serde::Deserialize;
use serde_json::json;
use tansy_core::*;

const STEPPER: u64 = 65_536;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn op(value: serde_json::Value) -> Op {
    serde_json::from_value(value).unwrap()
}

fn create(node: u64, props: &serde_json::Value) -> Op {
    op(json!({"op":"create","id":node,"kind":{"stepper":props}}))
}

fn patch(node: u64, props: &serde_json::Value) -> Op {
    op(json!({"op":"patch","id":node,"props":props}))
}

fn request(node: u64, expected_revision: u64, value: f64) -> Op {
    Op::SetStepperValue(Box::new(
        StepperValueRequest::new(id(node), expected_revision, value).unwrap(),
    ))
}

/// A tree with root 0 and one Stepper `65536` mounted under it.
fn stepper(props: &serde_json::Value) -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        create(STEPPER, props),
        op(json!({"op":"append","parent":0,"child":STEPPER})),
    ]))
    .unwrap();
    tree
}

fn state(tree: &Tree, node: u64) -> (f64, u64) {
    let state = tree.stepper_state(id(node)).unwrap();
    (state.value(), state.revision())
}

fn declaration(tree: &Tree, node: u64) -> &StepperProps {
    match tree.get(id(node)).unwrap().kind() {
        NodeKind::Element(Kind::Stepper(props)) => props,
        other => unreachable!("not a stepper: {other:?}"),
    }
}

fn op_error(tree: &mut Tree, ops: Vec<Op>) -> (usize, Reason) {
    let before = tree.clone();
    let error = tree.apply(batch(ops)).unwrap_err();
    assert_eq!(*tree, before, "a failed batch changes nothing");
    match error {
        ApplyError::Op { op, reason } => (op, reason),
        ApplyError::Batch { reason } => unreachable!("batch error {reason:?}"),
    }
}

fn value_change(node: u64, value: f64, revision: u64, sync: bool) -> Event {
    Event {
        node: id(node),
        kind: EventKind::ValueChange(ValueChange::new(value, revision).unwrap().with_sync(sync)),
    }
}

fn reply(changes: &ChangeSet, node: u64) -> Option<SliderReply> {
    changes
        .live
        .iter()
        .find(|change| change.id == id(node))
        .and_then(|change| change.slider_reply)
}

#[derive(Debug, Deserialize)]
struct AdjustCase {
    note: String,
    min: f64,
    max: f64,
    step: f64,
    wraps: bool,
    value: f64,
    direction: String,
    expected: f64,
    changed: bool,
    repeatable: bool,
}

#[derive(Deserialize)]
struct AdjustFixture {
    cases: Vec<AdjustCase>,
}

#[test]
fn shared_adjust_fixture() {
    let fixture: AdjustFixture = serde_json::from_str(include_str!(
        "../../../fixtures/protocol/stepper-adjust.json"
    ))
    .unwrap();
    assert!(fixture.cases.len() >= 20);
    for case in fixture.cases {
        let mut tree = Tree::new();
        tree.apply(batch(vec![Op::Create {
            id: id(STEPPER),
            kind: Kind::Stepper(Box::new(StepperProps {
                min: case.min,
                max: case.max,
                step: case.step,
                wraps: case.wraps,
                default_value: Some(case.value),
                ..StepperProps::default()
            })),
        }]))
        .unwrap();
        let revision = tree.revision();
        let initial = state(&tree, STEPPER).0;
        assert_eq!(initial, case.value, "{}", case.note);
        assert!(
            initial != 0.0 || initial.is_sign_positive(),
            "{}: stored -0",
            case.note
        );
        let direction = match case.direction.as_str() {
            "increment" => StepperDirection::Increment,
            "decrement" => StepperDirection::Decrement,
            other => unreachable!("unknown direction {other}"),
        };
        let adjusted = tree.adjust_stepper(id(STEPPER), direction).unwrap();
        let (value, value_revision) = state(&tree, STEPPER);
        // Bit identity distinguishes +0 from -0 and catches any rounding drift.
        assert_eq!(value.to_bits(), case.expected.to_bits(), "{}", case.note);
        assert_eq!(adjusted.changed(), case.changed, "{}", case.note);
        assert_eq!(adjusted.repeatable(), case.repeatable, "{}", case.note);
        assert_eq!(value_revision, u64::from(case.changed), "{}", case.note);
        assert_eq!(tree.revision(), revision, "{}: tree revision", case.note);
    }
}

#[test]
fn adjust_follows_appkit_through_a_wrapping_cycle() {
    let mut tree = stepper(&json!({"max":10,"step":3}));
    let mut seen = Vec::new();
    for _ in 0..5 {
        tree.adjust_stepper(id(STEPPER), StepperDirection::Increment)
            .unwrap();
        seen.push(state(&tree, STEPPER).0);
    }
    assert_eq!(seen, [3.0, 6.0, 9.0, 0.0, 3.0]);
    assert_eq!(state(&tree, STEPPER).1, 5);
    tree.apply(batch(vec![patch(STEPPER, &json!({"wraps":{"set":false}}))]))
        .unwrap();
    let mut steps = Vec::new();
    for _ in 0..4 {
        let adjusted = tree
            .adjust_stepper(id(STEPPER), StepperDirection::Increment)
            .unwrap();
        steps.push((state(&tree, STEPPER).0, adjusted.repeatable()));
    }
    assert_eq!(
        steps,
        [(6.0, true), (9.0, true), (10.0, false), (10.0, false)]
    );
}

#[test]
fn adjust_refuses_missing_wrong_kind_and_disabled_without_change() {
    let mut tree = stepper(&json!({"disabled":true,"default_value":3}));
    let before = tree.clone();
    for direction in [StepperDirection::Increment, StepperDirection::Decrement] {
        assert_eq!(
            tree.adjust_stepper(id(STEPPER), direction),
            Err(StepperAdjustError::Disabled { id: id(STEPPER) })
        );
    }
    assert_eq!(
        tree.adjust_stepper(id(STEPPER + 9), StepperDirection::Increment),
        Err(StepperAdjustError::Missing {
            id: id(STEPPER + 9)
        })
    );
    assert_eq!(
        tree.adjust_stepper(id(0), StepperDirection::Increment),
        Err(StepperAdjustError::Kind { id: id(0) })
    );
    assert_eq!(tree, before);
    assert_eq!(tree.stepper_state(id(0)), None);
    tree.apply(batch(vec![patch(STEPPER, &json!({"disabled":"reset"}))]))
        .unwrap();
    assert!(
        tree.adjust_stepper(id(STEPPER), StepperDirection::Increment)
            .unwrap()
            .changed()
    );
    assert_eq!(state(&tree, STEPPER), (4.0, 1));
}

#[test]
fn create_defaults_and_clamps_without_snapping() {
    for (props, expected) in [
        (json!({}), 0.0),
        (json!({"min":-10,"max":10}), -10.0),
        (json!({"min":2,"max":2,"default_value":100}), 2.0),
        (json!({"max":10,"step":3,"default_value":4.5}), 4.5),
        (json!({"default_value":100}), 59.0),
        (json!({"min":-10,"default_value":-100}), -10.0),
        (json!({"value":100}), 59.0),
        (json!({"value":7.25}), 7.25),
        (json!({"min":-1,"default_value":-0.0}), 0.0),
    ] {
        let tree = stepper(&props);
        let (value, revision) = state(&tree, STEPPER);
        assert_eq!(value.to_bits(), f64::to_bits(expected), "{props}");
        assert_eq!(revision, 0, "{props}");
    }
    let tree = stepper(&json!({}));
    let declared = declaration(&tree, STEPPER);
    assert_eq!(
        (declared.min, declared.max, declared.step),
        (0.0, 59.0, 1.0)
    );
    assert!(declared.wraps && declared.autorepeat && declared.props.focusable);
    assert!(!declared.disabled && !declared.value_change);
    assert_eq!(declared.value, None);
}

#[test]
fn create_errors_are_typed_in_order() {
    let mut tree = Tree::new();
    let stepper = id(STEPPER);
    for (props, reason) in [
        (
            json!({"min":10,"max":0}),
            Reason::StepperRange { id: stepper },
        ),
        // Range is checked before mode.
        (
            json!({"min":10,"max":0,"value":1,"default_value":2}),
            Reason::StepperRange { id: stepper },
        ),
        (
            json!({"value":1,"default_value":2}),
            Reason::StepperMode { id: stepper },
        ),
    ] {
        assert_eq!(
            op_error(&mut tree, vec![create(STEPPER, &props)]),
            (0, reason),
            "{props}"
        );
    }
    // Rust-built declarations skip the decoder, so apply re-validates them.
    let built = |edit: fn(&mut StepperProps)| {
        let mut props = StepperProps::default();
        edit(&mut props);
        Op::Create {
            id: stepper,
            kind: Kind::Stepper(Box::new(props)),
        }
    };
    for (operation, reason) in [
        (
            built(|props| props.step = 0.0),
            Reason::StepperRange { id: stepper },
        ),
        (
            built(|props| props.step = -0.0),
            Reason::StepperRange { id: stepper },
        ),
        (
            built(|props| props.step = -1.0),
            Reason::StepperRange { id: stepper },
        ),
        (
            built(|props| props.max = f64::NAN),
            Reason::StepperRange { id: stepper },
        ),
        (
            built(|props| props.value = Some(f64::INFINITY)),
            Reason::StepperRange { id: stepper },
        ),
        (
            built(|props| props.min = -9_007_199_254_740_992.0),
            Reason::StepperRange { id: stepper },
        ),
        (
            built(|props| props.props.press = true),
            Reason::Kind { id: stepper },
        ),
        (
            built(|props| props.props.scroll = Scroll::Vertical),
            Reason::Kind { id: stepper },
        ),
    ] {
        assert_eq!(op_error(&mut tree, vec![operation]), (0, reason));
    }
}

#[test]
fn parent_child_matrix() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        op(json!({"op":"create","id":65536,"kind":{"view":{}}})),
        op(json!({"op":"append","parent":0,"child":65536})),
        create(65537, &json!({})),
        op(json!({"op":"append","parent":65536,"child":65537})),
        create(65538, &json!({})),
        op(json!({"op":"append","parent":0,"child":65538})),
    ]))
    .unwrap();
    assert_eq!(
        tree.get(id(65537)).unwrap().parent().map(NodeRef::id),
        Some(id(65536))
    );
    let parents = [
        json!({"text":{}}),
        json!({"text_input":{}}),
        json!({"slider":{}}),
        json!({"stepper":{}}),
        json!({"activity_indicator":{}}),
    ];
    for (offset, kind) in parents.iter().enumerate() {
        let parent = 65_540 + 2 * offset as u64;
        let child = parent + 1;
        let (index, reason) = op_error(
            &mut tree,
            vec![
                op(json!({"op":"create","id":parent,"kind":kind})),
                create(child, &json!({})),
                op(json!({"op":"append","parent":parent,"child":child})),
            ],
        );
        assert_eq!(
            (index, reason),
            (
                2,
                Reason::ChildKind {
                    parent: id(parent),
                    child: id(child)
                }
            ),
            "{kind}"
        );
    }
    // A stepper takes no children of any kind.
    assert_eq!(
        op_error(
            &mut tree,
            vec![
                op(json!({"op":"create","id":65560,"kind":{"view":{}}})),
                op(json!({"op":"append","parent":65538,"child":65560})),
            ],
        ),
        (
            1,
            Reason::ChildKind {
                parent: id(65538),
                child: id(65560)
            }
        )
    );
}

#[test]
fn range_patches_clamp_and_advance_only_on_change() {
    let mut tree = stepper(&json!({"default_value":50,"value_change":true}));
    let changes = tree
        .apply(batch(vec![patch(STEPPER, &json!({"max":{"set":40}}))]))
        .unwrap();
    assert_eq!(state(&tree, STEPPER), (40.0, 1));
    assert!(changes.live.first().unwrap().slider);
    assert_eq!(
        changes.slider_events,
        [value_change(STEPPER, 40.0, 1, false)]
    );
    // The value is already inside the new range: declaration changes, value does not.
    let changes = tree
        .apply(batch(vec![patch(
            STEPPER,
            &json!({"max":{"set":45},"min":{"set":-3}}),
        )]))
        .unwrap();
    assert_eq!(state(&tree, STEPPER), (40.0, 1));
    assert!(changes.live.first().unwrap().slider);
    assert!(changes.slider_events.is_empty());
    // A raised minimum clamps upward; clamping never wraps.
    tree.apply(batch(vec![patch(STEPPER, &json!({"min":{"set":42}}))]))
        .unwrap();
    assert_eq!(state(&tree, STEPPER), (42.0, 2));
    // Step and flags alone never move the value, even off any grid.
    let changes = tree
        .apply(batch(vec![patch(
            STEPPER,
            &json!({"step":{"set":7},"wraps":{"set":false},"autorepeat":{"set":false}}),
        )]))
        .unwrap();
    assert_eq!(state(&tree, STEPPER), (42.0, 2));
    assert!(changes.live.first().unwrap().slider);
    assert!(changes.slider_events.is_empty());
    let declared = declaration(&tree, STEPPER);
    assert_eq!(declared.step, 7.0);
    assert!(!declared.wraps && !declared.autorepeat);
    // An equal re-declaration reports nothing.
    let changes = tree
        .apply(batch(vec![patch(STEPPER, &json!({"step":{"set":7}}))]))
        .unwrap();
    assert!(changes.live.is_empty());
    // Unsubscribed, uncontrolled steppers clamp silently.
    let mut quiet = stepper(&json!({"default_value":50}));
    let changes = quiet
        .apply(batch(vec![patch(STEPPER, &json!({"max":{"set":40}}))]))
        .unwrap();
    assert_eq!(state(&quiet, STEPPER), (40.0, 1));
    assert!(changes.slider_events.is_empty());
    // Controlled steppers post the native clamp without a subscription.
    let mut controlled = stepper(&json!({"value":50}));
    let changes = controlled
        .apply(batch(vec![patch(STEPPER, &json!({"max":{"set":40}}))]))
        .unwrap();
    assert_eq!(
        changes.slider_events,
        [value_change(STEPPER, 40.0, 1, false)]
    );
}

#[test]
fn range_and_step_patch_errors_are_typed_and_atomic() {
    let mut tree = stepper(&json!({"default_value":5}));
    let stepper = id(STEPPER);
    for props in [
        json!({"min":{"set":60}}),
        json!({"max":{"set":-1}}),
        json!({"step":{"set":0}}),
        json!({"step":{"set":-0.0}}),
        // Range is validated on the complete prospective declaration.
        json!({"max":{"set":5},"min":{"set":6}}),
    ] {
        assert_eq!(
            op_error(&mut tree, vec![patch(STEPPER, &props)]),
            (0, Reason::StepperRange { id: stepper }),
            "{props}"
        );
    }
    // A later patch in the same batch sees the earlier one.
    assert_eq!(
        op_error(
            &mut tree,
            vec![
                patch(STEPPER, &json!({"max":{"set":4}})),
                patch(STEPPER, &json!({"min":{"set":4.5}})),
            ],
        ),
        (1, Reason::StepperRange { id: stepper })
    );
    let built = Op::Patch {
        id: stepper,
        props: PropsPatch {
            slider: Some(Box::new(SliderPatch {
                default_value: Patch::Set(f64::NAN),
                ..SliderPatch::default()
            })),
            ..PropsPatch::default()
        },
    };
    assert_eq!(
        op_error(&mut tree, vec![built]),
        (0, Reason::StepperRange { id: stepper })
    );
    assert_eq!(state(&tree, STEPPER), (5.0, 0));
}

#[test]
fn reset_restores_every_default() {
    let mut tree = stepper(&json!({
        "min":-5,"max":5,"step":2,"wraps":false,"autorepeat":false,
        "disabled":true,"value_change":true,"default_value":-4
    }));
    let changes = tree
        .apply(batch(vec![patch(
            STEPPER,
            &json!({
                "min":"reset","max":"reset","step":"reset","wraps":"reset",
                "autorepeat":"reset","disabled":"reset","value_change":"reset",
                "focusable":"reset"
            }),
        )]))
        .unwrap();
    let declared = declaration(&tree, STEPPER);
    assert_eq!(
        (declared.min, declared.max, declared.step),
        (0.0, 59.0, 1.0)
    );
    assert!(declared.wraps && declared.autorepeat && declared.props.focusable);
    assert!(!declared.disabled && !declared.value_change);
    // The reset minimum clamps -4 to 0; the now-unsubscribed stepper posts nothing.
    assert_eq!(state(&tree, STEPPER), (0.0, 1));
    assert!(changes.slider_events.is_empty());
}

#[test]
fn default_value_patches_validate_then_are_ignored() {
    let mut tree = stepper(&json!({"default_value":5}));
    let changes = tree
        .apply(batch(vec![
            patch(STEPPER, &json!({"default_value":{"set":40}})),
            patch(STEPPER, &json!({"default_value":"reset"})),
        ]))
        .unwrap();
    assert!(changes.live.is_empty());
    assert_eq!(state(&tree, STEPPER), (5.0, 0));
    assert_eq!(declaration(&tree, STEPPER).default_value, Some(5.0));
    // A string default belongs to TextInput.
    assert_eq!(
        op_error(
            &mut tree,
            vec![patch(STEPPER, &json!({"default_value":{"set":"5"}}))]
        ),
        (0, Reason::Kind { id: id(STEPPER) })
    );
}

#[test]
fn mounted_value_patches_are_mode_errors() {
    for props in [json!({"value":5}), json!({})] {
        let mut tree = stepper(&props);
        for update in [
            json!({"value":{"set":3}}),
            json!({"value":"reset"}),
            json!({"value":{"set":"3"}}),
        ] {
            assert_eq!(
                op_error(&mut tree, vec![patch(STEPPER, &update)]),
                (0, Reason::StepperMode { id: id(STEPPER) }),
                "{props} {update}"
            );
        }
    }
}

#[test]
fn target_specific_patch_restrictions() {
    let mut tree = stepper(&json!({}));
    let stepper = id(STEPPER);
    for props in [
        json!({"slide":{"set":true}}),
        json!({"slide":"reset"}),
        json!({"track_color":{"set":[1,2,3,255]}}),
        json!({"fill_color":"reset"}),
        json!({"thumb_color":"reset"}),
        json!({"press":{"set":false}}),
        json!({"press":"reset"}),
        json!({"context_menu":{"set":false}}),
        json!({"placeholder":{"set":"x"}}),
        json!({"animating":{"set":true}}),
        // Kind restrictions precede the mode check.
        json!({"slide":{"set":true},"value":{"set":1}}),
    ] {
        assert_eq!(
            op_error(&mut tree, vec![patch(STEPPER, &props)]),
            (0, Reason::Kind { id: stepper }),
            "{props}"
        );
    }
    // Common leaf props and focusable reset to true are accepted.
    tree.apply(batch(vec![patch(
        STEPPER,
        &json!({"hidden":{"set":true},"focusable":{"set":false}}),
    )]))
    .unwrap();
    tree.apply(batch(vec![patch(STEPPER, &json!({"focusable":"reset"}))]))
        .unwrap();
    assert!(declaration(&tree, STEPPER).props.focusable);
    assert!(declaration(&tree, STEPPER).props.hidden);
    // Stepper-only flags stay refused on every other numeric target.
    let mut slider = Tree::new();
    slider
        .apply(batch(vec![op(
            json!({"op":"create","id":65536,"kind":{"slider":{}}}),
        )]))
        .unwrap();
    assert_eq!(
        op_error(
            &mut slider,
            vec![patch(STEPPER, &json!({"wraps":{"set":false}}))]
        ),
        (0, Reason::Kind { id: stepper })
    );
    // Shared numeric fields still reach Slider, including its zero step.
    slider
        .apply(batch(vec![patch(STEPPER, &json!({"step":{"set":0}}))]))
        .unwrap();
}

#[test]
fn request_chain_order() {
    let mut tree = stepper(&json!({"value":10,"max":20}));
    tree.apply(batch(vec![
        create(65537, &json!({})),
        op(json!({"op":"create","id":65538,"kind":{"view":{}}})),
    ]))
    .unwrap();
    let stepper = id(STEPPER);
    // existence → kind → controlled
    assert_eq!(
        op_error(&mut tree, vec![request(65999, 0, 1.0)]),
        (0, Reason::Missing { id: id(65999) })
    );
    assert_eq!(
        op_error(&mut tree, vec![request(65538, 0, 1.0)]),
        (0, Reason::Kind { id: id(65538) })
    );
    assert_eq!(
        op_error(&mut tree, vec![request(65537, 0, 1.0)]),
        (0, Reason::StepperMode { id: id(65537) })
    );
    // ahead, then duplicate (a stale or echoing first request still counts)
    assert_eq!(
        op_error(&mut tree, vec![request(STEPPER, 1, 1.0)]),
        (0, Reason::StepperRevision { id: stepper })
    );
    assert_eq!(
        op_error(
            &mut tree,
            vec![request(STEPPER, 0, 10.0), request(STEPPER, 0, 1.0)]
        ),
        (1, Reason::StepperRevision { id: stepper })
    );
    // current changed request: clamp, advance once, ack with a sync snapshot even
    // without a subscription
    let changes = tree.apply(batch(vec![request(STEPPER, 0, 100.0)])).unwrap();
    assert_eq!(state(&tree, STEPPER), (20.0, 1));
    assert_eq!(reply(&changes, STEPPER), Some(SliderReply::Ack));
    assert!(changes.live.first().unwrap().slider);
    assert_eq!(
        changes.slider_events,
        [value_change(STEPPER, 20.0, 1, true)]
    );
    // stale: resync with the current snapshot, no mutation
    let changes = tree.apply(batch(vec![request(STEPPER, 0, 3.0)])).unwrap();
    assert_eq!(state(&tree, STEPPER), (20.0, 1));
    assert_eq!(reply(&changes, STEPPER), Some(SliderReply::Resync));
    assert!(!changes.live.first().unwrap().slider);
    assert_eq!(
        changes.slider_events,
        [value_change(STEPPER, 20.0, 1, true)]
    );
    // exact echo after clamping: nothing to send
    for value in [20.0, 25.0] {
        let changes = tree.apply(batch(vec![request(STEPPER, 1, value)])).unwrap();
        assert!(changes.live.is_empty(), "{value}");
        assert!(changes.slider_events.is_empty(), "{value}");
    }
    // a request below the range clamps without wrapping; -0 echoes +0
    tree.apply(batch(vec![request(STEPPER, 1, -100.0)]))
        .unwrap();
    assert_eq!(state(&tree, STEPPER), (0.0, 2));
    let changes = tree.apply(batch(vec![request(STEPPER, 2, -0.0)])).unwrap();
    assert!(changes.live.is_empty());
    assert!(!state(&tree, STEPPER).0.is_sign_negative());
    // requests do not change the tree revision's meaning: tree and value revisions
    // are independent
    let tree_revision = tree.revision();
    tree.adjust_stepper(stepper, StepperDirection::Increment)
        .unwrap();
    assert_eq!(tree.revision(), tree_revision);
    assert_eq!(state(&tree, STEPPER), (1.0, 3));
}

#[test]
fn disabled_steppers_accept_requests() {
    let mut tree = stepper(&json!({"value":1,"disabled":true}));
    let changes = tree.apply(batch(vec![request(STEPPER, 0, 4.0)])).unwrap();
    assert_eq!(state(&tree, STEPPER), (4.0, 1));
    assert_eq!(reply(&changes, STEPPER), Some(SliderReply::Ack));
}

#[test]
fn later_failure_rolls_back_declaration_state_revision_and_replies() {
    let mut tree = stepper(&json!({"value":30,"value_change":true}));
    tree.apply(batch(vec![create(65537, &json!({"value":5}))]))
        .unwrap();
    let before = tree.clone();
    let (index, reason) = op_error(
        &mut tree,
        vec![
            patch(STEPPER, &json!({"max":{"set":20},"wraps":{"set":false}})),
            request(65537, 0, 9.0),
            patch(STEPPER, &json!({"min":{"set":25}})),
        ],
    );
    assert_eq!(
        (index, reason),
        (2, Reason::StepperRange { id: id(STEPPER) })
    );
    assert_eq!(tree, before);
    assert_eq!(state(&tree, STEPPER), (30.0, 0));
    assert_eq!(state(&tree, 65537), (5.0, 0));
    assert!(declaration(&tree, STEPPER).wraps);
    // No reply flag or snapshot leaks into the next commit, and the per-batch
    // request set was cleared: the same request is accepted now.
    let changes = tree.apply(batch(vec![])).unwrap();
    assert!(changes.live.is_empty() && changes.slider_events.is_empty());
    let changes = tree.apply(batch(vec![request(65537, 0, 9.0)])).unwrap();
    assert_eq!(changes.slider_events, [value_change(65537, 9.0, 1, true)]);
}

#[test]
fn destroy_retires_the_value_channel_and_sends_no_reply() {
    let mut tree = stepper(&json!({"value":3}));
    let changes = tree
        .apply(batch(vec![
            request(STEPPER, 0, 4.0),
            op(json!({"op":"remove","parent":0,"child":STEPPER})),
            op(json!({"op":"destroy","id":STEPPER})),
        ]))
        .unwrap();
    assert!(changes.slider_events.is_empty());
    assert!(changes.live.iter().all(|change| change.id != id(STEPPER)));
    assert_eq!(changes.destroyed, [id(STEPPER)]);
    assert_eq!(changes.retired_channels, [id(STEPPER)]);
    assert_eq!(tree.stepper_state(id(STEPPER)), None);
    // A stepper created and destroyed in one commit owned no consumer channel.
    let changes = tree
        .apply(batch(vec![
            create(65537, &json!({"value":1})),
            request(65537, 0, 2.0),
            op(json!({"op":"destroy","id":65537})),
        ]))
        .unwrap();
    assert!(changes.retired_channels.is_empty());
    assert!(changes.slider_events.is_empty());
    assert!(changes.live.is_empty());
}

#[test]
fn created_controlled_stepper_gets_its_reply() {
    let mut tree = Tree::new();
    let changes = tree
        .apply(batch(vec![
            create(STEPPER, &json!({"value":1})),
            request(STEPPER, 0, 2.0),
        ]))
        .unwrap();
    let change = changes.live.first().unwrap();
    assert!(change.created);
    assert_eq!(change.slider_reply, Some(SliderReply::Ack));
    assert_eq!(changes.slider_events, [value_change(STEPPER, 2.0, 1, true)]);
}

#[test]
fn sync_replies_of_both_kinds_precede_native_clamps_in_op_order() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![
        op(json!({"op":"create","id":65536,"kind":{"slider":{"max":10,"default_value":8,"value_change":true}}})),
        create(65537, &json!({"default_value":30,"value_change":true})),
        op(json!({"op":"create","id":65538,"kind":{"slider":{"max":10,"value":1}}})),
        create(65539, &json!({"value":1})),
    ]))
    .unwrap();
    let changes = tree
        .apply(batch(vec![
            patch(65537, &json!({"max":{"set":20}})),
            op(json!({"op":"set_slider_value","id":65538,"expected_revision":0,"value":5})),
            patch(65536, &json!({"max":{"set":4}})),
            request(65539, 0, 6.0),
        ]))
        .unwrap();
    let (sync, native) = changes.slider_events.split_at(2);
    let mut sync = sync.to_vec();
    // Reply order within the sync group follows the unspecified live order.
    sync.sort_by_key(|event| event.node);
    assert_eq!(
        sync,
        [
            value_change(65538, 5.0, 1, true),
            value_change(65539, 6.0, 1, true)
        ]
    );
    assert_eq!(
        native,
        [
            value_change(65537, 20.0, 1, false),
            value_change(65536, 4.0, 1, false)
        ]
    );
}

#[test]
fn a_stepper_changed_twice_in_one_batch_posts_its_final_snapshot_once() {
    let mut tree = stepper(&json!({"default_value":50,"value_change":true}));
    let changes = tree
        .apply(batch(vec![
            patch(STEPPER, &json!({"max":{"set":40}})),
            patch(STEPPER, &json!({"max":{"set":30}})),
        ]))
        .unwrap();
    assert_eq!(
        changes.slider_events,
        [value_change(STEPPER, 30.0, 2, false)]
    );
}

#[test]
fn date_mode_defaults_replacement_fixed_mode_and_rollback() {
    let mut tree = stepper(&json!({"date":{}}));
    assert_eq!(state(&tree, STEPPER), (0.0, 0));
    assert_eq!(declaration(&tree, STEPPER).min, -719_162.0);
    assert_eq!(declaration(&tree, STEPPER).max, 2_932_896.0);
    tree.apply(batch(vec![patch(
        STEPPER,
        &json!({"date":{"set":{"arrows":false}}}),
    )]))
    .unwrap();
    assert!(!declaration(&tree, STEPPER).date.as_ref().unwrap().arrows);
    assert_eq!(
        op_error(
            &mut tree,
            vec![
                patch(STEPPER, &json!({"date":{"set":{"arrows":true}}})),
                patch(STEPPER, &json!({"date":"reset"})),
            ]
        ),
        (1, Reason::StepperMode { id: id(STEPPER) })
    );
    let mut numeric = stepper(&json!({}));
    for date in [json!("reset"), json!({"set":{}})] {
        assert_eq!(
            op_error(&mut numeric, vec![patch(STEPPER, &json!({"date":date}))]).1,
            Reason::StepperMode { id: id(STEPPER) }
        );
    }
    for field in ["min", "max", "default_value"] {
        for value in [0.5, -719_163.0, 2_932_897.0] {
            assert_eq!(
                op_error(
                    &mut tree,
                    vec![patch(STEPPER, &json!({field:{"set":value}}))]
                )
                .1,
                Reason::StepperRange { id: id(STEPPER) }
            );
        }
    }
    tree.apply(batch(vec![patch(
        STEPPER,
        &json!({"min":{"set":10},"max":{"set":20}}),
    )]))
    .unwrap();
    assert_eq!(state(&tree, STEPPER), (10.0, 1));
    tree.apply(batch(vec![patch(
        STEPPER,
        &json!({"min":"reset","max":"reset"}),
    )]))
    .unwrap();
    assert_eq!(declaration(&tree, STEPPER).min, -719_162.0);
    assert_eq!(declaration(&tree, STEPPER).max, 2_932_896.0);
}

#[test]
fn date_requests_validate_clamp_and_preserve_check_order() {
    let mut tree = stepper(&json!({"date":{}, "min":10,"max":20,"value":15}));
    for value in [0.5, -719_163.0, 2_932_897.0] {
        assert_eq!(
            op_error(&mut tree, vec![request(STEPPER, 0, value)]).1,
            Reason::StepperRange { id: id(STEPPER) }
        );
    }
    tree.apply(batch(vec![request(STEPPER, 0, 25.0)])).unwrap();
    assert_eq!(state(&tree, STEPPER), (20.0, 1));
    // Stale requests resync before date validation, matching the existing order.
    tree.apply(batch(vec![request(STEPPER, 0, 0.5)])).unwrap();
    assert_eq!(state(&tree, STEPPER), (20.0, 1));
    assert_eq!(
        op_error(&mut tree, vec![request(STEPPER, 2, 0.5)]).1,
        Reason::StepperRevision { id: id(STEPPER) }
    );
    assert_eq!(
        op_error(
            &mut tree,
            vec![request(STEPPER, 1, 10.0), request(STEPPER, 2, 0.5)]
        )
        .1,
        Reason::StepperRevision { id: id(STEPPER) }
    );
    assert_eq!(std::mem::size_of::<StepperProps>(), 152);
}

#[test]
fn date_generic_adjustment_ignores_numeric_step_and_wraps() {
    let mut tree =
        stepper(&json!({"date":{},"min":0,"max":2,"default_value":1,"step":0.25,"wraps":true}));
    tree.adjust_stepper(id(STEPPER), StepperDirection::Increment)
        .unwrap();
    assert_eq!(state(&tree, STEPPER), (2.0, 1));
    assert!(
        !tree
            .adjust_stepper(id(STEPPER), StepperDirection::Increment)
            .unwrap()
            .changed()
    );
    assert_eq!(state(&tree, STEPPER), (2.0, 1));
}

#[test]
fn date_create_and_patch_error_priority_and_keep() {
    let mut tree = Tree::new();
    assert_eq!(
        op_error(
            &mut tree,
            vec![create(
                STEPPER,
                &json!({"date":{},"value":0.5,"default_value":0})
            )]
        )
        .1,
        Reason::StepperRange { id: id(STEPPER) }
    );
    assert_eq!(
        op_error(
            &mut tree,
            vec![create(
                STEPPER,
                &json!({"date":{},"value":0,"default_value":0})
            )]
        )
        .1,
        Reason::StepperMode { id: id(STEPPER) }
    );
    let mut numeric = stepper(&json!({}));
    numeric
        .apply(batch(vec![patch(STEPPER, &json!({"date":"keep"}))]))
        .unwrap();
    assert_eq!(
        op_error(
            &mut numeric,
            vec![patch(STEPPER, &json!({"date":{"set":{}},"step":{"set":0}}))]
        )
        .1,
        Reason::StepperMode { id: id(STEPPER) }
    );
    let mut date = stepper(&json!({"date":{},"min":10}));
    assert_eq!(state(&date, STEPPER), (10.0, 0));
    assert_eq!(
        op_error(
            &mut date,
            vec![patch(STEPPER, &json!({"value":{"set":0.5},"date":"reset"}))]
        )
        .1,
        Reason::StepperMode { id: id(STEPPER) }
    );
    let before = declaration(&date, STEPPER).clone();
    let changes = date
        .apply(batch(vec![patch(STEPPER, &json!({"date":{"set":{}}}))]))
        .unwrap();
    assert_eq!(*declaration(&date, STEPPER), before);
    assert!(changes.live.iter().all(|change| !change.slider));
}

fn epoch(year: i32, month: i32, day: i32) -> i32 {
    days_from_civil(CivilDate { year, month, day }).unwrap()
}

#[test]
fn native_date_edits_step_segments_clamp_and_refuse_like_adjust() {
    let min = epoch(2026, 1, 10);
    let max = epoch(2026, 11, 20);
    let mut tree =
        stepper(&json!({"date":{},"min":min,"max":max,"default_value":epoch(2026, 1, 31)}));
    let revision = tree.revision();
    let step = |tree: &mut Tree, segment, direction| {
        let adjusted = tree
            .step_stepper_date(id(STEPPER), segment, direction)
            .unwrap();
        (
            state(tree, STEPPER).0,
            adjusted.changed(),
            adjusted.repeatable(),
        )
    };
    // Month Up from Jan 31 clamps the day to Feb 28: one month, not one day.
    assert_eq!(
        step(&mut tree, DateSegment::Month, StepperDirection::Increment),
        (f64::from(epoch(2026, 2, 28)), true, true)
    );
    // Year Up past max clamps to max, and the arrow then stops repeating.
    assert_eq!(
        step(&mut tree, DateSegment::Year, StepperDirection::Increment),
        (f64::from(max), true, false)
    );
    assert_eq!(
        step(&mut tree, DateSegment::Day, StepperDirection::Increment),
        (f64::from(max), false, false)
    );
    // Typed values clamp to [min, max] (A4), and an equal value does not advance.
    assert!(
        tree.set_stepper_date(id(STEPPER), epoch(2026, 1, 1))
            .unwrap()
    );
    assert_eq!(state(&tree, STEPPER), (f64::from(min), 3));
    assert!(!tree.set_stepper_date(id(STEPPER), min).unwrap());
    assert!(tree.set_stepper_date(id(STEPPER), i32::MAX).unwrap());
    assert_eq!(state(&tree, STEPPER), (f64::from(max), 4));
    assert_eq!(
        tree.revision(),
        revision,
        "native edits keep the tree revision"
    );

    let mut numeric = stepper(&json!({}));
    let before = numeric.clone();
    assert_eq!(
        numeric.set_stepper_date(id(STEPPER), 3),
        Err(StepperAdjustError::NotDate { id: id(STEPPER) })
    );
    assert_eq!(
        numeric.step_stepper_date(id(STEPPER), DateSegment::Day, StepperDirection::Increment),
        Err(StepperAdjustError::NotDate { id: id(STEPPER) })
    );
    assert_eq!(
        numeric.set_stepper_date(id(0), 3),
        Err(StepperAdjustError::Kind { id: id(0) })
    );
    assert_eq!(
        numeric.set_stepper_date(id(STEPPER + 9), 3),
        Err(StepperAdjustError::Missing {
            id: id(STEPPER + 9)
        })
    );
    assert_eq!(numeric, before);
    let mut disabled = stepper(&json!({"date":{},"disabled":true}));
    let before = disabled.clone();
    assert_eq!(
        disabled.set_stepper_date(id(STEPPER), 3),
        Err(StepperAdjustError::Disabled { id: id(STEPPER) })
    );
    assert_eq!(
        disabled.step_stepper_date(id(STEPPER), DateSegment::Year, StepperDirection::Decrement),
        Err(StepperAdjustError::Disabled { id: id(STEPPER) })
    );
    assert_eq!(disabled, before);
}
