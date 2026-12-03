//! Native list realization and geometry, independently of React mounting.
use super::{fixtures::*, *};
use dekto_core::{Color, ItemExtent, ListAxis, ListConfig, Overscan, Patch, PropsPatch};

pub(super) const LIST: u64 = 65_536;
pub(super) const FIRST: u64 = 65_537;

pub(super) fn config(
    axis: ListAxis,
    extent: f64,
    overscan: Option<f64>,
) -> Result<Box<ListConfig>, Box<dyn Error>> {
    Ok(Box::new(ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis,
        extent: dekto_core::ListExtent::Fixed(ItemExtent::new(extent)?),
        overscan: overscan.map(Overscan::new).transpose()?,
    }))
}

fn rows(count: u64, axis: ListAxis, overscan: Option<f64>) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(config(axis, 20.0, overscan)?),
                style: Style {
                    width: Some(points(200.0)),
                    height: Some(points(100.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    for index in 0..count {
        ops.extend([
            view(
                FIRST + index,
                Props {
                    press: true,
                    focusable: true,
                    ..Props::default()
                },
            ),
            append(LIST, FIRST + index),
        ]);
    }
    Ok(ops)
}

pub(super) fn wheel(cx: &mut gpui::VisualTestContext, distance: f32, horizontal: bool) {
    let delta = if horizontal {
        point(px(-distance), px(0.0))
    } else {
        point(px(0.0), px(-distance))
    };
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(delta),
        ..Default::default()
    });
}

#[::core::prelude::v1::test]
fn only_the_window_has_derived_state_and_scrolling_realizes_rows() -> TestResult {
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(cx, &entity, rows(500, axis, Some(0.0))?)?;
        let horizontal = axis == ListAxis::Horizontal;
        let visible = if horizontal { 10 } else { 5 };
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
            visible + 2
        );
        assert!(painted(cx, &entity, id(FIRST)).is_some());
        assert!(painted(cx, &entity, id(FIRST + 100)).is_none());
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.hit_regions()),
            visible
        );
        wheel(cx, 2_000.0, horizontal);
        assert!(
            !cx.update(|_, cx| entity.read(cx).renderer.layout_dirty()),
            "window changes must not dirty the outer Taffy tree"
        );
        assert!(painted(cx, &entity, id(FIRST)).is_none());
        let bounds = painted(cx, &entity, id(FIRST + 100)).ok_or("entering row missing")?;
        assert_eq!(
            if horizontal {
                bounds.left()
            } else {
                bounds.top()
            },
            px(0.0)
        );
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
            visible + 2
        );
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    style: Patch::Set(
                        (sized(
                            if horizontal { 400.0 } else { 200.0 },
                            if horizontal { 100.0 } else { 200.0 },
                        ))
                        .into(),
                    ),
                    ..PropsPatch::default()
                },
            }],
        )?;
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
            visible * 2 + 2
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn off_window_hidden_toggle_updates_positions_without_reading_siblings() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(500, ListAxis::Vertical, Some(0.0))?)?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST + 10),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.child_reads, before.child_reads);
    wheel(cx, 200.0, false);
    assert!(painted(cx, &entity, id(FIRST + 10)).is_none());
    assert_eq!(
        painted(cx, &entity, id(FIRST + 11))
            .ok_or("row missing")?
            .top(),
        px(0.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn text_edits_are_lazy_and_scrolling_work_does_not_depend_on_row_count() -> TestResult {
    let mut visits = Vec::new();
    for count in [5_000, 20_000] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = rows(count, ListAxis::Vertical, Some(0.0))?;
        for index in 0..count {
            ops.extend([
                text(200_000 + index * 2, Props::default()),
                raw(200_001 + index * 2, "original"),
                append(200_000 + index * 2, 200_001 + index * 2),
                append(FIRST + index, 200_000 + index * 2),
            ]);
        }
        for chunk in ops.chunks(dekto_core::MAX_OPS) {
            commit(cx, &entity, chunk.to_vec())?;
        }
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.counters().paragraphs),
            5,
            "each entering paragraph is read exactly once"
        );
        assert!(cx.update(|_, cx| entity.read(cx).renderer.has_paragraph(id(200_000))));
        assert!(!cx.update(|_, cx| entity.read(cx).renderer.has_paragraph(id(200_200))));
        let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
        commit(
            cx,
            &entity,
            vec![Op::Text {
                id: id(200_201),
                text: "changed off window".into(),
            }],
        )?;
        let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
        assert_eq!(after.shapes, before.shapes);
        assert_eq!(after.paragraphs, before.paragraphs);
        let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
        wheel(cx, 2_000.0, false);
        let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
        assert!(after.shapes > before.shapes);
        assert!(cx.update(|_, cx| entity.read(cx).renderer.has_paragraph(id(200_200))));
        assert!(!cx.update(|_, cx| entity.read(cx).renderer.has_paragraph(id(200_000))));
        assert!(painted(cx, &entity, id(200_200)).is_some());
        visits.push(after.list_rows - before.list_rows);
    }
    assert_eq!(visits.first(), visits.last());
    Ok(())
}

#[::core::prelude::v1::test]
fn tab_reveals_off_window_rows_and_focus_survives_scrolling() -> TestResult {
    use crate::headless::Headless;
    use dekto_core::{Color, Overlay};
    let mut native = Headless::new()?;
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            kind: Kind::View(props),
            id: node,
        } = op
            && *node != id(LIST)
        {
            props.focus_style = Overlay::new(Style {
                background: Some(Color::from([255, 0, 0, 255])),
                ..Style::default()
            });
        }
    }
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    for _ in 0..12 {
        native.native_key_frame("tab");
    }
    let target = id(FIRST + 11);
    assert_eq!(
        native.painted_background(target),
        Some(Color::from([255, 0, 0, 255]))
    );
    assert!(native.scroll_offset(id(LIST)).ok_or("no scroll")?.y > 0.0);
    native.scroll_at((50.0, 50.0), 0.0, -1_000.0);
    assert!(native.painted_bounds(target).is_none());
    native.scroll_at((50.0, 50.0), 0.0, 1_000.0);
    // Return to the focused row without changing focus.

    assert_eq!(
        native.painted_background(target),
        Some(Color::from([255, 0, 0, 255]))
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn structural_commit_rebuilds_once_and_moves_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![
            view(90_000, Props::default()),
            Op::Insert {
                parent: id(LIST),
                child: id(90_000),
                before: id(FIRST + 2),
            },
            Op::Remove {
                parent: id(LIST),
                child: id(FIRST + 1),
            },
            Op::Remove {
                parent: id(LIST),
                child: id(FIRST),
            },
            append(LIST, FIRST),
        ],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds - before.list_rebuilds, 1);
    assert_eq!(
        painted(cx, &entity, id(90_000))
            .ok_or("insert missing")?
            .top(),
        px(0.0)
    );
    assert!(painted(cx, &entity, id(FIRST)).is_none());
    Ok(())
}

fn conflicting_dimensions(style: &mut Style) -> TestResult {
    style.width = Some(points(1.0));
    style.height = Some(points(999.0));
    style.min_width = Some(points(300.0));
    style.min_height = Some(points(300.0));
    style.max_width = Some(points(1.0));
    style.max_height = Some(points(1.0));
    style.basis = Some(points(100.0));
    style.grow = Some(NonNegative::new(5.0)?);
    style.shrink = Some(NonNegative::new(5.0)?);
    style.margin = Some(super::support::margins([dekto_core::Finite::new(2.0)?; 4]));
    Ok(())
}

#[::core::prelude::v1::test]
fn full_window_matches_plain_scroll_geometry() -> TestResult {
    use dekto_core::{Direction, Edges, Finite, Scroll};
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        for hidden in [false, true] {
            let mut app = TestAppContext::single();
            let (entity, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            let mut ops = rows(8, axis, Some(10_000.0))?;
            for op in &mut ops {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                {
                    if *node == id(LIST) {
                        props.style.gap = Some(NonNegative::new(3.0)?);
                        props.style.padding = Some(Edges::from([NonNegative::new(7.0)?; 4]));
                        props.style.direction = Some(if axis == ListAxis::Horizontal {
                            Direction::Row
                        } else {
                            Direction::Column
                        });
                    } else {
                        props.hidden = hidden && *node == id(FIRST + 2);
                        conflicting_dimensions(&mut props.style)?;
                    }
                }
            }
            // Main-axis margins are ignored by list geometry, so the reference removes them.
            let mut reference = ops.clone();
            for op in &mut reference {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                {
                    if *node == id(LIST) {
                        props.list = None;
                        props.scroll = if axis == ListAxis::Horizontal {
                            Scroll::Horizontal
                        } else {
                            Scroll::Vertical
                        };
                    } else {
                        props.style.width = None;
                        props.style.height = None;
                        props.style.min_width = None;
                        props.style.min_height = None;
                        props.style.max_width = None;
                        props.style.max_height = None;
                        props.style.basis = None;
                        props.style.grow = None;
                        props.style.shrink = Some(NonNegative::new(0.0)?);
                        if axis == ListAxis::Horizontal {
                            props.style.width = Some(points(20.0));
                            props.style.margin = Some(super::support::margins([
                                Finite::new(2.0)?,
                                Finite::new(0.0)?,
                                Finite::new(2.0)?,
                                Finite::new(0.0)?,
                            ]));
                        } else {
                            props.style.height = Some(points(20.0));
                            props.style.margin = Some(super::support::margins([
                                Finite::new(0.0)?,
                                Finite::new(2.0)?,
                                Finite::new(0.0)?,
                                Finite::new(2.0)?,
                            ]));
                        }
                    }
                }
            }
            commit(cx, &entity, ops)?;
            let expected: Vec<_> = (0..8)
                .filter(|&index| !hidden || index != 2)
                .map(|index| {
                    cx.update(|_, cx| entity.read(cx).renderer.row_layout(id(FIRST + index)))
                })
                .collect();
            let mut reference_app = TestAppContext::single();
            let (reference_entity, reference_cx) = reference_app
                .add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            commit(reference_cx, &reference_entity, reference)?;
            let actual: Vec<_> = (0..8)
                .filter(|&index| !hidden || index != 2)
                .map(|index| {
                    reference_cx.update(|_, cx| {
                        reference_entity
                            .read(cx)
                            .renderer
                            .row_layout(id(FIRST + index))
                    })
                })
                .collect();
            assert_eq!(actual, expected);
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn default_overscan_bounds_the_window_beyond_the_old_content_cap() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, None)?)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))),
        (0..10).map(|index| id(FIRST + index)).collect::<Vec<_>>()
    );
    wheel(cx, 200.0, false);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))),
        (5..20).map(|index| id(FIRST + index)).collect::<Vec<_>>()
    );
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Set(config(
                    ListAxis::Vertical,
                    16_777_216.0,
                    Some(16_777_216.0),
                )?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    wheel(cx, -1.0e12, false);
    wheel(cx, 100_000_000.0, false);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)))
            .ok_or("offset missing")?
            .y,
        px(100_000_000.0)
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))),
        (4..7).map(|rank| id(FIRST + rank)).collect::<Vec<_>>()
    );
    Ok(())
}

use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, rng_seed: proptest::test_runner::RngSeed::Fixed(0x1157_6e6f), failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn geometry_and_membership_match_naive(
        horizontal in any::<bool>(),
        viewport in 80_u16..300,
        hidden in prop::collection::vec(any::<bool>(), 0..100),
        extent in 1_u16..80,
        gap in 0_u16..20,
        padding in 0_u16..30,
        offset in 0_u16..8000,
        overscan in prop::option::of(0_u16..300),
    ) {
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let axis = if horizontal { ListAxis::Horizontal } else { ListAxis::Vertical };
        let mut ops = rows(u64::try_from(hidden.len())?, axis, overscan.map(f64::from)).map_err(|error| TestCaseError::fail(error.to_string()))?;
        for op in &mut ops {
            if let Op::Create { id: node, kind: Kind::View(props) } = op {
                if *node == id(LIST) {
                    if horizontal { props.style.width = Some(points(f64::from(viewport))); } else { props.style.height = Some(points(f64::from(viewport))); }
                    props.list = Some(config(axis, f64::from(extent), overscan.map(f64::from)).map_err(|error| TestCaseError::fail(error.to_string()))?);
                    props.style.gap = Some(NonNegative::new(f64::from(gap))?);
                    props.style.padding = Some(dekto_core::Edges::from([NonNegative::new(f64::from(padding))?; 4]));
                } else {
                    let position = usize::try_from(node.get() - FIRST)?;
                    props.hidden = *hidden.get(position).ok_or_else(|| TestCaseError::fail("row index"))?;
                }
            }
        }
        commit(cx, &entity, ops)?;
        wheel(cx, f32::from(offset), horizontal);
        let offset = cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST))).ok_or_else(|| TestCaseError::fail("scroll missing"))?;
        let overscan = f32::from(overscan.unwrap_or(viewport));
        let offset = if horizontal { f32::from(offset.x) } else { f32::from(offset.y) };
        let mut expected = Vec::new();
        let mut position = f32::from(padding);
        for (index, &hidden) in hidden.iter().enumerate() {
            if hidden { continue; }
            let row = id(FIRST + u64::try_from(index)?);
            if position + f32::from(extent) > offset - overscan && position < offset + f32::from(viewport) + overscan {
                expected.push(row);
                let bounds = cx.update(|_, cx| entity.read(cx).renderer.row_layout(row)).ok_or_else(|| TestCaseError::fail("row layout missing"))?;
                prop_assert_eq!(if horizontal { bounds.left() } else { bounds.top() }, px(position - offset));
                prop_assert_eq!(if horizontal { bounds.size.width } else { bounds.size.height }, px(f32::from(extent)));
            }
            position += f32::from(extent + gap);
        }
        prop_assert_eq!(cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))), expected);
    }
}

#[::core::prelude::v1::test]
fn press_is_held_outside_the_window_but_release_cannot_hit_an_absent_row() -> TestResult {
    use crate::headless::Headless;
    use dekto_core::{Color, Overlay};
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let mut native = Headless::with_events(move |event| recorded.borrow_mut().push(event))?;
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(FIRST)
        {
            props.pressed_style = Overlay::new(Style {
                background: Some(Color::from([255, 0, 0, 255])),
                ..Style::default()
            });
        }
    }
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.press_down((10.0, 10.0));
    native.scroll_at((10.0, 10.0), 0.0, -1000.0);
    assert!(native.painted_bounds(id(FIRST)).is_none());
    native.scroll_at((10.0, 10.0), 0.0, 1000.0);
    assert_eq!(
        native.painted_background(id(FIRST)),
        Some(Color::from([255, 0, 0, 255]))
    );
    native.scroll_at((10.0, 10.0), 0.0, -1000.0);
    native.release((10.0, 10.0));
    assert!(
        !events
            .borrow()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    // A fresh click after scrolling hits the new row under the pointer.
    native.press_down((10.0, 10.0));
    native.release((10.0, 10.0));
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| event.node == id(FIRST + 50) && event.kind == EventKind::Press)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn removing_list_mode_restores_all_children_and_normal_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Reset),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        102
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_layout(id(FIRST + 50)))
            .ok_or("row missing")?
            .top(),
        px(0.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn nested_lists_and_scroll_views_chain_wheels_and_release_nested_state() -> TestResult {
    use crate::headless::Headless;
    use dekto_core::Scroll;
    for nested_list in [false, true] {
        let mut native = Headless::new()?;
        let mut ops = rows(20, ListAxis::Vertical, Some(0.0))?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
                && *node == id(LIST)
            {
                props.list = Some(config(ListAxis::Vertical, 200.0, Some(0.0))?);
            }
        }
        ops.extend([
            view(
                300_000,
                Props {
                    list: if nested_list {
                        Some(config(ListAxis::Vertical, 20.0, Some(0.0))?)
                    } else {
                        None
                    },
                    scroll: if nested_list {
                        Scroll::None
                    } else {
                        Scroll::Vertical
                    },
                    style: (sized(200.0, 100.0)).into(),
                    ..Props::default()
                },
            ),
            append(FIRST + 10, 300_000),
        ]);
        for row in 0..20 {
            let mut props = styled(sized(200.0, 20.0));
            props.style.shrink = Some(NonNegative::new(0.0)?);
            ops.extend([view(300_001 + row, props), append(300_000, 300_001 + row)]);
        }
        native.handle().submit(batch(ops))?;
        native.apply_next()?;
        native.scroll_at((50.0, 50.0), 0.0, -2_000.0);
        assert!(native.painted_bounds(id(300_000)).is_some());
        native.scroll_at((50.0, 50.0), 0.0, -100.0);
        assert!(
            (native
                .scroll_offset(id(300_000))
                .ok_or("inner scroll missing")?
                .y
                - 100.0)
                .abs()
                < f32::EPSILON
        );
        assert!(
            (native
                .scroll_offset(id(LIST))
                .ok_or("outer scroll missing")?
                .y
                - 2_000.0)
                .abs()
                < f32::EPSILON
        );
        assert!(native.painted_bounds(id(300_006)).is_some());
        native.scroll_at((50.0, 50.0), 0.0, -1_000.0);
        assert!(
            (native
                .scroll_offset(id(LIST))
                .ok_or("outer scroll missing")?
                .y
                - 2_800.0)
                .abs()
                < f32::EPSILON
        );
        assert!(native.painted_bounds(id(300_000)).is_none());
        native.scroll_at((50.0, 50.0), 0.0, 800.0);
        assert!(
            (native
                .scroll_offset(id(300_000))
                .ok_or("restored inner scroll missing")?
                .y
                - 300.0)
                .abs()
                < f32::EPSILON
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn destroying_a_window_row_and_its_text_leaves_no_stale_layout_links() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    ops.extend([
        text(300_000, Props::default()),
        raw(300_001, "deleted row"),
        append(300_000, 300_001),
        append(FIRST, 300_000),
    ]);
    commit(cx, &entity, ops)?;
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(LIST),
                child: id(FIRST),
            },
            Op::Destroy { id: id(FIRST) },
        ],
    )?;
    assert_eq!(
        painted(cx, &entity, id(FIRST + 1))
            .ok_or("next row missing")?
            .top(),
        px(0.0)
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        7
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn window_changes_preserve_unrelated_scroll_culling_caches() -> TestResult {
    use dekto_core::Scroll;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(5_000, ListAxis::Vertical, Some(0.0))?;
    let content_style = Style {
        shrink: Some(NonNegative::new(0.0)?),
        ..Style::default()
    };
    ops.extend([
        view(
            400_000,
            Props {
                scroll: Scroll::Vertical,
                ..styled(sized(200.0, 100.0))
            },
        ),
        view(400_001, styled(content_style)),
        append(400_000, 400_001),
        append(0, 400_000),
    ]);
    for row in 0..5_000 {
        ops.extend([
            view(400_002 + row, styled(sized(200.0, 20.0))),
            append(400_001, 400_002 + row),
        ]);
    }
    commit(cx, &entity, ops)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)).len()),
        5
    );
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    wheel(cx, 2_000.0, false);
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert!(
        after.extent_reads - before.extent_reads < 200,
        "a list window change must not rescan 5k unrelated siblings"
    );
    assert!(!cx.update(|_, cx| entity.read(cx).renderer.layout_dirty()));
    Ok(())
}

