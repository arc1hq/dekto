//! Structural keys use the production focus route and retained commit machinery.
use super::*;
use dekto_core::{
    Batch, ItemExtent, Kind, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowsRequest,
    ListRun, ListSplice, Op, Patch, Props, PropsPatch, SelectionConfig, SelectionHighlight,
    SelectionMode, SelectionRange,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn apply(tree: &mut Tree, renderer: &mut Renderer, ops: Vec<Op>) -> TestResult {
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(tree, &changes);
    Ok(())
}

fn fixture(
    count: u32,
    mounted: u32,
) -> Result<(Tree, Renderer, NodeId), Box<dyn std::error::Error>> {
    fixture_with_outline(count, mounted, true)
}

fn fixture_with_outline(
    count: u32,
    mounted: u32,
    outline: bool,
) -> Result<(Tree, Renderer, NodeId), Box<dyn std::error::Error>> {
    let root = NodeId::new(0)?;
    let list = NodeId::new(65536)?;
    let mut tree = Tree::default();
    tree.add_root(root)?;
    let mut renderer = Renderer::new(&tree, root);
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(Props {
                focusable: true.into(),
                list: Some(Box::new(ListConfig {
                    outline,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                    windowed: true,
                    reorder: false,
                    overscan: None,
                    row_metadata: ListMetadata::default(),
                    selection: Some(SelectionConfig {
                        mode: SelectionMode::Multiple,
                        allow_empty: true,
                        highlight: SelectionHighlight::Native,
                    }),
                    stick_to_end: false,
                })),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: root,
            child: list,
        },
    ];
    for index in 0..mounted {
        let row = NodeId::new(65537 + u64::from(index))?;
        ops.push(Op::Create {
            id: row,
            kind: Kind::View(Props {
                view: dekto_core::ViewDeclarations {
                    outline_row: outline
                        .then(|| OutlineRow::new(2, true, false))
                        .transpose()?,
                    ..dekto_core::ViewDeclarations::default()
                }
                .into(),
                ..Props::default()
            }),
        });
        ops.push(Op::Append {
            parent: list,
            child: row,
        });
    }
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        list,
        1,
        count,
        if mounted == 0 {
            Box::default()
        } else {
            vec![ListRun {
                start: 0,
                count: mounted,
            }]
            .into()
        },
        vec![ListSplice {
            at: 0,
            remove: 0,
            insert: count,
        }]
        .into(),
    )?)));
    apply(&mut tree, &mut renderer, ops)?;
    renderer.change_focus(&tree, Some(list), true);
    renderer.focus_events();
    Ok((tree, renderer, list))
}

fn cursor(tree: &mut Tree, renderer: &mut Renderer, list: NodeId, index: u32) {
    renderer.replace_selection(
        tree,
        list,
        vec![SelectionRange {
            start: index,
            count: 1,
        }],
        Some(index),
        Some(index),
    );
}

fn intents(renderer: &Renderer) -> Vec<Disclosure> {
    renderer
        .outline_test_events()
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Disclosure(intent) => Some(intent),
            _ => None,
        })
        .collect()
}

fn declaration(tree: &mut Tree, renderer: &mut Renderer, value: OutlineRow) -> TestResult {
    apply(
        tree,
        renderer,
        vec![Op::Patch {
            id: NodeId::new(65537)?,
            props: PropsPatch {
                view: dekto_core::ViewPatch {
                    outline_row: Patch::Set(value),
                    ..dekto_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        }],
    )
}

#[test]
fn directional_and_modifier_matrix_and_repeat() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(3, 1)?;
    cursor(&mut tree, &mut renderer, list, 0);
    for name in ["right", "left"] {
        for recursive in [false, true] {
            let before = intents(&renderer).len();
            let modifiers = Modifiers {
                alt: recursive,
                ..Modifiers::default()
            };
            for repeat in [false, true, true] {
                assert!(renderer.key(&mut tree, name, modifiers, true, repeat));
            }
            let posted = intents(&renderer);
            assert_eq!(posted.len(), before + 3);
            for intent in posted.into_iter().skip(before) {
                assert_eq!(
                    intent.action,
                    if name == "right" {
                        DisclosureAction::Right
                    } else {
                        DisclosureAction::Left
                    }
                );
                assert_eq!(intent.recursive, recursive);
                assert_eq!(intent.input, DisclosureInput::Keyboard);
                assert_eq!(intent.index(), 0);
                assert_eq!(intent.rows_revision(), 1);
            }
        }
        for modifiers in [
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
            Modifiers {
                function: true,
                ..Modifiers::default()
            },
            Modifiers {
                alt: true,
                shift: true,
                ..Modifiers::default()
            },
        ] {
            let before = intents(&renderer).len();
            renderer.key(&mut tree, name, modifiers, true, false);
            assert_eq!(intents(&renderer).len(), before);
        }
    }
    Ok(())
}

#[test]
fn no_cursor_known_noops_and_placeholder() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(3, 1)?;
    for name in ["left", "right"] {
        assert!(!renderer.key(&mut tree, name, Modifiers::default(), true, false));
    }
    cursor(&mut tree, &mut renderer, list, 0);
    declaration(&mut tree, &mut renderer, OutlineRow::new(1, false, false)?)?;
    for name in ["left", "right"] {
        assert!(!renderer.key(&mut tree, name, Modifiers::default(), true, false));
    }
    declaration(&mut tree, &mut renderer, OutlineRow::new(1, true, false)?)?;
    assert!(!renderer.key(&mut tree, "left", Modifiers::default(), true, false));
    assert!(renderer.key(
        &mut tree,
        "left",
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        true,
        false
    ));
    declaration(&mut tree, &mut renderer, OutlineRow::new(1, true, true)?)?;
    assert!(renderer.key(&mut tree, "left", Modifiers::default(), true, false));
    assert!(renderer.key(&mut tree, "right", Modifiers::default(), true, false));
    cursor(&mut tree, &mut renderer, list, 2);
    for name in ["left", "right"] {
        assert!(renderer.key(&mut tree, name, Modifiers::default(), true, false));
        assert_eq!(intents(&renderer).last().unwrap().index(), 2);
    }
    Ok(())
}

