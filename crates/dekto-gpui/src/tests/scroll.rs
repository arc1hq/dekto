//! Native scrolling, clipping and culling. The element renderer has no scrolling, so
//! these tests assert geometry, offsets, routed input and work counters directly.
use super::{fixtures::*, *};
use crate::retained::Counters;
use dekto_core::{Overflow, Patch, PropsPatch, Scroll};
use gpui::{Pixels, ScrollDelta, ScrollEvent, VisualTestContext};

const VIEWPORT: u64 = 65536;
const CONTENT: u64 = 65537;
const FIRST_ROW: u64 = 65538;

fn scroller(scroll: Scroll, style: Style) -> Props {
    Props {
        scroll,
        style: style.into(),
        ..Props::default()
    }
}

fn never_shrinks(mut style: Style) -> Props {
    style.shrink = Some(number(0.0));
    styled(style)
}

/// A `height`-tall vertical scroll container at the top of the window holding `rows`
/// rows of `row` points, optionally pressable.
fn list(height: f64, rows: u64, row: f64, press: bool) -> Vec<Op> {
    let mut ops = vec![
        view(VIEWPORT, scroller(Scroll::Vertical, sized_height(height))),
        view(CONTENT, never_shrinks(Style::default())),
    ];
    for index in 0..rows {
        let props = Props {
            press,
            ..styled(sized_height(row))
        };
        ops.push(view(FIRST_ROW + index, props));
        ops.push(append(CONTENT, FIRST_ROW + index));
    }
    ops.push(append(VIEWPORT, CONTENT));
    ops.push(append(0, VIEWPORT));
    ops
}

fn sized_height(height: f64) -> Style {
    Style {
        height: Some(points(height)),
        ..Style::default()
    }
}

fn wheel(cx: &mut VisualTestContext, position: gpui::Point<Pixels>, delta: ScrollDelta) {
    cx.simulate_event(ScrollEvent {
        position,
        delta,
        ..Default::default()
    });
}

fn pixels(x: f32, y: f32) -> ScrollDelta {
    ScrollDelta::Pixels(point(px(x), px(y)))
}

fn offset(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> Option<gpui::Point<f32>> {
    cx.update(|_, cx| entity.read(cx).renderer.scroll_offset(id(node)))
        .map(|offset| point(f32::from(offset.x), f32::from(offset.y)))
}

fn bounds_of(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> Result<Bounds<Pixels>, Box<dyn Error>> {
    painted(cx, entity, id(node)).ok_or_else(|| format!("node {node} was not painted").into())
}

fn counters(cx: &mut VisualTestContext, entity: &gpui::Entity<Surface>) -> Counters {
    cx.update(|_, cx| entity.read(cx).renderer.counters())
}

fn detach_and_destroy(parent: u64, nodes: impl IntoIterator<Item = u64>) -> Vec<Op> {
    let nodes: Vec<u64> = nodes.into_iter().collect();
    let mut ops: Vec<Op> = nodes
        .iter()
        .map(|&child| Op::Remove {
            parent: id(parent),
            child: id(child),
        })
        .collect();
    ops.extend(nodes.iter().map(|&node| Op::Destroy { id: id(node) }));
    ops
}

#[::core::prelude::v1::test]
fn offsets_clamp_persist_and_reclamp_when_content_shrinks() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, list(200.0, 50, 20.0, false))?;
    // Before any input the offset is zero.
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.0)));
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    wheel(cx, viewport.center(), pixels(0.0, -300.0));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 300.0)));
    // Paint moved the content: row 15 starts at the viewport's top edge.
    assert_eq!(
        bounds_of(cx, &entity, FIRST_ROW + 15)?.top(),
        viewport.top()
    );
    // Scrolling past the end stops at content − viewport = 1000 − 200.
    wheel(cx, viewport.center(), pixels(0.0, -10_000.0));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 800.0)));
    wheel(cx, viewport.center(), pixels(0.0, 10_000.0));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.0)));
    wheel(cx, viewport.center(), pixels(0.0, -800.0));
    // An unrelated commit keeps the offset, and so does hiding and revealing.
    commit(
        cx,
        &entity,
        one_patch(
            FIRST_ROW,
            PropsPatch {
                press: Patch::Set(true),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 800.0)));
    for hidden in [true, false] {
        commit(
            cx,
            &entity,
            one_patch(
                VIEWPORT,
                PropsPatch {
                    hidden: Patch::Set(hidden),
                    ..PropsPatch::default()
                },
            ),
        )?;
    }
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 800.0)));
    // Shrinking the content re-clamps in the frame drawn for the commit: the last row
    // then ends exactly at the viewport's bottom edge.
    commit(
        cx,
        &entity,
        detach_and_destroy(CONTENT, FIRST_ROW + 30..FIRST_ROW + 50),
    )?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 400.0)));
    assert_eq!(
        bounds_of(cx, &entity, FIRST_ROW + 29)?.bottom(),
        viewport.bottom()
    );
    // Content that fits needs no offset at all.
    commit(
        cx,
        &entity,
        detach_and_destroy(CONTENT, FIRST_ROW + 5..FIRST_ROW + 30),
    )?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.0)));
    assert_eq!(bounds_of(cx, &entity, FIRST_ROW)?.top(), viewport.top());
    Ok(())
}