#[::core::prelude::v1::test]
fn tab_past_the_old_content_cap_reveals_mounted_rows() -> TestResult {
    use crate::headless::Headless;
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let mut native = Headless::with_events(move |event| recorded.borrow_mut().push(event))?;
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(LIST)
        {
            props.list = Some(config(ListAxis::Vertical, 16_777_216.0, Some(0.0))?);
        }
    }
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.native_key_frame("tab");
    native.native_key_frame("tab");
    assert!(native.painted_bounds(id(FIRST + 1)).is_some());
    assert_eq!(
        native
            .precise_scroll_offset(id(LIST))
            .ok_or("list missing")?
            .y
            .to_bits(),
        16_777_216.0_f64.to_bits()
    );
    native.native_key_frame("tab");
    native.scroll_node(id(LIST), 0.0, -100_000_000.0);
    assert_eq!(
        native
            .precise_scroll_offset(id(LIST))
            .ok_or("list missing")?
            .y
            .to_bits(),
        (3.0 * 16_777_216.0_f64 - 100.0).to_bits()
    );
    assert!(native.painted_bounds(id(FIRST + 2)).is_some());
    let focused: Vec<_> = events
        .borrow()
        .iter()
        .filter(|event| event.kind == EventKind::Focus)
        .map(|event| event.node)
        .collect();
    assert_eq!(focused, vec![id(FIRST), id(FIRST + 1), id(FIRST + 2)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn nested_indices_are_maintained_off_window_and_survive_eviction() -> TestResult {
    let mut visits = Vec::new();
    for count in [5_000, 20_000] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
        ops.extend([
            view(
                500_000,
                Props {
                    list: Some(config(ListAxis::Vertical, 10.0, Some(0.0))?),
                    style: Style {
                        width: Some(Length::Percent(NonNegative::new(200.0)?)),
                        height: Some(points(100.0)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(FIRST + 50, 500_000),
        ]);
        for row in 0..count {
            ops.extend([
                view(500_001 + row, Props::default()),
                append(500_000, 500_001 + row),
            ]);
        }
        commit(cx, &entity, ops)?;
        let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
        assert_eq!(before.list_rebuilds, 2);
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(500_001),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let hidden = cx.update(|_, cx| entity.read(cx).renderer.counters());
        assert_eq!(hidden.child_reads, before.child_reads);
        for _ in 0..2 {
            wheel(cx, 1_000.0, false);
            assert!(painted(cx, &entity, id(500_001)).is_none());
            assert_eq!(
                painted(cx, &entity, id(500_002))
                    .ok_or("nested row missing")?
                    .top(),
                px(0.0)
            );
            wheel(cx, -1_000.0, false);
        }
        let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
        assert_eq!(after.list_rebuilds, before.list_rebuilds);
        assert!(after.child_reads - before.child_reads < 50);
        assert!(after.growth_child_reads - before.growth_child_reads < 50);
        visits.push(after.list_rows - before.list_rows);
    }
    assert_eq!(visits.first(), visits.last());
    Ok(())
}

#[::core::prelude::v1::test]
fn tab_in_a_zero_sized_list_keeps_focus_without_requiring_row_layout() -> TestResult {
    use crate::headless::Headless;
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let mut native = Headless::with_events(move |event| recorded.borrow_mut().push(event))?;
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(LIST)
        {
            props.style.height = Some(points(0.0));
        }
    }
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.native_key_frame("tab");
    assert!(native.painted_bounds(id(FIRST)).is_none());
    native.native_key_frame("tab");
    let focused: Vec<_> = events
        .borrow()
        .iter()
        .filter(|event| event.kind == EventKind::Focus)
        .map(|event| event.node)
        .collect();
    assert_eq!(focused, vec![id(FIRST), id(FIRST + 1)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn subpixel_extents_do_not_panic_when_focus_reveal_collapses_at_float_precision() -> TestResult {
    use crate::headless::Headless;
    let mut native = Headless::new()?;
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(LIST)
        {
            props.list = Some(config(ListAxis::Vertical, 1e-300, Some(0.0))?);
            props.style.gap = Some(NonNegative::new(1000.0)?);
        }
    }
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.native_key_frame("tab");
    native.native_key_frame("tab");
    assert!(native.painted_bounds(id(FIRST + 1)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn row_bounds_stay_fixed_when_padding_exceeds_the_declared_extent() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(10, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.padding = Some(dekto_core::Edges::from([NonNegative::new(150.0)?; 4]));
        }
    }
    commit(cx, &entity, ops)?;
    let bounds = painted(cx, &entity, id(FIRST)).ok_or("row missing")?;
    assert_eq!(bounds.size.height, px(20.0));
    assert_eq!(bounds.size.width, px(200.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn hidden_lists_release_their_window_even_with_explicit_overscan() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(1000.0))?)?;
    assert!(cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()) > 2);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        2
    );
    assert_eq!(cx.update(|_, cx| entity.read(cx).renderer.hit_regions()), 0);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(painted(cx, &entity, id(FIRST)).is_some());
    Ok(())
}

/// Applies one native Tab and draws its frame; returns the nodes that gained focus.
fn tab(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Vec<NodeId> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.key(
                &mut surface.tree,
                "tab",
                dekto_core::Modifiers::default(),
                true,
                false,
            );
            cx.notify();
            surface
                .renderer
                .focus_events()
                .into_iter()
                .filter(|event| event.kind == EventKind::Focus)
                .map(|event| event.node)
                .collect()
        })
    })
}

fn list_offset(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> gpui::Point<gpui::Pixels> {
    cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(LIST)))
        .expect("test list scrolls")
}

#[::core::prelude::v1::test]
fn ordinary_scroll_view_inside_a_row_keeps_paint_culling() -> TestResult {
    use dekto_core::Scroll;
    for inner in [500_u64, 5_000] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = rows(10, ListAxis::Vertical, Some(0.0))?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
                && *node == id(LIST)
            {
                props.list = Some(config(ListAxis::Vertical, 100.0, Some(0.0))?);
            }
        }
        ops.extend([
            view(
                800_000,
                Props {
                    scroll: Scroll::Vertical,
                    ..styled(sized(200.0, 100.0))
                },
            ),
            view(
                800_001,
                styled(Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..Style::default()
                }),
            ),
            append(800_000, 800_001),
            append(FIRST, 800_000),
        ]);
        for row in 0..inner {
            ops.extend([
                view(810_000 + row, styled(sized(200.0, 20.0))),
                append(800_001, 810_000 + row),
            ]);
        }
        for chunk in ops.chunks(dekto_core::MAX_OPS) {
            commit(cx, &entity, chunk.to_vec())?;
        }
        wheel(cx, 10.0, false);
        let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
        wheel(cx, 10.0, false);
        let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
        assert!(
            after.extent_reads - before.extent_reads < 200,
            "a list layout must not drop culling caches of unchanged rows ({inner} children)"
        );
        assert_eq!(
            after.list_rows - before.list_rows,
            1,
            "the window is laid out again"
        );
        assert!(painted(cx, &entity, id(810_001)).is_some());
        assert!(painted(cx, &entity, id(810_010)).is_none());
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_row_longer_than_the_viewport_is_revealed_at_its_start() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(LIST)
        {
            props.list = Some(config(ListAxis::Vertical, 150.0, Some(0.0))?);
        }
    }
    commit(cx, &entity, ops)?;
    assert_eq!(tab(cx, &entity), vec![id(FIRST)]);
    assert_eq!(tab(cx, &entity), vec![id(FIRST + 1)]);
    assert_eq!(list_offset(cx, &entity).y, px(150.0));
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(tab(cx, &entity), vec![id(FIRST + 2)]);
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    // Aligning the end (offset 350) would leave the generic reveal to move the list
    // back to the start and lay its window out a second time.
    assert_eq!(list_offset(cx, &entity).y, px(300.0));
    assert_eq!(after.list_rows - before.list_rows, 1);
    assert_eq!(
        painted(cx, &entity, id(FIRST + 2))
            .ok_or("revealed row missing")?
            .top(),
        px(0.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_reveal_past_the_row_lays_out_the_new_window_in_the_same_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(10, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.list = Some(config(ListAxis::Vertical, 50.0, Some(0.0))?);
            } else {
                props.focusable = false;
            }
        }
    }
    // The only focusable node overflows the bottom of the first row.
    ops.extend([
        view(
            900_000,
            Props {
                focusable: true,
                ..styled(Style {
                    width: Some(points(10.0)),
                    height: Some(points(40.0)),
                    shrink: Some(NonNegative::new(0.0)?),
                    margin: Some(super::support::margins([
                        dekto_core::Finite::new(80.0)?,
                        dekto_core::Finite::new(0.0)?,
                        dekto_core::Finite::new(0.0)?,
                        dekto_core::Finite::new(0.0)?,
                    ])),
                    ..Style::default()
                })
            },
        ),
        append(FIRST, 900_000),
    ]);
    commit(cx, &entity, ops)?;
    assert!(painted(cx, &entity, id(FIRST + 2)).is_none());
    assert_eq!(tab(cx, &entity), vec![id(900_000)]);
    assert_eq!(list_offset(cx, &entity).y, px(20.0));
    assert_eq!(
        painted(cx, &entity, id(900_000))
            .ok_or("focus target missing")?
            .bottom(),
        px(100.0)
    );
    assert_eq!(
        painted(cx, &entity, id(FIRST + 2))
            .ok_or("row entering with the reveal missing")?
            .top(),
        px(80.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_list_never_sizes_to_its_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(10, ListAxis::Vertical, Some(0.0))?;
    ops.retain(|op| !matches!(op, Op::Append { parent, .. } if *parent == id(0)));
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                *props.style = Style {
                    padding: Some(dekto_core::Edges::from([NonNegative::new(5.0)?; 4])),
                    ..Style::default()
                };
            } else {
                *props.style = sized(50.0, 20.0);
            }
        }
    }
    // A parent that does not stretch its children leaves both list axes auto.
    ops.extend([
        view(
            700_000,
            styled(Style {
                align: Some(dekto_core::Align::Start),
                ..sized(300.0, 300.0)
            }),
        ),
        append(0, 700_000),
        append(700_000, LIST),
    ]);
    commit(cx, &entity, ops)?;
    // Neither axis is auto-sized from rows: both collapse to the padding.
    let bounds = painted(cx, &entity, id(LIST)).ok_or("list missing")?;
    assert_eq!(bounds.size.width, px(10.0));
    assert_eq!(bounds.size.height, px(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn hiding_a_row_inside_the_window_shifts_later_rows_by_one_stride() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(10, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(LIST)
        {
            props.style.gap = Some(NonNegative::new(5.0)?);
        }
    }
    commit(cx, &entity, ops)?;
    let top = |cx: &mut gpui::VisualTestContext, node| {
        painted(cx, &entity, id(node)).map(|bounds| bounds.top())
    };
    assert_eq!(top(cx, FIRST + 2), Some(px(50.0)));
    assert_eq!(top(cx, FIRST + 3), Some(px(75.0)));
    assert_eq!(top(cx, FIRST + 4), None);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST + 1),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(top(cx, FIRST), Some(px(0.0)));
    assert_eq!(top(cx, FIRST + 1), None);
    assert_eq!(top(cx, FIRST + 2), Some(px(25.0)));
    assert_eq!(top(cx, FIRST + 3), Some(px(50.0)));
    assert_eq!(top(cx, FIRST + 4), Some(px(75.0)));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))),
        vec![id(FIRST), id(FIRST + 2), id(FIRST + 3), id(FIRST + 4)]
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn a_scroll_view_becomes_a_list_in_one_patch() -> TestResult {
    use dekto_core::Scroll;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.list = None;
                props.scroll = Scroll::Vertical;
            } else {
                props.style.height = Some(points(20.0));
                props.style.shrink = Some(NonNegative::new(0.0)?);
            }
        }
    }
    commit(cx, &entity, ops)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        102
    );
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                scroll: Patch::Set(Scroll::None),
                list: boxed_list_patch(Patch::Set(config(ListAxis::Vertical, 20.0, Some(0.0))?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)).len()),
        5
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        7
    );
    assert_eq!(
        painted(cx, &entity, id(FIRST + 4))
            .ok_or("row missing")?
            .top(),
        px(80.0)
    );
    wheel(cx, 1_000.0, false);
    assert_eq!(
        painted(cx, &entity, id(FIRST + 50))
            .ok_or("scrolled row missing")?
            .top(),
        px(0.0)
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        7
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn an_axis_patch_turns_a_vertical_list_horizontal() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(500, ListAxis::Vertical, Some(0.0))?)?;
    wheel(cx, 200.0, false);
    assert_eq!(list_offset(cx, &entity).y, px(200.0));
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Set(config(ListAxis::Horizontal, 20.0, Some(0.0))?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)).len()),
        10
    );
    let bounds = painted(cx, &entity, id(FIRST + 1)).ok_or("row missing")?;
    assert_eq!(bounds.left(), px(20.0));
    assert_eq!(bounds.top(), px(0.0));
    assert_eq!(bounds.size.width, px(20.0));
    assert_eq!(bounds.size.height, px(100.0));
    wheel(cx, 2_000.0, true);
    assert_eq!(list_offset(cx, &entity).x, px(2_000.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST + 100))
            .ok_or("scrolled row missing")?
            .left(),
        px(0.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn focus_survives_a_commit_while_the_focused_row_is_off_window() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    assert_eq!(tab(cx, &entity), vec![id(FIRST)]);
    wheel(cx, 1_000.0, false);
    assert!(painted(cx, &entity, id(FIRST)).is_none());
    commit(
        cx,
        &entity,
        vec![
            Op::Patch {
                id: id(FIRST),
                props: PropsPatch {
                    style: Patch::Set((sized(10.0, 10.0)).into()),
                    ..PropsPatch::default()
                },
            },
            view(90_000, Props::default()),
            Op::Insert {
                parent: id(LIST),
                child: id(90_000),
                before: id(FIRST + 1),
            },
        ],
    )?;
    assert!(painted(cx, &entity, id(FIRST)).is_none());
    assert_eq!(tab(cx, &entity), vec![id(FIRST + 1)]);
    assert_eq!(list_offset(cx, &entity).y, px(40.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn reset_with_thousands_of_hidden_rows_is_linear() -> TestResult {
    let mut previous_reads = None;
    for count in [300, 600, 2_100] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = rows(count, ListAxis::Vertical, Some(0.0))?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
                && *node != id(LIST)
            {
                props.hidden = true;
            }
        }
        for chunk in ops.chunks(dekto_core::MAX_OPS) {
            commit(cx, &entity, chunk.to_vec())?;
        }
        let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: boxed_list_patch(Patch::Reset),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
        let reads = after.child_reads - before.child_reads;
        assert!(reads <= count + 2);
        if count == 600 {
            assert!(reads <= previous_reads.ok_or("missing smaller workload")? * 2);
        }
        previous_reads = Some(reads);
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
            usize::try_from(count)? + 2
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn ordinary_move_preserves_hidden_children_without_rebuilding() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    ops.extend([
        view(700_000, Props::default()),
        append(0, 700_000),
        view(700_001, Props::default()),
        append(0, 700_001),
        view(700_002, Props::default()),
        append(700_000, 700_002),
    ]);
    for child in 0..2_100 {
        ops.extend([
            view(
                710_000 + child,
                Props {
                    hidden: true,
                    ..Props::default()
                },
            ),
            append(700_002, 710_000 + child),
        ]);
    }
    for chunk in ops.chunks(dekto_core::MAX_OPS) {
        commit(cx, &entity, chunk.to_vec())?;
    }
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(700_000),
                child: id(700_002),
            },
            append(700_001, 700_002),
        ],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert!(after.child_reads - before.child_reads < 10);
    Ok(())
}

#[::core::prelude::v1::test]
fn ordinary_move_keeps_shaped_paragraphs_when_a_list_exists() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    ops.extend([
        view(
            700_000,
            Props {
                style: (sized(200.0, 50.0)).into(),
                ..Props::default()
            },
        ),
        append(0, 700_000),
        view(
            700_001,
            Props {
                style: (sized(200.0, 50.0)).into(),
                ..Props::default()
            },
        ),
        append(0, 700_001),
        view(700_002, Props::default()),
        append(700_000, 700_002),
        text(700_003, Props::default()),
        raw(700_004, "retained paragraph"),
        append(700_003, 700_004),
        append(700_002, 700_003),
    ]);
    commit(cx, &entity, ops)?;
    assert!(painted(cx, &entity, id(700_003)).is_some());
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(700_000),
                child: id(700_002),
            },
            append(700_001, 700_002),
        ],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.paragraphs, before.paragraphs);
    assert_eq!(after.shapes, before.shapes);
    assert!(painted(cx, &entity, id(700_003)).is_some());
    Ok(())
}

#[::core::prelude::v1::test]
fn moving_a_row_between_lists_in_one_commit_realizes_its_subtree() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(3, ListAxis::Vertical, Some(0.0))?;
    ops.extend([
        view(
            700_000,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, 700_000),
        text(700_001, Props::default()),
        raw(700_002, "moving row"),
        append(700_001, 700_002),
        append(FIRST, 700_001),
    ]);
    commit(cx, &entity, ops)?;
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(LIST),
                child: id(FIRST),
            },
            append(700_000, FIRST),
        ],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(700_000))),
        vec![id(FIRST)]
    );
    assert!(
        !cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)))
            .contains(&id(FIRST))
    );
    assert!(painted(cx, &entity, id(700_001)).is_some());
    Ok(())
}

