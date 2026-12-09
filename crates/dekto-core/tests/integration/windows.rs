//! Windows a bundle opens and closes (MW-1): `open_window` and `close_window` with
//! Rust-built batches, every refusal in check order with whole-tree rollback, the
//! window limit, the `windows` report, the app-wide menu bar, and the wire shapes.
use crate::support::{batch, id};
use dekto_core::*;
use serde_json::json;

fn extent(points: f64) -> WindowExtent {
    WindowExtent::new(points).unwrap()
}

fn spec(width: f64, height: f64) -> WindowSpec {
    WindowSpec::new(extent(width), extent(height))
}

fn open(root: u64) -> Op {
    Op::OpenWindow {
        root: id(root),
        window: spec(480.0, 360.0),
    }
}

fn close(root: u64) -> Op {
    Op::CloseWindow { root: id(root) }
}

fn view(node: u64) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(Props::default()),
    }
}

fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

fn remove(parent: u64, child: u64) -> Op {
    Op::Remove {
        parent: id(parent),
        child: id(child),
    }
}

fn destroy(node: u64) -> Op {
    Op::Destroy { id: id(node) }
}

fn title(root: u64, text: &str) -> Op {
    Op::Window {
        root: id(root),
        title: Some(text.into()),
        edited: false,
    }
}

/// A tree with the native startup root 0.
fn startup() -> Tree {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree
}

fn root_ids(tree: &Tree) -> Vec<u64> {
    tree.roots().map(|root| root.id().get()).collect()
}

fn window_error(root: u64, reason: WindowReason) -> Reason {
    Reason::Window {
        root: id(root),
        reason,
    }
}

/// Applies typed `ops`, checks that op `op` failed for `reason`, and that the whole tree,
/// window records and high-water marks included, rolled back.
fn refuses(tree: &mut Tree, ops: Vec<Op>, op: usize, reason: Reason) {
    let before = tree.clone();
    assert_eq!(tree.apply(batch(ops)), Err(ApplyError::Op { op, reason }));
    assert_eq!(*tree, before);
}

#[test]
fn a_batch_opens_a_window_and_fills_it() {
    let mut tree = startup();
    let changes = tree
        .apply(batch(vec![open(1), view(65_536), append(1, 65_536)]))
        .unwrap();
    assert_eq!(
        changes.windows,
        vec![WindowChange::Opened {
            root: id(1),
            spec: spec(480.0, 360.0)
        }]
    );
    assert_eq!(root_ids(&tree), vec![0, 1]);
    assert_eq!(tree.window_spec(id(1)), Some(spec(480.0, 360.0)));
    assert_eq!(tree.window_spec(id(0)), None);
    let root = tree.get(id(1)).unwrap();
    assert_eq!(root.kind(), &NodeKind::Root);
    assert_eq!(
        root.children().map(NodeRef::id).collect::<Vec<_>>(),
        vec![id(65_536)]
    );
    // The root itself is never reported created; it reports its new child list.
    let root_change = changes
        .live
        .iter()
        .find(|change| change.id == id(1))
        .unwrap();
    assert!(!root_change.created && root_change.children);
    assert!(
        changes
            .live
            .iter()
            .any(|change| change.id == id(65_536) && change.created)
    );
    assert!(changes.destroyed.is_empty());
}

#[test]
fn open_refuses_root_ids_outside_the_window_range_live_or_below_the_high_water() {
    let mut tree = startup();
    tree.add_root(id(5)).unwrap();
    let refused = |root: u64, high_water: Option<u64>| Reason::Id {
        id: id(root),
        high_water: high_water.map(id),
    };
    for root in [0, 5, FIRST_NODE_ID, MAX_WINDOW_ROOT + 2] {
        refuses(&mut tree, vec![open(root)], 0, refused(root, None));
    }
    tree.apply(batch(vec![view(65_536)])).unwrap();
    refuses(&mut tree, vec![open(65_536)], 0, refused(65_536, None));
    tree.apply(batch(vec![open(MAX_WINDOW_ROOT - 1)])).unwrap();
    for root in [1, 4, MAX_WINDOW_ROOT - 1] {
        refuses(
            &mut tree,
            vec![open(root)],
            0,
            refused(root, Some(MAX_WINDOW_ROOT - 1)),
        );
    }
    // The last window root is usable; after it the identity space is exhausted.
    tree.apply(batch(vec![open(MAX_WINDOW_ROOT)])).unwrap();
    refuses(
        &mut tree,
        vec![close(MAX_WINDOW_ROOT), open(MAX_WINDOW_ROOT)],
        1,
        refused(MAX_WINDOW_ROOT, Some(MAX_WINDOW_ROOT)),
    );
}

