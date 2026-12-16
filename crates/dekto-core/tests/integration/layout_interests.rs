//! `stick_to_end`, `at_end_change` and `layout_change` (CTL-1), and `default_action`
//! (HUE-1), which the same rules check: which kinds take each prop, how a patch changes and
//! reports it, the two events, and which pending values a commit makes void.
use crate::support::{
    id,
    wire::{apply, batch, rejects},
};
use dekto_core::{
    ApplyError, Batch, ChangeSet, Channel, Delivery, Event, EventKind, Finite, Kind, LayoutChange,
    MAX_MAGNITUDE, NodeChange, NodeKind, NonNegative, Op, PROTOCOL_VERSION, Priority, Props,
    PropsPatch, Reason, SliderProps, StepperProps, Tree,
};
use serde_json::{Value, json};

const NODE: u64 = 65_536;

/// One of the four props and where it belongs.
struct Interest {
    name: &'static str,
    /// The kinds that take it.
    kinds: &'static [&'static str],
    read: fn(&Props) -> bool,
    write: fn(&mut Props),
    reported: fn(&NodeChange) -> bool,
}

const INTERESTS: [Interest; 4] = [
    Interest {
        name: "stick_to_end",
        kinds: &["view"],
        read: |props| props.stick_to_end,
        write: |props| props.stick_to_end = true,
        reported: |change| change.scroll,
    },
    Interest {
        name: "at_end_change",
        kinds: &["view"],
        read: |props| props.at_end_change,
        write: |props| props.at_end_change = true,
        reported: |change| change.scroll,
    },
    Interest {
        name: "layout_change",
        kinds: &["view", "text", "text_input", "image"],
        read: |props| props.layout_change,
        write: |props| props.layout_change = true,
        reported: |change| change.press,
    },
    Interest {
        name: "default_action",
        kinds: &["view"],
        read: |props| props.default_action,
        write: |props| props.default_action = true,
        reported: |change| change.default_action(),
    },
];

/// Every kind with props, as its smallest wire value.
fn kinds() -> [(&'static str, Value); 7] {
    [
        ("view", json!({})),
        ("text", json!({})),
        ("text_input", json!({})),
        (
            "image",
            json!({"source": {"request": 1, "value": {"bundle": "a.png"}}}),
        ),
        ("slider", json!({})),
        ("stepper", json!({})),
        ("activity_indicator", json!({})),
    ]
}

/// A `create` of `NODE` with `fields` added to the kind's smallest props.
fn create(kind: &str, fields: Value) -> Value {
    let (_, mut props) = kinds().into_iter().find(|(name, _)| *name == kind).unwrap();
    let Value::Object(fields) = fields else {
        unreachable!("fields are an object")
    };
    props.as_object_mut().unwrap().extend(fields);
    json!({"op": "create", "id": NODE, "kind": {kind: props}})
}

fn patch(fields: Value) -> Value {
    let mut op = json!({"op": "patch", "id": NODE});
    op["props"] = fields;
    op
}

/// A tree holding `NODE`, a `kind` with `fields`.
fn tree_with(kind: &str, fields: Value) -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(&mut tree, json!([create(kind, fields)])).unwrap();
    tree
}

fn props_of(tree: &Tree) -> &Props {
    match tree.get(id(NODE)).unwrap().kind() {
        NodeKind::Element(Kind::View(props) | Kind::Text(props)) => props,
        NodeKind::Element(Kind::TextInput(input)) => &input.props,
        NodeKind::Element(Kind::Image(image)) => &image.props,
        other => unreachable!("takes none of these props: {other:?}"),
    }
}

/// The one change of `changes`, which must be on `NODE`.
fn only_change(changes: &ChangeSet) -> NodeChange {
    let [change] = changes.live.as_slice() else {
        unreachable!("one change expected: {:?}", changes.live)
    };
    assert_eq!(change.id, id(NODE));
    *change
}

#[test]
fn records_keep_their_sizes() {
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<NodeChange>(), 32);
}

