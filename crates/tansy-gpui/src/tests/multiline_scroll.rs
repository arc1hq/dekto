//! Scrolling inside a multiline input: wheel routing through the input and its scroll
//! ancestors, caret reveal inside and outside it, scrolled paint, hits and the
//! placeholder's retained wrap.
use super::*;
use crate::application::Surface;
use crate::tests::OpenActive;
use gpui::{
    Entity, EntityInputHandler, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
};
use tansy_core::{
    Batch, InputEnter, Kind, Length, Multiline, NonNegative, Op, Scroll, Style, TextInputProps,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const OUTER: u64 = 65_536;
const CONTENT: u64 = 65_537;
const INPUT: u64 = 65_538;
const BELOW: u64 = 65_539;

/// Line height every surface test sets, so rows are exactly 20 points.
const LINE: f32 = 20.0;

fn id(node: u64) -> NodeId {
    NodeId::new(node).unwrap_or_else(|error| unreachable!("test id: {error}"))
}

fn points(value: f64) -> Length {
    Length::Points(NonNegative::new(value).unwrap_or_else(|error| unreachable!("{error}")))
}

/// `l0` to `l{count - 1}`, one short paragraph each, none of which wraps at 200 points.
fn lines(count: usize) -> String {
    (0..count)
        .map(|line| format!("l{line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A 200-point-wide multiline input of 20-point rows holding `text`.
fn input(
    text: &str,
    min: u64,
    max: Option<u64>,
    height: Option<f64>,
) -> TestResult<TextInputProps> {
    let mut props = TextInputProps {
        multiline: Some(Multiline::new(InputEnter::Newline, min, max)?),
        default_value: text.into(),
        ..TextInputProps::default()
    };
    props.props.style.width = Some(points(200.0));
    props.props.style.height = height.map(points);
    props.props.style.line_height = Some(NonNegative::new(f64::from(LINE))?);
    props.props.style.shrink = Some(NonNegative::new(0.0)?);
    Ok(props)
}

struct Harness {
    entity: Entity<Surface>,
    cx: VisualTestContext,
}

/// `field` alone at the window's top-left, or inside a 300 × `outer` vertical
/// `ScrollView` with a `below`-point spacer after it.
fn harness(
    app: &mut TestAppContext,
    field: TextInputProps,
    outer: Option<f64>,
    below: f64,
) -> TestResult<Harness> {
    let root = NodeId::new(0)?;
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        let mut tree = Tree::new();
        tree.add_root(root)
            .unwrap_or_else(|error| unreachable!("test root: {error}"));
        Surface::new(
            tree,
            root,
            crate::Options::default().background,
            std::rc::Rc::new(|_| {}),
            window,
            cx,
        )
    });
    let mut cx = cx.clone();
    let field = Op::Create {
        id: id(INPUT),
        kind: Kind::TextInput(Box::new(field)),
    };
    let append = |parent: NodeId, child: u64| Op::Append {
        parent,
        child: id(child),
    };
    let view = |node: u64, props: Props| Op::Create {
        id: id(node),
        kind: Kind::View(props),
    };
    let ops = if let Some(height) = outer {
        let mut viewport = Props {
            scroll: Scroll::Vertical,
            ..Props::default()
        };
        *viewport.style = Style {
            width: Some(points(300.0)),
            height: Some(points(height)),
            ..Style::default()
        };
        let mut content = Props::default();
        content.style.shrink = Some(NonNegative::new(0.0)?);
        let mut spacer = Props::default();
        spacer.style.height = Some(points(below));
        spacer.style.shrink = Some(NonNegative::new(0.0)?);
        vec![
            view(OUTER, viewport),
            view(CONTENT, content),
            field,
            append(id(CONTENT), INPUT),
            view(BELOW, spacer),
            append(id(CONTENT), BELOW),
            append(id(OUTER), CONTENT),
            append(root, OUTER),
        ]
    } else {
        vec![field, append(root, INPUT)]
    };
    cx.update(|_, cx| {
        entity.update(cx, |surface, cx| {
            surface.apply(
                Batch {
                    version: tansy_core::PROTOCOL_VERSION,
                    ops,
                },
                cx,
            )
        })
    })?;
    let mut harness = Harness { entity, cx };
    harness.redraw();
    Ok(harness)
}

impl Harness {
    fn offset(&mut self, node: u64) -> Option<f32> {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity
                .read(cx)
                .renderer
                .scroll_offset(id(node))
                .map(|offset| f32::from(offset.y))
        })
    }

    fn bounds(&mut self, node: u64) -> TestResult<Bounds<Pixels>> {
        let entity = self.entity.clone();
        Ok(self
            .cx
            .update(|_, cx| entity.read(cx).renderer.painted_bounds(id(node)))
            .ok_or("painted")?)
    }

    /// One precise wheel event of `delta` points at window point `position`.
    fn wheel_at(&mut self, position: Point<Pixels>, delta: f32) {
        self.cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(gpui::point(px(0.0), px(delta))),
            ..Default::default()
        });
    }

    fn wheel(&mut self, node: u64, delta: f32) -> TestResult {
        let center = self.bounds(node)?.center();
        self.wheel_at(center, delta);
        Ok(())
    }

    fn redraw(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn head(&mut self) -> TestResult<usize> {
        let entity = self.entity.clone();
        Ok(self
            .cx
            .update(|_, cx| {
                entity
                    .read(cx)
                    .tree
                    .edit_state(id(INPUT))
                    .map(|edit| edit.selection().head.0)
            })
            .ok_or("edit state")?)
    }

    /// Runs `call` as the platform input handler would, outside any frame.
    fn handler<R>(
        &mut self,
        call: impl FnOnce(&mut Surface, &mut gpui::Window, &mut gpui::Context<Surface>) -> R,
    ) -> R {
        let entity = self.entity.clone();
        self.cx
            .update(|window, cx| entity.update(cx, |surface, cx| call(surface, window, cx)))
    }

    /// The platform's caret query (`firstRectForCharacterRange` with an empty range
    /// at the head), answered inside the caller's handler call.
    fn query_caret(
        surface: &mut Surface,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Surface>,
    ) -> Option<Bounds<Pixels>> {
        let head = surface.tree.edit_state(id(INPUT)).map(|edit| {
            edit.text()
                .get(..edit.selection().head.0)
                .map_or(0, |before| before.encode_utf16().count())
        })?;
        surface.bounds_for_range(head..head, Bounds::default(), window, cx)
    }

    /// The platform's caret query on its own.
    fn caret_query(&mut self) -> Option<Bounds<Pixels>> {
        self.handler(Self::query_caret)
    }

    /// Inserts `text` at the caret as the platform's `insertText` does, then queries
    /// the caret in the same handler call, so no frame runs in between (the test
    /// context draws a notified window once a call returns). Also returns the input's
    /// offset right after the query.
    fn insert_and_query(&mut self, text: &str) -> TestResult<(Bounds<Pixels>, Pixels)> {
        let (caret, offset) = self.handler(|surface, window, cx| {
            surface.replace_text_in_range(None, text, window, cx);
            let caret = Self::query_caret(surface, window, cx);
            let offset = surface.renderer.scroll_offset(id(INPUT));
            (caret, offset)
        });
        Ok((
            caret.ok_or("immediate caret query")?,
            offset.ok_or("input scroll")?.y,
        ))
    }

    fn input_reveals(&mut self) -> u64 {
        let entity = self.entity.clone();
        self.cx
            .update(|_, cx| entity.read(cx).renderer.counters().input_reveals)
    }

    /// Focuses the input by Tab and moves its caret to the start, then the end of the
    /// text: two native caret moves, whatever the initial caret was.
    fn focus_at_end(&mut self) {
        self.cx.simulate_keystrokes("tab");
        self.cx.simulate_keystrokes("cmd-up");
        self.redraw();
        self.cx.simulate_keystrokes("cmd-down");
        self.redraw();
    }

    /// Replaces the whole text through core's native edit path, as JS-independent
    /// native editing does, without focusing the input.
    fn replace_all(&mut self, text: &str) -> TestResult {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                let length = surface
                    .tree
                    .edit_state(id(INPUT))
                    .map_or(0, |edit| edit.text().encode_utf16().count());
                surface.tree.edit_input(
                    id(INPUT),
                    EditCommand::Replace {
                        range: Some(Utf16Offset(0)..Utf16Offset(length)),
                        text,
                    },
                )?;
                cx.notify();
                Ok::<_, tansy_core::editing::InputEditError>(())
            })
        })?;
        self.redraw();
        Ok(())
    }
}

