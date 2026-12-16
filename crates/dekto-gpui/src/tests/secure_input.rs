//! A `secure` `TextInput` (PWD-1) through the production surface: it draws one bullet per
//! grapheme cluster and measures as a plain input holding those bullets, keeps no shaped
//! text, and neither the clipboard nor the platform's text reads get its text.
use super::{
    declared_fonts::{FIRA_FACE, GARAMOND_FACE, INTER_FACE, app_with_fonts, declared, give},
    fixtures::*,
    input::boundaries,
    random::Random,
    support::faces,
    typing::{Field, INPUT, field},
    *,
};
use crate::app_menu::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use dekto_core::editing::Utf16Offset;
use dekto_core::{
    FontFamily, FontStyle, FontWeight, GenericFontFamily, MAX_TEXT_BYTES, Patch, PropsPatch,
    TextInputPatch, TextInputProps,
};
use gpui::{EntityInputHandler, GlyphId, Pixels, PlatformInput, UTF16Selection};
use std::{ops::Range, sync::Arc};

/// The system font's password bullet, which both fake text systems have a glyph for.
pub(super) const BULLET: &str = if cfg!(target_os = "macos") {
    "\u{f79a}"
} else {
    "\u{2022}"
};

/// Seven clusters of one to eighteen bytes: `Z`, `q`, a space, a combining cluster, a
/// family, a Hebrew letter with its point, `x`.
const SECRET: &str = "Zq e\u{301}👨‍👩‍👧ש\u{5c1}x";
const SECRET_CLUSTERS: usize = 7;

/// Pieces that join their neighbours in every way UAX #29 knows: emoji sequences, flags
/// and half flags, combining marks and joiners alone, Hangul jamo, an Indic conjunct,
/// right-to-left letters with and without marks, and the bullet itself.
const PIECES: [&str; 22] = [
    "a",
    "W",
    " ",
    ".",
    "é",
    "e\u{301}\u{323}",
    "\u{301}",
    "\u{200d}",
    "\u{fe0f}",
    "😀",
    "👍🏽",
    "👨‍👩‍👧",
    "🏳️‍🌈",
    "🇯🇵",
    "🇯",
    "\u{1112}\u{1161}\u{11ab}",
    "한",
    "क\u{94d}ष\u{93f}",
    "ש\u{5c1}",
    "م",
    "ر\u{64e}",
    "•",
];

fn bullets(count: usize) -> String {
    BULLET.repeat(count)
}

fn secure_patch(secure: Patch<bool>) -> Op {
    Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                secure,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }
}

/// Every place `text` may hold a caret, in UTF-16.
fn utf16_boundaries(text: &str) -> Vec<usize> {
    boundaries(text)
        .into_iter()
        .map(|byte| text[..byte].encode_utf16().count())
        .collect()
}

/// What the input's latest paint drew, apart from its colours. Two frames that compare
/// equal here put every glyph, quad and clip in the same place.
#[derive(Debug, PartialEq)]
struct Geometry {
    line: String,
    width: Pixels,
    placeholder: bool,
    origin: gpui::Point<Pixels>,
    clip: Bounds<Pixels>,
    scroll: Pixels,
    caret: Option<Bounds<Pixels>>,
    selection: Option<Bounds<Pixels>>,
    underline: Option<Bounds<Pixels>>,
}

impl Field {
    /// Draws a frame and reads what it painted.
    fn geometry(&mut self) -> Geometry {
        self.redraw();
        let painted = self.painted().unwrap();
        Geometry {
            line: painted.text.to_string(),
            width: painted.line.width,
            placeholder: painted.placeholder,
            origin: painted.origin,
            clip: painted.clip,
            scroll: painted.scroll,
            caret: painted.caret,
            selection: painted.selection,
            underline: painted.underline,
        }
    }

    fn set_secure(&mut self, secure: bool) -> TestResult {
        let entity = self.entity.clone();
        commit(
            &mut self.cx,
            &entity,
            vec![secure_patch(Patch::Set(secure))],
        )?;
        Ok(())
    }

    /// Replaces the whole text as the platform would, leaving the caret at its end.
    fn fill(&mut self, text: &str) {
        self.handler(|surface, window, cx| {
            let length = surface.text_length_utf16(window, cx);
            surface.replace_text_in_range(length.map(|length| 0..length), text, window, cx);
        });
    }