#[test]
fn each_prop_is_created_patched_and_reset_on_the_kinds_that_take_it() {
    for interest in &INTERESTS {
        let name = interest.name;
        for kind in interest.kinds {
            let case = format!("{name} on {kind}");
            for declared in [false, true] {
                let tree = tree_with(kind, json!({name: declared}));
                assert_eq!((interest.read)(props_of(&tree)), declared, "{case}");
            }
            let mut tree = tree_with(kind, json!({}));
            assert!(!(interest.read)(props_of(&tree)), "{case}");
            // Each step states the patch, the value after it and whether it is a change.
            for (value, expected, changed) in [
                (json!({"set": true}), true, true),
                (json!({"set": true}), true, false),
                (json!("keep"), true, false),
                (json!("reset"), false, true),
                (json!("reset"), false, false),
                (json!({"set": true}), true, true),
                (json!({"set": false}), false, true),
            ] {
                let step = format!("{case}: {value}");
                let changes = apply(&mut tree, json!([patch(json!({name: value}))])).unwrap();
                assert_eq!((interest.read)(props_of(&tree)), expected, "{step}");
                if changed {
                    let change = only_change(&changes);
                    assert!((interest.reported)(&change), "{step}: {change:?}");
                    // Declaring an interest restyles and lays out nothing.
                    assert!(!change.style && !change.layout_style, "{step}: {change:?}");
                } else {
                    assert!(changes.live.is_empty(), "{step}: {:?}", changes.live);
                }
            }
        }
    }
}

/// Only keys read `default_action`: it shares the focus group's bit, which refreshes no
/// pixel, and a created node that declares it reports the bit too, so native can index the
/// declarations without reading the props of every created node.
#[test]
fn default_action_reports_the_focus_bit_alone_and_at_creation() {
    for declared in [false, true] {
        let mut tree = Tree::new();
        let ops = json!([create("view", json!({"default_action": declared}))]);
        let change = only_change(&apply(&mut tree, ops).unwrap());
        assert!(change.created);
        assert_eq!(change.default_action(), declared);
        let toggle = json!([patch(json!({"default_action": {"set": !declared}}))]);
        let change = only_change(&apply(&mut tree, toggle).unwrap());
        assert!(change.default_action() && !change.created);
        let paints = [change.press, change.focusable, change.scroll, change.list];
        assert!(!paints.contains(&true), "{change:?}");
    }
}

#[test]
fn one_prop_never_changes_another_and_a_net_zero_batch_reports_nothing() {
    for interest in &INTERESTS {
        let name = interest.name;
        let mut tree = tree_with("view", json!({}));
        apply(&mut tree, json!([patch(json!({name: {"set": true}}))])).unwrap();
        for other in &INTERESTS {
            assert_eq!(
                (other.read)(props_of(&tree)),
                other.name == name,
                "{name} set, {} read",
                other.name
            );
        }
        let changes = apply(
            &mut tree,
            json!([
                patch(json!({name: "reset"})),
                patch(json!({name: {"set": true}}))
            ]),
        )
        .unwrap();
        assert!(changes.live.is_empty(), "{name}");
        assert!(changes.retired_channels.is_empty(), "{name}");
    }
}

#[test]
fn every_other_kind_refuses_the_prop_at_create() {
    for interest in &INTERESTS {
        let name = interest.name;
        for (kind, _) in kinds() {
            for value in [true, false] {
                let decoded = serde_json::from_value::<Op>(create(kind, json!({name: value})));
                assert_eq!(
                    decoded.is_ok(),
                    interest.kinds.contains(&kind),
                    "{name}: {value} on {kind}"
                );
            }
        }
    }
}

#[test]
fn every_other_kind_refuses_the_prop_in_a_patch_and_the_batch_rolls_back() {
    for interest in &INTERESTS {
        let name = interest.name;
        for (kind, _) in kinds() {
            if interest.kinds.contains(&kind) {
                continue;
            }
            for value in [json!({"set": true}), json!({"set": false}), json!("reset")] {
                let mut tree = tree_with(kind, json!({}));
                rejects(
                    &mut tree,
                    json!([
                        patch(json!({"hidden": {"set": true}})),
                        patch(json!({name: value}))
                    ]),
                    1,
                    Reason::Kind { id: id(NODE) },
                );
                // "keep" names no change, so every kind takes it.
                apply(&mut tree, json!([patch(json!({name: "keep"}))])).unwrap();
            }
        }
        // A window root and raw text have no props to patch.
        let mut tree = Tree::new();
        tree.add_root(id(0)).unwrap();
        apply(
            &mut tree,
            json!([{"op": "create", "id": NODE, "kind": {"raw": "text"}}]),
        )
        .unwrap();
        for node in [0, NODE] {
            rejects(
                &mut tree,
                json!([{"op": "patch", "id": node, "props": {name: {"set": true}}}]),
                0,
                Reason::Kind { id: id(node) },
            );
        }
    }
}

