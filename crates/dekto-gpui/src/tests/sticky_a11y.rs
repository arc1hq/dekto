//! Section accessibility publication through the native headless renderer.
use super::*;
use crate::tests::{OpenActive, id};
use crate::{
    application::Surface,
    retained::{list_logical::LogicalRow, list_sticky::StickyIndex},
};
use dekto_core::{
    Batch, ItemExtent, Kind, Length, ListAxis, ListConfig, ListExtent, ListMetadata, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, NonNegative, Op, Patch, Props, PropsPatch, Style,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{error::Error, rc::Rc};
type TestResult = Result<(), Box<dyn Error>>;
const LIST: u64 = 65_536;
const FIRST: u64 = 65_537;

fn metadata(entries: &[(u32, bool)]) -> ListMetadata {
    ListMetadata::new(
        &entries
            .iter()
            .map(|&(row, sticky)| ListRowMetadata::new(row, ListRowKind::Header, sticky).unwrap())
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

fn config(horizontal: bool, windowed: bool) -> ListConfig {
    ListConfig {
        outline: false,
        reorder: false,
        selection: None,
        axis: if horizontal {
            ListAxis::Horizontal
        } else {
            ListAxis::Vertical
        },
        extent: ListExtent::Fixed(ItemExtent::new(20.0).unwrap()),
        overscan: Some(dekto_core::Overscan::new(0.0).unwrap()),
        row_metadata: metadata(&[(0, true), (10_000, true)]),
        windowed,
        stick_to_end: false,
    }
}

fn apply(cx: &mut VisualTestContext, entity: &Entity<Surface>, ops: Vec<Op>) -> TestResult {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                Batch {
                    version: dekto_core::PROTOCOL_VERSION,
                    ops,
                },
                cx,
            )
        })
    })?;
    Ok(())
}

fn with_list(
    config: ListConfig,
    count: u32,
    runs: &[ListRun],
    test: impl FnOnce(&mut VisualTestContext, &Entity<Surface>) -> TestResult,
) -> TestResult {
    let windowed = config.windowed;
    let measured = matches!(config.extent, ListExtent::Estimated(_));
    let intrinsic_extent = match config.extent {
        dekto_core::ListExtent::Estimated(extent) => extent.get(),
        dekto_core::ListExtent::Fixed(_) => 20.0,
    };
    let horizontal = config.axis == ListAxis::Horizontal;
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        let mut tree = Tree::default();
        tree.add_root(id(0)).unwrap();
        Surface::new(
            tree,
            id(0),
            crate::Options::default().background,
            Rc::new(|_| {}),
            window,
            cx,
        )
    });
    let mut ops = vec![
        Op::Create {
            id: id(LIST),
            kind: Kind::View(Props {
                style: Style {
                    width: Some(Length::Points(NonNegative::new(100.0)?)),
                    height: Some(Length::Points(NonNegative::new(100.0)?)),
                    ..Style::default()
                }
                .into(),
                list: Some(Box::new(config)),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(0),
            child: id(LIST),
        },
    ];
    for run in runs {
        for row in run.start..run.start + run.count {
            let child = id(FIRST + u64::from(row));
            ops.extend([
                Op::Create {
                    id: child,
                    kind: Kind::View(Props {
                        press: true,
                        style: if measured {
                            Style {
                                width: horizontal.then(|| {
                                    Length::Points(
                                        NonNegative::new(intrinsic_extent).expect("test extent"),
                                    )
                                }),
                                height: (!horizontal).then(|| {
                                    Length::Points(
                                        NonNegative::new(intrinsic_extent).expect("test extent"),
                                    )
                                }),
                                ..Style::default()
                            }
                        } else {
                            Style::default()
                        }
                        .into(),
                        ..Props::default()
                    }),
                },
                Op::Append {
                    parent: id(LIST),
                    child,
                },
            ]);
        }
    }
    if windowed {
        ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
            id(LIST),
            1,
            count,
            runs.into(),
            Box::new([dekto_core::ListSplice {
                at: 0,
                remove: 0,
                insert: count,
            }]),
        )?)));
    }
    apply(cx, &entity, ops)?;
    test(cx, &entity)
}

