//! Toolbar overflow (v58): which children native state conceals, what may write that
//! state, the pruning apply does with rollback, and the batch-end bar checks.
use crate::support::{id, wire::apply};
use dekto_core::{
    ApplyError, Kind, MAX_TOOLBAR_CHILDREN, NodeId, Op, PaneState, Props, Reason, Resource,
    Toolbar, Tree, ViewDeclarations,
};
use serde_json::{Value, json};

const BAR: u64 = 65_536;
const ITEM: u64 = 65_537;
const LOW: u64 = 65_538;
const SPACE: u64 = 65_539;
const BUTTON: u64 = 65_540;
const PLAIN: u64 = 65_541;
const OTHER: u64 = 65_542;

/// A bar holding a standard item, a low item, a spacer, its overflow button and a plain
/// View, beside an ordinary View `OTHER` with a child item of its own.
fn tree() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    apply(
        &mut tree,
        json!([
            {"op":"create","id":BAR,"kind":{"view":{"toolbar":{"bar":{}}}}},
            {"op":"create","id":ITEM,"kind":{"view":{"toolbar":{"item":{}}}}},
            {"op":"create","id":LOW,"kind":{"view":{"toolbar":{"item":{"priority":"low"}}}}},
            {"op":"create","id":SPACE,"kind":{"view":{"toolbar":{"space":{}}}}},
            {"op":"create","id":BUTTON,"kind":{"view":{"toolbar":{"overflow":{}}}}},
            {"op":"create","id":PLAIN,"kind":{"view":{}}},
            {"op":"create","id":OTHER,"kind":{"view":{}}},
            {"op":"create","id":65543,"kind":{"view":{"toolbar":{"item":{}}}}},
            {"op":"create","id":65544,"kind":{"view":{"toolbar":{"overflow":{}}}}},
            {"op":"append","parent":BAR,"child":ITEM},
            {"op":"append","parent":BAR,"child":LOW},
            {"op":"append","parent":BAR,"child":SPACE},
            {"op":"append","parent":BAR,"child":BUTTON},
            {"op":"append","parent":BAR,"child":PLAIN},
            {"op":"append","parent":OTHER,"child":65543},
            {"op":"append","parent":OTHER,"child":65544},
            {"op":"append","parent":0,"child":BAR},
            {"op":"append","parent":0,"child":OTHER}
        ]),
    )
    .unwrap();
    tree
}

/// Whether `node` is live and natively concealed.
fn concealed(tree: &Tree, node: u64) -> bool {
    tree.get(id(node))
        .is_some_and(dekto_core::NodeRef::natively_concealed)
}

/// Which of the bar's children and `OTHER`'s two children are natively concealed.
fn concealment(tree: &Tree) -> Vec<u64> {
    [ITEM, LOW, SPACE, BUTTON, PLAIN, 65_543, 65_544]
        .into_iter()
        .filter(|&node| concealed(tree, node))
        .collect()
}

fn conceal(tree: &mut Tree, children: &[u64]) -> Result<bool, Reason> {
    let children = children
        .iter()
        .map(|&node| id(node))
        .collect::<Vec<NodeId>>();
    tree.set_toolbar_concealed(id(BAR), &children)
}

fn op_error(op: usize, reason: Reason) -> ApplyError {
    ApplyError::Op { op, reason }
}

#[test]
fn the_overflow_button_shows_only_while_an_item_is_concealed() {
    let mut tree = tree();
    // A declared button under a bar is concealed from creation; nothing else is.
    assert_eq!(concealment(&tree), [BUTTON]);
    let revision = tree.revision();
    // A spacer has no menu row, so concealing only spacers keeps the button concealed.
    assert_eq!(conceal(&mut tree, &[SPACE]), Ok(true));
    assert_eq!(concealment(&tree), [SPACE, BUTTON]);
    assert_eq!(conceal(&mut tree, &[SPACE, LOW]), Ok(true));
    assert_eq!(concealment(&tree), [LOW, SPACE]);
    assert!(tree.toolbar_concealed(id(LOW)));
    // The same set again, in another order and with a repeat, changes nothing.
    assert_eq!(conceal(&mut tree, &[LOW, SPACE, LOW]), Ok(false));
    assert_eq!(conceal(&mut tree, &[ITEM]), Ok(true));
    assert_eq!(concealment(&tree), [ITEM]);
    assert_eq!(conceal(&mut tree, &[]), Ok(true));
    assert_eq!(concealment(&tree), [BUTTON]);
    assert_eq!(conceal(&mut tree, &[]), Ok(false));
    // Native state never advances the revision.
    assert_eq!(tree.revision(), revision);
}

