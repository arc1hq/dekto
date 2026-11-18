//! Native hover, pressed and cursor state, evaluated from the latest frame's hit regions
//! with no JS, as CSS `:hover` and `:active`. Assertions read the painted scene, the
//! interaction state and the deterministic work counters.
use super::{fixtures::*, *};
use crate::{retained::Counters, shapes};
use gpui::{Hsla, Pixels, Point, ScrollDelta, ScrollEvent, VisualTestContext};
use tansy_core::{Color, Cursor, Edges, Finite, Overlay, Patch, PropsPatch, Scroll};

type View = gpui::Entity<Surface>;

fn colour(red: u8, green: u8, blue: u8) -> Color {
    Color::from([red, green, blue, 255])
}

fn hsla(value: Color) -> Hsla {
    crate::style::color(value)
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap_or_else(|error| unreachable!("test number: {error}"))
}

fn margin_top(value: f64) -> Edges<Finite> {
    let zero = Finite::new(0.0).unwrap_or_else(|error| unreachable!("test margin: {error}"));
    let top = Finite::new(value).unwrap_or_else(|error| unreachable!("test margin: {error}"));
    Edges::from([top, zero, zero, zero])
}

fn background(value: Color) -> Style {
    Style {
        background: Some(value),
        ..Style::default()
    }
}

/// Props with `style`, the two overlays and press interest.
fn interactive(style: Style, hover: Style, pressed: Style, press: bool) -> Props {
    Props {
        style: style.into(),
        hover_style: Overlay::new(hover),
        pressed_style: Overlay::new(pressed),
        press,
        ..Props::default()
    }
}

/// Solid fill of `node`'s background quad in the latest frame: the first quad with
/// exactly its painted bounds and no border.
fn fill(cx: &mut VisualTestContext, view: &View, node: u64) -> Option<Hsla> {
    let bounds = painted(cx, view, id(node))?;
    cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.bounds == scaled && quad.border_widths == gpui::Edges::default())
            .and_then(|quad| quad.background.as_solid())
    })
}

/// Border colour of `node`'s border quad in the latest frame.
fn border(cx: &mut VisualTestContext, view: &View, node: u64) -> Option<Hsla> {
    let bounds = painted(cx, view, id(node))?;
    cx.update(|window, _| {
        let scaled = bounds.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.bounds == scaled && quad.border_widths != gpui::Edges::default())
            .map(|quad| quad.border_color)
    })
}

fn hovered(cx: &mut VisualTestContext, view: &View) -> Vec<NodeId> {
    cx.update(|_, cx| view.read(cx).renderer.hovered())
}

fn pressed(cx: &mut VisualTestContext, view: &View) -> Vec<NodeId> {
    cx.update(|_, cx| view.read(cx).renderer.pressed())
}

fn cursor(cx: &mut VisualTestContext, view: &View) -> Cursor {
    cx.update(|_, cx| view.read(cx).renderer.cursor())
}

fn frames(cx: &mut VisualTestContext, view: &View) -> u64 {
    cx.update(|_, cx| view.read(cx).renderer.frames())
}

fn counters(cx: &mut VisualTestContext, view: &View) -> Counters {
    cx.update(|_, cx| view.read(cx).renderer.counters())
}

fn ids(nodes: &[u64]) -> Vec<NodeId> {
    nodes.iter().map(|&node| id(node)).collect()
}

fn move_to(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_move(position, None, Modifiers::default());
}