#[::core::prelude::v1::test]
fn commits_below_the_viewport_do_not_move_visible_content() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, list(200.0, 50, 20.0, false))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    wheel(cx, viewport.center(), pixels(0.0, -300.0));
    let mut ops = Vec::new();
    for row in 50..60 {
        ops.push(view(FIRST_ROW + row, styled(sized_height(20.0))));
        ops.push(append(CONTENT, FIRST_ROW + row));
    }
    commit(cx, &entity, ops)?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 300.0)));
    assert_eq!(
        bounds_of(cx, &entity, FIRST_ROW + 15)?.top(),
        viewport.top()
    );
    // Content above the viewport that changes size moves what follows it: offsets are
    // kept in content coordinates, with no scroll anchoring at this stage.
    commit(
        cx,
        &entity,
        one_patch(
            FIRST_ROW,
            PropsPatch {
                style: Patch::Set((sized_height(40.0)).into()),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 300.0)));
    assert_eq!(
        bounds_of(cx, &entity, FIRST_ROW + 15)?.top(),
        viewport.top() + px(20.0)
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn axis_changes_keep_reset_drops_and_destroy_frees_the_offset() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, list(200.0, 50, 20.0, false))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    wheel(cx, viewport.center(), pixels(0.0, -300.0));
    let set = |scroll| {
        one_patch(
            VIEWPORT,
            PropsPatch {
                scroll,
                ..PropsPatch::default()
            },
        )
    };
    // Adding an axis keeps the vertical offset.
    commit(cx, &entity, set(Patch::Set(Scroll::Both)))?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 300.0)));
    // An axis that stops scrolling loses its offset.
    commit(cx, &entity, set(Patch::Set(Scroll::Horizontal)))?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.0)));
    commit(cx, &entity, set(Patch::Set(Scroll::Vertical)))?;
    wheel(cx, viewport.center(), pixels(0.0, -120.0));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 120.0)));
    // Reset drops the state; scrolling again starts from zero.
    commit(cx, &entity, set(Patch::Reset))?;
    assert_eq!(offset(cx, &entity, VIEWPORT), None);
    let containers = cx.update(|_, cx| entity.read(cx).renderer.scroll_containers());
    assert_eq!(containers, 0);
    // Without scroll the view no longer takes wheel input.
    wheel(cx, viewport.center(), pixels(0.0, -120.0));
    commit(cx, &entity, set(Patch::Set(Scroll::Vertical)))?;
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.0)));
    wheel(cx, viewport.center(), pixels(0.0, -120.0));
    // Destroying the container drops its state with it.
    commit(cx, &entity, detach_and_destroy(0, [VIEWPORT]))?;
    assert_eq!(offset(cx, &entity, VIEWPORT), None);
    let (containers, derived) = cx.update(|_, cx| {
        let renderer = &entity.read(cx).renderer;
        (renderer.scroll_containers(), renderer.derived_nodes())
    });
    assert_eq!((containers, derived), (0, 1));
    Ok(())
}

/// The inner scroll container of `nested`.
const INNER: u64 = 65538;

