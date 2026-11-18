//! Text input painting, geometry and pointer selection through the production element,
//! with GPUI's fixed-advance test shaper (one glyph per scalar, 0.6 em wide, two em for
//! a scalar outside the BMP) in a scale-2 test window.
use super::{fixtures::*, *};
use gpui::{Pixels, VisualTestContext};
use tansy_core::editing::{ByteOffset, Selection, grapheme_range};
use tansy_core::{
    Color, Edges, ItemExtent, ListAxis, ListConfig, Overscan, Patch, PropsPatch, TextInputPatch,
    TextInputProps,
};

const INPUT: u64 = 65_536;
const OTHER: u64 = 65_537;

fn input_props(text: &str, placeholder: &str, style: Style) -> Box<TextInputProps> {
    let mut props = TextInputProps::default();
    *props.props.style = style;
    props.default_value = text.into();
    props.placeholder = placeholder.into();
    Box::new(props)
}

fn input(id_value: u64, text: &str, placeholder: &str, style: Style) -> Op {
    Op::Create {
        id: id(id_value),
        kind: Kind::TextInput(input_props(text, placeholder, style)),
    }
}

fn padded(width: f64, height: f64, padding: f64, border: f64) -> Result<Style, Box<dyn Error>> {
    let edge = NonNegative::new(padding)?;
    Ok(Style {
        padding: Some(Edges {
            top: edge,
            right: edge,
            bottom: edge,
            left: edge,
        }),
        border_width: Some(NonNegative::new(border)?),
        border_color: Some(Color::from([0, 0, 0, 255])),
        ..sized(width, height)
    })
}

/// A fixed-size box that a scroll container's column does not shrink.
fn rigid(width: f64, height: f64) -> Result<Style, Box<dyn Error>> {
    Ok(Style {
        shrink: Some(NonNegative::new(0.0)?),
        ..sized(width, height)
    })
}

type Window = (gpui::Entity<Surface>, VisualTestContext);

fn mounted(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Window, Box<dyn Error>> {
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut cx = cx.clone();
    commit(&mut cx, &entity, ops)?;
    Ok((entity, cx))
}

fn painted_input(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> Result<crate::retained::PaintedInput, Box<dyn Error>> {
    cx.update(|_, cx| entity.read(cx).renderer.painted_input(id(node)))
        .ok_or_else(|| format!("input {node} was not painted").into())
}

fn selection(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
) -> (usize, usize) {
    cx.update(|_, cx| {
        entity
            .read(cx)
            .tree
            .edit_state(id(node))
            .map_or((usize::MAX, usize::MAX), |state| {
                let selection = state.selection();
                (selection.anchor.0, selection.head.0)
            })
    })
}

fn counters(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> crate::retained::Counters {
    cx.update(|_, cx| entity.read(cx).renderer.counters())
}

/// Draws one full frame, as the platform does on a refresh.
fn redraw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn press(cx: &mut VisualTestContext, x: Pixels, y: Pixels, shift: bool) {
    let modifiers = if shift {
        Modifiers::shift()
    } else {
        Modifiers::default()
    };
    cx.simulate_mouse_down(point(x, y), MouseButton::Left, modifiers);
}

fn release(cx: &mut VisualTestContext, x: Pixels, y: Pixels) {
    cx.simulate_mouse_up(point(x, y), MouseButton::Left, Modifiers::default());
}

fn click(cx: &mut VisualTestContext, x: Pixels, y: Pixels, shift: bool) {
    press(cx, x, y, shift);
    release(cx, x, y);
}

/// Sets the selection from native code, as a keyboard command will, and draws.
fn select(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
    node: u64,
    anchor: usize,
    head: usize,
) -> TestResult {
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            cx.notify();
            surface.tree.set_selection(
                id(node),
                Selection {
                    anchor: ByteOffset(anchor),
                    head: ByteOffset(head),
                },
            )
        })
    })?;
    redraw(cx);
    Ok(())
}

fn close(left: Pixels, right: Pixels) -> bool {
    (f32::from(left) - f32::from(right)).abs() < 1e-3
}

/// Every extended grapheme boundary of `text`.
fn boundaries(text: &str) -> Vec<usize> {
    (0..=text.len())
        .filter(|&offset| {
            text.is_char_boundary(offset) && {
                let range = grapheme_range(text, ByteOffset(offset));
                range.start == range.end
            }
        })
        .collect()
}

