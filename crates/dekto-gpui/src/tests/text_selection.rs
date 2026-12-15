//! Native gestures through the production mouse routing, with no JS participant.
use super::{
    fixtures::*,
    support::{TestWindow, test_window_harness},
    *,
};
use dekto_core::{Patch, PropsPatch};
use gpui::Point;
use std::ops::Range;

const OWNER: u64 = 65_536;
const RAW: u64 = 65_537;
const SPAN: u64 = 65_538;
const SPAN_RAW: u64 = 65_539;
const SECOND: u64 = 65_540;

struct Harness {
    base: TestWindow,
}

test_window_harness!(Harness);

impl Harness {
    fn new(press: bool, span_press: bool, ancestor_press: bool) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let mut harness = Self {
            base: TestWindow::open(&mut app),
        };
        harness.commit(vec![
            text(
                OWNER,
                Props {
                    selectable: true,
                    press,
                    ..Props::default()
                },
            ),
            raw(RAW, "alpha "),
            text(
                SPAN,
                Props {
                    press: span_press,
                    ..Props::default()
                },
            ),
            raw(SPAN_RAW, "beta"),
            append(SPAN, SPAN_RAW),
            append(OWNER, RAW),
            append(OWNER, SPAN),
            text(
                SECOND,
                Props {
                    selectable: true,
                    ..Props::default()
                },
            ),
            raw(65_541, "gamma\ndelta"),
            append(SECOND, 65_541),
            view(
                65_545,
                Props {
                    press: ancestor_press,
                    ..Props::default()
                },
            ),
            append(65_545, OWNER),
            append(65_545, SECOND),
            append(0, 65_545),
        ])?;
        Ok(harness)
    }

    fn point(&mut self, node: u64, x: f32) -> Result<Point<gpui::Pixels>, Box<dyn Error>> {
        let bounds = self.painted(node).ok_or("missing bounds")?;
        Ok(point(bounds.left() + px(x), bounds.top() + px(5.0)))
    }

    /// A primary-button press of `clicks` clicks at `position`, with Shift when `shift`.
    fn down(&mut self, position: Point<gpui::Pixels>, clicks: usize, shift: bool) {
        self.press_with(
            position,
            clicks,
            Modifiers {
                shift,
                ..Modifiers::default()
            },
            MouseButton::Left,
        );
    }

    /// [`TestWindow::drag`] when `held`, otherwise [`TestWindow::hover`].
    fn drag(&mut self, position: Point<gpui::Pixels>, held: bool) {
        if held {
            self.base.drag(position);
        } else {
            self.hover(position);
        }
    }

    fn selection(&mut self) -> Option<(NodeId, Range<usize>, String)> {
        self.read(|surface| surface.renderer.selected_text())
    }

    fn selected(&mut self) -> String {
        self.selection()
            .map(|(_, _, text)| text)
            .unwrap_or_default()
    }

    /// What Copy writes.
    fn copied(&mut self) -> Option<String> {
        self.read(|surface| surface.renderer.text_to_copy().map(str::to_owned))
    }

    /// The selection quads the latest frame drew under `OWNER`.
    fn drawn(&mut self) -> Vec<Bounds<gpui::Pixels>> {
        self.read(|surface| surface.renderer.painted_lines(id(OWNER)))
            .and_then(|lines| lines.selection)
            .map(|selection| selection.rects)
            .unwrap_or_default()
    }

    /// Where byte `offset` of `OWNER`'s first row is drawn.
    fn glyph(&mut self, offset: usize) -> Result<Point<gpui::Pixels>, Box<dyn Error>> {
        let line = self
            .read(|surface| surface.renderer.painted_lines(id(OWNER)))
            .ok_or("the owner was not painted")?;
        let layout = &line.lines.first().ok_or("no line")?.unwrapped_layout;
        let x = f32::from(layout.x_for_index(offset));
        self.point(OWNER, x)
    }

    /// Applies `ops` and moves the held drag to `position` before a frame is drawn.
    fn commit_then_drag(&mut self, ops: Vec<Op>, position: Point<gpui::Pixels>) -> TestResult {
        self.handler(|surface, _, cx| {
            surface.apply(batch(ops), cx)?;
            surface.lease(cx, |renderer, core, _| {
                renderer.drag_text(&core.tree, position, true);
            });
            Ok::<(), dekto_core::ApplyError>(())
        })?;
        self.cx.run_until_parked();
        Ok(())
    }
}

