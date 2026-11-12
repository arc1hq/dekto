//! The `tooltip` field of the accessibility declaration (protocol v25): decoding,
//! canonical storage, text budgets, rollback and the `tooltip` change flag.
#![cfg(feature = "serde")]
// Tests intentionally panic when construction or application unexpectedly fails.
#![allow(clippy::unwrap_used, clippy::panic)]

use serde_json::{Value, json};
use tansy_core::*;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap()
}

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: PROTOCOL_VERSION,
        ops,
    }
}

fn text(value: &str) -> Option<AccessibilityText> {
    AccessibilityText::new(value.to_owned()).unwrap()
}

fn declared(label: &str, tooltip: &str) -> Accessibility {
    Accessibility {
        label: text(label),
        tooltip: text(tooltip),
        ..Accessibility::default()
    }
}

fn view(node: u64, declaration: Option<Accessibility>) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(Props {
            accessibility: declaration.map(Box::new),
            ..Props::default()
        }),
    }
}

fn set(node: u64, declaration: Accessibility) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(declaration))),
            ..PropsPatch::default()
        },
    }
}

fn reset(node: u64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Reset)),
            ..PropsPatch::default()
        },
    }
}

fn declaration(tree: &Tree, node: u64) -> Option<Accessibility> {
    let NodeKind::Element(kind) = tree.get(id(node)).unwrap().kind() else {
        panic!("root has no props")
    };
    let props = match kind {
        Kind::View(props) | Kind::Text(props) => props,
        Kind::TextInput(input) => &input.props,
        Kind::Image(image) => &image.props,
        Kind::Slider(slider) => &slider.props,
        Kind::ActivityIndicator(indicator) => &indicator.props,
        Kind::Raw(_) => panic!("raw has no props"),
    };
    props.accessibility.as_deref().cloned()
}

fn decode(value: Value) -> Result<Accessibility, serde_json::Error> {
    serde_json::from_value(value)
}

/// A View, a paragraph, an inline span inside it, a `TextInput` and an Image, all
/// attached under root 0, with ids 65536 to 65540.
fn every_kind() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let image = Kind::Image(Box::new(ImageProps {
        props: Props::default(),
        source: ImageRequest {
            request: ImageRequestId::new(1).unwrap(),
            value: ImageSource::Bundle("a.png".into()),
        }
        .into(),
        resize_mode: ResizeMode::Contain,
        load_start: false,
        load: false,
        error: false,
    }));
    tree.apply(batch(vec![
        view(65536, None),
        Op::Create {
            id: id(65537),
            kind: Kind::Text(Props::default()),
        },
        Op::Create {
            id: id(65538),
            kind: Kind::Text(Props::default()),
        },
        Op::Create {
            id: id(65539),
            kind: Kind::TextInput(Box::default()),
        },
        Op::Create {
            id: id(65540),
            kind: image,
        },
        Op::Append {
            parent: id(65537),
            child: id(65538),
        },
        Op::Append {
            parent: id(0),
            child: id(65536),
        },
        Op::Append {
            parent: id(0),
            child: id(65537),
        },
        Op::Append {
            parent: id(0),
            child: id(65539),
        },
        Op::Append {
            parent: id(0),
            child: id(65540),
        },
    ]))
    .unwrap();
    tree
}