#[test]
fn wheel_scrolls_a_capped_input_then_passes_the_remainder_outward() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(
        &mut app,
        input(&lines(10), 1, Some(4), None)?,
        Some(100.0),
        400.0,
    )?;
    assert_eq!(surface.bounds(INPUT)?.size.height, px(4.0 * LINE));
    assert_eq!(surface.offset(INPUT), Some(0.0));
    surface.wheel(INPUT, -30.0)?;
    assert_eq!(surface.offset(INPUT), Some(30.0));
    assert_eq!(surface.offset(OUTER), Some(0.0));
    // The input holds 10 rows in a 4-row viewport: 120 points, then the rest goes out.
    surface.wheel(INPUT, -100.0)?;
    assert_eq!(surface.offset(INPUT), Some(120.0));
    assert_eq!(surface.offset(OUTER), Some(10.0));
    // Back up: the innermost container under the pointer takes it first.
    surface.wheel(INPUT, 50.0)?;
    assert_eq!(surface.offset(INPUT), Some(70.0));
    assert_eq!(surface.offset(OUTER), Some(10.0));
    Ok(())
}

#[test]
fn an_auto_growing_input_below_its_cap_passes_the_whole_delta_outward() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(
        &mut app,
        input(&lines(3), 1, Some(10), None)?,
        Some(100.0),
        400.0,
    )?;
    assert_eq!(surface.bounds(INPUT)?.size.height, px(3.0 * LINE));
    surface.wheel(INPUT, -30.0)?;
    assert_eq!(surface.offset(INPUT), Some(0.0));
    assert_eq!(surface.offset(OUTER), Some(30.0));
    Ok(())
}