fn leave(cx: &mut VisualTestContext) {
    cx.simulate_event(gpui::MouseExitEvent {
        position: point(px(-1.0), px(-1.0)),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
}

fn down(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
}

fn up(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
}

fn bounds_of(
    cx: &mut VisualTestContext,
    view: &View,
    node: u64,
) -> Result<Bounds<Pixels>, Box<dyn Error>> {
    painted(cx, view, id(node)).ok_or_else(|| format!("node {node} was not painted").into())
}

fn patch(node: u64, props: PropsPatch) -> Vec<Op> {
    vec![Op::Patch {
        id: id(node),
        props,
    }]
}

fn window() -> (VisualTestContext, View, Rc<RefCell<Vec<NodeId>>>) {
    let events = Rc::new(RefCell::new(Vec::new()));
    let emitted = events.clone();
    let mut app = TestAppContext::single();
    let window = app.open_active_window(size(px(640.0), px(480.0)), move |window, cx| {
        surface(
            Rc::new(move |event| emitted.borrow_mut().push(event.node)),
            window,
            cx,
        )
    });
    let view = window
        .root(&mut app)
        .unwrap_or_else(|_| unreachable!("new test window has a root"));
    let cx = VisualTestContext::from_window(window.into(), &app);
    (cx, view, events)
}

const CARD: u64 = 65536;
const FIRST: u64 = 65537;
const SECOND: u64 = 65538;
const PLAIN: u64 = 65539;
const CARD_BASE: Color = Color {
    r: 240,
    g: 240,
    b: 240,
    a: 255,
};
const CARD_HOVER: Color = Color {
    r: 200,
    g: 220,
    b: 255,
    a: 255,
};
const BASE: Color = Color {
    r: 250,
    g: 250,
    b: 250,
    a: 255,
};
const HOVER: Color = Color {
    r: 255,
    g: 214,
    b: 102,
    a: 255,
};
const PRESSED: Color = Color {
    r: 214,
    g: 51,
    b: 108,
    a: 255,
};

/// A padded card holding two hoverable 100x50 boxes, the second pulled up by 25pt so it
/// overlaps the lower half of the first, then a plain box overlapping the second.
fn overlapping() -> Vec<Op> {
    vec![
        view(
            CARD,
            interactive(
                Style {
                    padding: Some(Edges::from([number(10.0); 4])),
                    ..background(CARD_BASE)
                },
                background(CARD_HOVER),
                Style::default(),
                false,
            ),
        ),
        view(
            FIRST,
            interactive(
                Style {
                    background: Some(BASE),
                    ..sized(100.0, 50.0)
                },
                background(HOVER),
                Style::default(),
                false,
            ),
        ),
        view(
            SECOND,
            interactive(
                Style {
                    background: Some(BASE),
                    margin: Some(margin_top(-25.0)),
                    ..sized(100.0, 50.0)
                },
                background(HOVER),
                Style::default(),
                true,
            ),
        ),
        view(
            PLAIN,
            styled(Style {
                background: Some(colour(90, 90, 90)),
                margin: Some(margin_top(-20.0)),
                ..sized(100.0, 30.0)
            }),
        ),
        append(CARD, FIRST),
        append(CARD, SECOND),
        append(CARD, PLAIN),
        append(0, CARD),
    ]
}

#[::core::prelude::v1::test]
fn hover_is_the_topmost_region_and_its_ancestors_until_the_pointer_leaves() -> TestResult {
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    commit(cx, &entity, overlapping())?;
    let first = bounds_of(cx, &entity, FIRST)?;
    let second = bounds_of(cx, &entity, SECOND)?;
    let plain = bounds_of(cx, &entity, PLAIN)?;
    assert_eq!(second.top(), first.top() + px(25.0));
    // Over the first box only: it and its ancestors are hovered.
    move_to(cx, first.origin + point(px(50.0), px(10.0)));
    assert_eq!(hovered(cx, &entity), ids(&[0, CARD, FIRST]));
    assert_eq!(fill(cx, &entity, FIRST), Some(hsla(HOVER)));
    assert_eq!(fill(cx, &entity, CARD), Some(hsla(CARD_HOVER)));
    assert_eq!(fill(cx, &entity, SECOND), Some(hsla(BASE)));
    // Where both boxes are, the later-painted one is on top and the first reverts.
    move_to(cx, first.origin + point(px(50.0), px(35.0)));
    assert_eq!(hovered(cx, &entity), ids(&[0, CARD, SECOND]));
    assert_eq!(fill(cx, &entity, FIRST), Some(hsla(BASE)));
    assert_eq!(fill(cx, &entity, SECOND), Some(hsla(HOVER)));
    // A node with no hover, press or cursor interest has no region and occludes nothing.
    move_to(cx, plain.origin + point(px(50.0), px(5.0)));
    assert!(second.contains(&(plain.origin + point(px(50.0), px(5.0)))));
    assert_eq!(hovered(cx, &entity), ids(&[0, CARD, SECOND]));
    // On the card's own padding only the card is hovered.
    let padding = bounds_of(cx, &entity, CARD)?.origin + point(px(150.0), px(5.0));
    move_to(cx, padding);
    assert_eq!(hovered(cx, &entity), ids(&[0, CARD]));
    assert_eq!(fill(cx, &entity, SECOND), Some(hsla(BASE)));
    assert_eq!(fill(cx, &entity, CARD), Some(hsla(CARD_HOVER)));
    // Leaving the window clears everything.
    leave(cx);
    assert!(hovered(cx, &entity).is_empty());
    assert_eq!(fill(cx, &entity, CARD), Some(hsla(CARD_BASE)));
    Ok(())
}

const VIEWPORT: u64 = 65536;
const CONTENT: u64 = 65537;
const ROW: u64 = 65538;

/// A 200pt-tall vertical scroll container of `rows` hoverable 20pt rows, not pressable.
fn hover_rows(rows: u64) -> Vec<Op> {
    let mut ops = vec![
        view(
            VIEWPORT,
            Props {
                scroll: Scroll::Vertical,
                ..styled(Style {
                    height: Some(points(200.0)),
                    ..Style::default()
                })
            },
        ),
        view(
            CONTENT,
            styled(Style {
                shrink: Some(number(0.0)),
                ..Style::default()
            }),
        ),
    ];
    for row in 0..rows {
        ops.push(view(
            ROW + row,
            interactive(
                Style {
                    height: Some(points(20.0)),
                    ..background(BASE)
                },
                background(HOVER),
                Style::default(),
                false,
            ),
        ));
        ops.push(append(CONTENT, ROW + row));
    }
    ops.push(append(VIEWPORT, CONTENT));
    ops.push(append(0, VIEWPORT));
    ops
}

#[::core::prelude::v1::test]
fn hover_honours_scroll_offsets_and_clips_and_follows_a_scroll() -> TestResult {
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    commit(cx, &entity, hover_rows(50))?;
    let viewport = bounds_of(cx, &entity, VIEWPORT)?;
    let pointer = viewport.origin + point(px(10.0), px(5.0));
    move_to(cx, pointer);
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW]));
    // Content moves 30pt under the stationary pointer: row 1 (content 20..40) is now
    // at viewport -10..10, and the scroll's own frame re-resolves hover.
    let before = frames(cx, &entity);
    cx.simulate_event(ScrollEvent {
        position: pointer,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-30.0))),
        ..Default::default()
    });
    assert_eq!(
        frames(cx, &entity),
        before + 1,
        "one frame for scroll and hover"
    );
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW + 1]));
    assert_eq!(fill(cx, &entity, ROW + 1), Some(hsla(HOVER)));
    assert_eq!(fill(cx, &entity, ROW + 2), Some(hsla(BASE)));
    // Row 1's box reaches 10pt above the viewport, where its clip cuts it off: there
    // nothing is hovered, although the box contains the point.
    let above = point(pointer.x, viewport.top() - px(5.0));
    assert!(bounds_of(cx, &entity, ROW + 1)?.contains(&above));
    move_to(cx, above);
    assert!(hovered(cx, &entity).is_empty());
    assert_eq!(fill(cx, &entity, ROW + 1), Some(hsla(BASE)));
    // Rows scrolled out below the viewport take no hover either.
    move_to(cx, point(pointer.x, viewport.bottom() + px(5.0)));
    assert!(hovered(cx, &entity).is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn commits_keep_unrelated_hover_and_resolve_content_moved_under_the_pointer() -> TestResult {
    const FRONT: u64 = 65700;
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    commit(cx, &entity, hover_rows(5))?;
    let row = bounds_of(cx, &entity, ROW + 1)?;
    let pointer = row.center();
    move_to(cx, pointer);
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW + 1]));
    // A commit that does not touch the hovered row keeps its state, in one recording.
    let painted_once = {
        let before = counters(cx, &entity);
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        (counters(cx, &entity) - before).painted
    };
    let before = counters(cx, &entity);
    commit(
        cx,
        &entity,
        patch(
            ROW + 4,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        height: Some(points(20.0)),
                        ..background(colour(1, 2, 3))
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!((counters(cx, &entity) - before).painted, painted_once);
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW + 1]));
    assert_eq!(fill(cx, &entity, ROW + 1), Some(hsla(HOVER)));
    // Changing the hovered row's hover overlay applies in that commit's frame.
    let fresh = colour(10, 200, 30);
    commit(
        cx,
        &entity,
        patch(
            ROW + 1,
            PropsPatch {
                hover_style: Patch::Set(Overlay::new(background(fresh))),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(fill(cx, &entity, ROW + 1), Some(hsla(fresh)));
    // A row inserted in front moves row 0 under the stationary pointer.
    commit(
        cx,
        &entity,
        vec![
            view(FRONT, styled(sized_height(20.0))),
            Op::Insert {
                parent: id(CONTENT),
                child: id(FRONT),
                before: id(ROW),
            },
        ],
    )?;
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW]));
    assert_eq!(fill(cx, &entity, ROW), Some(hsla(HOVER)));
    assert_eq!(fill(cx, &entity, ROW + 1), Some(hsla(BASE)));
    Ok(())
}