fn scroll(cx: &mut VisualTestContext, entity: &Entity<Surface>, offset: f64) {
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            let slot = surface.renderer.nodes.slot(id(LIST)).unwrap();
            let horizontal = props(surface.tree(cx).get(id(LIST)).expect("list"))
                .and_then(|props| props.list.as_ref())
                .is_some_and(|config| config.axis == ListAxis::Horizontal);
            surface
                .renderer
                .nodes
                .get_mut(slot)
                .scroll
                .as_mut()
                .unwrap()
                .place_logical(crate::retained::scroll::LogicalAxes {
                    x: if horizontal { offset } else { 0.0 },
                    y: if horizontal { 0.0 } else { offset },
                });
            window.refresh();
        });
    });
}

fn placement(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
) -> Option<crate::retained::list_sticky::StickyPlacement> {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .list_indices
            .find(id(LIST))
            .unwrap()
            .sticky_placement()
    })
}

fn viewport() -> Bounds<Pixels> {
    Bounds {
        origin: gpui::point(gpui::px(0.0), gpui::px(0.0)),
        size: gpui::size(gpui::px(100.0), gpui::px(100.0)),
    }
}

fn snapshot(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> Snapshot {
    cx.update(|_, cx| {
        let surface = entity.read(cx);
        let scale = surface.renderer.scale.unwrap_or(1.0);
        let mut snapshot = Snapshot::build(surface.tree(cx), &surface.renderer, viewport(), scale);
        // Build with the actual device scale, then compare logical-point boxes.
        for entry in &mut snapshot.entries {
            if let Some(bounds) = entry.node.bounds() {
                let scale = f64::from(scale);
                entry.node.set_bounds(accesskit::Rect {
                    x0: bounds.x0 / scale,
                    y0: bounds.y0 / scale,
                    x1: bounds.x1 / scale,
                    y1: bounds.y1 / scale,
                });
            }
        }
        snapshot
    })
}

fn entry(snapshot: &Snapshot, value: u64) -> &Node {
    &snapshot
        .entries
        .iter()
        .find(|entry| entry.id == id(value))
        .unwrap_or_else(|| unreachable!("published {value}"))
        .node
}

#[test]
fn ranks_exclude_interleaved_markers_and_track_hidden_markers_and_items() -> TestResult {
    let mut declaration = config(false, false);
    declaration.row_metadata = ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Header, false)?,
        ListRowMetadata::new(2, ListRowKind::Decoration, false)?,
        ListRowMetadata::new(4, ListRowKind::Header, false)?,
        ListRowMetadata::new(6, ListRowKind::Decoration, false)?,
    ])?;
    with_list(
        declaration,
        12,
        &[ListRun {
            start: 0,
            count: 12,
        }],
        |cx, entity| {
            let initial = snapshot(cx, entity);
            assert_eq!(entry(&initial, LIST).size_of_set(), Some(8));
            assert_eq!(entry(&initial, FIRST).role(), Role::Heading);
            assert_eq!(entry(&initial, FIRST).position_in_set(), None);
            assert_eq!(entry(&initial, FIRST + 1).position_in_set(), Some(1));
            assert_eq!(entry(&initial, FIRST + 3).position_in_set(), Some(2));
            for row in [0, 1] {
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST + row),
                        props: PropsPatch {
                            hidden: Patch::Set(true),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
            }
            let hidden = snapshot(cx, entity);
            assert_eq!(entry(&hidden, LIST).size_of_set(), Some(7));
            assert_eq!(entry(&hidden, FIRST + 3).position_in_set(), Some(1));
            Ok(())
        },
    )
}

