use super::geometry::ListGeometry;
use super::measured::MeasuredMode;
use super::windowed_measured::surface_remembered_bytes;
use super::*;
use crate::application::Surface;
use crate::retained::Renderer;
use crate::tests::{OpenActive, id};
use dekto_core::{
    Batch, EstimatedItemExtent, Kind, Length, ListConfig, ListExtent, ListMetadata,
    ListRowsRequest, ListRun, ListSplice, NonNegative, Op, Props, Style,
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{error::Error, rc::Rc};

type TestResult = Result<(), Box<dyn Error>>;

/// Rows per list; every row is mounted.
const ROWS: u32 = 40;
/// Phases of a pass with an estimated list and no sticky metadata.
const PHASES: usize = 4;

/// List `list` holds rows `list + 1 ..= list + ROWS`.
const FIRST_LIST: u64 = 70_000;
const SECOND_LIST: u64 = 80_000;
const NESTED_LIST: u64 = 75_000;

fn row(list: u64, index: u32) -> NodeId {
    id(list + 1 + u64::from(index))
}

fn points(value: f64) -> Length {
    Length::Points(NonNegative::new(value).expect("test length"))
}

fn sized(width: f64, height: f64) -> Style {
    Style {
        width: Some(points(width)),
        height: Some(points(height)),
        ..Style::default()
    }
}

/// Ops that create measured list `list` under `parent`, with `ROWS` mounted rows of
/// 20 points; row 0 is 100 points tall and holds `nested` when given.
fn measured_list(list: u64, parent: NodeId, windowed: bool, nested: Option<u64>) -> Vec<Op> {
    let config = ListConfig {
        outline: false,
        reorder: false,
        selection: None,
        axis: ListAxis::Vertical,
        extent: ListExtent::Estimated(EstimatedItemExtent::new(20.0).expect("test estimate")),
        overscan: None,
        row_metadata: ListMetadata::default(),
        windowed,
        stick_to_end: false,
    };
    let mut ops = vec![
        Op::Create {
            id: id(list),
            kind: Kind::View(Props {
                style: sized(100.0, 100.0).into(),
                list: Some(Box::new(config)),
                ..Props::default()
            }),
        },
        Op::Append {
            parent,
            child: id(list),
        },
    ];
    for index in 0..ROWS {
        let height = if index == 0 && nested.is_some() {
            100.0
        } else {
            20.0
        };
        ops.extend([
            Op::Create {
                id: row(list, index),
                kind: Kind::View(Props {
                    style: Style {
                        height: Some(points(height)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Append {
                parent: id(list),
                child: row(list, index),
            },
        ]);
    }
    if let Some(inner) = nested {
        ops.extend(measured_list(inner, row(list, 0), false, None));
    }
    if windowed {
        let runs = [ListRun {
            start: 0,
            count: ROWS,
        }];
        ops.push(Op::ListRows(Box::new(
            ListRowsRequest::new(
                id(list),
                1,
                ROWS,
                Box::new(runs),
                Box::new([ListSplice {
                    at: 0,
                    remove: 0,
                    insert: ROWS,
                }]),
            )
            .unwrap(),
        )));
    }
    ops
}

/// Mounts `ops` under a 400-point root and draws until measurement settles.
fn with_surface(
    ops: Vec<Op>,
    test: impl FnOnce(&mut VisualTestContext, &Entity<Surface>) -> TestResult,
) -> TestResult {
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
    let mut all = vec![
        Op::Create {
            id: container(),
            kind: Kind::View(Props {
                style: sized(400.0, 400.0).into(),
                ..Props::default()
            }),
        },
        Op::Append {
            parent: id(0),
            child: container(),
        },
    ];
    all.extend(ops);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                Batch {
                    version: dekto_core::PROTOCOL_VERSION,
                    ops: all,
                },
                cx,
            )
        })
    })?;
    for _ in 0..8 {
        cx.update(|window, _| window.refresh());
    }
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        assert!(!renderer.lists.measurement.pending, "the fixture settles");
        assert!(renderer.lists.row_work.computations.is_empty());
    });
    test(cx, &entity)
}

fn container() -> NodeId {
    id(65_536)
}

fn skipped(cx: &mut VisualTestContext, entity: &Entity<Surface>) -> usize {
    cx.update(|_, cx| entity.read(cx).renderer.lists.placements.skipped)
}

