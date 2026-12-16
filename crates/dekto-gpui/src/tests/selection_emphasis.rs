//! System selection colours through the production surface: a test reader replaces the
//! platform's, every selection paint path fills with the palette colour its emphasis
//! picks, and the palette is resolved only at install, on an appearance change and on
//! activation, never by a frame.
use super::support::{Events, TestWindow, test_window_harness};
use super::{fixtures::*, *};
use crate::{
    retained::a11y::AccessibilityAction,
    selection_colors::{SelectionColors, TestReader},
};
use dekto_core::{
    InputEnter, Layer, Multiline, Patch, PropsPatch, SheetLayer, TextInputProps,
    editing::{ByteOffset, Selection},
};
use gpui::{Hsla, Pixels};
use std::cell::Cell;

// Containers take the lower IDs: a batch must create IDs in increasing order.
const FADED: u64 = 65_536;
const OWNER: u64 = 65_537;
const RAW: u64 = 65_538;
const SINGLE: u64 = 65_539;
const MULTI: u64 = 65_540;

/// Neither member is the fallback blue, and they differ in alpha too.
const ACTIVE: Hsla = Hsla {
    h: 0.0,
    s: 1.0,
    l: 0.5,
    a: 1.0,
};

const INACTIVE: Hsla = Hsla {
    h: 0.33,
    s: 0.2,
    l: 0.6,
    a: 0.8,
};

const PALETTE: SelectionColors = SelectionColors {
    active: ACTIVE,
    inactive: INACTIVE,
    ..SelectionColors::FALLBACK
};

/// What the test reader returns, and how often the surface called it.
struct Platform {
    palette: Rc<Cell<SelectionColors>>,
    reads: Rc<Cell<usize>>,
}

struct Harness {
    base: TestWindow,
    platform: Platform,
    /// Platform reads made while the surface was constructed.
    installed: usize,
    /// Notifications of the surface entity since the harness was built.
    notifies: Rc<Cell<usize>>,
    _observer: gpui::Subscription,
}

test_window_harness!(Harness);

fn opaque(color: Hsla, opacity: f32) -> Hsla {
    Hsla {
        a: color.a * opacity,
        ..color
    }
}

fn input_props(text: &str, multiline: bool) -> Result<Box<TextInputProps>, Box<dyn Error>> {
    let mut props = TextInputProps::default();
    *props.props.style = sized(240.0, if multiline { 60.0 } else { 30.0 });
    props.default_value = text.into();
    if multiline {
        props.multiline = Some(Multiline::new(InputEnter::Newline, 1, None)?);
    }
    Ok(Box::new(props))
}

/// Selectable Text, a single-line and a multiline input, all inside a view with
/// `opacity`.
fn tree(opacity: f64) -> Result<Vec<Op>, Box<dyn Error>> {
    Ok(vec![
        view(
            FADED,
            styled(Style {
                opacity: Some(dekto_core::Opacity::new(opacity)?),
                ..Style::default()
            }),
        ),
        text(
            OWNER,
            Props {
                selectable: true,
                style: sized(240.0, 30.0).into(),
                ..Props::default()
            },
        ),
        raw(RAW, "selectable words"),
        append(OWNER, RAW),
        Op::Create {
            id: id(SINGLE),
            kind: Kind::TextInput(input_props("single line", false)?),
        },
        Op::Create {
            id: id(MULTI),
            kind: Kind::TextInput(input_props("first\nsecond", true)?),
        },
        append(FADED, OWNER),
        append(FADED, SINGLE),
        append(FADED, MULTI),
        append(0, FADED),
    ])
}

impl Harness {
    /// An active window with the Text and both inputs selected.
    fn new(opacity: f64) -> Result<Self, Box<dyn Error>> {
        let mut harness = Self::open(opacity, true)?;
        harness.select_text()?;
        harness.select_input(SINGLE, 0, 6)?;
        harness.select_input(MULTI, 2, 9)?;
        Ok(harness)
    }