#[test]
fn sixteen_windows_open_and_a_seventeenth_is_refused() {
    let mut tree = startup();
    assert_eq!(MAX_WINDOWS, 16);
    tree.apply(batch((1..=15).map(open).collect())).unwrap();
    assert_eq!(tree.roots().count(), MAX_WINDOWS);
    let full = Reason::Limit {
        resource: Resource::Windows,
        limit: 16,
        value: 17,
    };
    refuses(&mut tree, vec![open(16)], 0, full.clone());
    // Native roots count too, and closing one window makes room for another.
    let mut native = startup();
    native.add_root(id(7)).unwrap();
    refuses(&mut native, (8..=22).map(open).collect(), 14, full.clone());
    let changes = tree.apply(batch(vec![close(3), open(16)])).unwrap();
    assert_eq!(tree.roots().count(), MAX_WINDOWS);
    assert_eq!(
        changes.windows,
        vec![
            WindowChange::Closed { root: id(3) },
            WindowChange::Opened {
                root: id(16),
                spec: spec(480.0, 360.0)
            }
        ]
    );
    // The identity check comes first, the window limit before the minimum size.
    refuses(
        &mut tree,
        vec![open(2)],
        0,
        Reason::Id {
            id: id(2),
            high_water: Some(id(16)),
        },
    );
    let mut oversized = spec(480.0, 360.0);
    oversized.min_width = Some(extent(481.0));
    refuses(
        &mut tree,
        vec![Op::OpenWindow {
            root: id(17),
            window: oversized,
        }],
        0,
        full,
    );
}

#[test]
fn open_counts_its_root_against_the_node_limit() {
    let mut tree = startup();
    let first = FIRST_NODE_ID;
    let last = first + u64::try_from(MAX_NODES).unwrap() - 2;
    tree.apply(batch(
        (first..=last)
            .map(|node| Op::Create {
                id: id(node),
                kind: Kind::Raw(String::new()),
            })
            .collect(),
    ))
    .unwrap();
    refuses(
        &mut tree,
        vec![open(1)],
        0,
        Reason::Limit {
            resource: Resource::Nodes,
            limit: MAX_NODES,
            value: MAX_NODES + 1,
        },
    );
    tree.apply(batch(vec![destroy(last), open(1)])).unwrap();
}

#[test]
fn open_and_close_refusals_come_in_check_order() {
    // Sixteen roots and a full node arena: the window limit is reported, not the nodes.
    let mut tree = startup();
    tree.apply(batch((1..=15).map(open).collect())).unwrap();
    let first = FIRST_NODE_ID;
    let last = first + u64::try_from(MAX_NODES - MAX_WINDOWS).unwrap() - 1;
    tree.apply(batch(
        (first..=last)
            .map(|node| Op::Create {
                id: id(node),
                kind: Kind::Raw(String::new()),
            })
            .collect(),
    ))
    .unwrap();
    let mut oversized = spec(480.0, 360.0);
    oversized.min_height = Some(extent(361.0));
    let open_oversized = |root: u64| Op::OpenWindow {
        root: id(root),
        window: oversized,
    };
    refuses(
        &mut tree,
        vec![open_oversized(16)],
        0,
        Reason::Limit {
            resource: Resource::Windows,
            limit: MAX_WINDOWS,
            value: MAX_WINDOWS + 1,
        },
    );
    // Fifteen roots and a full arena: the node limit comes before the minimum size.
    tree.apply(batch(vec![close(3), view(last + 1)])).unwrap();
    refuses(
        &mut tree,
        vec![open_oversized(16)],
        0,
        Reason::Limit {
            resource: Resource::Nodes,
            limit: MAX_NODES,
            value: MAX_NODES + 1,
        },
    );
    // A native root is refused as native before its children are counted.
    tree.apply(batch(vec![append(0, last + 1)])).unwrap();
    refuses(
        &mut tree,
        vec![close(0)],
        0,
        window_error(0, WindowReason::Native),
    );
}