    fn select(&mut self, range: Range<usize>) {
        self.handler(|surface, window, cx| surface.set_selected_text_range(range, window, cx));
    }

    fn range_bounds(&mut self, range: Range<usize>) -> RangeBounds {
        self.handler(|surface, window, cx| range_bounds(surface, range, window, cx))
    }

    /// The UTF-16 offset the painted line answers for window x `x`.
    fn hit(&mut self, x: Pixels) -> usize {
        let entity = self.entity.clone();
        self.cx
            .update(|_, cx| {
                let surface = entity.read(cx);
                surface
                    .renderer
                    .input_utf16_for_x(surface.tree(cx), id(INPUT), x)
            })
            .expect("the latest frame painted the input")
    }

    /// What the platform's point query answers at window x `x`, on the line's row.
    fn index(&mut self, x: Pixels) -> Option<usize> {
        self.handler(|surface, window, cx| {
            surface.character_index_for_point(point(x, px(15.0)), window, cx)
        })
    }

    fn counters(&mut self) -> crate::retained::Counters {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| entity.read(cx).renderer.counters())
    }
}

/// Both rectangles the platform may ask for a range.
type RangeBounds = (Option<Bounds<Pixels>>, Vec<Bounds<Pixels>>);

fn range_bounds(
    surface: &mut Surface,
    range: Range<usize>,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<Surface>,
) -> RangeBounds {
    (
        surface.bounds_for_range(range.clone(), Bounds::default(), window, cx),
        surface.selection_bounds_for_range(range, Bounds::default(), window, cx),
    )
}

/// A 60-point field, seven bullets wide, so most texts scroll.
fn narrow(secure: bool) -> impl FnOnce(&mut TextInputProps) {
    move |props| {
        *props.props.style = sized(60.0, 30.0);
        props.placeholder = "hint".into();
        props.secure = secure;
    }
}

/// The cluster of `text` a byte offset lies in or before, and the first edge at or after
/// it, as indices into `edges`.
fn around(edges: &[usize], range: &Range<usize>) -> Range<usize> {
    let start = edges.iter().rposition(|edge| *edge <= range.start);
    let end = edges.iter().position(|edge| *edge >= range.end);
    start.expect("the first edge is zero")..end.expect("the last edge is the text's end")
}

#[test]
fn a_secure_input_measures_as_a_plain_input_holding_its_bullets() -> TestResult {
    let mut random = Random(0x5ec);
    let mut secure_app = TestAppContext::single();
    let mut plain_app = TestAppContext::single();
    let mut secure = field(&mut secure_app, "", narrow(true))?;
    let mut plain = field(&mut plain_app, "", narrow(false))?;
    let mut scrolled = 0;
    for case in 0..250 {
        let pieces = random.below(22);
        let text: String = (0..pieces)
            .map(|_| PIECES[random.below(22) as usize])
            .collect();
        let edges = boundaries(&text);
        let units = utf16_boundaries(&text);
        let count = edges.len() - 1;
        let mut pick = || random.below(u32::try_from(edges.len()).unwrap()) as usize;
        let context = format!("case {case}: {text:?}");

        secure.fill(&text);
        plain.fill(&bullets(count));
        let filled = secure.geometry();
        assert_eq!(filled, plain.geometry(), "{context}");
        if count > 0 {
            assert_eq!(filled.line, bullets(count), "{context}");
        }
        scrolled += u32::from(filled.scroll > px(0.0));

        // A selection in either direction, then the rectangles of any range.
        let (anchor, head) = (pick(), pick());
        secure.select(Range {
            start: units[anchor],
            end: units[head],
        });
        plain.select(Range {
            start: anchor,
            end: head,
        });
        let selected = secure.geometry();
        assert_eq!(selected, plain.geometry(), "{context} {anchor}..{head}");
        assert_eq!(selected.selection.is_some(), anchor != head, "{context}");
        let (first, second) = (pick(), pick());
        let (start, end) = (first.min(second), first.max(second));
        assert_eq!(
            secure.range_bounds(units[start]..units[end]),
            plain.range_bounds(start..end),
            "{context} bounds of {start}..{end}"
        );

        // Every point hits the cluster whose bullet it hits.
        for step in -3_i16..32 {
            let x = px(f32::from(step) * 2.3);
            assert_eq!(secure.hit(x), units[plain.hit(x)], "{context} at {x:?}");
            assert_eq!(
                secure.index(x),
                plain.index(x).map(|index| units[index]),
                "{context} at {x:?}"
            );
        }
        let press = point(px(f32::from(u16::try_from(random.below(60))?)), px(15.0));
        secure.cx.simulate_click(press, Modifiers::default());
        plain.cx.simulate_click(press, Modifiers::default());
        let caret = plain.state().1.1 / BULLET.len();
        assert_eq!(
            secure.state().1,
            (edges[caret], edges[caret]),
            "{context} pressed at {press:?}"
        );
        assert_eq!(secure.geometry(), plain.geometry(), "{context}");

        // Until the next frame, ranges are answered from the last line drawn.
        let stale = secure.handler(|surface, window, cx| {
            surface.replace_text_in_range(None, "x", window, cx);
            range_bounds(surface, units[start]..units[end], window, cx)
        });
        let expected = plain.handler(|surface, window, cx| {
            surface.replace_text_in_range(None, BULLET, window, cx);
            range_bounds(surface, start..end, window, cx)
        });
        assert_eq!(stale, expected, "{context} stale {start}..{end}");
    }
    assert!(
        scrolled > 50,
        "only {scrolled} texts were wider than the field"
    );
    Ok(())
}

