//! Native gestures through the production mouse routing, with no JS participant.
use super::{fixtures::*, *};
use gpui::{MouseDownEvent, Point, VisualTestContext};
use std::ops::Range;
use tansy_core::{Patch, PropsPatch};

const OWNER: u64 = 65_536;
const RAW: u64 = 65_537;
const SPAN: u64 = 65_538;
const SECOND: u64 = 65_540;

struct Harness {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Harness {
    fn new(press: bool, span_press: bool, ancestor_press: bool) -> Result<Self, Box<dyn Error>> {
        let events = Rc::new(RefCell::new(Vec::new()));
        let recorded = events.clone();
        let mut app = TestAppContext::single();
        let (entity, cx) = app.add_active_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| recorded.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut harness = Self {
            entity,
            cx: cx.clone(),
            events,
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
            raw(65_539, "beta"),
            append(SPAN, 65_539),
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

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)
    }

    fn point(&mut self, node: u64, x: f32) -> Result<Point<gpui::Pixels>, Box<dyn Error>> {
        let bounds = self
            .cx
            .update(|_, cx| self.entity.read(cx).renderer.painted_bounds(id(node)))
            .ok_or("missing bounds")?;
        Ok(point(bounds.left() + px(x), bounds.top() + px(5.0)))
    }

    fn down(&mut self, position: Point<gpui::Pixels>, clicks: usize, shift: bool) {
        self.cx.simulate_event(MouseDownEvent {
            position,
            click_count: clicks,
            button: MouseButton::Left,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            first_mouse: false,
        });
    }

    fn drag(&mut self, position: Point<gpui::Pixels>, held: bool) {
        self.cx.simulate_mouse_move(
            position,
            held.then_some(MouseButton::Left),
            Modifiers::default(),
        );
    }

    fn selection(&mut self) -> Option<(NodeId, Range<usize>, String)> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.selected_text())
    }

    fn selected(&mut self) -> String {
        self.selection()
            .map(|(_, _, text)| text)
            .unwrap_or_default()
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
                .cx
                .update(|_, cx| harness.entity.read(cx).renderer.cursor());
            assert_eq!(cursor, tansy_core::Cursor::Default);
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
            harness.cx.update(|_, cx| {
                harness.entity.update(cx, |surface, _| {
                    surface.renderer.cancel_press(&surface.tree);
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
    use tansy_core::{
        Finite, Layer, ModalLayer, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
        PopoverNavigation, PopoverSide,
    };
    let mut harness = Harness::new(false, false, false)?;
    let snapshot = |harness: &mut Harness| {
        let update = harness.cx.update(|window, cx| {
            let surface = harness.entity.read(cx);
            surface.renderer.accessibility_update(
                &surface.tree,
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
    harness.down(point(px(600.0), px(400.0)), 1, false);
    assert_eq!(snapshot(&mut harness), before);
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
            .cx
            .update(|_, cx| harness.entity.read(cx).renderer.cursor())
    };
    assert_eq!(cursor(&mut harness), tansy_core::Cursor::Text);
    harness.commit(vec![Op::Patch {
        id: id(OWNER),
        props: PropsPatch {
            selectable: Patch::Reset,
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(cursor(&mut harness), tansy_core::Cursor::Default);
    harness.commit(vec![Op::Patch {
        id: id(OWNER),
        props: PropsPatch {
            selectable: Patch::Set(true),
            style: Patch::Set(
                Style {
                    cursor: Some(tansy_core::Cursor::Pointer),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(cursor(&mut harness), tansy_core::Cursor::Pointer);
    Ok(())
}

/// Whether `offset` is a grapheme boundary of `content`.
fn on_cluster_edge(content: &str, offset: usize) -> bool {
    tansy_core::editing::grapheme_range(content, tansy_core::editing::ByteOffset(offset)).is_empty()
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
        .cx
        .update(|_, cx| harness.entity.read(cx).renderer.painted_lines(id(OWNER)))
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