    /// The tree with nothing selected, in a window activated only when `active`.
    fn open(opacity: f64, active: bool) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let platform = Platform {
            palette: Rc::new(Cell::new(PALETTE)),
            reads: Rc::default(),
        };
        let (palette, reads) = (platform.palette.clone(), platform.reads.clone());
        app.update(|cx| {
            cx.set_global(TestReader(Rc::new(move |_, _| {
                reads.set(reads.get() + 1);
                palette.get()
            })));
        });
        let counted = platform.reads.clone();
        let mut installed = 0;
        let events = Events::default();
        let sink = events.clone();
        // GPUI's own opener, not `OpenActive`: this harness also opens the inactive
        // windows that tests of a background window need.
        let (entity, cx) = app.add_window_view(|window, cx| {
            let surface = surface(
                Rc::new(move |event| sink.borrow_mut().push(event)),
                window,
                cx,
            );
            installed = counted.get();
            surface
        });
        let mut base = TestWindow::from_parts(entity, cx.clone(), events);
        if active {
            base.cx.update(|window, _| window.activate_window());
        }
        let notifies: Rc<Cell<usize>> = Rc::default();
        let counted = notifies.clone();
        let entity = base.entity.clone();
        let observer = base
            .cx
            .update(|_, cx| cx.observe(&entity, move |_, _| counted.set(counted.get() + 1)));
        base.commit(tree(opacity)?)?;
        Ok(Self {
            base,
            platform,
            installed,
            notifies,
            _observer: observer,
        })
    }

    fn reads(&self) -> usize {
        self.platform.reads.get()
    }

    /// Selects all of the Text by dragging over it, which leaves no focus target.
    fn select_text(&mut self) -> TestResult {
        let leaf = self
            .read(|surface| surface.renderer.painted_lines(id(OWNER)))
            .ok_or("owner was not painted")?
            .bounds;
        let start = point(leaf.left() + px(0.5), leaf.top() + px(2.0));
        self.press(start);
        self.drag(point(leaf.right() - px(0.5), leaf.top() + px(2.0)));
        self.release(start);
        if self.text().0.is_empty() {
            return Err("the drag selected no text".into());
        }
        Ok(())
    }

    /// Sets an input's selection from native code without focusing it, then draws.
    fn select_input(&mut self, node: u64, anchor: usize, head: usize) -> TestResult {
        let entity = self.entity.clone();
        self.cx.update(|_, cx| {
            entity.update(cx, |surface, cx| {
                cx.notify();
                surface.core.update(cx, |core, _| {
                    core.tree.set_selection(
                        id(node),
                        Selection {
                            anchor: ByteOffset(anchor),
                            head: ByteOffset(head),
                        },
                    )
                })
            })
        })?;
        self.redraw();
        Ok(())
    }

    /// [`TestWindow::act`], then [`TestWindow::redraw`].
    fn focus(&mut self, node: u64, action: AccessibilityAction) {
        self.act(node, action);
        self.redraw();
    }

    /// The Text's selection quads and their fill in the latest frame.
    fn text(&mut self) -> (Vec<Bounds<Pixels>>, Option<Hsla>) {
        let painted = self.read(|surface| {
            surface
                .renderer
                .painted_lines(id(OWNER))
                .and_then(|lines| lines.selection)
        });
        painted.map_or((Vec::new(), None), |painted| {
            (painted.rects, Some(painted.color))
        })
    }

    fn single(&mut self) -> Result<crate::retained::PaintedInput, Box<dyn Error>> {
        self.read(|surface| surface.renderer.painted_input(id(SINGLE)))
            .ok_or_else(|| "the single-line input was not painted".into())
    }

    fn multi(&mut self) -> Result<crate::retained::PaintedMultiline, Box<dyn Error>> {
        self.read(|surface| surface.renderer.painted_multiline_selection(id(MULTI)))
            .ok_or_else(|| "the multiline input was not painted".into())
    }

    /// The fill of each selection: Text, single-line input, multiline input.
    fn fills(&mut self) -> Result<[Option<Hsla>; 3], Box<dyn Error>> {
        let single = self.single()?;
        let multi = self.multi()?;
        Ok([
            self.text().1,
            single.selection.map(|_| single.selection_color),
            (!multi.selection.is_empty()).then_some(multi.fill),
        ])
    }

    fn edit(&mut self, node: u64) -> Result<(Selection, u64), Box<dyn Error>> {
        self.read_with(|surface, cx| {
            surface
                .tree(cx)
                .edit_state(id(node))
                .map(|edit| (edit.selection(), edit.revision()))
        })
        .ok_or_else(|| format!("input {node} has no edit state").into())
    }

    fn caret(&mut self, multiline: bool) -> Result<bool, Box<dyn Error>> {
        Ok(if multiline {
            self.multi()?.caret.is_some()
        } else {
            self.single()?.caret.is_some()
        })
    }

    /// Calls what the appearance subscription calls: GPUI exposes its test window's
    /// appearance change only inside its own crate at this pin.
    fn appearance_changed(&mut self) {
        let entity = self.entity.clone();
        self.cx.update(|window, cx| {
            entity.update(cx, |surface, cx| {
                surface.refresh_selection_colors(window, cx);
            });
        });
        self.cx.run_until_parked();
    }
}