#[test]
fn marked_text_is_underlined_under_the_bullets_it_touches() -> TestResult {
    let mut random = Random(0x3a7c);
    let mut secure_app = TestAppContext::single();
    let mut plain_app = TestAppContext::single();
    let mut secure = field(&mut secure_app, "", narrow(true))?;
    let mut plain = field(&mut plain_app, "", narrow(false))?;
    for case in 0..150 {
        let mut pieces = |bound: u32| -> String {
            (0..bound)
                .map(|_| PIECES[random.below(22) as usize])
                .collect()
        };
        let (before, mark, after) = (pieces(4), pieces(1 + case % 3), pieces(3));
        let text = format!("{before}{mark}{after}");
        let edges = boundaries(&text);
        let marked = around(&edges, &(before.len()..before.len() + mark.len()));
        let after_mark = edges.len() - 1 - marked.end;
        let context = format!("case {case}: {before:?} + {mark:?} + {after:?}");
        for (field, before, mark, after) in [
            (&mut secure, before.clone(), mark, after),
            (
                &mut plain,
                bullets(marked.start),
                bullets(marked.len()),
                bullets(after_mark),
            ),
        ] {
            // Both start this frame unscrolled, with nothing marked.
            field.fill("");
            field.redraw();
            field.handler(|surface, window, cx| {
                surface.replace_text_in_range(None, &before, window, cx);
                surface.replace_text_in_range(None, &after, window, cx);
                let caret = before.encode_utf16().count();
                surface.set_selected_text_range(caret..caret, window, cx);
                surface.replace_and_mark_text_in_range(None, &mark, None, window, cx);
            });
        }
        assert_eq!(secure.text(), text, "{context}");
        let composed = secure.geometry();
        assert_eq!(composed, plain.geometry(), "{context}");
        assert!(composed.underline.is_some(), "{context}");
    }
    Ok(())
}

/// Pins the numbers the twins above agree on: 14-point test glyphs are 8.4 points wide,
/// and 16.8 outside the BMP, so clear text would be wider than its bullets.
#[test]
fn bullets_place_the_caret_and_selection_and_clicks_land_between_clusters() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, SECRET, |props| props.secure = true)?;
    let painted = field.painted()?;
    assert_eq!(painted.text.as_ref(), bullets(SECRET_CLUSTERS));
    assert!(!painted.placeholder);
    assert_eq!(
        painted.color,
        crate::selection_colors::TextInks::LIGHT.label
    );
    let caret = painted.caret.ok_or("caret")?;
    // Seven bullets are 58.8 points, 59 device-snapped at scale 2.
    assert_eq!(caret.origin.x, px(59.0));
    let edges = boundaries(SECRET);
    for (bullet, edge) in edges.iter().enumerate() {
        let x = px(f32::from(u8::try_from(bullet)?) * 8.4 + 1.0);
        field
            .cx
            .simulate_click(point(x, px(15.0)), Modifiers::default());
        assert_eq!(field.state().1, (*edge, *edge), "bullet {bullet}");
    }
    // One arrow is one bullet, and the family between them one step.
    field.keys("cmd-left right right right right right");
    assert_eq!(field.state().1.1, edges[5]);
    field.keys("shift-left");
    let selection = field.painted()?.selection.ok_or("selection")?;
    assert_eq!(selection.left(), px(33.5));
    assert_eq!(selection.right(), px(42.0));
    Ok(())
}