#[::core::prelude::v1::test]
fn hiding_destroying_or_moving_hovered_nodes_leaves_no_stale_hover() -> TestResult {
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    commit(cx, &entity, hover_rows(5))?;
    let pointer = bounds_of(cx, &entity, ROW + 1)?.center();
    move_to(cx, pointer);
    // Hiding the hovered row hovers the row that moves up under the pointer, and
    // destroying that one the next, with no frame painting a stale overlay.
    commit(
        cx,
        &entity,
        patch(
            ROW + 1,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(painted(cx, &entity, id(ROW + 1)), None);
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW + 2]));
    assert_eq!(fill(cx, &entity, ROW + 2), Some(hsla(HOVER)));
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(CONTENT),
                child: id(ROW + 2),
            },
            Op::Destroy { id: id(ROW + 2) },
        ],
    )?;
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW + 3]));
    assert_eq!(fill(cx, &entity, ROW + 3), Some(hsla(HOVER)));
    // Revealing the hidden row puts it back under the pointer, hovered at once.
    commit(
        cx,
        &entity,
        patch(
            ROW + 1,
            PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(hovered(cx, &entity), ids(&[0, VIEWPORT, CONTENT, ROW + 1]));
    assert_eq!(fill(cx, &entity, ROW + 1), Some(hsla(HOVER)));
    assert_eq!(fill(cx, &entity, ROW + 3), Some(hsla(BASE)));
    // Moving a hovered ancestor rebuilds the chain from the new structure.
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(0),
                child: id(VIEWPORT),
            },
            view(65701, styled(Style::default())),
            append(0, 65701),
            append(65701, VIEWPORT),
        ],
    )?;
    assert_eq!(
        hovered(cx, &entity),
        ids(&[0, 65701, VIEWPORT, CONTENT, ROW + 1])
    );
    Ok(())
}

fn sized_height(height: f64) -> Style {
    Style {
        height: Some(points(height)),
        ..Style::default()
    }
}

const PARENT: u64 = 65536;
const BUTTON: u64 = 65537;
const OTHER: u64 = 65538;
const PARENT_PRESSED: Color = Color {
    r: 30,
    g: 30,
    b: 90,
    a: 255,
};

/// A parent that declares a pressed overlay but no press interest, holding a pressable
/// button with all three styles, then a plain box.
fn button() -> Vec<Op> {
    vec![
        view(
            PARENT,
            interactive(
                Style {
                    padding: Some(Edges::from([number(10.0); 4])),
                    ..background(CARD_BASE)
                },
                Style::default(),
                background(PARENT_PRESSED),
                false,
            ),
        ),
        view(
            BUTTON,
            interactive(
                Style {
                    background: Some(BASE),
                    ..sized(100.0, 40.0)
                },
                background(HOVER),
                background(PRESSED),
                true,
            ),
        ),
        view(OTHER, styled(sized(100.0, 40.0))),
        append(PARENT, BUTTON),
        append(0, PARENT),
        append(0, OTHER),
    ]
}

#[::core::prelude::v1::test]
fn pressed_holds_off_the_node_and_clears_on_release_hide_and_destroy() -> TestResult {
    let (mut cx, entity, events) = window();
    let cx = &mut cx;
    commit(cx, &entity, button())?;
    let target = bounds_of(cx, &entity, BUTTON)?.center();
    let away = bounds_of(cx, &entity, OTHER)?.center();
    move_to(cx, target);
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(HOVER)));
    down(cx, target);
    assert_eq!(pressed(cx, &entity), ids(&[0, PARENT, BUTTON]));
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(PRESSED)));
    assert_eq!(fill(cx, &entity, PARENT), Some(hsla(PARENT_PRESSED)));
    // Press-down sends JS nothing; delivery stays one press on release.
    assert!(events.borrow().is_empty());
    // Held while the pointer leaves the button, and the window.
    move_to(cx, away);
    assert!(!hovered(cx, &entity).contains(&id(BUTTON)));
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(PRESSED)));
    leave(cx);
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(PRESSED)));
    // Releasing elsewhere ends the press without delivering it.
    up(cx, away);
    assert!(pressed(cx, &entity).is_empty());
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(BASE)));
    assert_eq!(fill(cx, &entity, PARENT), Some(hsla(CARD_BASE)));
    assert!(events.borrow().is_empty());
    // Hiding the pressed button ends the press in that commit's frame.
    move_to(cx, target);
    down(cx, target);
    commit(
        cx,
        &entity,
        patch(
            BUTTON,
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert!(pressed(cx, &entity).is_empty());
    assert_eq!(fill(cx, &entity, PARENT), Some(hsla(CARD_BASE)));
    up(cx, target);
    assert!(events.borrow().is_empty());
    // So does destroying it.
    commit(
        cx,
        &entity,
        patch(
            BUTTON,
            PropsPatch {
                hidden: Patch::Set(false),
                ..PropsPatch::default()
            },
        ),
    )?;
    move_to(cx, target);
    down(cx, target);
    assert_eq!(fill(cx, &entity, PARENT), Some(hsla(PARENT_PRESSED)));
    commit(
        cx,
        &entity,
        vec![
            Op::Remove {
                parent: id(PARENT),
                child: id(BUTTON),
            },
            Op::Destroy { id: id(BUTTON) },
        ],
    )?;
    assert!(pressed(cx, &entity).is_empty());
    assert_eq!(fill(cx, &entity, PARENT), Some(hsla(CARD_BASE)));
    up(cx, target);
    assert!(events.borrow().is_empty());
    Ok(())
}

#[::core::prelude::v1::test]
fn a_completed_press_is_still_one_event_on_release() -> TestResult {
    let (mut cx, entity, events) = window();
    let cx = &mut cx;
    commit(cx, &entity, button())?;
    let target = bounds_of(cx, &entity, BUTTON)?.center();
    move_to(cx, target);
    down(cx, target);
    up(cx, target);
    assert_eq!(events.borrow().as_slice(), [id(BUTTON)]);
    assert!(pressed(cx, &entity).is_empty());
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(HOVER)));
    Ok(())
}