#[test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn pin_is_unique_translated_with_descendants_in_both_axes_and_modes() -> TestResult {
    for horizontal in [false, true] {
        for measured in [false, true] {
            for windowed in [false, true] {
                let mut declaration = config(horizontal, windowed);
                declaration.row_metadata = metadata(&[(0, true), (990, true)]);
                if measured {
                    declaration.extent =
                        ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(20.0)?);
                }
                with_list(
                    declaration,
                    1000,
                    &[ListRun {
                        start: 0,
                        count: 1000,
                    }],
                    |cx, entity| {
                        apply(
                            cx,
                            entity,
                            vec![
                                Op::Create {
                                    id: id(90_000),
                                    kind: Kind::View(Props {
                                        accessibility: Some(Box::new(Accessibility {
                                            role: Some(AccessibilityRole::Button),
                                            ..Accessibility::default()
                                        })),
                                        style: Style {
                                            width: Some(Length::Points(NonNegative::new(10.0)?)),
                                            height: Some(Length::Points(NonNegative::new(10.0)?)),
                                            ..Style::default()
                                        }
                                        .into(),
                                        ..Props::default()
                                    }),
                                },
                                Op::Append {
                                    parent: id(FIRST),
                                    child: id(90_000),
                                },
                            ],
                        )?;
                        scroll(cx, entity, 10000.0);
                        let pin = placement(cx, entity).expect("pin");
                        assert_eq!(pin.row, LogicalRow(0));
                        let published = snapshot(cx, entity);
                        assert_eq!(
                            published
                                .entries
                                .iter()
                                .filter(|entry| entry.id == id(FIRST))
                                .count(),
                            1
                        );
                        let bounds = entry(&published, FIRST).bounds().expect("bounds");
                        assert_eq!(if horizontal { bounds.x0 } else { bounds.y0 }, 0.0);
                        assert_eq!(if horizontal { bounds.x1 } else { bounds.y1 }, 20.0);
                        let descendant = entry(&published, 90_000).bounds().expect("descendant");
                        assert_eq!(descendant.x0, 0.0);
                        assert_eq!(descendant.y0, 0.0);
                        let list = published
                            .entries
                            .iter()
                            .find(|entry| entry.id == id(LIST))
                            .expect("list");
                        assert_eq!(
                            published
                                .entries
                                .get(list.children.first().expect("children").0)
                                .expect("child index")
                                .id,
                            id(FIRST)
                        );
                        cx.update(|_, cx| {
                            entity.update(cx, |surface, cx| {
                                assert!(surface.lease(cx, |renderer, core, _| {
                                    renderer.accessibility_action(
                                        &mut core.tree,
                                        id(FIRST),
                                        actions::AccessibilityAction::ScrollIntoView,
                                    )
                                }));
                                assert_eq!(surface.renderer.focus.reveal, None);
                            });
                        });
                        Ok(())
                    },
                )?;
            }
        }
    }
    Ok(())
}

#[test]
fn million_rows_ten_thousand_sections_publish_bounded_unnamed_header_placeholder() -> TestResult {
    let mut declaration = config(false, true);
    declaration.row_metadata = ListMetadata::new(
        &(0..10000)
            .map(|section| ListRowMetadata::new(section * 100, ListRowKind::Header, true))
            .collect::<Result<Vec<_>, _>>()?,
    )?;
    with_list(declaration, 1_000_000, &[], |cx, entity| {
        scroll(cx, entity, 10_001_000.0);
        let before = crate::retained::list_sticky::comparison_count();
        let published = snapshot(cx, entity);
        let work = crate::retained::list_sticky::comparison_count() - before;
        assert!(work < 1000, "metadata probes: {work}");
        assert!(published.entries.len() < 20);
        assert_eq!(entry(&published, LIST).size_of_set(), Some(990_000));
        let headers: Vec<_> = published
            .entries
            .iter()
            .filter(|entry| entry.node.role() == Role::Heading)
            .collect();
        assert_eq!(headers.len(), 1);
        let header = headers.first().expect("header");
        assert_eq!(header.node.level(), Some(1));
        assert!(header.node.is_busy());
        assert_eq!(header.node.label(), None);
        assert!(header.children.is_empty());
        assert_eq!(header.node.position_in_set(), None);
        assert!(
            header
                .node
                .supports_action(accesskit::Action::ScrollIntoView)
        );
        assert!(!header.node.supports_action(accesskit::Action::Focus));
        assert!(!header.node.supports_action(accesskit::Action::Click));
        assert_eq!(header.node.bounds().map(|bounds| bounds.y0), Some(0.0));
        let target = header.target();
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                let before = surface.renderer.logical_scroll_offset(id(LIST));
                assert!(surface.lease(cx, |renderer, core, _| {
                    renderer.accessibility_action(
                        &mut core.tree,
                        target,
                        actions::AccessibilityAction::ScrollIntoView,
                    )
                }));
                assert_eq!(surface.renderer.logical_scroll_offset(id(LIST)), before);
            });
        });
        Ok(())
    })
}