#[test]
fn roles_outside_a_bar_are_inert() {
    let mut tree = tree();
    // OTHER's button and item are not under a bar: neither is ever concealed.
    assert!(!concealed(&tree, 65_544));
    assert_eq!(
        tree.set_toolbar_concealed(id(OTHER), &[id(65_543)]),
        Err(Reason::Kind { id: id(OTHER) })
    );
    // A detached button is visible too.
    apply(
        &mut tree,
        json!([{"op":"remove","parent":BAR,"child":BUTTON}]),
    )
    .unwrap();
    assert!(!concealed(&tree, BUTTON));
    // Making OTHER a bar conceals its button at once, with no native write.
    apply(
        &mut tree,
        json!([
            {"op":"patch","id":OTHER,"props":{"toolbar":{"set":{"bar":{}}}}}
        ]),
    )
    .unwrap();
    assert!(concealed(&tree, 65_544));
}

#[test]
fn only_live_hideable_children_of_the_bar_can_be_concealed() {
    let mut tree = tree();
    assert_eq!(
        tree.set_toolbar_concealed(id(70_000), &[]),
        Err(Reason::Missing { id: id(70_000) })
    );
    assert_eq!(
        tree.set_toolbar_concealed(id(ITEM), &[]),
        Err(Reason::Kind { id: id(ITEM) })
    );
    assert_eq!(
        conceal(&mut tree, &[ITEM, 70_000]),
        Err(Reason::Missing { id: id(70_000) })
    );
    assert_eq!(
        conceal(&mut tree, &[ITEM, 65_543]),
        Err(Reason::NotChild {
            parent: id(BAR),
            child: id(65_543)
        })
    );
    for (child, reason) in [
        (BUTTON, Reason::Kind { id: id(BUTTON) }),
        (PLAIN, Reason::Kind { id: id(PLAIN) }),
    ] {
        assert_eq!(conceal(&mut tree, &[ITEM, child]), Err(reason));
    }
    // A refused call changes nothing, not even the valid IDs before the bad one.
    assert_eq!(concealment(&tree), [BUTTON]);
}

#[test]
fn apply_prunes_children_that_leave_the_bar_or_their_role() {
    // Each step leaves exactly the listed children concealed.
    let cases: [(Value, &[u64]); 6] = [
        // Removing a child from its bar, and destroying it.
        (
            json!([{"op":"remove","parent":BAR,"child":ITEM}]),
            &[LOW, SPACE],
        ),
        (
            json!([
                {"op":"remove","parent":BAR,"child":ITEM},
                {"op":"destroy","id":ITEM}
            ]),
            &[LOW, SPACE],
        ),
        // A new priority keeps an item concealed; leaving the role does not.
        (
            json!([{"op":"patch","id":LOW,"props":{"toolbar":{"set":{"item":{"priority":"high"}}}}}]),
            &[ITEM, LOW, SPACE],
        ),
        (
            json!([{"op":"patch","id":LOW,"props":{"toolbar":"reset"}}]),
            &[ITEM, SPACE],
        ),
        (
            json!([{"op":"patch","id":LOW,"props":{"toolbar":{"set":{"space":{}}}}}]),
            &[ITEM, SPACE],
        ),
        // A bar that stops being one releases every child, and its button with them.
        (
            json!([{"op":"patch","id":BAR,"props":{"toolbar":"reset"}}]),
            &[],
        ),
    ];
    for (ops, expected) in cases {
        let mut tree = tree();
        conceal(&mut tree, &[ITEM, LOW, SPACE]).unwrap();
        apply(&mut tree, ops.clone()).unwrap();
        assert_eq!(concealment(&tree), expected, "{ops}");
        // The concealed set agrees with the visibility rule.
        for &child in &[ITEM, LOW, SPACE] {
            assert_eq!(
                tree.toolbar_concealed(id(child)),
                expected.contains(&child),
                "{ops}"
            );
        }
    }
    // Destroying a detached bar takes its concealed children with it.
    let mut tree = tree();
    conceal(&mut tree, &[ITEM, LOW]).unwrap();
    apply(
        &mut tree,
        json!([
            {"op":"remove","parent":0,"child":BAR},
            {"op":"destroy","id":BAR}
        ]),
    )
    .unwrap();
    assert!(!tree.toolbar_concealed(id(ITEM)));
    assert!(!tree.toolbar_concealed(id(LOW)));
    // Rebuilding a bar with the same IDs starts with nothing concealed.
    apply(
        &mut tree,
        json!([
            {"op":"create","id":65_545,"kind":{"view":{"toolbar":{"bar":{}}}}},
            {"op":"create","id":65_546,"kind":{"view":{"toolbar":{"item":{}}}}},
            {"op":"append","parent":65_545,"child":65_546}
        ]),
    )
    .unwrap();
    assert!(!concealed(&tree, 65_546));
}

