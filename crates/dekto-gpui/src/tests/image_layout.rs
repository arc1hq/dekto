//! Intrinsic Image layout through the production commit and controlled-completion paths.
use super::{fixtures::*, *};
use crate::image_loading::Job;
use dekto_assets::{DecodedImage, LoadError};
use dekto_core::{
    Align, Direction, ImagePatch, ImageProps, ImageRequest, ImageRequestId, ImageSource,
    ItemExtent, ListAxis, ListConfig, Patch, PropsPatch, ResizeMode, Scroll,
};
use std::sync::Arc;

const PARENT: u64 = 65_536;

fn request(request: u64, path: &str) -> ImageRequest {
    ImageRequest {
        request: ImageRequestId::new(request).expect("test request"),
        value: ImageSource::Bundle(path.into()),
    }
}

/// An Image with its own source path, so no two test images share a cache entry.
fn image(node: u64, style: Style) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::Image(Box::new(ImageProps {
            props: styled(style),
            source: Arc::new(request(1, &format!("{node}.png"))),
            resize_mode: ResizeMode::Contain,
            load_start: false,
            load: false,
            error: false,
        })),
    }
}

fn replace(node: u64, number: u64, path: &str) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            image: Some(Box::new(ImagePatch {
                source: Patch::Set(request(number, path)),
                ..Default::default()
            })),
            ..Default::default()
        },
    }
}

fn percent(value: f64) -> Length {
    Length::Percent(NonNegative::new(value).unwrap())
}

/// A fixed-size column parent that does not stretch its children across.
fn parent(width: f64, height: f64) -> Op {
    view(
        PARENT,
        styled(Style {
            align: Some(Align::Start),
            ..sized(width, height)
        }),
    )
}

fn harness(app: &mut TestAppContext) -> (gpui::Entity<Surface>, &mut gpui::VisualTestContext) {
    app.add_active_window_view(|window, cx| {
        let mut surface = surface(Rc::new(|_| {}), window, cx);
        surface.controlled_images = Some(Vec::new());
        surface
    })
}

fn jobs(cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Surface>) -> Vec<Job> {
    cx.update(|_, cx| {
        view.update(cx, |surface, _| {
            std::mem::take(
                surface
                    .controlled_images
                    .as_mut()
                    .expect("controlled loader"),
            )
        })
    })
}

/// Completes the queued load of `node` as the background executor would.
fn complete(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    pending: &mut Vec<Job>,
    node: u64,
    result: Result<(u32, u32), LoadError>,
) -> TestResult {
    pending.extend(jobs(cx, view));
    let position = pending
        .iter()
        .position(|job| job.node == id(node))
        .ok_or_else(|| {
            format!(
                "no load queued for {node}: {:?}",
                pending.iter().map(|job| job.node).collect::<Vec<_>>()
            )
        })?;
    let job = pending.remove(position);
    let result = result.map(|(width, height)| DecodedImage {
        width,
        height,
        bgra: vec![255; usize::try_from(width * height * 4).unwrap_or(0)],
    });
    cx.update(|_, cx| view.update(cx, |surface, cx| surface.finish_image(&job, result, cx)));
    Ok(())
}

/// Completes every queued and newly admitted load with a `width` by `height` bitmap,
/// in whatever order the bounded loader starts them.
fn complete_all(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    width: u32,
    height: u32,
) {
    loop {
        let queued = jobs(cx, view);
        if queued.is_empty() {
            return;
        }
        for job in queued {
            let decoded = DecodedImage {
                width,
                height,
                bgra: vec![255; usize::try_from(width * height * 4).unwrap_or(0)],
            };
            cx.update(|_, cx| {
                view.update(cx, |surface, cx| {
                    surface.finish_image(&job, Ok(decoded), cx);
                });
            });
        }
    }
}

/// Laid-out logical size of `node` from the latest frame.
fn laid_out(
    cx: &mut gpui::VisualTestContext,
    view: &gpui::Entity<Surface>,
    node: u64,
) -> Option<gpui::Size<gpui::Pixels>> {
    cx.update(|_, cx| view.read(cx).renderer.row_layout(id(node)))
        .map(|bounds| bounds.size)
}

fn logical(width: f32, height: f32) -> gpui::Size<gpui::Pixels> {
    size(px(width), px(height))
}