#[::core::prelude::v1::test]
fn overlays_merge_as_style_then_hover_then_pressed() -> TestResult {
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    let (outline, hover_outline) = (colour(0, 0, 255), colour(0, 255, 0));
    commit(
        cx,
        &entity,
        vec![
            view(
                BUTTON,
                interactive(
                    Style {
                        background: Some(BASE),
                        border_width: Some(number(2.0)),
                        border_color: Some(outline),
                        ..sized(100.0, 40.0)
                    },
                    Style {
                        background: Some(HOVER),
                        border_color: Some(hover_outline),
                        ..Style::default()
                    },
                    background(PRESSED),
                    true,
                ),
            ),
            append(0, BUTTON),
            view(OTHER, styled(sized(100.0, 40.0))),
            append(0, OTHER),
        ],
    )?;
    let target = bounds_of(cx, &entity, BUTTON)?.center();
    move_to(cx, target);
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(HOVER)));
    assert_eq!(border(cx, &entity, BUTTON), Some(hsla(hover_outline)));
    // Hovered and pressed: pressed's background over hover's, hover's border kept.
    down(cx, target);
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(PRESSED)));
    assert_eq!(border(cx, &entity, BUTTON), Some(hsla(hover_outline)));
    // Pressed but no longer hovered: the base border returns, the press holds.
    let centre = bounds_of(cx, &entity, OTHER)?.center();
    move_to(cx, centre);
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(PRESSED)));
    assert_eq!(border(cx, &entity, BUTTON), Some(hsla(outline)));
    // A release reports where the pointer is, so the button is hovered again.
    up(cx, target);
    assert_eq!(fill(cx, &entity, BUTTON), Some(hsla(HOVER)));
    assert_eq!(border(cx, &entity, BUTTON), Some(hsla(hover_outline)));
    Ok(())
}

/// The 5,000-row benchmark list with `overlays`.
fn benchmark_list(
    overlays: &shapes::RowOverlays,
) -> Result<(VisualTestContext, View, shapes::ScrollList), Box<dyn Error>> {
    let (mut cx, entity, _) = window();
    let list = shapes::hover_list(5_000, id(0), 0, overlays)?;
    for batch in &list.batches {
        commit(&mut cx, &entity, batch.ops.clone())?;
    }
    Ok((cx, entity, list))
}

fn row(list: &shapes::ScrollList, index: usize) -> Result<u64, Box<dyn Error>> {
    Ok(list.rows.get(index).ok_or("row index")?.get())
}

#[::core::prelude::v1::test]
fn paint_only_overlays_touch_no_layout_and_unchanged_moves_draw_nothing() -> TestResult {
    let (mut cx, entity, list) = benchmark_list(&shapes::RowOverlays::paint_only())?;
    let cx = &mut cx;
    let first = bounds_of(cx, &entity, row(&list, 4)?)?;
    let second = bounds_of(cx, &entity, row(&list, 5)?)?;
    move_to(cx, first.center());
    let frames_before = frames(cx, &entity);
    let before = counters(cx, &entity);
    move_to(cx, second.center());
    let work = counters(cx, &entity) - before;
    assert_eq!(frames(cx, &entity), frames_before + 1);
    assert_eq!(
        fill(cx, &entity, row(&list, 5)?),
        Some(hsla(shapes::HOVER_BACKGROUND))
    );
    assert_eq!(fill(cx, &entity, row(&list, 4)?), Some(hsla(EVEN_ROW)));
    assert_eq!(
        Counters {
            painted: 0,
            extent_reads: 0,
            ..work
        },
        Counters::default(),
        "a paint-only hover change converts no style and writes no layout: {work:?}"
    );
    // A move within the hovered row changes nothing and draws no frame.
    let before = counters(cx, &entity);
    move_to(cx, second.center() + point(px(30.0), px(1.0)));
    assert_eq!(frames(cx, &entity), frames_before + 1);
    assert_eq!(counters(cx, &entity) - before, Counters::default());
    // Press-down paints the pressed overlay, again with no layout.
    let before = counters(cx, &entity);
    down(cx, second.center());
    let work = counters(cx, &entity) - before;
    assert_eq!(
        fill(cx, &entity, row(&list, 5)?),
        Some(hsla(shapes::PRESSED_BACKGROUND))
    );
    assert_eq!((work.styled, work.layout_writes, work.measures), (0, 0, 0));
    let before_release = frames(cx, &entity);
    up(cx, second.center());
    assert_eq!(frames(cx, &entity), before_release + 1);
    assert_eq!(
        fill(cx, &entity, row(&list, 5)?),
        Some(hsla(shapes::HOVER_BACKGROUND))
    );
    Ok(())
}

/// Background of the benchmark list's even rows.
const EVEN_ROW: Color = Color {
    r: 240,
    g: 242,
    b: 246,
    a: 255,
};

#[::core::prelude::v1::test]
fn layout_overlays_relayout_like_a_style_update_and_revert() -> TestResult {
    let (mut cx, entity, list) = benchmark_list(&shapes::RowOverlays::layout()?)?;
    let cx = &mut cx;
    let hovered_row = row(&list, 4)?;
    let next_row = row(&list, 5)?;
    let (row_before, next_before) = (
        bounds_of(cx, &entity, hovered_row)?,
        bounds_of(cx, &entity, next_row)?,
    );
    let before = counters(cx, &entity);
    move_to(cx, row_before.center());
    let hover = counters(cx, &entity) - before;
    assert_eq!((hover.styled, hover.layout_writes), (1, 1), "{hover:?}");
    assert_eq!((hover.paragraphs, hover.child_reads), (0, 0), "{hover:?}");
    // Padding grew from 4 to 8 on each edge, so the next row moved down by 8.
    let grown = bounds_of(cx, &entity, hovered_row)?;
    assert_eq!(grown.size.height, row_before.size.height + px(8.0));
    assert_eq!(
        bounds_of(cx, &entity, next_row)?.top(),
        next_before.top() + px(8.0)
    );
    // Leaving restores the base layout.
    leave(cx);
    assert_eq!(bounds_of(cx, &entity, hovered_row)?, row_before);
    assert_eq!(bounds_of(cx, &entity, next_row)?, next_before);
    // The overlay cost exactly what the same padding costs as an ordinary style update.
    let before = counters(cx, &entity);
    commit(
        cx,
        &entity,
        patch(
            hovered_row,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        padding: Some(Edges::from([number(8.0); 4])),
                        ..background(EVEN_ROW)
                    })
                    .into(),
                ),
                ..PropsPatch::default()
            },
        ),
    )?;
    let update = counters(cx, &entity) - before;
    assert_eq!(bounds_of(cx, &entity, hovered_row)?, grown);
    assert_eq!(hover, update);
    Ok(())
}

