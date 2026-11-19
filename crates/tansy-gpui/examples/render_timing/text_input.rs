//! `-- --modal-only` measures per-keystroke controlled input apply, layout and paint
//! over a 10,000-row list, excluding mounting and the first two warm-up edits.
//! `-- --multiline-only` measures a 10,000-paragraph field with a 40-row viewport:
//! controlled and native typing, then a row move with the caret's rows unpainted,
//! Page Down, Cmd+Backspace mid-row and a drag step into a row out of view, each
//! through GPUI input dispatch plus its one drawn frame, excluding two warm-up samples
//! per window.

use crate::bench::{Result, print_row};
use crate::frames::{UPDATE_WARMUP, UPDATES, WINDOWS, frame};
use std::time::{Duration, Instant};
use tansy_gpui::{headless::Headless, shapes};

pub(crate) fn report_modal_input() -> Result<()> {
    let mut samples = Vec::new();
    for _ in 0..WINDOWS {
        let mut window = Headless::new()?;
        let modal = shapes::modal_input(window.root())?;
        for batch in modal.batches {
            window.handle().submit(batch)?;
            window.apply_next()?;
        }
        for update in 0..2 * UPDATES {
            let revision = window
                .inspect(|tree| {
                    tree.edit_state(modal.input)
                        .map(tansy_core::editing::EditState::revision)
                })
                .ok_or("modal input has edit state")?;
            let text = "x".repeat(update + 1);
            window.handle().submit(tansy_core::Batch {
                version: tansy_core::PROTOCOL_VERSION,
                ops: vec![tansy_core::Op::SetInputState(
                    tansy_core::InputStateRequest::new(modal.input, revision, Some(text), None)?,
                )],
            })?;
            let elapsed = frame(&mut window)?;
            if update >= UPDATE_WARMUP {
                samples.push(elapsed);
            }
        }
    }
    print_row(
        format_args!("test,10000,modal_input,distinct,typing_frame"),
        3,
        &mut samples,
    )?;
    Ok(())
}

/// The multiline benchmark field: 10,000 one-row paragraphs, 500 points wide, with a
/// fixed 40-row viewport of 10-point rows; its first frame is drawn.
struct MultilineField {
    window: Headless,
    input: tansy_core::NodeId,
    content: String,
}

/// Row height of `MultilineField`.
const FIELD_ROW: f32 = 10.0;

/// UTF-8 bytes per paragraph of `MultilineField`, its newline included.
const PARAGRAPH: usize = 60;

/// Viewport rows of `MultilineField`.
const FIELD_ROWS: u64 = 40;

impl MultilineField {
    fn new() -> Result<Self> {
        use tansy_core::{
            Batch, InputEnter, Kind, Length, Multiline, NodeId, NonNegative, Op, TextInputProps,
        };
        let mut window = Headless::new()?;
        let input = NodeId::new(65_536)?;
        let content =
            "abcdefghijklmnopqrstuvwxyz abcdefghijklmnopqrstuvwxyz abcde\n".repeat(10_000);
        debug_assert_eq!(content.len(), PARAGRAPH * 10_000);
        let mut props = TextInputProps {
            value: Some(content.clone()),
            multiline: Some(Multiline::new(
                InputEnter::Newline,
                FIELD_ROWS,
                Some(FIELD_ROWS),
            )?),
            ..TextInputProps::default()
        };
        props.props.style.width = Some(Length::Points(NonNegative::new(500.)?));
        props.props.style.font_size = Some(NonNegative::new(8.)?);
        props.props.style.line_height = Some(NonNegative::new(f64::from(FIELD_ROW))?);
        window.handle().submit(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops: vec![
                Op::Create {
                    id: input,
                    kind: Kind::TextInput(Box::new(props)),
                },
                Op::Append {
                    parent: window.root(),
                    child: input,
                },
            ],
        })?;
        window.apply_next()?;
        Ok(Self {
            window,
            input,
            content,
        })
    }
}

