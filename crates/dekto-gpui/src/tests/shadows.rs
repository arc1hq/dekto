//! Drop shadows (v64) through the production element: the shadows GPUI's scene records,
//! their draw order against the quads around them, the clips they draw under, culling
//! that keeps a shadow whose node lies outside a clip, and overlays that add or remove
//! one without a layout.
use super::support::{TestWindow, rgba8};
use super::{fixtures::*, *};
use dekto_core::{Color, Corners, Overflow, Overlay, Shadow, ShadowBlur, ShadowOffset};
use gpui::{Pixels, ScaledPixels};

const PARENT: u64 = 65_536;

const FIRST: u64 = 65_537;

const SECOND: u64 = 65_538;

/// The first node of a long child list; row `k` is `ROW + k`.
const ROW: u64 = 66_000;

/// Nodes created after a long child list, whose identities must be higher.
const LATER: u64 = 70_000;

const LATEST: u64 = 70_001;

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).expect("test number")
}

fn cast(color: [u8; 4], x: f64, y: f64, blur: f64) -> Shadow {
    Shadow {
        color: Color::from(color),
        offset_x: ShadowOffset::new(x).expect("test offset"),
        offset_y: ShadowOffset::new(y).expect("test offset"),
        blur: ShadowBlur::new(blur).expect("test blur"),
    }
}

fn margins(top: f64, left: f64) -> dekto_core::Edges<dekto_core::MarginEdge> {
    let finite = |value| dekto_core::Finite::new(value).expect("test margin");
    super::support::margins([finite(top), finite(0.0), finite(0.0), finite(left)])
}

fn restyle(node: u64, style: Style) -> Op {
    Op::Patch {
        id: id(node),
        props: dekto_core::PropsPatch {
            style: dekto_core::Patch::Set(style.into()),
            ..dekto_core::PropsPatch::default()
        },
    }
}

/// The latest frame's shadows, in draw order.
fn shadows(window: &mut TestWindow) -> Vec<gpui::Shadow> {
    window
        .cx
        .update(|window, _| window.rendered_scene().shadows.clone())
}

/// The latest frame's one shadow in `color` at full opacity.
fn shadow_in(window: &mut TestWindow, color: [u8; 4]) -> gpui::Shadow {
    let mut found: Vec<gpui::Shadow> = shadows(window)
        .into_iter()
        .filter(|shadow| rgba8(shadow.color) == Color::from(color))
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

/// The latest frame's one fill quad in `color`.
fn fill_in(window: &mut TestWindow, color: [u8; 4]) -> gpui::Quad {
    let fill = crate::style::color(Color::from(color));
    let mut found: Vec<gpui::Quad> = window.cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background.as_solid() == Some(fill))
            .collect()
    });
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

fn scale(window: &mut TestWindow) -> f32 {
    window.cx.update(|window, _| window.scale_factor())
}

/// `bounds` in device pixels, as GPUI records a primitive at integral positions.
fn device(window: &mut TestWindow, bounds: Bounds<Pixels>) -> Bounds<ScaledPixels> {
    let scale = scale(window);
    bounds.scale(scale)
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Two 120 × 40 cards in a column, the second pulled up 20 pt and right 40 pt over
/// the first, each casting its own shadow.
fn cards() -> Vec<Op> {
    let card = |fill: [u8; 4], top: f64, left: f64, shadow| Style {
        background: Some(Color::from(fill)),
        margin: Some(margins(top, left)),
        shadow,
        ..sized(120.0, 40.0)
    };
    vec![
        view(PARENT, styled(Style::default())),
        view(
            FIRST,
            styled(card(
                [250, 250, 250, 255],
                0.0,
                0.0,
                Some(cast([0, 0, 0, 255], 0.0, 4.0, 6.0)),
            )),
        ),
        view(
            SECOND,
            styled(card(
                [200, 220, 255, 255],
                -20.0,
                40.0,
                Some(cast([0, 0, 90, 255], 4.0, 4.0, 10.0)),
            )),
        ),
        append(PARENT, FIRST),
        append(PARENT, SECOND),
        append(0, PARENT),
    ]
}

#[test]
fn a_later_cards_shadow_draws_over_an_earlier_cards_fill_and_under_its_own() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, cards())?;
    let first_fill = fill_in(&mut window, [250, 250, 250, 255]);
    let first_shadow = shadow_in(&mut window, [0, 0, 0, 255]);
    let second_fill = fill_in(&mut window, [200, 220, 255, 255]);
    let second_shadow = shadow_in(&mut window, [0, 0, 90, 255]);
    // GPUI draws a shadow before every quad of its own order, so each relation needs a
    // strictly higher order on the side drawn on top.
    assert!(
        first_fill.order > first_shadow.order,
        "a card's fill covers its shadow"
    );
    assert!(
        second_shadow.order > first_fill.order,
        "the second card's shadow falls on the first card"
    );
    assert!(second_fill.order > second_shadow.order);
    Ok(())
}