#[test]
fn rust_built_creates_are_checked_like_decoded_ones() {
    for interest in &INTERESTS {
        let mut props = Props::default();
        (interest.write)(&mut props);
        let mut slider = SliderProps::default();
        (interest.write)(&mut slider.props);
        let mut stepper = StepperProps::default();
        (interest.write)(&mut stepper.props);
        let mut indicator = dekto_core::ActivityIndicatorProps::default();
        (interest.write)(&mut indicator.props);
        let mut input = dekto_core::TextInputProps::default();
        (interest.write)(&mut input.props);
        for (name, kind) in [
            ("view", Kind::View(props.clone())),
            ("text", Kind::Text(props)),
            ("text_input", Kind::TextInput(Box::new(input))),
            ("slider", Kind::Slider(Box::new(slider))),
            ("stepper", Kind::Stepper(Box::new(stepper))),
            (
                "activity_indicator",
                Kind::ActivityIndicator(Box::new(indicator)),
            ),
        ] {
            let mut tree = Tree::new();
            let result = tree.apply(Batch {
                version: PROTOCOL_VERSION,
                ops: vec![Op::Create { id: id(NODE), kind }],
            });
            if interest.kinds.contains(&name) {
                assert!(result.is_ok(), "{} on {name}: {result:?}", interest.name);
            } else {
                assert_eq!(
                    result,
                    Err(ApplyError::Op {
                        op: 0,
                        reason: Reason::Kind { id: id(NODE) }
                    }),
                    "{} on {name}",
                    interest.name
                );
            }
        }
    }
}

/// A Text stores the View's props too, and its wire form has no field for these, so writing
/// one must fail instead of dropping it.
#[test]
fn a_text_that_carries_a_prop_it_does_not_take_is_not_written() {
    for interest in &INTERESTS {
        let mut props = Props::default();
        (interest.write)(&mut props);
        assert_eq!(
            serde_json::to_value(Kind::Text(props)).is_ok(),
            interest.kinds.contains(&"text"),
            "{}",
            interest.name
        );
    }
}

#[test]
fn only_a_boolean_is_a_value() {
    for interest in &INTERESTS {
        let name = interest.name;
        for value in [json!(null), json!(0), json!(1), json!("true"), json!({})] {
            for kind in interest.kinds {
                assert!(
                    serde_json::from_value::<Op>(create(kind, json!({name: value}))).is_err(),
                    "{name}: {value} on {kind}"
                );
            }
            for patched in [json!({"set": value}), value.clone()] {
                assert!(
                    serde_json::from_value::<Op>(patch(json!({name: patched}))).is_err(),
                    "patch {name}: {patched}"
                );
            }
        }
    }
}

#[test]
fn ops_round_trip_and_leave_out_a_prop_that_is_false() {
    for interest in &INTERESTS {
        let name = interest.name;
        for kind in interest.kinds {
            for declared in [false, true] {
                let op: Op = serde_json::from_value(create(kind, json!({name: declared}))).unwrap();
                let wire = serde_json::to_value(&op).unwrap();
                let written = wire["kind"][kind].get(name);
                assert_eq!(
                    written,
                    declared.then_some(&json!(true)),
                    "{name} on {kind}"
                );
                assert_eq!(serde_json::from_value::<Op>(wire).unwrap(), op);
            }
        }
        for value in [json!({"set": true}), json!({"set": false}), json!("reset")] {
            let op: Op = serde_json::from_value(patch(json!({name: value}))).unwrap();
            let wire = serde_json::to_value(&op).unwrap();
            assert_eq!(wire["props"][name], value);
            assert_eq!(serde_json::from_value::<Op>(wire).unwrap(), op);
        }
    }
}

/// A list declaration of either shape with `fields` added.
fn list(windowed: bool, fields: Value) -> Value {
    let mut config = json!({"axis": "vertical", "item_extent": 40});
    if windowed {
        config["windowed"] = json!(true);
    }
    let Value::Object(fields) = fields else {
        unreachable!("fields are an object")
    };
    config.as_object_mut().unwrap().extend(fields);
    config
}