fn revision(cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Surface>) -> u64 {
    cx.update(|_, cx| view.read(cx).tree.revision())
}

#[test]
fn neither_one_or_both_dimensions_follow_the_natural_size() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    let natural = Style::default();
    let width = Style {
        width: Some(points(80.0)),
        ..Style::default()
    };
    let height = Style {
        height: Some(points(10.0)),
        ..Style::default()
    };
    commit(
        cx,
        &view,
        vec![
            parent(300.0, 300.0),
            image(65_537, natural),
            image(65_538, width),
            image(65_539, height),
            image(65_540, sized(50.0, 50.0)),
            append(PARENT, 65_537),
            append(PARENT, 65_538),
            append(PARENT, 65_539),
            append(PARENT, 65_540),
            append(0, PARENT),
        ],
    )?;
    // Unknown natural sizes contribute zero; declared axes still apply.
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(0.0, 0.0)));
    assert_eq!(laid_out(cx, &view, 65_538), Some(logical(80.0, 0.0)));
    assert_eq!(laid_out(cx, &view, 65_539), Some(logical(0.0, 10.0)));
    assert_eq!(laid_out(cx, &view, 65_540), Some(logical(50.0, 50.0)));
    complete_all(cx, &view, 40, 20);
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(40.0, 20.0)));
    assert_eq!(laid_out(cx, &view, 65_538), Some(logical(80.0, 40.0)));
    assert_eq!(laid_out(cx, &view, 65_539), Some(logical(20.0, 10.0)));
    // Both axes declared: the style decides, the bitmap is fitted inside.
    assert_eq!(laid_out(cx, &view, 65_540), Some(logical(50.0, 50.0)));
    Ok(())
}

#[test]
fn width_percentage_resolves_before_the_ratio() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    commit(
        cx,
        &view,
        vec![
            parent(200.0, 300.0),
            image(
                65_537,
                Style {
                    width: Some(percent(50.0)),
                    ..Style::default()
                },
            ),
            append(PARENT, 65_537),
            append(0, PARENT),
        ],
    )?;
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_537, Ok((40, 20)))?;
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(100.0, 50.0)));
    Ok(())
}

#[test]
fn min_and_max_clamp_keep_the_ratio_where_they_can() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    let cases = [
        // Natural 40x20 under max width 20: scaled down uniformly.
        (
            Style {
                max_width: Some(points(20.0)),
                ..Style::default()
            },
            Some(logical(20.0, 10.0)),
        ),
        // Under min height 40: scaled up uniformly.
        (
            Style {
                min_height: Some(points(40.0)),
                ..Style::default()
            },
            Some(logical(80.0, 40.0)),
        ),
        // Too wide and too short: both bounds apply and the ratio gives way.
        (
            Style {
                max_width: Some(points(30.0)),
                min_height: Some(points(30.0)),
                ..Style::default()
            },
            Some(logical(30.0, 30.0)),
        ),
        // A declared width derives 50, which the height's max then clamps.
        (
            Style {
                width: Some(points(100.0)),
                max_height: Some(points(30.0)),
                ..Style::default()
            },
            Some(logical(100.0, 30.0)),
        ),
        // A declared width is clamped first, then the height follows it.
        (
            Style {
                width: Some(points(100.0)),
                max_width: Some(points(60.0)),
                ..Style::default()
            },
            Some(logical(60.0, 30.0)),
        ),
        // The natural size is the content box; the border is added around it.
        (
            Style {
                border_width: Some(dekto_core::Edges::all(NonNegative::new(2.0)?)),
                ..Style::default()
            },
            Some(logical(44.0, 24.0)),
        ),
        // A declared border-box width leaves 36 for the content, which sets the ratio.
        (
            Style {
                width: Some(points(40.0)),
                border_width: Some(dekto_core::Edges::all(NonNegative::new(2.0)?)),
                ..Style::default()
            },
            Some(logical(40.0, 22.0)),
        ),
    ];
    let mut ops = vec![parent(300.0, 600.0), append(0, PARENT)];
    for (node, (style, _)) in (65_537..).zip(&cases) {
        ops.extend([image(node, style.clone()), append(PARENT, node)]);
    }
    commit(cx, &view, ops)?;
    complete_all(cx, &view, 40, 20);
    for (node, (_, expected)) in (65_537..).zip(&cases) {
        assert_eq!(laid_out(cx, &view, node), *expected, "node {node}");
    }
    Ok(())
}