#[test]
fn an_offset_inside_a_cluster_shows_at_a_bullet_edge() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "e\u{301}x", |props| props.secure = true)?;
    // The platform may put the caret between a letter and its mark; it rounds forward, as
    // an offset inside a surrogate pair does. A range widens to the whole bullet.
    field.select(1..1);
    let caret = field.geometry().caret.ok_or("caret")?;
    assert_eq!(caret.origin.x, px(8.5));
    assert_eq!(field.range_bounds(1..1).0, Some(caret));
    let bullet = field.range_bounds(0..2).0.ok_or("first bullet")?;
    assert_eq!(bullet.size.width, px(8.4));
    assert_eq!(field.range_bounds(1..2).0, Some(bullet));
    assert_eq!(field.range_bounds(0..1).0, Some(bullet));
    // Past the end, every query clamps to the last edge.
    let end = field.range_bounds(3..3).0;
    assert_eq!(field.range_bounds(40..90).0, end);
    Ok(())
}

#[test]
fn drag_moves_between_two_frames_each_extend_the_selection() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, SECRET, |props| props.secure = true)?;
    let edges = boundaries(SECRET);
    let at = |bullet: f32| point(px(bullet * 8.4), px(15.0));
    field.cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(gpui::MouseDownEvent {
                position: at(1.0),
                modifiers: Modifiers::default(),
                button: MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        for bullet in [3.0, 5.0] {
            window.dispatch_event(
                PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: at(bullet),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
        }
    });
    assert_eq!(field.state().1, (edges[1], edges[5]));
    Ok(())
}

#[test]
fn an_unchanged_frame_and_a_caret_move_shape_no_bullets_again() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, SECRET, narrow(true))?;
    let before = field.counters();
    for _ in 0..3 {
        field.redraw();
    }
    let idle = field.counters();
    assert!(idle.painted > before.painted);
    assert_eq!(idle.shapes, before.shapes);
    assert_eq!(idle.input_reveals, before.input_reveals);
    field.keys("left");
    field.redraw();
    let moved = field.counters();
    assert_eq!(moved.shapes, idle.shapes);
    assert_eq!(moved.input_reveals, idle.input_reveals + 1);
    field.type_text("y");
    field.redraw();
    assert_eq!(field.counters().shapes, moved.shapes + 1);
    assert_eq!(field.painted()?.text.as_ref(), bullets(SECRET_CLUSTERS + 1));
    Ok(())
}

#[test]
fn the_placeholder_is_shown_as_written() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", narrow(true))?;
    let painted = field.painted()?;
    assert!(painted.placeholder);
    assert_eq!(painted.text.as_ref(), "hint");
    field.type_text("a");
    assert_eq!(field.painted()?.text.as_ref(), BULLET);
    field.keys("backspace");
    assert_eq!(field.painted()?.text.as_ref(), "hint");
    Ok(())
}

#[test]
fn a_toggle_keeps_text_selection_and_history_and_reveals_the_caret() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, "", narrow(false))?;
    let text = format!("{SECRET}{SECRET}");
    field.type_text(&text);
    field.keys("shift-left");
    let state = field.state();
    let plain = field.geometry();
    assert_eq!(plain.line, text);
    field.set_secure(true)?;
    let hidden = field.geometry();
    assert_eq!(field.state(), state);
    assert_eq!(hidden.line, bullets(2 * SECRET_CLUSTERS));
    assert!(hidden.selection.is_some());
    // The clear text was scrolled further than fourteen bullets and a caret reach, so the
    // offset clamps to the bullets' own end, where the caret before the last one shows.
    let end = 14.0 * 8.4 + 1.0 - 60.0;
    assert!(f32::from(plain.scroll) > end, "{plain:?}");
    assert!((f32::from(hidden.scroll) - end).abs() < 0.01, "{hidden:?}");
    field.set_secure(false)?;
    assert_eq!(field.state(), state);
    let shown = field.geometry();
    assert_eq!((shown.line, shown.width), (plain.line, plain.width));
    field.set_secure(true)?;
    field.keys("cmd-z");
    assert_eq!(field.text(), "");
    field.keys("cmd-shift-z");
    assert_eq!(field.text(), text);
    assert_eq!(field.geometry().line, bullets(2 * SECRET_CLUSTERS));
    Ok(())
}