#[::core::prelude::v1::test]
fn moving_hidden_children_into_an_omitted_row_defers_realization() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    ops.extend([view(700_000, Props::default()), append(0, 700_000)]);
    for child in 0..2_100 {
        ops.extend([
            view(
                710_000 + child,
                Props {
                    hidden: true,
                    ..Props::default()
                },
            ),
            append(700_000, 710_000 + child),
        ]);
    }
    for chunk in ops.chunks(dekto_core::MAX_OPS) {
        commit(cx, &entity, chunk.to_vec())?;
    }
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(700_000),
            },
            append(FIRST + 50, 700_000),
        ],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        7
    );
    wheel(cx, 1000.0, false);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        2_108
    );
    assert!(painted(cx, &entity, id(FIRST + 50)).is_some());
    assert!(painted(cx, &entity, id(710_000)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn percentage_growth_after_list_switches_matches_fresh_mounts() -> TestResult {
    for target_list in [true, false] {
        let mut geometries = Vec::new();
        for switch in [false, true] {
            let mut app = TestAppContext::single();
            let (entity, cx) =
                app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
            let mut ops = rows(1, ListAxis::Vertical, Some(0.0))?;
            for op in &mut ops {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                {
                    if *node == id(LIST) && target_list == switch {
                        props.list = None;
                    }
                    if *node == id(FIRST) {
                        props.style.width = Some(Length::Percent(NonNegative::new(
                            dekto_core::MAX_MAGNITUDE,
                        )?));
                    }
                }
            }
            for child in 0..3 {
                ops.extend([
                    view(
                        700_000 + child,
                        Props {
                            style: Style {
                                width: Some(Length::Percent(NonNegative::new(
                                    dekto_core::MAX_MAGNITUDE,
                                )?)),
                                height: Some(points(1.0)),
                                ..Style::default()
                            }
                            .into(),
                            ..Props::default()
                        },
                    ),
                    append(
                        if child == 0 { FIRST } else { 699_999 + child },
                        700_000 + child,
                    ),
                ]);
            }
            commit(cx, &entity, ops)?;
            if switch {
                commit(
                    cx,
                    &entity,
                    vec![Op::Patch {
                        id: id(LIST),
                        props: PropsPatch {
                            list: boxed_list_patch(if target_list {
                                Patch::Set(config(ListAxis::Vertical, 20.0, Some(0.0))?)
                            } else {
                                Patch::Reset
                            }),
                            ..PropsPatch::default()
                        },
                    }],
                )?;
            }
            geometries.push(cx.update(|_, cx| {
                (0..3)
                    .map(|child| entity.read(cx).renderer.row_layout(id(700_000 + child)))
                    .collect::<Vec<_>>()
            }));
        }
        assert_eq!(
            geometries.first(),
            geometries.get(1),
            "target list: {target_list}"
        );
    }
    Ok(())
}

#[test]
fn a_view_with_hidden_children_becomes_a_list_without_orphaned_slots() -> TestResult {
    use dekto_core::Scroll;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.list = None;
                props.scroll = Scroll::Vertical;
            } else {
                props.style.height = Some(points(20.0));
                props.style.shrink = Some(NonNegative::new(0.0)?);
                // Hidden children own slots but are absent from stored child lists.
                props.hidden = (0..100).any(|row| row % 10 == 3 && *node == id(FIRST + row));
            }
        }
    }
    commit(cx, &entity, ops)?;
    let switch = |list| {
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                scroll: Patch::Set(if list { Scroll::None } else { Scroll::Vertical }),
                list: boxed_list_patch(if list {
                    Patch::Set(
                        config(ListAxis::Vertical, 20.0, Some(0.0)).expect("valid list config"),
                    )
                } else {
                    Patch::Reset
                }),
                ..PropsPatch::default()
            },
        }]
    };
    commit(cx, &entity, switch(true))?;
    // Root, list and a five-row window of visible rows; no slot survives for the ten
    // hidden former children.
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)).len()),
        5
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        7
    );
    // Back to ordinary mode and into a list again: still no leak, and hiding the list
    // releases everything it owns.
    commit(cx, &entity, switch(false))?;
    commit(cx, &entity, switch(true))?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        7
    );
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
        2
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn large_list_offsets_keep_quarter_point_wheels_and_fractional_maxima() -> TestResult {
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        let mut native = crate::headless::Headless::new()?;
        let mut ops = rows(2, axis, Some(0.0))?;
        if let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = ops.first_mut()
        {
            props.list = Some(config(axis, 8_388_607.875, Some(0.0))?);
        }
        native.handle().submit(batch(ops))?;
        native.apply_next()?;
        let horizontal = axis == ListAxis::Horizontal;
        let scroll = |native: &mut crate::headless::Headless, distance: f32| {
            native.scroll_at(
                (50.0, 50.0),
                if horizontal { -distance } else { 0.0 },
                if horizontal { 0.0 } else { -distance },
            );
        };
        let offset = |native: &mut crate::headless::Headless| -> Result<f64, Box<dyn Error>> {
            let offset = native
                .precise_scroll_offset(id(LIST))
                .ok_or("list missing")?;
            Ok(if horizontal { offset.x } else { offset.y })
        };
        scroll(&mut native, 16_776_000.0);
        scroll(&mut native, 0.25);
        assert_eq!(offset(&mut native)?.to_bits(), 16_776_000.25_f64.to_bits());
        scroll(&mut native, 2_000.0);
        let maximum: f64 = if horizontal {
            16_777_015.75
        } else {
            16_777_115.75
        };
        assert_eq!(offset(&mut native)?.to_bits(), maximum.to_bits());
        scroll(&mut native, -0.25);
        assert_eq!(offset(&mut native)?.to_bits(), (maximum - 0.25).to_bits());
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn dormant_nested_list_preserves_precise_offset_when_hidden_and_shown() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    let mut ops = rows(1, ListAxis::Vertical, Some(0.0))?;
    ops.extend([
        view(
            300_000,
            Props {
                list: Some(config(ListAxis::Vertical, 8_388_607.875, Some(0.0))?),
                style: Style {
                    width: Some(points(200.0)),
                    height: Some(points(20.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(FIRST, 300_000),
        view(300_001, Props::default()),
        append(300_000, 300_001),
        view(300_002, Props::default()),
        append(300_000, 300_002),
    ]);
    native.handle().submit(batch(ops))?;
    native.apply_next()?;
    native.scroll_at((50.0, 10.0), 0.0, -16_776_000.0);
    native.scroll_at((50.0, 10.0), 0.0, -0.25);
    assert_eq!(
        native
            .precise_scroll_offset(id(300_000))
            .ok_or("inner missing")?
            .y
            .to_bits(),
        16_776_000.25_f64.to_bits()
    );
    for hidden in [true, false] {
        native.handle().submit(batch(vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(hidden),
                ..PropsPatch::default()
            },
        }]))?;
        native.apply_next()?;
        if hidden {
            assert!(native.precise_scroll_offset(id(300_000)).is_none());
        }
    }
    assert_eq!(
        native
            .precise_scroll_offset(id(300_000))
            .ok_or("restored inner missing")?
            .y
            .to_bits(),
        16_776_000.25_f64.to_bits()
    );
    native.scroll_at((50.0, 10.0), 0.0, -0.25);
    assert_eq!(
        native
            .precise_scroll_offset(id(300_000))
            .ok_or("restored inner missing")?
            .y
            .to_bits(),
        16_776_000.5_f64.to_bits()
    );
    Ok(())
}

fn check_accessibility_bounds(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    target: NodeId,
    bounds: Bounds<gpui::Pixels>,
    scale: f32,
) -> TestResult {
    let actual = cx
        .update(|window, cx| {
            let surface = entity.read(cx);
            surface.renderer.accessibility_bounds(
                &surface.tree,
                target,
                Bounds {
                    origin: point(px(0.0), px(0.0)),
                    size: window.viewport_size(),
                },
                scale,
            )
        })
        .ok_or("snapshot row missing")?;
    let device = bounds.scale(scale);
    assert_eq!(
        actual,
        gpui::accesskit::Rect::new(
            f64::from(device.left().0),
            f64::from(device.top().0),
            f64::from(device.right().0),
            f64::from(device.bottom().0),
        )
    );
    Ok(())
}

fn precision_rows(axis: ListAxis) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = rows(6, axis, Some(100.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.style.gap = Some(NonNegative::new(5_000_000.25)?);
            } else {
                props.focus_style = Style {
                    border_width: Some(dekto_core::Edges::all(NonNegative::new(1.0)?)),
                    border_color: Some(dekto_core::Color::from([255, 0, 0, 255])),
                    ..Style::default()
                }
                .into();
            }
        }
    }
    Ok(ops)
}

#[::core::prelude::v1::test]
fn large_prefix_local_geometry_hits_and_focus_match_origin_rows() -> TestResult {
    for scale in [1.0, 1.25, 2.0] {
        for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
            let horizontal = axis == ListAxis::Horizontal;
            let mut observed = Vec::new();
            for rank in [0, 4] {
                let mut app = TestAppContext::single();
                let events = Rc::new(RefCell::new(Vec::new()));
                let capture = events.clone();
                let (entity, cx) = app.add_active_window_view(|window, cx| {
                    window.set_scale_factor(scale);
                    surface(
                        Rc::new(move |event| capture.borrow_mut().push(event)),
                        window,
                        cx,
                    )
                });
                let ops = precision_rows(axis)?;
                commit(cx, &entity, ops)?;
                // Tab crosses omitted row islands using exact logical prefixes.
                for next in 0..=rank {
                    assert_eq!(tab(cx, &entity), vec![id(FIRST + next)]);
                }
                let prefix = if rank == 0 { 0.0 } else { 20_000_081.0 };
                // Reveal aligns a small row's end; place its start at the viewport origin.
                let offset = cx
                    .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
                    .ok_or("list missing")?;
                let offset = if horizontal { offset.x } else { offset.y };
                wheel(cx, crate::style::number(prefix - offset), horizontal);
                let target = id(FIRST + rank);
                let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
                let mut positions = Vec::new();
                for step in 1_u16..=8 {
                    wheel(cx, 0.25, horizontal);
                    let bounds = painted(cx, &entity, target).ok_or("local row missing")?;
                    check_accessibility_bounds(cx, &entity, target, bounds, scale)?;
                    let coordinate = if horizontal {
                        bounds.left()
                    } else {
                        bounds.top()
                    };
                    // Paint snaps device edges with GPUI's half-toward-zero rule.
                    let device = -0.25 * f32::from(step) * scale;
                    let expected = (device.abs() - 0.5).ceil().copysign(device) / scale;
                    assert_eq!(f32::from(coordinate).to_bits(), expected.to_bits());
                    let ring = cx
                        .update(|window, _| {
                            window
                                .painted_quads()
                                .into_iter()
                                .find(|quad| quad.border_color.a > 0.0)
                                .map(|quad| quad.bounds)
                        })
                        .ok_or("focus border missing")?;
                    assert_eq!(
                        ring,
                        bounds.scale(scale),
                        "focus border follows local placement"
                    );
                    positions.push(if horizontal {
                        f32::from(bounds.left())
                    } else {
                        f32::from(bounds.top())
                    });
                }
                assert!(
                    positions.first() != positions.last(),
                    "quarter-point wheels must move paint"
                );
                let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
                assert_eq!(
                    before.layout_writes, after.layout_writes,
                    "clean rows must reuse Taffy layout"
                );
                cx.simulate_click(point(px(5.0), px(5.0)), gpui::Modifiers::default());
                assert!(
                    events
                        .borrow()
                        .iter()
                        .any(|event| event.node == target && event.kind == EventKind::Press)
                );
                observed.push(positions);
            }
            let first = observed.first().ok_or("reference missing")?;
            let large = observed.get(1).ok_or("large prefix missing")?;
            for (origin, distant) in first.iter().zip(large) {
                assert!((origin - distant).abs() * scale <= 1.0);
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn nested_scrollers_at_large_prefixes_subtract_each_offset_once() -> TestResult {
    for inner_list in [false, true] {
        let mut native = crate::headless::Headless::new()?;
        let mut ops = rows(6, ListAxis::Vertical, Some(0.0))?;
        if let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = ops.first_mut()
        {
            props.list = Some(config(ListAxis::Vertical, 200.0, Some(0.0))?);
            props.style.gap = Some(NonNegative::new(4_194_000.25)?);
        }
        ops.extend([
            view(
                300_000,
                Props {
                    list: if inner_list {
                        Some(config(ListAxis::Vertical, 20.0, Some(0.0))?)
                    } else {
                        None
                    },
                    scroll: if inner_list {
                        dekto_core::Scroll::None
                    } else {
                        dekto_core::Scroll::Vertical
                    },
                    style: Style {
                        gap: if inner_list {
                            Some(NonNegative::new(8_388_000.375)?)
                        } else {
                            None
                        },
                        ..sized(200.0, 100.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(FIRST + 4, 300_000),
        ]);
        for row in 0..20 {
            let mut props = styled(sized(200.0, 20.0));
            props.press = true;
            props.focusable = true;
            props.style.shrink = Some(NonNegative::new(0.0)?);
            ops.extend([view(300_001 + row, props), append(300_000, 300_001 + row)]);
        }
        native.handle().submit(batch(ops))?;
        native.apply_next()?;
        native.scroll_at((50.0, 50.0), 0.0, -16_776_801.0);
        assert_eq!(
            native
                .painted_bounds(id(300_000))
                .ok_or("nested viewport missing")?
                .y
                .to_bits(),
            0.0_f32.to_bits()
        );
        let inner_offset = if inner_list { 16_776_040.75_f64 } else { 40.0 };
        if inner_list {
            native.scroll_at((50.0, 50.0), 0.0, -16_776_040.0);
            native.scroll_at((50.0, 50.0), 0.0, -0.75);
        } else {
            native.scroll_at((50.0, 50.0), 0.0, -40.0);
        }
        assert_eq!(
            native
                .painted_bounds(id(300_003))
                .ok_or("nested row missing")?
                .y
                .to_bits(),
            0.0_f32.to_bits()
        );
        assert_eq!(
            precise_y(&mut native, LIST)?.to_bits(),
            16_776_801.0_f64.to_bits()
        );
        assert_eq!(
            precise_y(&mut native, 300_000)?.to_bits(),
            inner_offset.to_bits()
        );
        for _ in 0..8 {
            native.native_key_frame("tab");
        }
        assert!(
            native.painted_bounds(id(300_003)).is_some(),
            "nested focus reveal realizes its target"
        );
        assert_eq!(
            precise_y(&mut native, 300_000)?.to_bits(),
            (if inner_list { inner_offset - 80.0 } else { 0.0 }).to_bits()
        );
    }
    Ok(())
}

fn precise_y(native: &mut crate::headless::Headless, node: u64) -> Result<f64, Box<dyn Error>> {
    Ok(native
        .precise_scroll_offset(id(node))
        .ok_or("scroller missing")?
        .y)
}

/// List placement reads stop at row roots, even with ordinary clipped siblings and
/// descendants painted in the same frame.
#[::core::prelude::v1::test]
fn placement_map_reads_only_list_row_roots() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(50, ListAxis::Vertical, Some(0.0))?;
    for index in 0..50 {
        ops.extend([
            view(70_000 + index, Props::default()),
            append(FIRST + index, 70_000 + index),
        ]);
    }
    // An ordinary subtree participates in clipping and child-order culling too.
    ops.extend([
        view(
            80_000,
            Props {
                style: Style {
                    width: Some(points(200.0)),
                    height: Some(points(100.0)),
                    overflow: Some(dekto_core::Overflow::Hidden),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, 80_000),
    ]);
    for index in 0..40 {
        ops.extend([
            view(81_000 + index, Props::default()),
            append(80_000, 81_000 + index),
        ]);
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 20.0, false);
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        for node in [0, LIST, 80_000]
            .into_iter()
            .chain(81_000..81_040)
            .chain(70_000..70_050)
        {
            assert_eq!(renderer.row_placement_reads(id(node)), 0, "node {node}");
        }
        assert!(renderer.row_placement_reads(id(FIRST + 1)) > 0);
    });
    Ok(())
}

fn anchored_offset(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> f64 {
    cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
        .map_or(f64::NAN, |offset| offset.y)
}

/// Offsets in these tests are exact binary fractions, so equality is bitwise.
fn assert_offset(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, expected: f64) {
    assert_eq!(
        anchored_offset(cx, entity).to_bits(),
        expected.to_bits(),
        "offset {} != {expected}",
        anchored_offset(cx, entity)
    );
}

fn top(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, node: u64) -> Option<f32> {
    painted(cx, entity, id(node)).map(|bounds| f32::from(bounds.top()))
}

/// 100 rows of 20 points in a 100-point viewport, wheeled 10 points into row 50:
/// row 50 is the anchor, and row 51 is drawn 10 points below the viewport top.
fn anchored_list(
    app: &mut TestAppContext,
    style: Style,
) -> Result<(gpui::Entity<Surface>, &mut gpui::VisualTestContext), Box<dyn Error>> {
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        *props.style = style;
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 1_010.0, false);
    assert_offset(cx, &entity, 1_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok((entity, cx))
}

fn list_style() -> Style {
    sized(200.0, 100.0)
}

/// Creates `count` rows from node `first` and inserts them before `before`.
fn insert_rows(first: u64, count: u64, before: u64) -> Vec<Op> {
    (first..first + count)
        .flat_map(|node| {
            [
                view(node, Props::default()),
                Op::Insert {
                    parent: id(LIST),
                    child: id(node),
                    before: id(before),
                },
            ]
        })
        .collect()
}

fn hide(node: u64, hidden: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    }
}

fn remove(node: u64) -> Op {
    Op::Remove {
        parent: id(LIST),
        child: id(node),
    }
}

#[::core::prelude::v1::test]
fn prepending_rows_keeps_the_first_visible_row_at_its_screen_offset() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    commit(cx, &entity, insert_rows(90_000, 7, FIRST))?;
    assert_offset(cx, &entity, 1_150.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    assert!(painted(cx, &entity, id(90_000)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn deleting_the_anchor_row_keeps_its_successor_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    commit(cx, &entity, vec![remove(FIRST + 50)])?;
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn deleting_the_anchor_and_every_later_row_falls_back_to_its_predecessor() -> TestResult {
    // Padding grows the box to a 200-point viewport, so the unanchored offset (1_010)
    // would stay below the new maximum (1_100).
    let padding = NonNegative::new(200.0)?;
    let zero = NonNegative::new(0.0)?;
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(
        &mut app,
        Style {
            padding: Some([zero, zero, padding, zero].into()),
            ..list_style()
        },
    )?;
    let mut ops = insert_rows(90_000, 5, FIRST);
    ops.extend((50..100).map(|row| remove(FIRST + row)));
    commit(cx, &entity, ops)?;
    // Row 49 was 30 points above the top. Keeping it there needs offset 1_110, past
    // the end of the shortened content, so the fallback clamps to the maximum.
    assert_offset(cx, &entity, 1_100.0);
    wheel(cx, -25.0, false);
    assert_eq!(top(cx, &entity, FIRST + 49), Some(5.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn moving_rows_from_above_the_anchor_to_the_end_keeps_it_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let mut ops: Vec<Op> = (0..5).map(|row| remove(FIRST + row)).collect();
    ops.extend((0..5).map(|row| append(LIST, FIRST + row)));
    commit(cx, &entity, ops)?;
    assert_offset(cx, &entity, 910.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn hiding_and_unhiding_rows_above_the_anchor_keeps_it_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![hide(FIRST + 10, true), hide(FIRST + 11, true)],
    )?;
    assert_offset(cx, &entity, 970.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    commit(cx, &entity, vec![hide(FIRST + 10, false)])?;
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    Ok(())
}

#[::core::prelude::v1::test]
fn hiding_the_anchor_row_keeps_its_successor_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    // Two commits before one layout: the first hides the successor, which must be
    // undone to find the presented start of row 52, 30 points below the top.
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(vec![hide(FIRST + 51, true)]), cx)?;
            surface.apply(batch(vec![hide(FIRST + 50, true)]), cx)?;
            Ok(())
        })
    })?;
    assert_offset(cx, &entity, 970.0);
    assert_eq!(top(cx, &entity, FIRST + 52), Some(30.0));
    // Row 48 is now the anchor, 10 points in; row 49 is drawn 10 points down.
    commit(
        cx,
        &entity,
        vec![hide(FIRST + 3, true), hide(FIRST + 48, true)],
    )?;
    assert_offset(cx, &entity, 930.0);
    assert_eq!(top(cx, &entity, FIRST + 49), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_mixed_batch_restores_once_against_its_final_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let mut ops = insert_rows(90_000, 3, FIRST);
    ops.extend([
        remove(FIRST + 20),
        hide(FIRST + 30, true),
        remove(FIRST + 60),
        Op::Insert {
            parent: id(LIST),
            child: id(FIRST + 60),
            before: id(FIRST),
        },
        Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        gap: Some(NonNegative::new(5.0)?),
                        ..list_style()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        },
    ]);
    commit(cx, &entity, ops)?;
    // 52 visible rows now precede the anchor, each 25 points with its gap.
    assert_offset(cx, &entity, 1_310.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(15.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_no_op_batch_changes_no_offset_window_or_index() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    let window = cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)));
    commit(cx, &entity, Vec::new())?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch::default(),
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(
        anchored_offset(cx, &entity).to_bits(),
        1_010.0_f64.to_bits()
    );
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST))),
        window
    );
    // Nothing was captured, so the next commit anchors to the newest user position.
    wheel(cx, 30.0, false);
    commit(cx, &entity, insert_rows(90_000, 1, FIRST))?;
    assert_offset(cx, &entity, 1_060.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_rejected_batch_leaves_offset_and_anchor_untouched() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    let mut ops = insert_rows(90_000, 7, FIRST);
    ops.push(remove(99_999));
    assert!(commit(cx, &entity, ops).is_err());
    // The surface stops applying after a rejection but keeps drawing and scrolling
    // the last accepted tree, with no index rebuilt or anchor restored for it.
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    assert_eq!(
        anchored_offset(cx, &entity).to_bits(),
        1_010.0_f64.to_bits()
    );
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    wheel(cx, 5.0, false);
    assert_eq!(
        anchored_offset(cx, &entity).to_bits(),
        1_015.0_f64.to_bits()
    );
    assert_eq!(top(cx, &entity, FIRST + 51), Some(5.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn user_scroll_before_and_after_a_commit_chooses_the_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    wheel(cx, 7.0, false);
    commit(cx, &entity, insert_rows(90_000, 1, FIRST))?;
    assert_offset(cx, &entity, 1_037.0);
    // A wheel between a commit and its layout moves the presented rows: row 51,
    // then 5 points above the top, is the anchor the layout restores.
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(insert_rows(90_100, 7, FIRST)), cx)?;
            assert!(
                surface
                    .renderer
                    .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-8.0)))
            );
            Ok(())
        })
    })?;
    assert_offset(cx, &entity, 1_045.0 + 140.0);
    assert_eq!(top(cx, &entity, FIRST + 52), Some(15.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn ten_thousand_sibling_inserts_rebuild_the_index_once_and_keep_the_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(cx, &entity, insert_rows(200_000, 10_000, FIRST))?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds - before.list_rebuilds, 1);
    assert_offset(cx, &entity, 201_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn appending_at_the_end_does_not_follow_the_tail() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    wheel(cx, 5_000.0, false);
    assert_offset(cx, &entity, 1_900.0);
    let ops = (90_000..90_010)
        .flat_map(|node| [view(node, Props::default()), append(LIST, node)])
        .collect();
    commit(cx, &entity, ops)?;
    assert_offset(cx, &entity, 1_900.0);
    assert_eq!(top(cx, &entity, FIRST + 99), Some(80.0));
    assert!(painted(cx, &entity, id(90_000)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn an_item_extent_patch_keeps_the_anchor_row_and_its_offset_into_it() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Set(config(ListAxis::Vertical, 40.0, Some(0.0))?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_offset(cx, &entity, 2_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(30.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn the_anchor_survives_commits_while_the_viewport_is_zero() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let resize = |height| Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            style: Patch::Set((sized(200.0, height)).into()),
            ..PropsPatch::default()
        },
    };
    commit(cx, &entity, vec![resize(0.0)])?;
    commit(cx, &entity, insert_rows(90_000, 5, FIRST))?;
    commit(cx, &entity, vec![resize(100.0)])?;
    assert_offset(cx, &entity, 1_110.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hidden_list_restores_its_anchor_when_shown() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    commit(cx, &entity, vec![hide(LIST, true)])?;
    commit(cx, &entity, insert_rows(90_000, 5, FIRST))?;
    commit(cx, &entity, vec![remove(FIRST + 2)])?;
    commit(cx, &entity, vec![hide(LIST, false)])?;
    assert_offset(cx, &entity, 1_090.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_hidden_list_bounds_its_visibility_undo_log_by_its_row_count() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    commit(cx, &entity, vec![hide(LIST, true)])?;
    let edits = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.pending_visibility_edits(id(LIST)))
    };
    // Hiding the list itself changes none of its rows or geometry.
    assert_eq!(edits(cx), None);
    for toggle in 0..=200 {
        commit(cx, &entity, vec![hide(FIRST + 10, toggle % 2 == 0)])?;
        assert!(edits(cx).is_some_and(|edits| edits <= 100));
    }
    commit(cx, &entity, vec![hide(LIST, false)])?;
    assert_eq!(edits(cx), None);
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

fn move_to_end(node: u64) -> [Op; 2] {
    [remove(node), append(LIST, node)]
}

#[::core::prelude::v1::test]
fn prepending_rows_at_the_start_shows_them() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    commit(cx, &entity, insert_rows(90_000, 3, FIRST))?;
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, 90_000), Some(0.0));
    assert_eq!(top(cx, &entity, FIRST), Some(60.0));
    // Away from the start the next commit anchors again: row 90_001, 10 points in.
    wheel(cx, 30.0, false);
    commit(cx, &entity, insert_rows(90_100, 2, 90_000))?;
    assert_offset(cx, &entity, 70.0);
    assert_eq!(top(cx, &entity, 90_002), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn swapping_the_top_rows_at_the_start_stays_at_the_start() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, Some(0.0))?)?;
    // Neither row of a swap counts as moved, so only the start rule keeps offset 0.
    commit(
        cx,
        &entity,
        vec![
            remove(FIRST + 1),
            Op::Insert {
                parent: id(LIST),
                child: id(FIRST + 1),
                before: id(FIRST),
            },
        ],
    )?;
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(0.0));
    assert_eq!(top(cx, &entity, FIRST), Some(20.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_scroll_back_to_the_start_between_commit_and_layout_stays_at_the_start() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(insert_rows(90_000, 3, FIRST)), cx)?;
            assert!(
                surface
                    .renderer
                    .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(2_000.0)))
            );
            Ok(())
        })
    })?;
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, 90_000), Some(0.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn moving_the_anchor_row_far_down_keeps_its_old_neighbour_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    commit(cx, &entity, move_to_end(FIRST + 50).into())?;
    // Following row 50 would jump to the end of the list.
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    assert!(painted(cx, &entity, id(FIRST + 50)).is_none());
    // Row 49 is now the anchor, 10 points in. Moved to the top, it too leaves its
    // successor in place instead of pulling the viewport up after it.
    commit(
        cx,
        &entity,
        vec![
            remove(FIRST + 49),
            Op::Insert {
                parent: id(LIST),
                child: id(FIRST + 49),
                before: id(FIRST),
            },
        ],
    )?;
    assert_offset(cx, &entity, 990.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_deleted_anchor_falls_back_past_a_successor_that_moved() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let mut ops = vec![remove(FIRST + 50)];
    ops.extend(move_to_end(FIRST + 51));
    commit(cx, &entity, ops)?;
    // Row 52 was 30 points below the top and is the first successor that stayed.
    assert_offset(cx, &entity, 970.0);
    assert_eq!(top(cx, &entity, FIRST + 52), Some(30.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn an_overscan_patch_keeps_the_index_and_the_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = anchored_list(&mut app, list_style())?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    let window = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)).len())
    };
    assert_eq!(window(cx), 6);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: boxed_list_patch(Patch::Set(config(ListAxis::Vertical, 20.0, Some(40.0))?)),
                ..PropsPatch::default()
            },
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(after.list_rebuilds, before.list_rebuilds);
    // The patch applied: two more rows on each side.
    assert_eq!(window(cx), 10);
    assert_offset(cx, &entity, 1_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_horizontal_list_anchors_along_its_own_axis() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Horizontal, Some(0.0))?)?;
    wheel(cx, 1_010.0, true);
    let offset = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
    };
    let left = |cx: &mut gpui::VisualTestContext, node: u64| {
        painted(cx, &entity, id(node)).map(|bounds| f32::from(bounds.left()))
    };
    assert_eq!(offset(cx).map(|offset| offset.x), Some(1_010.0));
    assert_eq!(left(cx, FIRST + 51), Some(10.0));
    let mut ops = insert_rows(90_000, 7, FIRST);
    ops.push(remove(FIRST + 60));
    commit(cx, &entity, ops)?;
    assert_eq!(
        offset(cx).map(|offset| (offset.x, offset.y)),
        Some((1_150.0, 0.0))
    );
    assert_eq!(left(cx, FIRST + 51), Some(10.0));
    commit(cx, &entity, vec![remove(FIRST + 50)])?;
    assert_eq!(offset(cx).map(|offset| offset.x), Some(1_130.0));
    assert_eq!(left(cx, FIRST + 51), Some(10.0));
    Ok(())
}