#[test]
fn a_failed_batch_restores_what_it_pruned() {
    let mut tree = tree();
    conceal(&mut tree, &[ITEM, LOW, SPACE]).unwrap();
    let before = tree.clone();
    let error = apply(
        &mut tree,
        json!([
            {"op":"remove","parent":BAR,"child":ITEM},
            {"op":"destroy","id":ITEM},
            {"op":"patch","id":LOW,"props":{"toolbar":"reset"}},
            {"op":"patch","id":BAR,"props":{"toolbar":"reset"}},
            {"op":"destroy","id":70_000}
        ]),
    )
    .unwrap_err();
    assert_eq!(error, op_error(4, Reason::Missing { id: id(70_000) }));
    assert_eq!(tree, before);
    assert_eq!(concealment(&tree), [ITEM, LOW, SPACE]);
    // The same pruning in a batch refused at its end is restored too.
    let error = apply(
        &mut tree,
        json!([
            {"op":"patch","id":BAR,"props":{"toolbar":"reset"}},
            {"op":"patch","id":BAR,"props":{"toolbar":{"set":{"bar":{}}}}},
            {"op":"patch","id":PLAIN,"props":{"toolbar":{"set":{"overflow":{}}}}}
        ]),
    )
    .unwrap_err();
    assert_eq!(
        error,
        ApplyError::Batch {
            reason: Reason::Toolbar { id: id(BAR) }
        }
    );
    assert_eq!(tree, before);
}

/// A bar created with `children` plain View children, in one batch.
fn bar_with(children: u64) -> Value {
    let mut ops = vec![json!({"op":"create","id":BAR,"kind":{"view":{"toolbar":{"bar":{}}}}})];
    for child in 0..children {
        ops.push(json!({"op":"create","id":BAR + 1 + child,"kind":{"view":{}}}));
        ops.push(json!({"op":"append","parent":BAR,"child":BAR + 1 + child}));
    }
    Value::Array(ops)
}

fn children_limit(value: usize) -> ApplyError {
    ApplyError::Batch {
        reason: Reason::Limit {
            resource: Resource::ToolbarChildren,
            limit: MAX_TOOLBAR_CHILDREN,
            value,
        },
    }
}