#[test]
fn collapsed_summary_distinguishes_layout_and_item_ranks() -> TestResult {
    let table = ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Header, true)?,
        ListRowMetadata::new(2, ListRowKind::Decoration, false)?,
    ])?;
    let mut index = StickyIndex::new(&table);
    assert_eq!(index.visible_item_rank(LogicalRow(5), 5).0, 3);
    index.set_collapsed(LogicalRow(0), true);
    assert_eq!(index.visible_item_rank(LogicalRow(5), 4).0, 3);
    index.set_collapsed(LogicalRow(1), true);
    assert_eq!(index.visible_item_rank(LogicalRow(5), 3).0, 2);
    index.set_collapsed(LogicalRow(0), false);
    assert_eq!(index.visible_item_rank(LogicalRow(5), 4).0, 2);
    Ok(())
}

#[test]
fn far_focus_and_far_pin_keep_logical_order_and_plain_lists_match_inactive_metadata() -> TestResult
{
    let mut plain = None;
    for declared in [false, true] {
        let mut declaration = config(false, false);
        declaration.row_metadata = if declared {
            ListMetadata::new(&[ListRowMetadata::new(999, ListRowKind::Item, true)?])?
        } else {
            ListMetadata::default()
        };
        with_list(
            declaration,
            1000,
            &[ListRun {
                start: 0,
                count: 1000,
            }],
            |cx, entity| {
                scroll(cx, entity, 10000.0);
                let update = tests::update(snapshot(cx, entity));
                if let Some(plain) = &plain {
                    assert_eq!(&update.nodes, plain);
                } else {
                    plain = Some(update.nodes);
                }
                Ok(())
            },
        )?;
    }
    let mut declaration = config(false, true);
    declaration.row_metadata = metadata(&[(0, true), (990, true)]);
    with_list(
        declaration,
        1000,
        &[ListRun {
            start: 0,
            count: 1000,
        }],
        |cx, entity| {
            scroll(cx, entity, 10000.0);
            cx.update(|_, cx| {
                entity.update(cx, |surface, _| {
                    surface.renderer.focus.target = Some(id(FIRST + 900));
                });
            });
            let published = snapshot(cx, entity);
            assert_eq!(
                published
                    .entries
                    .iter()
                    .filter(|entry| entry.id == id(FIRST))
                    .count(),
                1
            );
            assert!(
                published
                    .entries
                    .iter()
                    .any(|entry| entry.id == id(FIRST + 900))
            );
            let list = published
                .entries
                .iter()
                .find(|entry| entry.id == id(LIST))
                .expect("list");
            let ids: Vec<_> = list
                .children
                .iter()
                .map(|index| published.entries.get(index.0).expect("child index").id)
                .collect();
            assert_eq!(ids.first(), Some(&id(FIRST)));
            assert_eq!(ids.last(), Some(&id(FIRST + 900)));
            Ok(())
        },
    )
}

#[test]
fn unmounting_hidden_rows_restores_unknown_visibility_and_metadata_replacement_reads_hidden_state()
-> TestResult {
    let mut declaration = config(false, true);
    declaration.row_metadata = metadata(&[(0, false), (10, false)]);
    with_list(
        declaration.clone(),
        100,
        &[ListRun {
            start: 0,
            count: 20,
        }],
        |cx, entity| {
            for row in [0, 1] {
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST + row),
                        props: PropsPatch {
                            hidden: Patch::Set(true),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
            }
            assert_eq!(entry(&snapshot(cx, entity), LIST).size_of_set(), Some(97));
            declaration.row_metadata = metadata(&[(0, false), (10, false), (12, false)]);
            apply(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(LIST),
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(declaration))),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            assert_eq!(entry(&snapshot(cx, entity), LIST).size_of_set(), Some(96));
            let mut ops = Vec::new();
            for row in [0, 1] {
                ops.push(Op::Remove {
                    parent: id(LIST),
                    child: id(FIRST + row),
                });
                ops.push(Op::Destroy {
                    id: id(FIRST + row),
                });
            }
            ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
                id(LIST),
                1,
                100,
                Box::new([ListRun {
                    start: 2,
                    count: 18,
                }]),
                Box::new([]),
            )?)));
            apply(cx, entity, ops)?;
            assert_eq!(entry(&snapshot(cx, entity), LIST).size_of_set(), Some(97));
            Ok(())
        },
    )
}