#[test]
fn the_user_offset_survives_idle_frames_and_is_clamped_when_text_shrinks() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(10), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    assert_eq!(
        surface.offset(INPUT),
        Some(120.0),
        "the caret row is revealed"
    );
    surface.wheel(INPUT, 50.0)?;
    assert_eq!(surface.offset(INPUT), Some(70.0));
    let reveals = surface.input_reveals();
    for _ in 0..3 {
        surface.redraw();
    }
    assert_eq!(
        surface.offset(INPUT),
        Some(70.0),
        "no snap back to the caret"
    );
    assert_eq!(
        surface.input_reveals(),
        reveals,
        "idle frames recompute nothing"
    );
    // Blur, so only the clamp (not a caret reveal) can move the offset.
    surface.cx.simulate_keystrokes("tab");
    surface.wheel(INPUT, -40.0)?;
    assert_eq!(surface.offset(INPUT), Some(110.0));
    surface.replace_all(&lines(5))?;
    assert_eq!(
        surface.offset(INPUT),
        Some(LINE),
        "5 rows in a 4-row viewport"
    );
    surface.replace_all("one")?;
    assert_eq!(surface.offset(INPUT), Some(0.0));
    Ok(())
}

#[test]
fn typing_at_the_bottom_of_a_capped_input_keeps_the_caret_visible() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(10), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    surface.wheel(INPUT, 500.0)?;
    assert_eq!(surface.offset(INPUT), Some(0.0));
    surface.cx.simulate_input("z");
    surface.redraw();
    assert_eq!(surface.offset(INPUT), Some(120.0));
    surface.cx.simulate_input("\nq");
    surface.redraw();
    assert_eq!(surface.head()?, lines(10).len() + 3);
    assert_eq!(
        surface.offset(INPUT),
        Some(140.0),
        "11 rows, caret on the last"
    );
    Ok(())
}