pub(super) fn estimated_commit(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
    estimate: f64,
) -> TestResult {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            let mut remaining = ops;
            while !remaining.is_empty() {
                let tail = remaining.split_off(remaining.len().min(90_000));
                surface.apply(batch(remaining), cx)?;
                remaining = tail;
            }
            surface.renderer.estimate_list(id(LIST), estimate);
            cx.notify();
            Ok(())
        })
    })?;
    cx.run_until_parked();
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_main_sizes_min_max_zero_and_horizontal_axes() -> TestResult {
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = rows(4, axis, Some(1000.0))?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
            {
                let style = &mut *props.style;
                let dimension = if axis == ListAxis::Horizontal {
                    &mut style.width
                } else {
                    &mut style.height
                };
                if *node == id(FIRST) {
                    *dimension = Some(points(35.0));
                }
                if *node == id(FIRST + 1) {
                    if axis == ListAxis::Horizontal {
                        style.min_width = Some(points(42.0));
                    } else {
                        style.min_height = Some(points(42.0));
                    }
                }
                if *node == id(FIRST + 2) {
                    *dimension = Some(points(90.0));
                    if axis == ListAxis::Horizontal {
                        style.max_width = Some(points(51.0));
                    } else {
                        style.max_height = Some(points(51.0));
                    }
                }
            }
        }
        estimated_commit(cx, &entity, ops, 20.0)?;
        for (offset, expected) in [(0, 35.0), (1, 42.0), (2, 51.0), (3, 0.0)] {
            let row = cx.update(|_, cx| {
                entity
                    .read(cx)
                    .renderer
                    .measured_row(id(LIST), id(FIRST + offset))
            });
            assert!((row.extent - expected).abs() < 1e-6);
            assert!(row.measured);
            assert!(row.intrinsic_layouts <= 4);
        }
        let bounds = painted(cx, &entity, id(FIRST + 2)).ok_or("measured row missing")?;
        assert_eq!(
            if axis == ListAxis::Horizontal {
                bounds.left()
            } else {
                bounds.top()
            },
            px(77.0)
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn different_wrapping_text_lengths_measure_different_heights() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(2, ListAxis::Vertical, Some(1000.0))?;
    ops.extend([
        text(90_000, Props::default()),
        raw(90_001, "short"),
        append(90_000, 90_001),
        append(FIRST, 90_000),
        text(90_002, Props::default()),
        raw(90_003, &"long wrapping text ".repeat(30)),
        append(90_002, 90_003),
        append(FIRST + 1, 90_002),
    ]);
    estimated_commit(cx, &entity, ops, 20.0)?;
    let short = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    let long = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 1))
    });
    assert!(short.extent > 0.0);
    assert!(long.extent > short.extent, "{short:?} vs {long:?}");
    assert!(short.measured && long.measured);
    Ok(())
}

#[::core::prelude::v1::test]
fn estimated_window_corrects_prefixes_and_reuses_evicted_measurements() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(40.0));
        }
    }
    estimated_commit(cx, &entity, ops, 20.0)?;
    let state = |cx: &mut gpui::VisualTestContext, row| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
    };
    assert!((state(cx, FIRST).extent - 40.0).abs() < 1e-6);
    assert!((state(cx, FIRST + 50).extent - 20.0).abs() < 1e-6);
    assert!(!state(cx, FIRST + 50).measured);
    assert!(state(cx, FIRST).intrinsic_layouts <= 5);
    wheel(cx, 1000.0, false);
    assert!(painted(cx, &entity, id(FIRST)).is_none());
    assert!((state(cx, FIRST).extent - 40.0).abs() < 1e-6);
    wheel(cx, -10_000.0, false);
    assert!(painted(cx, &entity, id(FIRST)).is_some());
    assert_eq!(
        state(cx, FIRST).intrinsic_layouts,
        0,
        "re-entry must reuse retained measurements"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn fixed_mode_never_calls_intrinsic_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, rows(100, ListAxis::Vertical, None)?)?;
    wheel(cx, 1000.0, false);
    let row = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 50))
    });
    assert!(!row.measured);
    assert_eq!(row.intrinsic_layouts, 0);
    let work = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(work.list_measurements, 0);
    assert_eq!(work.measurement_ancestors, 0);
    assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.is_empty()));
    Ok(())
}

#[::core::prelude::v1::test]
fn measuring_overscan_above_the_viewport_keeps_the_original_anchor_fixed() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(40.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(40.0));
        }
    }
    commit(cx, &entity, ops)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(LIST), 20.0);
            assert!(
                surface
                    .renderer
                    .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-1010.0)))
            );
            cx.notify();
        });
    });
    // Viewport-first measurement makes the farther leading overscan row leave the window.
    assert_offset(cx, &entity, 1030.0);
    assert_eq!(top(cx, &entity, FIRST + 50), Some(-10.0));
    assert_eq!(top(cx, &entity, FIRST + 51), Some(30.0));
    let count = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 50))
            .intrinsic_layouts
    });
    assert!(count <= 10);
    Ok(())
}

pub(super) fn measured_text_rows() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.min_height = Some(points(40.0));
        }
    }
    ops.extend([
        text(90_000, Props::default()),
        raw(90_001, "short"),
        append(90_000, 90_001),
        append(FIRST, 90_000),
    ]);
    Ok(ops)
}

#[::core::prelude::v1::test]
fn measured_text_edits_remeasure_visible_rows_and_keep_off_window_hints() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    let state = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
    };
    wheel(cx, 10.0, false);
    let old_top = top(cx, &entity, FIRST);
    commit(
        cx,
        &entity,
        vec![Op::Text {
            id: id(90_001),
            text: "wrapped text ".repeat(80),
        }],
    )?;
    let tall = state(cx).extent;
    assert!(tall > 40.0);
    assert_eq!(
        top(cx, &entity, FIRST),
        old_top,
        "anchor inside edited row holds"
    );
    wheel(cx, 2000.0, false);
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    commit(
        cx,
        &entity,
        vec![Op::Text {
            id: id(90_001),
            text: "short".into(),
        }],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert!((state(cx).extent - tall).abs() < 1e-6);
    assert!(!state(cx).measured);
    assert_eq!(after.list_measurements, before.list_measurements);
    assert_eq!(after.child_reads, before.child_reads);
    assert!(after.measurement_ancestors - before.measurement_ancestors <= 3);
    wheel(cx, -10_000.0, false);
    assert!((state(cx).extent - 40.0).abs() < 1e-6);
    assert!(state(cx).measured);
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_paint_changes_and_compatible_moves_do_not_remeasure() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(40.0)),
                        background: Some(Color::from([255, 0, 0, 255])),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        before.list_measurements
    );
    commit(
        cx,
        &entity,
        vec![
            remove(FIRST + 1),
            Op::Insert {
                parent: id(LIST),
                child: id(FIRST + 1),
                before: id(FIRST),
            },
        ],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        before.list_measurements
    );
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert!(
        (cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
            .extent
            - 40.0)
            .abs()
            < 1e-6
    );
    let before_unhide = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        before_unhide
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_width_scale_and_inherited_font_changes_only_measure_the_window() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, measured_text_rows()?, 40.0)?;
    // Measure a distant row, then evict it so global invalidation is observable.
    wheel(cx, 2000.0, false);
    wheel(cx, -10_000.0, false);
    assert!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 50)))
            .measured
    );
    for font_size in [None, Some(NonNegative::new(30.0)?)] {
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    style: Patch::Set(
                        (Style {
                            font_size,
                            ..sized(100.0, 100.0)
                        })
                        .into(),
                    ),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        assert!((1..=3).contains(&(after.list_measurements - before.list_measurements)));
        assert_eq!(after.child_reads, before.child_reads);
        assert!(
            !cx.update(|_, cx| entity
                .read(cx)
                .renderer
                .measured_row(id(LIST), id(FIRST + 50)))
                .measured
        );
    }
    let before = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    cx.update(|window, cx| {
        window.set_scale_factor(1.25);
        entity.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    let after = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    assert!((1..=3).contains(&(after - before)));
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_native_hover_invalidates_layout_but_not_colour() -> TestResult {
    for layout_change in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = measured_text_rows()?;
        for op in &mut ops {
            if let Op::Create {
                id: node,
                kind: Kind::View(props),
            } = op
                && *node == id(FIRST)
            {
                props.hover_style = dekto_core::Overlay::new(if layout_change {
                    Style {
                        min_height: Some(points(70.0)),
                        ..Style::default()
                    }
                } else {
                    Style {
                        color: Some(Color::from([255, 0, 0, 255])),
                        ..Style::default()
                    }
                });
            }
        }
        estimated_commit(cx, &entity, ops, 40.0)?;
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        cx.simulate_mouse_move(point(px(20.0), px(20.0)), None, Modifiers::default());
        cx.run_until_parked();
        let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
        let extent = cx
            .update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
            .extent;
        assert!((extent - if layout_change { 70.0 } else { 40.0 }).abs() < 1e-6);
        assert_eq!(
            after.list_measurements - before.list_measurements,
            u64::from(layout_change)
        );
        cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::default());
        cx.run_until_parked();
        assert!(
            (cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
                .extent
                - 40.0)
                .abs()
                < 1e-6
        );
    }
    Ok(())
}

const OFF_WINDOW_ROW: u64 = FIRST + 50;
const OFF_WINDOW_LABEL: u64 = 92_000;

/// A style edit on the off-window row or its label.
struct StyleEdit {
    target: u64,
    props: PropsPatch,
    /// Whether the edit changes a layout field, so the measured row must go stale.
    layout: bool,
}

fn edit(target: u64, props: PropsPatch, layout: bool) -> StyleEdit {
    StyleEdit {
        target,
        props,
        layout,
    }
}

fn overlay(style: Style) -> Patch<dekto_core::Overlay> {
    Patch::Set(dekto_core::Overlay::new(style))
}

fn off_window_paint_only_edits() -> Result<[StyleEdit; 3], Box<dyn Error>> {
    let red = Some(Color::from([255, 0, 0, 255]));
    let half = Some(dekto_core::Opacity::new(0.5)?);
    Ok([
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(40.0)),
                        background: red,
                        border_color: red,
                        border_radius: Some(dekto_core::Corners::all(NonNegative::new(4.0)?)),
                        opacity: half,
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
            false,
        ),
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                hover_style: overlay(Style {
                    background: red,
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            false,
        ),
        edit(
            OFF_WINDOW_LABEL,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        color: red,
                        ..Style::default()
                    })
                    .into(),
                ),
                pressed_style: overlay(Style {
                    opacity: half,
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            false,
        ),
    ])
}

fn off_window_layout_edits() -> Result<[StyleEdit; 4], Box<dyn Error>> {
    Ok([
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(60.0)),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
            true,
        ),
        edit(
            OFF_WINDOW_LABEL,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        font_size: Some(NonNegative::new(30.0)?),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
            true,
        ),
        // An inactive overlay's layout edit is conservatively layout: no copy of the
        // row's activity at measurement time is kept to prove it harmless.
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                hover_style: overlay(Style {
                    min_height: Some(points(70.0)),
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            true,
        ),
        edit(
            OFF_WINDOW_ROW,
            PropsPatch {
                focus_style: overlay(Style {
                    padding: Some(dekto_core::Edges::from([NonNegative::new(4.0)?; 4])),
                    ..Style::default()
                }),
                ..PropsPatch::default()
            },
            true,
        ),
    ])
}