#[test]
fn ordinary_selection_keys_and_order_before_disclosure() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(5, 1)?;
    assert!(renderer.key(&mut tree, "down", Modifiers::default(), true, false));
    assert!(renderer.key(&mut tree, "right", Modifiers::default(), true, false));
    let events = renderer.outline_test_events();
    let snapshot = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::SelectionChange(_)))
        .unwrap();
    let disclosure = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::Disclosure(_)))
        .unwrap();
    assert!(snapshot < disclosure);
    assert!(renderer.key(
        &mut tree,
        "down",
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        true,
        false
    ));
    assert_eq!(tree.list_selection(list).unwrap().cursor(), Some(1));
    assert!(renderer.key(&mut tree, "up", Modifiers::default(), true, false));
    assert_eq!(tree.list_selection(list).unwrap().cursor(), Some(0));
    assert!(renderer.key(
        &mut tree,
        "a",
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
        true,
        false
    ));
    assert_eq!(
        tree.list_selection(list).unwrap().ranges(),
        &[SelectionRange { start: 0, count: 5 }]
    );
    let before = intents(&renderer).len();
    renderer.key(&mut tree, "enter", Modifiers::default(), true, false);
    assert_eq!(intents(&renderer).len(), before);
    Ok(())
}

/// The JS `List` acts on Enter itself, for the cursor of the latest snapshot: the key has to
/// reach the focused list after that snapshot, and no native `row_action` may join it.
#[test]
fn enter_reaches_a_focused_list_as_a_key_after_the_cursors_snapshot_and_does_nothing_else()
-> TestResult {
    for outline in [false, true] {
        let (mut tree, mut renderer, list) = fixture_with_outline(3, 3, outline)?;
        for name in ["down", "down", "enter"] {
            renderer.key(&mut tree, name, Modifiers::default(), true, false);
        }
        let events: Vec<String> = renderer
            .outline_test_events()
            .iter()
            .map(|event| {
                assert_eq!(event.node, list);
                match &event.kind {
                    EventKind::KeyDown { key, .. } => key.as_str().to_owned(),
                    EventKind::SelectionChange(change) => format!("cursor {:?}", change.cursor),
                    other => format!("{other:?}"),
                }
            })
            .collect();
        assert_eq!(
            events,
            ["down", "cursor Some(0)", "down", "cursor Some(1)", "enter"],
            "outline: {outline}"
        );
    }
    Ok(())
}

#[test]
fn inactive_embedded_focus_and_destroyed_targets_do_not_disclose() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(3, 1)?;
    cursor(&mut tree, &mut renderer, list, 0);
    renderer.focus.inactive = true;
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    renderer.focus.inactive = false;
    // The route requires the target itself to be the list, regardless of the
    // descendant control kind (input, slider, selectable text or button).
    renderer.focus.target = Some(NodeId::new(65537)?);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    renderer.focus.target = Some(list);
    apply(
        &mut tree,
        &mut renderer,
        vec![
            Op::Remove {
                parent: NodeId::new(0)?,
                child: list,
            },
            Op::Destroy { id: list },
        ],
    )?;
    renderer.focus.target = Some(list);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    assert!(intents(&renderer).is_empty());
    Ok(())
}