#[test]
fn a_minimum_above_the_initial_size_is_refused_on_either_axis() {
    let mut tree = startup();
    let mut wide = spec(480.0, 360.0);
    wide.min_width = Some(extent(480.5));
    let mut tall = spec(480.0, 360.0);
    tall.min_height = Some(extent(361.0));
    for (root, window) in [(1, wide), (2, tall)] {
        refuses(
            &mut tree,
            vec![Op::OpenWindow {
                root: id(root),
                window,
            }],
            0,
            window_error(root, WindowReason::Size),
        );
    }
    let mut exact = spec(480.0, 360.0);
    exact.min_width = Some(extent(480.0));
    exact.min_height = Some(extent(360.0));
    tree.apply(batch(vec![Op::OpenWindow {
        root: id(3),
        window: exact,
    }]))
    .unwrap();
    assert_eq!(tree.window_spec(id(3)), Some(exact));
}

#[test]
fn close_refuses_absent_ids_non_roots_native_roots_and_windows_with_children() {
    let mut tree = startup();
    tree.add_root(id(5)).unwrap();
    tree.apply(batch(vec![
        open(1),
        view(65_536),
        append(1, 65_536),
        view(65_537),
    ]))
    .unwrap();
    refuses(&mut tree, vec![close(9)], 0, Reason::Missing { id: id(9) });
    refuses(
        &mut tree,
        vec![close(65_537)],
        0,
        Reason::Kind { id: id(65_537) },
    );
    for native in [0, 5] {
        refuses(
            &mut tree,
            vec![close(native)],
            0,
            window_error(native, WindowReason::Native),
        );
    }
    refuses(
        &mut tree,
        vec![close(1)],
        0,
        window_error(1, WindowReason::NotEmpty),
    );
    // Removing the content without destroying it is enough to close.
    let changes = tree
        .apply(batch(vec![remove(1, 65_536), close(1)]))
        .unwrap();
    assert_eq!(changes.windows, vec![WindowChange::Closed { root: id(1) }]);
    assert!(tree.get(id(65_536)).unwrap().parent().is_none());
}

#[test]
fn emptying_and_closing_retires_the_root_for_good() {
    let mut tree = startup();
    tree.apply(batch(vec![
        open(1),
        view(65_536),
        view(65_537),
        append(1, 65_536),
        append(65_536, 65_537),
    ]))
    .unwrap();
    let changes = tree
        .apply(batch(vec![remove(1, 65_536), destroy(65_536), close(1)]))
        .unwrap();
    assert_eq!(changes.windows, vec![WindowChange::Closed { root: id(1) }]);
    let mut destroyed = changes.destroyed.clone();
    destroyed.sort();
    assert_eq!(destroyed, vec![id(65_536), id(65_537)]);
    assert!(changes.live.iter().all(|change| change.id != id(1)));
    assert_eq!(root_ids(&tree), vec![0]);
    assert!(tree.get(id(1)).is_none());
    assert_eq!(tree.window_spec(id(1)), None);
    refuses(
        &mut tree,
        vec![open(1)],
        0,
        Reason::Id {
            id: id(1),
            high_water: Some(id(1)),
        },
    );
    tree.apply(batch(vec![view(65_538)])).unwrap();
    for op in [append(1, 65_538), title(1, "Gone"), close(1)] {
        refuses(&mut tree, vec![op], 0, Reason::Missing { id: id(1) });
    }
}

#[test]
fn a_window_opened_and_closed_in_one_batch_is_not_reported() {
    let mut tree = startup();
    let changes = tree
        .apply(batch(vec![
            open(1),
            view(65_536),
            append(1, 65_536),
            title(1, "Brief"),
            remove(1, 65_536),
            destroy(65_536),
            close(1),
        ]))
        .unwrap();
    assert!(changes.windows.is_empty());
    assert!(changes.live.is_empty());
    assert!(changes.destroyed.is_empty());
    assert_eq!(root_ids(&tree), vec![0]);
    assert_eq!(tree.window_declaration(id(1)), None);
    // The high-water still moved: the brief root is retired too.
    refuses(
        &mut tree,
        vec![open(1)],
        0,
        Reason::Id {
            id: id(1),
            high_water: Some(id(1)),
        },
    );
}