#[test]
fn a_bar_holds_at_most_256_children_at_batch_end() {
    let full = MAX_TOOLBAR_CHILDREN as u64;
    let mut tree = Tree::new();
    apply(&mut tree, bar_with(full)).unwrap();
    // The check counts one past the cap, however many children there are.
    let mut over = tree.clone();
    let error = apply(
        &mut over,
        json!([
            {"op":"create","id":70_000,"kind":{"view":{}}},
            {"op":"append","parent":BAR,"child":70_000},
            {"op":"create","id":70_001,"kind":{"view":{}}},
            {"op":"append","parent":BAR,"child":70_001}
        ]),
    )
    .unwrap_err();
    assert_eq!(error, children_limit(MAX_TOOLBAR_CHILDREN + 1));
    // Over the cap within the batch is fine when the batch ends at it.
    apply(
        &mut tree,
        json!([
            {"op":"create","id":70_000,"kind":{"view":{}}},
            {"op":"append","parent":BAR,"child":70_000},
            {"op":"remove","parent":BAR,"child":BAR + 1}
        ]),
    )
    .unwrap();
    // Declaring the bar on a parent that already has too many children is refused.
    let mut wide = Tree::new();
    let mut ops = bar_with(full + 1);
    ops.as_array_mut().unwrap()[0] = json!({"op":"create","id":BAR,"kind":{"view":{}}});
    apply(&mut wide, ops).unwrap();
    assert_eq!(
        apply(
            &mut wide,
            json!([
                {"op":"patch","id":BAR,"props":{"toolbar":{"set":{"bar":{}}}}}
            ])
        )
        .unwrap_err(),
        children_limit(MAX_TOOLBAR_CHILDREN + 1)
    );
    // And the same parent as an item, a spacer or a button is not a bar at all.
    for role in [
        json!({"item":{}}),
        json!({"space":{}}),
        json!({"overflow":{}}),
    ] {
        apply(
            &mut wide,
            json!([
                {"op":"patch","id":BAR,"props":{"toolbar":{"set":role}}}
            ]),
        )
        .unwrap();
    }
}

#[test]
fn a_bar_has_at_most_one_overflow_button_and_the_smallest_bar_is_named() {
    let mut tree = tree();
    // A second button, by create and append or by a child's patch, is refused at batch
    // end; so is the first bar's when both bars fail.
    for ops in [
        json!([
            {"op":"create","id":70_000,"kind":{"view":{"toolbar":{"overflow":{}}}}},
            {"op":"append","parent":BAR,"child":70_000}
        ]),
        json!([{"op":"patch","id":PLAIN,"props":{"toolbar":{"set":{"overflow":{}}}}}]),
        json!([
            {"op":"patch","id":65_543,"props":{"toolbar":{"set":{"overflow":{}}}}},
            {"op":"patch","id":OTHER,"props":{"toolbar":{"set":{"bar":{}}}}},
            {"op":"patch","id":PLAIN,"props":{"toolbar":{"set":{"overflow":{}}}}}
        ]),
    ] {
        let before = tree.clone();
        assert_eq!(
            apply(&mut tree, ops.clone()).unwrap_err(),
            ApplyError::Batch {
                reason: Reason::Toolbar { id: id(BAR) }
            },
            "{ops}"
        );
        assert_eq!(tree, before);
    }
    // A button that moves between bars in one batch is fine where it ends.
    apply(
        &mut tree,
        json!([
            {"op":"patch","id":OTHER,"props":{"toolbar":{"set":{"bar":{}}}}},
            {"op":"remove","parent":OTHER,"child":65_544},
            {"op":"append","parent":BAR,"child":65_544},
            {"op":"remove","parent":BAR,"child":BUTTON},
            {"op":"append","parent":OTHER,"child":BUTTON}
        ]),
    )
    .unwrap();
}