#[test]
fn typing_in_an_auto_grown_input_reveals_the_caret_not_its_top() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(
        &mut app,
        input(&lines(10), 1, None, None)?,
        Some(100.0),
        0.0,
    )?;
    assert_eq!(surface.bounds(INPUT)?.size.height, px(10.0 * LINE));
    surface.focus_at_end();
    // The caret's row, the last, ends at 200 points: the 100-point viewport ends there.
    assert_eq!(surface.offset(OUTER), Some(100.0));
    // The input does not scroll, so the wheel reaches the ScrollView.
    surface.wheel(INPUT, 100.0)?;
    assert_eq!(surface.offset(OUTER), Some(0.0));
    surface.cx.simulate_input("x");
    surface.redraw();
    assert_eq!(
        surface.offset(OUTER),
        Some(100.0),
        "the caret rect is revealed; the border box would align its top"
    );
    // A caret move up to the first row (Cmd+Up, the text start) reveals that row.
    surface.cx.simulate_keystrokes("cmd-up");
    surface.redraw();
    assert_eq!(surface.offset(OUTER), Some(0.0));
    Ok(())
}

#[test]
fn a_click_after_scrolling_lands_on_the_row_under_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(10), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    assert_eq!(surface.offset(INPUT), Some(120.0));
    let bounds = surface.bounds(INPUT)?;
    // The top visible row is `l6`; its first byte follows six three-byte paragraphs.
    surface.cx.simulate_click(
        bounds.origin + gpui::point(px(0.5), px(LINE / 2.0)),
        gpui::Modifiers::default(),
    );
    surface.redraw();
    assert_eq!(surface.head()?, 6 * 3);
    surface.cx.simulate_click(
        bounds.origin + gpui::point(px(0.5), px(LINE * 2.5)),
        gpui::Modifiers::default(),
    );
    surface.redraw();
    assert_eq!(surface.head()?, 8 * 3);
    Ok(())
}

#[test]
fn hostile_wheel_deltas_and_zero_height_inputs_stay_bounded() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(
        &mut app,
        input(&lines(10), 1, Some(4), None)?,
        Some(100.0),
        400.0,
    )?;
    let center = surface.bounds(INPUT)?.center();
    surface.wheel_at(center, -f32::MAX);
    assert_eq!(surface.offset(INPUT), Some(120.0));
    assert_eq!(surface.offset(OUTER), Some(380.0));
    surface.wheel_at(center, f32::MAX);
    assert_eq!(
        surface.offset(OUTER),
        Some(0.0),
        "the input was scrolled out of view"
    );
    for hostile in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        surface.wheel_at(center, hostile);
        assert_eq!(surface.offset(INPUT), Some(120.0), "{hostile}");
        assert_eq!(surface.offset(OUTER), Some(0.0), "{hostile}");
    }
    surface.wheel_at(center, f32::MAX);
    assert_eq!(surface.offset(INPUT), Some(0.0));
    assert_eq!(surface.offset(OUTER), Some(0.0));

    let mut app = TestAppContext::single();
    let mut empty = harness(
        &mut app,
        input(&lines(10), 1, None, Some(0.0))?,
        Some(100.0),
        0.0,
    )?;
    empty.focus_at_end();
    empty.cx.simulate_input("x\ny");
    empty.redraw();
    let inner = empty.offset(INPUT).ok_or("input scroll state")?;
    assert!(inner.is_finite() && inner <= 11.0 * LINE, "{inner}");
    assert_eq!(empty.offset(OUTER), Some(0.0), "nothing to reveal outside");
    Ok(())
}