/// Core's `layout_style` flag, not a remembered copy of each measured node's style,
/// decides whether a style or overlay edit inside an off-window measured row makes the
/// row stale, on the row and on its descendants alike.
#[::core::prelude::v1::test]
fn off_window_measured_rows_go_stale_only_for_layout_style_edits() -> TestResult {
    for StyleEdit {
        target,
        props,
        layout,
    } in off_window_paint_only_edits()?
        .into_iter()
        .chain(off_window_layout_edits()?)
    {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = measured_text_rows()?;
        ops.extend([
            text(OFF_WINDOW_LABEL, Props::default()),
            raw(OFF_WINDOW_LABEL + 1, "label"),
            append(OFF_WINDOW_LABEL, OFF_WINDOW_LABEL + 1),
            append(OFF_WINDOW_ROW, OFF_WINDOW_LABEL),
        ]);
        estimated_commit(cx, &entity, ops, 40.0)?;
        let measured = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| {
                entity
                    .read(cx)
                    .renderer
                    .measured_row(id(LIST), id(OFF_WINDOW_ROW))
            })
            .measured
        };
        // Measure the row, then scroll it out of the window and evict its derived state.
        wheel(cx, 2000.0, false);
        wheel(cx, -10_000.0, false);
        assert!(painted(cx, &entity, id(OFF_WINDOW_ROW)).is_none());
        assert!(measured(cx));
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(target),
                props,
            }],
        )?;
        assert_eq!(measured(cx), !layout, "target {target}, layout {layout}");
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_nested_lists_own_independent_invalidations() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = measured_text_rows()?;
    ops.extend([
        view(
            91_000,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: (sized(150.0, 40.0)).into(),
                ..Props::default()
            },
        ),
        view(91_001, Props::default()),
        text(91_002, Props::default()),
        raw(91_003, "nested"),
        append(91_002, 91_003),
        append(91_001, 91_002),
        append(91_000, 91_001),
        append(FIRST, 91_000),
    ]);
    estimated_commit(cx, &entity, ops, 40.0)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(91_000), 20.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    let before = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    commit(
        cx,
        &entity,
        vec![Op::Text {
            id: id(91_003),
            text: "nested wrapped text ".repeat(20),
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements
            - before,
        1
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)))
            .intrinsic_layouts,
        0
    );
    let before = cx
        .update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        min_height: Some(points(150.0)),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements
            - before,
        1
    );
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measured_row(id(91_000), id(91_001)))
            .intrinsic_layouts,
        0
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_batch_edits_deduplicate_shared_core_ancestry() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = measured_text_rows()?;
    ops.extend([raw(90_004, "second"), append(90_000, 90_004)]);
    estimated_commit(cx, &entity, ops, 40.0)?;
    wheel(cx, 2000.0, false);
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    commit(
        cx,
        &entity,
        vec![
            Op::Text {
                id: id(90_001),
                text: "first edit".into(),
            },
            Op::Text {
                id: id(90_004),
                text: "second edit".into(),
            },
        ],
    )?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(
        after.measurement_ancestors - before.measurement_ancestors,
        4
    );
    assert_eq!(after.child_reads, before.child_reads);
    assert_eq!(after.list_measurements, before.list_measurements);
    Ok(())
}

#[::core::prelude::v1::test]
fn measured_rehover_defers_a_second_compute_to_the_next_native_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.simulate_mouse_move(point(px(20.0), px(20.0)), None, Modifiers::default());
    let mut ops = measured_text_rows()?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(FIRST)
        {
            props.hover_style = dekto_core::Overlay::new(Style {
                min_height: Some(points(70.0)),
                ..Style::default()
            });
        }
    }
    estimated_commit(cx, &entity, ops, 40.0)?;
    let first = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    assert!(
        !first.measured,
        "rehover leaves an already measured row stale until next frame"
    );
    assert!((first.extent - 40.0).abs() < 1e-6);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    let next = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    assert!(next.measured);
    assert!((next.extent - 70.0).abs() < 1e-6);
    Ok(())
}

fn tiny_measured_rows(count: u64, extent: f64) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = rows(count, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(extent));
        }
    }
    Ok(ops)
}

#[::core::prelude::v1::test]
fn dense_measured_window_admits_512_and_continues_only_until_ready() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(50_000, 1.0)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list = Some(config(ListAxis::Vertical, 1.0, Some(1000.0))?);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    for frame in 0..16 {
        let work = cx.update(|_, cx| entity.read(cx).renderer.row_work());
        assert_eq!(work.rows.len(), 32, "frame {frame}");
        assert_eq!(work.admitted, 512);
        assert!(painted(cx, &entity, id(FIRST + 512)).is_none());
        assert_eq!(
            cx.update(gpui::Window::simulate_next_frame),
            usize::from(frame < 15)
        );
        cx.run_until_parked();
    }
    assert!(cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measured_row(id(LIST), id(FIRST + 511))
            .measured
    }));
    assert!(cx.update(|_, cx| entity.read(cx).renderer.counters().list_rows) < 20_000);
    Ok(())
}

/// A bad estimate (1pt for 25pt rows) changes an extent with every measurement, so
/// each one recomputes the window's candidate order. Every order, ranked from a full
/// admission or walked out from the viewport, queries the index once per row it
/// considers plus a constant, not once per comparison or cursor step.
#[::core::prelude::v1::test]
fn candidate_orders_query_the_index_once_per_considered_row() -> TestResult {
    const PER_ORDER: usize = 12;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(20_000, 25.0)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list = Some(config(ListAxis::Vertical, 1.0, Some(1000.0))?);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    let (mut full, mut partial) = (0, 0);
    for frame in 0..24 {
        if frame == 8 {
            wheel(cx, 9_000.0, false);
        } else if cx.update(gpui::Window::simulate_next_frame) == 0 && frame > 8 {
            break;
        }
        cx.run_until_parked();
        let work = cx.update(|_, cx| entity.read(cx).renderer.candidate_order_work());
        assert!(
            work.prefix_walks <= work.rows + PER_ORDER * work.orders,
            "frame {frame}: {work:?}"
        );
        full += work.full;
        partial += work.orders - work.full;
    }
    assert!(full > 0, "a dense window filled admission");
    assert!(
        partial > 0,
        "a measured window was walked from the viewport"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn huge_measured_jump_and_evicted_reconstruction_share_the_frame_limit() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, tiny_measured_rows(50_000, 1.0)?, 1.0)?;
    wheel(cx, 25_000.0, false);
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations.len(), 32);
    assert_eq!(computations.first(), Some(&id(FIRST + 25_000)));
    assert!(computations.iter().all(|row| row.get() >= FIRST + 25_000));
    assert_offset(cx, &entity, 25_000.0);
    for _ in 0..4 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
        assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()) <= 32);
        assert_offset(cx, &entity, 25_000.0);
    }
    wheel(cx, -25_000.0, false);
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations.len(), 32, "definite re-entry costs tokens too");
    assert!(painted(cx, &entity, id(FIRST + 90)).is_none());
    Ok(())
}

#[::core::prelude::v1::test]
fn two_measured_lists_and_a_nested_list_share_tokens_and_rotate() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(1000, 1.0)?;
    for list in [100_000, 200_000] {
        ops.extend([
            view(
                list,
                Props {
                    list: Some(config(ListAxis::Vertical, 1.0, Some(0.0))?),
                    style: Style {
                        shrink: Some(NonNegative::new(0.0)?),
                        ..sized(100.0, 100.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(if list == 200_000 { FIRST } else { 0 }, list),
        ]);
        for row in 0..1000 {
            let row_id = list + 1 + row;
            ops.extend([
                view(
                    row_id,
                    Props {
                        style: (sized(100.0, 1.0)).into(),
                        ..Props::default()
                    },
                ),
                append(list, row_id),
            ]);
        }
    }
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(ops), cx)?;
            for list in [LIST, 100_000, 200_000] {
                surface.renderer.estimate_list(id(list), 1.0);
            }
            cx.notify();
            Ok(())
        })
    })?;
    cx.run_until_parked();
    let first = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(first.len(), 32);
    assert!(first.contains(&id(FIRST)));
    assert!(first.contains(&id(100_001)));
    assert!(
        first.contains(&id(200_001)),
        "nested anchor gets priority over outer visible work"
    );
    cx.update(gpui::Window::simulate_next_frame);
    cx.run_until_parked();
    let second = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(second.len(), 32);
    // Each later frame hands the bulk of the visible work to another viewport. The
    // rotation is keyed on the frames the surface has drawn, so which viewport a given
    // frame starts with depends on how many frames came before this commit; only the
    // change from one frame to the next is fixed.
    let list = |rows: &[NodeId]| rows.first().map(|row| row.get() / 1000);
    let mut previous = list(&second);
    // Rotation eventually gives the nested viewport the bulk of the visible work.
    let mut nested_progress = false;
    for _ in 0..4 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
        let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
        assert!(computations.len() <= 32);
        assert_ne!(list(&computations), previous);
        previous = list(&computations);
        nested_progress |= computations
            .iter()
            .any(|row| (200_002..201_001).contains(&row.get()));
    }
    assert!(nested_progress);
    Ok(())
}

#[::core::prelude::v1::test]
fn focus_destination_precedes_anchor_and_other_visible_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| -> TestResult {
            surface.apply(batch(tiny_measured_rows(1000, 1.0)?), cx)?;
            surface.renderer.estimate_list(id(LIST), 1.0);
            surface.renderer.budget_focus(&surface.tree, id(FIRST + 90));
            cx.notify();
            Ok(())
        })
    })?;
    cx.run_until_parked();
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations.len(), 32);
    assert_eq!(computations.first(), Some(&id(FIRST + 90)));
    assert_eq!(computations.get(1), Some(&id(FIRST)));
    Ok(())
}

#[::core::prelude::v1::test]
fn microscopic_placeholders_have_no_press_targets_and_zero_runs_seek_to_the_end() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, tiny_measured_rows(50_000, 0.001)?, 0.001)?;
    let work = cx.update(|_, cx| entity.read(cx).renderer.row_work());
    assert_eq!(work.rows.len(), 32);
    assert_eq!(work.admitted, 512);
    assert!(painted(cx, &entity, id(FIRST + 1000)).is_none());
    cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let position = point(px(50.0), px(10.0));
            surface.renderer.press(&surface.tree, position);
            assert!(surface.renderer.pressed().is_empty());
            assert!(
                surface
                    .renderer
                    .release(&surface.tree, position, true)
                    .target
                    .is_none()
            );
        });
    });
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface
                .renderer
                .zero_row_hints(id(LIST), (0..49_999).map(|row| id(FIRST + row)));
            cx.notify();
        });
    });
    cx.run_until_parked();
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(computations, vec![id(FIRST + 49_999)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn hidden_and_zero_cross_viewports_stop_measurement_continuations() -> TestResult {
    for hidden in [true, false] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        estimated_commit(cx, &entity, tiny_measured_rows(1000, 1.0)?, 1.0)?;
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: if hidden {
                    PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    }
                } else {
                    PropsPatch {
                        style: Patch::Set((sized(0.0, 100.0)).into()),
                        ..PropsPatch::default()
                    }
                },
            }],
        )?;
        assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.is_empty()));
        // A callback already queued by the preceding visible frame can still arrive.
        assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
        cx.run_until_parked();
        assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn stale_children_become_placeholders_until_the_new_signature_is_ready() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, tiny_measured_rows(100, 1.0)?, 1.0)?;
    for _ in 0..3 {
        cx.update(gpui::Window::simulate_next_frame);
        cx.run_until_parked();
    }
    assert!(painted(cx, &entity, id(FIRST + 90)).is_some());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set((sized(150.0, 100.0)).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()),
        32
    );
    assert!(painted(cx, &entity, id(FIRST + 90)).is_none());
    cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let position = point(px(50.0), px(90.5));
            surface.renderer.press(&surface.tree, position);
            assert!(surface.renderer.pressed().is_empty());
            assert!(
                surface
                    .renderer
                    .release(&surface.tree, position, true)
                    .target
                    .is_none()
            );
        });
    });
    Ok(())
}

/// The far reveal target of the pending-focus tests.
const TARGET: u64 = FIRST + 500;

const RING: [u8; 4] = [255, 0, 0, 255];

/// 1000 rows that measure 1 point under a 2-point estimate, except `TARGET`, which
/// measures 40. Every row draws a red focus ring while it is keyboard-focused.
fn reveal_rows() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = tiny_measured_rows(1000, 1.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.focus_style = dekto_core::Overlay::new(Style {
                background: Some(Color::from(RING)),
                ..Style::default()
            });
            if *node == id(TARGET) {
                props.style.height = Some(points(40.0));
            }
        }
    }
    Ok(ops)
}

/// Whether the latest scene holds any focus-ring quad.
fn ring_painted(cx: &mut gpui::VisualTestContext) -> bool {
    cx.update(|window, _| {
        window.painted_quads().iter().any(|quad| {
            quad.background.as_solid().is_some_and(|colour| {
                let rgba = gpui::Rgba::from(colour);
                rgba.r > 0.99 && rgba.g < 0.01 && rgba.b < 0.01 && rgba.a > 0.99
            })
        })
    })
}

/// Whether any row has a hit region at `y` in the latest frame.
fn row_hit(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, y: f32) -> bool {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .hit_regions_at(point(px(50.0), px(y)))
            .iter()
            .any(|node| node.get() >= FIRST)
    })
}

/// Presses and releases at `y`, returning whether anything took the press.
fn press_hits(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, y: f32) -> bool {
    cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let position = point(px(50.0), px(y));
            surface.renderer.press(&surface.tree, position);
            let pressed = !surface.renderer.pressed().is_empty();
            let released = surface
                .renderer
                .release(&surface.tree, position, true)
                .target
                .is_some();
            pressed || released
        })
    })
}

/// Spends the first frame's 32 tokens on the top rows, then focuses `TARGET` in a
/// retry of that frame, as a paint-time rehover that changed layout runs it. The
/// target's row cannot get a token, so its reveal stays pending.
fn pending_reveal(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> TestResult {
    pending_reveal_after(cx, entity, reveal_rows()?)
}

/// `pending_reveal` over the mount `ops`, which extend `reveal_rows`.
fn pending_reveal_after(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    ops: Vec<Op>,
) -> TestResult {
    estimated_commit(cx, entity, ops, 2.0)?;
    let spent = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(spent.len(), 32);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, id(TARGET));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows),
        spent,
        "a retry neither resets nor replaces the frame's tokens"
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
        Reveal::pending(id(TARGET))
    );
    // Index arithmetic already aligned the estimated row's end: 32 measured rows of 1
    // point and 468 estimated rows of 2 put it at 968..970 in a 100-point viewport.
    assert_offset(cx, entity, 870.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn pending_focus_reveal_is_a_placeholder_until_a_later_frame_reveals_and_holds_it() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    pending_reveal(cx, &entity)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.focus_state()),
        FocusState::shown(id(TARGET)),
        "focus itself moved at once"
    );
    assert!(painted(cx, &entity, id(TARGET)).is_none());
    assert!(
        !ring_painted(cx),
        "a pending placeholder draws no focus ring"
    );
    assert!(!row_hit(cx, &entity, 99.0), "nor has a hit target");

    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    let computations = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert!(
        computations.len() <= 32,
        "the reveal pass shares the frame's tokens"
    );
    assert_eq!(computations.first(), Some(&id(TARGET)));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
        Reveal::held(id(TARGET))
    );
    let bounds = painted(cx, &entity, id(TARGET)).ok_or("revealed row missing")?;
    // It was below the viewport, so its measured box is aligned to the viewport's end.
    assert_eq!((bounds.top(), bounds.bottom()), (px(60.0), px(100.0)));
    assert!(ring_painted(cx));
    assert!(row_hit(cx, &entity, 80.0));

    // Rows above it keep shrinking from their estimate; the revealed row holds still.
    let mut settled = false;
    for _ in 0..16 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            settled = true;
            break;
        }
        cx.run_until_parked();
        assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()) <= 32);
        assert_eq!(top(cx, &entity, TARGET), Some(60.0));
    }
    assert!(settled, "continuations stop once the window is ready");
    assert_eq!(top(cx, &entity, TARGET), Some(60.0));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
        Reveal::IDLE
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn newer_navigation_cancels_an_obsolete_pending_reveal() -> TestResult {
    use crate::retained::a11y::AccessibilityAction;
    for navigation in ["wheel", "scroll into view", "tab", "press"] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        pending_reveal(cx, &entity)?;
        let expected_focus = match navigation {
            "wheel" => {
                wheel(cx, -800.0, false);
                Some(TARGET)
            }
            "press" => {
                // The placeholder takes no press; focus stays while its pending reveal cancels.
                assert!(!press_hits(cx, &entity, 99.0));
                cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
                cx.run_until_parked();
                Some(TARGET)
            }
            "scroll into view" => {
                assert!(cx.update(|_, cx| {
                    entity.update(cx, |surface, cx| {
                        cx.notify();
                        surface.renderer.accessibility_action(
                            &mut surface.tree,
                            id(FIRST + 10),
                            AccessibilityAction::ScrollIntoView,
                        )
                    })
                }));
                cx.run_until_parked();
                Some(TARGET)
            }
            _ => {
                assert_eq!(tab(cx, &entity), vec![id(TARGET + 1)]);
                cx.run_until_parked();
                Some(TARGET + 1)
            }
        };
        for _ in 0..16 {
            if cx.update(gpui::Window::simulate_next_frame) == 0 {
                break;
            }
            cx.run_until_parked();
        }
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.focus_state()),
            expected_focus.map_or(FocusState::default(), |row| FocusState::shown(id(row))),
            "{navigation}: focus stays as the focus model says"
        );
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.reveal_state()),
            Reveal::IDLE,
            "{navigation}"
        );
        match navigation {
            "wheel" => {
                // The user's position stands; the old reveal never snaps back.
                assert!(painted(cx, &entity, id(TARGET)).is_none());
                assert!(anchored_offset(cx, &entity) < 200.0);
            }
            "press" => {
                assert!(
                    painted(cx, &entity, id(TARGET)).is_some(),
                    "now measured in place"
                );
                assert!(ring_painted(cx));
            }
            "scroll into view" => {
                assert!(painted(cx, &entity, id(TARGET)).is_none());
                assert_eq!(top(cx, &entity, FIRST + 10), Some(0.0));
            }
            _ => {
                assert!(painted(cx, &entity, id(TARGET + 1)).is_some());
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_focused_row_that_turns_stale_draws_no_ring_until_it_is_ready_again() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(100, 1.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.focus_style = dekto_core::Overlay::new(Style {
                background: Some(Color::from(RING)),
                ..Style::default()
            });
        }
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, id(FIRST + 90));
            cx.notify();
        });
    });
    cx.run_until_parked();
    while cx.update(gpui::Window::simulate_next_frame) != 0 {
        cx.run_until_parked();
    }
    assert!(painted(cx, &entity, id(FIRST + 90)).is_some());
    assert!(ring_painted(cx));
    // A new cross size makes every row stale; 32 tokens do not reach row 90.
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set((sized(150.0, 100.0)).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()),
        32
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.focus_state()),
        FocusState::shown(id(FIRST + 90))
    );
    assert!(painted(cx, &entity, id(FIRST + 90)).is_none());
    assert!(
        !ring_painted(cx),
        "a stale placeholder keeps no old focus ring"
    );
    assert!(!row_hit(cx, &entity, 90.5));
    while cx.update(gpui::Window::simulate_next_frame) != 0 {
        cx.run_until_parked();
    }
    assert!(painted(cx, &entity, id(FIRST + 90)).is_some());
    assert!(ring_painted(cx));
    Ok(())
}

const IMAGE: u64 = 90_000;

/// 100 rows of at least 20 points; `row` holds an unsized Image that is not ready.
fn image_rows(row: u64) -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = tiny_measured_rows(100, 20.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = None;
            props.style.min_height = Some(points(20.0));
            props.style.align = Some(dekto_core::Align::Start);
        }
    }
    ops.extend([image_create()?, append(row, IMAGE)]);
    Ok(ops)
}

/// Creates `IMAGE`, unsized and not ready.
fn image_create() -> Result<Op, Box<dyn Error>> {
    Ok(Op::Create {
        id: id(IMAGE),
        kind: Kind::Image(Box::new(dekto_core::ImageProps {
            props: Props::default(),
            source: std::sync::Arc::new(dekto_core::ImageRequest {
                request: dekto_core::ImageRequestId::new(1)?,
                value: dekto_core::ImageSource::Bundle("unused.png".into()),
            }),
            resize_mode: dekto_core::ResizeMode::Contain,
            load_start: false,
            load: false,
            error: false,
        })),
    })
}