fn ratio(value: f64) -> dekto_core::AspectRatio {
    dekto_core::AspectRatio::new(value).expect("test ratio")
}

#[test]
fn a_declared_ratio_replaces_the_natural_one_on_the_border_box() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    let cases = [
        // No size: the natural width, and the declared ratio's height.
        (
            Style {
                aspect_ratio: Some(ratio(1.0)),
                ..Style::default()
            },
            logical(0.0, 0.0),
            logical(40.0, 40.0),
        ),
        // A declared width or a percentage one: the box is reserved before the load.
        (
            Style {
                width: Some(points(80.0)),
                aspect_ratio: Some(ratio(4.0)),
                ..Style::default()
            },
            logical(80.0, 20.0),
            logical(80.0, 20.0),
        ),
        (
            Style {
                width: Some(percent(100.0)),
                aspect_ratio: Some(ratio(1.5)),
                ..Style::default()
            },
            logical(300.0, 200.0),
            logical(300.0, 200.0),
        ),
        (
            Style {
                height: Some(points(30.0)),
                aspect_ratio: Some(ratio(0.5)),
                ..Style::default()
            },
            logical(15.0, 30.0),
            logical(15.0, 30.0),
        ),
        // A 5pt border: the border box is twice as wide as tall, so the content is
        // 40 by 15. On the content box it would be 40 by 20, and the box 50 by 30.
        (
            Style {
                border_width: Some(dekto_core::Edges::all(NonNegative::new(5.0)?)),
                aspect_ratio: Some(ratio(2.0)),
                ..Style::default()
            },
            logical(10.0, 10.0),
            logical(50.0, 25.0),
        ),
        // With neither size, min and max scale the box uniformly at the declared ratio.
        (
            Style {
                max_height: Some(points(10.0)),
                aspect_ratio: Some(ratio(1.0)),
                ..Style::default()
            },
            logical(0.0, 0.0),
            logical(10.0, 10.0),
        ),
        (
            Style {
                min_width: Some(points(80.0)),
                aspect_ratio: Some(ratio(2.0)),
                ..Style::default()
            },
            logical(80.0, 40.0),
            logical(80.0, 40.0),
        ),
        // Taffy carries the max height through the ratio to the width (CSS Working
        // Group issue 10997), so the declared width is clamped too, as on a View.
        (
            Style {
                width: Some(points(100.0)),
                max_height: Some(points(30.0)),
                aspect_ratio: Some(ratio(1.0)),
                ..Style::default()
            },
            logical(30.0, 30.0),
            logical(30.0, 30.0),
        ),
    ];
    let mut ops = vec![parent(300.0, 600.0), append(0, PARENT)];
    for (node, (style, ..)) in (65_537..).zip(&cases) {
        ops.extend([image(node, style.clone()), append(PARENT, node)]);
    }
    commit(cx, &view, ops)?;
    for (node, (_, before, _)) in (65_537..).zip(&cases) {
        assert_eq!(
            laid_out(cx, &view, node),
            Some(*before),
            "node {node} before"
        );
    }
    complete_all(cx, &view, 40, 20);
    for (node, (.., after)) in (65_537..).zip(&cases) {
        assert_eq!(laid_out(cx, &view, node), Some(*after), "node {node} after");
    }
    Ok(())
}