#[test]
fn an_ime_query_after_a_wheel_and_an_edit_at_the_bottom_matches_the_next_paint() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(10), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    // The wheel takes the caret's row, the last, out of view.
    surface.wheel(INPUT, 500.0)?;
    assert_eq!(surface.offset(INPUT), Some(0.0));
    let content = surface.bounds(INPUT)?;
    let (before, offset) = surface.insert_and_query("z")?;
    assert_eq!(
        offset,
        px(120.0),
        "the query applied the reveal the next layout would"
    );
    surface.redraw();
    assert_eq!(surface.offset(INPUT), Some(120.0));
    assert_eq!(surface.caret_query(), Some(before), "the next paint agrees");
    // Row 9 of a 4-row viewport scrolled by 6 rows: the viewport's last row.
    assert_eq!(before.origin.y, content.origin.y + px(3.0 * LINE));
    assert_eq!(before.size.height, px(LINE));
    // A new paragraph at the bottom: 11 rows, the caret on the last.
    let (before, offset) = surface.insert_and_query("\nq")?;
    assert_eq!(offset, px(140.0));
    surface.redraw();
    assert_eq!(surface.caret_query(), Some(before));
    assert_eq!(surface.offset(INPUT), Some(140.0));
    Ok(())
}

#[test]
fn an_ime_query_keeps_the_wheel_offset_while_the_caret_is_visible() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(10), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    assert_eq!(surface.offset(INPUT), Some(120.0));
    // The caret goes to the end of `l6` (row 6, 120..140), which the viewport shows.
    surface.handler(|surface, window, cx| surface.set_selected_text_range(20..20, window, cx));
    surface.redraw();
    assert_eq!(surface.offset(INPUT), Some(120.0));
    // The wheel moves the viewport to 90..170: row 6 stays inside it.
    surface.wheel(INPUT, 30.0)?;
    assert_eq!(surface.offset(INPUT), Some(90.0));
    let reveals = surface.input_reveals();
    let idle = surface.caret_query().ok_or("query")?;
    assert_eq!(
        surface.offset(INPUT),
        Some(90.0),
        "a bare query moves nothing"
    );
    assert_eq!(surface.input_reveals(), reveals, "and recomputes nothing");
    let (before, offset) = surface.insert_and_query("x")?;
    assert_eq!(offset, px(90.0), "the edited row is already visible");
    assert_eq!(surface.input_reveals(), reveals + 1);
    assert_eq!(
        before.origin.y, idle.origin.y,
        "same row, one glyph further"
    );
    assert!(before.origin.x > idle.origin.x);
    surface.redraw();
    assert_eq!(surface.offset(INPUT), Some(90.0));
    assert_eq!(surface.caret_query(), Some(before));
    assert_eq!(
        surface.input_reveals(),
        reveals + 1,
        "layout found the reveal done"
    );
    Ok(())
}

#[test]
fn an_ime_query_in_a_growing_field_predicts_its_next_height() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(2), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    assert_eq!(surface.bounds(INPUT)?.size.height, px(2.0 * LINE));
    // Below the cap the field grows, so a new last row needs no scroll; at the cap
    // the field stops growing and scrolls.
    for (rows, offset) in [(3.0, 0.0), (4.0, 0.0), (5.0, LINE), (6.0, 2.0 * LINE)] {
        let (before, queried) = surface.insert_and_query("\nx")?;
        assert_eq!(queried, px(offset), "{rows} rows");
        surface.redraw();
        assert_eq!(
            surface.bounds(INPUT)?.size.height,
            px(f32::min(rows, 4.0) * LINE)
        );
        assert_eq!(surface.offset(INPUT), Some(offset), "{rows} rows");
        assert_eq!(surface.caret_query(), Some(before), "{rows} rows");
    }
    Ok(())
}