#[test]
fn one_declaration_change_among_twenty_thousand_rows_reads_one_view() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(20_000, 20_000)?;
    cursor(&mut tree, &mut renderer, list, 0);
    VIEW_READS.with(|reads| reads.set(0));
    declaration(&mut tree, &mut renderer, OutlineRow::new(1, false, false)?)?;
    assert_eq!(VIEW_READS.with(std::cell::Cell::get), 1);
    assert_eq!(renderer.outline_rows.as_ref().unwrap().rows.len(), 20_000);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    Ok(())
}

fn headless_fixture() -> Result<crate::headless::Headless, Box<dyn std::error::Error>> {
    use crate::headless::Headless;
    let (tree, _, list) = fixture(3, 1)?;
    let row = NodeId::new(65537)?;
    let mut native = Headless::new()?;
    let mut ops = vec![
        Op::Create {
            id: list,
            kind: Kind::View(props(tree.get(list).unwrap()).unwrap().clone()),
        },
        Op::Append {
            parent: native.root(),
            child: list,
        },
        Op::Create {
            id: row,
            kind: Kind::View(props(tree.get(row).unwrap()).unwrap().clone()),
        },
        Op::Append {
            parent: list,
            child: row,
        },
        Op::ListRows(Box::new(ListRowsRequest::new(
            list,
            1,
            3,
            vec![ListRun { start: 0, count: 1 }].into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 3,
            }]
            .into(),
        )?)),
    ];
    for (offset, kind) in [
        Kind::TextInput(Box::default()),
        Kind::Slider(Box::default()),
        Kind::Text(Props {
            focusable: true.into(),
            selectable: true,
            ..Props::default()
        }),
        Kind::View(Props {
            focusable: true.into(),
            press: true,
            ..Props::default()
        }),
    ]
    .into_iter()
    .enumerate()
    {
        let id = NodeId::new(65538 + u64::try_from(offset)?)?;
        ops.push(Op::Create { id, kind });
        ops.push(Op::Append {
            parent: row,
            child: id,
        });
    }
    native.handle().submit(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    native.apply_next()?;
    native.render_pass();
    Ok(native)
}

#[test]
fn production_headless_dispatch_and_embedded_controls() -> TestResult {
    let mut native = headless_fixture()?;
    native.focus_steps(1, false);
    native.take_events();
    native.key("down", Modifiers::default(), true, false);
    native.key("right", Modifiers::default(), true, false);
    native.key("right", Modifiers::default(), true, true);
    let events = native.take_events();
    let snapshot = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::SelectionChange(_)))
        .unwrap();
    let disclosure = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::Disclosure(_)))
        .unwrap();
    assert!(snapshot < disclosure);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::Disclosure(_)))
            .count(),
        2
    );
    for _ in 0..4 {
        native.focus_steps(1, false);
        native.take_events();
        for name in ["left", "right"] {
            native.key(name, Modifiers::default(), true, false);
            native.key(
                name,
                Modifiers {
                    alt: true,
                    ..Modifiers::default()
                },
                true,
                false,
            );
        }
        assert!(
            !native
                .take_events()
                .iter()
                .any(|event| matches!(event.kind, EventKind::Disclosure(_)))
        );
    }
    Ok(())
}

#[test]
fn splices_and_mount_rebinding_use_current_revision_and_identity() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(3, 1)?;
    cursor(&mut tree, &mut renderer, list, 0);
    declaration(&mut tree, &mut renderer, OutlineRow::new(1, false, false)?)?;
    VIEW_READS.with(|reads| reads.set(0));
    // Same wrapper, new logical coordinate: a mount-only answer needs no
    // declaration work and must not make the old placeholder look like a leaf.
    apply(
        &mut tree,
        &mut renderer,
        vec![Op::ListRows(Box::new(ListRowsRequest::new(
            list,
            1,
            3,
            vec![ListRun { start: 2, count: 1 }].into(),
            Box::default(),
        )?))],
    )?;
    assert_eq!(VIEW_READS.with(std::cell::Cell::get), 0);
    assert!(renderer.key_outline(&tree, "right", Modifiers::default()));
    cursor(&mut tree, &mut renderer, list, 2);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    apply(
        &mut tree,
        &mut renderer,
        vec![Op::ListRows(Box::new(ListRowsRequest::new(
            list,
            2,
            4,
            vec![ListRun { start: 3, count: 1 }].into(),
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 1,
            }]
            .into(),
        )?))],
    )?;
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    cursor(&mut tree, &mut renderer, list, 0);
    assert!(renderer.key_outline(&tree, "right", Modifiers::default()));
    let intent = *intents(&renderer).last().unwrap();
    assert_eq!(intent.rows_revision(), 2);
    assert_eq!(intent.index(), 0);
    assert_eq!(
        EventKind::Disclosure(intent).delivery(),
        dekto_core::Delivery::Ordered
    );
    Ok(())
}

