//! File drags from other apps through the production element and host div: GPUI's
//! translation of `FileDropEvent` into pointer input, drop-target resolution against
//! the latest frame's regions, the `drop_style` overlay, hover suppression, the native
//! policy grant, and the frames and work a drag costs. The payload is DND-F3's.
use super::{fixtures::*, *};
use crate::retained::Counters;
use gpui::{ExternalPaths, FileDropEvent, Hsla, Pixels, Point, VisualTestContext};
use std::time::Duration;
use tansy_core::{
    Accessibility, AccessibilityText, Color, Cursor, Drop as DropDeclaration, Edges, Layer,
    ModalLayer, Overlay, Patch, PropsPatch, SliderProps, ViewDeclarations, ViewPatch,
};

type View = gpui::Entity<Surface>;

const OUTER: u64 = 65_536;
const INNER: u64 = 65_537;
const LEAF: u64 = 65_538;
const PLAIN: u64 = 65_539;
const BARE: u64 = 65_540;
const LAYER: u64 = 65_541;
const ITEM: u64 = 65_542;
const SLIDER: u64 = 65_543;

const BASE: Color = rgb(240, 240, 240);
const HOVER: Color = rgb(255, 214, 102);
const OUTER_DROP: Color = rgb(10, 132, 255);
const INNER_DROP: Color = rgb(52, 199, 89);
const BARE_DROP: Color = rgb(175, 82, 222);
const RECOLOURED: Color = rgb(255, 59, 48);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

fn background(colour: Color) -> Style {
    Style {
        background: Some(colour),
        ..Style::default()
    }
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap_or_else(|error| unreachable!("test number: {error}"))
}

/// A View that declares `drop: {files: true}` with `drop_style` filling `colour`.
fn target(style: Style, colour: Color) -> Props {
    Props {
        style: style.into(),
        view: ViewDeclarations {
            drop: Some(DropDeclaration { files: true }),
            drop_style: Overlay::new(background(colour)),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

/// A 300 × 200 drop target padded by 20 holding a 200 × 100 drop target with a hover
/// overlay, a pointer cursor and a tooltip, which holds a pressable 50 × 50 leaf.
/// Below them a plain 100 × 50 box and a 100 × 50 drop target with no other interest.
fn page() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut inner = target(
        Style {
            background: Some(BASE),
            cursor: Some(Cursor::Pointer),
            ..sized(200.0, 100.0)
        },
        INNER_DROP,
    );
    inner.hover_style = Overlay::new(background(HOVER));
    inner.accessibility = Some(Box::new(Accessibility {
        tooltip: AccessibilityText::new("Drop here".to_owned())?,
        ..Accessibility::default()
    }));
    Ok(vec![
        view(
            OUTER,
            target(
                Style {
                    background: Some(BASE),
                    padding: Some(Edges::from([number(20.0); 4])),
                    shrink: Some(number(0.0)),
                    ..sized(300.0, 200.0)
                },
                OUTER_DROP,
            ),
        ),
        view(INNER, inner),
        view(LEAF, pressable(sized(50.0, 50.0))),
        view(PLAIN, styled(sized(100.0, 50.0))),
        view(
            BARE,
            target(
                Style {
                    background: Some(BASE),
                    ..sized(100.0, 50.0)
                },
                BARE_DROP,
            ),
        ),
        append(INNER, LEAF),
        append(OUTER, INNER),
        append(0, OUTER),
        append(0, PLAIN),
        append(0, BARE),
    ])
}

struct Window {
    view: View,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Window {
    fn open(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let mut app = TestAppContext::single();
        let window = app.open_active_window(size(px(640.0), px(480.0)), move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let view = window
            .root(&mut app)
            .unwrap_or_else(|_| unreachable!("new test window has a root"));
        let mut cx = VisualTestContext::from_window(window.into(), &app);
        commit(&mut cx, &view, ops)?;
        events.borrow_mut().clear();
        Ok(Self { view, cx, events })
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.view, ops)
    }

    fn patch(&mut self, node: u64, props: PropsPatch) -> Result<(), tansy_core::ApplyError> {
        self.commit(vec![Op::Patch {
            id: id(node),
            props,
        }])
    }

    /// A point `(x, y)` points inside `node`'s painted box.
    fn at(&mut self, node: u64, x: f32, y: f32) -> Result<Point<Pixels>, Box<dyn Error>> {
        let bounds = painted(&mut self.cx, &self.view, id(node))
            .ok_or_else(|| format!("node {node} was not painted"))?;
        Ok(bounds.origin + point(px(x), px(y)))
    }

    fn enter(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(FileDropEvent::Entered {
            position,
            paths: ExternalPaths::default(),
        });
    }

    fn drag_to(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(FileDropEvent::Pending { position });
    }

    fn submit(&mut self, position: Point<Pixels>) {
        self.cx.simulate_event(FileDropEvent::Submit { position });
    }

    fn exit(&mut self) {
        self.cx.simulate_event(FileDropEvent::Exited);
    }

    fn end(&mut self) {
        self.cx.simulate_event(FileDropEvent::Ended);
    }

    fn move_to(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, None, Modifiers::default());
    }

    fn click(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    }

    fn advance(&mut self, milliseconds: u64) {
        self.cx
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while self.cx.background_executor.tick() {}
        self.cx.run_until_parked();
    }

    fn read<T>(&mut self, read: impl FnOnce(&Surface) -> T) -> T {
        self.cx.update(|_, cx| read(self.view.read(cx)))
    }

    fn target(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.drop_target())
    }

    fn dragging(&mut self) -> bool {
        self.read(|surface| surface.renderer.file_dragging())
    }

    fn hovered(&mut self) -> Vec<NodeId> {
        self.read(|surface| surface.renderer.hovered())
    }

    fn cursor(&mut self) -> Cursor {
        self.read(|surface| surface.renderer.cursor())
    }

    fn tooltip(&mut self) -> Option<NodeId> {
        self.read(|surface| surface.renderer.shown_tooltip().map(|(owner, _)| owner))
    }

    fn frames(&mut self) -> u64 {
        self.read(|surface| surface.renderer.frames())
    }

    fn counters(&mut self) -> Counters {
        self.read(|surface| surface.renderer.counters())
    }

    fn take(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.borrow_mut())
    }

    /// Solid fill of `node`'s background quad in the latest frame.
    fn fill(&mut self, node: u64) -> Option<Hsla> {
        let bounds = painted(&mut self.cx, &self.view, id(node))?;
        self.cx.update(|window, _| {
            let scaled = bounds.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == scaled && quad.border_widths == gpui::Edges::default())
                .and_then(|quad| quad.background.as_solid())
        })
    }
}