#[test]
fn a_list_stores_stick_to_end_in_its_own_declaration() {
    for windowed in [false, true] {
        for declared in [None, Some(false), Some(true)] {
            let fields = declared.map_or_else(|| json!({}), |value| json!({"stick_to_end": value}));
            let config = list(windowed, fields);
            let mut tree = tree_with("view", json!({"list": config}));
            let props = props_of(&tree);
            assert_eq!(
                props.list.as_ref().unwrap().stick_to_end,
                declared == Some(true)
            );
            assert!(!props.stick_to_end, "the View prop is another declaration");
            let op: Op = serde_json::from_value(create("view", json!({"list": config}))).unwrap();
            let wire = serde_json::to_value(&op).unwrap();
            assert_eq!(
                wire["kind"]["view"]["list"].get("stick_to_end"),
                (declared == Some(true)).then_some(&json!(true)),
            );
            assert_eq!(serde_json::from_value::<Op>(wire).unwrap(), op);
            // The list flag reports a change to it, like every other field of the config.
            let toggled = list(windowed, json!({"stick_to_end": declared != Some(true)}));
            let changes =
                apply(&mut tree, json!([patch(json!({"list": {"set": toggled}}))])).unwrap();
            let change = only_change(&changes);
            assert!(change.list && !change.scroll, "{change:?}");
        }
        for value in [json!(null), json!(0), json!(1), json!("true")] {
            let config = list(windowed, json!({"stick_to_end": value}));
            assert!(
                serde_json::from_value::<Op>(create("view", json!({"list": config}))).is_err(),
                "{value}"
            );
        }
    }
}

fn frame_wire() -> Value {
    json!({
        "node": NODE, "kind": "layout_change",
        "x": -0.5, "y": 2.25, "width": 320, "height": 0,
        "priority": "continuous"
    })
}

fn at_end_wire(at_end: bool) -> Value {
    json!({"node": NODE, "kind": "at_end_change", "at_end": at_end, "priority": "continuous"})
}

#[test]
fn both_events_are_continuous_latest_values_on_their_own_channels() {
    let frame = EventKind::LayoutChange(LayoutChange {
        x: Finite::new(-0.5).unwrap(),
        y: Finite::new(2.25).unwrap(),
        width: NonNegative::new(320.0).unwrap(),
        height: NonNegative::new(0.0).unwrap(),
    });
    for (kind, channel, wire) in [
        (frame, Channel::Layout, frame_wire()),
        (
            EventKind::AtEndChange { at_end: true },
            Channel::AtEnd,
            at_end_wire(true),
        ),
        (
            EventKind::AtEndChange { at_end: false },
            Channel::AtEnd,
            at_end_wire(false),
        ),
    ] {
        assert_eq!(kind.priority(), Priority::Continuous);
        assert_eq!(kind.delivery(), Delivery::Latest(channel));
        assert_eq!(kind.payload_bytes(), 0);
        let event = Event {
            node: id(NODE),
            kind,
        };
        assert_eq!(
            serde_json::from_value::<Event>(wire.clone()).unwrap(),
            event
        );
        let encoded = serde_json::to_value(&event).unwrap();
        assert_eq!(serde_json::from_value::<Event>(encoded).unwrap(), event);
    }
}

#[test]
fn malformed_events_are_refused() {
    let refuse = |mut wire: Value, field: &str, value: Option<Value>| {
        let object = wire.as_object_mut().unwrap();
        match value {
            Some(value) => object.insert(field.to_owned(), value),
            None => object.remove(field),
        };
        assert!(
            serde_json::from_value::<Event>(wire.clone()).is_err(),
            "{wire}"
        );
    };
    for field in ["x", "y", "width", "height"] {
        for value in [
            json!(null),
            json!("1"),
            json!(true),
            json!(MAX_MAGNITUDE * 2.0),
        ] {
            refuse(frame_wire(), field, Some(value));
        }
        refuse(frame_wire(), field, None);
    }
    for field in ["width", "height"] {
        refuse(frame_wire(), field, Some(json!(-0.5)));
    }
    refuse(frame_wire(), "at_end", Some(json!(true)));
    refuse(frame_wire(), "priority", Some(json!("discrete")));
    for value in [json!(null), json!(0), json!(1), json!("true")] {
        refuse(at_end_wire(true), "at_end", Some(value));
    }
    refuse(at_end_wire(true), "at_end", None);
    refuse(at_end_wire(true), "x", Some(json!(0)));
    refuse(at_end_wire(true), "priority", Some(json!("discrete")));
}