/// Completes `IMAGE` with a 10 by 50 bitmap, as a finished load does.
fn image_ready(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> TestResult {
    let ready = crate::retained::image::ReadyImage::from_bgra(10, 50, vec![255; 2000])?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            assert!(surface.renderer.set_ready_image(id(IMAGE), ready));
            cx.notify();
        });
    });
    cx.run_until_parked();
    Ok(())
}

fn settle(cx: &mut gpui::VisualTestContext) {
    for _ in 0..16 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return;
        }
        cx.run_until_parked();
    }
}

#[::core::prelude::v1::test]
fn image_readiness_remeasures_its_row_and_moves_only_following_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, image_rows(FIRST + 12)?, 20.0)?;
    settle(cx);
    wheel(cx, 205.0, false);
    settle(cx);
    let extent = |cx: &mut gpui::VisualTestContext, row| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
    };
    assert!((extent(cx, FIRST + 12).extent - 20.0).abs() < 1e-6);
    assert_eq!(top(cx, &entity, FIRST + 10), Some(-5.0));
    assert_eq!(top(cx, &entity, FIRST + 13), Some(55.0));
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    image_ready(cx, &entity)?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(after.list_measurements - before.list_measurements, 1);
    assert_eq!(after.child_reads, before.child_reads);
    assert!((extent(cx, FIRST + 12).extent - 50.0).abs() < 1e-6);
    assert_eq!(top(cx, &entity, FIRST + 13), Some(85.0));
    // The anchor row above the image keeps its screen position.
    assert_eq!(top(cx, &entity, FIRST + 10), Some(-5.0));
    assert_offset(cx, &entity, 205.0);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_culled_image_that_becomes_ready_makes_its_row_stale_until_it_reenters() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, image_rows(FIRST + 60)?, 20.0)?;
    wheel(cx, 1200.0, false);
    settle(cx);
    wheel(cx, -10_000.0, false);
    settle(cx);
    let extent = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .measured_row(id(LIST), id(FIRST + 60))
        })
    };
    assert!(extent(cx).measured, "measured while it was in view");
    assert!(painted(cx, &entity, id(IMAGE)).is_none());
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    image_ready(cx, &entity)?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert_eq!(after.list_measurements, before.list_measurements);
    let stale = extent(cx);
    assert!(!stale.measured, "its old measurement is stale");
    assert!((stale.extent - 20.0).abs() < 1e-6, "and kept as the hint");
    wheel(cx, 1200.0, false);
    settle(cx);
    assert!((extent(cx).extent - 50.0).abs() < 1e-6);
    assert!(extent(cx).measured);
    Ok(())
}

#[::core::prelude::v1::test]
fn fixed_list_image_readiness_keeps_extents_and_does_no_measurement_work() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, image_rows(FIRST + 2)?)?;
    assert_eq!(top(cx, &entity, FIRST + 3), Some(60.0));
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    image_ready(cx, &entity)?;
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert!(painted(cx, &entity, id(IMAGE)).is_some());
    assert_eq!(top(cx, &entity, FIRST + 3), Some(60.0));
    assert_eq!(after.list_measurements, before.list_measurements);
    assert_eq!(after.measurement_ancestors, before.measurement_ancestors);
    Ok(())
}

/// Draws frames until none is requested, at most `limit`; returns how many were drawn.
fn frames_until_idle(cx: &mut gpui::VisualTestContext, limit: usize) -> usize {
    for drawn in 0..limit {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            return drawn;
        }
        cx.run_until_parked();
    }
    limit
}

/// Focuses `target` before the next frame as Tab does, and draws that frame.
fn focus_now(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>, target: u64) {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, id(target));
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
}

fn reveal_state(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Reveal {
    cx.update(|_, cx| entity.read(cx).renderer.reveal_state())
}

fn focus_state(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> FocusState {
    cx.update(|_, cx| entity.read(cx).renderer.focus_state())
}

#[::core::prelude::v1::test]
fn a_pending_reveal_without_a_cross_extent_stops_requesting_frames() -> TestResult {
    const INNER: u64 = 91_000;
    const INNER_ROW: u64 = 91_001;
    for nested in [false, true] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut ops = tiny_measured_rows(100, 1.0)?;
        if nested {
            // An inner estimated list with no width inside an outer estimated row.
            for op in &mut ops {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                    && *node == id(FIRST + 50)
                {
                    props.style.height = None;
                }
            }
            ops.extend([
                view(
                    INNER,
                    Props {
                        list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                        style: (sized(0.0, 30.0)).into(),
                        ..Props::default()
                    },
                ),
                append(FIRST + 50, INNER),
                view(
                    INNER_ROW,
                    Props {
                        focusable: true,
                        style: (sized(10.0, 5.0)).into(),
                        ..Props::default()
                    },
                ),
                append(INNER, INNER_ROW),
            ]);
        }
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| -> TestResult {
                surface.apply(batch(ops), cx)?;
                surface.renderer.estimate_list(id(LIST), 1.0);
                if nested {
                    surface.renderer.estimate_list(id(INNER), 20.0);
                } else {
                    surface.apply(
                        batch(vec![Op::Patch {
                            id: id(LIST),
                            props: PropsPatch {
                                style: Patch::Set((sized(0.0, 100.0)).into()),
                                ..PropsPatch::default()
                            },
                        }]),
                        cx,
                    )?;
                }
                Ok(())
            })
        })?;
        cx.run_until_parked();
        frames_until_idle(cx, 8);
        let target = if nested { INNER_ROW } else { FIRST + 50 };
        focus_now(cx, &entity, target);
        // Without the cross-extent rule this requested a frame on every frame.
        assert!(frames_until_idle(cx, 64) <= 2, "nested {nested}");
        assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
        assert_eq!(
            reveal_state(cx, &entity),
            Reveal::IDLE,
            "nested {nested}: an unreachable reveal is dropped, as for an empty viewport"
        );
        assert_eq!(
            focus_state(cx, &entity),
            FocusState::shown(id(target)),
            "nested {nested}: focus itself stays"
        );
        assert!(painted(cx, &entity, id(target)).is_none());
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn rejected_and_admission_limited_reveal_targets_settle_and_stop() -> TestResult {
    const BAD: u64 = FIRST + 50;
    const FAR: u64 = FIRST + 20_000;
    // Rejected: two cap-height children make the row's intrinsic extent invalid.
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(100, 1.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(BAD)
        {
            props.style.height = None;
        }
    }
    for child in [91_000, 91_001] {
        ops.extend([
            view(child, styled(sized(10.0, dekto_core::MAX_MAGNITUDE))),
            append(BAD, child),
        ]);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    frames_until_idle(cx, 8);
    let measurements = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    focus_now(cx, &entity, BAD);
    // The rejected row keeps its validated signature, so it is placed at its kept
    // hint on the next frame instead of being remeasured: not a never-ready target.
    assert!(frames_until_idle(cx, 64) <= 2);
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    let bounds = painted(cx, &entity, id(BAD)).ok_or("rejected row placed at its hint")?;
    assert_eq!(bounds.size.height, px(1.0));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
            .list_measurements,
        measurements.list_measurements,
        "it was measured and rejected before the reveal and is not measured again"
    );

    // Admission: the first frame admits 512 dense rows; a reveal in a retry of that
    // frame finds the list's admission full, so it waits one fresh frame.
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(50_000, 1.0)?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        props.list = Some(config(ListAxis::Vertical, 1.0, Some(1000.0))?);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().admitted),
        512
    );
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, id(FAR));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(FAR)));
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.first().copied()),
        Some(id(FAR)),
        "the fresh frame admits the destination first"
    );
    assert!(painted(cx, &entity, id(FAR)).is_some());
    assert!(
        frames_until_idle(cx, 64) < 64,
        "the dense window still settles"
    );
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    Ok(())
}

/// A mount batch, its list identities outermost first, and the reveal target.
struct NestedLists {
    ops: Vec<Op>,
    lists: Vec<u64>,
    target: u64,
}

/// `depth` estimated lists nested through one auto-sized row each; the innermost
/// holds ten one-point focusable rows, the last of which is the target.
fn nested_lists(depth: u64) -> Result<NestedLists, Box<dyn Error>> {
    const LISTS: u64 = 100_000;
    const LEAVES: u64 = 120_000;
    let mut ops = Vec::new();
    let mut lists = Vec::new();
    let mut parent = 0;
    for level in 0..depth {
        // Identities are created in increasing order: list, then its row.
        let list = LISTS + 2 * level;
        let row = list + 1;
        lists.push(list);
        ops.extend([
            view(
                list,
                Props {
                    list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                    style: (sized(200.0, 100.0)).into(),
                    ..Props::default()
                },
            ),
            append(parent, list),
        ]);
        if level + 1 < depth {
            ops.extend([view(row, Props::default()), append(list, row)]);
            parent = row;
        } else {
            for leaf in 0..10 {
                ops.extend([
                    view(
                        LEAVES + leaf,
                        Props {
                            focusable: true,
                            style: (sized(10.0, 1.0)).into(),
                            ..Props::default()
                        },
                    ),
                    append(list, LEAVES + leaf),
                ]);
            }
        }
    }
    Ok(NestedLists {
        ops,
        lists,
        target: LEAVES + 9,
    })
}

#[::core::prelude::v1::test]
fn nested_pending_reveals_converge_within_the_shared_budget() -> TestResult {
    for depth in [2, 40] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let NestedLists { ops, lists, target } = nested_lists(depth)?;
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| -> TestResult {
                surface.apply(batch(ops), cx)?;
                for &list in &lists {
                    surface.renderer.estimate_list(id(list), 50.0);
                }
                surface.renderer.budget_focus(&surface.tree, id(target));
                surface.renderer.focus_events();
                cx.notify();
                Ok(())
            })
        })?;
        cx.run_until_parked();
        let first = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
        assert!(first.len() <= 32);
        // One row per level plus the target's: deeper than one frame's tokens stays
        // pending; two levels are ready in the first frame.
        let pending = depth > 31;
        assert_eq!(
            reveal_state(cx, &entity).pending.is_some(),
            pending,
            "depth {depth}"
        );
        let mut frames = 0;
        while cx.update(gpui::Window::simulate_next_frame) != 0 {
            cx.run_until_parked();
            frames += 1;
            assert!(cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()) <= 32);
            assert!(frames < 16, "depth {depth}: continuations terminate");
        }
        assert_eq!(reveal_state(cx, &entity), Reveal::IDLE, "depth {depth}");
        assert!(painted(cx, &entity, id(target)).is_some(), "depth {depth}");
        assert_eq!(focus_state(cx, &entity), FocusState::shown(id(target)));
    }
    Ok(())
}

/// A fixed second list below the first.
const SECOND: u64 = 95_000;

/// `pending_reveal` with an empty fixed list `SECOND` below `LIST`.
fn pending_reveal_with_second_list(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> TestResult {
    let mut ops = reveal_rows()?;
    ops.extend([
        view(
            SECOND,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: (list_style()).into(),
                ..Props::default()
            },
        ),
        append(0, SECOND),
    ]);
    pending_reveal_after(cx, entity, ops)
}

#[::core::prelude::v1::test]
fn commits_during_a_pending_reveal_keep_or_drop_it_as_the_focus_model_says() -> TestResult {
    for edit in [
        "insert above",
        "delete above",
        "hide target",
        "remove target",
        "move to another list",
        "remove list mode",
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        pending_reveal_with_second_list(cx, &entity)?;
        let ops = match edit {
            "insert above" => insert_rows(96_000, 40, FIRST + 10),
            "delete above" => (FIRST + 10..FIRST + 60).map(remove).collect(),
            "hide target" => vec![hide(TARGET, true)],
            "remove target" => vec![remove(TARGET)],
            "move to another list" => vec![remove(TARGET), append(SECOND, TARGET)],
            _ => vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: boxed_list_patch(Patch::Reset),
                    ..PropsPatch::default()
                },
            }],
        };
        commit(cx, &entity, ops)?;
        assert!(frames_until_idle(cx, 32) < 32, "{edit}: continuations stop");
        assert_eq!(reveal_state(cx, &entity), Reveal::IDLE, "{edit}");
        let kept = !matches!(edit, "hide target" | "remove target");
        assert_eq!(
            focus_state(cx, &entity),
            if kept {
                FocusState::shown(id(TARGET))
            } else {
                FocusState::default()
            },
            "{edit}"
        );
        let bounds = painted(cx, &entity, id(TARGET));
        match edit {
            "insert above" | "delete above" => {
                let bounds = bounds.ok_or("revealed after the commit")?;
                assert!(
                    bounds.top() >= px(0.0) && bounds.bottom() <= px(100.0),
                    "{edit}"
                );
            }
            "move to another list" => {
                let bounds = bounds.ok_or("revealed in the second list")?;
                assert!(bounds.top() >= px(100.0) && bounds.bottom() <= px(200.0));
            }
            "remove list mode" => assert!(bounds.is_some(), "an ordinary child lays out"),
            _ => assert!(bounds.is_none(), "{edit}"),
        }
    }
    Ok(())
}

/// The first painted row of `rows` that straddles the viewport top, with its top.
fn leading_row(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    rows: impl Iterator<Item = u64>,
) -> Option<(u64, f32)> {
    rows.filter_map(|row| painted(cx, entity, id(row)).map(|bounds| (row, bounds)))
        .find(|(_, bounds)| bounds.top() <= px(0.0) && bounds.bottom() > px(0.0))
        .map(|(row, bounds)| (row, f32::from(bounds.top())))
}

#[::core::prelude::v1::test]
fn a_commit_during_a_held_reveal_restores_the_leading_anchor_and_ends_the_hold() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    pending_reveal(cx, &entity)?;
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 1);
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::held(id(TARGET)));
    assert_eq!(top(cx, &entity, TARGET), Some(60.0));
    // Unmeasured rows inserted between the leading row and the held row, and a
    // deletion far above.
    let mut ops = insert_rows(96_000, 30, TARGET - 5);
    ops.push(remove(FIRST + 1));
    commit(cx, &entity, ops)?;
    assert_eq!(
        reveal_state(cx, &entity),
        Reveal::IDLE,
        "the commit's keyed anchor supersedes the hold"
    );
    let (leading, screen) =
        leading_row(cx, &entity, FIRST + 300..TARGET).ok_or("a leading row is painted")?;
    // Without the rule the held row stayed put while the visible rows above it slid
    // down by every correction (59, 81, 99 for one of them).
    for _ in 0..32 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            break;
        }
        cx.run_until_parked();
        assert_eq!(top(cx, &entity, leading), Some(screen), "row {leading}");
    }
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    assert_eq!(top(cx, &entity, leading), Some(screen));
    Ok(())
}

/// One navigation input, delivered to the renderer without drawing a frame.
#[derive(Clone, Copy, Debug)]
enum Navigation {
    Wheel,
    Tab,
    ScrollIntoView,
    Press,
}

/// Delivers `inputs` in order inside one update, so no frame runs between them, and
/// schedules the next frame.
fn navigate(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    inputs: &[Navigation],
) {
    use crate::retained::a11y::AccessibilityAction;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            for &input in inputs {
                match input {
                    Navigation::Wheel => assert!(
                        surface
                            .renderer
                            .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(800.0)))
                    ),
                    Navigation::Tab => {
                        surface.renderer.key(
                            &mut surface.tree,
                            "tab",
                            dekto_core::Modifiers::default(),
                            true,
                            false,
                        );
                    }
                    Navigation::ScrollIntoView => assert!(surface.renderer.accessibility_action(
                        &mut surface.tree,
                        id(FIRST + 10),
                        AccessibilityAction::ScrollIntoView,
                    )),
                    Navigation::Press => {
                        // The placeholder takes no press; pressing nothing clears focus.
                        let position = point(px(50.0), px(99.0));
                        surface.renderer.press(&surface.tree, position);
                        assert!(surface.renderer.pressed().is_empty());
                        surface.renderer.release(&surface.tree, position, true);
                    }
                }
            }
            surface.renderer.focus_events();
            cx.notify();
        });
    });
}

#[::core::prelude::v1::test]
fn navigation_between_two_frames_resolves_in_arrival_order() -> TestResult {
    use Navigation::{Press, ScrollIntoView, Tab, Wheel};
    for inputs in [
        [Wheel, Tab],
        [Tab, Wheel],
        [ScrollIntoView, Press],
        [Press, ScrollIntoView],
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        pending_reveal(cx, &entity)?;
        navigate(cx, &entity, &inputs);
        cx.run_until_parked();
        assert!(frames_until_idle(cx, 32) < 32);
        assert_eq!(reveal_state(cx, &entity), Reveal::IDLE, "{inputs:?}");
        match inputs {
            [Wheel, Tab] => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET + 1)));
                assert!(
                    painted(cx, &entity, id(TARGET + 1)).is_some(),
                    "the later Tab wins"
                );
            }
            [Tab, Wheel] => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET + 1)));
                assert!(
                    painted(cx, &entity, id(TARGET + 1)).is_none(),
                    "the later wheel wins"
                );
                assert!(anchored_offset(cx, &entity) < 200.0);
            }
            [ScrollIntoView, Press] => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET)));
                assert!(
                    painted(cx, &entity, id(FIRST + 10)).is_none(),
                    "the later press wins"
                );
            }
            _ => {
                assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET)));
                assert_eq!(
                    top(cx, &entity, FIRST + 10),
                    Some(0.0),
                    "the later action wins"
                );
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn a_wheel_that_moves_nothing_at_a_boundary_keeps_the_pending_reveal() -> TestResult {
    // Decision: only input that moves an offset is newer navigation. A wheel past the
    // end moves nothing the user can see, so the pending reveal still completes.
    const LAST: u64 = FIRST + 999;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, reveal_rows()?, 2.0)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, id(LAST));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(LAST)));
    let moved = cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            surface
                .renderer
                .scroll(point(px(50.0), px(50.0)), point(px(0.0), px(-50.0)))
        })
    });
    assert!(!moved, "the list is already at its end");
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(LAST)));
    cx.run_until_parked();
    frames_until_idle(cx, 32);
    let bounds = painted(cx, &entity, id(LAST)).ok_or("revealed at the end")?;
    assert_eq!(bounds.bottom(), px(100.0));
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    Ok(())
}

/// Completes `IMAGE` with a 10-point-wide bitmap `height` pixels tall, replacing
/// any earlier bitmap as a new source's load does.
fn image_reloaded(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    height: Option<u32>,
) -> TestResult {
    let ready = height
        .map(|height| {
            crate::retained::image::ReadyImage::from_bgra(
                10,
                height,
                vec![255; 40 * height as usize],
            )
        })
        .transpose()?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.reset_image(id(IMAGE));
            if let Some(ready) = ready {
                assert!(surface.renderer.set_ready_image(id(IMAGE), ready));
            }
            cx.notify();
        });
    });
    cx.run_until_parked();
    Ok(())
}