#[test]
fn a_close_frees_its_slot_for_a_create_in_the_same_batch() {
    let mut tree = startup();
    tree.apply(batch(vec![open(1)])).unwrap();
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(vec![close(1), view(65_536), destroy(9)])),
        Err(ApplyError::Op {
            op: 2,
            reason: Reason::Missing { id: id(9) }
        })
    );
    assert_eq!(tree, before);
    let changes = tree
        .apply(batch(vec![close(1), view(65_536), append(0, 65_536)]))
        .unwrap();
    assert_eq!(changes.windows, vec![WindowChange::Closed { root: id(1) }]);
    let created = changes
        .live
        .iter()
        .find(|change| change.id == id(65_536))
        .unwrap();
    assert!(created.created);
    assert!(changes.destroyed.is_empty());
}

#[test]
fn rollback_restores_roots_in_order_records_titles_and_the_window_high_water() {
    let mut tree = startup();
    tree.apply(batch(vec![open(1), open(2), title(2, "Two"), open(3)]))
        .unwrap();
    refuses(
        &mut tree,
        vec![
            close(2),
            open(4),
            title(4, "Four"),
            view(65_536),
            append(4, 65_536),
            destroy(9),
        ],
        5,
        Reason::Missing { id: id(9) },
    );
    assert_eq!(root_ids(&tree), vec![0, 1, 2, 3]);
    assert_eq!(tree.window_spec(id(2)), Some(spec(480.0, 360.0)));
    assert_eq!(tree.window_declaration(id(2)).unwrap().title, "Two");
    assert_eq!(tree.window_spec(id(4)), None);
    assert!(tree.get(id(4)).is_none());
    // The window high-water went back to 3, so 4 opens now.
    tree.apply(batch(vec![open(4)])).unwrap();
    // A batch-end failure rolls the windows back too.
    let mut held = startup();
    let before = held.clone();
    assert_eq!(
        crate::support::wire::apply(
            &mut held,
            json!([
                {"op":"open_window","root":1,"window":{"width":480,"height":360}},
                {"op":"scroll_list","id":0,"index":0}
            ])
        ),
        Err(ApplyError::Batch {
            reason: Reason::ScrollRequest { id: id(0) }
        })
    );
    assert_eq!(held, before);
    held.apply(batch(vec![open(1)])).unwrap();
}

#[test]
fn window_changes_follow_op_order() {
    let mut tree = startup();
    tree.apply(batch(vec![open(1)])).unwrap();
    let changes = tree
        .apply(batch(vec![open(2), close(1), open(3), open(4), close(2)]))
        .unwrap();
    assert_eq!(
        changes.windows,
        vec![
            WindowChange::Closed { root: id(1) },
            WindowChange::Opened {
                root: id(3),
                spec: spec(480.0, 360.0)
            },
            WindowChange::Opened {
                root: id(4),
                spec: spec(480.0, 360.0)
            },
        ]
    );
    assert_eq!(root_ids(&tree), vec![0, 3, 4]);
    assert!(tree.apply(batch(vec![])).unwrap().windows.is_empty());
}

#[test]
fn a_menu_bar_is_refused_on_a_window_root_and_a_title_is_accepted() {
    let mut tree = startup();
    tree.apply(batch(vec![open(1)])).unwrap();
    let menu = MenuBar {
        app_items: Vec::new(),
        menus: Vec::new(),
    };
    for declared in [Some(Box::new(menu.clone())), None] {
        refuses(
            &mut tree,
            vec![Op::MenuBar {
                root: id(1),
                menu: declared,
            }],
            0,
            Reason::Kind { id: id(1) },
        );
    }
    let changes = tree
        .apply(batch(vec![
            Op::MenuBar {
                root: id(0),
                menu: Some(Box::new(menu)),
            },
            title(1, "Settings"),
        ]))
        .unwrap();
    assert!(changes.menu_bar && changes.window);
    assert_eq!(tree.window_declaration(id(1)).unwrap().title, "Settings");
    let changes = tree.apply(batch(vec![close(1)])).unwrap();
    assert_eq!(changes.windows, vec![WindowChange::Closed { root: id(1) }]);
    assert_eq!(tree.window_declaration(id(1)), None);
}

