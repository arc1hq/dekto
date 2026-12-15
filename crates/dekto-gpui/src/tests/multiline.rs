//! Deterministic multiline row geometry and incremental work budgets.
use super::multiline::row_origin;
use super::*;
use crate::tests::OpenActive;
use dekto_core::editing::EditCommand;
use gpui::TestAppContext;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn config() -> dekto_core::Multiline {
    dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 2, Some(4)).expect("test config")
}

pub(super) fn frame() -> Frame {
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
        focus_target: true,
        selection: crate::selection_colors::SelectionColors::FALLBACK.active,
        scale: 2.,
        scroll: Pixels::ZERO,
    }
}

#[test]
fn caret_affinity_and_selection_fragments() -> TestResult {
    let app = TestAppContext::single();
    let text_system = WindowTextSystem::new(app.text_system().clone());
    let text = &text_system;
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "",
        crate::selection_colors::TextInks::LIGHT,
        &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
        &crate::fonts::SessionFonts::default(),
    );
    let mut edit =
        EditState::new_with_multiline("one two three four five six seven\n\nlast", None, true)?;
    let mut state = MultilineState::new(config());
    let mut counters = Counters::default();
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, text);
    state.record(&edit, &frame(), &look, text, &mut counters);
    let boundary = state.rows.first().ok_or("first row")?.range.end;
    select(&mut edit, boundary, boundary)?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, text);
    state.record(&edit, &frame(), &look, text, &mut counters);
    let downstream = state.caret.ok_or("caret")?;
    state.affinity = super::super::input_lines::Affinity::Upstream;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, text);
    state.record(&edit, &frame(), &look, text, &mut counters);
    let upstream = state.caret.ok_or("caret")?;
    select(&mut edit, boundary, boundary + 1)?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, text);
    state.record(&edit, &frame(), &look, text, &mut counters);
    assert!(state.rows.first().ok_or("first row")?.selection.is_none());
    assert_eq!(upstream.origin.y, frame().content.origin.y);
    assert!(downstream.origin.y > upstream.origin.y);
    assert!(upstream.origin.x > downstream.origin.x);
    let end = edit.text().len() - 2;
    select(&mut edit, 2, end)?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, text);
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
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, text);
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
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "",
        crate::selection_colors::TextInks::LIGHT,
        &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
        &crate::fonts::SessionFonts::default(),
    );
    let mut state = MultilineState::new(config());
    let mut edit = EditState::new_with_multiline("a", None, true)?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text_system);
    let line = f32::from(look.metrics.snapped_line_height(2.)) * 2.;
    assert!((state.height(Some(100.), &look, &text_system, 2.) - 2. * line).abs() < f32::EPSILON);
    edit.replace_text_in_range(None, "\nb\nc\nd\ne")?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text_system);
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
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "",
        crate::selection_colors::TextInks::LIGHT,
        &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
        &crate::fonts::SessionFonts::default(),
    );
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
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text_system);
    state.record(&edit, &viewport, &look, &text_system, &mut counters);
    for index in &mut state.indices {
        index.lines.take_work();
    }
    let shapes = counters.shapes;
    edit.replace_text_in_range(None, "x")?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text_system);
    state.record(&edit, &viewport, &look, &text_system, &mut counters);
    let work = state.indices.last_mut().ok_or("index")?.lines.take_work();
    assert!(work.paragraphs_wrapped <= 2, "{work:?}");
    assert!(work.bytes_copied < 64 * 1024, "{work:?}");
    assert!(state.seed.is_none(), "no second whole-text source");
    assert!(
        counters.shapes - shapes <= 3,
        "{} shapes",
        counters.shapes - shapes
    );
    eprintln!("10k typing: {work:?}; shapes={}", counters.shapes - shapes);
    Ok(())
}