/// Controlled and native keystrokes in a 10k-paragraph field with a 40-row viewport.
fn report_multiline_typing(native: bool) -> Result<()> {
    use tansy_core::editing::{ByteOffset, EditCommand};
    use tansy_core::{Batch, Op};
    let mut samples = Vec::new();
    let mut edit_samples = Vec::new();
    let mut frame_samples = Vec::new();
    for _ in 0..WINDOWS {
        let MultilineField {
            mut window,
            input,
            mut content,
        } = MultilineField::new()?;
        if native {
            window.native_edit_frame(
                input,
                EditCommand::MoveTo {
                    offset: ByteOffset(1),
                    extend: false,
                },
            )?;
        }
        for update in 0..2 * UPDATES {
            let before = window.frames();
            let elapsed = if native {
                let start = Instant::now();
                let editing = window.native_edit_frame(
                    input,
                    EditCommand::Replace {
                        range: None,
                        text: "x",
                    },
                )?;
                let elapsed = start.elapsed();
                if update >= UPDATE_WARMUP {
                    edit_samples.push(editing);
                    frame_samples.push(elapsed.saturating_sub(editing));
                }
                elapsed
            } else {
                let revision = window
                    .inspect(|tree| {
                        tree.edit_state(input)
                            .map(tansy_core::editing::EditState::revision)
                    })
                    .ok_or("multiline edit state")?;
                content.insert(1, 'x');
                window.handle().submit(Batch {
                    version: tansy_core::PROTOCOL_VERSION,
                    ops: vec![Op::SetInputState(tansy_core::InputStateRequest::new(
                        input,
                        revision,
                        Some(content.clone()),
                        None,
                    )?)],
                })?;
                frame(&mut window)?
            };
            assert_eq!(window.frames(), before + 1, "one frame per edit");
            if update >= UPDATE_WARMUP {
                samples.push(elapsed);
            }
        }
    }
    let metric = if native {
        "multiline_native_typing"
    } else {
        "multiline_typing"
    };
    print_multiline_metric(metric, "typing_frame", &mut samples)?;
    if native {
        print_multiline_metric(metric, "core_edit", &mut edit_samples)?;
        print_multiline_metric(metric, "render_frame", &mut frame_samples)?;
    }
    Ok(())
}

fn print_multiline_metric(metric: &str, phase: &str, samples: &mut [Duration]) -> Result<()> {
    print_row(
        format_args!("test,10000,{metric},distinct,{phase}"),
        3,
        samples,
    )?;
    Ok(())
}

/// A multiline key or pointer path measured by `report_multiline_navigation`.
#[derive(Clone, Copy)]
enum Navigation {
    /// Up and Down alternately, each pressed with the view scrolled to the top, so the
    /// caret's row and its neighbours, about 5,000 rows down, are not painted.
    RowMove,
    /// Page Down from a painted caret row about 5,000 rows down.
    PageDown,
    /// Cmd+Backspace in the middle of a row about 5,000 rows down; an untimed undo
    /// restores the row before the next sample.
    DeleteToLineStart,
    /// One drag step, alternately 1.5 and 4.5 rows below the viewport, to a row it
    /// does not show, extending a selection that began about 5,000 rows down. The
    /// frame's caret reveal scrolls the head's row into view, so the selection grows.
    Drag,
}

/// The Command modifier alone.
pub(crate) const COMMAND: tansy_core::Modifiers = tansy_core::Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: true,
    function: false,
};

impl Navigation {
    /// Sends the timed input of sample `update` and draws its frame; returns the
    /// dispatch alone.
    fn step(
        self,
        window: &mut Headless,
        update: usize,
        bounds: tansy_gpui::headless::PaintedBounds,
    ) -> Duration {
        let plain = tansy_core::Modifiers::default();
        match self {
            Self::RowMove => window.timed_key_down(
                if update.is_multiple_of(2) {
                    "down"
                } else {
                    "up"
                },
                plain,
            ),
            Self::PageDown => window.timed_key_down("pagedown", plain),
            Self::DeleteToLineStart => window.timed_key_down("backspace", COMMAND),
            Self::Drag => {
                let rows_below = if update.is_multiple_of(2) { 1.5 } else { 4.5 };
                let (centre_x, _) = bounds.center();
                window.timed_drag((centre_x, bounds.y + bounds.height + rows_below * FIELD_ROW))
            }
        }
    }

    /// Whether a sample moved the field from `before` to `after` as this path must,
    /// given where the click placed the caret.
    fn took_effect(
        self,
        placed: FieldState,
        before: Observation,
        after: Observation,
    ) -> Result<bool> {
        Ok(match self {
            // The keyed reveal brings the far caret row back into view.
            Self::RowMove => after.state.head != before.state.head && after.offset > 0.0,
            Self::PageDown => after.state.head > before.state.head && after.offset > before.offset,
            Self::DeleteToLineStart => {
                after.state.length < placed.length && after.state.head < before.state.head
            }
            // The head lands in a row the viewport did not show; the frame's caret
            // reveal then scrolls it into view.
            Self::Drag => {
                let row = f64::from(u32::try_from(after.state.head / PARAGRAPH)?);
                let last_shown = f64::from(before.offset) / f64::from(FIELD_ROW)
                    + f64::from(u32::try_from(FIELD_ROWS)?);
                after.state.anchor == placed.head
                    && after.state.head != before.state.head
                    && row >= last_shown
                    && after.offset > before.offset
            }
        })
    }

    fn metric(self) -> &'static str {
        match self {
            Self::RowMove => "multiline_row_move",
            Self::PageDown => "multiline_page_down",
            Self::DeleteToLineStart => "multiline_delete_to_line_start",
            Self::Drag => "multiline_drag",
        }
    }
}