fn hsla(colour: Color) -> Hsla {
    crate::style::color(colour)
}

#[test]
fn the_target_is_the_nearest_declaring_ancestor_of_the_topmost_region() -> TestResult {
    let mut window = Window::open(page()?)?;
    // Over the pressable leaf, the nearest declaring ancestor is the inner target, and
    // only it takes its overlay: the outer target keeps its base fill.
    let leaf = window.at(LEAF, 10.0, 10.0)?;
    window.enter(leaf);
    assert!(window.dragging());
    assert_eq!(window.target(), Some(id(INNER)));
    assert_eq!(window.fill(INNER), Some(hsla(INNER_DROP)));
    assert_eq!(window.fill(OUTER), Some(hsla(BASE)));
    // In the outer target's padding the overlay moves to it.
    let padding = window.at(OUTER, 5.0, 5.0)?;
    window.drag_to(padding);
    assert_eq!(window.target(), Some(id(OUTER)));
    assert_eq!(window.fill(OUTER), Some(hsla(OUTER_DROP)));
    assert_eq!(window.fill(INNER), Some(hsla(BASE)));
    // A box that declares nothing resolves no target; with no ancestor target the
    // overlay is off everywhere.
    let plain = window.at(PLAIN, 10.0, 10.0)?;
    window.drag_to(plain);
    assert_eq!(window.target(), None);
    assert_eq!(window.fill(OUTER), Some(hsla(BASE)));
    // A target with no press, hover, cursor or tooltip still has a region to resolve to.
    let bare = window.at(BARE, 10.0, 10.0)?;
    window.drag_to(bare);
    assert_eq!(window.target(), Some(id(BARE)));
    assert_eq!(window.fill(BARE), Some(hsla(BARE_DROP)));
    Ok(())
}