/// Each string laid out holds bullets only.
#[track_caller]
fn assert_only_bullets(laid_out: &[String]) {
    assert!(
        laid_out
            .iter()
            .all(|text| text.chars().all(|glyph| BULLET.contains(glyph))),
        "{laid_out:?}"
    );
}

/// The painted line is `count` bullet glyphs; this text system numbers a glyph by its
/// character.
#[track_caller]
fn assert_bullet_glyphs(line: &gpui::LineLayout, count: usize) {
    let glyphs: Vec<_> = line
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.id))
        .collect();
    let bullet = BULLET.chars().map(|bullet| GlyphId(u32::from(bullet)));
    assert_eq!(glyphs, bullet.cycle().take(count).collect::<Vec<_>>());
}

#[test]
fn a_secure_input_never_has_its_text_laid_out() -> TestResult {
    let (mut app, laid_out) = faces::recording_app();
    let mut field = field(&mut app, SECRET, |props| props.secure = true)?;
    field.type_text("pass");
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "´", None, window, cx);
    });
    field.redraw();
    field.keys("shift-left cmd-a right");
    // A pointer resting on a line wider than its field shows no tooltip of it.
    field
        .cx
        .simulate_mouse_move(point(px(20.0), px(15.0)), None, Modifiers::default());
    advance(&mut field.cx, 2_000);
    let entity = field.entity.clone();
    assert_eq!(
        field.cx.update(|_, cx| entity
            .read(cx)
            .renderer
            .shown_tooltip()
            .map(|shown| shown.0)),
        None
    );
    let painted = field.painted()?;
    assert_eq!(painted.text.as_ref(), bullets(SECRET_CLUSTERS + 5));
    assert_bullet_glyphs(&painted.line, SECRET_CLUSTERS + 5);
    let laid_out = laid_out.take();
    assert!(!laid_out.is_empty());
    assert_only_bullets(&laid_out);
    Ok(())
}

#[test]
fn a_toggle_to_secure_leaves_no_line_layout_of_the_text() -> TestResult {
    let (mut app, laid_out) = faces::recording_app();
    let mut field = field(&mut app, SECRET, |_| {})?;
    assert_eq!(laid_out.take(), [SECRET]);
    let shown = Arc::downgrade(&field.painted()?.line);
    assert!(shown.upgrade().is_some());
    // Before any frame follows the commit, the input has already dropped the line.
    let kept = field.handler(|surface, _, cx| {
        surface.apply(batch(vec![secure_patch(Patch::Set(true))]), cx)?;
        Ok::<_, dekto_core::ApplyError>(surface.renderer.kept_line(id(INPUT)))
    })?;
    assert_eq!(kept, None);
    // The next frame ends the layout's last use in GPUI's own line cache, so nothing
    // anywhere holds it.
    field.redraw();
    assert!(shown.upgrade().is_none(), "a layout of the text is alive");
    let painted = field.painted()?;
    assert_eq!(painted.text.as_ref(), bullets(SECRET_CLUSTERS));
    assert_bullet_glyphs(&painted.line, SECRET_CLUSTERS);
    let entity = field.entity.clone();
    assert_eq!(
        field
            .cx
            .update(|_, cx| entity.read(cx).renderer.kept_line(id(INPUT))),
        Some(bullets(SECRET_CLUSTERS).into())
    );
    assert_only_bullets(&laid_out.take());
    Ok(())
}

#[test]
fn an_input_no_frame_reaches_drops_its_line_when_it_turns_secure() -> TestResult {
    let (mut app, laid_out) = faces::recording_app();
    let mut field = field(&mut app, SECRET, |_| {})?;
    laid_out.take();
    let entity = field.entity.clone();
    let hide = |hidden| Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    };
    for ops in [vec![hide(true)], vec![secure_patch(Patch::Set(true))]] {
        commit(&mut field.cx, &entity, ops)?;
        field.redraw();
    }
    assert_eq!(
        field
            .cx
            .update(|_, cx| entity.read(cx).renderer.kept_line(id(INPUT))),
        None
    );
    commit(&mut field.cx, &entity, vec![hide(false)])?;
    field.redraw();
    assert_eq!(field.painted()?.text.as_ref(), bullets(SECRET_CLUSTERS));
    assert_only_bullets(&laid_out.take());
    Ok(())
}

