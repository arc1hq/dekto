use super::*;

#[::core::prelude::v1::test]
fn invalid_window_geometry_returns_typed_error_before_startup() {
    for width in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let result = run(
            Options {
                width,
                ..Default::default()
            },
            Callbacks {
                event: Box::new(|_| unreachable!("startup must not run")),
                error: Box::new(|_| unreachable!("startup must not run")),
            },
            |_, _| unreachable!("startup must not run"),
            RunHooks::default(),
        );
        assert!(matches!(result, Err(RunError::Size)));
    }
}

#[gpui::test]
fn shutdown_closes_transport_before_one_shot_teardown(cx: &mut TestAppContext) {
    let (sender, receiver) = async_channel::bounded(1);
    let completed = Rc::new(std::cell::Cell::new(0));
    let observed = completed.clone();
    let outcome = Rc::new(RefCell::new(Err(RunError::Size)));
    cx.update(|cx| {
        crate::application::install_shutdown(
            cx,
            receiver,
            outcome,
            Box::new(move |result| {
                assert!(sender.is_closed());
                assert!(matches!(result, Err(RunError::Size)));
                observed.set(observed.get() + 1);
            }),
        );
        let checked = completed.clone();
        cx.on_app_quit(move |_| {
            // All observers return before App::shutdown polls any quit future.
            assert_eq!(checked.get(), 1, "teardown must finish in the observer");
            async {}
        })
        .detach();
        cx.shutdown();
    });
    assert_eq!(completed.get(), 1);
    cx.update(gpui::App::shutdown);
    assert_eq!(completed.get(), 1);
}

#[cfg(feature = "test-support")]
#[::core::prelude::v1::test]
fn headless_observes_applies_errors_and_frozen_revisions() -> TestResult {
    let revisions = Rc::new(RefCell::new(Vec::new()));
    let failures = Rc::new(RefCell::new(Vec::new()));
    let observed = revisions.clone();
    let reported = failures.clone();
    let mut native = crate::headless::Headless::observed(
        |_| {},
        move |error| reported.borrow_mut().push(error),
        RunHooks {
            applied: Some(Box::new(move |revision| {
                observed.borrow_mut().push(revision);
            })),
            ..Default::default()
        },
    )?;
    assert!(matches!(
        native.apply_next(),
        Err(crate::headless::ApplyNextError::Empty)
    ));
    let sender = native.handle();
    sender.submit(batch(vec![]))?;
    native.apply_pending()?;
    sender.submit(batch(vec![Op::Destroy { id: id(99999) }]))?;
    assert!(matches!(
        native.apply_next(),
        Err(crate::headless::ApplyNextError::Rejected(_))
    ));
    sender.submit(batch(vec![]))?;
    native.apply_pending()?;
    assert_eq!(*revisions.borrow(), [2]);
    assert_eq!(failures.borrow().len(), 1);
    assert_eq!(native.inspect(Tree::revision), 2);
    sender.close_submissions();
    assert!(matches!(
        native.apply_next(),
        Err(crate::headless::ApplyNextError::Closed)
    ));
    Ok(())
}