#[test]
fn native_edits_only_relayout_when_clamped_height_changes() -> TestResult {
    use crate::application::Surface;
    use dekto_core::{Batch, Kind, Length, NonNegative, Op, TextInputProps};
    let mut app = TestAppContext::single();
    let root = NodeId::new(0)?;
    let input_id = NodeId::new(65_536)?;
    let fixed_id = NodeId::new(65_537)?;
    let (entity, cx) = app.add_active_window_view(|window, cx| {
        let mut tree = Tree::new();
        tree.add_root(root).expect("test root");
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
                    version: dekto_core::PROTOCOL_VERSION,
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
                surface.core.update(cx, |core, _| {
                    core.tree.edit_input(
                        id,
                        EditCommand::Replace {
                            range: None,
                            text: insertion,
                        },
                    )
                })?;
                cx.notify();
                Ok::<_, dekto_core::editing::InputEditError>(())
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
    let mut edit = EditState::new_with_multiline("abcdefghijklmnopqrstuvwxyz", None, true)?;
    let mut input = InputState::new();
    input.multiline = Some(MultilineState::new(dekto_core::Multiline::new(
        dekto_core::InputEnter::Newline,
        1,
        None,
    )?));
    let multiline = input.multiline.as_mut().ok_or("multiline")?;
    let damage = edit.take_damage();
    multiline.sync(&edit, damage, &input.look, &text);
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

#[test]
fn measured_and_painted_rows_agree_at_fractional_wrap_thresholds() -> TestResult {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    for scale in [1., 2.] {
        let mut edit = EditState::new_with_multiline("abcdefghijklmnopqrstuvwxyz", None, true)?;
        let mut input = InputState::new();
        input.multiline = Some(MultilineState::new(dekto_core::Multiline::new(
            dekto_core::InputEnter::Newline,
            1,
            None,
        )?));
        let damage = edit.take_damage();
        input
            .multiline
            .as_mut()
            .ok_or("multiline")?
            .sync(&edit, damage, &input.look, &text);
        let line = f32::from(input.look.metrics.snapped_line_height(scale)) * scale;
        let mut lower = 2_f32;
        let mut upper = 1000_f32;
        // Find adjacent f32 widths on opposite sides of the one-row threshold.
        while upper.to_bits() - lower.to_bits() > 1 {
            let middle = f32::from_bits(lower.to_bits() + (upper.to_bits() - lower.to_bits()) / 2);
            let height = input.multiline.as_mut().ok_or("multiline")?.height(
                Some(middle),
                &input.look,
                &text,
                scale,
            );
            if height > line {
                lower = middle;
            } else {
                upper = middle;
            }
        }
        eprintln!("scale={scale}: wrap threshold {lower}..{upper}");
        for width in [lower, upper] {
            for origin in [0., 0.3, 0.8] {
                let mut counters = Counters::default();
                let measured = input.measure(
                    taffy::Size {
                        width: None,
                        height: None,
                    },
                    taffy::Size {
                        width: taffy::AvailableSpace::Definite(width * scale),
                        height: taffy::AvailableSpace::MaxContent,
                    },
                    scale,
                    &text,
                    &mut counters,
                );
                let placement = layout::Placement {
                    x: 0.,
                    y: 0.,
                    width: width * scale,
                    height: 800. * scale,
                };
                let bounds = layout::snapped(origin, 0., placement, scale);
                let mut viewport = frame();
                viewport.scale = scale;
                viewport.content =
                    input.content_box(bounds, taffy::Rect::zero(), placement.width, scale);
                viewport.clip = bounds;
                input.record(&edit, &viewport, &text, &mut counters);
                let state = input.multiline.as_mut().ok_or("multiline")?;
                let painted_height = state.rows.iter().fold(0., |height, _| height + line);
                assert_eq!(
                    measured.height.to_bits(),
                    painted_height.to_bits(),
                    "scale={scale}, width={width}, origin={origin}"
                );
                let caret = state.caret.ok_or("caret")?;
                assert!(caret.bottom() <= viewport.content.top() + px(measured.height / scale));
                let ime = state.ime_bounds(
                    &edit,
                    Utf16Offset(26)..Utf16Offset(26),
                    &input.look,
                    &text,
                    false,
                    Pixels::ZERO,
                );
                assert_eq!(ime.first().ok_or("IME caret")?.origin.y, caret.origin.y);
                assert_eq!(
                    state.ime_index(&edit, caret.origin, &input.look, &text, Pixels::ZERO),
                    Some(Utf16Offset(26))
                );
                assert_eq!(
                    state
                        .scroll_extent(line / scale, &input.look, &text, scale)
                        .to_bits(),
                    ((measured.height - line) / scale).to_bits()
                );
            }
        }
    }
    Ok(())
}

#[test]
fn placeholder_wraps_at_the_top_and_disappears_on_typing() -> TestResult {
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "one two three four five\nlast",
        crate::selection_colors::TextInks::LIGHT,
        &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
        &crate::fonts::SessionFonts::default(),
    );
    let mut edit = EditState::new_with_multiline("", None, true)?;
    let mut state = MultilineState::new(config());
    let mut counters = Counters::default();
    state.record(&edit, &frame(), &look, &text, &mut counters);
    assert!(state.placeholder_rows.len() >= 3);
    for (number, row) in state.placeholder_rows.iter().enumerate() {
        assert_eq!(row.origin, row_origin(&frame(), state.line_height, number));
        assert!(row.selection.is_none());
        assert!(row.underline.is_none());
    }
    assert_eq!(state.caret.ok_or("caret")?.origin, frame().content.origin);
    edit.replace_text_in_range(None, "x")?;
    let damage = edit.take_damage();
    state.sync(&edit, damage, &look, &text);
    state.record(&edit, &frame(), &look, &text, &mut counters);
    assert!(state.placeholder_rows.is_empty());
    Ok(())
}

#[test]
fn incremental_damage_matches_full_rebuild_after_native_ime_and_undo() -> TestResult {
    use super::super::input_lines::{InputLines, RowIndex};
    let app = TestAppContext::single();
    let text = WindowTextSystem::new(app.text_system().clone());
    let look = Look::of(
        &Props::default(),
        Activity::IDLE,
        "",
        crate::selection_colors::TextInks::LIGHT,
        &crate::system_colors::SystemColors::measured(dekto_core::ColorScheme::Light),
        &crate::fonts::SessionFonts::default(),
    );
    let mut tree = Tree::new();
    let root = NodeId::new(0)?;
    let id = NodeId::new(65_536)?;
    tree.add_root(root)?;
    tree.apply(dekto_core::Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            dekto_core::Op::Create {
                id,
                kind: dekto_core::Kind::TextInput(Box::new(dekto_core::TextInputProps {
                    value: Some("one\ntwo\nthree🙂".into()),
                    multiline: Some(config()),
                    ..Default::default()
                })),
            },
            dekto_core::Op::Append {
                parent: root,
                child: id,
            },
        ],
    })?;
    let mut state = MultilineState::new(config());
    let mut random = 42_u32;
    for step in 0..160 {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let edit = tree.edit_state(id).ok_or("edit")?;
        let offset = usize::try_from(random)? % (edit.text().encode_utf16().count() + 1);
        let command = match step % 8 {
            0 => EditCommand::ReplaceAndMark {
                range: None,
                text: "é\n🙂",
                selected: None,
            },
            1 if step % 3 == 0 => EditCommand::CancelComposition,
            1 => EditCommand::Unmark,
            2 => EditCommand::Undo,
            3 => EditCommand::Redo,
            _ => EditCommand::Replace {
                range: Some(Utf16Offset(offset)..Utf16Offset(offset + 1)),
                text: if step % 3 == 0 { "" } else { "x\n" },
            },
        };
        tree.edit_input(id, command)?;
        if step % 16 == 4 {
            let edit = tree.edit_state(id).ok_or("edit")?;
            let request = dekto_core::InputStateRequest::new(
                id,
                edit.revision(),
                Some(format!("ack\n{}", edit.text())),
                None,
            )?;
            let rollback = step % 32 == 4;
            let mut ops = vec![dekto_core::Op::SetInputState(request)];
            if rollback {
                ops.push(dekto_core::Op::Create {
                    id,
                    kind: dekto_core::Kind::View(Props::default()),
                });
            }
            let result = tree.apply(dekto_core::Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops,
            });
            assert_eq!(result.is_err(), rollback);
        }
        let damage = tree.take_input_damage(id);
        let edit = tree.edit_state(id).ok_or("edit")?;
        if step % 32 == 4 {
            assert_eq!(damage, Some(0..edit.text().len()), "rollback widens damage");
        }
        state.sync(edit, damage, &look, &text);
        let incremental = &mut state.index(100., &look, &text).lines;
        let mut wrapper = text.line_wrapper(MultilineState::font(&look), look.metrics.font_size);
        let mut full = InputLines::new(edit.text(), px(100.), &mut wrapper)?;
        assert_eq!(incremental.text(), edit.text());
        assert_eq!(incremental.rows(), full.rows(), "step {step}");
        for row in 0..full.rows() {
            assert_eq!(
                incremental.row(RowIndex(row), &mut wrapper)?,
                full.row(RowIndex(row), &mut wrapper)?,
                "step {step}, row {row}"
            );
        }
    }
    Ok(())
}