#[test]
#[expect(clippy::float_cmp, reason = "tests use exact whole-point geometry")]
fn pushed_header_bounds_and_descendants_share_the_occupied_clip() -> TestResult {
    for horizontal in [false, true] {
        let mut declaration = config(horizontal, false);
        declaration.row_metadata = metadata(&[(0, true), (5, true)]);
        with_list(
            declaration,
            20,
            &[ListRun {
                start: 0,
                count: 20,
            }],
            |cx, entity| {
                apply(
                    cx,
                    entity,
                    vec![
                        Op::Create {
                            id: id(90_000),
                            kind: Kind::View(Props {
                                accessibility: Some(Box::new(Accessibility {
                                    role: Some(AccessibilityRole::Button),
                                    ..Accessibility::default()
                                })),
                                style: Style {
                                    width: Some(Length::Points(NonNegative::new(12.0)?)),
                                    height: Some(Length::Points(NonNegative::new(12.0)?)),
                                    ..Style::default()
                                }
                                .into(),
                                ..Props::default()
                            }),
                        },
                        Op::Append {
                            parent: id(FIRST),
                            child: id(90_000),
                        },
                    ],
                )?;
                scroll(cx, entity, 90.0);
                let published = snapshot(cx, entity);
                let bounds = entry(&published, FIRST).bounds().expect("header");
                assert_eq!(if horizontal { bounds.x0 } else { bounds.y0 }, 0.0);
                assert_eq!(if horizontal { bounds.x1 } else { bounds.y1 }, 10.0);
                let child = entry(&published, 90_000).bounds().expect("child");
                assert_eq!(if horizontal { child.x0 } else { child.y0 }, 0.0);
                assert_eq!(
                    if horizontal { child.x1 } else { child.y1 },
                    2.0,
                    "horizontal={horizontal}, bounds={bounds:?}, child={child:?}"
                );
                Ok(())
            },
        )?;
    }
    Ok(())
}

#[test]
fn decorations_keep_meaningful_mounted_text_but_omit_empty_wrappers() -> TestResult {
    let mut declaration = config(false, false);
    declaration.row_metadata = ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Decoration, false)?,
        ListRowMetadata::new(1, ListRowKind::Decoration, false)?,
    ])?;
    with_list(
        declaration,
        20,
        &[ListRun {
            start: 0,
            count: 20,
        }],
        |cx, entity| {
            apply(
                cx,
                entity,
                vec![
                    Op::Patch {
                        id: id(FIRST),
                        props: PropsPatch {
                            press: Patch::Set(false),
                            ..PropsPatch::default()
                        },
                    },
                    Op::Patch {
                        id: id(FIRST + 1),
                        props: PropsPatch {
                            press: Patch::Set(false),
                            ..PropsPatch::default()
                        },
                    },
                    Op::Create {
                        id: id(90_000),
                        kind: Kind::Text(Props::default()),
                    },
                    Op::Create {
                        id: id(90_001),
                        kind: Kind::Raw("Actual footer".into()),
                    },
                    Op::Append {
                        parent: id(90_000),
                        child: id(90_001),
                    },
                    Op::Append {
                        parent: id(FIRST),
                        child: id(90_000),
                    },
                ],
            )?;
            let published = snapshot(cx, entity);
            assert_eq!(entry(&published, FIRST).position_in_set(), None);
            assert_eq!(entry(&published, 90_000).value(), Some("Actual footer"));
            assert!(
                !published
                    .entries
                    .iter()
                    .any(|entry| entry.id == id(FIRST + 1))
            );
            Ok(())
        },
    )
}