#[test]
fn a_destroyed_observer_retires_its_pending_values() {
    for (kind, name) in [
        ("view", "layout_change"),
        ("text", "layout_change"),
        ("view", "at_end_change"),
    ] {
        let mut tree = tree_with(kind, json!({name: true}));
        let destroy = json!({"op": "destroy", "id": NODE});
        // A refused batch retires nothing and leaves the node its interest.
        rejects(
            &mut tree,
            json!([destroy, {"op": "destroy", "id": 99_999}]),
            1,
            Reason::Missing { id: id(99_999) },
        );
        let changes = apply(&mut tree, json!([destroy])).unwrap();
        assert_eq!(changes.retired_channels, [id(NODE)], "{name} on {kind}");
    }
    // `stick_to_end` is answered by no event.
    for fields in [json!({}), json!({"stick_to_end": true})] {
        let mut tree = tree_with("view", fields);
        let changes = apply(&mut tree, json!([{"op": "destroy", "id": NODE}])).unwrap();
        assert!(changes.retired_channels.is_empty());
    }
}

#[test]
fn giving_up_an_interest_before_the_destroy_still_retires_once() {
    for name in ["layout_change", "at_end_change"] {
        let mut tree = tree_with(
            "view",
            json!({"layout_change": true, "at_end_change": true}),
        );
        let changes = apply(
            &mut tree,
            json!([
                patch(json!({name: "reset"})),
                patch(json!({"layout_change": "reset", "at_end_change": "reset"})),
                {"op": "destroy", "id": NODE}
            ]),
        )
        .unwrap();
        assert_eq!(changes.retired_channels, [id(NODE)], "{name}");
    }
    // A node that native never saw has no pending value.
    let mut tree = Tree::new();
    let changes = apply(
        &mut tree,
        json!([
            create("view", json!({"layout_change": true, "at_end_change": true})),
            patch(json!({"layout_change": "reset"})),
            {"op": "destroy", "id": NODE}
        ]),
    )
    .unwrap();
    assert!(changes.retired_channels.is_empty());
}

/// A View or Text that gives up its last interest is no channel owner any more, so no later
/// destroy would retire the value native posted before the commit.
#[test]
fn a_survivor_that_gives_up_its_last_interest_is_retired() {
    for (kind, name) in [
        ("view", "layout_change"),
        ("text", "layout_change"),
        ("view", "at_end_change"),
    ] {
        let mut tree = tree_with(kind, json!({name: true}));
        let changes = apply(&mut tree, json!([patch(json!({name: "reset"}))])).unwrap();
        assert_eq!(changes.retired_channels, [id(NODE)], "{name} on {kind}");
        let changes = apply(&mut tree, json!([{"op": "destroy", "id": NODE}])).unwrap();
        assert!(changes.retired_channels.is_empty(), "{name} on {kind}");
    }
    // Created and given up in one commit: nothing was posted.
    let mut tree = Tree::new();
    let changes = apply(
        &mut tree,
        json!([
            create("view", json!({"layout_change": true})),
            patch(json!({"layout_change": "reset"}))
        ]),
    )
    .unwrap();
    assert!(changes.retired_channels.is_empty());
}

/// Retirement drops every channel of a node, so a survivor that still owns one keeps them
/// all: dropping its text or selection to clear a stale frame would lose a user's change.
#[test]
fn a_survivor_that_still_owns_a_channel_keeps_its_pending_values() {
    let selectable = list(
        false,
        json!({"selection": {"mode": "multiple", "allow_empty": true}}),
    );
    for (kind, fields) in [
        (
            "view",
            json!({"layout_change": true, "at_end_change": true}),
        ),
        (
            "view",
            json!({"layout_change": true, "list": list(true, json!({}))}),
        ),
        ("view", json!({"layout_change": true, "list": selectable})),
        ("view", json!({"layout_change": true, "split": {}})),
        ("text_input", json!({"layout_change": true})),
        ("image", json!({"layout_change": true})),
    ] {
        let mut tree = tree_with(kind, fields.clone());
        let changes = apply(&mut tree, json!([patch(json!({"layout_change": "reset"}))])).unwrap();
        assert!(only_change(&changes).press);
        assert!(changes.retired_channels.is_empty(), "{kind} {fields}");
        let changes = apply(&mut tree, json!([{"op": "destroy", "id": NODE}])).unwrap();
        assert_eq!(changes.retired_channels, [id(NODE)], "{kind} {fields}");
    }
}

/// A View that gives up its split and its layout interest in one commit has two reasons to
/// be retired and one entry.
#[test]
fn a_view_retired_for_two_reasons_is_listed_once() {
    let mut tree = tree_with("view", json!({"split": {}, "layout_change": true}));
    let changes = tree
        .apply(batch(json!([
            patch(json!({"split": "reset"})),
            patch(json!({"layout_change": "reset"}))
        ])))
        .unwrap();
    assert_eq!(changes.retired_channels, [id(NODE)]);
}