/// A vertical container holding, first, a 100pt-tall inner container scrolling along
/// `inner` over 900pt of content, then nine 100pt rows: 1,000pt in a 200pt viewport.
fn nested(inner: Scroll) -> Vec<Op> {
    const INNER_CONTENT: u64 = 65539;
    const FIRST_TILE: u64 = 65540;
    const FIRST_OUTER_ROW: u64 = 65549;
    // A horizontal container lays its content along x, as ScrollView does.
    let direction = (inner == Scroll::Horizontal).then_some(dekto_core::Direction::Row);
    let mut ops = vec![
        view(VIEWPORT, scroller(Scroll::Vertical, sized_height(200.0))),
        view(CONTENT, never_shrinks(Style::default())),
        view(
            INNER,
            scroller(
                inner,
                Style {
                    direction,
                    ..sized(300.0, 100.0)
                },
            ),
        ),
        view(
            INNER_CONTENT,
            never_shrinks(Style {
                direction,
                ..Style::default()
            }),
        ),
    ];
    for tile in 0..9 {
        ops.push(view(FIRST_TILE + tile, never_shrinks(sized(100.0, 100.0))));
        ops.push(append(INNER_CONTENT, FIRST_TILE + tile));
    }
    ops.push(append(INNER, INNER_CONTENT));
    ops.push(append(CONTENT, INNER));
    for index in 0..9 {
        ops.push(view(FIRST_OUTER_ROW + index, styled(sized_height(100.0))));
        ops.push(append(CONTENT, FIRST_OUTER_ROW + index));
    }
    ops.push(append(VIEWPORT, CONTENT));
    ops.push(append(0, VIEWPORT));
    ops
}

#[::core::prelude::v1::test]
fn wheel_input_goes_to_the_innermost_container_and_chains_at_edges() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, nested(Scroll::Horizontal))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    // Over the inner container, near the viewport's top-left corner.
    let over_inner = viewport.origin + point(px(10.0), px(10.0));
    // A vertical delta passes through the horizontal container to the outer one.
    wheel(cx, over_inner, pixels(0.0, -50.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(0.0, 0.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 50.0)));
    // A horizontal delta stays in the inner container.
    wheel(cx, over_inner, pixels(-100.0, 0.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(100.0, 0.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 50.0)));
    // Past the inner edge the remainder goes outwards, where nothing scrolls along x.
    wheel(cx, over_inner, pixels(-1_000.0, -10.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(600.0, 0.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 60.0)));
    // Outside the inner container only the outer one moves.
    let below_inner = viewport.origin + point(px(10.0), px(150.0));
    wheel(cx, below_inner, pixels(-20.0, -20.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(600.0, 0.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 80.0)));
    Ok(())
}

#[::core::prelude::v1::test]
fn nested_containers_on_one_axis_chain_the_remainder() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, nested(Scroll::Vertical))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    let over_inner = viewport.origin + point(px(10.0), px(10.0));
    // The inner container, 100pt over 900pt, takes up to 800pt before passing on.
    wheel(cx, over_inner, pixels(0.0, -700.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(0.0, 700.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.0)));
    wheel(cx, over_inner, pixels(0.0, -150.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(0.0, 800.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 50.0)));
    // Back up: the innermost container that can move is the inner one again.
    wheel(cx, over_inner, pixels(0.0, 30.0));
    assert_eq!(offset(cx, &entity, INNER), Some(point(0.0, 770.0)));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 50.0)));
    Ok(())
}