#[test]
fn tooltips_decode_round_trip_and_fail_where_labels_fail() {
    for wire in [
        json!({"tooltip": "Bold (⌘B)"}),
        json!({"role": "button", "label": "Bold", "hint": "Makes it bold", "tooltip": "Bold (⌘B)"}),
        json!({"tooltip": "a".repeat(MAX_ACCESSIBILITY_TEXT_BYTES)}),
        json!({"tooltip": "😀".repeat(MAX_ACCESSIBILITY_TEXT_BYTES / 4)}),
    ] {
        let decoded = decode(wire.clone()).unwrap();
        assert_eq!(
            decoded.tooltip.as_ref().map(AccessibilityText::as_str),
            wire.get("tooltip").and_then(Value::as_str)
        );
        assert!(!decoded.is_empty());
        assert_eq!(serde_json::to_value(&decoded).unwrap(), wire);
    }
    // Serde output omits an absent tooltip, so older declarations keep their shape.
    let untipped = serde_json::to_value(declared("Bold", "")).unwrap();
    assert_eq!(untipped, json!({"label": "Bold"}));
    // An empty tooltip equals absence, alone and beside other fields.
    assert!(decode(json!({"tooltip": ""})).unwrap().is_empty());
    assert_eq!(
        decode(json!({"label": "Bold", "tooltip": ""})).unwrap(),
        declared("Bold", "")
    );
    let created: Batch = serde_json::from_value(json!({
        "version": PROTOCOL_VERSION,
        "ops": [{"op": "create", "id": 65536, "kind": {"view": {"accessibility": {"tooltip": ""}}}}],
    }))
    .unwrap();
    let [
        Op::Create {
            kind: Kind::View(props),
            ..
        },
    ] = created.ops.as_slice()
    else {
        panic!("{created:?}")
    };
    assert_eq!(props.accessibility, None);
    for rejected in [
        Value::Null,
        json!(5),
        json!(["x"]),
        json!({}),
        json!(true),
        json!("a".repeat(MAX_ACCESSIBILITY_TEXT_BYTES + 1)),
        json!(format!(
            "{}a",
            "😀".repeat(MAX_ACCESSIBILITY_TEXT_BYTES / 4)
        )),
    ] {
        assert!(
            decode(json!({"tooltip": rejected})).is_err(),
            "{rejected:?}"
        );
    }
    assert!(decode(json!({"tooltips": "x"})).is_err());
    assert!(decode(json!({"Tooltip": "x"})).is_err());
}

#[test]
fn a_tooltip_only_declaration_is_stored_on_every_kind() {
    let mut tree = every_kind();
    for node in 65536..=65540 {
        let tooltip = declared("", "Tip");
        assert!(!tooltip.is_empty());
        tree.apply(batch(vec![set(node, tooltip.clone())])).unwrap();
        assert_eq!(declaration(&tree, node), Some(tooltip), "{node}");
    }
    assert_eq!(tree.text_bytes(), 15);
}