const PARAGRAPH: u64 = 65536;
const LINK: u64 = 65538;
const LINK_HOVER: Color = Color {
    r: 200,
    g: 0,
    b: 80,
    a: 255,
};

/// A paragraph of 10pt test glyphs, 6pt apart: "Read the " then a link span "docs"
/// with a hover colour and the pointer cursor, then " now"; and a second paragraph.
fn linked_paragraph() -> Vec<Op> {
    vec![
        text(
            PARAGRAPH,
            styled(Style {
                font_size: Some(number(10.0)),
                ..Style::default()
            }),
        ),
        raw(65537, "Read the "),
        text(
            LINK,
            Props {
                style: Style {
                    cursor: Some(Cursor::Pointer),
                    ..Style::default()
                }
                .into(),
                hover_style: Overlay::new(Style {
                    color: Some(LINK_HOVER),
                    ..Style::default()
                }),
                ..Props::default()
            },
        ),
        raw(65539, "docs"),
        raw(65540, " now"),
        text(65541, Props::default()),
        raw(65542, "Another paragraph"),
        append(LINK, 65539),
        append(PARAGRAPH, 65537),
        append(PARAGRAPH, LINK),
        append(PARAGRAPH, 65540),
        append(65541, 65542),
        append(0, PARAGRAPH),
        append(0, 65541),
    ]
}

/// Underline colours of the latest frame, left to right, one per painted run.
fn run_colours(cx: &mut VisualTestContext) -> Vec<Hsla> {
    let mut runs: Vec<_> = cx
        .update(|window, _| window.painted_underlines())
        .iter()
        .map(|underline| {
            (
                underline.bounds.origin.y.0,
                underline.bounds.origin.x.0,
                underline.color,
            )
        })
        .collect();
    runs.sort_by(|left, right| left.0.total_cmp(&right.0).then(left.1.total_cmp(&right.1)));
    runs.into_iter().map(|(_, _, colour)| colour).collect()
}

#[::core::prelude::v1::test]
fn a_colour_hover_on_a_link_span_reshapes_only_its_paragraph() -> TestResult {
    let _probe = probe::enable();
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    commit(cx, &entity, linked_paragraph())?;
    let paragraph = bounds_of(cx, &entity, PARAGRAPH)?;
    let y = paragraph.center().y;
    // Unset text takes the label ink (v51).
    let black = crate::selection_colors::TextInks::LIGHT.label;
    let link = paragraph.left() + px(9.0 * 6.0 + 9.0);
    let before = counters(cx, &entity);
    move_to(cx, point(link, y));
    let work = counters(cx, &entity) - before;
    assert_eq!(hovered(cx, &entity), ids(&[0, PARAGRAPH, LINK]));
    assert_eq!(cursor(cx, &entity), Cursor::Pointer);
    assert_eq!(
        run_colours(cx),
        [black, hsla(LINK_HOVER), black, black],
        "the link run alone takes the hover colour"
    );
    // One paragraph re-read and re-shaped for its new run colour; nothing laid out.
    assert_eq!((work.paragraphs, work.shapes), (1, 1), "{work:?}");
    assert_eq!((work.styled, work.layout_writes, work.measures), (0, 0, 0));
    // Off the link but on the paragraph: the link reverts and the cursor with it.
    move_to(cx, point(paragraph.left() + px(3.0), y));
    assert_eq!(hovered(cx, &entity), ids(&[0, PARAGRAPH]));
    assert_eq!(cursor(cx, &entity), Cursor::Default);
    // Adjacent runs of one colour paint as one underline.
    assert!(run_colours(cx).iter().all(|colour| *colour == black));
    Ok(())
}

#[::core::prelude::v1::test]
fn the_cursor_is_the_innermost_declared_along_the_hover_chain() -> TestResult {
    const OUTER: u64 = 65536;
    const LABEL: u64 = 65537;
    const QUIET: u64 = 65539;
    const PRESS: u64 = 65540;
    let (mut cx, entity, _) = window();
    let cx = &mut cx;
    let with_cursor = |cursor, style: Style| Style {
        cursor: Some(cursor),
        ..style
    };
    commit(
        cx,
        &entity,
        vec![
            view(
                OUTER,
                styled(with_cursor(
                    Cursor::Pointer,
                    Style {
                        padding: Some(Edges::from([number(20.0); 4])),
                        gap: Some(number(10.0)),
                        ..Style::default()
                    },
                )),
            ),
            text(LABEL, styled(with_cursor(Cursor::Text, Style::default()))),
            raw(65538, "label"),
            view(QUIET, styled(sized(100.0, 20.0))),
            view(
                PRESS,
                interactive(
                    with_cursor(Cursor::Pointer, sized(100.0, 20.0)),
                    Style::default(),
                    with_cursor(Cursor::Default, Style::default()),
                    true,
                ),
            ),
            append(LABEL, 65538),
            append(OUTER, LABEL),
            append(OUTER, QUIET),
            append(OUTER, PRESS),
            append(0, OUTER),
        ],
    )?;
    let centre = bounds_of(cx, &entity, LABEL)?.center();
    move_to(cx, centre);
    assert_eq!(cursor(cx, &entity), Cursor::Text);
    // A child with no cursor shows its ancestor's.
    let centre = bounds_of(cx, &entity, QUIET)?.center();
    move_to(cx, centre);
    assert_eq!(cursor(cx, &entity), Cursor::Pointer);
    let corner = bounds_of(cx, &entity, OUTER)?.origin + point(px(5.0), px(5.0));
    move_to(cx, corner);
    assert_eq!(cursor(cx, &entity), Cursor::Pointer);
    // A pressed overlay's cursor applies while the press is held.
    let press = bounds_of(cx, &entity, PRESS)?.center();
    move_to(cx, press);
    assert_eq!(cursor(cx, &entity), Cursor::Pointer);
    down(cx, press);
    assert_eq!(cursor(cx, &entity), Cursor::Default);
    up(cx, press);
    assert_eq!(cursor(cx, &entity), Cursor::Pointer);
    // A commit changing a hovered node's cursor applies at once.
    commit(
        cx,
        &entity,
        patch(
            PRESS,
            PropsPatch {
                style: Patch::Set((with_cursor(Cursor::Text, sized(100.0, 20.0))).into()),
                ..PropsPatch::default()
            },
        ),
    )?;
    assert_eq!(cursor(cx, &entity), Cursor::Text);
    leave(cx);
    assert_eq!(cursor(cx, &entity), Cursor::Default);
    Ok(())
}

