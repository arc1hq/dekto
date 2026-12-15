//! Native modal motion uses the executor clock, including exits without drawing.
use super::{fixtures::*, *};
use dekto_core::{Color, Layer, LayerAnimation, ModalLayer, Patch, PropsPatch};
use std::{cell::RefCell, time::Duration};

fn declaration(animation: LayerAnimation, open: bool) -> Layer {
    Layer::Modal(ModalLayer { animation, open })
}

fn modal(animation: LayerAnimation) -> Props {
    Props {
        view: declaration(animation, true).into(),
        style: Style {
            background: Some(Color::from([255, 0, 0, 255]).into()),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    }
}

fn toggle(node: u64, animation: LayerAnimation, open: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: Patch::Set(declaration(animation, open)).into(),
            ..PropsPatch::default()
        },
    }
}

/// Advances the fake clock and runs every task it made ready, without settling the
/// executor, so a test sees each animation sample. The layer motion tests here, in
/// their child modules and in `sheet_a11y` share it; [`crate::tests::advance`] also
/// settles.
pub(super) fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
}

/// Asks the window to redraw; the test harness draws it before the update returns.
pub(super) fn frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.refresh());
}

/// The alpha of the last saturated quad painted, the modal fill under test, or 0.
pub(super) fn alpha(cx: &mut gpui::VisualTestContext) -> f32 {
    cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| quad.background.as_solid())
            .filter(|color| color.s > 0.9)
            .map(|color| color.a)
            .next_back()
            .unwrap_or(0.0)
    })
}

#[test]
fn fade_samples_enter_exit_and_show_completion_without_layout_work() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &view,
        vec![view_op(modal(LayerAnimation::Fade)), append(0, 65536)],
    )?;
    assert_eq!(alpha(cx).to_bits(), 0.0_f32.to_bits());
    assert!(events.borrow().is_empty());
    let before = cx.update(|_, cx| view.read(cx).renderer.counters());
    advance(cx, 100);
    frame(cx);
    assert!((alpha(cx) - gpui::ease_out_quint()(0.5)).abs() < 0.001);
    assert!(events.borrow().is_empty());
    advance(cx, 100);
    frame(cx);
    assert_eq!(alpha(cx).to_bits(), 1.0_f32.to_bits());
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    let delta = cx.update(|_, cx| view.read(cx).renderer.counters()) - before;
    assert_eq!(delta.layout_writes, 0);
    assert_eq!(delta.styled, 0);
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Fade, false)])?;
    advance(cx, 100);
    frame(cx);
    assert!((alpha(cx) - 0.75).abs() < 0.001);
    advance(cx, 100);
    frame(cx);
    assert_eq!(alpha(cx).to_bits(), 0.0_f32.to_bits());
    assert_eq!(*events.borrow(), vec![EventKind::Show, EventKind::Dismiss]);
    cx.update(gpui::Window::simulate_next_frame);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    Ok(())
}

fn view_op(props: Props) -> Op {
    view(65536, props)
}

#[test]
fn reopen_cancels_and_destroy_forgets() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &view,
        vec![view_op(modal(LayerAnimation::Fade)), append(0, 65536)],
    )?;
    advance(cx, 200);
    frame(cx);
    events.borrow_mut().clear();
    // App updates don't draw a window; dismiss must come from the timer alone.
    cx.cx.update(|cx| {
        view.update(cx, |surface, cx| {
            surface.apply(batch(vec![toggle(65536, LayerAnimation::Fade, false)]), cx)
        })
    })?;
    advance(cx, 199);
    assert!(events.borrow().is_empty());
    advance(cx, 1);
    assert_eq!(*events.borrow(), vec![EventKind::Dismiss]);
    events.borrow_mut().clear();
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Fade, true)])?;
    advance(cx, 200);
    frame(cx);
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Fade, false)])?;
    advance(cx, 100);
    frame(cx);
    assert!((alpha(cx) - 0.75).abs() < 0.001);
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Fade, true)])?;
    assert!((alpha(cx) - 0.75).abs() < 0.001);
    events.borrow_mut().clear();
    advance(cx, 100);
    frame(cx);
    assert!((alpha(cx) - (0.75 + 0.25 * gpui::ease_out_quint()(0.5))).abs() < 0.001);
    assert!(events.borrow().is_empty());
    advance(cx, 100);
    frame(cx);
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Fade, false)])?;
    commit(
        cx,
        &view,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(65536),
            },
            Op::Destroy { id: id(65536) },
        ],
    )?;
    events.borrow_mut().clear();
    advance(cx, 500);
    assert!(events.borrow().is_empty());
    assert!(
        cx.cx
            .read(|cx| view.read(cx).renderer.modal_deadline())
            .is_none()
    );
    Ok(())
}

