#![expect(
    clippy::float_cmp,
    reason = "geometry expectations use exact dyadic/whole-point inputs"
)]
use super::admission::{MAX_ADMITTED_ROWS, ROW_COMPUTATIONS_PER_FRAME};
use super::measured::prioritize_pin;
use super::*;
use crate::application::Surface;
use crate::tests::{OpenActive, id};
use dekto_core::{
    Batch, ItemExtent, Kind, Length, ListConfig, ListExtent, ListMetadata, ListRowKind,
    ListRowMetadata, ListRowsRequest, ListRun, NonNegative, Op, Patch, Props, PropsPatch, Style,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::collections::HashSet;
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
    let measured = measured_extent(config.extent);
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
            let axis = live_axis(surface.tree(cx), id(LIST));
            surface
                .renderer
                .nodes
                .get_mut(slot)
                .scroll
                .as_mut()
                .unwrap()
                .place_logical(along(axis, offset));
            window.refresh();
        });
    });
}

fn placement(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
) -> Option<super::super::list_sticky::StickyPlacement> {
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

fn measured_config(horizontal: bool, windowed: bool) -> ListConfig {
    let mut declaration = config(horizontal, windowed);
    declaration.extent =
        ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(20.0).expect("test estimate"));
    declaration
}

#[test]
fn each_measurement_pass_resolves_its_held_targets_own_extent() -> TestResult {
    assert_eq!(size_of::<dekto_core::ListScroll>(), 40);
    assert_eq!(size_of::<super::super::NodeState>(), 232);
    for windowed in [false, true] {
        let mut declaration = measured_config(false, windowed);
        declaration.row_metadata = ListMetadata::default();
        with_list(
            declaration,
            2_000,
            &[ListRun {
                start: 0,
                count: 2_000,
            }],
            |cx, entity| {
                cx.update(|window, cx| {
                    entity.update(cx, |surface, cx| -> TestResult {
                        let target = dekto_core::IndexTarget::new(1_000, 0.5, 0.0)?;
                        surface.apply(
                            Batch {
                                version: dekto_core::PROTOCOL_VERSION,
                                ops: vec![Op::Patch {
                                    id: id(FIRST + 1_000),
                                    props: PropsPatch {
                                        style: Patch::Set(
                                            Style {
                                                height: Some(Length::Points(NonNegative::new(
                                                    30.0,
                                                )?)),
                                                ..Style::default()
                                            }
                                            .into(),
                                        ),
                                        ..PropsPatch::default()
                                    },
                                }],
                            },
                            cx,
                        )?;
                        let renderer = &mut surface.renderer;
                        let slot = renderer.nodes.slot(id(LIST)).expect("test list");
                        let geometry = renderer.list_geometry(
                            &surface.core.read(cx).tree,
                            slot,
                            window.scale_factor(),
                        );
                        renderer
                            .focus
                            .scroll_holds
                            .insert(id(LIST), super::super::focus::ScrollHold::Index(target));
                        renderer.lists.row_work.reset();
                        renderer.lists.row_phase = 0;
                        renderer.lists.measurement.frame += 1;
                        renderer.apply_list_scroll(&surface.core.read(cx).tree, slot, geometry);
                        // Stop after one measurement phase: later phases must not
                        // be needed to repair this phase's target-extent change.
                        if windowed {
                            renderer.measure_windowed_phase(
                                &surface.core.read(cx).tree,
                                slot,
                                geometry,
                                window,
                            );
                        } else {
                            renderer.layout_measured_list(
                                &surface.core.read(cx).tree,
                                slot,
                                geometry,
                                window,
                            );
                        }
                        assert!(
                            renderer
                                .list_indices
                                .find(id(LIST))
                                .is_some_and(|index| index.measured(id(FIRST + 1_000)))
                        );
                        let expected = renderer.scroll_destination(
                            &surface.core.read(cx).tree,
                            slot,
                            geometry,
                            dekto_core::ScrollTarget::Index(target),
                        );
                        assert_eq!(
                            main_axis(renderer.list_offset(id(LIST)), geometry.axis),
                            expected,
                            "windowed {windowed}"
                        );
                        Ok(())
                    })
                })
            },
        )?;
    }
    Ok(())
}