fn placed(cx: &mut VisualTestContext, entity: &Entity<Surface>, list: u64) -> bool {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .lists
            .placements
            .placed
            .contains_key(&id(list))
    })
}

/// Runs `work` on the renderer as if inside a pass, after the last pass's entries.
fn in_pass(
    cx: &mut VisualTestContext,
    entity: &Entity<Surface>,
    work: impl FnOnce(&mut Renderer, &Tree),
) {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.lists.placements.in_pass = true;
            work(&mut surface.renderer, &surface.core.read(cx).tree);
            surface.renderer.lists.placements.in_pass = false;
        });
    });
}

fn realize_existing(renderer: &mut Renderer, tree: &Tree, list: u64) {
    let parent = renderer.nodes.slot(id(list)).expect("realized test list");
    renderer.realize_row(tree, row(list, 1), parent);
}

#[test]
fn sibling_measured_lists_skip_every_later_phase() -> TestResult {
    for (first_windowed, second_windowed) in [(false, false), (true, true), (false, true)] {
        let mut ops = measured_list(FIRST_LIST, container(), first_windowed, None);
        ops.extend(measured_list(
            SECOND_LIST,
            container(),
            second_windowed,
            None,
        ));
        with_surface(ops, |cx, entity| {
            let before = skipped(cx, entity);
            cx.update(|window, _| window.refresh());
            // A surface-wide epoch made each list's placement invalidate the
            // other's entry, so a quiet frame skipped nothing.
            assert_eq!(
                skipped(cx, entity) - before,
                2 * (PHASES - 1),
                "windowed: {first_windowed}, {second_windowed}"
            );
            assert!(placed(cx, entity, FIRST_LIST) && placed(cx, entity, SECOND_LIST));
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn row_work_invalidates_its_list_and_enclosing_lists_only() -> TestResult {
    let mut ops = measured_list(FIRST_LIST, container(), false, Some(NESTED_LIST));
    ops.extend(measured_list(SECOND_LIST, container(), true, None));
    with_surface(ops, |cx, entity| {
        for list in [FIRST_LIST, NESTED_LIST, SECOND_LIST] {
            assert!(placed(cx, entity, list), "list {list} was placed");
        }
        in_pass(cx, entity, |renderer, tree| {
            realize_existing(renderer, tree, NESTED_LIST);
        });
        assert!(!placed(cx, entity, NESTED_LIST));
        assert!(
            !placed(cx, entity, FIRST_LIST),
            "nested row work invalidates the enclosing list"
        );
        assert!(placed(cx, entity, SECOND_LIST));

        cx.update(|window, _| window.refresh());
        in_pass(cx, entity, |renderer, tree| {
            realize_existing(renderer, tree, FIRST_LIST);
        });
        assert!(!placed(cx, entity, FIRST_LIST));
        assert!(placed(cx, entity, NESTED_LIST) && placed(cx, entity, SECOND_LIST));

        cx.update(|window, _| window.refresh());
        in_pass(cx, entity, |renderer, tree| {
            let slot = renderer
                .nodes
                .slot(row(SECOND_LIST, 1))
                .expect("realized test row");
            let list = renderer
                .nodes
                .slot(id(SECOND_LIST))
                .expect("realized test list");
            renderer
                .nodes
                .get_mut(list)
                .children
                .retain(|&child| child != slot);
            renderer.release_row(tree, slot);
        });
        assert!(!placed(cx, entity, SECOND_LIST));
        assert!(placed(cx, entity, FIRST_LIST) && placed(cx, entity, NESTED_LIST));

        cx.update(|window, _| window.refresh());
        in_pass(cx, entity, |renderer, tree| {
            let slot = renderer
                .nodes
                .slot(row(FIRST_LIST, 0))
                .expect("realized test row");
            let list = renderer
                .nodes
                .slot(id(FIRST_LIST))
                .expect("realized test list");
            renderer
                .nodes
                .get_mut(list)
                .children
                .retain(|&child| child != slot);
            renderer.release_row(tree, slot);
        });
        assert!(!placed(cx, entity, FIRST_LIST));
        assert!(
            !placed(cx, entity, NESTED_LIST),
            "releasing a row retires the list nested in it"
        );
        assert!(placed(cx, entity, SECOND_LIST));
        Ok(())
    })
}

#[test]
fn row_work_outside_a_pass_drops_every_entry() -> TestResult {
    let mut ops = measured_list(FIRST_LIST, container(), false, None);
    ops.extend(measured_list(SECOND_LIST, container(), false, None));
    with_surface(ops, |cx, entity| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                assert!(!surface.renderer.lists.placements.in_pass);
                realize_existing(
                    &mut surface.renderer,
                    &surface.core.read(cx).tree,
                    FIRST_LIST,
                );
            });
        });
        assert!(!placed(cx, entity, FIRST_LIST) && !placed(cx, entity, SECOND_LIST));
        Ok(())
    })
}

