use super::*;

#[::core::prelude::v1::test]
fn hidden_containers_and_paragraphs_have_no_layout_or_targets() -> TestResult {
    for paragraph in [false, true] {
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
        let mut fixture = fixtures::hidden(paragraph).into_iter();
        commit(cx, &view, fixture.next().ok_or("mount")?)?;
        assert!(painted(cx, &view, id(65536)).is_none());
        assert!(painted(cx, &view, id(65537)).is_none());
        assert_eq!(
            painted(cx, &view, id(65539))
                .ok_or("visible sibling")?
                .origin
                .y,
            px(0.0)
        );
        cx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
        assert!(events.borrow().is_empty());
        commit(cx, &view, fixture.next().ok_or("reveal")?)?;
        assert!(painted(cx, &view, id(65536)).is_some());
        cx.simulate_click(point(px(10.0), px(10.0)), Modifiers::default());
        assert_eq!(events.borrow().len(), 1);
    }
    Ok(())
}

#[::core::prelude::v1::test]
fn hidden_inline_text_omits_content_runs_and_press_ranges() -> TestResult {
    let mut tree = rooted_tree();
    for ops in fixtures::hidden_inline() {
        tree.apply(batch(ops))?;
    }
    let result = paragraph(tree.get(id(65536)).ok_or("paragraph")?);
    assert_eq!(result.content, "visible");
    assert_eq!(result.runs.len(), 1);
    assert!(result.targets.is_empty());
    assert!(result.ranges.is_empty());
    Ok(())
}
