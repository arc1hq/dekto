//! Deterministic multiline row geometry and incremental work budgets.
use super::*;
use gpui::TestAppContext;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn config() -> tansy_core::Multiline {
    tansy_core::Multiline::new(tansy_core::InputEnter::Newline, 2, Some(4))
        .unwrap_or_else(|error| unreachable!("test config: {error}"))
}

fn frame() -> Frame {
    Frame {
        number: 1,
        content: Bounds {
            origin: gpui::point(px(10.), px(20.)),
            size: gpui::size(px(100.), px(800.)),
        },
        clip: Bounds {
            origin: gpui::point(px(10.), px(20.)),
            size: gpui::size(px(100.), px(800.)),
        },
        opacity: 1.,
        focused: true,
        scale: 2.,
    }
}

#[test]
fn caret_affinity_and_selection_fragments() -> TestResult {
    let app = TestAppContext::single();
    let text_system = WindowTextSystem::new(app.text_system().clone());
    let text = &text_system;
    let look = Look::of(&Props::default(), Activity::IDLE, "");
    let mut edit =
        EditState::new_with_multiline("one two three four five six seven\n\nlast", None, true)?;
    let mut state = MultilineState::new(config());
    let mut counters = Counters::default();
    state.record(&edit, &frame(), &look, text, &mut counters);
    let boundary = state.rows.first().ok_or("first row")?.range.end;
    select(&mut edit, boundary, boundary)?;
    state.record(&edit, &frame(), &look, text, &mut counters);
    let downstream = state.caret.ok_or("caret")?;
    state.affinity = super::super::input_lines::Affinity::Upstream;
    state.record(&edit, &frame(), &look, text, &mut counters);
    let upstream = state.caret.ok_or("caret")?;
    select(&mut edit, boundary, boundary + 1)?;
    state.record(&edit, &frame(), &look, text, &mut counters);
    assert!(state.rows.first().ok_or("first row")?.selection.is_none());
    assert_eq!(upstream.origin.y, frame().content.origin.y);
    assert!(downstream.origin.y > upstream.origin.y);
    assert!(upstream.origin.x > downstream.origin.x);
    let end = edit.text().len() - 2;
    select(&mut edit, 2, end)?;
    state.record(&edit, &frame(), &look, text, &mut counters);
    let first = state.rows.first().ok_or("first")?;
    assert!(first.selection.ok_or("first selection")?.origin.x > frame().content.origin.x);
    let empty = state
        .rows
        .iter()
        .find(|row| row.range.is_empty())
        .ok_or("empty paragraph")?;
    assert_eq!(
        empty.selection.ok_or("empty selection")?.size.width,
        px(CARET_WIDTH)
    );
    let middle = state
        .rows
        .get(1)
        .ok_or("middle")?
        .selection
        .ok_or("middle selection")?;
    assert_eq!(middle.right(), frame().content.right());
    let last = state
        .rows
        .last()
        .ok_or("last")?
        .selection
        .ok_or("last selection")?;
    assert!(last.right() < frame().content.right());
    edit.select_all()?;
    edit.replace_and_mark_text_in_range(None, "marked first row content\nnext", None)?;
    state.record(&edit, &frame(), &look, text, &mut counters);
    assert!(
        state
            .rows
            .iter()
            .filter(|row| row.underline.is_some())
            .count()
            >= 2
    );
    for row in &state.rows {
        if let Some(underline) = row.underline {
            assert_eq!(
                underline.bottom(),
                row.origin.y + look.metrics.snapped_line_height(frame().scale)
            );
            assert_eq!(underline.size.height, px(MARK_UNDERLINE));
        }
    }
    Ok(())
}

#[test]
fn height_clamps_and_two_widths_reuse_the_wrap_index() -> TestResult {
    let app = TestAppContext::single();
    let text_system = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(&Props::default(), Activity::IDLE, "");
    let mut state = MultilineState::new(config());
    let mut edit = EditState::new_with_multiline("a", None, true)?;
    state.sync(&edit, &look, &text_system);
    let line = f32::from(look.metrics.snapped_line_height(2.)) * 2.;
    assert!((state.height(Some(100.), &look, &text_system, 2.) - 2. * line).abs() < f32::EPSILON);
    edit.replace_text_in_range(None, "\nb\nc\nd\ne")?;
    state.sync(&edit, &look, &text_system);
    assert!((state.height(Some(100.), &look, &text_system, 2.) - 4. * line).abs() < f32::EPSILON);
    state.height(Some(50.), &look, &text_system, 2.);
    for index in &mut state.indices {
        index.lines.take_work();
    }
    state.height(Some(100.), &look, &text_system, 2.);
    state.height(Some(50.), &look, &text_system, 2.);
    for index in &mut state.indices {
        assert_eq!(index.lines.take_work().paragraphs_wrapped, 0);
    }
    assert_eq!(state.indices.len(), 2);
    Ok(())
}