#[test]
fn surface_cap_eviction_invalidates_the_evicted_list_only() -> TestResult {
    let mut ops = measured_list(FIRST_LIST, container(), true, None);
    ops.extend(measured_list(SECOND_LIST, container(), true, None));
    with_surface(ops, |cx, entity| {
        in_pass(cx, entity, |renderer, _| {
            let held: usize = renderer
                .lists
                .windowed
                .values()
                .map(|state| state.rows.remembered_bytes())
                .sum();
            assert!(held > 0);
            // One byte over the cap: eviction trims the lowest list id only.
            renderer.enforce_surface_cap(surface_remembered_bytes() - held + 1);
        });
        assert!(!placed(cx, entity, FIRST_LIST), "evicted list is replaced");
        assert!(placed(cx, entity, SECOND_LIST));
        cx.update(|window, _| window.refresh());
        cx.update(|_, cx| assert!(!entity.read(cx).renderer.lists.measurement.pending));
        Ok(())
    })
}

fn fixed_sticky_list(windowed: bool) -> Vec<Op> {
    let mut ops = measured_list(FIRST_LIST, container(), windowed, None);
    for operation in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = operation
            && *node == id(FIRST_LIST)
        {
            let config = props.list.as_mut().expect("test list");
            config.extent =
                ListExtent::Fixed(dekto_core::ItemExtent::new(20.0).expect("test extent"));
            config.row_metadata = ListMetadata::new(&[dekto_core::ListRowMetadata::new(
                0,
                dekto_core::ListRowKind::Header,
                true,
            )
            .expect("test header")])
            .expect("test metadata");
        }
    }
    ops
}

