//! Typed rendering diagnostics: delivery after the frame, per-signature
//! deduplication, reentrant callbacks and the headless capture path.
use super::{fixtures::*, *};
use dekto_core::{ItemExtent, ListAxis, ListConfig, MAX_MAGNITUDE, Overscan, Patch, PropsPatch};

const LIST: u64 = 65_536;
const BAD: u64 = 65_537;
const GOOD: u64 = 65_538;
const TALL: u64 = 70_000;

type Diagnostics = Rc<RefCell<Vec<RenderDiagnostic>>>;

fn invalid() -> RenderDiagnostic {
    RenderDiagnostic::InvalidExtent {
        list: id(LIST),
        row: id(BAD),
    }
}

fn list_style(width: f64) -> Style {
    sized(width, 100.0)
}

/// A measured-list fixture whose row `BAD` stacks two cap-height children, so its
/// intrinsic extent is twice the core magnitude cap: valid input, invalid geometry.
fn over_cap_rows() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    row_metadata: dekto_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: dekto_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                    stick_to_end: false,
                })),
                style: (list_style(200.0)).into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
        view(BAD, Props::default()),
        append(LIST, BAD),
        view(GOOD, styled(sized(10.0, 30.0))),
        append(LIST, GOOD),
    ];
    for child in [TALL, TALL + 1] {
        ops.extend([
            view(child, styled(sized(10.0, MAX_MAGNITUDE))),
            append(BAD, child),
        ]);
    }
    Ok(ops)
}

/// A window whose diagnostics land in the returned log through the production
/// deferred delivery, drawn once with `BAD` measured in estimated mode.
fn measured(
    app: &mut TestAppContext,
    diagnostic: impl Fn(RenderDiagnostic) + 'static,
) -> Result<(gpui::Entity<Surface>, gpui::VisualTestContext), Box<dyn Error>> {
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        let surface = surface(Rc::new(|_| {}), window, cx);
        surface
            .core
            .update(cx, |core, _| core.diagnostic = Rc::new(diagnostic));
        surface
    });
    let mut cx = cx.clone();
    commit(&mut cx, &entity, over_cap_rows()?)?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.renderer.estimate_list(id(LIST), 20.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    Ok((entity, cx))
}

fn recorder() -> (Diagnostics, impl Fn(RenderDiagnostic) + 'static) {
    let log: Diagnostics = Rc::default();
    let sink = log.clone();
    (log, move |diagnostic| sink.borrow_mut().push(diagnostic))
}

/// Cumulative intrinsic row computations of every list in the surface.
fn measurements(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) -> u64 {
    cx.update(|_, cx| entity.read(cx).renderer.measurement_counters())
        .list_measurements
}

/// Asserts the extent the list index holds for `row`; extents here are integral.
fn assert_extent(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
    row: u64,
    expected: f64,
) {
    let MeasuredRow { extent, .. } =
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(row)));
    assert!((extent - expected).abs() < 1e-9, "row {row}: {extent}");
}

fn redraw(cx: &mut gpui::VisualTestContext, entity: &gpui::Entity<Surface>) {
    cx.update(|_, cx| entity.update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();
}

#[::core::prelude::v1::test]
fn an_invalid_extent_reports_once_with_its_list_and_row() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    assert_eq!(*log.borrow(), [invalid()]);
    // The row kept its estimate, is not remeasured, and the valid row measured.
    assert_extent(&mut cx, &entity, BAD, 20.0);
    assert!(
        cx.update(|_, cx| entity.read(cx).renderer.measured_row(id(LIST), id(BAD)))
            .measured
    );
    let layouts = measurements(&mut cx, &entity);
    assert_extent(&mut cx, &entity, GOOD, 30.0);
    for _ in 0..3 {
        redraw(&mut cx, &entity);
    }
    assert_eq!(log.borrow().len(), 1, "later frames must not repeat it");
    assert_eq!(
        measurements(&mut cx, &entity),
        layouts,
        "a rejected row is not retried every frame"
    );
    assert!(!cx.update(|_, cx| entity.read(cx).core.read(cx).failed));
    Ok(())
}