/// Selection and text length of the field's input, in UTF-8 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FieldState {
    anchor: usize,
    head: usize,
    length: usize,
}

fn field_state(window: &mut Headless, input: tansy_core::NodeId) -> Result<FieldState> {
    window
        .inspect(|tree| {
            tree.edit_state(input).map(|edit| {
                let selection = edit.selection();
                FieldState {
                    anchor: selection.anchor.0,
                    head: selection.head.0,
                    length: edit.text().len(),
                }
            })
        })
        .ok_or_else(|| "multiline edit state".into())
}

/// The field's edit state and vertical scroll offset, in points.
#[derive(Clone, Copy)]
struct Observation {
    state: FieldState,
    offset: f32,
}

impl Observation {
    fn of(window: &mut Headless, input: tansy_core::NodeId) -> Result<Self> {
        Ok(Self {
            state: field_state(window, input)?,
            offset: window
                .scroll_offset(input)
                .ok_or("multiline scroll offset")?
                .y,
        })
    }
}

/// The MTI-6 key and pointer paths in the typing benchmark's field. Each sample is one
/// key-down or drag step through GPUI's input dispatch to the production handler, plus
/// the one frame it draws (`*_frame`); `command` is the dispatch alone (GPUI routing,
/// renderer caret planning or hit testing, the core command and its snapshot) and
/// `render_frame` the rest. Positioning between samples (wheel scrolls, the undo) is
/// untimed and draws its own frames.
fn report_multiline_navigation(navigation: Navigation) -> Result<()> {
    let mut samples = Vec::new();
    let mut command_samples = Vec::new();
    let mut frame_samples = Vec::new();
    for _ in 0..WINDOWS {
        let MultilineField {
            mut window, input, ..
        } = MultilineField::new()?;
        // Every path starts about halfway into the text: snapshot and core costs grow
        // with the caret's byte offset.
        if !window.scroll_node(input, 0.0, -5_000.0 * FIELD_ROW) {
            return Err("multiline field was not painted".into());
        }
        // Focuses the field and places the caret mid-row, 20 rows into the viewport.
        if !window.click_node(input) {
            return Err("multiline field was not painted".into());
        }
        let bounds = window.painted_bounds(input).ok_or("multiline bounds")?;
        let placed = field_state(&mut window, input)?;
        if matches!(navigation, Navigation::Drag) {
            window.press_down(bounds.center());
        } else {
            // GPUI redraws before dispatching the first key after pointer input, to
            // switch to keyboard modality; that draw belongs to no sample. The pair
            // returns the caret to where the click put it.
            window.timed_key_down("down", tansy_core::Modifiers::default());
            window.timed_key_down("up", tansy_core::Modifiers::default());
            if field_state(&mut window, input)? != placed {
                return Err("the modality keys did not return the caret".into());
            }
        }
        for update in 0..2 * UPDATES {
            if matches!(navigation, Navigation::RowMove) {
                window.scroll_node(input, 0.0, 1.0e9);
                if Observation::of(&mut window, input)?.offset != 0.0 {
                    return Err("the view did not scroll to the top".into());
                }
            }
            let before = Observation::of(&mut window, input)?;
            let frames = window.frames();
            let start_time = Instant::now();
            let command = navigation.step(&mut window, update, bounds);
            let elapsed = start_time.elapsed();
            if window.frames() != frames + 1 {
                return Err(format!("{} must draw exactly one frame", navigation.metric()).into());
            }
            let after = Observation::of(&mut window, input)?;
            if !navigation.took_effect(placed, before, after)? {
                return Err(format!("{} did not take effect", navigation.metric()).into());
            }
            if update >= UPDATE_WARMUP {
                samples.push(elapsed);
                command_samples.push(command);
                frame_samples.push(elapsed.saturating_sub(command));
            }
            if matches!(navigation, Navigation::DeleteToLineStart) {
                window.timed_key_down("z", COMMAND);
                if field_state(&mut window, input)? != placed {
                    return Err("undo did not restore the row".into());
                }
            }
            window.take_events();
        }
    }
    let metric = navigation.metric();
    let total = if matches!(navigation, Navigation::Drag) {
        "drag_frame"
    } else {
        "key_frame"
    };
    print_multiline_metric(metric, total, &mut samples)?;
    print_multiline_metric(metric, "command", &mut command_samples)?;
    print_multiline_metric(metric, "render_frame", &mut frame_samples)
}

/// `--multiline-only`: controlled and native typing, then each navigation shape.
pub(crate) fn report_multiline() -> Result<()> {
    report_multiline_typing(false)?;
    report_multiline_typing(true)?;
    for navigation in [
        Navigation::RowMove,
        Navigation::PageDown,
        Navigation::DeleteToLineStart,
        Navigation::Drag,
    ] {
        report_multiline_navigation(navigation)?;
    }
    Ok(())
}