#[test]
fn a_modal_hides_targets_behind_it_and_offers_its_own() -> TestResult {
    let mut window = Window::open(page()?)?;
    window.commit(vec![
        view(
            LAYER,
            Props {
                view: Layer::Modal(ModalLayer::default()).into(),
                ..Props::default()
            },
        ),
        view(
            ITEM,
            target(
                Style {
                    background: Some(BASE),
                    ..sized(40.0, 40.0)
                },
                INNER_DROP,
            ),
        ),
        append(LAYER, ITEM),
        append(0, LAYER),
    ])?;
    // The inner target lies behind the modal, outside its item.
    let behind = window.at(INNER, 150.0, 80.0)?;
    let item = window.at(ITEM, 10.0, 10.0)?;
    window.enter(behind);
    assert!(window.dragging());
    assert_eq!(window.target(), None);
    assert_eq!(window.fill(INNER), Some(hsla(BASE)));
    window.drag_to(item);
    assert_eq!(window.target(), Some(id(ITEM)));
    assert_eq!(window.fill(ITEM), Some(hsla(INNER_DROP)));
    Ok(())
}

#[test]
fn the_overlay_ends_with_the_target_on_exit_on_end_and_on_the_drop() -> TestResult {
    let mut window = Window::open(page()?)?;
    let leaf = window.at(LEAF, 10.0, 10.0)?;
    for finish in ["exit", "end", "drop"] {
        window.enter(leaf);
        assert_eq!(window.fill(INNER), Some(hsla(INNER_DROP)), "{finish}");
        match finish {
            "exit" => window.exit(),
            "end" => window.end(),
            _ => window.submit(leaf),
        }
        assert!(!window.dragging(), "{finish}");
        assert_eq!(window.target(), None, "{finish}");
        if finish == "exit" {
            assert_eq!(window.fill(INNER), Some(hsla(BASE)));
            assert!(window.hovered().is_empty());
            assert_eq!(window.cursor(), Cursor::Default);
        } else {
            // Only an in-window ending restores hover at the still pointer.
            assert_eq!(window.fill(INNER), Some(hsla(HOVER)), "{finish}");
            assert_eq!(window.hovered(), [id(0), id(OUTER), id(INNER), id(LEAF)]);
        }
        let events = window.take();
        if finish == "drop" {
            assert!(matches!(
                events.as_slice(),
                [Event {
                    kind: EventKind::DropFiles(_),
                    ..
                }]
            ));
        } else {
            assert!(events.is_empty(), "{finish}");
        }
    }
    // After the session a click presses again.
    window.click(leaf);
    assert_eq!(
        window
            .take()
            .into_iter()
            .filter(|event| matches!(event.kind, EventKind::Press))
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        [id(LEAF)]
    );
    Ok(())
}

#[test]
fn hover_the_cursor_and_tooltips_stay_off_during_a_file_drag() -> TestResult {
    let mut window = Window::open(page()?)?;
    let over = window.at(INNER, 150.0, 80.0)?;
    window.move_to(over);
    window.advance(600);
    assert_eq!(window.hovered(), [id(0), id(OUTER), id(INNER)]);
    assert_eq!(window.cursor(), Cursor::Pointer);
    assert_eq!(window.tooltip(), Some(id(INNER)));
    assert_eq!(window.fill(INNER), Some(hsla(HOVER)));
    // The drag turns hover, the cursor and the shown tooltip off at once; the drop
    // overlay replaces the hover overlay.
    window.enter(over);
    assert!(window.hovered().is_empty());
    assert_eq!(window.cursor(), Cursor::Default);
    assert_eq!(window.tooltip(), None);
    assert_eq!(window.fill(INNER), Some(hsla(INNER_DROP)));
    // Moving and waiting over the owner shows no tooltip and hovers nothing.
    let elsewhere = window.at(INNER, 160.0, 70.0)?;
    window.drag_to(elsewhere);
    window.advance(1_000);
    assert!(window.hovered().is_empty());
    assert_eq!(window.cursor(), Cursor::Default);
    assert_eq!(window.tooltip(), None);
    // A frame during the drag, as a commit draws, does not resolve hover either.
    window.patch(PLAIN, PropsPatch::default())?;
    window.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    assert!(window.hovered().is_empty());
    window.exit();
    window.move_to(over);
    assert_eq!(window.hovered(), [id(0), id(OUTER), id(INNER)]);
    assert_eq!(window.cursor(), Cursor::Pointer);
    Ok(())
}