#[::core::prelude::v1::test]
fn line_deltas_use_gpuis_line_height_and_pixels_are_exact() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, list(200.0, 50, 20.0, false))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    // What GPUI's scrollable `div` multiplies line deltas by in this window.
    let line_height = f32::from(cx.update(|window, _| window.line_height()));
    assert!(line_height > 0.0);
    wheel(cx, viewport.center(), ScrollDelta::Lines(point(0.0, -2.0)));
    assert_eq!(
        offset(cx, &entity, VIEWPORT),
        Some(point(0.0, 2.0 * line_height))
    );
    wheel(cx, viewport.center(), pixels(0.0, -12.5));
    assert_eq!(
        offset(cx, &entity, VIEWPORT),
        Some(point(0.0, 2.0 * line_height + 12.5))
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn hits_honour_scroll_offsets_and_clips() -> TestResult {
    const HEADER: u64 = 65700;
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event.node)),
            window,
            cx,
        )
    });
    let mut ops = list(200.0, 20, 20.0, true);
    ops.push(view(HEADER, pressable(sized_height(50.0))));
    ops.push(Op::Insert {
        parent: id(0),
        child: id(HEADER),
        before: id(VIEWPORT),
    });
    commit(cx, &entity, ops)?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    wheel(cx, viewport.center(), pixels(0.0, -30.0));
    // Row 1 spans content 20..40, now viewport −10..10: partly scrolled out of view.
    let row = bounds_of(cx, &entity, FIRST_ROW + 1)?;
    assert_eq!(row.top(), viewport.top() - px(10.0));
    let x = viewport.left() + px(10.0);
    cx.simulate_click(point(x, viewport.top() + px(5.0)), Modifiers::default());
    // Above the viewport row 1's box is clipped away; the header beneath gets the press.
    cx.simulate_click(point(x, viewport.top() - px(5.0)), Modifiers::default());
    cx.simulate_click(point(x, viewport.top() + px(15.0)), Modifiers::default());
    // Below the viewport nothing scrolled-out is hit.
    cx.simulate_click(point(x, viewport.bottom() + px(5.0)), Modifiers::default());
    assert_eq!(
        events.borrow().as_slice(),
        [id(FIRST_ROW + 1), id(HEADER), id(FIRST_ROW + 2)]
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn overflow_hidden_clips_paint_and_hits_to_the_padding_box() -> TestResult {
    const CLIPPER: u64 = 65536;
    const CHILD: u64 = 65537;
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event.node)),
            window,
            cx,
        )
    });
    let child_color = dekto_core::Color::from([10, 200, 30, 255]);
    commit(
        cx,
        &entity,
        vec![
            view(
                CLIPPER,
                styled(Style {
                    overflow: Some(Overflow::Hidden),
                    border_width: Some(dekto_core::Edges::all(number(4.0))),
                    border_color: Some([0, 0, 0, 255].into()),
                    border_radius: Some(dekto_core::Corners::all(number(12.0))),
                    ..sized(100.0, 100.0)
                }),
            ),
            view(
                CHILD,
                pressable(Style {
                    background: Some(child_color.into()),
                    shrink: Some(number(0.0)),
                    ..sized(300.0, 300.0)
                }),
            ),
            append(CLIPPER, CHILD),
            append(0, CLIPPER),
        ],
    )?;
    let clipper = bounds_of(cx, &entity, CLIPPER)?;
    // The child keeps its full layout box; paint is masked to the padding box.
    assert_eq!(
        bounds_of(cx, &entity, CHILD)?.size,
        size(px(300.0), px(300.0))
    );
    let padding = Bounds {
        origin: clipper.origin + point(px(4.0), px(4.0)),
        size: size(px(92.0), px(92.0)),
    };
    let scale = cx.update(|window, _| window.scale_factor());
    let fill = crate::style::color(child_color);
    let masks: Vec<_> = cx
        .update(|window, _| window.painted_quads())
        .iter()
        .filter(|quad| quad.background == fill.into())
        .map(|quad| quad.content_mask.bounds)
        .collect();
    // GPUI content masks are rectangles: rounded corners do not clip (documented gap).
    assert_eq!(masks, [padding.scale(scale)]);
    cx.simulate_click(point(px(150.0), px(150.0)), Modifiers::default());
    assert!(events.borrow().is_empty(), "outside the clip");
    cx.simulate_click(point(px(50.0), px(50.0)), Modifiers::default());
    assert_eq!(events.borrow().as_slice(), [id(CHILD)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn indicator_tracks_the_offset_and_appears_only_on_overflow() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(cx, &entity, list(200.0, 50, 20.0, false))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    let scale = cx.update(|window, _| window.scale_factor());
    let bar = |cx: &mut VisualTestContext| -> Vec<Bounds<gpui::ScaledPixels>> {
        let color = super::scroll_indicators::KNOB_LIGHT;
        cx.update(|window, _| window.painted_quads())
            .iter()
            .filter(|quad| quad.background == color.into())
            .map(|quad| quad.bounds)
            .collect()
    };
    let at_top = bar(cx);
    let [thumb] = at_top.as_slice() else {
        return Err(format!("one bar expected, found {at_top:?}").into());
    };
    // 3pt thick, 2pt from the right and top edges; (200 − 4) × 200 / 1000 long.
    assert_eq!(thumb.right(), (viewport.right() - px(2.0)).scale(scale));
    assert_eq!(thumb.top(), (viewport.top() + px(2.0)).scale(scale));
    assert!((thumb.size.height.0 / scale - 39.2).abs() < 1.0);
    // The bar is drawn inside the container's own clip, its padding box.
    let color = super::scroll_indicators::KNOB_LIGHT;
    let masks: Vec<_> = cx
        .update(|window, _| window.painted_quads())
        .iter()
        .filter(|quad| quad.background == color.into())
        .map(|quad| quad.content_mask.bounds)
        .collect();
    assert_eq!(masks, [viewport.scale(scale)]);
    wheel(cx, viewport.center(), pixels(0.0, -10_000.0));
    let at_bottom = bar(cx);
    let [thumb] = at_bottom.as_slice() else {
        return Err(format!("one bar expected, found {at_bottom:?}").into());
    };
    assert_eq!(thumb.bottom(), (viewport.bottom() - px(2.0)).scale(scale));
    // Content that fits draws no bar.
    commit(
        cx,
        &entity,
        detach_and_destroy(CONTENT, FIRST_ROW + 5..FIRST_ROW + 50),
    )?;
    assert!(bar(cx).is_empty());
    Ok(())
}

/// Counters spent by one wheel event on a mounted `rows`-row list, and the rows painted.
fn scroll_frame(rows: usize) -> Result<(Counters, Vec<usize>, u64), Box<dyn Error>> {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let list = crate::shapes::scroll_list(rows, id(0), 0)?;
    for batch in &list.batches {
        commit(cx, &entity, batch.ops.clone())?;
    }
    let viewport = painted(cx, &entity, list.viewport).ok_or("viewport not painted")?;
    // A first input settles the order check, which runs once per layout generation.
    wheel(cx, viewport.center(), pixels(0.0, -1_000.0));
    let revision = cx.update(|_, cx| entity.read(cx).tree(cx).revision());
    let frames = cx.update(|_, cx| entity.read(cx).renderer.frames());
    let before = counters(cx, &entity);
    wheel(cx, viewport.center(), pixels(0.0, -1_000.0));
    let work = difference(before, counters(cx, &entity));
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.frames()),
        frames + 1
    );
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).tree(cx).revision()),
        revision
    );
    let painted_rows: Vec<usize> = list
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| painted(cx, &entity, **row).is_some())
        .map(|(index, _)| index)
        .collect();
    // The painted rows are one run that covers the viewport.
    let (Some(&top_row), Some(&bottom_row)) = (painted_rows.first(), painted_rows.last()) else {
        return Err("no rows painted".into());
    };
    assert_eq!(painted_rows.len(), bottom_row - top_row + 1);
    let row_bounds = |cx: &mut VisualTestContext, index: usize| {
        list.rows
            .get(index)
            .and_then(|&row| painted(cx, &entity, row))
            .ok_or("row not painted")
    };
    let first_bounds = row_bounds(cx, top_row)?;
    let last_bounds = row_bounds(cx, bottom_row)?;
    assert!(first_bounds.top() <= viewport.top() && last_bounds.bottom() >= viewport.bottom());
    Ok((work, painted_rows, revision))
}