fn click(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    position: (f32, f32),
) -> Option<NodeId> {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            let position = gpui::point(gpui::px(position.0), gpui::px(position.1));
            surface.renderer.press(surface.tree(cx), position);
            surface
                .renderer
                .release(surface.tree(cx), position, true)
                .target
        })
    })
}

#[test]
fn slide_translates_paint_and_hits_but_occludes_the_whole_window_until_exit() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![
            view_op(modal(LayerAnimation::Slide)),
            append(0, 65536),
            fixtures::view(65537, pressable(sized(100.0, 100.0))),
            append(65536, 65537),
            fixtures::view(65538, pressable(sized(640.0, 480.0))),
            append(0, 65538),
        ],
    )?;
    let height = cx.update(|window, _| f32::from(window.viewport_size().height));
    assert!(
        (f32::from(
            painted(cx, &view, id(65537))
                .ok_or("missing child")?
                .origin
                .y
        ) - height)
            .abs()
            < 0.001
    );
    advance(cx, 150);
    frame(cx);
    let offset = height * (1.0 - gpui::ease_out_quint()(0.5));
    assert!(
        (f32::from(
            painted(cx, &view, id(65537))
                .ok_or("missing child")?
                .origin
                .y
        ) - offset)
            .abs()
            <= 0.5 / cx.update(|window, _| window.scale_factor())
    );
    assert_eq!(click(cx, &view, (10.0, offset + 10.0)), Some(id(65537)));
    advance(cx, 150);
    frame(cx);
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Slide, false)])?;
    advance(cx, 125);
    frame(cx);
    assert!(
        (f32::from(
            painted(cx, &view, id(65537))
                .ok_or("missing child")?
                .origin
                .y
        ) - height * 0.25)
            .abs()
            < 0.001
    );
    assert_eq!(click(cx, &view, (10.0, 10.0)), None);
    advance(cx, 125);
    frame(cx);
    assert_eq!(click(cx, &view, (10.0, 10.0)), Some(id(65538)));
    Ok(())
}

#[test]
fn reduce_motion_snaps_and_hidden_enters_request_no_frames() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (view, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    cx.update(|_, cx| cx.set_reduce_motion(true));
    commit(
        cx,
        &view,
        vec![view_op(modal(LayerAnimation::Fade)), append(0, 65536)],
    )?;
    assert_eq!(alpha(cx).to_bits(), 1.0_f32.to_bits());
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    cx.cx.update(|cx| {
        view.update(cx, |surface, cx| {
            surface.apply(batch(vec![toggle(65536, LayerAnimation::Fade, false)]), cx)
        })
    })?;
    assert_eq!(*events.borrow(), vec![EventKind::Show, EventKind::Dismiss]);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    commit(
        cx,
        &view,
        vec![
            Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            },
            toggle(65536, LayerAnimation::Fade, true),
        ],
    )?;
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    advance(cx, 1000);
    assert_eq!(*events.borrow(), vec![EventKind::Show, EventKind::Dismiss]);
    Ok(())
}

#[test]
fn simultaneous_closes_share_one_timer_and_earliest_deadline_rearms_it() -> TestResult {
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
    commit(
        cx,
        &entity,
        vec![
            view(65536, modal(LayerAnimation::Fade)),
            append(0, 65536),
            view(65537, modal(LayerAnimation::Slide)),
            append(0, 65537),
        ],
    )?;
    advance(cx, 300);
    frame(cx);
    events.borrow_mut().clear();
    cx.cx.update(|cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                batch(vec![
                    toggle(65536, LayerAnimation::Fade, false),
                    toggle(65537, LayerAnimation::Slide, false),
                ]),
                cx,
            )
        })
    })?;
    assert_eq!(cx.cx.read(|cx| entity.read(cx).modal_timer.starts), 1);
    advance(cx, 200);
    assert_eq!(
        *events.borrow(),
        vec![Event {
            node: id(65536),
            kind: EventKind::Dismiss
        }]
    );
    assert_eq!(cx.cx.read(|cx| entity.read(cx).modal_timer.starts), 2);
    advance(cx, 50);
    assert_eq!(
        events.borrow().last(),
        Some(&Event {
            node: id(65537),
            kind: EventKind::Dismiss
        })
    );
    assert!(
        cx.cx
            .read(|cx| entity.read(cx).renderer.modal_deadline())
            .is_none()
    );
    assert_eq!(cx.cx.read(|cx| entity.read(cx).modal_timer.starts), 2);
    Ok(())
}

