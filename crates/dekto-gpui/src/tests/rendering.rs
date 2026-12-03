use super::*;

#[::core::prelude::v1::test]
fn layout_click_detach_and_fatal_apply() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    let mut fixture = fixtures::click().into_iter();
    commit(cx, &view, fixture.next().ok_or("mount")?)?;
    assert_eq!(
        painted(cx, &view, id(65537)),
        Some(Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(50.0), px(40.0))
        })
    );
    assert!(painted(cx, &view, id(65538)).is_none());
    cx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
    assert_eq!(
        events.borrow().as_slice(),
        [Event {
            node: id(65537),
            kind: EventKind::Press
        }]
    );
    cx.simulate_click(point(px(300.0), px(300.0)), Modifiers::default());
    assert_eq!(events.borrow().len(), 1);
    assert!(commit(cx, &view, fixture.next().ok_or("rejected destroy")?).is_err());
    commit(cx, &view, fixture.next().ok_or("ignored detach")?)?;
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(painted(cx, &view, id(65537)).is_some());
    Ok(())
}

#[::core::prelude::v1::test]
fn row_padding_gap_and_percent_bounds() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    mount(cx, &view, fixtures::row())?;
    assert_eq!(
        painted(cx, &view, id(65537)),
        Some(Bounds {
            origin: point(px(10.0), px(40.0)),
            size: size(px(45.0), px(20.0))
        })
    );
    assert_eq!(
        painted(cx, &view, id(65538)),
        Some(Bounds {
            origin: point(px(75.0), px(40.0)),
            size: size(px(45.0), px(20.0))
        })
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn right_click_and_pointer_release_outside_do_not_activate() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    mount(cx, &view, fixtures::button())?;
    cx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(px(10.0), px(10.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    cx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(px(200.0), px(200.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_down(
        point(px(10.0), px(10.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(px(10.0), px(10.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    assert!(events.borrow().is_empty());
    cx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
    assert_eq!(events.borrow().len(), 1);
    Ok(())
}

#[::core::prelude::v1::test]
fn inline_span_click_wins_and_text_resets_view_text_style() -> TestResult {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    mount(cx, &view, fixtures::inline_spans())?;
    // NoopTextSystem advances each BMP glyph by 0.6 * font_size (verified in pinned source).
    cx.simulate_click(point(px(12.0), px(8.0)), Modifiers::default());
    assert_eq!(
        events.borrow().as_slice(),
        [Event {
            node: id(65539),
            kind: EventKind::Press
        }]
    );
    cx.simulate_click(point(px(2.0), px(8.0)), Modifiers::default());
    assert_eq!(
        events.borrow().last().map(|event| event.node),
        Some(id(65537))
    );
    assert_eq!(events.borrow().len(), 2);
    Ok(())
}