#[test]
fn depth_is_measured_from_a_window_root() {
    let mut tree = startup();
    let first = FIRST_NODE_ID;
    let depth = u64::try_from(MAX_DEPTH).unwrap();
    let mut ops: Vec<Op> = (first..=first + depth).map(view).collect();
    ops.extend((first..first + depth).map(|node| append(node, node + 1)));
    tree.apply(batch(ops)).unwrap();
    tree.apply(batch(vec![open(1), open(2)])).unwrap();
    refuses(
        &mut tree,
        vec![append(1, first)],
        0,
        Reason::Limit {
            resource: Resource::Depth,
            limit: MAX_DEPTH,
            value: MAX_DEPTH + 1,
        },
    );
    tree.apply(batch(vec![remove(first, first + 1), append(2, first + 1)]))
        .unwrap();
}

#[test]
fn spec_values_are_bounded_at_construction() {
    for points in [0.0, -1.0, f64::NAN, f64::INFINITY, MAX_MAGNITUDE * 2.0] {
        assert_eq!(
            WindowExtent::new(points)
                .map_err(|error| matches!(error, WindowSpecError::Extent { .. })),
            Err(true),
            "{points}"
        );
    }
    for points in [MAX_MAGNITUDE, 0.5] {
        assert_eq!(extent(points).get().to_bits(), points.to_bits());
    }
    for points in [27.9, 96.1, f64::NAN, f64::NEG_INFINITY] {
        assert!(
            matches!(
                TitlebarHeight::new(points),
                Err(WindowSpecError::TitlebarHeight { .. })
            ),
            "{points}"
        );
    }
    for points in [
        MIN_TRANSPARENT_TITLEBAR,
        DEFAULT_TRANSPARENT_TITLEBAR,
        MAX_TRANSPARENT_TITLEBAR,
    ] {
        assert_eq!(
            TitlebarHeight::new(points).unwrap().get().to_bits(),
            points.to_bits()
        );
    }
    assert_eq!(
        [
            MIN_TRANSPARENT_TITLEBAR,
            DEFAULT_TRANSPARENT_TITLEBAR,
            MAX_TRANSPARENT_TITLEBAR
        ]
        .map(f64::to_bits),
        [28.0, 52.0, 96.0].map(f64::to_bits)
    );
    assert_eq!(MAX_WINDOW_ROOT, 65_535);
}

#[test]
fn the_window_key_event_is_ordered_discrete_and_payload_free() {
    let kind = EventKind::WindowKey;
    assert_eq!(kind.delivery(), Delivery::Ordered);
    assert_eq!(kind.priority(), Priority::Discrete);
    assert_eq!(kind.payload_bytes(), 0);
    let wire = json!({"node":1,"kind":"window_key","priority":"discrete"});
    let event: Event = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(event, Event { node: id(1), kind });
    assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    for refused in [
        json!({"node":1,"kind":"window_key","priority":"discrete","root":1}),
        json!({"node":1,"kind":"window_key","priority":"default"}),
    ] {
        assert!(
            serde_json::from_value::<Event>(refused.clone()).is_err(),
            "{refused}"
        );
    }
}

#[test]
fn window_errors_round_trip_on_the_wire() {
    let error = ApplyError::Op {
        op: 2,
        reason: window_error(3, WindowReason::NotEmpty),
    };
    let wire =
        json!({"level":"op","op":2,"reason":{"code":"window","root":3,"reason":"not_empty"}});
    assert_eq!(serde_json::to_value(&error).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ApplyError>(wire).unwrap(), error);
    for (reason, spelling) in [
        (WindowReason::Size, "size"),
        (WindowReason::Native, "native"),
        (WindowReason::NotEmpty, "not_empty"),
    ] {
        assert_eq!(reason.to_string(), spelling);
    }
    let limit = Reason::Limit {
        resource: Resource::Windows,
        limit: 16,
        value: 17,
    };
    assert_eq!(
        serde_json::to_value(&limit).unwrap(),
        json!({"code":"limit","resource":"windows","limit":16,"value":17})
    );
    assert!(
        serde_json::from_value::<Reason>(json!({"code":"window","root":3,"reason":"open"}))
            .is_err()
    );
}