#[test]
fn dismiss_timer_runs_with_drawing_disabled() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    commit(
        cx,
        &entity,
        vec![view(65536, modal(LayerAnimation::Fade)), append(0, 65536)],
    )?;
    advance(cx, 200);
    frame(cx);
    events.borrow_mut().clear();
    cx.cx.skip_drawing();
    cx.cx.update(|cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(batch(vec![toggle(65536, LayerAnimation::Fade, false)]), cx)
        })
    })?;
    let before = cx.cx.read(|cx| entity.read(cx).renderer.counters());
    advance(cx, 199);
    assert!(events.borrow().is_empty());
    advance(cx, 1);
    assert_eq!(*events.borrow(), vec![EventKind::Dismiss]);
    assert_eq!(cx.cx.read(|cx| entity.read(cx).renderer.counters()), before);
    Ok(())
}

#[test]
fn hidden_enter_waits_for_first_draw_and_close_interrupts_from_displayed_opacity() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let captured = events.clone();
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        surface(
            Rc::new(move |event| captured.borrow_mut().push(event.kind)),
            window,
            cx,
        )
    });
    let mut props = modal(LayerAnimation::Fade);
    props.hidden = true;
    commit(cx, &entity, vec![view(65536, props), append(0, 65536)])?;
    advance(cx, 1000);
    frame(cx);
    assert!(events.borrow().is_empty());
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(alpha(cx).to_bits(), 0.0_f32.to_bits());
    advance(cx, 100);
    frame(cx);
    let displayed = alpha(cx);
    assert!((displayed - gpui::ease_out_quint()(0.5)).abs() < 0.001);
    commit(
        cx,
        &entity,
        vec![toggle(65536, LayerAnimation::Fade, false)],
    )?;
    assert!((alpha(cx) - displayed).abs() < 0.001);
    advance(cx, 100);
    frame(cx);
    assert!((alpha(cx) - displayed * 0.75).abs() < 0.001);
    advance(cx, 100);
    assert_eq!(*events.borrow(), vec![EventKind::Dismiss]);
    Ok(())
}

#[test]
fn slide_accessibility_uses_unanimated_bounds_and_leaves_at_close_apply() -> TestResult {
    use gpui::accesskit::{NodeId as AccessibilityId, TreeId};
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![view(65536, modal(LayerAnimation::Slide)), append(0, 65536)],
    )?;
    let snapshot = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            let surface = entity.read(cx);
            let update = surface.renderer.accessibility_update(
                surface.tree(cx),
                Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                window.scale_factor(),
            );
            accesskit_consumer::Tree::new(update, true)
        })
    };
    let tree = snapshot(cx);
    let bounds = tree
        .state()
        .node_by_tree_local_id(AccessibilityId(65536), TreeId::ROOT)
        .ok_or("missing modal")?
        .data()
        .bounds()
        .ok_or("missing bounds")?;
    assert_eq!(bounds.y0.to_bits(), 0.0_f64.to_bits());
    advance(cx, 150);
    frame(cx);
    let tree = snapshot(cx);
    assert_eq!(
        tree.state()
            .node_by_tree_local_id(AccessibilityId(65536), TreeId::ROOT)
            .ok_or("missing modal")?
            .data()
            .bounds(),
        Some(bounds)
    );
    commit(
        cx,
        &entity,
        vec![toggle(65536, LayerAnimation::Slide, false)],
    )?;
    assert!(painted(cx, &entity, id(65536)).is_some());
    let tree = snapshot(cx);
    assert!(
        tree.state()
            .node_by_tree_local_id(AccessibilityId(65536), TreeId::ROOT)
            .is_none()
    );
    Ok(())
}

#[test]
fn redraw_modal_deadline_draws_without_input() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &view,
        vec![view_op(modal(LayerAnimation::Fade)), append(0, 65536)],
    )?;
    advance(cx, 200);
    frame(cx);
    commit(cx, &view, vec![toggle(65536, LayerAnimation::Fade, false)])?;
    let before = cx.update(|_, cx| view.read(cx).renderer.frames());
    advance(cx, 200);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| view.read(cx).renderer.frames()) > before);
    assert_eq!(alpha(cx).to_bits(), 0.0_f32.to_bits());
    Ok(())
}

#[path = "sheet_motion.rs"]
mod sheet_motion;

#[path = "layer_motion.rs"]
mod layer_motion;

#[path = "sheet_layout.rs"]
mod sheet_layout;