mod tooltip {
    use super::*;
    use std::time::Duration;
    use tansy_core::{Accessibility, AccessibilityText};

    fn declaration(text: &str) -> Result<Accessibility, tansy_core::ValueError> {
        Ok(Accessibility {
            tooltip: AccessibilityText::new(text.to_owned())?,
            ..Accessibility::default()
        })
    }

    fn props(text: &str) -> Result<Props, tansy_core::ValueError> {
        Ok(Props {
            style: sized(100.0, 40.0).into(),
            accessibility: Some(Box::new(declaration(text)?)),
            ..Props::default()
        })
    }

    fn advance(cx: &mut VisualTestContext, milliseconds: u64) {
        cx.background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while cx.background_executor.tick() {}
        cx.run_until_parked();
    }

    fn shown(cx: &mut VisualTestContext, view: &View) -> Option<NodeId> {
        cx.update(|_, cx| {
            view.read(cx)
                .renderer
                .shown_tooltip()
                .map(|(owner, _)| owner)
        })
    }

    fn move_at(cx: &mut VisualTestContext, y: f32) {
        move_to(cx, point(px(10.0), px(y)));
    }

    #[test]
    fn delay_cancel_warm_switch_and_grace_are_native_and_event_free() -> TestResult {
        let (mut cx, view, events) = window();
        commit(
            &mut cx,
            &view,
            vec![
                fixtures::view(CARD, props("first")?),
                fixtures::view(FIRST, props("second")?),
                append(0, CARD),
                append(0, FIRST),
            ],
        )?;
        move_at(&mut cx, 10.0);
        advance(&mut cx, 499);
        assert_eq!(shown(&mut cx, &view), None);
        advance(&mut cx, 1);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        move_at(&mut cx, 50.0);
        assert_eq!(shown(&mut cx, &view), Some(id(FIRST)));
        move_at(&mut cx, 100.0);
        advance(&mut cx, 499);
        move_at(&mut cx, 10.0);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        move_at(&mut cx, 100.0);
        advance(&mut cx, 500);
        move_at(&mut cx, 50.0);
        assert_eq!(shown(&mut cx, &view), None);
        advance(&mut cx, 100);
        move_at(&mut cx, 100.0);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), None);
        assert!(events.borrow().is_empty());
        Ok(())
    }

    #[test]
    fn press_suppresses_same_owner_and_replayed_moves_do_not_restart_wait() -> TestResult {
        let (mut cx, view, events) = window();
        commit(
            &mut cx,
            &view,
            vec![fixtures::view(CARD, props("first")?), append(0, CARD)],
        )?;
        move_at(&mut cx, 10.0);
        advance(&mut cx, 500);
        down(&mut cx, point(px(10.0), px(10.0)));
        up(&mut cx, point(px(10.0), px(10.0)));
        move_at(&mut cx, 11.0);
        advance(&mut cx, 600);
        assert_eq!(shown(&mut cx, &view), None);
        move_at(&mut cx, 100.0);
        move_at(&mut cx, 10.0);
        advance(&mut cx, 250);
        move_at(&mut cx, 10.0);
        advance(&mut cx, 250);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        assert!(events.borrow().is_empty());
        Ok(())
    }

    #[test]
    fn innermost_owner_text_update_reset_hidden_destroy_and_rehover() -> TestResult {
        let (mut cx, view, events) = window();
        let mut parent = props("parent")?;
        parent.style = sized(100.0, 100.0).into();
        commit(
            &mut cx,
            &view,
            vec![
                fixtures::view(CARD, parent),
                fixtures::view(FIRST, props("child")?),
                append(CARD, FIRST),
                append(0, CARD),
            ],
        )?;
        move_at(&mut cx, 10.0);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(FIRST)));
        commit(
            &mut cx,
            &view,
            patch(
                FIRST,
                PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(declaration("changed")?))),
                    ..PropsPatch::default()
                },
            ),
        )?;
        assert_eq!(shown(&mut cx, &view), Some(id(FIRST)));
        commit(
            &mut cx,
            &view,
            patch(
                FIRST,
                PropsPatch {
                    accessibility: Some(Box::new(Patch::Reset)),
                    ..PropsPatch::default()
                },
            ),
        )?;
        advance(&mut cx, 600);
        assert_eq!(shown(&mut cx, &view), None);
        move_at(&mut cx, 11.0);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        commit(
            &mut cx,
            &view,
            patch(
                CARD,
                PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            ),
        )?;
        assert_eq!(shown(&mut cx, &view), None);
        commit(
            &mut cx,
            &view,
            patch(
                CARD,
                PropsPatch {
                    hidden: Patch::Set(false),
                    ..PropsPatch::default()
                },
            ),
        )?;
        advance(&mut cx, 600);
        assert_eq!(shown(&mut cx, &view), None);
        move_at(&mut cx, 12.0);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        commit(
            &mut cx,
            &view,
            vec![
                Op::Remove {
                    parent: id(0),
                    child: id(CARD),
                },
                Op::Destroy { id: id(CARD) },
            ],
        )?;
        assert_eq!(shown(&mut cx, &view), None);
        assert!(events.borrow().is_empty());
        Ok(())
    }

    #[test]
    fn thousand_owner_oscillations_keep_one_pending_deadline_and_no_events() -> TestResult {
        let (mut cx, view, events) = window();
        commit(
            &mut cx,
            &view,
            vec![
                fixtures::view(CARD, props("first")?),
                fixtures::view(FIRST, props("second")?),
                append(0, CARD),
                append(0, FIRST),
            ],
        )?;
        for step in 0..1000 {
            advance(&mut cx, 1);
            move_at(&mut cx, if step % 2 == 0 { 10.0 } else { 50.0 });
            assert!(cx.update(|_, cx| view.read(cx).renderer.tooltip_deadline().is_some()));
        }
        assert_eq!(cx.update(|_, cx| view.read(cx).tooltip_timer_starts), 1000);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(FIRST)));
        assert!(cx.update(|_, cx| view.read(cx).renderer.tooltip_deadline().is_none()));
        assert!(events.borrow().is_empty());
        Ok(())
    }
    #[test]
    fn key_wheel_exit_and_deactivation_clear_warmth() -> TestResult {
        for action in ["key", "wheel", "exit", "deactivate"] {
            let (mut cx, view, _) = window();
            cx.update(|window, _| window.activate_window());
            commit(
                &mut cx,
                &view,
                vec![fixtures::view(CARD, props("first")?), append(0, CARD)],
            )?;
            move_at(&mut cx, 10.0);
            advance(&mut cx, 500);
            assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
            match action {
                "key" => cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke {
                        key: "a".into(),
                        ..Default::default()
                    },
                    is_held: false,
                    prefer_character_input: false,
                }),
                "wheel" => cx.simulate_event(ScrollEvent {
                    position: point(px(10.0), px(10.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(-1.0))),
                    ..Default::default()
                }),
                "exit" => leave(&mut cx),
                "deactivate" => cx.deactivate_window(),
                _ => unreachable!("fixed actions"),
            }
            assert_eq!(shown(&mut cx, &view), None, "{action}");
            advance(&mut cx, 600);
            assert_eq!(shown(&mut cx, &view), None, "{action}");
            move_at(&mut cx, 11.0);
            advance(&mut cx, 499);
            assert_eq!(shown(&mut cx, &view), None, "{action}");
            advance(&mut cx, 1);
            assert_eq!(
                shown(&mut cx, &view),
                if action == "deactivate" {
                    None
                } else {
                    Some(id(CARD))
                },
                "{action}"
            );
        }
        Ok(())
    }

    #[test]
    fn newly_opened_modal_hides_and_blocks_underlying_owner() -> TestResult {
        let (mut cx, view, _) = window();
        commit(
            &mut cx,
            &view,
            vec![fixtures::view(CARD, props("first")?), append(0, CARD)],
        )?;
        move_at(&mut cx, 10.0);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        commit(
            &mut cx,
            &view,
            vec![
                fixtures::view(
                    FIRST,
                    Props {
                        view: tansy_core::Layer::Modal(tansy_core::ModalLayer {
                            open: true,
                            animation: tansy_core::LayerAnimation::None,
                        })
                        .into(),
                        ..Props::default()
                    },
                ),
                append(0, FIRST),
            ],
        )?;
        assert_eq!(shown(&mut cx, &view), None);
        move_at(&mut cx, 11.0);
        advance(&mut cx, 600);
        assert_eq!(shown(&mut cx, &view), None);
        Ok(())
    }
    #[test]
    fn tooltip_only_overlay_takes_hover_but_press_passes_to_lower_sibling() -> TestResult {
        let (mut cx, entity, events) = window();
        let mut overlay = props("overlay")?;
        overlay.style = Style {
            margin: Some(margin_top(-40.0)),
            ..sized(100.0, 40.0)
        }
        .into();
        commit(
            &mut cx,
            &entity,
            vec![
                fixtures::view(CARD, pressable(sized(100.0, 40.0))),
                fixtures::view(FIRST, overlay),
                append(0, CARD),
                append(0, FIRST),
            ],
        )?;
        move_at(&mut cx, 10.0);
        assert_eq!(hovered(&mut cx, &entity), vec![id(0), id(FIRST)]);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &entity), Some(id(FIRST)));
        down(&mut cx, point(px(10.0), px(10.0)));
        up(&mut cx, point(px(10.0), px(10.0)));
        assert_eq!(*events.borrow(), vec![id(CARD)]);
        Ok(())
    }

    #[test]
    fn open_topmost_popover_blocks_owner_below_it() -> TestResult {
        use tansy_core::{
            Layer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
            PopoverNavigation, PopoverSide,
        };
        let (mut cx, entity, _) = window();
        commit(
            &mut cx,
            &entity,
            vec![
                fixtures::view(CARD, props("under menu")?),
                append(0, CARD),
                fixtures::view(
                    FIRST,
                    Props {
                        style: sized(100.0, 40.0).into(),
                        view: Layer::Popover(PopoverLayer {
                            anchor: PopoverAnchor::Point([
                                Finite::new(200.0)?,
                                Finite::new(200.0)?,
                            ]),
                            side: PopoverSide::Bottom,
                            align: PopoverAlign::Start,
                            offset: NonNegative::ZERO,
                            match_width: false,
                            navigation: PopoverNavigation::Tab,
                            initial_focus: PopoverInitialFocus::First,
                        })
                        .into(),
                        ..Props::default()
                    },
                ),
                append(0, FIRST),
            ],
        )?;
        move_at(&mut cx, 10.0);
        advance(&mut cx, 600);
        assert_eq!(shown(&mut cx, &entity), None);
        Ok(())
    }
    #[test]
    fn headless_clock_and_shown_text_use_production_timer() -> TestResult {
        let mut native = crate::headless::Headless::new()?;
        native.handle().submit(batch(vec![
            fixtures::view(CARD, props("native text")?),
            append(0, CARD),
        ]))?;
        native.apply_next()?;
        native.move_pointer((10.0, 10.0));
        native.advance_clock(499);
        assert_eq!(native.tooltip(), None);
        native.advance_clock(1);
        assert_eq!(native.tooltip(), Some((id(CARD), "native text".to_owned())));
        Ok(())
    }
    #[test]
    fn text_only_interest_and_held_button_never_show_until_released_and_moved() -> TestResult {
        let (mut cx, entity, _) = window();
        commit(
            &mut cx,
            &entity,
            vec![
                fixtures::text(CARD, props("text tooltip")?),
                raw(FIRST, "text"),
                append(CARD, FIRST),
                append(0, CARD),
            ],
        )?;
        cx.simulate_mouse_move(
            point(px(10.0), px(10.0)),
            Some(MouseButton::Right),
            Modifiers::default(),
        );
        advance(&mut cx, 600);
        assert_eq!(shown(&mut cx, &entity), None);
        cx.simulate_mouse_up(
            point(px(10.0), px(10.0)),
            MouseButton::Right,
            Modifiers::default(),
        );
        move_at(&mut cx, 100.0);
        move_at(&mut cx, 10.0);
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &entity), Some(id(CARD)));
        Ok(())
    }
}