#[::core::prelude::v1::test]
fn image_resets_errors_and_scale_changes_remeasure_only_their_row() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    estimated_commit(cx, &entity, image_rows(FIRST + 2)?, 20.0)?;
    settle(cx);
    let extent = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            let renderer = &entity.read(cx).renderer;
            (
                renderer.measured_row(id(LIST), id(FIRST + 2)).extent,
                renderer.measurement_counters().list_measurements,
            )
        })
    };
    image_ready(cx, &entity)?;
    settle(cx);
    let (ready, measured) = extent(cx);
    assert!((ready - 50.0).abs() < 1e-6);
    // A new source of another size: one remeasure, the new natural height.
    image_reloaded(cx, &entity, Some(80))?;
    settle(cx);
    let (resized, after) = extent(cx);
    assert!((resized - 80.0).abs() < 1e-6, "{resized}");
    assert_eq!(after - measured, 1);
    // A load error after ready leaves no bitmap: back to the row's own minimum.
    image_reloaded(cx, &entity, None)?;
    settle(cx);
    let (failed, after_error) = extent(cx);
    assert!((failed - 20.0).abs() < 1e-6, "{failed}");
    assert_eq!(after_error - after, 1);
    assert_eq!(top(cx, &entity, FIRST + 3), Some(60.0));
    image_ready(cx, &entity)?;
    settle(cx);
    let (_, before_scale) = extent(cx);
    // A backing-scale change remeasures the window; the logical extent stands.
    cx.update(|window, cx| {
        window.set_scale_factor(1.25);
        entity.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    settle(cx);
    let (scaled, after_scale) = extent(cx);
    assert!(
        after_scale > before_scale,
        "the new scale is a new signature"
    );
    assert!((scaled - 50.0).abs() < 0.5, "{scaled}");
    Ok(())
}

#[::core::prelude::v1::test]
fn image_readiness_in_a_fixed_list_nested_in_an_estimated_row_stays_inside_it() -> TestResult {
    const INNER: u64 = 89_000;
    const INNER_ROW: u64 = 89_001;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(100, 20.0)?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(FIRST + 2)
        {
            props.style.height = None;
        }
    }
    ops.extend([
        view(
            INNER,
            Props {
                list: Some(config(ListAxis::Vertical, 20.0, Some(0.0))?),
                style: (sized(100.0, 30.0)).into(),
                ..Props::default()
            },
        ),
        append(FIRST + 2, INNER),
        view(INNER_ROW, Props::default()),
        append(INNER, INNER_ROW),
        image_create()?,
        append(INNER_ROW, IMAGE),
    ]);
    estimated_commit(cx, &entity, ops, 20.0)?;
    settle(cx);
    let row = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .measured_row(id(LIST), id(FIRST + 2))
        })
    };
    assert!(
        (row(cx).extent - 30.0).abs() < 1e-9,
        "the nested list's own height, never its rows'"
    );
    let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    image_ready(cx, &entity)?;
    settle(cx);
    let after = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters());
    assert!(painted(cx, &entity, id(IMAGE)).is_some());
    assert_eq!(after.list_measurements, before.list_measurements);
    let outer = row(cx);
    assert!(
        (outer.extent - 30.0).abs() < 1e-9 && outer.measured,
        "the outer row stays valid"
    );
    assert_eq!(top(cx, &entity, FIRST + 3), Some(70.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_pending_focus_placeholder_is_published_at_its_estimated_geometry() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    pending_reveal(cx, &entity)?;
    assert!(painted(cx, &entity, id(TARGET)).is_none());
    let node = cx.update(|window, cx| {
        let surface = entity.read(cx);
        let viewport = Bounds {
            origin: point(px(0.0), px(0.0)),
            size: window.viewport_size(),
        };
        surface
            .renderer
            .accessibility_node(&surface.tree, id(TARGET), viewport, 2.0)
    });
    let node = node.ok_or("the focused placeholder row is published")?;
    // Offset 870 and an estimated 968..970: the viewport's last two points.
    assert_eq!(
        node.bounds(),
        Some(gpui::accesskit::Rect::new(0.0, 196.0, 400.0, 200.0))
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn horizontal_start_aligned_reveals_include_gap_and_padding() -> TestResult {
    const PADDING: f64 = 7.0;
    const GAP: f64 = 3.0;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Horizontal, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.style.padding = Some([NonNegative::new(PADDING)?; 4].into());
                props.style.gap = Some(NonNegative::new(GAP)?);
            } else {
                props.style.width = Some(points(if *node == id(FIRST + 50) { 40.0 } else { 2.0 }));
            }
        }
    }
    estimated_commit(cx, &entity, ops, 10.0)?;
    settle(cx);
    let left = |cx: &mut gpui::VisualTestContext, row: u64| {
        painted(cx, &entity, id(row))
            .map(|bounds| (f32::from(bounds.left()), f32::from(bounds.right())))
    };
    // End-aligned: row 50 starts after 50 rows of 2 and 50 gaps of 3 past the padding.
    focus_now(cx, &entity, FIRST + 50);
    settle(cx);
    assert_eq!(left(cx, FIRST + 50), Some((160.0, 200.0)));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
            .map(|offset| offset.x),
        Some(PADDING + 50.0 * 5.0 + 40.0 - 200.0)
    );
    // Wheel past it, make every row stale, then reveal it from the far side in a
    // retry: it is pending first and then start-aligned at the viewport's start.
    wheel(cx, 400.0, true);
    settle(cx);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        width: Some(points(200.0)),
                        height: Some(points(90.0)),
                        padding: Some([NonNegative::new(PADDING)?; 4].into()),
                        gap: Some(NonNegative::new(GAP)?),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.row_work().rows.len()),
        32
    );
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(&surface.tree, id(FIRST + 50));
            surface.renderer.queue_measurement_retry();
            surface.renderer.focus_events();
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(reveal_state(cx, &entity), Reveal::pending(id(FIRST + 50)));
    settle(cx);
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    assert_eq!(left(cx, FIRST + 50), Some((0.0, 40.0)));
    assert_eq!(left(cx, FIRST + 51), Some((43.0, 45.0)), "one gap after it");
    Ok(())
}

#[::core::prelude::v1::test]
fn fixed_to_estimated_through_the_seam_and_back_keeps_geometry_and_modes_apart() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, tiny_measured_rows(100, 20.0)?)?;
    wheel(cx, 1_010.0, false);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    let measurements = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .measurement_counters()
                .list_measurements
        })
    };
    assert_eq!(measurements(cx), 0);
    // Rows whose intrinsic extent equals the fixed one keep their place.
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(LIST), 20.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    settle(cx);
    assert!(measurements(cx) > 0);
    assert_offset(cx, &entity, 1_010.0);
    assert_eq!(top(cx, &entity, FIRST + 51), Some(10.0));
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    // Removing list mode clears the estimate; a new list starts fixed at its start.
    for list in [
        Patch::Reset,
        Patch::Set(config(ListAxis::Vertical, 25.0, Some(0.0))?),
    ] {
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: boxed_list_patch(list),
                    ..PropsPatch::default()
                },
            }],
        )?;
    }
    let settled = measurements(cx);
    assert_offset(cx, &entity, 0.0);
    assert_eq!(
        top(cx, &entity, FIRST + 1),
        Some(25.0),
        "the fixed stride, not 20"
    );
    wheel(cx, 500.0, false);
    assert_eq!(top(cx, &entity, FIRST + 21), Some(25.0));
    assert_eq!(measurements(cx), settled, "fixed mode never measures");
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    Ok(())
}

fn measured_config(
    axis: ListAxis,
    extent: f64,
    overscan: f64,
) -> Result<Box<ListConfig>, Box<dyn Error>> {
    Ok(Box::new(ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis,
        extent: dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(extent)?),
        overscan: Some(Overscan::new(overscan)?),
    }))
}

#[::core::prelude::v1::test]
fn wire_estimated_modes_measure_reset_and_remove_native_state() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(35.0));
            props.style.width = Some(points(50.0));
        }
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 600.0, false);
    let patch = |list| Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: boxed_list_patch(list),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        &entity,
        vec![patch(Patch::Set(measured_config(
            ListAxis::Vertical,
            20.0,
            0.0,
        )?))],
    )?;
    settle(cx);
    assert_offset(cx, &entity, 0.0);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(35.0));
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        assert_eq!(renderer.estimated_list_count(), 1);
        assert_eq!(
            renderer.measured_row(id(LIST), id(FIRST)).extent.to_bits(),
            35.0_f64.to_bits()
        );
        assert!(renderer.measured_row(id(LIST), id(FIRST)).measured);
        assert!(!renderer.measured_row(id(LIST), id(FIRST + 99)).measured);
    });
    let before = cx.update(|_, cx| entity.read(cx).renderer.counters());
    commit(
        cx,
        &entity,
        vec![patch(Patch::Set(measured_config(
            ListAxis::Vertical,
            60.0,
            0.0,
        )?))],
    )?;
    cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        assert_eq!(
            renderer.measured_row(id(LIST), id(FIRST)).extent.to_bits(),
            35.0_f64.to_bits()
        );
        assert_eq!(
            f64::to_bits(renderer.measured_row(id(LIST), id(FIRST + 99)).extent),
            60.0_f64.to_bits()
        );
    });
    let edited = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(edited.list_rebuilds, before.list_rebuilds + 1);
    wheel(cx, 300.0, false);
    assert_offset(cx, &entity, 300.0);
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        commit(
            cx,
            &entity,
            vec![patch(Patch::Set(measured_config(axis, 60.0, 10.0)?))],
        )?;
    }
    let after = cx.update(|_, cx| entity.read(cx).renderer.counters());
    assert_eq!(
        after.list_rebuilds, edited.list_rebuilds,
        "overscan and axis preserve the index"
    );
    assert_offset(cx, &entity, 0.0);
    wheel(cx, 300.0, true);
    verify_fixed_and_removed_modes(cx, &entity)
}

fn verify_fixed_and_removed_modes(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> TestResult {
    let patch = |list| Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: boxed_list_patch(list),
            ..PropsPatch::default()
        },
    };
    commit(
        cx,
        entity,
        vec![patch(Patch::Set(config(
            ListAxis::Vertical,
            25.0,
            Some(0.0),
        )?))],
    )?;
    assert_offset(cx, entity, 0.0);
    assert_eq!(top(cx, entity, FIRST + 1), Some(25.0));
    let measurements = cx.update(|_, cx| {
        entity
            .read(cx)
            .renderer
            .measurement_counters()
            .list_measurements
    });
    wheel(cx, 300.0, false);
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .measurement_counters()
            .list_measurements),
        measurements
    );
    commit(
        cx,
        entity,
        vec![patch(Patch::Set(measured_config(
            ListAxis::Vertical,
            20.0,
            0.0,
        )?))],
    )?;
    commit(cx, entity, vec![patch(Patch::Reset)])?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.estimated_list_count()),
        0
    );
    Ok(())
}

/// Quiet frames reuse each estimated window's candidate order and placement; a
/// scroll, a visibility change or a row edit after one is still measured and placed.
#[::core::prelude::v1::test]
fn quiet_estimated_frames_reuse_the_window_and_still_see_every_change() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node != id(LIST)
        {
            props.style.height = Some(points(40.0));
        }
    }
    estimated_commit(cx, &entity, ops, 20.0)?;
    let skipped = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.skipped_placements())
    };
    let redraw = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
        cx.run_until_parked();
    };
    assert_eq!(top(cx, &entity, FIRST + 1), Some(40.0));
    let before = skipped(cx);
    redraw(cx);
    // Only the first of the four phases places a settled window.
    assert_eq!(skipped(cx) - before, 3);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(40.0));
    wheel(cx, 1.0, false);
    assert_eq!(top(cx, &entity, FIRST + 1), Some(39.0));
    redraw(cx);
    commit(cx, &entity, vec![hide(FIRST + 1, true)])?;
    assert!(painted(cx, &entity, id(FIRST + 1)).is_none());
    assert_eq!(top(cx, &entity, FIRST + 2), Some(39.0));
    redraw(cx);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                style: Patch::Set(
                    (Style {
                        height: Some(points(60.0)),
                        ..Style::default()
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    let row = cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(FIRST)));
    assert!((row.extent - 60.0).abs() < 1e-6);
    assert!(row.measured);
    // The anchor row grew below the offset, so its successors move down.
    assert_eq!(top(cx, &entity, FIRST + 2), Some(59.0));
    Ok(())
}

// Wire semantics are unchanged; only the cold native patch representation is boxed.
fn boxed_list_patch(
    update: Patch<Box<dekto_core::ListConfig>>,
) -> Option<Box<Patch<dekto_core::ListConfig>>> {
    match update {
        Patch::Keep => None,
        Patch::Reset => Some(Box::new(Patch::Reset)),
        Patch::Set(config) => Some(Box::new(Patch::Set(*config))),
    }
}

/// 100 rows of 50 by 35 points in a wire-declared estimated list (estimate 20, no
/// overscan), measured at the start and then wheeled 1000 points down in one event,
/// so the rows the wheel skipped over still hold the estimate.
fn wheeled_wire_estimated_list(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> TestResult {
    let mut ops = rows(100, ListAxis::Vertical, Some(0.0))?;
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
        {
            if *node == id(LIST) {
                props.list = Some(measured_config(ListAxis::Vertical, 20.0, 0.0)?);
            } else {
                props.style.height = Some(points(35.0));
                props.style.width = Some(points(50.0));
            }
        }
    }
    commit(cx, entity, ops)?;
    settle(cx);
    wheel(cx, 1000.0, false);
    settle(cx);
    Ok(())
}

fn list_config_patch(config: Box<ListConfig>) -> Op {
    Op::Patch {
        id: id(LIST),
        props: PropsPatch {
            list: boxed_list_patch(Patch::Set(config)),
            ..PropsPatch::default()
        },
    }
}

/// Every drawn row of the 100-row fixture with its top edge.
fn drawn_rows(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> Vec<(u64, f32)> {
    (FIRST..FIRST + 100)
        .filter_map(|row| top(cx, entity, row).map(|top| (row, top)))
        .collect()
}

/// An `estimated_item_extent` edit resizes only never-measured rows. Those above the
/// viewport move the leading row, and the keyed anchor keeps every drawn row where
/// it was: the offset absorbs exactly their change.
#[::core::prelude::v1::test]
fn an_estimate_patch_resizes_unmeasured_rows_above_and_keeps_drawn_rows_in_place() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    wheeled_wire_estimated_list(cx, &entity)?;
    let before = drawn_rows(cx, &entity);
    let leading = before.first().map(|&(row, _)| row).ok_or("no drawn rows")?;
    let unmeasured_above = (FIRST..leading)
        .filter(|&row| {
            !cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
                .measured
        })
        .count();
    assert!(unmeasured_above > 0, "the wheel skipped unmeasured rows");
    let offset = anchored_offset(cx, &entity);
    commit(
        cx,
        &entity,
        vec![list_config_patch(measured_config(
            ListAxis::Vertical,
            60.0,
            0.0,
        )?)],
    )?;
    settle(cx);
    assert_eq!(drawn_rows(cx, &entity), before);
    assert_offset(
        cx,
        &entity,
        offset + 40.0 * f64::from(u32::try_from(unmeasured_above)?),
    );
    Ok(())
}

/// An axis patch keeps the index but no measurement: every row, including rows
/// measured far from the new window, holds the declared estimate until it is
/// measured along the new axis.
#[::core::prelude::v1::test]
fn an_axis_patch_resets_every_measured_hint_to_the_declared_estimate() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    wheeled_wire_estimated_list(cx, &entity)?;
    let row_state = |cx: &mut gpui::VisualTestContext, row: u64| {
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)))
    };
    let far: Vec<u64> = (FIRST + 10..FIRST + 100)
        .filter(|&row| row_state(cx, row).measured)
        .collect();
    assert!(
        !far.is_empty(),
        "the wheel measured rows far from the start"
    );
    for &row in &far {
        assert_eq!(row_state(cx, row).extent.to_bits(), 35.0_f64.to_bits());
    }
    let rebuilds = cx.update(|_, cx| entity.read(cx).renderer.counters().list_rebuilds);
    commit(
        cx,
        &entity,
        vec![list_config_patch(measured_config(
            ListAxis::Horizontal,
            20.0,
            0.0,
        )?)],
    )?;
    settle(cx);
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.counters().list_rebuilds),
        rebuilds
    );
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(LIST)))
        .ok_or("list scroll state")?;
    assert_eq!(
        (offset.x.to_bits(), offset.y.to_bits()),
        (0, 0),
        "an axis change starts at zero"
    );
    for row in far {
        let state = row_state(cx, row);
        assert_eq!(state.extent.to_bits(), 20.0_f64.to_bits(), "row {row}");
        assert!(!state.measured, "row {row}");
    }
    let state = row_state(cx, FIRST);
    assert!(
        state.measured,
        "the new window is measured along the new axis"
    );
    assert_eq!(state.extent.to_bits(), 50.0_f64.to_bits());
    Ok(())
}