fn difference(before: Counters, after: Counters) -> Counters {
    Counters {
        split_computes: after.split_computes - before.split_computes,
        toolbar_computes: after.toolbar_computes - before.toolbar_computes,
        a11y_builds: after.a11y_builds - before.a11y_builds,
        a11y_listeners: after.a11y_listeners - before.a11y_listeners,
        styled: after.styled - before.styled,
        layout_writes: after.layout_writes - before.layout_writes,
        child_reads: after.child_reads - before.child_reads,
        paragraphs: after.paragraphs - before.paragraphs,
        shapes: after.shapes - before.shapes,
        measures: after.measures - before.measures,
        painted: after.painted - before.painted,
        growth: after.growth - before.growth,
        extent_reads: after.extent_reads - before.extent_reads,
        list_rebuilds: after.list_rebuilds - before.list_rebuilds,
        list_rows: after.list_rows - before.list_rows,
        growth_child_reads: after.growth_child_reads - before.growth_child_reads,
        input_reveals: after.input_reveals - before.input_reveals,
        layer_order_reads: after.layer_order_reads - before.layer_order_reads,
        scroll_requests: after.scroll_requests - before.scroll_requests,
        layout_events: after.layout_events - before.layout_events,
        recolored: after.recolored - before.recolored,
    }
}