#[test]
fn hidden_detached_and_no_longer_outline_lists_reject_intents() -> TestResult {
    let (mut tree, mut renderer, list) = fixture(3, 1)?;
    cursor(&mut tree, &mut renderer, list, 0);
    apply(
        &mut tree,
        &mut renderer,
        vec![Op::Patch {
            id: list,
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    renderer.focus.target = Some(list);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    apply(
        &mut tree,
        &mut renderer,
        vec![
            Op::Patch {
                id: list,
                props: PropsPatch {
                    hidden: Patch::Reset,
                    ..PropsPatch::default()
                },
            },
            Op::Remove {
                parent: NodeId::new(0)?,
                child: list,
            },
        ],
    )?;
    renderer.focus.target = Some(list);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    let mut config = props(tree.get(list).unwrap())
        .unwrap()
        .list
        .as_deref()
        .unwrap()
        .clone();
    config.outline = false;
    let reset_row = PropsPatch {
        view: dekto_core::ViewPatch {
            outline_row: Patch::Reset,
            ..dekto_core::ViewPatch::default()
        }
        .into(),
        ..PropsPatch::default()
    };
    apply(
        &mut tree,
        &mut renderer,
        vec![
            Op::Append {
                parent: NodeId::new(0)?,
                child: list,
            },
            Op::Patch {
                id: NodeId::new(65537)?,
                props: reset_row,
            },
            Op::Patch {
                id: list,
                props: PropsPatch {
                    list: Some(Box::new(Patch::Set(config))),
                    ..PropsPatch::default()
                },
            },
        ],
    )?;
    renderer.change_focus(&tree, Some(list), true);
    assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
    assert!(renderer.outline_rows.is_none());
    Ok(())
}

#[test]
fn modal_and_menu_layers_keep_first_refusal() -> TestResult {
    use dekto_core::{
        Finite, Layer, ModalLayer, NonNegative, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
        PopoverLayer, PopoverNavigation, PopoverSide,
    };
    for menu in [false, true] {
        let (mut tree, mut renderer, list) = fixture(3, 1)?;
        cursor(&mut tree, &mut renderer, list, 0);
        let layer = NodeId::new(65538)?;
        let declaration = if menu {
            Layer::Popover(PopoverLayer {
                anchor: PopoverAnchor::Point([Finite::new(0.0)?; 2]),
                side: PopoverSide::Bottom,
                align: PopoverAlign::Start,
                offset: NonNegative::ZERO,
                match_width: false,
                navigation: PopoverNavigation::Menu,
                initial_focus: PopoverInitialFocus::First,
            })
        } else {
            Layer::Modal(ModalLayer::default())
        };
        let mut ops = vec![
            Op::Create {
                id: layer,
                kind: Kind::View(Props {
                    view: declaration.into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: NodeId::new(0)?,
                child: layer,
            },
        ];
        if menu {
            ops.push(Op::Remove {
                parent: NodeId::new(0)?,
                child: list,
            });
            ops.push(Op::Append {
                parent: layer,
                child: list,
            });
        }
        apply(&mut tree, &mut renderer, ops)?;
        renderer.focus.target = Some(list);
        assert!(!renderer.key_outline(&tree, "right", Modifiers::default()));
        assert!(intents(&renderer).is_empty());
    }
    Ok(())
}

#[test]
fn plain_twenty_thousand_row_mount_and_middle_insert_read_no_outline_views() -> TestResult {
    VIEW_READS.with(|reads| reads.set(0));
    let (mut tree, mut renderer, list) = fixture_with_outline(20_000, 20_000, false)?;
    assert_eq!(VIEW_READS.with(std::cell::Cell::get), 0);
    assert!(renderer.outline_rows.is_none());
    let inserted = NodeId::new(85_537)?;
    apply(
        &mut tree,
        &mut renderer,
        vec![
            Op::Create {
                id: inserted,
                kind: Kind::View(Props::default()),
            },
            Op::Insert {
                parent: list,
                child: inserted,
                before: NodeId::new(75_537)?,
            },
            Op::ListRows(Box::new(ListRowsRequest::new(
                list,
                2,
                20_001,
                vec![ListRun {
                    start: 0,
                    count: 20_001,
                }]
                .into(),
                vec![ListSplice {
                    at: 10_000,
                    remove: 0,
                    insert: 1,
                }]
                .into(),
            )?)),
        ],
    )?;
    assert_eq!(VIEW_READS.with(std::cell::Cell::get), 0);
    assert!(renderer.outline_rows.is_none());
    Ok(())
}