#[test]
fn slider_drags_are_untouched_and_a_file_drag_moves_no_slider() -> TestResult {
    let mut slider = SliderProps {
        max: 100.0,
        step: 10.0,
        default_value: Some(0.0),
        value_change: true,
        ..SliderProps::default()
    };
    *slider.props.style = Style {
        shrink: Some(number(0.0)),
        ..sized(120.0, 20.0)
    };
    let mut window = Window::open(vec![
        Op::Create {
            id: id(SLIDER),
            kind: Kind::Slider(Box::new(slider)),
        },
        append(0, SLIDER),
    ])?;
    let value = |window: &mut Window| {
        window.read(|surface| {
            surface
                .tree
                .slider_state(id(SLIDER))
                .map(tansy_core::SliderState::value)
        })
    };
    // An ordinary press and held move still drag the thumb.
    let start = window.at(SLIDER, 10.0, 10.0)?;
    let end = window.at(SLIDER, 110.0, 10.0)?;
    window
        .cx
        .simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    window
        .cx
        .simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    window
        .cx
        .simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(value(&mut window), Some(100.0));
    window.take();
    // A file drag's moves carry a held primary button, but they are not a slider drag:
    // the drop's release ends no slide and the value stays.
    window.enter(start);
    window.drag_to(end);
    window.drag_to(start);
    window.submit(start);
    assert_eq!(value(&mut window), Some(100.0));
    assert!(window.take().is_empty());
    Ok(())
}

#[test]
fn a_policy_without_file_drops_resolves_nothing_but_still_suppresses_hover() -> TestResult {
    let mut window = Window::open(page()?)?;
    window.cx.update(|_, cx| {
        window.view.update(cx, |surface, _| {
            surface.clipboard.policy.file_drops = false;
        });
    });
    let over = window.at(INNER, 150.0, 80.0)?;
    window.move_to(over);
    window.enter(over);
    assert!(window.dragging());
    assert_eq!(window.target(), None);
    assert_eq!(window.fill(INNER), Some(hsla(BASE)));
    assert!(window.hovered().is_empty());
    let bare = window.at(BARE, 10.0, 10.0)?;
    window.drag_to(bare);
    assert_eq!(window.target(), None);
    assert_eq!(window.fill(BARE), Some(hsla(BASE)));
    Ok(())
}

#[test]
fn file_drag_moves_redo_no_style_or_layout_work_and_leave_no_frames_behind() -> TestResult {
    let mut window = Window::open(page()?)?;
    let plain = window.at(PLAIN, 10.0, 10.0)?;
    let inner = window.at(INNER, 150.0, 80.0)?;
    window.enter(plain);
    window.drag_to(inner);
    // Moves that keep the target restyle nothing and lay out nothing; GPUI draws a
    // frame per move of any active drag, which the renderer paints from its caches.
    let before = window.counters();
    for step in 0_u8..8 {
        window.drag_to(inner + point(px(f32::from(step)), px(0.0)));
    }
    let work = window.counters() - before;
    assert_eq!(work.styled, 0);
    assert_eq!(work.layout_writes, 0);
    assert_eq!(work.paragraphs, 0);
    assert_eq!(work.shapes, 0);
    assert_eq!(window.target(), Some(id(INNER)));
    // Once the drag ends nothing keeps drawing: no animation frame and no timer.
    window.exit();
    let frames = window.frames();
    window.advance(2_000);
    window.cx.run_until_parked();
    assert_eq!(window.frames() - frames, 0);
    Ok(())
}