#[::core::prelude::v1::test]
fn a_scroll_frame_paints_visible_rows_only_and_does_no_layout() -> TestResult {
    let (small, small_rows, _) = scroll_frame(5_000)?;
    let (large, large_rows, _) = scroll_frame(20_000)?;
    // Same offset, same rows: the work is independent of the list's length.
    assert_eq!(small_rows, large_rows);
    assert_eq!(small.painted, large.painted);
    // Root, viewport and content, then a view per painted row and its paragraph, unless
    // the paragraph, inset by the row's padding, misses the clip at an edge.
    let rows = small_rows.len() as u64;
    assert!(
        small.painted <= 3 + 2 * rows && small.painted + 2 >= 3 + 2 * rows,
        "{small:?}"
    );
    // The window shows about 45 rows of a 5,000 or 20,000-row list.
    assert!(rows < 60, "{small_rows:?}");
    // Two binary searches (about log2 of the row count each) plus one clip test per
    // candidate row and per row's paragraph; four more probes for four times the rows.
    assert!(large.extent_reads <= 2 * 16 + 2 * (rows + 2), "{large:?}");
    assert!(
        large.extent_reads - small.extent_reads <= 4,
        "{small:?} {large:?}"
    );
    for work in [small, large] {
        assert_eq!(
            Counters {
                painted: 0,
                extent_reads: 0,
                ..work
            },
            Counters::default(),
            "a scroll frame converts no styles, writes no layout and shapes no text"
        );
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn out_of_order_children_fall_back_to_testing_every_child() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = list(100.0, 40, 20.0, false);
    // The last row moves up into view with a negative margin, ahead of rows 5..38.
    let last = FIRST_ROW + 39;
    let created = ops
        .iter_mut()
        .find(|op| matches!(op, Op::Create { id: node, .. } if *node == id(last)))
        .ok_or("last row")?;
    *created = view(
        last,
        styled(Style {
            margin: Some(super::support::margins([
                dekto_core::Finite::new(-700.0)?,
                dekto_core::Finite::new(0.0)?,
                dekto_core::Finite::new(0.0)?,
                dekto_core::Finite::new(0.0)?,
            ])),
            ..sized_height(20.0)
        }),
    );
    let before = counters(cx, &entity);
    commit(cx, &entity, ops)?;
    let work = difference(before, counters(cx, &entity));
    let painted_rows: Vec<u64> = (0..40)
        .filter(|&row| painted(cx, &entity, id(FIRST_ROW + row)).is_some())
        .collect();
    // Row 5 starts exactly at the viewport's bottom edge; the clip test is inclusive.
    assert_eq!(painted_rows, [0, 1, 2, 3, 4, 5, 39]);
    // One order check plus one clip test per child: linear, as there is no order.
    assert!(work.extent_reads >= 2 * 40, "{work:?}");
    Ok(())
}

/// A 400pt-wide paragraph aligned by `align`, 10pt glyphs of 6pt advance in the test
/// text system, reading `aa` then pressable spans `bb` and `cc`.
fn aligned(align: dekto_core::TextAlign) -> Vec<Op> {
    aligned_in(400.0, align, ["aa", "bb"])
}

/// `aligned` at `width`, with the leading text and first span replaced.
fn aligned_in(width: f64, align: dekto_core::TextAlign, [lead, first]: [&str; 2]) -> Vec<Op> {
    vec![
        view(
            65536,
            styled(Style {
                width: Some(points(width)),
                ..Style::default()
            }),
        ),
        text(
            65537,
            styled(Style {
                text_align: Some(align),
                font_size: Some(number(10.0)),
                ..Style::default()
            }),
        ),
        raw(65538, lead),
        text(65539, pressable(Style::default())),
        raw(65540, first),
        text(65541, pressable(Style::default())),
        raw(65542, "cc"),
        append(65539, 65540),
        append(65541, 65542),
        append(65537, 65538),
        append(65537, 65539),
        append(65537, 65541),
        append(65536, 65537),
        append(0, 65536),
    ]
}

#[::core::prelude::v1::test]
fn presses_on_aligned_text_resolve_where_the_glyphs_are_painted() -> TestResult {
    // "aabbcc" is 36pt wide: centred it starts at 182, end-aligned at 364.
    for (align, start) in [
        (dekto_core::TextAlign::Start, 0.0),
        (dekto_core::TextAlign::Center, 182.0),
        (dekto_core::TextAlign::End, 364.0),
    ] {
        let events = Rc::new(RefCell::new(Vec::new()));
        let emitted = events.clone();
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event.node)),
                window,
                cx,
            )
        });
        commit(cx, &entity, aligned(align))?;
        let paragraph = bounds_of(cx, &entity, 65537)?;
        let y = paragraph.center().y;
        for (x, target) in [(start + 15.0, Some(65539)), (start + 27.0, Some(65541))] {
            events.borrow_mut().clear();
            cx.simulate_click(point(px(x), y), Modifiers::default());
            assert_eq!(
                events.borrow().first().copied(),
                target.map(id),
                "{align:?} at {x}"
            );
        }
        // Over the leading "aa" no span is pressed.
        events.borrow_mut().clear();
        cx.simulate_click(point(px(start + 3.0), y), Modifiers::default());
        assert!(events.borrow().is_empty(), "{align:?}");
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn each_wrapped_row_of_aligned_text_has_its_own_shift() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event.node)),
            window,
            cx,
        )
    });
    // 60pt fits ten 6pt glyphs: "aaaa bbbb " fills row one, "cc" is centred on row two.
    commit(
        cx,
        &entity,
        aligned_in(60.0, dekto_core::TextAlign::Center, ["aaaa ", "bbbb "]),
    )?;
    let lines = cx
        .update(|_, cx| entity.read(cx).renderer.painted_lines(id(65537)))
        .ok_or("paragraph lines")?;
    let line_height = lines.line_height;
    let wraps: Vec<usize> = lines
        .lines
        .iter()
        .map(|line| line.wrap_boundaries.len())
        .collect();
    assert_eq!(wraps, [1], "one wrap expected");
    let paragraph = bounds_of(cx, &entity, 65537)?;
    let second_row = paragraph.top() + line_height * 1.5;
    // "cc" is 12pt centred in 60pt: 24..36.
    cx.simulate_click(point(px(30.0), second_row), Modifiers::default());
    assert_eq!(events.borrow().as_slice(), [id(65541)]);
    Ok(())
}