fn append_text(node: u64, text: &str) -> Op {
    Op::AppendText {
        id: id(node),
        text: text.into(),
    }
}

fn set_text(node: u64, text: &str) -> Op {
    Op::Text {
        id: id(node),
        text: text.into(),
    }
}

#[test]
fn drag_across_spans_units_and_shift_stay_native() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let start = harness.point(OWNER, 0.0)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(start, 1, false);
    harness.drag(end, true);
    assert_eq!(harness.selected(), "alpha beta");
    harness.down(start, 2, false);
    assert_eq!(harness.selected(), "alpha");
    harness.drag(end, true);
    assert_eq!(harness.selected(), "alpha beta");
    harness.drag(start, true);
    assert_eq!(harness.selected(), "alpha");
    harness.down(end, 1, true);
    assert_eq!(harness.selected(), "alpha beta");
    let other = harness.point(SECOND, 0.0)?;
    harness.down(other, 1, true);
    assert_eq!(
        harness.selection().map(|(owner, range, _)| (owner, range)),
        Some((id(SECOND), 0..0))
    );
    harness.down(other, 3, false);
    assert_eq!(harness.selected(), "gamma\n");
    harness.down(other, usize::MAX, false);
    assert_eq!(harness.selected(), "gamma\n");
    harness.down(other, 0, false);
    assert_eq!(harness.selected(), "");
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn word_and_paragraph_drag_keep_origin_in_both_directions() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let start = harness.point(OWNER, 0.0)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(end, 2, false);
    assert_eq!(harness.selected(), "beta");
    harness.drag(start, true);
    assert_eq!(harness.selected(), "alpha beta");
    harness.drag(end, true);
    assert_eq!(harness.selected(), "beta");
    let first = harness.point(SECOND, 0.0)?;
    let below = point(first.x, first.y + px(400.0));
    harness.down(below, 1, false); // Outside any paragraph clears.
    assert!(harness.selection().is_none());
    harness.down(first, 3, false);
    harness.drag(below, true);
    assert_eq!(harness.selected(), "gamma\ndelta");
    harness.drag(first, true);
    assert_eq!(harness.selected(), "gamma\n");
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn press_wins_for_span_owner_and_ancestor_and_cursor() -> TestResult {
    for (own, span, ancestor) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut harness = Harness::new(own, span, ancestor)?;
        let position = harness.point(OWNER, if span { 65.0 } else { 1.0 })?;
        harness.drag(position, false);
        if ancestor {
            let cursor = harness
                .base
                .cx
                .update(|_, cx| harness.base.entity.read(cx).renderer.cursor());
            assert_eq!(cursor, dekto_core::Cursor::Default);
        }
        harness.down(position, 2, false);
        assert!(harness.selection().is_none());
        harness
            .cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
        assert!(
            harness
                .events
                .borrow()
                .iter()
                .any(|event| matches!(event.kind, EventKind::Press))
        );
    }
    Ok(())
}