#[test]
fn tooltips_are_retained_text_until_replaced_reset_or_destroyed() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        view(65536, Some(declared("B", "Bold"))),
        Op::Append {
            parent: id(0),
            child: id(65536),
        },
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), 5);
    tree.apply(batch(vec![set(65536, declared("", "Bolder"))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 6);
    tree.apply(batch(vec![reset(65536)])).unwrap();
    assert_eq!(tree.text_bytes(), 0);
    tree.apply(batch(vec![set(65536, declared("", "x"))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 1);
    tree.apply(batch(vec![
        Op::Remove {
            parent: id(0),
            child: id(65536),
        },
        Op::Destroy { id: id(65536) },
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), 0);
}

#[test]
fn a_failed_batch_restores_the_old_tooltip_and_budget() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![view(65536, Some(declared("", "old")))]))
        .unwrap();
    let before = tree.clone();
    let error = tree.apply(batch(vec![
        set(
            65536,
            declared("", &"n".repeat(MAX_ACCESSIBILITY_TEXT_BYTES)),
        ),
        view(65537, Some(declared("", "created"))),
        // Patching a root fails after both earlier ops changed text accounting.
        reset(0),
    ]));
    assert_eq!(
        error,
        Err(ApplyError::Op {
            op: 2,
            reason: Reason::Kind { id: id(0) }
        })
    );
    assert_eq!(tree, before);
    assert_eq!(tree.text_bytes(), 3);
    assert_eq!(declaration(&tree, 65536), Some(declared("", "old")));
}

#[test]
fn the_retained_total_counts_tooltips() {
    let mut tree = Tree::new();
    // Fill the retained budget to within three bytes using raw strings.
    let mut ops = Vec::new();
    let mut left = MAX_TOTAL_TEXT_BYTES - 3;
    let mut next = 65536;
    while left > 0 {
        let size = left.min(MAX_TEXT_BYTES);
        left -= size;
        ops.push(Op::Create {
            id: id(next),
            kind: Kind::Raw("r".repeat(size)),
        });
        next += 1;
    }
    tree.apply(batch(ops)).unwrap();
    tree.apply(batch(vec![view(next, Some(declared("", "abc")))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    let before = tree.clone();
    for op in [
        set(next, declared("", "abcd")),
        view(next + 1, Some(declared("", "x"))),
    ] {
        assert_eq!(
            tree.apply(batch(vec![op])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::Limit {
                    resource: Resource::TotalTextBytes,
                    limit: MAX_TOTAL_TEXT_BYTES,
                    value: MAX_TOTAL_TEXT_BYTES + 1,
                }
            })
        );
        assert_eq!(tree, before);
    }
}

#[test]
fn a_batch_over_the_text_budget_because_of_tooltips_fails_atomically() {
    let longest = "t".repeat(MAX_ACCESSIBILITY_TEXT_BYTES);
    // Creates and one unchanged Set replacement fill the batch budget exactly.
    let creates = MAX_BATCH_TEXT_BYTES / MAX_ACCESSIBILITY_TEXT_BYTES - 1;
    let ids = || (0..creates).map(|index| id(65536 + u64::try_from(index).unwrap()));
    for excess in [0, 1] {
        let mut tree = Tree::new();
        tree.add_root(id(0)).unwrap();
        let before = tree.clone();
        let mut ops: Vec<Op> = ids()
            .map(|node| Op::Create {
                id: node,
                kind: Kind::View(Props {
                    accessibility: Some(Box::new(declared("", &longest))),
                    ..Props::default()
                }),
            })
            .collect();
        ops.push(set(65536, declared(&"l".repeat(excess), &longest)));
        let result = tree.apply(batch(ops));
        if excess == 0 {
            assert!(result.is_ok(), "{result:?}");
            assert_eq!(
                tree.text_bytes(),
                creates * MAX_ACCESSIBILITY_TEXT_BYTES,
                "the replacement frees what it replaces"
            );
            tree.apply(batch(ids().map(|node| Op::Destroy { id: node }).collect()))
                .unwrap();
            assert_eq!(tree.text_bytes(), 0);
        } else {
            assert_eq!(
                result,
                Err(ApplyError::Batch {
                    reason: Reason::Limit {
                        resource: Resource::BatchTextBytes,
                        limit: MAX_BATCH_TEXT_BYTES,
                        value: MAX_BATCH_TEXT_BYTES + 1,
                    }
                })
            );
            assert_eq!(tree, before);
            assert_eq!(tree.text_bytes(), 0);
        }
    }
}

/// Applies `ops` and returns the one reported change for `node`, or `None` if the
/// commit reported nothing. Every reported change must be declaration-only.
fn change_of(tree: &mut Tree, node: u64, ops: Vec<Op>) -> Option<NodeChange> {
    let changes = tree.apply(batch(ops)).unwrap();
    match changes.live.as_slice() {
        [] => None,
        [change] => {
            assert_eq!(change.id, id(node));
            // The tooltip flag never appears without the accessibility flag.
            assert!(change.accessibility, "{change:?}");
            assert!(
                !(change.style
                    || change.layout_style
                    || change.hover_style
                    || change.focus_style
                    || change.pressed_style
                    || change.press
                    || change.focusable
                    || change.hidden
                    || change.scroll
                    || change.list
                    || change.input
                    || change.image
                    || change.text
                    || change.parent
                    || change.children
                    || change.created),
                "{change:?}"
            );
            Some(*change)
        }
        more => panic!("{node}: {more:?}"),
    }
}

#[test]
fn only_a_real_tooltip_change_sets_the_tooltip_flag() {
    let mut tree = every_kind();
    for node in 65536..=65540 {
        let mut tooltip = |ops| change_of(&mut tree, node, ops).map(|change| change.tooltip);
        assert_eq!(tooltip(vec![set(node, declared("", "a"))]), Some(true));
        // Label-only changes leave the flag clear, adding, replacing or removing.
        assert_eq!(tooltip(vec![set(node, declared("L", "a"))]), Some(false));
        assert_eq!(tooltip(vec![set(node, declared("M", "a"))]), Some(false));
        assert_eq!(tooltip(vec![set(node, declared("", "a"))]), Some(false));
        let hinted = Accessibility {
            hint: text("h"),
            role: Some(AccessibilityRole::Button),
            ..declared("", "a")
        };
        assert_eq!(tooltip(vec![set(node, hinted)]), Some(false));
        assert_eq!(tooltip(vec![set(node, declared("M", "b"))]), Some(true));
        // An identical replacement, a canonical equal and a keep report nothing.
        assert_eq!(tooltip(vec![set(node, declared("M", "b"))]), None);
        let keep = Op::Patch {
            id: id(node),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Keep)),
                ..PropsPatch::default()
            },
        };
        assert_eq!(tooltip(vec![keep]), None);
        // The flag is net over the batch: a detour that returns reports nothing.
        assert_eq!(
            tooltip(vec![
                set(node, declared("M", "c")),
                reset(node),
                set(node, declared("M", "b")),
            ]),
            None
        );
        assert_eq!(
            tooltip(vec![
                set(node, declared("N", "c")),
                set(node, declared("N", "b"))
            ]),
            Some(false)
        );
        // Removing the tooltip is a change, by Set and by reset.
        assert_eq!(tooltip(vec![set(node, declared("N", ""))]), Some(true));
        assert_eq!(tooltip(vec![set(node, declared("N", "d"))]), Some(true));
        assert_eq!(tooltip(vec![reset(node)]), Some(true));
        // Resetting a declaration without a tooltip is not a tooltip change.
        assert_eq!(tooltip(vec![set(node, declared("N", ""))]), Some(false));
        assert_eq!(tooltip(vec![reset(node)]), Some(false));
        assert_eq!(tooltip(vec![set(node, declared("", ""))]), None);
    }
}