#[test]
fn commits_during_a_drag_restyle_and_retarget_at_the_still_pointer() -> TestResult {
    let mut window = Window::open(page()?)?;
    let over = window.at(INNER, 150.0, 80.0)?;
    window.enter(over);
    assert_eq!(window.target(), Some(id(INNER)));
    // A new overlay on the current target shows at once, also when the same patch
    // changes the accessibility declaration.
    window.patch(
        INNER,
        PropsPatch {
            view: ViewPatch {
                drop_style: Patch::Set(Overlay::new(background(RECOLOURED))),
                ..ViewPatch::default()
            }
            .into(),
            // The tooltip stays, so only the label changes beside the overlay.
            accessibility: Some(Box::new(Patch::Set(Accessibility {
                label: AccessibilityText::new("Photos".to_owned())?,
                tooltip: AccessibilityText::new("Drop here".to_owned())?,
                ..Accessibility::default()
            }))),
            ..PropsPatch::default()
        },
    )?;
    assert_eq!(window.fill(INNER), Some(hsla(RECOLOURED)));
    // Withdrawing the target's `drop` hands the drop to its declaring ancestor.
    window.patch(
        INNER,
        PropsPatch {
            view: ViewPatch {
                drop: Patch::Reset,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )?;
    assert_eq!(window.target(), Some(id(OUTER)));
    assert_eq!(window.fill(INNER), Some(hsla(BASE)));
    assert_eq!(window.fill(OUTER), Some(hsla(OUTER_DROP)));
    // Hiding the target leaves no target under the pointer.
    window.patch(
        OUTER,
        PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    )?;
    assert_eq!(window.target(), None);
    assert!(window.dragging());
    Ok(())
}

#[test]
fn a_session_gpui_dropped_ends_at_the_next_move_or_press() -> TestResult {
    let mut window = Window::open(page()?)?;
    let leaf = window.at(LEAF, 10.0, 10.0)?;
    let stop = |window: &mut Window| {
        window.cx.update(|window, cx| {
            cx.stop_active_drag(window);
        });
    };
    // GPUI dropped its drag and neither the drop nor an exit reached the surface.
    window.enter(leaf);
    stop(&mut window);
    assert!(window.dragging());
    window.move_to(leaf + point(px(1.0), px(0.0)));
    assert!(!window.dragging());
    assert_eq!(window.fill(INNER), Some(hsla(HOVER)));
    assert_eq!(window.hovered(), [id(0), id(OUTER), id(INNER), id(LEAF)]);
    // The same at a press: the click is delivered.
    window.enter(leaf);
    stop(&mut window);
    window.click(leaf);
    assert!(!window.dragging());
    assert!(
        window
            .take()
            .iter()
            .any(|event| event.node == id(LEAF) && matches!(event.kind, EventKind::Press))
    );
    Ok(())
}

#[test]
fn a_layout_overlay_resizes_the_target_and_follows_a_patch_while_it_applies() -> TestResult {
    let mut window = Window::open(page()?)?;
    let wide = |width: f64| {
        Overlay::new(Style {
            background: Some(BARE_DROP),
            ..sized(width, 50.0)
        })
    };
    window.patch(
        BARE,
        PropsPatch {
            view: ViewPatch {
                drop_style: Patch::Set(wide(160.0)),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )?;
    let width = |window: &mut Window| {
        painted(&mut window.cx, &window.view, id(BARE)).map(|bounds| bounds.size.width)
    };
    assert_eq!(width(&mut window), Some(px(100.0)));
    let bare = window.at(BARE, 10.0, 10.0)?;
    window.enter(bare);
    assert_eq!(width(&mut window), Some(px(160.0)));
    // A layout field of the applied overlay changes layout at its commit.
    window.patch(
        BARE,
        PropsPatch {
            view: ViewPatch {
                drop_style: Patch::Set(wide(180.0)),
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )?;
    assert_eq!(width(&mut window), Some(px(180.0)));
    window.exit();
    assert_eq!(width(&mut window), Some(px(100.0)));
    Ok(())
}

#[test]
fn the_drop_release_completes_no_press_held_before_the_drag_entered() -> TestResult {
    let mut window = Window::open(page()?)?;
    let leaf = window.at(LEAF, 10.0, 10.0)?;
    // GPUI orders nothing against this: a press is marked when the drag arrives.
    window
        .cx
        .simulate_mouse_down(leaf, MouseButton::Left, Modifiers::default());
    window.take();
    window.enter(leaf);
    window.submit(leaf);
    assert!(!window.dragging());
    assert!(
        !window
            .take()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Press))
    );
    Ok(())
}

#[test]
fn a_move_before_the_next_frame_skips_a_target_hidden_since_the_last_one() -> TestResult {
    let mut window = Window::open(page()?)?;
    let over = window.at(INNER, 150.0, 80.0)?;
    let plain = window.at(PLAIN, 10.0, 10.0)?;
    window.enter(plain);
    // Regions are the last frame's: hide the targets and move before any frame.
    let view = window.view.clone();
    let target = window.cx.update(|_, cx| {
        view.update(cx, |surface, cx| {
            surface.apply(
                batch(vec![Op::Patch {
                    id: id(OUTER),
                    props: PropsPatch {
                        hidden: Patch::Set(true),
                        ..PropsPatch::default()
                    },
                }]),
                cx,
            )?;
            let Surface { tree, renderer, .. } = surface;
            renderer.file_drag_moved(tree, over, true);
            Ok::<_, tansy_core::ApplyError>(renderer.drop_target())
        })
    })?;
    assert_eq!(target, None);
    Ok(())
}

#[test]
fn drop_payload_resolves_submit_position_and_posts_once_without_a_press() -> TestResult {
    let mut window = Window::open(page()?)?;
    let inner = window.at(INNER, 10.0, 10.0)?;
    let bare = window.at(BARE, 10.0, 10.0)?;
    window.cx.simulate_event(FileDropEvent::Entered {
        position: inner,
        paths: ExternalPaths(vec![std::path::PathBuf::from("/private/photo.png")].into()),
    });
    // No Pending move at the submit point: the host must resolve it again.
    window.submit(bare);
    let events = window.take();
    assert_eq!(events.len(), 1);
    let event = events.first().ok_or("missing drop event")?;
    assert_eq!(event.node, id(BARE));
    let EventKind::DropFiles(payload) = &event.kind else {
        return Err("wrong event kind".into());
    };
    assert_eq!(payload.total, 1);
    let file = payload.files.first().ok_or("missing file")?;
    assert_eq!(file.name, "photo.png");
    assert_eq!(file.path, None);
    assert!((payload.x.get() - f64::from(f32::from(bare.x))).abs() < f64::EPSILON);
    assert!(!window.dragging());
    // Drops on regions with no declaring ancestor post nothing and retain no handle.
    let plain = window.at(PLAIN, 10.0, 10.0)?;
    window.enter(plain);
    window.submit(plain);
    assert!(window.take().is_empty());
    Ok(())
}

#[test]
fn host_drop_and_element_release_produce_the_same_outcome_in_both_orders() -> TestResult {
    let mut outcomes = Vec::new();
    for host_first in [false, true] {
        let mut window = Window::open(page()?)?;
        let leaf = window.at(LEAF, 10.0, 10.0)?;
        window.enter(leaf);
        let outcome = window.cx.update(|_, cx| {
            window.view.update(cx, |surface, cx| {
                // Simulate the production element listener's guard while GPUI owns
                // ExternalPaths, before and after the host has ended Tansy's session.
                let element_release = |surface: &mut Surface, cx: &mut gpui::Context<Surface>| {
                    if !cx.has_active_drag() {
                        assert!(surface.release(leaf, true).0.is_none());
                    }
                };
                if !host_first {
                    element_release(surface, cx);
                }
                let (event, _) = surface.finish_file_drop(&["/private/photo.png".into()], leaf);
                if host_first {
                    element_release(surface, cx);
                }
                assert!(!surface.renderer.file_dragging());
                event
            })
        });
        outcomes.push(outcome);
    }
    assert!(outcomes.first().is_some_and(Option::is_some));
    assert_eq!(outcomes.first(), outcomes.get(1));
    Ok(())
}

#[test]
fn review_deactivation_ends_file_drag_without_exit() -> TestResult {
    let mut window = Window::open(page()?)?;
    window.cx.update(|window, _| window.activate_window());
    let over = window.at(INNER, 150.0, 80.0)?;
    window.enter(over);
    assert!(window.dragging());
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert!(
        !window.dragging(),
        "deactivation must cancel a file session when exit is absent"
    );
    assert_ne!(window.fill(INNER), Some(hsla(INNER_DROP)));
    assert_eq!(window.hovered(), [id(0), id(OUTER), id(INNER)]);
    assert!(window.take().is_empty());
    Ok(())
}

#[test]
fn review_file_drag_cancels_a_preexisting_press() -> TestResult {
    let mut window = Window::open(page()?)?;
    let leaf = window.at(LEAF, 10.0, 10.0)?;
    window
        .cx
        .simulate_mouse_down(leaf, MouseButton::Left, Modifiers::default());
    window.enter(leaf);
    window.submit(leaf);
    window
        .cx
        .simulate_mouse_up(leaf, MouseButton::Left, Modifiers::default());
    assert!(
        window
            .take()
            .into_iter()
            .all(|event| !matches!(event.kind, EventKind::Press)),
        "an interrupted press must not survive a file drop"
    );
    Ok(())
}

#[test]
fn review_exited_drag_does_not_restore_hover_inside_the_window() -> TestResult {
    let mut window = Window::open(page()?)?;
    let over = window.at(INNER, 150.0, 80.0)?;
    window.enter(over);
    window.exit();
    assert!(!window.dragging());
    assert!(
        window.hovered().is_empty(),
        "Exited means the pointer left, not that it is still over INNER"
    );
    assert_eq!(window.cursor(), Cursor::Default);
    Ok(())
}