/// Ops giving header row `row` a title paragraph and a nested pressable button with
/// its own text, the gallery's section header shape; ids start at `base`.
fn titled_header(row: u64, base: u64, title: &str) -> Vec<Op> {
    let paragraph = |paragraph: u64, raw: u64, text: &str, parent: u64| {
        vec![
            Op::Create {
                id: id(paragraph),
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: id(raw),
                kind: Kind::Raw(text.into()),
            },
            Op::Append {
                parent: id(paragraph),
                child: id(raw),
            },
            Op::Append {
                parent: id(parent),
                child: id(paragraph),
            },
        ]
    };
    let mut ops = paragraph(base, base + 1, title, FIRST + row);
    ops.extend([
        Op::Create {
            id: id(base + 2),
            kind: Kind::View(Props {
                press: true,
                accessibility: Some(Box::new(Accessibility {
                    role: Some(AccessibilityRole::Button),
                    ..Accessibility::default()
                })),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(FIRST + row),
            child: id(base + 2),
        },
    ]);
    ops.extend(paragraph(base + 3, base + 4, "Mark", base + 2));
    ops
}

#[test]
fn pinned_and_unlaid_headers_are_named_by_their_title_not_their_controls() -> TestResult {
    for windowed in [false, true] {
        let mut declaration = config(false, windowed);
        declaration.row_metadata = metadata(&[(0, true), (990, true)]);
        with_list(
            declaration,
            1000,
            &[ListRun {
                start: 0,
                count: 1000,
            }],
            |cx, entity| {
                let mut ops = titled_header(0, 90_000, "Section 1");
                ops.extend(titled_header(990, 90_010, "Section 2"));
                apply(cx, entity, ops)?;
                // Rows 985..990 fill the viewport: row 0 is pinned and translated, and
                // header row 990 is the trailing neighbour, published without layout.
                scroll(cx, entity, 19_700.0);
                let pin = placement(cx, entity).expect("pin");
                assert_eq!(pin.row, LogicalRow(0));
                let published = snapshot(cx, entity);
                let pinned = entry(&published, FIRST);
                assert_eq!(pinned.role(), Role::Heading);
                assert_eq!(pinned.label(), Some("Section 1"), "windowed={windowed}");
                assert_eq!(entry(&published, 90_000).value(), Some("Section 1"));
                let neighbour = entry(&published, FIRST + 990);
                assert_eq!(neighbour.role(), Role::Heading);
                assert!(neighbour.bounds().is_some());
                assert_eq!(neighbour.label(), Some("Section 2"), "windowed={windowed}");
                // Childless: it took the unrealized path, not a realized one.
                assert!(!published.entries.iter().any(|entry| entry.id == id(90_010)));
                Ok(())
            },
        )?;
    }
    Ok(())
}

/// A decoration row is published when it shows something. A secure input shows nothing
/// to read, yet must stay reachable, filled or not; a bare View is left out.
#[test]
fn a_decoration_row_that_holds_only_a_secure_input_is_published() -> TestResult {
    for text in ["", "hunter2"] {
        let mut declaration = config(false, false);
        declaration.row_metadata = ListMetadata::new(&[
            ListRowMetadata::new(1, ListRowKind::Decoration, false)?,
            ListRowMetadata::new(2, ListRowKind::Decoration, false)?,
        ])?;
        with_list(
            declaration,
            12,
            &[ListRun {
                start: 0,
                count: 12,
            }],
            |cx, entity| {
                let mut ops = vec![Op::Create {
                    id: id(90_000),
                    kind: crate::tests::fixtures::secure_input(text, Props::default()),
                }];
                ops.push(Op::Append {
                    parent: id(FIRST + 1),
                    child: id(90_000),
                });
                for row in [1, 2] {
                    ops.push(Op::Patch {
                        id: id(FIRST + row),
                        props: PropsPatch {
                            press: Patch::Set(false),
                            ..PropsPatch::default()
                        },
                    });
                }
                apply(cx, entity, ops)?;
                let published = snapshot(cx, entity);
                let has = |node| published.entries.iter().any(|entry| entry.id == id(node));
                assert!(has(90_000), "holding {text:?}");
                assert!(!has(FIRST + 2));
                let field = entry(&published, 90_000);
                assert_eq!(field.role(), Role::PasswordInput);
                assert_eq!(field.value(), Some(""));
                Ok(())
            },
        )?;
    }
    Ok(())
}