#[test]
fn creating_a_node_with_a_tooltip_reports_it_as_created() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let changes = tree
        .apply(batch(vec![
            view(65536, Some(declared("", "Tip"))),
            Op::Append {
                parent: id(0),
                child: id(65536),
            },
        ]))
        .unwrap();
    let created = changes
        .live
        .iter()
        .find(|change| change.id == id(65536))
        .unwrap();
    // A created node is initialised from scratch; its content flags stay clear.
    assert!(created.created);
    assert!(!created.tooltip && !created.accessibility);
}

#[test]
fn declaration_records_stay_compact() {
    use std::mem::size_of;
    println!(
        "AccessibilityText={} Accessibility={} Props={} PropsPatch={} Op={}",
        size_of::<AccessibilityText>(),
        size_of::<Accessibility>(),
        size_of::<Props>(),
        size_of::<PropsPatch>(),
        size_of::<Op>(),
    );
    assert_eq!(size_of::<AccessibilityText>(), 16);
    assert_eq!(size_of::<Option<AccessibilityText>>(), 16);
    // Four optional texts (label, hint, tooltip and the v25 value) plus the flag and
    // state bytes; `accessibility_value.rs` checks that the value costs one text.
    assert_eq!(size_of::<Accessibility>(), 72);
    assert!(size_of::<Props>() <= 64);
    assert!(size_of::<PropsPatch>() <= 120);
    assert!(size_of::<Op>() <= 128);
}