#[test]
fn typing_ten_thousand_paragraphs_rewraps_locally_and_retains_shapes() -> TestResult {
    let app = TestAppContext::single();
    let text_system = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(&Props::default(), Activity::IDLE, "");
    let mut edit = EditState::new_with_multiline(
        &"abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstuvwxyz abcde\n".repeat(10_000),
        None,
        true,
    )?;
    select(&mut edit, 1, 1)?;
    let mut state = MultilineState::new(config());
    let mut viewport = frame();
    viewport.content.size.height = look.metrics.snapped_line_height(viewport.scale) * 40.;
    viewport.clip = viewport.content;
    let mut counters = Counters::default();
    state.record(&edit, &viewport, &look, &text_system, &mut counters);
    for index in &mut state.indices {
        index.lines.take_work();
    }
    let shapes = counters.shapes;
    edit.replace_text_in_range(None, "x")?;
    state.record(&edit, &viewport, &look, &text_system, &mut counters);
    let work = state.indices.last_mut().ok_or("index")?.lines.take_work();
    assert!(work.paragraphs_wrapped <= 2, "{work:?}");
    assert!(
        counters.shapes - shapes <= 3,
        "{} shapes",
        counters.shapes - shapes
    );
    eprintln!("10k typing: {work:?}; shapes={}", counters.shapes - shapes);
    Ok(())
}

#[test]
fn scalar_damage_handles_shared_utf8_prefix_bytes() {
    assert_eq!(changed_range("éabc", "êabc"), (0..2, 2));
    assert_eq!(changed_range("a🙂b", "ab"), (1..5, 0));
    assert_eq!(changed_range("ab", "a🙂b"), (1..1, 4));
}

#[test]
fn native_edits_only_relayout_when_clamped_height_changes() -> TestResult {
    use crate::application::Surface;
    use tansy_core::{Batch, Kind, Length, NonNegative, Op, TextInputProps};
    let mut app = TestAppContext::single();
    let root = NodeId::new(0)?;
    let input_id = NodeId::new(65_536)?;
    let fixed_id = NodeId::new(65_537)?;
    let (entity, cx) = app.add_window_view(|window, cx| {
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
    let mut ops = Vec::new();
    for (id, fixed) in [(input_id, false), (fixed_id, true)] {
        let mut props = TextInputProps {
            multiline: Some(config()),
            default_value: "a".into(),
            ..TextInputProps::default()
        };
        props.props.style.width = Some(Length::Points(NonNegative::new(100.)?));
        if fixed {
            props.props.style.height = Some(Length::Points(NonNegative::new(50.)?));
        }
        ops.push(Op::Create {
            id,
            kind: Kind::TextInput(Box::new(props)),
        });
        ops.push(Op::Append {
            parent: root,
            child: id,
        });
    }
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
    let initial = cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes);
    let edit = |cx: &mut gpui::VisualTestContext, id, insertion: &str| -> TestResult {
        cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                surface.tree.edit_input(
                    id,
                    EditCommand::Replace {
                        range: None,
                        text: insertion,
                    },
                )?;
                cx.notify();
                Ok::<_, tansy_core::editing::InputEditError>(())
            })
        })?;
        Ok(())
    };
    edit(&mut cx, input_id, "x")?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes),
        initial
    );
    edit(&mut cx, input_id, "\nb\nc")?;
    let grown = cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes);
    assert_eq!(grown, initial + 1);
    edit(&mut cx, input_id, "\nd\ne")?;
    let capped = cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes);
    assert_eq!(capped, grown + 1);
    edit(&mut cx, input_id, "\nf\ng")?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes),
        capped
    );
    edit(&mut cx, fixed_id, "\nb\nc\nd\ne")?;
    assert_eq!(
        cx.update(|_, cx| entity.read(cx).renderer.counters().layout_writes),
        capped
    );
    let fixed_bounds = cx
        .update(|_, cx| entity.read(cx).renderer.painted_bounds(fixed_id))
        .ok_or("fixed bounds")?;
    assert_eq!(fixed_bounds.size.height, px(50.));
    Ok(())
}

fn select(edit: &mut EditState, anchor: usize, head: usize) -> TestResult {
    edit.home(false)?;
    for _ in 0..anchor {
        edit.move_right(false)?;
    }
    for _ in anchor..head {
        edit.move_right(true)?;
    }
    Ok(())
}

#[test]
fn fractional_paint_width_does_not_replace_measurement_width() -> TestResult {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let edit = EditState::new_with_multiline("abcdefghijklmnopqrstuvwxyz", None, true)?;
    let mut input = InputState::new();
    input.multiline = Some(MultilineState::new(tansy_core::Multiline::new(
        tansy_core::InputEnter::Newline,
        1,
        None,
    )?));
    let multiline = input.multiline.as_mut().ok_or("multiline")?;
    multiline.sync(&edit, &input.look, &text);
    let mut widths = None;
    for tenths in 11_u16..2000 {
        let width = f32::from(tenths) / 10.;
        let painted = layout::device(width, 2.) / 2.;
        let measured_height = multiline.height(Some(width), &input.look, &text, 2.);
        let painted_height = multiline.height(Some(painted), &input.look, &text, 2.);
        if (measured_height - painted_height).abs() > f32::EPSILON {
            widths = Some((width, painted));
            break;
        }
    }
    let (width, painted) = widths.ok_or("test backend must have a fractional wrap threshold")?;
    let mut counters = Counters::default();
    let measured = input.measure(
        taffy::Size {
            width: Some(width * 2.),
            height: None,
        },
        taffy::Size {
            width: taffy::AvailableSpace::MaxContent,
            height: taffy::AvailableSpace::MaxContent,
        },
        2.,
        &text,
        &mut counters,
    );
    let mut placement = frame();
    placement.content.size.width = px(painted);
    placement.clip = placement.content;
    input.record(&edit, &placement, &text, &mut counters);
    let multiline = input.multiline.as_mut().ok_or("multiline")?;
    let next_height = multiline.height(multiline.last_width, &input.look, &text, 2.);
    assert!(
        (next_height - measured.height).abs() < f32::EPSILON,
        "an unchanged leaf must retain its measured height"
    );
    Ok(())
}