#[::core::prelude::v1::test]
fn precise_list_passes_fractional_edge_remainder_to_ordinary_scroll_view() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut ops = nested(Scroll::Vertical);
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(INNER)
        {
            props.scroll = Scroll::None;
            props.list = Some(Box::new(dekto_core::ListConfig {
                outline: false,
                row_metadata: dekto_core::ListMetadata::default(),
                reorder: false,
                selection: None,
                windowed: false,
                axis: dekto_core::ListAxis::Vertical,
                extent: dekto_core::ListExtent::Fixed(dekto_core::ItemExtent::new(16_777_215.75)?),
                overscan: Some(dekto_core::Overscan::new(0.0)?),
                stick_to_end: false,
            }));
        }
    }
    commit(cx, &entity, ops)?;
    let over_inner = bounds_of(cx, &entity, VIEWPORT)?.origin + point(px(10.0), px(10.0));
    wheel(cx, over_inner, pixels(0.0, -16_777_115.0));
    wheel(cx, over_inner, pixels(0.0, -1.25));
    assert_eq!(offset(cx, &entity, VIEWPORT), Some(point(0.0, 0.5)));
    assert_eq!(
        cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .logical_scroll_offset(id(INNER))
            .map(|offset| offset.y.to_bits())),
        Some(16_777_115.75_f64.to_bits())
    );
    Ok(())
}
