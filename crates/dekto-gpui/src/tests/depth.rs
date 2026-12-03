use super::*;

#[::core::prelude::v1::test]
fn guaranteed_depth_draw_and_drop_on_required_stack() -> TestResult {
    for paragraph in [false, true] {
        std::thread::Builder::new()
            .stack_size(REQUIRED_STACK_BYTES)
            .spawn(move || draw_chain(dekto_core::MAX_DEPTH as u64, paragraph))?
            .join()
            .map_err(|_| "draw worker panicked")?;
    }
    Ok(())
}

fn draw_chain(depth: u64, paragraph: bool) {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    assert!(mount(cx, &view, fixtures::chain(depth, paragraph)).is_ok());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(painted(cx, &view, id(65536)).is_some());
}