#[test]
fn a_shadow_follows_the_border_box_moved_by_its_offset_with_each_clamped_corner() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(
                PARENT,
                styled(Style {
                    border_radius: Some(Corners::from([12.0, 0.0, 6.0, 30.0].map(number))),
                    border_width: Some(dekto_core::Edges::all(number(2.0))),
                    margin: Some(margins(10.0, 20.0)),
                    shadow: Some(cast([10, 20, 30, 128], 5.0, -3.0, 4.0)),
                    ..sized(100.0, 40.0)
                }),
            ),
            append(0, PARENT),
        ],
    )?;
    let shadow = shadow_in(&mut window, [10, 20, 30, 128]);
    assert_eq!(
        shadow.bounds,
        device(&mut window, rect(25.0, 7.0, 100.0, 40.0))
    );
    let scale = scale(&mut window);
    // 30 is past half the shorter side, so it clamps to 20, as the box's own corners do.
    let corner = |value: f32| ScaledPixels(value * scale);
    assert_eq!(
        shadow.corner_radii,
        gpui::Corners {
            top_left: corner(12.0),
            top_right: corner(0.0),
            bottom_right: corner(6.0),
            bottom_left: corner(20.0),
        }
    );
    assert_eq!(shadow.blur_radius, ScaledPixels(4.0 * scale));
    assert_eq!(shadow.inset, 0);
    Ok(())
}

#[test]
fn an_ancestors_clip_cuts_a_descendants_shadow_and_a_nodes_own_clip_does_not() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(
                PARENT,
                styled(Style {
                    overflow: Some(Overflow::Hidden),
                    border_width: Some(dekto_core::Edges::all(number(2.0))),
                    margin: Some(margins(10.0, 10.0)),
                    shadow: Some(cast([0, 0, 0, 255], 6.0, 6.0, 2.0)),
                    ..sized(100.0, 100.0)
                }),
            ),
            view(
                FIRST,
                styled(Style {
                    shadow: Some(cast([0, 90, 0, 255], 80.0, 0.0, 2.0)),
                    ..sized(50.0, 50.0)
                }),
            ),
            append(PARENT, FIRST),
            append(0, PARENT),
        ],
    )?;
    let window_bounds = window.cx.update(|window, _| window.viewport_size());
    let own = shadow_in(&mut window, [0, 0, 0, 255]);
    assert_eq!(
        own.content_mask.bounds,
        device(
            &mut window,
            Bounds::new(point(px(0.0), px(0.0)), window_bounds)
        ),
        "the parent's overflow leaves its own shadow alone"
    );
    let child = shadow_in(&mut window, [0, 90, 0, 255]);
    assert_eq!(
        child.content_mask.bounds,
        device(&mut window, rect(12.0, 12.0, 96.0, 96.0)),
        "the child's shadow draws inside the parent's padding box"
    );
    Ok(())
}

/// A 100 × 100 clipping parent holding `count` 100 × 10 rows; the rows `shadowed` names
/// cast a shadow `lift` points up.
fn clipped_rows(count: u64, shadowed: &[u64], lift: f64) -> Vec<Op> {
    let mut ops = vec![view(
        PARENT,
        styled(Style {
            overflow: Some(Overflow::Hidden),
            ..sized(100.0, 100.0)
        }),
    )];
    for row in 0..count {
        ops.push(view(
            ROW + row,
            styled(Style {
                background: Some(Color::from([240, 240, 240, 255])),
                shrink: Some(NonNegative::ZERO),
                shadow: if shadowed.contains(&row) {
                    Some(cast([0, 0, 0, 255], 0.0, -lift, 0.0))
                } else {
                    None
                },
                ..sized(100.0, 10.0)
            }),
        ));
        ops.push(append(PARENT, ROW + row));
    }
    ops.push(append(0, PARENT));
    ops
}

#[test]
fn a_row_outside_the_clip_whose_moved_shadow_reaches_in_is_painted() -> TestResult {
    // Twelve rows take the linear test, forty the binary search over the flow list.
    for count in [12, 40] {
        let mut app = TestAppContext::single();
        // Row 11 lies at 110..120, past the clip's bottom at 100; its shadow moved up 15
        // lies at 95..105, inside it.
        let mut window = TestWindow::new(&mut app, clipped_rows(count, &[11], 15.0))?;
        assert!(window.painted(ROW + 11).is_some(), "{count} rows");
        let shadow = shadow_in(&mut window, [0, 0, 0, 255]);
        assert_eq!(
            shadow.bounds,
            device(&mut window, rect(0.0, 95.0, 100.0, 10.0)),
            "{count} rows"
        );
        assert_eq!(
            shadow.content_mask.bounds,
            device(&mut window, rect(0.0, 0.0, 100.0, 100.0))
        );
        // The clip grows by the 15 pt reach, so row 12 at 120 is culled as before.
        assert!(window.painted(ROW + 12).is_none(), "{count} rows");
    }
    Ok(())
}