#[test]
fn layout_corrects_a_query_reveal_made_for_a_height_it_did_not_lay_out() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = input(&lines(2), 1, Some(10), None)?;
    field.props.style.max_height = Some(points(50.0));
    let mut surface = harness(&mut app, field, None, 0.0)?;
    surface.focus_at_end();
    assert_eq!(surface.bounds(INPUT)?.size.height, px(2.0 * LINE));
    let invalidations = |surface: &mut Harness| {
        surface.handler(|surface, _, _| surface.renderer.input_coordinate_invalidations(id(INPUT)))
    };
    let refreshed = invalidations(&mut surface).ok_or("input")?;
    // The query expects the content-sized field to grow to three rows, which needs no
    // scroll, but `max_height` stops it at 50 points.
    let (before, offset) = surface.insert_and_query("\nx")?;
    assert_eq!(offset, Pixels::ZERO);
    surface.redraw();
    assert_eq!(surface.bounds(INPUT)?.size.height, px(50.0));
    assert_eq!(
        surface.offset(INPUT),
        Some(10.0),
        "layout revealed the caret row in the height it laid out"
    );
    let after = surface.caret_query().ok_or("query")?;
    assert_eq!(after.origin.y, before.origin.y - px(10.0));
    assert_eq!(
        invalidations(&mut surface),
        Some(refreshed + 1),
        "the platform queries the moved caret again"
    );
    Ok(())
}

#[test]
fn an_ancestor_reveal_after_an_edit_refreshes_platform_coordinates() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(
        &mut app,
        input(&lines(10), 1, None, None)?,
        Some(100.0),
        0.0,
    )?;
    surface.focus_at_end();
    surface.wheel(INPUT, 100.0)?;
    assert_eq!(surface.offset(OUTER), Some(0.0));
    let invalidations = |surface: &mut Harness| {
        surface.handler(|surface, _, _| surface.renderer.input_coordinate_invalidations(id(INPUT)))
    };
    let refreshed = invalidations(&mut surface).ok_or("input")?;
    // The input itself never scrolls; the outer reveal runs only in layout, so the
    // query answers for the ScrollView's old offset.
    let (before, offset) = surface.insert_and_query("x")?;
    assert_eq!(offset, Pixels::ZERO);
    surface.redraw();
    assert_eq!(surface.offset(OUTER), Some(100.0));
    let after = surface.caret_query().ok_or("query")?;
    assert_eq!(after.origin.y, before.origin.y - px(100.0));
    // The key holds the revision and the content box, so this paint invalidates once.
    assert_eq!(
        invalidations(&mut surface),
        Some(refreshed + 1),
        "the platform queries the moved caret again"
    );
    Ok(())
}

#[test]
fn a_wheel_with_the_caret_scrolled_away_still_refreshes_platform_coordinates() -> TestResult {
    let mut app = TestAppContext::single();
    let mut surface = harness(&mut app, input(&lines(10), 1, Some(4), None)?, None, 0.0)?;
    surface.focus_at_end();
    let invalidations = |surface: &mut Harness| {
        surface.handler(|surface, _, _| surface.renderer.input_coordinate_invalidations(id(INPUT)))
    };
    // Rows 9 then 8 are the caret's and the one above it: the first wheel hides the
    // caret, the second moves only rows the composition may be on.
    surface.wheel(INPUT, 30.0)?;
    surface.redraw();
    let hidden = invalidations(&mut surface).ok_or("input")?;
    surface.wheel(INPUT, 20.0)?;
    surface.redraw();
    assert_eq!(invalidations(&mut surface), Some(hidden + 1));
    surface.redraw();
    assert_eq!(
        invalidations(&mut surface),
        Some(hidden + 1),
        "an idle frame refreshes nothing"
    );
    Ok(())
}