#[test]
fn a_bar_refuses_every_container_it_conflicts_with() {
    let mut tree = tree();
    for (props, reason) in [
        (
            json!({"scroll":{"set":"horizontal"}}),
            Reason::Conflict { id: id(BAR) },
        ),
        (
            json!({"split":{"set":{}}}),
            Reason::Conflict { id: id(BAR) },
        ),
        (
            json!({"table":{"set":{}}}),
            Reason::Conflict { id: id(BAR) },
        ),
        (
            json!({"list":{"set":{"axis":"vertical","item_extent":40}}}),
            Reason::Conflict { id: id(BAR) },
        ),
    ] {
        assert_eq!(
            apply(&mut tree, json!([{"op":"patch","id":BAR,"props":props}])).unwrap_err(),
            op_error(0, reason),
            "{props}"
        );
    }
    // A create that declares both conflicts too, whichever container it is.
    for (key, declaration) in [
        ("scroll", json!("vertical")),
        ("split", json!({})),
        ("table", json!({})),
        ("list", json!({"axis":"vertical","item_extent":40})),
        ("layer", json!({"sheet":{}})),
    ] {
        let mut tree = Tree::new();
        let mut props = json!({"toolbar":{"bar":{}}});
        props[key] = declaration.clone();
        assert_eq!(
            apply(
                &mut tree,
                json!([{"op":"create","id":BAR,"kind":{"view":props}}])
            )
            .unwrap_err(),
            op_error(0, Reason::Conflict { id: id(BAR) }),
            "{key}"
        );
        // Only the bar role conflicts: an item, spacer or button may be any of them.
        for role in [
            json!({"item":{}}),
            json!({"space":{}}),
            json!({"overflow":{}}),
        ] {
            let mut props = json!({ "toolbar": role });
            props[key] = declaration.clone();
            let mut tree = Tree::new();
            let result = apply(
                &mut tree,
                json!([{"op":"create","id":BAR,"kind":{"view":props}}]),
            );
            // An empty table fails only its own batch-end shape check.
            if key == "table" {
                assert_eq!(
                    result.unwrap_err(),
                    ApplyError::Batch {
                        reason: Reason::Table { id: id(BAR) }
                    }
                );
            } else {
                result.unwrap();
            }
        }
    }
    // In the other order, a container that becomes a bar.
    for declaration in [
        json!({"scroll":"vertical"}),
        json!({"split":{}}),
        json!({"list":{"axis":"vertical","item_extent":40}}),
        json!({"layer":{"sheet":{}}}),
    ] {
        let mut tree = Tree::new();
        apply(
            &mut tree,
            json!([{"op":"create","id":BAR,"kind":{"view":declaration}}]),
        )
        .unwrap();
        assert_eq!(
            apply(
                &mut tree,
                json!([
                    {"op":"patch","id":BAR,"props":{"toolbar":{"set":{"bar":{}}}}}
                ])
            )
            .unwrap_err(),
            op_error(0, Reason::Conflict { id: id(BAR) }),
            "{declaration}"
        );
    }
}

#[test]
fn a_collapsed_pane_is_still_concealed_only_under_its_split() {
    let mut tree = Tree::new();
    apply(
        &mut tree,
        json!([
            {"op":"create","id":BAR,"kind":{"view":{"split":{}}}},
            {"op":"create","id":ITEM,"kind":{"view":{"split_pane":{"default_collapsed":true}}}},
            {"op":"append","parent":BAR,"child":ITEM}
        ]),
    )
    .unwrap();
    assert!(concealed(&tree, ITEM));
    assert!(tree.set_pane_state(
        id(ITEM),
        PaneState {
            own: None,
            size: None,
            collapsed: false
        }
    ));
    assert!(!concealed(&tree, ITEM));
    tree.set_pane_state(
        id(ITEM),
        PaneState {
            own: None,
            size: None,
            collapsed: true,
        },
    );
    apply(
        &mut tree,
        json!([{"op":"remove","parent":BAR,"child":ITEM}]),
    )
    .unwrap();
    assert!(!concealed(&tree, ITEM));
}

#[test]
fn only_a_view_takes_a_role_even_when_built_in_rust() {
    // Decode never builds these: a Text, Image or ActivityIndicator props have no
    // `toolbar` key. A Rust-built one is refused as the other View-only declarations are.
    let declaring = Props {
        view: ViewDeclarations {
            toolbar: Some(Toolbar::Space),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    let mut tree = Tree::new();
    assert_eq!(
        tree.apply(crate::support::batch(vec![Op::Create {
            id: id(BAR),
            kind: Kind::Text(declaring.clone()),
        }]))
        .unwrap_err(),
        op_error(0, Reason::Kind { id: id(BAR) })
    );
    tree.apply(crate::support::batch(vec![Op::Create {
        id: id(BAR),
        kind: Kind::View(declaring),
    }]))
    .unwrap();
}

#[test]
fn an_overflow_event_lists_one_to_255_items() {
    let items = |count: u64| {
        (0..count)
            .map(|offset| id(BAR + offset))
            .collect::<Box<[_]>>()
    };
    let widest = dekto_core::ToolbarOverflow::new(items(255)).unwrap();
    assert_eq!(widest.items().len(), dekto_core::MAX_TOOLBAR_OVERFLOW_ITEMS);
    assert_eq!(widest.payload_bytes(), 255 * 8);
    for count in [0, 256] {
        assert_eq!(
            dekto_core::ToolbarOverflow::new(items(count)),
            Err(dekto_core::ValueError::ToolbarOverflowItems {
                count: usize::try_from(count).unwrap()
            })
        );
    }
}