#[test]
fn copy_and_cut_do_nothing_and_their_menu_items_are_off() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, SECRET, |props| props.secure = true)?;
    field.clipboard("sentinel");
    field.keys("cmd-a");
    field.redraw();
    let state = field.state();
    field.take_events();
    field.keys("cmd-c cmd-x");
    field.cx.dispatch_action(Copy);
    field.cx.dispatch_action(Cut);
    assert_eq!(field.copied().as_deref(), Some("sentinel"));
    assert_eq!(field.state(), state);
    assert!(
        !field
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::ChangeText(_)))
    );
    // Cut, Copy, then the items that still apply.
    let available = |field: &mut Field| {
        field.cx.cx.update(|cx| {
            let items: [&dyn gpui::Action; 6] = [&Cut, &Copy, &Undo, &Redo, &Paste, &SelectAll];
            items.map(|action| cx.is_action_available(action))
        })
    };
    assert_eq!(
        available(&mut field),
        [false, false, true, true, true, true]
    );
    // Paste works, and the app receives the real text.
    field.clipboard("new");
    field.keys("cmd-v");
    assert_eq!(field.text(), "new");
    assert_eq!(field.painted()?.text.as_ref(), bullets(3));
    let events = field.take_events();
    assert!(events.iter().any(|event| matches!(
        &event.kind,
        EventKind::ChangeText(change) if change.text() == "new"
    )));
    // Shown again, the same selection copies.
    field.set_secure(false)?;
    field.keys("cmd-a");
    field.redraw();
    assert_eq!(available(&mut field), [true; 6]);
    field.keys("cmd-c");
    assert_eq!(field.copied().as_deref(), Some("new"));
    Ok(())
}

#[test]
fn the_platform_reads_ranges_and_bounds_but_no_text() -> TestResult {
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, SECRET, |props| props.secure = true)?;
    let length = SECRET.encode_utf16().count();
    let read = |field: &mut Field| {
        field.handler(|surface, window, cx| {
            let mut adjusted = None;
            let text = surface.text_for_range(0..length, &mut adjusted, window, cx);
            (text, adjusted)
        })
    };
    assert_eq!(read(&mut field), (None, None));
    field.handler(|surface, window, cx| {
        surface.replace_and_mark_text_in_range(None, "´", None, window, cx);
    });
    field.redraw();
    assert_eq!(read(&mut field), (None, None));
    field.handler(|surface, window, cx| {
        assert_eq!(surface.text_length_utf16(window, cx), Some(length + 1));
        assert_eq!(
            surface.marked_text_range(window, cx),
            Some(length..length + 1)
        );
        let Some(UTF16Selection { range, reversed }) =
            surface.selected_text_range(false, window, cx)
        else {
            panic!("a focused input has a selection");
        };
        assert_eq!((range, reversed), (length + 1..length + 1, false));
        assert!(surface.accepts_text_input(window, cx));
    });
    field.set_secure(false)?;
    assert_eq!(read(&mut field), (Some(SECRET.into()), Some(0..length)));
    Ok(())
}

/// A 14-point style in `family`, upright or italic.
fn field_style(family: Option<FontFamily>, font_style: Option<FontStyle>) -> Style {
    Style {
        font_family: family,
        font_style,
        ..sized(200.0, 30.0)
    }
}