#[test]
fn first_list_realization_measures_live_multiline_text() -> TestResult {
    use dekto_core::{
        Batch, EstimatedItemExtent, InputEnter, Kind, Length, ListAxis, ListConfig, ListExtent,
        Multiline, NonNegative, Op, Overscan, TextInputProps,
    };
    let mut window = crate::headless::Headless::new()?;
    let list = NodeId::new(65_536)?;
    let row = NodeId::new(65_537)?;
    let input = NodeId::new(65_538)?;
    let mut list_props = Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            row_metadata: dekto_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: true,
            axis: ListAxis::Vertical,
            extent: ListExtent::Estimated(EstimatedItemExtent::new(20.)?),
            overscan: Some(Overscan::new(0.)?),
            stick_to_end: false,
        })),
        ..Default::default()
    };
    list_props.style.width = Some(Length::Points(NonNegative::new(200.)?));
    list_props.style.height = Some(Length::Points(NonNegative::new(200.)?));
    let mut input_props = TextInputProps {
        multiline: Some(Multiline::new(InputEnter::Newline, 1, None)?),
        default_value: "first\nsecond\nthird".into(),
        ..Default::default()
    };
    input_props.props.style.width = Some(Length::Points(NonNegative::new(200.)?));
    input_props.props.style.line_height = Some(NonNegative::new(20.)?);
    window.handle().submit(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: list,
                kind: Kind::View(list_props),
            },
            Op::Append {
                parent: window.root(),
                child: list,
            },
            Op::Create {
                id: row,
                kind: Kind::View(Props::default()),
            },
            Op::Append {
                parent: list,
                child: row,
            },
            Op::Create {
                id: input,
                kind: Kind::TextInput(Box::new(input_props)),
            },
            Op::Append {
                parent: row,
                child: input,
            },
            Op::ListRows(Box::new(dekto_core::ListRowsRequest::new(
                list,
                1,
                1,
                vec![dekto_core::ListRun { start: 0, count: 1 }].into(),
                vec![dekto_core::ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 1,
                }]
                .into(),
            )?)),
        ],
    })?;
    window.apply_next()?;
    assert!(
        (window.painted_bounds(input).ok_or("input bounds")?.height - 60.).abs() < f32::EPSILON
    );
    Ok(())
}