/// The shared row budget covers estimated lists only: a fixed list realizes its
/// whole window in the frame an estimated list spends all 32 tokens.
#[::core::prelude::v1::test]
fn a_fixed_list_realizes_its_whole_window_while_the_measured_budget_is_spent() -> TestResult {
    const FIXED: u64 = 100_000;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = tiny_measured_rows(1000, 1.0)?;
    ops.extend([
        view(
            FIXED,
            Props {
                list: Some(config(ListAxis::Vertical, 1.0, Some(0.0))?),
                style: Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(100.0, 100.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, FIXED),
    ]);
    for row in FIXED + 1..=FIXED + 200 {
        ops.extend([view(row, Props::default()), append(FIXED, row)]);
    }
    estimated_commit(cx, &entity, ops, 1.0)?;
    let spent = cx.update(|_, cx| entity.read(cx).renderer.row_work().rows);
    assert_eq!(spent.len(), 32);
    assert!(
        spent
            .iter()
            .all(|row| (FIRST..FIRST + 1000).contains(&row.get())),
        "fixed rows take no token"
    );
    let window = cx.update(|_, cx| entity.read(cx).renderer.list_window(id(FIXED)));
    assert_eq!(window.len(), 100);
    assert_eq!(
        window.first().map(|row| row.get()),
        Some(FIXED + 1),
        "rows are realized in order from the start"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn lb14t_non_unit_scale_large_prefix_rows_have_exact_shared_edges() -> TestResult {
    const EXTENT: f64 = 200.0;
    const RANK: u64 = 49_990;
    for scale in [1.25, 2.0] {
        for estimated in [false, true] {
            let mut app = TestAppContext::single();
            let (entity, cx) = app.add_active_window_view(|window, cx| {
                window.set_scale_factor(scale);
                surface(Rc::new(|_| {}), window, cx)
            });
            let mut ops = rows(50_000, ListAxis::Vertical, Some(0.0))?;
            for op in &mut ops {
                if let Op::Create {
                    id: node,
                    kind: Kind::View(props),
                } = op
                {
                    if *node == id(LIST) {
                        props.list = Some(if estimated {
                            measured_config(ListAxis::Vertical, EXTENT, 0.0)?
                        } else {
                            config(ListAxis::Vertical, EXTENT, Some(0.0))?
                        });
                        props.style.height = Some(points(700.0));
                    } else {
                        props.style.height = Some(points(EXTENT));
                    }
                }
            }
            for chunk in ops.chunks(90_000) {
                commit(cx, &entity, chunk.to_vec())?;
            }
            settle(cx);
            wheel(cx, 9_998_000.0, false);
            settle(cx);
            wheel(cx, 0.5, false);
            settle(cx);
            assert_offset(cx, &entity, 9_998_000.5);
            // Match GPUI's documented half-toward-zero snapping, using the exact
            // logical prefix as an oracle independent of the renderer's f32 placement.
            let snap = |value: f64| value.signum() * (value.abs() - 0.5).ceil();
            let mut previous_bottom = None;
            for rank in RANK..RANK + 4 {
                let bounds = painted(cx, &entity, id(FIRST + rank)).ok_or("far row missing")?;
                let start = f64::from(u32::try_from(rank)?) * EXTENT - 9_998_000.5;
                let expected_top = snap(start * f64::from(scale));
                let expected_bottom = snap((start + EXTENT) * f64::from(scale));
                assert_eq!(
                    bounds.top(),
                    px(crate::style::number(expected_top) / scale),
                    "scale {scale}, estimated {estimated}, rank {rank}"
                );
                assert_eq!(
                    f64::from(f32::from(bounds.bottom()) * scale)
                        .round()
                        .to_bits(),
                    expected_bottom.to_bits()
                );
                if let Some(previous_bottom) = previous_bottom {
                    assert_eq!(
                        previous_bottom,
                        expected_top.to_bits(),
                        "adjacent rows share an edge"
                    );
                }
                previous_bottom = Some(expected_bottom.to_bits());
            }
        }
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn lb14t_hidden_estimated_list_restores_its_anchor_after_edits() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    wheeled_wire_estimated_list(cx, &entity)?;
    let before = drawn_rows(cx, &entity);
    assert!(!before.is_empty());
    let offset = anchored_offset(cx, &entity);
    commit(cx, &entity, vec![hide(LIST, true)])?;
    assert!(drawn_rows(cx, &entity).is_empty());
    commit(cx, &entity, insert_rows(90_000, 5, FIRST))?;
    // This row was measured at the origin, unlike the new rows' 20-point hints.
    commit(cx, &entity, vec![remove(FIRST + 2)])?;
    commit(cx, &entity, vec![hide(LIST, false)])?;
    settle(cx);
    assert_offset(cx, &entity, offset + 100.0 - 35.0);
    assert_eq!(drawn_rows(cx, &entity), before);
    Ok(())
}

#[::core::prelude::v1::test]
fn lb14t_wheel_on_unrelated_scroll_view_cancels_pending_list_reveal() -> TestResult {
    const SCROLLER: u64 = 100_000;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = reveal_rows()?;
    ops.extend([
        view(
            SCROLLER,
            Props {
                scroll: dekto_core::Scroll::Vertical,
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        view(
            SCROLLER + 1,
            styled(Style {
                shrink: Some(NonNegative::new(0.0)?),
                ..sized(200.0, 500.0)
            }),
        ),
        append(SCROLLER, SCROLLER + 1),
        append(0, SCROLLER),
    ]);
    pending_reveal_after(cx, &entity, ops)?;
    let before = anchored_offset(cx, &entity);
    let viewport = painted(cx, &entity, id(SCROLLER)).ok_or("unrelated viewport missing")?;
    cx.simulate_event(gpui::ScrollEvent {
        position: viewport.origin + point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-25.0))),
        ..Default::default()
    });
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    assert_offset(cx, &entity, before);
    let offset = cx
        .update(|_, cx| entity.read(cx).renderer.logical_scroll_offset(id(SCROLLER)))
        .ok_or("unrelated scroll state missing")?;
    assert_eq!(offset.y.to_bits(), 25.0_f64.to_bits());
    assert!(frames_until_idle(cx, 32) < 32);
    assert_eq!(reveal_state(cx, &entity), Reveal::IDLE);
    assert_eq!(focus_state(cx, &entity), FocusState::shown(id(TARGET)));
    Ok(())
}

fn windowed_rows_op(
    count: u32,
    revision: u64,
    runs: &[(u32, u32)],
    edits: &[(u32, u32, u32)],
) -> Result<Op, Box<dyn Error>> {
    Ok(Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
        id(LIST),
        revision,
        count,
        runs.iter()
            .map(|&(start, count)| dekto_core::ListRun { start, count })
            .collect(),
        edits
            .iter()
            .map(|&(at, remove, insert)| dekto_core::ListSplice { at, remove, insert })
            .collect(),
    )?)))
}

fn windowed_fixture(count: u32, runs: &[(u32, u32)]) -> Result<Vec<Op>, Box<dyn Error>> {
    let mounted = runs.iter().map(|&(_, count)| u64::from(count)).sum();
    let mut ops = rows(mounted, ListAxis::Vertical, Some(0.0))?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    {
        if let Some(list) = props.list.as_mut() {
            list.windowed = true;
            list.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(10.0)?);
        }
        props.press = true;
    }
    ops.push(windowed_rows_op(count, 1, runs, &[(0, 0, count)])?);
    Ok(ops)
}

#[::core::prelude::v1::test]
fn windowed_million_rows_place_runs_and_leave_placeholders_inert() -> TestResult {
    for runs in [
        vec![(500_000, 50)],
        vec![(500_000, 2), (500_005, 3)],
        vec![(500_000, 2), (500_002, 3)],
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        commit(cx, &entity, windowed_fixture(1_000_000, &runs)?)?;
        assert!(painted(cx, &entity, id(FIRST)).is_none());
        assert_eq!(
            cx.update(|_, cx| entity.read(cx).renderer.derived_nodes()),
            2
        );
        crate::retained::Renderer::take_windowed_span_work();
        let before = cx.update(|_, cx| entity.read(cx).renderer.measurement_counters().child_reads);
        wheel(cx, 5_000_000.0, false);
        assert!(crate::retained::Renderer::take_windowed_span_work() <= 22);
        assert!(
            cx.update(|_, cx| entity.read(cx).renderer.measurement_counters().child_reads) - before
                <= 10
        );
        assert_eq!(
            painted(cx, &entity, id(FIRST))
                .ok_or("middle run missing")?
                .top(),
            px(0.0)
        );
        let next_run_slot = u64::from(runs.first().ok_or("run missing")?.1);
        if let Some(&(start, _)) = runs.get(1) {
            assert_eq!(
                painted(cx, &entity, id(FIRST + next_run_slot))
                    .ok_or("second run missing")?
                    .top(),
                px(f32::from(u16::try_from(start - 500_000)?) * 10.0)
            );
        }
        wheel(cx, -1_000.0, false);
        assert!(painted(cx, &entity, id(FIRST)).is_none());
        assert_eq!(
            cx.update(|_, cx| entity
                .read(cx)
                .renderer
                .hit_regions_at(point(px(50.0), px(50.0)))),
            vec![id(LIST)]
        );
        wheel(cx, 20_000_000.0, false);
        assert_eq!(list_offset(cx, &entity).y, px(9_999_900.0));
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_splices_anchor_and_rebind_the_same_mounted_nodes() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(1_000, &[(100, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let before = painted(cx, &entity, id(FIRST + 3)).ok_or("anchor row missing")?;
    commit(
        cx,
        &entity,
        vec![windowed_rows_op(1_010, 2, &[(110, 50)], &[(0, 0, 10)])?],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(1_125.0));
    assert_eq!(painted(cx, &entity, id(FIRST + 3)), Some(before));
    commit(
        cx,
        &entity,
        vec![windowed_rows_op(1_005, 3, &[(105, 50)], &[(0, 5, 0)])?],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(1_075.0));
    assert_eq!(painted(cx, &entity, id(FIRST + 3)), Some(before));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_hidden_rows_uncollapse_when_the_binding_unmounts_them() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(100, &[(0, 10)])?)?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST + 2),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("visible row missing")?
            .top(),
        px(20.0)
    );
    // Rebind the same core children away from the collapsed logical row.
    commit(
        cx,
        &entity,
        vec![windowed_rows_op(100, 1, &[(10, 10)], &[])?],
    )?;
    wheel(cx, 10_000.0, false);
    assert_eq!(list_offset(cx, &entity).y, px(890.0));
    // The hidden child now collapses row 12; unmount all children to recover it too.
    let mut ops = vec![windowed_rows_op(100, 1, &[], &[])?];
    for slot in 0..10 {
        ops.push(Op::Remove {
            parent: id(LIST),
            child: id(FIRST + slot),
        });
        ops.push(Op::Destroy {
            id: id(FIRST + slot),
        });
    }
    commit(cx, &entity, ops)?;
    wheel(cx, 10_000.0, false);
    assert_eq!(list_offset(cx, &entity).y, px(900.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_toggle_and_extent_mode_changes_reset_offset() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(1_000, &[(0, 50)])?)?;
    wheel(cx, 200.0, false);
    let mut ordinary = config(ListAxis::Vertical, 10.0, Some(0.0))?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*ordinary.clone()))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    wheel(cx, 100.0, false);
    ordinary.windowed = true;
    commit(
        cx,
        &entity,
        vec![
            Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    list: Some(Box::new(Patch::Set(*ordinary.clone()))),
                    ..Default::default()
                },
            },
            windowed_rows_op(1_000, 1, &[(0, 50)], &[(0, 0, 1_000)])?,
        ],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    wheel(cx, 100.0, false);
    ordinary.extent =
        dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(10.0)?);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*ordinary.clone()))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    wheel(cx, 10_000.0, false);
    // Measured windowed content spans all 1,000 logical rows, not the 50 mounted ones.
    assert!(list_offset(cx, &entity).y > px(5_000.0));
    ordinary.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(10.0)?);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*ordinary))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(0.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_focus_reveals_mounted_rows_at_their_logical_position() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(1_000_000, &[(500_000, 50)])?)?;
    assert_eq!(tab(cx, &entity), vec![id(FIRST)]);
    assert_eq!(list_offset(cx, &entity).y, px(4_999_910.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST))
            .ok_or("focused row missing")?
            .top(),
        px(90.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_multiple_commits_before_layout_restore_each_splice() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(1_000, &[(100, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let first = batch(vec![windowed_rows_op(
        1_010,
        2,
        &[(110, 50)],
        &[(0, 0, 10)],
    )?]);
    let second = batch(vec![windowed_rows_op(
        1_005,
        3,
        &[(105, 50)],
        &[(0, 5, 0)],
    )?]);
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(first, cx)?;
            surface.apply(second, cx)
        })
    })?;
    assert_eq!(list_offset(cx, &entity).y, px(1_075.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("anchor row missing")?
            .top(),
        px(5.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_hidden_row_above_viewport_keeps_visible_content_still() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(1_000, &[(90, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let before = painted(cx, &entity, id(FIRST + 13)).ok_or("anchor row missing")?;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(FIRST),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(1_015.0));
    assert_eq!(painted(cx, &entity, id(FIRST + 13)), Some(before));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_fixed_extent_edits_preserve_the_logical_anchor() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, windowed_fixture(1_000, &[(100, 50)])?)?;
    wheel(cx, 1_025.0, false);
    let mut list = *config(ListAxis::Vertical, 20.0, Some(0.0))?;
    list.windowed = true;
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(list))),
                ..Default::default()
            },
        }],
    )?;
    assert_eq!(list_offset(cx, &entity).y, px(2_045.0));
    assert_eq!(
        painted(cx, &entity, id(FIRST + 3))
            .ok_or("resized row missing")?
            .top(),
        px(15.0)
    );
    Ok(())
}

fn request_apply(window: &mut crate::headless::Headless, ops: Vec<Op>) -> TestResult {
    window.handle().submit(batch(ops))?;
    window.apply_next()?;
    Ok(())
}

fn request_window(ops: Vec<Op>) -> Result<crate::headless::Headless, Box<dyn Error>> {
    let mut window = crate::headless::Headless::new()?;
    window.handle().submit(batch(ops))?;
    window.apply_next()?;
    Ok(window)
}

fn ranges(window: &mut crate::headless::Headless) -> Vec<dekto_core::ListRange> {
    window
        .take_events()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::ListRange(range) => {
                assert_eq!(event.node, id(LIST));
                assert_eq!(
                    event.kind.delivery(),
                    dekto_core::Delivery::Latest(dekto_core::Channel::Range)
                );
                assert_eq!(event.kind.priority(), dekto_core::Priority::Continuous);
                Some(range)
            }
            _ => None,
        })
        .collect()
}

#[::core::prelude::v1::test]
fn windowed_requests_are_symmetric_at_rest_and_require_viewport_travel() -> TestResult {
    let mut window = request_window(windowed_fixture(10_000, &[])?)?;
    let initial = ranges(&mut window);
    assert_eq!(initial.len(), 1);
    assert_eq!(
        (
            initial.first().ok_or("initial range")?.start(),
            initial.first().ok_or("initial range")?.end()
        ),
        (0, 33)
    );
    for _ in 0..99 {
        window.scroll_at((50.0, 50.0), 0.0, -1.0);
        assert!(ranges(&mut window).is_empty());
    }
    window.scroll_at((50.0, 50.0), 0.0, -1.0);
    assert_eq!(ranges(&mut window).len(), 1);
    for _ in 0..5 {
        window.render_pass();
    }
    assert!(ranges(&mut window).is_empty());
    assert_eq!(window.next_frame(), 0, "requests must not schedule frames");
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_stalled_fling_obeys_rate_bound_and_latest_channel() -> TestResult {
    let mut window = request_window(windowed_fixture(100_000, &[])?)?;
    let mut pending = None;
    let mut posts = 0;
    for frame in 0..=200 {
        if frame != 0 {
            window.scroll_at((50.0, 50.0), 0.0, -17.0);
        }
        for range in ranges(&mut window) {
            posts += 1;
            // A stalled consumer keeps only the newest Range-channel value.
            pending = Some(range);
        }
    }
    assert!(posts > 1);
    assert!(posts <= 200 * 17 / 100 + 1);
    assert!(pending.ok_or("pending latest request")?.start() > 300);
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_recheck_rows_revision_and_never_repeat_identical_need() -> TestResult {
    let mut window = request_window(windowed_fixture(1_000, &[])?)?;
    assert_eq!(ranges(&mut window).len(), 1);
    request_apply(
        &mut window,
        vec![windowed_rows_op(1_001, 2, &[], &[(1_000, 0, 1)])?],
    )?;
    let changed = ranges(&mut window);
    assert_eq!(changed.len(), 1);
    assert_eq!(changed.first().ok_or("revision range")?.revision(), 2);
    for _ in 0..10 {
        window.render_pass();
    }
    assert!(ranges(&mut window).is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_pause_while_hidden_and_reset_on_show() -> TestResult {
    for ancestor in [false, true] {
        let mut ops = windowed_fixture(1_000, &[])?;
        if ancestor {
            ops.retain(|op| !matches!(op, Op::Append { parent, child } if *parent == id(0) && *child == id(LIST)));
            ops.extend([
                view(90_000, Props::default()),
                append(0, 90_000),
                append(90_000, LIST),
            ]);
        }
        let mut window = request_window(ops)?;
        assert_eq!(ranges(&mut window).len(), 1);
        let target = if ancestor { 90_000 } else { LIST };
        request_apply(
            &mut window,
            vec![Op::Patch {
                id: id(target),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }],
        )?;
        for _ in 0..3 {
            window.render_pass();
        }
        assert!(ranges(&mut window).is_empty());
        request_apply(
            &mut window,
            vec![Op::Patch {
                id: id(target),
                props: PropsPatch {
                    hidden: Patch::Set(false),
                    ..PropsPatch::default()
                },
            }],
        )?;
        assert_eq!(ranges(&mut window).len(), 1);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_reset_on_large_viewport_and_config_changes() -> TestResult {
    let mut window = request_window(windowed_fixture(10_000, &[])?)?;
    assert_eq!(ranges(&mut window).len(), 1);
    request_apply(
        &mut window,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                style: Patch::Set(
                    Style {
                        width: Some(points(200.0)),
                        height: Some(points(160.0)),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(ranges(&mut window).len(), 1);
    let mut changed = *config(ListAxis::Vertical, 10.0, Some(5.0))?;
    changed.windowed = true;
    request_apply(
        &mut window,
        vec![Op::Patch {
            id: id(LIST),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(changed))),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(ranges(&mut window).len(), 1);
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_cap_tiny_rows_and_keep_viewport_before_reservoir() -> TestResult {
    let mut ops = windowed_fixture(100_000, &[])?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
        && let Some(list) = props.list.as_mut()
    {
        list.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(1.0)?);
    }
    let mut window = request_window(ops)?;
    ranges(&mut window);
    window.scroll_at((50.0, 50.0), 0.0, -1_000.0);
    let requests = ranges(&mut window);
    let range = requests.first().ok_or("jump request")?;
    assert!(range.end() - range.start() <= dekto_core::MAX_REQUEST_ROWS);
    assert!(range.start() <= 1_000 && range.end() >= 1_100);
    assert_eq!((range.start(), range.end()), (888, 1_400));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_pin_focused_subtrees_and_trim_after_jump() -> TestResult {
    let mut ops = windowed_fixture(10_000, &[(0, 1)])?;
    ops.extend([
        view(
            90_000,
            Props {
                focusable: true,
                ..Props::default()
            },
        ),
        append(FIRST, 90_000),
    ]);
    let mut window = request_window(ops)?;
    ranges(&mut window);
    window.focus_steps(2, false);
    window.scroll_at((50.0, 50.0), 0.0, -5_000.0);
    let requests = ranges(&mut window);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests.first().ok_or("range request")?.focus(), Some(0));
    assert!(requests.first().ok_or("range request")?.start() > 400);
    request_apply(
        &mut window,
        vec![Op::Patch {
            id: id(90_000),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    let unpinned = ranges(&mut window);
    assert_eq!(unpinned.len(), 1, "focus changes bypass the travel gate");
    assert_eq!(unpinned.first().ok_or("unpin request")?.focus(), None);
    Ok(())
}

#[::core::prelude::v1::test]
fn ordinary_lists_do_not_request_rows_and_estimated_windowed_lists_do() -> TestResult {
    let mut ordinary = request_window(rows(10, ListAxis::Vertical, None)?)?;
    assert!(ranges(&mut ordinary).is_empty());
    let mut ops = windowed_fixture(1_000, &[(0, 10)])?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
        && let Some(list) = props.list.as_mut()
    {
        list.extent =
            dekto_core::ListExtent::Estimated(dekto_core::EstimatedItemExtent::new(10.0)?);
    }
    let mut estimated = request_window(ops)?;
    estimated.scroll_at((50.0, 50.0), 0.0, -50.0);
    assert!(!ranges(&mut estimated).is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_requests_trim_fully_covered_reservoirs_after_jumps() -> TestResult {
    let mut window = request_window(windowed_fixture(1_000, &[(0, 1_000)])?)?;
    // There are no missing rows: only trimming can cause these posts.
    assert_eq!(ranges(&mut window).len(), 1);
    window.scroll_at((50.0, 50.0), 0.0, -2_000.0);
    let requests = ranges(&mut window);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (
            requests.first().ok_or("range request")?.start(),
            requests.first().ok_or("range request")?.end()
        ),
        (185, 240)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_rest_reservoir_is_symmetric_away_from_origin() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, windowed_fixture(10_000, &[(500, 1)])?)?;
    events.borrow_mut().clear();
    tab(cx, &entity);
    let recorded = events.borrow();
    let range = recorded
        .iter()
        .find_map(|event| match event.kind {
            EventKind::ListRange(range) => Some(range),
            _ => None,
        })
        .ok_or("focus reveal requests a resting reservoir")?;
    assert_eq!((range.start(), range.end()), (468, 524));
    Ok(())
}

#[::core::prelude::v1::test]
fn windowed_reverse_requests_prioritize_rows_ahead_and_do_not_post_on_small_reversals() -> TestResult
{
    let mut ops = windowed_fixture(100_000, &[])?;
    if let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
        && let Some(list) = props.list.as_mut()
    {
        list.extent = dekto_core::ListExtent::Fixed(ItemExtent::new(1.0)?);
    }
    let mut window = request_window(ops)?;
    ranges(&mut window);
    window.scroll_at((50.0, 50.0), 0.0, -2_000.0);
    assert_eq!(ranges(&mut window).len(), 1);
    window.scroll_at((50.0, 50.0), 0.0, 1.0);
    assert!(ranges(&mut window).is_empty());
    window.scroll_at((50.0, 50.0), 0.0, 999.0);
    let requests = ranges(&mut window);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (
            requests.first().ok_or("range request")?.start(),
            requests.first().ok_or("range request")?.end()
        ),
        (700, 1_212)
    );
    Ok(())
}