/// `AppKit`'s order, asked of the field's own face: the system font's private bullet, then
/// U+2981, U+2022 and an asterisk. An app font's private character is never drawn, and a
/// mask of one byte places carets and clicks as one of three does. Off macOS no face is
/// asked and every one draws U+2022.
#[test]
fn a_secure_input_draws_the_bullet_its_own_face_has() -> TestResult {
    let monospace = FontFamily::Generic(GenericFontFamily::Monospace);
    let mixed = declared("Mixed");
    let italic = Some(FontStyle::Italic);
    let edges = boundaries(SECRET);
    for (family, style, weight, face, bullet) in [
        (None, None, None, faces::SYSTEM, '\u{f79a}'),
        (None, italic, None, faces::ITALIC, '\u{2981}'),
        (Some(monospace), None, None, faces::MONOSPACE, '\u{2022}'),
        (Some(declared("Inter")), None, None, INTER_FACE, '\u{2022}'),
        (Some(mixed), None, Some(FontWeight::Bold), FIRA_FACE, '*'),
        (Some(mixed), italic, None, GARAMOND_FACE, '\u{2981}'),
        // Not registered, so it draws in the system font.
        (
            Some(declared("Absent")),
            None,
            None,
            faces::SYSTEM,
            '\u{f79a}',
        ),
    ] {
        let context = format!("{face:?}");
        let bullet = if cfg!(target_os = "macos") {
            bullet
        } else {
            '\u{2022}'
        };
        let (mut app, fonts) = app_with_fonts();
        let mut field = field(&mut app, SECRET, |props| {
            *props.props.style = Style {
                font_weight: weight,
                ..field_style(family, style)
            };
            props.secure = true;
        })?;
        let entity = field.entity.clone();
        give(&mut field.cx, &entity, &fonts);
        field.redraw();
        let painted = field.painted()?;
        let expected = String::from(bullet).repeat(SECRET_CLUSTERS);
        assert_eq!(painted.text.as_ref(), expected, "{context}");
        let [run] = painted.line.runs.as_slice() else {
            return Err(format!("{context}: one run expected").into());
        };
        assert_eq!(run.font_id, face);
        let pitch = f32::from(painted.line.width) / 7.0;
        for (index, edge) in edges.iter().enumerate() {
            let x = px(f32::from(u8::try_from(index)?) * pitch + 1.0);
            field
                .cx
                .simulate_click(point(x, px(15.0)), Modifiers::default());
            assert_eq!(field.state().1, (*edge, *edge), "{context} bullet {index}");
        }
    }
    Ok(())
}

/// The box and the line height come from the declared text style alone, so no bullet, not
/// even another font's, and no toggle moves what is below the field.
#[test]
fn a_secure_input_is_as_tall_as_a_plain_one_full_empty_and_after_a_toggle() -> TestResult {
    for size in [11.0, 13.0, 17.0, 24.0] {
        for family in [None, Some(declared("Mixed"))] {
            let mut heights = Vec::new();
            for (secure, text) in [(false, SECRET), (true, SECRET), (false, ""), (true, "")] {
                let (mut app, fonts) = app_with_fonts();
                let mut field = field(&mut app, text, |props| {
                    *props.props.style = Style {
                        font_family: family,
                        font_weight: Some(FontWeight::Bold),
                        font_size: Some(NonNegative::new(size).expect("test number")),
                        width: Some(points(200.0)),
                        ..Style::default()
                    };
                    props.secure = secure;
                })?;
                let entity = field.entity.clone();
                give(&mut field.cx, &entity, &fonts);
                for toggled in [secure, !secure] {
                    field.set_secure(toggled)?;
                    field.redraw();
                    let origin = field.painted()?.origin;
                    let bounds = painted(&mut field.cx, &entity, id(INPUT)).ok_or("bounds")?;
                    heights.push((bounds.size.height, origin.y));
                }
            }
            heights.dedup();
            assert_eq!(heights.len(), 1, "{size} pt, {family:?}: {heights:?}");
        }
    }
    Ok(())
}

/// Every flag's boundary depends on how many regional indicators precede it, so finding
/// each from the start of the text would take minutes at the text limit.
#[test]
fn a_text_of_flags_at_the_byte_limit_is_masked() -> TestResult {
    let flags = MAX_TEXT_BYTES / "🇯🇵".len();
    let mut app = TestAppContext::single();
    let mut field = field(&mut app, &"🇯🇵".repeat(flags), |props| {
        props.secure = true;
    })?;
    assert_eq!(field.painted()?.text.len(), flags * BULLET.len());
    field.keys("left");
    assert_eq!(field.state().1.1, MAX_TEXT_BYTES - "🇯🇵".len());
    let entity = field.entity.clone();
    let units = field.cx.update(|_, cx| {
        let surface = entity.read(cx);
        surface
            .renderer
            .input_x_for_utf16(surface.tree(cx), id(INPUT), Utf16Offset(4).0)
    });
    assert!(units.is_some());
    Ok(())
}