#[test]
fn window_ops_decode_exact_shapes_and_omit_defaults() {
    // Serialization writes floats; decoding also takes the integer spellings.
    let full = json!({"op":"open_window","root":2,"window":{"width":800.0,"height":600.0,"min_width":400.0,"min_height":300.0,"resizable":false,"closable":false,"titlebar":{"transparent":{"height":52.0}}}});
    let op: Op = serde_json::from_value(full.clone()).unwrap();
    let mut expected = spec(800.0, 600.0);
    expected.min_width = Some(extent(400.0));
    expected.min_height = Some(extent(300.0));
    expected.resizable = false;
    expected.closable = false;
    expected.titlebar = WindowTitlebar::Transparent {
        height: TitlebarHeight::new(52.0).unwrap(),
    };
    assert_eq!(
        op,
        Op::OpenWindow {
            root: id(2),
            window: expected
        }
    );
    assert_eq!(serde_json::to_value(&op).unwrap(), full);
    let integers = json!({"op":"open_window","root":2,"window":{"width":800,"height":600,"min_width":400,"min_height":300,"resizable":false,"closable":false,"titlebar":{"transparent":{"height":52}}}});
    assert_eq!(serde_json::from_value::<Op>(integers).unwrap(), op);
    let short = json!({"op":"open_window","root":1,"window":{"width":480.0,"height":360.0}});
    assert_eq!(
        serde_json::from_value::<Op>(short.clone()).unwrap(),
        open(1)
    );
    assert_eq!(serde_json::to_value(open(1)).unwrap(), short);
    let explicit = json!({"op":"open_window","root":1,"window":{"width":480,"height":360,"resizable":true,"closable":true,"titlebar":"standard"}});
    assert_eq!(serde_json::from_value::<Op>(explicit).unwrap(), open(1));
    let closing = json!({"op":"close_window","root":1});
    assert_eq!(
        serde_json::from_value::<Op>(closing.clone()).unwrap(),
        close(1)
    );
    assert_eq!(serde_json::to_value(close(1)).unwrap(), closing);
}

#[test]
fn window_ops_refuse_every_inexact_shape() {
    let with = |window: serde_json::Value| json!({"op":"open_window","root":1,"window":window});
    for refused in [
        with(json!({"width":480})),
        with(json!({"width":480,"height":360,"depth":1})),
        with(json!({"width":480,"height":360,"min_width":null})),
        with(json!({"width":480,"height":360,"resizable":null})),
        with(json!({"width":0,"height":360})),
        with(json!({"width":-1,"height":360})),
        with(json!({"width":16_777_217,"height":360})),
        with(json!({"width":480,"height":360,"min_height":0})),
        with(json!({"width":480,"height":360,"titlebar":null})),
        with(json!({"width":480,"height":360,"titlebar":"transparent"})),
        with(json!({"width":480,"height":360,"titlebar":{"standard":null}})),
        with(json!({"width":480,"height":360,"titlebar":{"transparent":[52]}})),
        with(json!({"width":480,"height":360,"titlebar":{"transparent":{}}})),
        with(json!({"width":480,"height":360,"titlebar":{"transparent":{"height":20}}})),
        with(json!({"width":480,"height":360,"titlebar":{"transparent":{"height":97}}})),
        with(
            json!({"width":480,"height":360,"titlebar":{"transparent":{"height":52},"standard":1}}),
        ),
        with(json!({"width":480,"height":360,"titlebar":{"transparent":{"height":52,"x":1}}})),
        with(json!([480, 360])),
        with(json!(null)),
        json!({"op":"open_window","root":1}),
        json!({"op":"open_window","root":1.5,"window":{"width":480,"height":360}}),
        json!({"op":"close_window","root":1,"window":{}}),
        json!({"op":"close_window"}),
    ] {
        assert!(
            serde_json::from_value::<Op>(refused.clone()).is_err(),
            "{refused}"
        );
    }
}