/// Regressions for ownership changes across commits and cold dismissals.
mod tooltip_regressions {
    use super::*;
    use std::time::Duration;
    use tansy_core::{Accessibility, AccessibilityText};

    fn declaration(text: &str) -> Result<Accessibility, tansy_core::ValueError> {
        Ok(Accessibility {
            tooltip: AccessibilityText::new(text.to_owned())?,
            ..Accessibility::default()
        })
    }

    fn props(text: &str) -> Result<Props, tansy_core::ValueError> {
        Ok(Props {
            style: sized(100.0, 40.0).into(),
            accessibility: Some(Box::new(declaration(text)?)),
            ..Props::default()
        })
    }

    fn advance(cx: &mut VisualTestContext, milliseconds: u64) {
        cx.background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while cx.background_executor.tick() {}
        cx.run_until_parked();
    }

    fn shown(cx: &mut VisualTestContext, view: &View) -> Option<NodeId> {
        cx.update(|_, cx| {
            view.read(cx)
                .renderer
                .shown_tooltip()
                .map(|(owner, _)| owner)
        })
    }

    fn at(y: f32) -> Point<Pixels> {
        point(px(10.0), px(y))
    }

    fn hidden(node: u64, value: bool) -> Vec<Op> {
        patch(
            node,
            PropsPatch {
                hidden: Patch::Set(value),
                ..PropsPatch::default()
            },
        )
    }