#[test]
fn small_fixed_sticky_windows_use_ordered_admission() -> TestResult {
    for windowed in [false, true] {
        with_surface(fixed_sticky_list(windowed), |cx, entity| {
            cx.update(|window, _| window.refresh());
            cx.update(|_, cx| {
                assert!(entity.read(cx).renderer.lists.placements.fast_admissions > 0);
                assert!(entity.read(cx).renderer.lists.placements.reused_admissions > 0);
            });
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn settled_sticky_measurement_phases_are_skipped() -> TestResult {
    let mut ops = fixed_sticky_list(true);
    for operation in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = operation
            && *node == id(FIRST_LIST)
        {
            props.list.as_mut().expect("test list").extent =
                ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(20.0)?);
        }
    }
    with_surface(ops, |cx, entity| {
        cx.update(|window, _| window.refresh());
        cx.update(|_, cx| {
            assert!(
                entity
                    .read(cx)
                    .renderer
                    .lists
                    .placements
                    .measurement_skipped
                    > 0
            );
        });
        Ok(())
    })
}

#[test]
fn sticky_selection_reuses_placement_memo_and_invalidates_offset_and_row_work() -> TestResult {
    for windowed in [false, true] {
        with_surface(fixed_sticky_list(windowed), |cx, entity| {
            cx.update(|window, cx| {
                entity.update(cx, |surface, cx| {
                    let renderer = &mut surface.renderer;
                    let slot = renderer.nodes.slot(id(FIRST_LIST)).expect("test list");
                    let geometry = renderer.list_geometry(
                        &surface.core.read(cx).tree,
                        slot,
                        window.scale_factor(),
                    );
                    let offset = main_axis(renderer.list_offset(id(FIRST_LIST)), geometry.axis);
                    let before = renderer.lists.placements.sticky_skipped;
                    renderer.update_sticky(
                        &surface.core.read(cx).tree,
                        id(FIRST_LIST),
                        geometry,
                        offset,
                        window.scale_factor(),
                    );
                    assert_eq!(renderer.lists.placements.sticky_skipped, before + 1);
                    renderer.update_sticky(
                        &surface.core.read(cx).tree,
                        id(FIRST_LIST),
                        geometry,
                        offset + 1.0,
                        window.scale_factor(),
                    );
                    assert_eq!(renderer.lists.placements.sticky_skipped, before + 1);
                    renderer.lists.placements.in_pass = true;
                    renderer.invalidate_placements(|_| slot);
                    renderer.update_sticky(
                        &surface.core.read(cx).tree,
                        id(FIRST_LIST),
                        geometry,
                        offset,
                        window.scale_factor(),
                    );
                    assert_eq!(renderer.lists.placements.sticky_skipped, before + 1);
                });
            });
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn fixed_skip_preserves_state_and_cross_size_invalidates_it() -> TestResult {
    for windowed in [false, true] {
        with_surface(fixed_sticky_list(windowed), |cx, entity| {
            cx.update(|window, cx| {
                entity.update(cx, |surface, cx| {
                    let renderer = &mut surface.renderer;
                    let slot = renderer.nodes.slot(id(FIRST_LIST)).expect("test list");
                    let geometry = renderer.list_geometry(
                        &surface.core.read(cx).tree,
                        slot,
                        window.scale_factor(),
                    );
                    let counters = renderer.counters;
                    let skipped = renderer.lists.placements.skipped;
                    renderer.layout_fixed_list(
                        &surface.core.read(cx).tree,
                        slot,
                        geometry,
                        window.scale_factor(),
                        window,
                    );
                    assert_eq!(renderer.lists.placements.skipped, skipped + 1);
                    assert_eq!(
                        renderer.counters, counters,
                        "verification restores work counters"
                    );
                    let row = *renderer
                        .nodes
                        .get(slot)
                        .children
                        .first()
                        .expect("test list has rows");
                    let before = renderer
                        .layout
                        .forced_row_bounds(renderer.nodes.get(row).layout);
                    let mut resized = geometry;
                    resized.placement.width += 10.0;
                    renderer.layout_fixed_list(
                        &surface.core.read(cx).tree,
                        slot,
                        resized,
                        window.scale_factor(),
                        window,
                    );
                    assert_eq!(
                        renderer.lists.placements.skipped,
                        skipped + 1,
                        "cross size is part of the key"
                    );
                    assert_ne!(
                        before,
                        renderer
                            .layout
                            .forced_row_bounds(renderer.nodes.get(row).layout)
                    );
                });
            });
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
#[should_panic(expected = "a skipped placement must be a no-op")]
fn fixed_skip_is_verified_in_tests() {
    let result = with_surface(fixed_sticky_list(false), |cx, entity| {
        cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                let renderer = &mut surface.renderer;
                let slot = renderer.nodes.slot(id(FIRST_LIST)).expect("test list");
                let geometry = renderer.list_geometry(
                    &surface.core.read(cx).tree,
                    slot,
                    window.scale_factor(),
                );
                // A stale entry must not silently leave the list without its rows.
                renderer.nodes.get_mut(slot).children.clear();
                renderer.layout_fixed_list(
                    &surface.core.read(cx).tree,
                    slot,
                    geometry,
                    window.scale_factor(),
                    window,
                );
            });
        });
        Ok(())
    });
    assert!(result.is_ok());
}

#[test]
#[should_panic(expected = "a skipped placement must be a no-op")]
fn windowed_skip_is_verified_in_tests() {
    let ops = measured_list(FIRST_LIST, container(), true, None);
    let result = with_surface(ops, |cx, entity| {
        cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                let renderer = &mut surface.renderer;
                let slot = renderer
                    .nodes
                    .slot(id(FIRST_LIST))
                    .expect("realized test list");
                let geometry = renderer.list_geometry(
                    &surface.core.read(cx).tree,
                    slot,
                    window.scale_factor(),
                );
                let length = renderer
                    .lists
                    .windowed
                    .get(&id(FIRST_LIST))
                    .expect("windowed test list")
                    .rows
                    .total(
                        geometry.gap,
                        f64::from(geometry.start),
                        f64::from(geometry.end),
                    );
                // State the memo inputs do not cover: a skip that trusted the entry
                // would leave the window empty, and the verification must catch it.
                renderer.nodes.get_mut(slot).children.clear();
                renderer.lists.placements.in_pass = true;
                renderer.place_measured_window(
                    &surface.core.read(cx).tree,
                    slot,
                    ListGeometry { length, ..geometry },
                    window,
                    MeasuredMode::Windowed,
                );
            });
        });
        Ok(())
    });
    assert!(result.is_ok());
}