#[test]
fn a_shadow_whose_moved_box_misses_the_clip_is_not_drawn_whatever_its_blur() -> TestResult {
    // GPUI orders and culls a shadow by its moved box (`Scene::insert_primitive`), not
    // by the blur it draws three radii around it: a shadow whose moved box lies outside
    // the window draws nothing, though its blur would reach in.
    let mut app = TestAppContext::single();
    let mut window = TestWindow::open_sized(&mut app, size(px(300.0), px(200.0)));
    let outside = |shadow| Style {
        background: Some(Color::from([255, 255, 0, 255])),
        margin: Some(margins(0.0, 310.0)),
        shrink: Some(NonNegative::ZERO),
        shadow,
        ..sized(40.0, 20.0)
    };
    window.commit(vec![
        view(
            PARENT,
            styled(Style {
                direction: Some(dekto_core::Direction::Row),
                ..Style::default()
            }),
        ),
        view(
            FIRST,
            styled(outside(Some(cast([0, 0, 0, 255], 0.0, 0.0, 30.0)))),
        ),
        append(PARENT, FIRST),
        append(0, PARENT),
    ])?;
    assert!(shadows(&mut window).is_empty());
    window.commit(vec![restyle(
        FIRST,
        outside(Some(cast([0, 0, 0, 255], -20.0, 0.0, 0.0))),
    )])?;
    assert_eq!(
        shadow_in(&mut window, [0, 0, 0, 255]).bounds,
        device(&mut window, rect(290.0, 0.0, 40.0, 20.0))
    );
    Ok(())
}

/// Nodes painted and child extents read by one redraw.
fn frame_work(window: &mut TestWindow) -> (u64, u64) {
    let before = window.counters();
    window.draw();
    let after = window.counters();
    (
        after.painted - before.painted,
        after.extent_reads - before.extent_reads,
    )
}

#[test]
fn a_tree_without_shadows_culls_as_before_and_one_shadow_widens_every_clip_by_its_offset()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, clipped_rows(2_000, &[], 0.0))?;
    let plain = frame_work(&mut window);
    // A draw may record the frame more than once; each recording visits the root, the
    // clip and the eleven rows that touch it (row 10 starts on its bottom edge).
    let recordings = plain.0 / 13;
    assert_eq!(plain.0, recordings * 13, "{plain:?}");
    // A shadow 50 pt from its box anywhere in the tree, here outside the clip.
    let casting = |shadow| Style {
        shadow,
        ..sized(10.0, 10.0)
    };
    let sibling = |shadow| styled(casting(shadow));
    window.commit(vec![
        view(LATER, sibling(Some(cast([0, 0, 0, 255], 0.0, 50.0, 0.0)))),
        append(0, LATER),
    ])?;
    let (painted, reads) = frame_work(&mut window);
    // The sibling itself, and the five rows within 50 pt below the clip.
    assert_eq!(painted, plain.0 + recordings * (1 + 5), "{plain:?}");
    assert!(window.painted(ROW + 15).is_some());
    assert!(window.painted(ROW + 16).is_none());
    assert!(reads > plain.1, "{plain:?} {reads}");
    // Without the shadow the clip is the clip again, the sibling still painted.
    window.commit(vec![restyle(LATER, sized(10.0, 10.0))])?;
    assert_eq!(frame_work(&mut window), (plain.0 + recordings, plain.1));
    assert!(window.painted(ROW + 11).is_none());
    // Destroying the node with the largest shadow drops its reach too.
    window.commit(vec![
        view(LATEST, sibling(Some(cast([0, 0, 0, 255], -30.0, 0.0, 0.0)))),
        append(0, LATEST),
        restyle(LATER, casting(Some(cast([0, 0, 0, 255], 0.0, 50.0, 0.0)))),
    ])?;
    let (_, wide) = frame_work(&mut window);
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(LATER),
        },
        Op::Destroy { id: id(LATER) },
    ])?;
    let (painted, reads) = frame_work(&mut window);
    assert_eq!(
        painted,
        plain.0 + recordings * (1 + 3),
        "the 30 pt reach is left"
    );
    assert!(reads < wide, "{wide} {reads}");
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(LATEST),
        },
        Op::Destroy { id: id(LATEST) },
    ])?;
    assert_eq!(frame_work(&mut window), plain);
    Ok(())
}