#[test]
fn flex_stretch_and_growth_size_one_axis_and_derive_the_other() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    commit(
        cx,
        &view,
        vec![
            // A stretching column gives the Image its width.
            fixtures::view(65_536, styled(sized(200.0, 400.0))),
            image(65_537, Style::default()),
            append(65_536, 65_537),
            // A stretching row gives the Image its height.
            fixtures::view(
                65_538,
                styled(Style {
                    direction: Some(Direction::Row),
                    ..sized(400.0, 60.0)
                }),
            ),
            image(65_539, Style::default()),
            append(65_538, 65_539),
            // Growth along a non-stretching row gives the Image its width.
            fixtures::view(
                65_540,
                styled(Style {
                    direction: Some(Direction::Row),
                    align: Some(Align::Start),
                    ..sized(300.0, 400.0)
                }),
            ),
            image(
                65_541,
                Style {
                    grow: Some(NonNegative::new(1.0)?),
                    ..Style::default()
                },
            ),
            append(65_540, 65_541),
            // A narrow row cannot shrink an Image below its natural size, unless it
            // clips, which drops the automatic minimum to zero.
            fixtures::view(
                65_542,
                styled(Style {
                    direction: Some(Direction::Row),
                    align: Some(Align::Start),
                    ..sized(50.0, 100.0)
                }),
            ),
            image(65_543, Style::default()),
            image(
                65_544,
                Style {
                    overflow: Some(dekto_core::Overflow::Hidden),
                    ..Style::default()
                },
            ),
            append(65_542, 65_543),
            append(65_542, 65_544),
            append(0, 65_536),
            append(0, 65_538),
            append(0, 65_540),
            append(0, 65_542),
        ],
    )?;
    // Before readiness the stretched axis applies and the derived one is zero.
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(200.0, 0.0)));
    assert_eq!(laid_out(cx, &view, 65_539), Some(logical(0.0, 60.0)));
    complete_all(cx, &view, 40, 20);
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(200.0, 100.0)));
    assert_eq!(laid_out(cx, &view, 65_539), Some(logical(120.0, 60.0)));
    assert_eq!(laid_out(cx, &view, 65_541), Some(logical(300.0, 150.0)));
    assert_eq!(laid_out(cx, &view, 65_543), Some(logical(40.0, 20.0)));
    assert_eq!(laid_out(cx, &view, 65_544), Some(logical(10.0, 5.0)));
    Ok(())
}

#[test]
fn readiness_resizes_without_a_tree_revision() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    commit(
        cx,
        &view,
        vec![
            parent(300.0, 300.0),
            image(65_537, Style::default()),
            fixtures::view(65_538, styled(sized(10.0, 10.0))),
            append(PARENT, 65_537),
            append(PARENT, 65_538),
            append(0, PARENT),
        ],
    )?;
    let before = revision(cx, &view);
    let frames = cx.update(|_, cx| view.read(cx).renderer.frames());
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(0.0, 0.0)));
    let sibling = painted(cx, &view, id(65_538)).ok_or("sibling painted")?;
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_537, Ok((40, 20)))?;
    assert_eq!(revision(cx, &view), before);
    assert!(cx.update(|_, cx| view.read(cx).renderer.frames()) > frames);
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(40.0, 20.0)));
    // The next sibling in the column moved down by the Image's new height.
    let moved = painted(cx, &view, id(65_538)).ok_or("sibling painted")?;
    assert_eq!(moved.origin.y - sibling.origin.y, px(20.0));
    assert!(!cx.update(|_, cx| view.read(cx).renderer.layout_dirty()));
    Ok(())
}

#[test]
fn error_and_source_reset_measure_zero_again() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    let width = Style {
        width: Some(points(30.0)),
        ..Style::default()
    };
    commit(
        cx,
        &view,
        vec![
            parent(300.0, 300.0),
            image(65_537, Style::default()),
            image(65_538, width),
            append(PARENT, 65_537),
            append(PARENT, 65_538),
            append(0, PARENT),
        ],
    )?;
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_537, Ok((40, 20)))?;
    // A failed load keeps the declared width and derives nothing.
    complete(
        cx,
        &view,
        &mut pending,
        65_538,
        Err(LoadError::ParentTraversal),
    )?;
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(40.0, 20.0)));
    assert_eq!(laid_out(cx, &view, 65_538), Some(logical(30.0, 0.0)));
    let before = revision(cx, &view);
    commit(cx, &view, vec![replace(65_537, 2, "second.png")])?;
    assert_eq!(revision(cx, &view), before + 1);
    // The replaced source's natural size is gone before the new one loads.
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(0.0, 0.0)));
    complete(
        cx,
        &view,
        &mut pending,
        65_537,
        Err(LoadError::ParentTraversal),
    )?;
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(0.0, 0.0)));
    commit(cx, &view, vec![replace(65_537, 3, "third.png")])?;
    complete(cx, &view, &mut pending, 65_537, Ok((10, 30)))?;
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(10.0, 30.0)));
    Ok(())
}