#[test]
fn each_selection_fills_with_the_palette_colour_of_its_emphasis() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    // Selectable Text is the key responder; only the multiline range stays visible.
    assert_eq!(harness.fills()?, [Some(ACTIVE), None, Some(INACTIVE)]);
    harness.focus(SINGLE, AccessibilityAction::Focus);
    assert_eq!(harness.blocking_focus_target(), Some(id(SINGLE)));
    assert_eq!(
        harness.fills()?,
        [Some(INACTIVE), Some(ACTIVE), Some(INACTIVE)]
    );
    harness.focus(MULTI, AccessibilityAction::Focus);
    assert_eq!(harness.fills()?, [Some(INACTIVE), None, Some(ACTIVE)]);
    // Back to no retained focus target: Text is the responder again.
    harness.focus(MULTI, AccessibilityAction::Blur);
    assert_eq!(harness.blocking_focus_target(), None);
    assert_eq!(harness.fills()?, [Some(ACTIVE), None, Some(INACTIVE)]);
    // The surface losing GPUI focus makes every selection inactive.
    harness.cx.update(gpui::Window::blur);
    harness.redraw();
    assert_eq!(harness.fills()?, [Some(INACTIVE), None, Some(INACTIVE)]);
    Ok(())
}

#[test]
fn single_line_blur_hides_only_the_highlight_and_refocus_restores_it() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    harness.focus(SINGLE, AccessibilityAction::Focus);
    let before = harness.edit(SINGLE)?;
    assert_eq!(
        before.0,
        Selection {
            anchor: ByteOffset(0),
            head: ByteOffset(6),
        }
    );
    let selected = harness.single()?.selection.ok_or("missing focused range")?;
    assert_eq!(harness.single()?.selection_color, ACTIVE);
    let work_before = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.counters());
    let multiline_before = harness.edit(MULTI)?;
    let multiline_quads = harness.multi()?.selection;
    assert!(!multiline_quads.is_empty());
    assert_eq!(harness.multi()?.fill, INACTIVE);

    harness.focus(MULTI, AccessibilityAction::Focus);
    assert_eq!(harness.blocking_focus_target(), Some(id(MULTI)));
    assert_eq!(harness.single()?.selection, None);
    assert!(!harness.caret(false)?);
    assert_eq!(harness.edit(SINGLE)?, before);
    assert_eq!(harness.multi()?.fill, ACTIVE);

    harness.focus(SINGLE, AccessibilityAction::Focus);
    assert_eq!(harness.blocking_focus_target(), Some(id(SINGLE)));
    assert_eq!(harness.single()?.selection, Some(selected));
    assert_eq!(harness.single()?.selection_color, ACTIVE);
    assert_eq!(harness.edit(SINGLE)?, before);
    assert_eq!(harness.multi()?.selection, multiline_quads);
    assert_eq!(harness.multi()?.fill, INACTIVE);
    assert_eq!(harness.edit(MULTI)?, multiline_before);
    let work_after = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.counters());
    assert_eq!(work_after.shapes, work_before.shapes);
    assert_eq!(work_after.layout_writes, work_before.layout_writes);
    assert_eq!(work_after.measures, work_before.measures);
    Ok(())
}