/// A filled 100 × 40 box at the window's origin that draws `style`'s shadow, and
/// `hover`'s while the pointer is over it.
fn hoverable(shadow: Option<Shadow>, hover: Option<Shadow>) -> Vec<Op> {
    vec![
        view(
            PARENT,
            Props {
                style: Style {
                    background: Some(Color::from([250, 250, 250, 255])),
                    shadow,
                    ..sized(100.0, 40.0)
                }
                .into(),
                hover_style: Overlay::new(Style {
                    shadow: hover,
                    ..Style::default()
                }),
                ..Props::default()
            },
        ),
        append(0, PARENT),
    ]
}

#[test]
fn a_hover_shadow_repaints_without_a_layout() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        hoverable(None, Some(cast([0, 0, 0, 77], 0.0, 4.0, 8.0))),
    )?;
    assert!(shadows(&mut window).is_empty());
    let before = window.counters();
    window.hover((50.0, 20.0));
    let shown = shadow_in(&mut window, [0, 0, 0, 77]);
    assert_eq!(
        shown.bounds,
        device(&mut window, rect(0.0, 4.0, 100.0, 40.0))
    );
    window.hover((300.0, 300.0));
    assert!(shadows(&mut window).is_empty());
    let after = window.counters();
    assert_eq!(after.layout_writes, before.layout_writes);
    assert_eq!(after.styled, before.styled);
    Ok(())
}

#[test]
fn an_overlays_transparent_shadow_removes_the_bases_while_it_applies() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        hoverable(
            Some(cast([0, 0, 0, 77], 0.0, -3.0, 3.0)),
            Some(cast([0, 0, 0, 0], 0.0, 0.0, 0.0)),
        ),
    )?;
    assert_eq!(shadows(&mut window).len(), 1);
    window.hover((50.0, 20.0));
    assert!(shadows(&mut window).is_empty());
    window.hover((300.0, 300.0));
    assert_eq!(shadows(&mut window).len(), 1);
    Ok(())
}

#[test]
fn ancestor_opacity_multiplies_the_shadows_alpha() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(
                PARENT,
                styled(Style {
                    opacity: Some(dekto_core::Opacity::new(0.5)?),
                    ..Style::default()
                }),
            ),
            view(
                FIRST,
                styled(Style {
                    shadow: Some(cast([0, 0, 0, 255], 2.0, 2.0, 2.0)),
                    ..sized(20.0, 20.0)
                }),
            ),
            append(PARENT, FIRST),
            append(0, PARENT),
        ],
    )?;
    let drawn = shadows(&mut window);
    assert_eq!(drawn.len(), 1);
    assert!((drawn[0].color.a - 0.5).abs() < 1e-6, "{drawn:?}");
    Ok(())
}

#[test]
fn text_boxes_images_and_a_wire_shadow_on_a_text_input_draw_one_each() -> TestResult {
    // JS refuses shadows on a TextInput; native draws what the wire declares, like any
    // decoration a TextInput paints.
    let mut app = TestAppContext::single();
    let shadowed = |color: [u8; 4]| Style {
        shadow: Some(cast(color, 0.0, 3.0, 2.0)),
        ..sized(60.0, 24.0)
    };
    let mut input = dekto_core::TextInputProps::default();
    *input.props.style = shadowed([0, 0, 3, 255]);
    let mut window = TestWindow::new(
        &mut app,
        vec![
            view(PARENT, styled(Style::default())),
            text(FIRST, styled(shadowed([0, 0, 1, 255]))),
            raw(65_539, "Shadowed"),
            Op::Create {
                id: id(65_540),
                kind: Kind::Image(Box::new(dekto_core::ImageProps {
                    props: styled(shadowed([0, 0, 2, 255])),
                    source: std::sync::Arc::new(dekto_core::ImageRequest {
                        request: dekto_core::ImageRequestId::new(1)?,
                        value: dekto_core::ImageSource::Bundle("unused.png".into()),
                    }),
                    resize_mode: dekto_core::ResizeMode::Cover,
                    load_start: false,
                    load: false,
                    error: false,
                })),
            },
            Op::Create {
                id: id(65_541),
                kind: Kind::TextInput(Box::new(input)),
            },
            append(FIRST, 65_539),
            append(PARENT, FIRST),
            append(PARENT, 65_540),
            append(PARENT, 65_541),
            append(0, PARENT),
        ],
    )?;
    for (node, color) in [
        (FIRST, [0, 0, 1, 255]),
        (65_540, [0, 0, 2, 255]),
        (65_541, [0, 0, 3, 255]),
    ] {
        let mut moved = window.bounds(node)?;
        moved.origin.y += px(3.0);
        let bounds = device(&mut window, moved);
        assert_eq!(shadow_in(&mut window, color).bounds, bounds, "node {node}");
    }
    Ok(())
}
