//! Native sheet motion uses the executor clock, including exits without drawing.
use crate::tests::{fixtures::*, *};
use dekto_core::{Color, Layer, Patch, PropsPatch, SheetLayer};
use std::{cell::RefCell, time::Duration};

fn declaration(open: bool) -> Layer {
    Layer::Sheet(SheetLayer { open })
}

fn sheet() -> Props {
    Props {
        view: declaration(true).into(),
        style: Style {
            background: Some(Color::from([255, 0, 0, 255])),
            ..sized(100.0, 100.0)
        }
        .into(),
        ..Props::default()
    }
}

fn toggle(node: u64, open: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: Patch::Set(declaration(open)).into(),
            ..PropsPatch::default()
        },
    }
}

fn advance(cx: &mut gpui::VisualTestContext, milliseconds: u64) {
    cx.background_executor
        .advance_clock(Duration::from_millis(milliseconds));
    while cx.background_executor.tick() {}
}

fn frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.refresh());
}

fn alpha(cx: &mut gpui::VisualTestContext) -> f32 {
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
    commit(cx, &view, vec![view_op(sheet()), append(0, 65536)])?;
    advance(cx, 250);
    frame(cx);
    events.borrow_mut().clear();
    // App updates don't draw a window; dismiss must come from the timer alone.
    cx.cx.update(|cx| {
        view.update(cx, |surface, cx| {
            surface.apply(batch(vec![toggle(65536, false)]), cx)
        })
    })?;
    advance(cx, 199);
    assert!(events.borrow().is_empty());
    advance(cx, 1);
    assert_eq!(*events.borrow(), vec![EventKind::Dismiss]);
    events.borrow_mut().clear();
    commit(cx, &view, vec![toggle(65536, true)])?;
    advance(cx, 250);
    frame(cx);
    commit(cx, &view, vec![toggle(65536, false)])?;
    advance(cx, 100);
    frame(cx);
    assert!((alpha(cx) - 0.75).abs() < 0.001);
    commit(cx, &view, vec![toggle(65536, true)])?;
    assert!((alpha(cx) - 0.75).abs() < 0.001);
    events.borrow_mut().clear();
    advance(cx, 125);
    frame(cx);
    assert!((alpha(cx) - (0.75 + 0.25 * gpui::ease_out_quint()(0.5))).abs() < 0.001);
    assert!(events.borrow().is_empty());
    advance(cx, 125);
    frame(cx);
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    commit(cx, &view, vec![toggle(65536, false)])?;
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
    commit(cx, &view, vec![view_op(sheet()), append(0, 65536)])?;
    assert_eq!(alpha(cx).to_bits(), 1.0_f32.to_bits());
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    cx.cx.update(|cx| {
        view.update(cx, |surface, cx| {
            surface.apply(batch(vec![toggle(65536, false)]), cx)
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
            toggle(65536, true),
        ],
    )?;
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    advance(cx, 1000);
    assert_eq!(*events.borrow(), vec![EventKind::Show, EventKind::Dismiss]);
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
    commit(cx, &entity, vec![view(65536, sheet()), append(0, 65536)])?;
    advance(cx, 250);
    frame(cx);
    events.borrow_mut().clear();
    cx.cx.skip_drawing();
    cx.cx.update(|cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(batch(vec![toggle(65536, false)]), cx)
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
fn show_waits_for_completed_enter_in_a_drawn_frame_and_mount_closed_is_silent() -> TestResult {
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
    let mut closed = sheet();
    closed.layer = Some(Box::new(declaration(false)));
    commit(cx, &entity, vec![view(65536, closed), append(0, 65536)])?;
    advance(cx, 1000);
    frame(cx);
    assert!(events.borrow().is_empty());
    commit(cx, &entity, vec![toggle(65536, true)])?;
    advance(cx, 249);
    frame(cx);
    assert!(events.borrow().is_empty());
    advance(cx, 1);
    assert!(events.borrow().is_empty());
    frame(cx);
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    frame(cx);
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    commit(cx, &entity, vec![toggle(65536, false)])?;
    commit(
        cx,
        &entity,
        vec![Op::Remove {
            parent: id(0),
            child: id(65536),
        }],
    )?;
    events.borrow_mut().clear();
    advance(cx, 200);
    assert!(events.borrow().is_empty());
    assert!(
        cx.cx
            .read(|cx| entity.read(cx).renderer.modal_deadline())
            .is_none()
    );
    Ok(())
}

#[test]
fn sheet_boundary_refreshes_motion_without_activation() -> TestResult {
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
    let setting = Rc::new(std::cell::Cell::new(false));
    let reads = Rc::new(std::cell::Cell::new(0));
    let read_setting = setting.clone();
    let read_count = reads.clone();
    cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            surface.follow_motion(
                crate::motion::Preference::new(move || {
                    read_count.set(read_count.get() + 1);
                    Some(read_setting.get())
                }),
                cx,
            );
        });
    });
    assert_eq!(reads.get(), 1);
    setting.set(true);
    commit(cx, &view, vec![view_op(sheet()), append(0, 65536)])?;
    assert_eq!(reads.get(), 2);
    assert_eq!(alpha(cx).to_bits(), 1.0_f32.to_bits());
    assert_eq!(*events.borrow(), vec![EventKind::Show]);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    // The close must refresh too, even when the cached GPUI value is stale.
    cx.update(|_, cx| cx.set_reduce_motion(false));
    commit(cx, &view, vec![toggle(65536, false)])?;
    assert_eq!(reads.get(), 3);
    assert_eq!(alpha(cx).to_bits(), 0.0_f32.to_bits());
    assert_eq!(*events.borrow(), vec![EventKind::Show, EventKind::Dismiss]);
    assert_eq!(cx.update(gpui::Window::simulate_next_frame), 0);
    Ok(())
}