#[test]
fn backing_scale_does_not_change_logical_size() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    cx.update(|window, _| window.set_scale_factor(1.0));
    commit(
        cx,
        &view,
        vec![
            parent(300.0, 300.0),
            image(65_537, Style::default()),
            append(PARENT, 65_537),
            append(0, PARENT),
        ],
    )?;
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_537, Ok((40, 20)))?;
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(40.0, 20.0)));
    let one = painted(cx, &view, id(65_537)).ok_or("painted at 1x")?;
    cx.update(|window, _| window.set_scale_factor(2.0));
    cx.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(40.0, 20.0)));
    assert_eq!(painted(cx, &view, id(65_537)), Some(one));
    Ok(())
}

fn wheel(cx: &mut gpui::VisualTestContext, distance: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(20.0), px(20.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        ..Default::default()
    });
}

#[test]
fn list_row_island_relayouts_on_readiness_and_keeps_its_extent() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    commit(
        cx,
        &view,
        vec![
            fixtures::view(
                PARENT,
                Props {
                    list: Some(Box::new(ListConfig {
                        outline: false,
                        row_metadata: dekto_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: false,
                        axis: ListAxis::Vertical,
                        extent: dekto_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
                        overscan: None,
                    })),
                    style: (sized(200.0, 100.0)).into(),
                    ..Props::default()
                },
            ),
            fixtures::view(
                65_537,
                styled(Style {
                    align: Some(Align::Start),
                    ..Style::default()
                }),
            ),
            image(65_538, Style::default()),
            append(65_537, 65_538),
            append(PARENT, 65_537),
            append(0, PARENT),
        ],
    )?;
    assert_eq!(laid_out(cx, &view, 65_538), Some(logical(0.0, 0.0)));
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_538, Ok((30, 10)))?;
    assert_eq!(laid_out(cx, &view, 65_538), Some(logical(30.0, 10.0)));
    assert_eq!(
        painted(cx, &view, id(65_538)).map(|b| b.size),
        Some(logical(30.0, 10.0))
    );
    // The fixed row keeps its declared extent.
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(200.0, 20.0)));
    Ok(())
}

#[test]
fn scroll_view_content_grows_on_readiness() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    commit(
        cx,
        &view,
        vec![
            fixtures::view(
                PARENT,
                Props {
                    scroll: Scroll::Vertical,
                    style: Style {
                        align: Some(Align::Start),
                        ..sized(200.0, 100.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            image(65_537, Style::default()),
            append(PARENT, 65_537),
            append(0, PARENT),
        ],
    )?;
    wheel(cx, 50.0);
    let offset = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| view.read(cx).renderer.scroll_offset(id(PARENT)))
    };
    // Nothing to scroll while the Image measures zero.
    assert_eq!(offset(cx), Some(point(px(0.0), px(0.0))));
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_537, Ok((40, 300)))?;
    assert_eq!(laid_out(cx, &view, 65_537), Some(logical(40.0, 300.0)));
    wheel(cx, 50.0);
    assert_eq!(offset(cx), Some(point(px(0.0), px(50.0))));
    Ok(())
}

#[test]
fn readiness_does_not_remeasure_a_sibling_text() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = harness(&mut app);
    commit(
        cx,
        &view,
        vec![
            parent(300.0, 300.0),
            text(65_537, Props::default()),
            raw(65_538, "a sibling paragraph"),
            append(65_537, 65_538),
            image(65_539, Style::default()),
            append(PARENT, 65_537),
            append(PARENT, 65_539),
            append(0, PARENT),
        ],
    )?;
    let counters =
        |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| view.read(cx).renderer.counters());
    let before = counters(cx);
    let mut pending = Vec::new();
    complete(cx, &view, &mut pending, 65_539, Ok((40, 20)))?;
    assert_eq!(laid_out(cx, &view, 65_539), Some(logical(40.0, 20.0)));
    let work = counters(cx) - before;
    assert_eq!(work.measures, 0, "{work:?}");
    assert_eq!(work.shapes, 0, "{work:?}");
    // One style conversion of the Image itself, no other node.
    assert_eq!(work.styled, 1, "{work:?}");
    assert_eq!(work.paragraphs, 0, "{work:?}");
    Ok(())
}