#[::core::prelude::v1::test]
fn placeholder_is_muted_text_is_live_and_caret_shows_only_while_focused() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(
        &mut app,
        vec![
            input(INPUT, "", "Search", sized(200.0, 30.0)),
            append(0, INPUT),
            input(OTHER, "hello", "unused", sized(200.0, 30.0)),
            append(0, OTHER),
        ],
    )?;
    let cx = &mut cx;
    let empty = painted_input(cx, &entity, INPUT)?;
    assert!(empty.placeholder);
    assert_eq!(empty.text.as_ref(), "Search");
    assert_eq!(
        empty.color,
        crate::selection_colors::TextInks::LIGHT.placeholder
    );
    assert_eq!(empty.caret, None);
    let filled = painted_input(cx, &entity, OTHER)?;
    assert!(!filled.placeholder);
    assert_eq!(filled.text.as_ref(), "hello");
    // An unset value paints in the label ink, as `AppKit`'s editable field does (v51).
    assert_eq!(filled.color, crate::selection_colors::TextInks::LIGHT.label);
    assert_eq!(filled.caret, None);
    // Six test glyphs of 0.6 × 14pt.
    assert!(close(empty.line.width, px(6.0 * 8.4)));

    click(cx, px(50.0), px(15.0), false);
    let focused = painted_input(cx, &entity, INPUT)?;
    let caret = focused.caret.ok_or("focused input draws a caret")?;
    // An empty input's caret sits at the content origin, one logical pixel wide.
    assert_eq!(caret.origin.x, focused.origin.x);
    assert_eq!(caret.size.width, px(1.0));
    assert_eq!(focused.selection, None);
    assert_eq!(painted_input(cx, &entity, OTHER)?.caret, None);
    // The caret is a real quad in GPUI's scene, masked to the content box.
    let scale = cx.update(|window, _| window.scale_factor());
    assert!((scale - 2.0).abs() < f32::EPSILON);
    let quads = cx.update(|window, _| window.painted_quads());
    assert!(quads.iter().any(|quad| quad.bounds == caret.scale(scale)
        && quad.content_mask.bounds == focused.clip.scale(scale)));

    // Focus moves to the other input; an empty area preserves its caret.
    click(cx, px(50.0), px(45.0), false);
    assert_eq!(painted_input(cx, &entity, INPUT)?.caret, None);
    assert!(painted_input(cx, &entity, OTHER)?.caret.is_some());
    let caret = painted_input(cx, &entity, OTHER)?.caret;
    click(cx, px(400.0), px(400.0), false);
    assert_eq!(painted_input(cx, &entity, OTHER)?.caret, caret);
    Ok(())
}

#[::core::prelude::v1::test]
fn clicks_land_on_the_nearest_grapheme_boundary_never_inside_one() -> TestResult {
    // Combining acute, a non-BMP emoji, a ZWJ family and a flag pair.
    let text = "ae\u{301}😀👨‍👩‍👧🇯🇵x";
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(
        &mut app,
        vec![input(INPUT, text, "", sized(400.0, 30.0)), append(0, INPUT)],
    )?;
    let cx = &mut cx;
    click(cx, px(5.0), px(15.0), false);
    let painted = painted_input(cx, &entity, INPUT)?;
    let line = painted.line.clone();
    let stops = boundaries(text);
    // The test shaper gives each scalar its own glyph, so many glyph starts fall inside
    // clusters; every hit must still be a cluster edge, and the one nearest the pointer.
    // The input starts at the window's left edge; a press left of it is outside.
    let mut x = painted.origin.x + px(0.3);
    while x < painted.origin.x + line.width + px(6.0) {
        click(cx, x, px(15.0), false);
        let (anchor, head) = selection(cx, &entity, INPUT);
        assert_eq!(anchor, head);
        assert!(stops.contains(&head), "{head} is inside a grapheme");
        let distance = |offset: usize| (painted.origin.x + line.x_for_index(offset) - x).abs();
        let best = stops
            .iter()
            .map(|&offset| distance(offset))
            .fold(f32::INFINITY, |best, value| best.min(f32::from(value)));
        assert!(
            (f32::from(distance(head)) - best).abs() < 1e-3,
            "x {x:?} chose {head}, which is not nearest"
        );
        x += px(1.3);
    }
    // Explicit cases: just right of the combining mark's own glyph start snaps to the
    // end of "é", and the middle of the family snaps to one of its edges.
    click(
        cx,
        painted.origin.x + line.x_for_index(2) + px(2.0),
        px(15.0),
        false,
    );
    assert_eq!(selection(cx, &entity, INPUT).1, 4);
    let family = 8.."👨‍👩‍👧".len() + 8;
    let middle = (line.x_for_index(family.start) + line.x_for_index(family.end)) / 2.0;
    click(cx, painted.origin.x + middle + px(1.0), px(15.0), false);
    assert_eq!(selection(cx, &entity, INPUT).1, family.end);
    // UTF-16 conversions use the same line: offset 4 is inside 😀's surrogate pair
    // and rounds forward to after it.
    let (x_inside, x_after, end_units, end_x) = cx.update(|_, cx| {
        let surface = entity.read(cx);
        let renderer = &surface.renderer;
        (
            renderer.input_x_for_utf16(&surface.tree, id(INPUT), 4),
            renderer.input_x_for_utf16(&surface.tree, id(INPUT), 5),
            renderer.input_utf16_for_x(&surface.tree, id(INPUT), px(10_000.0)),
            renderer.input_x_for_utf16(&surface.tree, id(INPUT), usize::MAX),
        )
    });
    assert_eq!(x_inside, x_after);
    assert_eq!(x_inside, Some(painted.origin.x + line.x_for_index(8)));
    assert_eq!(end_units, Some(text.encode_utf16().count()));
    assert_eq!(end_x, Some(painted.origin.x + line.width));
    Ok(())
}