#[test]
fn secondary_control_keep_primary_outside_clears_and_missing_release_ends_drag() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let start = harness.point(OWNER, 0.0)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(start, 2, false);
    for (button, control) in [(MouseButton::Right, false), (MouseButton::Left, true)] {
        harness.cx.simulate_mouse_down(
            start,
            button,
            Modifiers {
                control,
                ..Modifiers::default()
            },
        );
        assert_eq!(harness.selected(), "alpha");
    }
    harness.drag(end, false);
    harness.drag(end, true);
    assert_eq!(harness.selected(), "alpha");
    harness.down(point(px(600.0), px(400.0)), 1, false);
    assert!(harness.selection().is_none());
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn owner_loss_and_content_change_clear_while_restyle_keeps() -> TestResult {
    let mutations = [
        vec![Op::Patch {
            id: id(OWNER),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
        vec![Op::Patch {
            id: id(OWNER),
            props: PropsPatch {
                selectable: Patch::Reset,
                ..PropsPatch::default()
            },
        }],
        vec![Op::Text {
            id: id(RAW),
            text: "replaced".into(),
        }],
        vec![Op::Remove {
            parent: id(65_545),
            child: id(OWNER),
        }],
        vec![
            Op::Remove {
                parent: id(65_545),
                child: id(OWNER),
            },
            append(SECOND, OWNER),
        ],
        vec![
            Op::Remove {
                parent: id(65_545),
                child: id(OWNER),
            },
            Op::Destroy { id: id(OWNER) },
        ],
    ];
    for ops in mutations {
        let mut harness = Harness::new(false, false, false)?;
        let start = harness.point(OWNER, 0.0)?;
        let end = harness.point(OWNER, 400.0)?;
        harness.down(start, 2, false);
        harness.commit(ops)?;
        assert!(harness.selection().is_none());
        harness.drag(end, true);
        assert!(harness.selection().is_none());
        assert!(harness.events.borrow().is_empty());
    }
    let mut harness = Harness::new(false, false, false)?;
    let start = harness.point(OWNER, 0.0)?;
    harness.down(start, 2, false);
    harness.commit(vec![Op::Patch {
        id: id(OWNER),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    font_size: Some(NonNegative::new(22.0)?),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(harness.selected(), "alpha");
    Ok(())
}

/// `OWNER` shows "alpha " and, in a nested Text, "beta".
#[test]
fn a_change_after_the_selection_keeps_it_and_what_copy_writes() -> TestResult {
    let added_child = || {
        vec![
            text(65_600, Props::default()),
            raw(65_601, " gamma"),
            append(65_600, 65_601),
            append(OWNER, 65_600),
        ]
    };
    // (selected bytes, the change)
    let cases = [
        // In the same raw string, in a later child, and as a new last child.
        (2..5, vec![set_text(RAW, "alpha one ")]),
        (2..5, vec![set_text(SPAN_RAW, "beta and more")]),
        (2..5, added_child()),
        // A piece that a streamed text gets at its end, also right after the selection.
        (2..5, vec![append_text(SPAN_RAW, " and more")]),
        (2..10, vec![append_text(SPAN_RAW, " and more")]),
        // The end of the selection is the end of the text.
        (0..10, vec![set_text(SPAN_RAW, "beta and more")]),
        (8..10, added_child()),
        // The rest is replaced, shorter or gone, up to exactly the selection's end.
        (
            0..5,
            vec![set_text(RAW, "alphabet"), set_text(SPAN_RAW, "")],
        ),
        (0..8, vec![set_text(SPAN_RAW, "be")]),
        (
            0..6,
            vec![Op::Patch {
                id: id(SPAN),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }],
        ),
    ];
    for (range, ops) in cases {
        let mut harness = Harness::new(false, false, false)?;
        let start = harness.glyph(range.start)?;
        let end = harness.glyph(range.end)?;
        harness.down(start, 1, false);
        harness.drag(end, true);
        let before = harness.selection();
        assert_eq!(
            before.as_ref().map(|(_, selected, _)| selected),
            Some(&range)
        );
        let drawn = harness.drawn();
        assert_eq!(drawn.len(), 1);
        harness.commit(ops.clone())?;
        assert_eq!(harness.selection(), before, "{ops:?}");
        assert_eq!(harness.copied(), before.map(|(_, _, text)| text), "{ops:?}");
        assert_eq!(harness.drawn(), drawn, "{ops:?}");
        assert!(harness.events.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn a_change_up_to_the_selections_end_clears_it() -> TestResult {
    let changes = [
        // Inserted before it, changed in it, and cut inside it.
        vec![set_text(RAW, "x alpha ")],
        vec![set_text(RAW, "alPha ")],
        vec![set_text(RAW, "alp"), set_text(SPAN_RAW, "")],
        vec![Op::Patch {
            id: id(SPAN),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
        vec![
            raw(65_600, "x"),
            Op::Insert {
                parent: id(OWNER),
                child: id(65_600),
                before: id(RAW),
            },
        ],
    ];
    for ops in changes {
        let mut harness = Harness::new(false, false, false)?;
        let start = harness.glyph(2)?;
        let end = harness.glyph(7)?;
        harness.down(start, 1, false);
        harness.drag(end, true);
        assert_eq!(harness.selected(), "pha b");
        harness.commit(ops.clone())?;
        assert_eq!(harness.selection(), None, "{ops:?}");
        assert_eq!(harness.copied(), None);
        assert_eq!(harness.drawn(), []);
        harness.drag(start, true);
        assert_eq!(harness.selection(), None);
    }
    Ok(())
}

#[test]
fn a_held_drag_keeps_its_anchor_and_unit_while_the_text_grows() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let start = harness.glyph(2)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(start, 1, false);
    harness.drag(end, true);
    assert_eq!(harness.selected(), "pha beta");
    harness.commit(vec![set_text(SPAN_RAW, "beta two")])?;
    // A still pointer selects nothing more; the next move reaches the new text.
    assert_eq!(harness.selected(), "pha beta");
    harness.drag(end, true);
    assert_eq!(harness.selected(), "pha beta two");
    // The anchor can be the end of the range.
    let first = harness.point(OWNER, 0.0)?;
    harness.drag(first, true);
    assert_eq!(harness.selected(), "al");
    harness.commit(vec![set_text(SPAN_RAW, "beta two three")])?;
    harness.drag(end, true);
    assert_eq!(harness.selected(), "pha beta two three");

    // A word drag still grows by whole words of the new text, from its first word.
    let word = harness.glyph(7)?;
    harness.down(word, 2, false);
    assert_eq!(harness.selected(), "beta");
    harness.commit(vec![set_text(SPAN_RAW, "beta two three four")])?;
    assert_eq!(harness.selected(), "beta");
    harness.drag(end, true);
    assert_eq!(harness.selected(), "beta two three four");
    harness.drag(first, true);
    assert_eq!(harness.selected(), "alpha beta");

    // Select All afterwards takes the text as it is now.
    harness.update(|renderer, _| assert!(renderer.select_all_text()));
    assert_eq!(harness.selected(), "alpha beta two three four");
    Ok(())
}

/// The pointer is then read against the frame on screen, which shows the old text.
#[test]
fn a_drag_between_a_commit_and_its_frame_stays_inside_the_new_text() -> TestResult {
    let cases = [
        // The old end is an ordinary boundary of grown text.
        ("beta two", 10, "alpha beta"),
        // The text is now shorter than the boundary under the pointer.
        ("b", 10, "alpha b"),
        ("", 10, "alpha "),
        // The boundary under the pointer is now inside a scalar, or inside a cluster.
        ("be😀", 9, "alpha be"),
        ("bet\u{301}a", 9, "alpha bet\u{301}"),
    ];
    for (changed, under, expected) in cases {
        let mut harness = Harness::new(false, false, false)?;
        let start = harness.point(OWNER, 0.0)?;
        let kept = harness.glyph(5)?;
        let target = harness.glyph(under)?;
        harness.down(start, 1, false);
        harness.drag(kept, true);
        harness.commit_then_drag(vec![set_text(SPAN_RAW, changed)], target)?;
        assert_eq!(harness.selected(), expected, "{changed:?}");
        assert_eq!(harness.copied().as_deref(), Some(expected));
    }
    Ok(())
}

/// Text that joins the selected end is drawn in that end's glyph.
#[test]
fn added_text_that_joins_the_last_selected_cluster_is_selected_with_it() -> TestResult {
    let family = "👩\u{200d}👩";
    let cases = [
        ("bete", "bete\u{301}s", "bete\u{301}"),
        ("👩", family, family),
        ("🇯", "🇯🇵🇯", "🇯🇵"),
        ("a\r", "a\r\nb", "a\r\n"),
    ];
    for (shown, grown, expected) in cases {
        for backwards in [false, true] {
            let mut harness = Harness::new(false, false, false)?;
            harness.commit(vec![set_text(RAW, "x"), set_text(SPAN_RAW, shown)])?;
            let start = harness.glyph(1)?;
            let end = harness.point(OWNER, 400.0)?;
            let (press, rest) = if backwards {
                (end, start)
            } else {
                (start, end)
            };
            harness.down(press, 1, false);
            harness.drag(rest, true);
            assert_eq!(harness.selected(), shown, "{shown:?}");
            harness.commit(vec![set_text(SPAN_RAW, grown)])?;
            assert_eq!(harness.selected(), expected, "{shown:?}");
            assert_eq!(harness.copied().as_deref(), Some(expected));
            assert_eq!(harness.drawn().len(), expected.lines().count());
        }
    }
    Ok(())
}

#[test]
fn cancel_press_and_release_keep_selection_but_end_drag() -> TestResult {
    for cancel in [0, 1, 2] {
        let mut harness = Harness::new(false, false, false)?;
        let start = harness.point(OWNER, 0.0)?;
        let end = harness.point(OWNER, 400.0)?;
        harness.cx.update(|window, _| window.activate_window());
        harness.down(start, 2, false);
        if cancel == 2 {
            harness.cx.deactivate_window();
        } else if cancel == 1 {
            harness.base.cx.update(|_, cx| {
                harness.base.entity.update(cx, |surface, cx| {
                    surface.renderer.cancel_press(surface.tree(cx));
                });
            });
        } else {
            harness
                .cx
                .simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
        }
        harness.drag(end, true);
        assert_eq!(harness.selected(), "alpha");
        assert!(harness.events.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn modal_and_menu_occlude_selection_and_ax_consumer_is_unchanged() -> TestResult {
    use dekto_core::{
        Finite, Layer, ModalLayer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
        PopoverNavigation, PopoverSide,
    };
    let mut harness = Harness::new(false, false, false)?;
    let snapshot = |harness: &mut Harness| {
        let update = harness.base.cx.update(|window, cx| {
            let surface = harness.base.entity.read(cx);
            surface.renderer.accessibility_update(
                surface.tree(cx),
                Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                window.scale_factor(),
            )
        });
        let consumer = accesskit_consumer::Tree::new(update, true);
        [0, 65_545, OWNER, SECOND].map(|node| {
            consumer
                .state()
                .node_by_tree_local_id(gpui::accesskit::NodeId(node), gpui::accesskit::TreeId::ROOT)
                .map(|node| format!("{:?}", node.data()))
        })
    };
    let before = snapshot(&mut harness);
    let start = harness.point(OWNER, 0.0)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(start, 2, false);
    assert_eq!(snapshot(&mut harness), before);
    harness.drag(end, true);
    assert_eq!(snapshot(&mut harness), before);
    harness
        .cx
        .simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(snapshot(&mut harness), before);
    // Text added after a kept selection is published as without one: a screen reader
    // is told the text, never a selection that could disagree with it.
    let mut unselected = Harness::new(false, false, false)?;
    for window in [&mut harness, &mut unselected] {
        window.commit(vec![set_text(SPAN_RAW, "beta two")])?;
    }
    assert_eq!(harness.selected(), "alpha beta");
    let grown = snapshot(&mut harness);
    assert_eq!(grown, snapshot(&mut unselected));
    assert_ne!(grown, before);
    harness.down(point(px(600.0), px(400.0)), 1, false);
    assert_eq!(snapshot(&mut harness), grown);
    for layer in [
        Layer::Modal(ModalLayer {
            open: true,
            ..ModalLayer::default()
        }),
        Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Point([Finite::new(300.0)?, Finite::new(300.0)?]),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Menu,
            initial_focus: PopoverInitialFocus::First,
        }),
    ] {
        let mut harness = Harness::new(false, false, false)?;
        let start = harness.point(OWNER, 0.0)?;
        harness.commit(vec![
            view(
                65_546,
                Props {
                    view: layer.into(),
                    ..Props::default()
                },
            ),
            append(0, 65_546),
        ])?;
        harness.down(start, 2, false);
        assert!(harness.selection().is_none());
    }
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn empty_unicode_nonfinite_and_ancestor_visibility_are_safe() -> TestResult {
    for content in ["", "\n\n", "a\u{301} 👩‍👩‍👧‍👦 猫 مرحبا"] {
        let mut harness = Harness::new(false, false, false)?;
        harness.commit(vec![Op::Text {
            id: id(RAW),
            text: content.into(),
        }])?;
        let start = harness.point(OWNER, 0.0)?;
        let end = point(start.x + px(400.0), start.y + px(400.0));
        harness.down(start, 1, false);
        harness.drag(end, true);
        assert_eq!(harness.selected(), format!("{content}beta"));
        let before = harness.selection();
        for coordinate in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            harness.drag(point(px(coordinate), px(5.0)), true);
            assert_eq!(harness.selection(), before);
        }
        harness.commit(vec![Op::Patch {
            id: id(65_545),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }])?;
        assert!(harness.selection().is_none());
        harness.drag(end, true);
        assert!(harness.selection().is_none());
        assert!(harness.events.borrow().is_empty());
    }
    Ok(())
}

#[test]
fn selectable_cursor_tracks_reset_and_explicit_cursor_wins() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let position = harness.point(OWNER, 1.0)?;
    harness.drag(position, false);
    let cursor = |harness: &mut Harness| {
        harness
            .base
            .cx
            .update(|_, cx| harness.base.entity.read(cx).renderer.cursor())
    };
    assert_eq!(cursor(&mut harness), dekto_core::Cursor::Text);
    harness.commit(vec![Op::Patch {
        id: id(OWNER),
        props: PropsPatch {
            selectable: Patch::Reset,
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(cursor(&mut harness), dekto_core::Cursor::Default);
    harness.commit(vec![Op::Patch {
        id: id(OWNER),
        props: PropsPatch {
            selectable: Patch::Set(true),
            style: Patch::Set(
                Style {
                    cursor: Some(dekto_core::Cursor::Pointer),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(cursor(&mut harness), dekto_core::Cursor::Pointer);
    Ok(())
}

/// Whether `offset` is a grapheme boundary of `content`.
fn on_cluster_edge(content: &str, offset: usize) -> bool {
    dekto_core::editing::grapheme_range(content, dekto_core::editing::ByteOffset(offset)).is_empty()
}

#[test]
fn crlf_drags_words_and_select_all_keep_content_cluster_edges() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    harness.commit(vec![Op::Text {
        id: id(RAW),
        text: "a\r\nb".into(),
    }])?;
    let content = "a\r\nbbeta";
    let start = harness.point(OWNER, 0.0)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(start, 1, false);
    harness.drag(end, true);
    let (_, range, _) = harness.selection().ok_or("missing selection")?;
    assert_eq!(range, 0..1);
    harness.down(end, 2, false);
    let (_, range, text) = harness.selection().ok_or("missing selection")?;
    assert!(on_cluster_edge(content, range.start) && on_cluster_edge(content, range.end));
    assert_eq!(text, "\r\n");
    harness.down(start, 1, false);
    harness.down(end, 1, true);
    assert_eq!(harness.selected(), "a");
    let below = point(end.x, end.y + px(20.0));
    harness.drag(below, true);
    assert_eq!(harness.selected(), "a\r\nbbeta");
    Ok(())
}

#[test]
fn shift_click_after_a_word_drags_from_the_kept_anchor() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let start = harness.point(OWNER, 0.0)?;
    let end = harness.point(OWNER, 400.0)?;
    harness.down(end, 2, false);
    assert_eq!(harness.selected(), "beta");
    harness.down(start, 1, true);
    assert_eq!(harness.selected(), "alpha ");
    harness.drag(start, true);
    assert_eq!(harness.selected(), "alpha ");
    harness.drag(end, true);
    assert_eq!(harness.selected(), "beta");
    // The same for a paragraph unit, in the second paragraph.
    let first = harness.point(SECOND, 0.0)?;
    let below = point(first.x, first.y + px(20.0));
    harness.down(below, 3, false);
    assert_eq!(harness.selected(), "delta");
    harness.down(first, 1, true);
    assert_eq!(harness.selected(), "gamma\n");
    harness.drag(first, true);
    assert_eq!(harness.selected(), "gamma\n");
    assert!(harness.events.borrow().is_empty());
    Ok(())
}

#[test]
fn double_click_selects_the_word_under_the_pointer() -> TestResult {
    let mut harness = Harness::new(false, false, false)?;
    let painted = harness
        .base
        .cx
        .update(|_, cx| {
            harness
                .base
                .entity
                .read(cx)
                .renderer
                .painted_lines(id(OWNER))
        })
        .ok_or("missing painted lines")?;
    let line = painted.lines.first().ok_or("missing line")?;
    let x = |index: usize| painted.bounds.left() + line.unwrapped_layout.x_for_index(index);
    let at = |from: gpui::Pixels, to: gpui::Pixels, fraction: f32| {
        point(
            from + (to - from) * fraction,
            painted.bounds.top() + px(5.0),
        )
    };
    // Either half of the last letter of "alpha" selects "alpha".
    for fraction in [0.25, 0.75, 0.95] {
        harness.down(at(x(4), x(5), fraction), 2, false);
        assert_eq!(harness.selected(), "alpha", "fraction {fraction}");
    }
    // Either half of the space selects the space; the first letter of "beta" selects it.
    for fraction in [0.1, 0.9] {
        harness.down(at(x(5), x(6), fraction), 2, false);
        assert_eq!(harness.selected(), " ", "fraction {fraction}");
    }
    harness.down(at(x(6), x(7), 0.2), 2, false);
    assert_eq!(harness.selected(), "beta");
    // Character presses still go to the nearest boundary.
    harness.down(at(x(4), x(5), 0.75), 1, false);
    assert_eq!(harness.selection().map(|(_, range, _)| range), Some(5..5));
    assert!(harness.events.borrow().is_empty());
    Ok(())
}