#[test]
fn deactivation_keeps_input_ranges_greys_them_and_hides_the_caret() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    for (node, multiline) in [(SINGLE, false), (MULTI, true)] {
        harness.focus(node, AccessibilityAction::Focus);
        let before = harness.edit(node)?;
        let quads = if multiline {
            harness.multi()?.selection
        } else {
            harness.single()?.selection.into_iter().collect()
        };
        assert!(!quads.is_empty());
        let fill = |harness: &mut Harness| -> Result<Option<Hsla>, Box<dyn Error>> {
            let [_, single, multi] = harness.fills()?;
            Ok(if multiline { multi } else { single })
        };
        assert_eq!(fill(&mut harness)?, Some(ACTIVE));
        assert!(harness.caret(multiline)?);

        harness.cx.deactivate_window();
        harness.redraw();
        assert_eq!(fill(&mut harness)?, Some(INACTIVE));
        assert!(!harness.caret(multiline)?);
        let after = if multiline {
            harness.multi()?.selection
        } else {
            harness.single()?.selection.into_iter().collect()
        };
        assert_eq!(after, quads);
        assert_eq!(harness.edit(node)?, before);

        harness.cx.update(|window, _| window.activate_window());
        harness.redraw();
        assert_eq!(fill(&mut harness)?, Some(ACTIVE));
        assert!(harness.caret(multiline)?);
        assert_eq!(harness.edit(node)?, before);
    }
    // Collapsed ranges draw nothing, focused or not.
    harness.select_input(MULTI, 3, 3)?;
    harness.select_input(SINGLE, 4, 4)?;
    assert!(harness.multi()?.selection.is_empty());
    assert_eq!(harness.single()?.selection, None);
    harness.focus(MULTI, AccessibilityAction::Blur);
    assert!(harness.multi()?.selection.is_empty());
    assert_eq!(harness.single()?.selection, None);
    Ok(())
}

#[test]
fn a_window_opened_inactive_fills_inactive_until_its_first_activation() -> TestResult {
    // A test window opens inactive, as a window shown behind another app does.
    let mut harness = Harness::open(1.0, false)?;
    harness.select_input(SINGLE, 0, 6)?;
    harness.focus(SINGLE, AccessibilityAction::Focus);
    assert_eq!(harness.blocking_focus_target(), Some(id(SINGLE)));
    assert_eq!(harness.single()?.selection_color, INACTIVE);
    assert!(!harness.caret(false)?);
    harness.cx.update(|window, _| window.activate_window());
    harness.redraw();
    assert_eq!(harness.single()?.selection_color, ACTIVE);
    assert!(harness.caret(false)?);
    Ok(())
}

#[test]
fn every_path_multiplies_the_system_alpha_by_ancestor_opacity() -> TestResult {
    let mut harness = Harness::new(0.5)?;
    assert_eq!(
        harness.fills()?,
        [Some(opaque(ACTIVE, 0.5)), None, Some(opaque(INACTIVE, 0.5)),]
    );
    harness.focus(SINGLE, AccessibilityAction::Focus);
    assert_eq!(harness.fills()?[1], Some(opaque(ACTIVE, 0.5)));
    harness.focus(MULTI, AccessibilityAction::Focus);
    assert_eq!(harness.fills()?[2], Some(opaque(ACTIVE, 0.5)));
    // The translucent fallback keeps its own alpha under the same opacity.
    harness.platform.palette.set(SelectionColors::FALLBACK);
    harness.appearance_changed();
    let fallback = SelectionColors::FALLBACK.active;
    assert!((fallback.a - 0.35).abs() < f32::EPSILON);
    assert_eq!(
        harness.fills()?,
        [
            Some(opaque(fallback, 0.5)),
            None,
            Some(opaque(fallback, 0.5)),
        ]
    );
    Ok(())
}