#[::core::prelude::v1::test]
fn shift_click_and_drag_select_and_the_rectangle_matches_the_line() -> TestResult {
    let text = "hello world";
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(
        &mut app,
        vec![input(INPUT, text, "", sized(300.0, 30.0)), append(0, INPUT)],
    )?;
    let cx = &mut cx;
    let line = painted_input(cx, &entity, INPUT)?.line;
    let origin = painted_input(cx, &entity, INPUT)?.origin;
    let at = |offset: usize| origin.x + line.x_for_index(offset) + px(1.0);
    click(cx, at(2), px(15.0), false);
    assert_eq!(selection(cx, &entity, INPUT), (2, 2));
    click(cx, at(7), px(15.0), true);
    assert_eq!(selection(cx, &entity, INPUT), (2, 7));
    let painted = painted_input(cx, &entity, INPUT)?;
    let rectangle = painted.selection.ok_or("a selection is drawn")?;
    let scale = cx.update(|window, _| window.scale_factor());
    // Edges are the line's x positions, snapped to device pixels as GPUI draws quads.
    let device = |value: Pixels| f32::from(value) * scale;
    let left = origin.x + line.x_for_index(2);
    let right = origin.x + line.x_for_index(7);
    assert!((device(rectangle.left()) - device(left)).abs() <= 0.5);
    assert!((device(rectangle.right()) - device(right)).abs() <= 0.5);
    assert!(
        (device(rectangle.size.width) - device(line.x_for_index(7) - line.x_for_index(2))).abs()
            <= 1.0
    );
    let quads = cx.update(|window, _| window.painted_quads());
    assert!(
        quads
            .iter()
            .any(|quad| quad.bounds == rectangle.scale(scale))
    );
    // The caret geometry is at the head, the moving end, snapped the same way; beside a
    // range an editable input draws no caret quad there, as `AppKit` hides its
    // insertion point (CARET-1b).
    let caret = painted.caret.ok_or("caret")?;
    assert!((device(caret.origin.x) - device(right)).abs() <= 0.5);
    assert!(!quads.iter().any(|quad| quad.bounds == caret.scale(scale)));
    // Shift-click backwards keeps the anchor and reverses the selection.
    click(cx, at(0), px(15.0), true);
    assert_eq!(selection(cx, &entity, INPUT), (2, 0));

    // A drag selects from the press point; past either end it clamps to that end.
    press(cx, at(1), px(15.0), false);
    cx.simulate_mouse_move(
        point(at(9), px(15.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(selection(cx, &entity, INPUT), (1, 9));
    cx.simulate_mouse_move(
        point(px(600.0), px(200.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(selection(cx, &entity, INPUT), (1, text.len()));
    cx.simulate_mouse_move(
        point(px(-20.0), px(15.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(selection(cx, &entity, INPUT), (1, 0));
    release(cx, px(-20.0), px(15.0));
    // After the release a held-button move no longer drags.
    cx.simulate_mouse_move(
        point(at(5), px(15.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    assert_eq!(selection(cx, &entity, INPUT), (1, 0));
    // A drag that starts outside every input selects nothing.
    press(cx, px(500.0), px(300.0), false);
    cx.simulate_mouse_move(
        point(at(5), px(15.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    release(cx, at(5), px(15.0));
    assert_eq!(selection(cx, &entity, INPUT), (1, 0));
    Ok(())
}

#[::core::prelude::v1::test]
fn horizontal_scroll_keeps_the_head_visible_and_hits_follow_it() -> TestResult {
    let text = "abcdefghijklmnopqrstuvwxyz0123456789";
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(
        &mut app,
        vec![input(INPUT, text, "", sized(60.0, 30.0)), append(0, INPUT)],
    )?;
    let cx = &mut cx;
    click(cx, px(2.0), px(15.0), false);
    select(cx, &entity, INPUT, 0, 0)?;
    let start = painted_input(cx, &entity, INPUT)?;
    assert_eq!(start.scroll, px(0.0));
    select(cx, &entity, INPUT, text.len(), text.len())?;
    let end = painted_input(cx, &entity, INPUT)?;
    // Moving to the end scrolls just far enough to show the caret at the right edge.
    let line_width = 36.0 * 8.4;
    assert!(close(end.scroll, px(line_width + 1.0 - 60.0)));
    let caret = end.caret.ok_or("caret")?;
    assert!(caret.left() >= end.clip.left());
    assert!(caret.right() <= end.clip.right() + px(0.5));
    // A click near the left edge maps through the same scroll offset as paint.
    let x = end.clip.left() + px(3.0);
    click(cx, x, px(15.0), false);
    let (_, head) = selection(cx, &entity, INPUT);
    let landed = cx
        .update(|_, cx| {
            let surface = entity.read(cx);
            let units = tansy_core::editing::utf8_to_utf16(text, ByteOffset(head)).0;
            surface
                .renderer
                .input_x_for_utf16(&surface.tree, id(INPUT), units)
        })
        .ok_or("geometry")?;
    assert!(
        (f32::from(landed) - f32::from(x)).abs() <= 4.2,
        "{landed:?} vs {x:?}"
    );
    assert!(head > 20, "the hit is in scrolled text, not at {head}");
    // Moving back home scrolls back to the start.
    select(cx, &entity, INPUT, 0, 0)?;
    assert_eq!(painted_input(cx, &entity, INPUT)?.scroll, px(0.0));
    Ok(())
}

#[::core::prelude::v1::test]
fn padding_ancestor_scroll_and_scale_keep_hit_and_paint_consistent() -> TestResult {
    const SCROLLER: u64 = 65_538;
    let text = "consistent";
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(
        &mut app,
        vec![
            input(
                INPUT,
                text,
                "",
                Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..padded(180.0, 34.0, 7.0, 2.0)?
                },
            ),
            view(OTHER, styled(rigid(10.0, 150.0)?)),
            view(
                SCROLLER,
                Props {
                    scroll: tansy_core::Scroll::Vertical,
                    style: (sized(240.0, 100.0)).into(),
                    ..Props::default()
                },
            ),
            view(65_539, styled(rigid(10.0, 200.0)?)),
            append(0, SCROLLER),
            append(SCROLLER, OTHER),
            append(SCROLLER, INPUT),
            append(SCROLLER, 65_539),
        ],
    )?;
    let cx = &mut cx;
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
        ..Default::default()
    });
    let bounds = painted(cx, &entity, id(INPUT)).ok_or("input painted")?;
    assert_eq!(bounds.origin.y, px(30.0));
    let painted = painted_input(cx, &entity, INPUT)?;
    // Content box: border 2 plus padding 7 on every side.
    let content = Bounds {
        origin: bounds.origin + point(px(9.0), px(9.0)),
        size: size(px(162.0), px(16.0)),
    };
    assert_eq!(painted.clip, content);
    assert_eq!(painted.origin.x, content.origin.x);
    // Scroll the input partly out of the top: the clip is cut by the container.
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
        ..Default::default()
    });
    let painted = painted_input(cx, &entity, INPUT)?;
    let bounds = painted_bounds(cx, &entity)?;
    assert_eq!(bounds.origin.y, px(-10.0));
    assert_eq!(painted.clip.top(), px(0.0));
    assert_eq!(painted.clip.bottom(), bounds.origin.y + px(25.0));
    let line = painted.line.clone();
    let y = (painted.clip.top() + painted.clip.bottom()) / 2.0;
    click(
        cx,
        painted.origin.x + line.x_for_index(3) + px(1.0),
        y,
        false,
    );
    assert_eq!(selection(cx, &entity, INPUT), (3, 3));
    let painted = painted_input(cx, &entity, INPUT)?;
    let caret = painted.caret.ok_or("caret")?;
    let reported = cx.update(|_, cx| {
        let surface = entity.read(cx);
        surface
            .renderer
            .input_caret_bounds(&surface.tree, id(INPUT))
    });
    assert_eq!(reported, Some(caret));
    // At scale 2 the caret snaps to a device pixel within half a point of the glyph edge.
    let scale = cx.update(|window, _| window.scale_factor());
    let edge = f32::from(painted.origin.x + line.x_for_index(3)) * scale;
    assert!((f32::from(caret.origin.x) * scale - edge).abs() <= 0.5);
    assert!(((f32::from(caret.origin.x) * scale).fract()).abs() < 1e-3);
    let quads = cx.update(|window, _| window.painted_quads());
    assert!(quads.iter().any(|quad| quad.bounds == caret.scale(scale)
        && quad.content_mask.bounds == painted.clip.scale(scale)));
    Ok(())
}

fn painted_bounds(
    cx: &mut VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> Result<Bounds<Pixels>, Box<dyn Error>> {
    painted(cx, entity, id(INPUT)).ok_or_else(|| "input painted".into())
}

#[::core::prelude::v1::test]
fn an_unchanged_frame_neither_reshapes_nor_rescrolls() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(
        &mut app,
        vec![
            input(INPUT, "steady text", "", sized(200.0, 30.0)),
            append(0, INPUT),
            input(OTHER, "", "hint", sized(200.0, 30.0)),
            append(0, OTHER),
        ],
    )?;
    let cx = &mut cx;
    let before = counters(cx, &entity);
    assert_eq!(before.shapes, 2);
    for _ in 0..3 {
        redraw(cx);
    }
    let after = counters(cx, &entity);
    assert!(after.painted > before.painted);
    assert_eq!(after.shapes, before.shapes);
    assert_eq!(after.input_reveals, before.input_reveals);
    // A selection-only change keeps the shaping and recomputes the scroll once.
    select(cx, &entity, INPUT, 0, 3)?;
    redraw(cx);
    let moved = counters(cx, &entity);
    assert_eq!(moved.shapes, after.shapes);
    assert_eq!(moved.input_reveals - after.input_reveals, 1);
    // A colour change reshapes that input only; a placeholder change reshapes its input.
    commit(
        cx,
        &entity,
        vec![
            Op::Patch {
                id: id(INPUT),
                props: PropsPatch {
                    style: Patch::Set(
                        (Style {
                            color: Some(Color::from([200, 0, 0, 255])),
                            ..sized(200.0, 30.0)
                        })
                        .into(),
                    ),
                    ..PropsPatch::default()
                },
            },
            Op::Patch {
                id: id(OTHER),
                props: PropsPatch {
                    input: Some(Box::new(TextInputPatch {
                        placeholder: Patch::Set("other hint".into()),
                        ..TextInputPatch::default()
                    })),
                    ..PropsPatch::default()
                },
            },
        ],
    )?;
    let restyled = counters(cx, &entity);
    assert_eq!(restyled.shapes - moved.shapes, 2);
    assert_eq!(
        painted_input(cx, &entity, OTHER)?.text.as_ref(),
        "other hint"
    );
    redraw(cx);
    assert_eq!(counters(cx, &entity).shapes, restyled.shapes);
    Ok(())
}

#[::core::prelude::v1::test]
fn inputs_outside_a_list_window_are_never_shaped() -> TestResult {
    const LIST: u64 = 65_536;
    let mut ops = vec![
        view(
            LIST,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    row_metadata: tansy_core::ListMetadata::default(),
                    reorder: false,
                    selection: None,
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: tansy_core::ListExtent::Fixed(ItemExtent::new(20.0)?),
                    overscan: Some(Overscan::new(0.0)?),
                })),
                style: (sized(200.0, 100.0)).into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
    ];
    let rows = 5_000;
    for index in 0..rows {
        let row = LIST + 1 + index;
        ops.push(input(row, &format!("row {index}"), "", Style::default()));
        ops.push(append(LIST, row));
    }
    let mut app = TestAppContext::single();
    let (entity, mut cx) = mounted(&mut app, ops)?;
    let cx = &mut cx;
    let visible = 5;
    assert_eq!(counters(cx, &entity).shapes, visible);
    // A realized row is a measured input: one line tall within its fixed row extent.
    assert_eq!(painted_input(cx, &entity, LIST + 1)?.text.as_ref(), "row 0");
    assert!(painted(cx, &entity, id(LIST + 1 + 1_000)).is_none());
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.0), px(50.0)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-2_000.0))),
        ..Default::default()
    });
    // Scrolling 100 rows realizes and shapes one window's worth, not the rows passed.
    let shaped = counters(cx, &entity).shapes;
    assert!(shaped <= 2 * visible + 1, "{shaped} shapings");
    assert_eq!(
        painted_input(cx, &entity, LIST + 1 + 100)?.text.as_ref(),
        "row 100"
    );
    Ok(())
}