fn unit_frame(rows: f32, line: Pixels, scroll: Pixels) -> Frame {
    let content = Bounds {
        origin: gpui::point(px(10.), px(20.)),
        size: gpui::size(px(100.), line * rows),
    };
    Frame {
        number: 1,
        content,
        clip: content,
        opacity: 1.,
        focused: true,
        focus_target: true,
        selection: crate::selection_colors::SelectionColors::FALLBACK.active,
        scale: 2.,
        scroll,
    }
}

#[test]
fn a_scrolled_paint_shapes_only_the_rows_in_its_window() -> TestResult {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "",
        crate::selection_colors::TextInks::LIGHT.text,
    );
    let mut edit = EditState::new_with_multiline(&"row\n".repeat(10_000), None, true)?;
    edit.home(false)?;
    let mut state = MultilineState::new(tansy_core::Multiline::new(
        InputEnter::Newline,
        1,
        Some(40),
    )?);
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text);
    let line = look.metrics.snapped_line_height(2.);
    let mut counters = Counters::default();
    state.record(
        &edit,
        &unit_frame(40., line, Pixels::ZERO),
        &look,
        &text,
        &mut counters,
    );
    assert_eq!(state.rows.len(), 40);
    assert!(state.caret.is_some(), "the caret's row is painted");
    let before = counters.shapes;
    let scrolled = unit_frame(40., line, line * 5_000.);
    state.record(&edit, &scrolled, &look, &text, &mut counters);
    assert_eq!(counters.shapes - before, 40, "only the 40 rows now in view");
    assert_eq!(state.rows.len(), 40);
    let first = state.rows.first().ok_or("first row")?;
    assert_eq!(first.range.start, 5_000 * 4);
    assert_eq!(first.origin.y, scrolled.content.origin.y);
    assert!(state.caret.is_none(), "the caret's row is scrolled away");
    let before = counters.shapes;
    state.record(&edit, &scrolled, &look, &text, &mut counters);
    assert_eq!(
        counters.shapes, before,
        "an unchanged window reuses its shapes"
    );
    Ok(())
}

#[test]
fn an_idle_empty_field_wraps_and_shapes_its_placeholder_once() -> TestResult {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "p0\np1\np2\np3\np4\np5",
        crate::selection_colors::TextInks::LIGHT.text,
    );
    let edit = EditState::new_with_multiline("", None, true)?;
    let mut state = MultilineState::new(tansy_core::Multiline::new(InputEnter::Newline, 1, None)?);
    let line = look.metrics.snapped_line_height(2.);
    let mut counters = Counters::default();
    state.record(
        &edit,
        &unit_frame(6., line, Pixels::ZERO),
        &look,
        &text,
        &mut counters,
    );
    assert_eq!(state.placeholder_rows.len(), 6);
    assert_eq!(state.placeholder_builds, 1);
    let shapes = counters.shapes;
    for _ in 0..3 {
        state.record(
            &edit,
            &unit_frame(6., line, Pixels::ZERO),
            &look,
            &text,
            &mut counters,
        );
    }
    assert_eq!(state.placeholder_builds, 1, "no wrap per idle frame");
    assert_eq!(counters.shapes, shapes, "no shaping per idle frame");
    // The placeholder obeys the scroll window like the text rows.
    let window = unit_frame(2., line, line * 2.);
    state.record(&edit, &window, &look, &text, &mut counters);
    assert_eq!(state.placeholder_rows.len(), 2);
    let first = state.placeholder_rows.first().ok_or("placeholder row")?;
    assert_eq!(first.range, 6..8, "`p2` is the top visible row");
    assert_eq!(first.origin.y, window.content.origin.y);
    assert_eq!(counters.shapes, shapes, "rows 2 and 3 kept their shapes");
    assert_eq!(state.placeholder_builds, 1);
    Ok(())
}