#[test]
fn only_install_appearance_and_activation_read_the_platform() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    assert_eq!(harness.installed, 1);
    // Mounting, drawing, selecting, focusing and resizing read nothing.
    let base = harness.reads();
    harness.redraw();
    harness.select_input(SINGLE, 1, 3)?;
    harness.focus(SINGLE, AccessibilityAction::Focus);
    harness.focus(SINGLE, AccessibilityAction::Blur);
    harness.cx.simulate_resize(size(px(700.0), px(500.0)));
    harness.redraw();
    assert_eq!(harness.reads(), base);
    // Deactivation reads nothing; activation reads once.
    harness.cx.deactivate_window();
    harness.redraw();
    assert_eq!(harness.reads(), base);
    harness.cx.update(|window, _| window.activate_window());
    harness.redraw();
    assert_eq!(harness.reads(), base + 1);
    harness.appearance_changed();
    assert_eq!(harness.reads(), base + 2);
    // Closing releases the reader and stops every later refresh.
    let Harness {
        base: TestWindow { entity, mut cx, .. },
        platform,
        ..
    } = harness;
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    cx.cx.update(|cx| {
        assert!(entity.read(cx).selection_colors.is_none());
        cx.remove_global::<TestReader>();
    });
    assert_eq!(Rc::strong_count(&platform.palette), 1);
    assert_eq!(platform.reads.get(), base + 2);
    Ok(())
}

#[test]
fn redraw_appearance_change_notifies_and_draws_only_when_the_palette_changed() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    let shapes = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.counters().shapes);
    let geometry = (
        harness.text().0,
        harness.single()?.selection,
        harness.multi()?.selection,
    );
    let frames = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.frames());
    let before = harness.notifies.get();
    let reads = harness.reads();
    harness.appearance_changed();
    assert_eq!(harness.reads(), reads + 1);
    assert_eq!(harness.notifies.get(), before);
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.frames()),
        frames
    );

    let swapped = SelectionColors {
        active: INACTIVE,
        inactive: ACTIVE,
        ..SelectionColors::FALLBACK
    };
    harness.platform.palette.set(swapped);
    harness.appearance_changed();
    assert_eq!(harness.notifies.get(), before + 1);
    assert_eq!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.frames()),
        frames + 1
    );
    assert_eq!(harness.fills()?, [Some(INACTIVE), None, Some(ACTIVE)]);
    // Only colours changed: the same quads, and nothing reshaped.
    assert_eq!(
        (
            harness.text().0,
            harness.single()?.selection,
            harness.multi()?.selection
        ),
        geometry
    );
    let after = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.counters().shapes);
    assert_eq!(after, shapes);
    Ok(())
}

#[test]
fn activation_picks_up_a_palette_changed_while_inactive() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    harness.cx.deactivate_window();
    harness.redraw();
    let accent = Hsla {
        h: 0.8,
        s: 0.7,
        l: 0.4,
        a: 1.0,
    };
    harness.platform.palette.set(SelectionColors {
        active: accent,
        inactive: INACTIVE,
        ..SelectionColors::FALLBACK
    });
    harness.redraw();
    assert_eq!(harness.fills()?[0], Some(INACTIVE));
    harness.cx.update(|window, _| window.activate_window());
    harness.redraw();
    assert_eq!(harness.fills()?[0], Some(accent));
    Ok(())
}