#[::core::prelude::v1::test]
fn a_realized_row_that_grows_past_the_cap_leaves_the_window_safely() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    let resize = |style| Op::Patch {
        id: id(GOOD),
        props: PropsPatch {
            style: Patch::Set(style),
            ..PropsPatch::default()
        },
    };
    // GOOD is measured and linked in the window when its next measurement fails.
    assert!(
        cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)))
            .contains(&id(GOOD))
    );
    // Auto height over two cap-height children: twice the cap.
    let mut ops = vec![resize(
        (Style {
            width: Some(points(10.0)),
            ..Style::default()
        })
        .into(),
    )];
    for child in [TALL + 2, TALL + 3] {
        ops.extend([
            view(child, styled(sized(10.0, MAX_MAGNITUDE))),
            append(GOOD, child),
        ]);
    }
    commit(&mut cx, &entity, ops)?;
    let good = RenderDiagnostic::InvalidExtent {
        list: id(LIST),
        row: id(GOOD),
    };
    assert_eq!(*log.borrow(), [invalid(), good]);
    // The last valid measurement is kept.
    assert_extent(&mut cx, &entity, GOOD, 30.0);
    assert!(
        !cx.update(|_, cx| entity.read(cx).renderer.list_window(id(LIST)))
            .contains(&id(GOOD))
    );
    commit(&mut cx, &entity, vec![resize((sized(10.0, 40.0)).into())])?;
    assert_extent(&mut cx, &entity, GOOD, 40.0);
    assert_eq!(log.borrow().len(), 2);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_remeasure_under_the_same_signature_stays_silent() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    let before = measurements(&mut cx, &entity);
    // A content edit invalidates the row; the width, scale and fonts are unchanged.
    commit(
        &mut cx,
        &entity,
        vec![Op::Patch {
            id: id(TALL),
            props: PropsPatch {
                style: Patch::Set((sized(20.0, MAX_MAGNITUDE)).into()),
                ..PropsPatch::default()
            },
        }],
    )?;
    let after = measurements(&mut cx, &entity);
    assert!(after > before, "the edit must remeasure the row");
    assert_eq!(*log.borrow(), [invalid()]);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_signature_change_reports_again() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    for (width, reports) in [(150.0, 2), (150.0, 2), (200.0, 3)] {
        commit(
            &mut cx,
            &entity,
            vec![Op::Patch {
                id: id(LIST),
                props: PropsPatch {
                    style: Patch::Set((list_style(width)).into()),
                    ..PropsPatch::default()
                },
            }],
        )?;
        assert_eq!(log.borrow().len(), reports, "width {width}");
    }
    // GPUI's test window starts at scale 2.
    cx.update(|window, cx| {
        window.set_scale_factor(1.25);
        entity.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    assert_eq!(*log.borrow(), [invalid(); 4]);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_reentrant_callback_submits_through_the_handle() -> TestResult {
    let (sender, receiver) = async_channel::bounded(64);
    let (quit, quit_receiver) = async_channel::bounded(1);
    let handle = Handle::new(
        sender,
        quit,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    let (log, sink) = recorder();
    let mut app = TestAppContext::single();
    let (entity, mut cx) = measured(&mut app, move |diagnostic| {
        sink(diagnostic);
        // A blocking submit would deadlock if delivery held the main thread's queue
        // consumer; try_send through the production handle must succeed here.
        let reply = batch(vec![Op::Patch {
            id: id(GOOD),
            props: PropsPatch {
                style: Patch::Set((sized(10.0, 45.0)).into()),
                ..PropsPatch::default()
            },
        }]);
        assert!(handle.submit(reply).is_ok());
        handle.quit();
    })?;
    assert_eq!(*log.borrow(), [invalid()]);
    assert!(quit_receiver.try_recv().is_ok());
    let crate::Command::Commit(reply) = receiver.try_recv()? else {
        return Err("the callback submitted a commit".into());
    };
    cx.update(|_, cx| entity.update(cx, |surface, cx| surface.apply(reply, cx)))?;
    cx.run_until_parked();
    assert_extent(&mut cx, &entity, GOOD, 45.0);
    assert_eq!(log.borrow().len(), 1);
    Ok(())
}

#[::core::prelude::v1::test]
fn fatal_errors_still_take_the_apply_path_only() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    let failure = commit(&mut cx, &entity, vec![Op::Destroy { id: id(99_999) }]);
    assert!(failure.is_err());
    assert!(cx.update(|_, cx| entity.read(cx).core.read(cx).failed));
    assert_eq!(
        *log.borrow(),
        [invalid()],
        "an apply error is not a diagnostic"
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn fixed_lists_never_queue_or_deliver_diagnostics() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        let surface = surface(Rc::new(|_| {}), window, cx);
        surface
            .core
            .update(cx, |core, _| core.diagnostic = Rc::new(sink));
        surface
    });
    commit(cx, &entity, over_cap_rows()?)?;
    redraw(cx, &entity);
    assert!(log.borrow().is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn headless_captures_delivered_diagnostics() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    native.handle().submit(batch(over_cap_rows()?))?;
    native.apply_pending()?;
    assert!(native.take_render_diagnostics().is_empty());
    native.estimate_list(id(LIST), 20.0);
    native.render_pass();
    assert_eq!(native.take_render_diagnostics(), [invalid()]);
    native.render_pass();
    assert!(native.take_render_diagnostics().is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn diagnostics_name_both_identities() {
    assert_eq!(
        invalid().to_string(),
        "list 65536 row 65537 measured an invalid extent; keeping its previous extent"
    );
}

#[::core::prelude::v1::test]
fn deduplication_survives_index_rebuilds_and_a_returning_row_reports_again() -> TestResult {
    const NEW: u64 = 80_000;
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    let rebuilds = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| entity.read(cx).renderer.counters().list_rebuilds)
    };
    let before = (rebuilds(&mut cx), measurements(&mut cx, &entity));
    // A structural commit rebuilds the index while a content edit makes BAD stale
    // under its unchanged signature: it is remeasured, rejected and stays silent.
    commit(
        &mut cx,
        &entity,
        vec![
            view(NEW, styled(sized(10.0, 5.0))),
            Op::Insert {
                parent: id(LIST),
                child: id(NEW),
                before: id(GOOD),
            },
            Op::Patch {
                id: id(TALL),
                props: PropsPatch {
                    style: Patch::Set((sized(20.0, MAX_MAGNITUDE)).into()),
                    ..PropsPatch::default()
                },
            },
        ],
    )?;
    assert!(rebuilds(&mut cx) > before.0);
    assert!(measurements(&mut cx, &entity) > before.1);
    assert_eq!(*log.borrow(), [invalid()]);
    // Removed, its dedup state goes with it; returning, it is a new row again.
    commit(
        &mut cx,
        &entity,
        vec![Op::Remove {
            parent: id(LIST),
            child: id(BAD),
        }],
    )?;
    assert_eq!(log.borrow().len(), 1);
    commit(&mut cx, &entity, vec![append(LIST, BAD)])?;
    assert_eq!(*log.borrow(), [invalid(), invalid()]);
    redraw(&mut cx, &entity);
    assert_eq!(log.borrow().len(), 2);
    Ok(())
}

/// A rejected row is not a permanent hole: a later frame lays it out at its retained
/// hint, without measuring or reporting again, and continuation frames then stop.
#[::core::prelude::v1::test]
fn a_rejected_row_is_drawn_at_its_retained_hint_and_frames_stop() -> TestResult {
    let mut app = TestAppContext::single();
    let (log, sink) = recorder();
    let (entity, mut cx) = measured(&mut app, sink)?;
    let layouts = measurements(&mut cx, &entity);
    let mut idle = false;
    for _ in 0..16 {
        if cx.update(gpui::Window::simulate_next_frame) == 0 {
            idle = true;
            break;
        }
        cx.run_until_parked();
    }
    assert!(idle, "continuation frames stop");
    let bad = painted(&mut cx, &entity, id(BAD)).ok_or("rejected row drawn")?;
    assert_eq!((bad.top(), bad.size.height), (px(0.0), px(20.0)));
    let good = painted(&mut cx, &entity, id(GOOD)).ok_or("valid row drawn")?;
    assert_eq!((good.top(), good.size.height), (px(20.0), px(30.0)));
    assert_eq!(measurements(&mut cx, &entity), layouts);
    assert_eq!(*log.borrow(), [invalid()]);
    Ok(())
}