fn resize_header(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
    row: u32,
    extent: f64,
    horizontal: bool,
) -> TestResult {
    let dimension = Some(Length::Points(NonNegative::new(extent)?));
    apply(
        cx,
        entity,
        vec![Op::Patch {
            id: id(FIRST + u64::from(row)),
            props: PropsPatch {
                style: Patch::Set(
                    Style {
                        width: if horizontal { dimension } else { None },
                        height: if horizontal { None } else { dimension },
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )
}

#[test]
fn measured_pin_off_window_tall_resize_anchor_and_quiet_both_modes_axes() -> TestResult {
    for horizontal in [false, true] {
        for windowed in [false, true] {
            let mut declaration = measured_config(horizontal, windowed);
            declaration.row_metadata = metadata(&[(0, true), (900, true)]);
            let runs = if windowed {
                vec![
                    ListRun { start: 0, count: 1 },
                    ListRun {
                        start: 500,
                        count: 100,
                    },
                ]
            } else {
                vec![ListRun {
                    start: 0,
                    count: 1000,
                }]
            };
            with_list(declaration, 1000, &runs, |cx, entity| {
                scroll(cx, entity, 10_000.0);
                let pin = placement(cx, entity).expect("measured pin");
                assert_eq!(pin.row, LogicalRow(0));
                assert!(pin.ready);
                assert_eq!(pin.origin, 0.0);
                resize_header(cx, entity, 0, 240.0, horizontal)?;
                let taller = placement(cx, entity).expect("tall measured pin");
                assert!(taller.ready);
                assert_eq!(
                    if horizontal {
                        taller.occupied.width
                    } else {
                        taller.occupied.height
                    },
                    100.0
                );
                cx.update(|_, cx| {
                    let surface = entity.read(cx);
                    let renderer = &surface.renderer;
                    let offset = main_axis(
                        renderer.list_offset(id(LIST)),
                        live_axis(surface.tree(cx), id(LIST)),
                    );
                    assert_eq!(
                        offset, 10_220.0,
                        "natural leading row stays at the same screen position"
                    );
                    assert!(
                        renderer
                            .lists
                            .row_work
                            .admitted
                            .get(&id(LIST))
                            .is_some_and(
                                |rows| rows.len() <= MAX_ADMITTED_ROWS && rows.contains(&id(FIRST))
                            )
                    );
                    assert!(
                        renderer.lists.row_work.computations.len() <= ROW_COMPUTATIONS_PER_FRAME
                    );
                });
                for _ in 0..3 {
                    cx.update(|window, _| window.refresh());
                }
                cx.update(|_, cx| {
                    let renderer = &entity.read(cx).renderer;
                    assert!(
                        !renderer.lists.measurement.pending,
                        "pin correction converges"
                    );
                    assert!(renderer.lists.placements.skipped > 0);
                    assert!(renderer.lists.row_work.computations.is_empty());
                });
                for hidden in [true, false] {
                    apply(
                        cx,
                        entity,
                        vec![Op::Patch {
                            id: id(FIRST),
                            props: PropsPatch {
                                hidden: Patch::Set(hidden),
                                ..PropsPatch::default()
                            },
                        }],
                    )?;
                    assert_eq!(placement(cx, entity).is_none(), hidden);
                }
                resize_header(cx, entity, 0, 0.0, horizontal)?;
                assert!(
                    placement(cx, entity).is_none(),
                    "zero header must not fall back"
                );
                Ok(())
            })?;
        }
    }
    Ok(())
}

#[test]
fn measured_pin_first_measurement_corrects_once_and_unmounted_successor_pushes() -> TestResult {
    let mut declaration = measured_config(false, true);
    declaration.row_metadata = metadata(&[(1000, true), (2000, true)]);
    with_list(
        declaration,
        10_000,
        &[
            ListRun {
                start: 1000,
                count: 1,
            },
            ListRun {
                start: 1990,
                count: 10,
            },
        ],
        |cx, entity| {
            resize_header(cx, entity, 1000, 80.0, false)?;
            scroll(cx, entity, 39_990.0);
            let pin = placement(cx, entity).expect("first measured pin");
            assert!(pin.ready);
            assert_eq!(pin.origin, -70.0);
            assert_eq!(pin.occupied.height, 10.0);
            let mut pin_computations = cx.update(|_, cx| {
                entity
                    .read(cx)
                    .renderer
                    .lists
                    .row_work
                    .computations
                    .iter()
                    .filter(|&&row| row == id(FIRST + 1000))
                    .count()
            });
            let mut continuations = 0;
            for _ in 0..3 {
                continuations += usize::from(
                    cx.update(|_, cx| entity.read(cx).renderer.lists.measurement.pending),
                );
                cx.update(|window, _| window.refresh());
                pin_computations += cx.update(|_, cx| {
                    entity
                        .read(cx)
                        .renderer
                        .lists
                        .row_work
                        .computations
                        .iter()
                        .filter(|&&row| row == id(FIRST + 1000))
                        .count()
                });
            }
            assert_eq!(pin_computations, 1);
            assert!(continuations <= 1);
            assert_eq!(placement(cx, entity), Some(pin));
            cx.update(|_, cx| assert!(!entity.read(cx).renderer.lists.measurement.pending));
            Ok(())
        },
    )
}

#[test]
fn measured_hidden_or_zero_successor_never_falls_back_to_previous_header() -> TestResult {
    for windowed in [false, true] {
        let mut declaration = measured_config(false, windowed);
        declaration.row_metadata = metadata(&[(0, true), (10, true)]);
        with_list(
            declaration,
            30,
            &[ListRun {
                start: 0,
                count: 30,
            }],
            |cx, entity| {
                scroll(cx, entity, 250.0);
                assert!(placement(cx, entity).is_some_and(|pin| pin.row == LogicalRow(10)));
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST + 10),
                        props: PropsPatch {
                            hidden: Patch::Set(true),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                assert!(placement(cx, entity).is_none());
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST + 10),
                        props: PropsPatch {
                            hidden: Patch::Set(false),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                resize_header(cx, entity, 10, 0.0, false)?;
                assert!(placement(cx, entity).is_none());
                Ok(())
            },
        )?;
    }
    Ok(())
}

#[test]
fn measured_windowed_remembers_unmounted_header_and_successor_geometry() -> TestResult {
    let mut declaration = measured_config(false, true);
    declaration.row_metadata = metadata(&[(0, true), (1000, true)]);
    with_list(
        declaration,
        2000,
        &[
            ListRun { start: 0, count: 1 },
            ListRun {
                start: 1000,
                count: 1,
            },
        ],
        |cx, entity| {
            resize_header(cx, entity, 0, 80.0, false)?;
            scroll(cx, entity, 20_060.0);
            resize_header(cx, entity, 1000, 60.0, false)?;
            // Replacing the reservoir must preserve both valid extents in LogicalRows.
            apply(
                cx,
                entity,
                vec![
                    Op::Remove {
                        parent: id(LIST),
                        child: id(FIRST),
                    },
                    Op::Destroy { id: id(FIRST) },
                    Op::Remove {
                        parent: id(LIST),
                        child: id(FIRST + 1000),
                    },
                    Op::Destroy {
                        id: id(FIRST + 1000),
                    },
                    Op::ListRows(Box::new(ListRowsRequest::new(
                        id(LIST),
                        1,
                        2000,
                        Box::new([]),
                        Box::new([]),
                    )?)),
                ],
            )?;
            scroll(cx, entity, 20_050.0);
            let pin = placement(cx, entity).expect("remembered placeholder");
            assert_eq!(pin.row, LogicalRow(0));
            assert_eq!(pin.node, None);
            assert!(!pin.ready);
            assert_eq!(pin.origin, -70.0);
            assert_eq!(pin.occupied.height, 10.0);
            scroll(cx, entity, 20_070.0);
            let next = placement(cx, entity).expect("remembered successor");
            assert_eq!(next.row, LogicalRow(1000));
            assert_eq!(next.occupied.height, 60.0);
            cx.update(|_, cx| assert!(!entity.read(cx).renderer.lists.measurement.pending));
            Ok(())
        },
    )
}

#[test]
fn measured_invalid_pin_uses_bounded_existing_extent_rejection() -> TestResult {
    for windowed in [false, true] {
        let mut declaration = measured_config(false, windowed);
        declaration.row_metadata = metadata(&[(0, true)]);
        let runs = if windowed {
            vec![
                ListRun { start: 0, count: 1 },
                ListRun {
                    start: 500,
                    count: 10,
                },
            ]
        } else {
            vec![ListRun {
                start: 0,
                count: 1000,
            }]
        };
        with_list(declaration, 1000, &runs, |cx, entity| {
            scroll(cx, entity, 10_000.0);
            let mut ops = vec![Op::Patch {
                id: id(FIRST),
                props: PropsPatch {
                    style: Patch::Set(Style::default().into()),
                    ..PropsPatch::default()
                },
            }];
            for child in [FIRST + 5000, FIRST + 5001] {
                ops.extend([
                    Op::Create {
                        id: id(child),
                        kind: Kind::View(Props {
                            style: Style {
                                height: Some(Length::Points(NonNegative::new(
                                    dekto_core::MAX_MAGNITUDE,
                                )?)),
                                width: Some(Length::Points(NonNegative::new(10.0)?)),
                                ..Style::default()
                            }
                            .into(),
                            ..Props::default()
                        }),
                    },
                    Op::Append {
                        parent: id(FIRST),
                        child: id(child),
                    },
                ]);
            }
            apply(cx, entity, ops)?;
            cx.update(|_, cx| {
                assert_eq!(
                    entity
                        .read(cx)
                        .renderer
                        .list_indices
                        .find(id(LIST))
                        .expect("test index")
                        .intrinsic_layouts,
                    1
                );
            });
            for _ in 0..3 {
                cx.update(|window, _| window.refresh());
            }
            cx.update(|_, cx| {
                let renderer = &entity.read(cx).renderer;
                assert!(!renderer.lists.measurement.pending);
                assert!(renderer.lists.row_work.computations.is_empty());
            });
            assert!(placement(cx, entity).is_some_and(|pin| pin.occupied.height == 20.0));
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn measured_evicted_pin_remeasures_once_and_settles() -> TestResult {
    let mut declaration = measured_config(false, true);
    declaration.row_metadata = metadata(&[(0, true)]);
    with_list(
        declaration,
        2000,
        &[
            ListRun { start: 0, count: 1 },
            ListRun {
                start: 500,
                count: 10,
            },
        ],
        |cx, entity| {
            resize_header(cx, entity, 0, 80.0, false)?;
            scroll(cx, entity, 10_060.0);
            cx.update(|window, cx| {
                entity.update(cx, |surface, _| {
                    let state = surface
                        .renderer
                        .lists
                        .windowed
                        .get_mut(&id(LIST))
                        .expect("test logical rows");
                    state.rows.enforce_cap(LogicalRow(500), 0);
                    assert!(!core_invariant(state.rows.row_info(LogicalRow(0))).remembered);
                });
                window.refresh();
            });
            let corrected = placement(cx, entity).expect("remeasured pin");
            assert!(corrected.ready);
            assert_eq!(corrected.occupied.height, 80.0);
            for _ in 0..3 {
                cx.update(|window, _| window.refresh());
            }
            assert_eq!(placement(cx, entity), Some(corrected));
            cx.update(|_, cx| {
                let renderer = &entity.read(cx).renderer;
                assert!(!renderer.lists.measurement.pending);
                assert!(renderer.lists.row_work.computations.is_empty());
            });
            Ok(())
        },
    )
}

#[test]
fn measured_pin_shares_real_admission_and_computation_caps() -> TestResult {
    for windowed in [false, true] {
        let mut declaration = measured_config(false, windowed);
        declaration.extent = ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(1.0)?);
        declaration.row_metadata = metadata(&[(0, true)]);
        with_list(
            declaration,
            2000,
            &[ListRun {
                start: 0,
                count: 2000,
            }],
            |cx, entity| {
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(LIST),
                        props: PropsPatch {
                            style: Patch::Set(
                                Style {
                                    width: Some(Length::Points(NonNegative::new(100.0)?)),
                                    height: Some(Length::Points(NonNegative::new(1000.0)?)),
                                    ..Style::default()
                                }
                                .into(),
                            ),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                scroll(cx, entity, 500.0);
                assert!(placement(cx, entity).is_some_and(|pin| pin.ready));
                cx.update(|_, cx| {
                    let renderer = &entity.read(cx).renderer;
                    assert_eq!(
                        renderer
                            .lists
                            .row_work
                            .admitted
                            .get(&id(LIST))
                            .map(HashSet::len),
                        Some(MAX_ADMITTED_ROWS)
                    );
                    assert!(
                        renderer.lists.row_work.computations.len() <= ROW_COMPUTATIONS_PER_FRAME
                    );
                    assert!(
                        renderer
                            .lists
                            .row_work
                            .admitted
                            .get(&id(LIST))
                            .is_some_and(|rows| rows.contains(&id(FIRST)))
                    );
                });
                Ok(())
            },
        )?;
    }
    Ok(())
}

#[test]
fn measured_million_rows_ten_thousand_sections_selection_is_logarithmic() -> TestResult {
    let mut declaration = measured_config(false, true);
    declaration.row_metadata = metadata(
        &(0..10_000)
            .map(|section| (section * 100, true))
            .collect::<Vec<_>>(),
    );
    with_list(
        declaration,
        1_000_000,
        &[
            ListRun {
                start: 500_000,
                count: 1,
            },
            ListRun {
                start: 500_050,
                count: 10,
            },
        ],
        |cx, entity| {
            scroll(cx, entity, 10_001_000.0);
            assert!(
                placement(cx, entity)
                    .is_some_and(|pin| pin.row == LogicalRow(500_000) && pin.ready)
            );
            for _ in 0..8 {
                cx.update(|window, cx| {
                    entity.update(cx, |surface, cx| {
                        let slot = surface.renderer.nodes.slot(id(LIST)).expect("test list");
                        let geometry = surface.renderer.list_geometry(
                            surface.tree(cx),
                            slot,
                            window.scale_factor(),
                        );
                        let offset =
                            main_axis(surface.renderer.list_offset(id(LIST)), geometry.axis);
                        let comparisons = super::super::list_sticky::comparison_count();
                        let chunks = super::super::list_logical::work_counters().chunk_steps;
                        surface.renderer.update_sticky(
                            surface.tree(cx),
                            id(LIST),
                            geometry,
                            offset,
                            window.scale_factor(),
                        );
                        assert!(super::super::list_sticky::comparison_count() - comparisons <= 64);
                        assert!(
                            super::super::list_logical::work_counters().chunk_steps - chunks <= 512
                        );
                    });
                });
            }
            Ok(())
        },
    )
}

#[test]
fn measured_pin_priority_deduplicates_before_cap() {
    let focus = id(FIRST);
    let pin = id(FIRST + 1000);
    let rows = (0..MAX_ADMITTED_ROWS)
        .map(|row| (id(FIRST + row as u64), if row == 0 { 0 } else { 2 }))
        .collect();
    let candidates = prioritize_pin(rows, Some((pin, 0_u8)), Some(focus), true);
    assert_eq!(candidates.len(), MAX_ADMITTED_ROWS);
    assert_eq!(candidates.first(), Some(&(focus, 0)));
    assert_eq!(candidates.get(1), Some(&(pin, 1)));
    assert_eq!(candidates.iter().filter(|&&(row, _)| row == pin).count(), 1);
}

#[test]
fn fixed_sticky_off_window_and_next_unmounted_push_up_both_axes() -> TestResult {
    for horizontal in [false, true] {
        for windowed in [false, true] {
            let runs = if windowed {
                vec![
                    ListRun { start: 0, count: 1 },
                    ListRun {
                        start: 9_995,
                        count: 5,
                    },
                ]
            } else {
                vec![ListRun {
                    start: 0,
                    count: 10_010,
                }]
            };
            with_list(config(horizontal, windowed), 10_010, &runs, |cx, entity| {
                scroll(cx, entity, 199_900.0);
                let pinned = placement(cx, entity).unwrap();
                assert_eq!(pinned.row, LogicalRow(0));
                assert_eq!(pinned.origin, 0.0);
                assert!(pinned.ready);
                cx.update(|_, cx| {
                    let renderer = &entity.read(cx).renderer;
                    assert!(renderer.nodes.slot(id(FIRST)).is_some());
                    assert_eq!(
                        renderer.painted_bounds(id(FIRST)),
                        Some(gpui::Bounds {
                            origin: gpui::point(gpui::px(0.0), gpui::px(0.0)),
                            size: if horizontal {
                                gpui::size(gpui::px(20.0), gpui::px(100.0))
                            } else {
                                gpui::size(gpui::px(100.0), gpui::px(20.0))
                            },
                        })
                    );
                    // Five ordinary rows, one occluder and exactly one header hit.
                    assert_eq!(renderer.hit_regions(), 7);
                    assert_eq!(
                        renderer
                            .hits
                            .hover_target_scan(gpui::point(gpui::px(10.0), gpui::px(10.0))),
                        Some(id(FIRST))
                    );
                    assert_eq!(renderer.lists.row_work.remaining, 32);
                    assert!(
                        renderer
                            .lists
                            .row_work
                            .admitted
                            .get(&id(LIST))
                            .unwrap()
                            .len()
                            <= 512
                    );
                });
                scroll(cx, entity, 199_990.0);
                let pushed = placement(cx, entity).unwrap();
                assert_eq!(pushed.origin, -10.0);
                assert_eq!(
                    if horizontal {
                        pushed.occupied.width
                    } else {
                        pushed.occupied.height
                    },
                    10.0
                );
                if windowed {
                    scroll(cx, entity, 200_020.0);
                    let placeholder = placement(cx, entity).unwrap();
                    assert_eq!(placeholder.row, LogicalRow(10_000));
                    assert_eq!(placeholder.node, None);
                    assert!(!placeholder.ready);
                } else {
                    scroll(cx, entity, 200_020.0);
                    assert_eq!(placement(cx, entity).unwrap().origin, 0.0);
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

fn builds(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> usize {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .list_indices
            .find(id(LIST))
            .and_then(|index| index.sticky.as_ref())
            .map_or(0, |state| state.builds)
    })
}

fn repeat_fixed_layout(cx: &mut VisualTestContext, entity: &Entity<Surface>) {
    cx.update(|window, cx| {
        entity.update(cx, |surface, cx| {
            let slot = surface.renderer.nodes.slot(id(LIST)).expect("test list");
            let geometry =
                surface
                    .renderer
                    .list_geometry(surface.tree(cx), slot, window.scale_factor());
            surface.renderer.layout_fixed_list(
                surface.tree(cx),
                slot,
                geometry,
                window.scale_factor(),
                window,
            );
        });
    });
}

#[test]
fn metadata_replacement_hidden_boundary_toggle_and_quiet_memo() -> TestResult {
    let mut declaration = config(false, false);
    declaration.row_metadata = metadata(&[(2, true), (10, false), (15, true)]);
    with_list(
        declaration.clone(),
        50,
        &[ListRun {
            start: 0,
            count: 50,
        }],
        |cx, entity| {
            assert!(placement(cx, entity).is_none());
            scroll(cx, entity, 100.0);
            assert_eq!(
                placement(cx, entity).map(|placement| placement.row),
                Some(LogicalRow(2))
            );
            for _ in 0..2 {
                scroll(cx, entity, 100.0);
            }
            repeat_fixed_layout(cx, entity);
            assert_eq!(builds(cx, entity), 1);
            cx.update(|_, cx| assert!(entity.read(cx).renderer.lists.placements.skipped > 0));
            for hidden in [true, false] {
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST + 2),
                        props: PropsPatch {
                            hidden: Patch::Set(hidden),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                assert_eq!(placement(cx, entity).is_none(), hidden);
            }
            scroll(cx, entity, 220.0);
            assert!(placement(cx, entity).is_none());
            declaration.row_metadata = metadata(&[(2, true), (10, true), (15, true)]);
            apply(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(LIST),
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(declaration.clone()))),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            assert_eq!(
                placement(cx, entity).map(|placement| placement.row),
                Some(LogicalRow(10))
            );
            assert_eq!(builds(cx, entity), 2);
            // A child-order rebuild must move the sparse index, not rebuild it.
            apply(
                cx,
                entity,
                vec![
                    Op::Create {
                        id: id(FIRST + 50),
                        kind: Kind::View(Props::default()),
                    },
                    Op::Append {
                        parent: id(LIST),
                        child: id(FIRST + 50),
                    },
                ],
            )?;
            assert_eq!(builds(cx, entity), 2);
            Ok(())
        },
    )
}

#[test]
fn fixed_sticky_large_prefix_and_giant_header_clipping() -> TestResult {
    let mut declaration = config(false, true);
    declaration.row_metadata = metadata(&[(1_000_000, true), (1_000_010, true)]);
    with_list(
        declaration,
        1_000_100,
        &[ListRun {
            start: 1_000_000,
            count: 1,
        }],
        |cx, entity| {
            scroll(cx, entity, 20_000_199.75);
            assert_eq!(placement(cx, entity).unwrap().origin, -19.75);
            assert_eq!(placement(cx, entity).unwrap().occupied.height, 0.25);
            Ok(())
        },
    )?;
    let mut declaration = config(true, false);
    declaration.extent = ListExtent::Fixed(ItemExtent::new(200.0)?);
    declaration.row_metadata = metadata(&[(0, true)]);
    with_list(
        declaration,
        20,
        &[ListRun {
            start: 0,
            count: 20,
        }],
        |cx, entity| {
            scroll(cx, entity, 1_000.0);
            let pinned = placement(cx, entity).unwrap();
            assert_eq!(pinned.origin, 0.0);
            assert_eq!(pinned.occupied.width, 100.0);
            assert!(pinned.ready);
            let points =
                |value: f64| dekto_core::MarginEdge::from(dekto_core::Finite::new(value).unwrap());
            let auto = dekto_core::MarginEdge::Auto;
            // Cross margins clip a pinned row; auto ones count as zero, so it spans.
            for (margin, y, height) in [
                (
                    [points(10.0), points(0.0), points(20.0), points(0.0)],
                    10.0,
                    70.0,
                ),
                ([auto, points(0.0), auto, points(0.0)], 0.0, 100.0),
            ] {
                apply(
                    cx,
                    entity,
                    vec![Op::Patch {
                        id: id(FIRST),
                        props: PropsPatch {
                            style: Patch::Set(
                                Style {
                                    margin: Some(dekto_core::Edges::from(margin)),
                                    ..Style::default()
                                }
                                .into(),
                            ),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
                let clipped = placement(cx, entity).expect("pinned header");
                assert_eq!((clipped.occupied.y, clipped.occupied.height), (y, height));
            }
            Ok(())
        },
    )
}

#[test]
fn switching_to_measured_clears_fixed_placement_without_rebuilding_metadata() -> TestResult {
    let mut declaration = config(false, false);
    declaration.row_metadata = metadata(&[(0, true)]);
    with_list(
        declaration.clone(),
        20,
        &[ListRun {
            start: 0,
            count: 20,
        }],
        |cx, entity| {
            scroll(cx, entity, 100.0);
            assert!(placement(cx, entity).is_some());
            declaration.extent = ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(20.0)?);
            apply(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(LIST),
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(declaration.clone()))),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            assert!(placement(cx, entity).is_none());
            assert_eq!(builds(cx, entity), 1);
            Ok(())
        },
    )
}

#[test]
fn sticky_metadata_leaves_existing_painted_quads_unchanged() -> TestResult {
    let mut declaration = config(false, false);
    declaration.row_metadata = metadata(&[(0, true)]);
    with_list(
        declaration.clone(),
        100,
        &[ListRun {
            start: 0,
            count: 100,
        }],
        |cx, entity| {
            apply(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(FIRST + 50),
                    props: PropsPatch {
                        style: Patch::Set(
                            Style {
                                background: Some(dekto_core::Color::from([255, 0, 0, 255]).into()),
                                ..Style::default()
                            }
                            .into(),
                        ),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            scroll(cx, entity, 1_000.0);
            let quads = |cx: &mut VisualTestContext| {
                cx.update(|window, _| window.painted_quads())
                    .iter()
                    .map(|quad| {
                        format!(
                            "{:?}",
                            (
                                quad.bounds,
                                quad.content_mask.bounds,
                                quad.background,
                                quad.border_color,
                                quad.corner_radii,
                                quad.border_widths,
                                quad.border_style
                            )
                        )
                    })
                    .collect::<Vec<_>>()
            };
            let before = quads(cx);
            let before_bounds =
                cx.update(|_, cx| entity.read(cx).renderer.painted_bounds(id(FIRST + 50)));
            assert!(before_bounds.is_some());
            declaration.row_metadata = ListMetadata::default();
            apply(
                cx,
                entity,
                vec![Op::Patch {
                    id: id(LIST),
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(declaration.clone()))),
                        ..PropsPatch::default()
                    },
                }],
            )?;
            assert_eq!(before, quads(cx));
            assert_eq!(
                before_bounds,
                cx.update(|_, cx| entity.read(cx).renderer.painted_bounds(id(FIRST + 50)))
            );
            assert!(placement(cx, entity).is_none());
            Ok(())
        },
    )
}

#[test]
fn sticky_pin_shares_admission_with_dense_viewport() -> TestResult {
    let mut declaration = config(false, false);
    declaration.extent = ListExtent::Fixed(ItemExtent::new(0.125)?);
    declaration.row_metadata = metadata(&[(0, true)]);
    with_list(
        declaration,
        3_000,
        &[ListRun {
            start: 0,
            count: 3_000,
        }],
        |cx, entity| {
            scroll(cx, entity, 200.0);
            assert!(placement(cx, entity).unwrap().ready);
            cx.update(|_, cx| {
                let renderer = &entity.read(cx).renderer;
                let slot = renderer.nodes.slot(id(LIST)).unwrap();
                assert_eq!(renderer.nodes.get(slot).children.len(), 512);
                assert_eq!(
                    renderer
                        .lists
                        .row_work
                        .admitted
                        .get(&id(LIST))
                        .unwrap()
                        .len(),
                    512
                );
                assert_eq!(renderer.lists.row_work.remaining, 32);
            });
            Ok(())
        },
    )
}