#[test]
fn another_windows_close_keeps_refreshing_and_its_own_close_ends_it() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    // GPUI notifies every window-closed observer of every window's close.
    let mut other = harness.cx.cx.add_empty_window().clone();
    other.update(|window, _| window.remove_window());
    harness.cx.run_until_parked();
    harness
        .base
        .cx
        .update(|_, cx| assert!(harness.base.entity.read(cx).selection_colors.is_some()));
    // The activation subscription still re-resolves after the other window has gone.
    harness.cx.deactivate_window();
    harness.redraw();
    let base = harness.reads();
    let swapped = SelectionColors {
        active: INACTIVE,
        inactive: ACTIVE,
        ..SelectionColors::FALLBACK
    };
    harness.platform.palette.set(swapped);
    harness.cx.update(|window, _| window.activate_window());
    harness.redraw();
    assert_eq!(harness.reads(), base + 1);
    assert_eq!(harness.fills()?, [Some(INACTIVE), None, Some(ACTIVE)]);
    let Harness {
        base: TestWindow { entity, mut cx, .. },
        platform,
        ..
    } = harness;
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    cx.cx.update(|cx| {
        assert!(entity.read(cx).selection_colors.is_none());
        cx.remove_global::<TestReader>();
    });
    assert_eq!(Rc::strong_count(&platform.palette), 1);
    assert_eq!(platform.reads.get(), base + 1);
    Ok(())
}

#[test]
fn text_gesture_takes_active_emphasis_from_a_focused_input() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    harness.focus(SINGLE, AccessibilityAction::Focus);
    assert_eq!(
        harness.fills()?,
        [Some(INACTIVE), Some(ACTIVE), Some(INACTIVE)]
    );
    harness.select_text()?;
    assert_eq!(harness.blocking_focus_target(), None);
    // The input lost focus, so its single-line selection is no longer drawn.
    assert_eq!(harness.fills()?, [Some(ACTIVE), None, Some(INACTIVE)]);
    Ok(())
}

/// The sheet holds nothing that takes the focus, so no focus target tells the two apart.
#[test]
fn selected_text_is_inactive_behind_a_sheet_and_active_in_it() -> TestResult {
    const SHEET: u64 = 65_541;
    let mut harness = Harness::open(1.0, true)?;
    harness.select_text()?;
    assert_eq!(harness.text().1, Some(ACTIVE));
    harness.commit(vec![view(SHEET, sheet(true)), append(0, SHEET)])?;
    assert_eq!(harness.blocking_focus_target(), None);
    assert_eq!(harness.text().1, Some(INACTIVE));
    let show = |open| {
        patch(
            SHEET,
            PropsPatch {
                view: Patch::Set(Layer::Sheet(SheetLayer { open })).into(),
                ..PropsPatch::default()
            },
        )
    };
    harness.commit(vec![show(false)])?;
    assert_eq!(
        harness.text().1,
        Some(ACTIVE),
        "from the commit that closes it"
    );
    harness.commit(vec![show(true)])?;
    assert_eq!(harness.text().1, Some(INACTIVE));
    // The same Text in the sheet is the key responder there.
    harness.commit(vec![remove(FADED, OWNER), append(SHEET, OWNER)])?;
    harness.step(1000);
    harness.select_text()?;
    assert_eq!(harness.blocking_focus_target(), None);
    assert_eq!(harness.text().1, Some(ACTIVE));
    Ok(())
}

#[test]
fn redraw_activation_refreshes_changed_palette_without_input() -> TestResult {
    let mut harness = Harness::new(1.0)?;
    harness.cx.deactivate_window();
    harness.cx.run_until_parked();
    harness.platform.palette.set(SelectionColors {
        active: INACTIVE,
        inactive: ACTIVE,
        ..SelectionColors::FALLBACK
    });
    let before = harness
        .base
        .cx
        .update(|_, cx| harness.base.entity.read(cx).renderer.frames());
    harness.cx.update(|window, _| window.activate_window());
    harness.cx.run_until_parked();
    assert!(
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.frames())
            > before
    );
    // No focus target: the unfocused single-line input draws no selection.
    assert_eq!(harness.fills()?, [Some(INACTIVE), None, Some(ACTIVE)]);
    Ok(())
}
