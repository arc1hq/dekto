//! Image readiness in list rows remeasures only the row it changes.
use super::*;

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

#[::core::prelude::v1::test]
fn image_readiness_remeasures_its_row_and_moves_only_following_rows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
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
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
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
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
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
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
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
    let mut window = TestWindow::open(&mut app);
    let (entity, cx) = (window.entity.clone(), &mut window.cx);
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