    /// Design §4.2/§4.3: press suppression lasts "until the owner changes"; leaving
    /// the owner for empty space inside the window ends it (existing test
    /// `press_suppresses_same_owner`...). Leaving the window clears hover too (owner
    /// none, cold hide), yet re-entering straight onto the same owner stays suppressed
    /// forever, because `pointer_left` never updates `Tooltip::owner`.
    #[test]
    fn window_exit_ends_press_suppression() -> TestResult {
        let (mut cx, view, _) = window();
        commit(
            &mut cx,
            &view,
            vec![fixtures::view(CARD, props("a")?), append(0, CARD)],
        )?;
        move_to(&mut cx, at(10.0));
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        down(&mut cx, at(10.0));
        up(&mut cx, at(10.0));
        leave(&mut cx);
        assert!(hovered(&mut cx, &view).is_empty());
        move_to(&mut cx, at(12.0));
        advance(&mut cx, 600);
        move_to(&mut cx, at(13.0));
        advance(&mut cx, 600);
        assert_eq!(
            shown(&mut cx, &view),
            Some(id(CARD)),
            "re-entered owner never shows"
        );
        Ok(())
    }

    /// Design §4.2: "After a press, nothing shows until the owner changes". Here B is
    /// pressed and the pointer never leaves B, yet B's tooltip shows 500 ms after the
    /// next 1 pt move: a rehover-driven owner change left `Tooltip::owner` at A, so the
    /// press on B records `pressed_owner = B` while `owner` is still A, and the next
    /// move sees A != B as an owner change and clears the suppression.
    #[test]
    fn press_suppression_survives_rehover_owner_change() -> TestResult {
        let (mut cx, view, _) = window();
        commit(
            &mut cx,
            &view,
            vec![
                fixtures::view(CARD, props("a")?),
                fixtures::view(FIRST, props("b")?),
                append(0, CARD),
                append(0, FIRST),
            ],
        )?;
        move_to(&mut cx, at(10.0));
        down(&mut cx, at(10.0));
        up(&mut cx, at(10.0));
        // Clicking A hides it; B moves up under the resting pointer.
        commit(&mut cx, &view, hidden(CARD, true))?;
        assert_eq!(hovered(&mut cx, &view).last(), Some(&id(FIRST)));
        down(&mut cx, at(10.0));
        up(&mut cx, at(10.0));
        move_to(&mut cx, at(11.0));
        advance(&mut cx, 600);
        assert_eq!(
            shown(&mut cx, &view),
            None,
            "just-pressed owner shows its tooltip"
        );
        Ok(())
    }

    /// Design §4.3: owner hidden → hide, cold; "after a cold hide, nothing shows until
    /// the next real pointer move". When the owner is hidden and shown again by two
    /// batches that land before a frame, `commit_interaction` clears `tooltip_owner`
    /// but leaves `interaction.target`, so `hover`'s same-target early return never
    /// resolves the owner again: no real move inside the owner ever shows it.
    #[test]
    fn hide_then_unhide_before_a_frame_keeps_ownership() -> TestResult {
        let (mut cx, view, _) = window();
        commit(
            &mut cx,
            &view,
            vec![fixtures::view(CARD, props("a")?), append(0, CARD)],
        )?;
        move_to(&mut cx, at(10.0));
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                view.apply(batch(hidden(CARD, true)), cx)?;
                view.apply(batch(hidden(CARD, false)), cx)
            })
        })?;
        assert_eq!(shown(&mut cx, &view), None);
        for y in [11.0, 12.0, 13.0, 14.0] {
            move_to(&mut cx, at(y));
            advance(&mut cx, 600);
        }
        assert_eq!(hovered(&mut cx, &view).last(), Some(&id(CARD)));
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)), "owner lost for good");
        Ok(())
    }

    /// Design §6: "one reshape per batch" for batches that change the shown owner's
    /// tooltip; the memo is keyed by text allocation, so a batch that changes only the
    /// owner's *label* (tooltip text identical) also reshapes it.
    #[test]
    fn label_only_patch_does_not_reshape() -> TestResult {
        let (mut cx, view, _) = window();
        commit(
            &mut cx,
            &view,
            vec![fixtures::view(CARD, props("a")?), append(0, CARD)],
        )?;
        move_to(&mut cx, at(10.0));
        advance(&mut cx, 500);
        assert_eq!(shown(&mut cx, &view), Some(id(CARD)));
        let before = cx.update(|_, cx| view.read(cx).renderer.counters().shapes);
        for step in 0..10 {
            let mut changed = declaration("a")?;
            changed.label = AccessibilityText::new(format!("label {step}"))?;
            commit(
                &mut cx,
                &view,
                patch(
                    CARD,
                    PropsPatch {
                        accessibility: Some(Box::new(Patch::Set(changed))),
                        ..PropsPatch::default()
                    },
                ),
            )?;
        }
        let after = cx.update(|_, cx| view.read(cx).renderer.counters().shapes);
        assert_eq!(after - before, 0, "label-only batches reshaped the tooltip");
        commit(
            &mut cx,
            &view,
            patch(
                CARD,
                PropsPatch {
                    accessibility: Some(Box::new(Patch::Set(declaration("changed")?))),
                    ..PropsPatch::default()
                },
            ),
        )?;
        assert_eq!(
            cx.update(|_, cx| view.read(cx).renderer.counters().shapes) - after,
            1
        );
        advance(&mut cx, 600);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).renderer.counters().shapes) - after,
            1
        );
        Ok(())
    }
}
