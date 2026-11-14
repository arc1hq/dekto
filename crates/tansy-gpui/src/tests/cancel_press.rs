//! A held press, slider drag or text drag ends without completing when an alert sheet
//! opens or the window deactivates, because its release goes elsewhere. Driven through
//! the production surface, the alert controller and GPUI's activation observer.
use super::{fixtures::*, *};
use crate::prompt::{Answer, Controller, Presented, Presenter};
use gpui::{Hsla, Pixels, Point, VisualTestContext};
use std::time::Duration;
use tansy_core::{
    Accessibility, AccessibilityText, AlertButton, AlertButtonStyle, AlertLevel, AlertRequest,
    AlertRequestId, Color, Layer, LayerAnimation, ModalLayer, Overlay, SliderProps, TextInputProps,
};

const BUTTON: u64 = 65_536;
const OTHER: u64 = 65_537;
const SLIDER: u64 = 65_538;
const INPUT: u64 = 65_539;
const TIPPED: u64 = 65_540;
const MODAL: u64 = 65_541;
const MODAL_BUTTON: u64 = 65_542;
const BASE: Color = Color {
    r: 250,
    g: 250,
    b: 250,
    a: 255,
};
const HOVER: Color = Color {
    r: 255,
    g: 214,
    b: 102,
    a: 255,
};
const PRESSED: Color = Color {
    r: 214,
    g: 51,
    b: 108,
    a: 255,
};

/// What takes the window's input while a press is held.
#[derive(Clone, Copy, Debug)]
enum Taker {
    Alert,
    Deactivation,
}

const TAKERS: [Taker; 2] = [Taker::Alert, Taker::Deactivation];

struct Harness {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
    controller: Controller,
    /// Answer senders in presentation order; the seam never answers on its own.
    answers: Rc<RefCell<Vec<async_channel::Sender<usize>>>>,
}

impl Harness {
    fn new(ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let window = app.add_window(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let entity = window
            .root(&mut app)
            .map_err(|error| format!("test window root: {error}"))?;
        let answers: Rc<RefCell<Vec<async_channel::Sender<usize>>>> = Rc::default();
        let senders = answers.clone();
        let presenter: Presenter = Rc::new(move |_, _, _| {
            let (sender, receiver) = async_channel::bounded(1);
            senders.borrow_mut().push(sender);
            let answer: Answer = Box::pin(async move { receiver.recv().await.ok() });
            Presented {
                answer,
                end_sheet: None,
            }
        });
        let controller =
            app.update(|cx| Controller::install(cx, window, id(0), presenter, Rc::new(|_, _| {})));
        let mut cx = VisualTestContext::from_window(window.into(), &app);
        cx.update(|window, _| window.activate_window());
        commit(&mut cx, &entity, ops)?;
        Ok(Self {
            entity,
            cx,
            events,
            controller,
            answers,
        })
    }

    /// Lets `taker` take the window's input.
    fn take(&mut self, taker: Taker) {
        match taker {
            Taker::Alert => {
                let token = AlertRequestId::FIRST;
                let controller = self.controller.clone();
                self.cx.cx.update(|cx| controller.open(request(token), cx));
                self.cx.run_until_parked();
            }
            Taker::Deactivation => self.cx.deactivate_window(),
        }
    }

    /// Gives the window its input back: answers the alert, or reactivates.
    fn give_back(&mut self, taker: Taker) -> TestResult {
        match taker {
            Taker::Alert => {
                let sender = self
                    .answers
                    .borrow()
                    .last()
                    .cloned()
                    .ok_or("an alert was presented")?;
                sender.try_send(0)?;
                self.cx.run_until_parked();
            }
            Taker::Deactivation => self.cx.update(|window, _| window.activate_window()),
        }
        Ok(())
    }

    fn down(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_down(position, MouseButton::Left, Modifiers::default());
    }

    fn drag(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, MouseButton::Left, Modifiers::default());
    }

    fn hover(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, None, Modifiers::default());
    }

    fn up(&mut self, position: Point<Pixels>) {
        self.cx
            .simulate_mouse_up(position, MouseButton::Left, Modifiers::default());
    }

    fn center(&mut self, node: u64) -> Result<Point<Pixels>, Box<dyn Error>> {
        Ok(painted(&mut self.cx, &self.entity, id(node))
            .ok_or_else(|| format!("node {node} was not painted"))?
            .center())
    }

    fn pressed(&mut self) -> Vec<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.pressed())
    }

    fn frames(&mut self) -> u64 {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.frames())
    }

    /// Solid fill of `node`'s borderless background quad in the latest frame.
    fn fill(&mut self, node: u64) -> Option<Hsla> {
        let bounds = painted(&mut self.cx, &self.entity, id(node))?;
        self.cx.update(|window, _| {
            let scaled = bounds.scale(window.scale_factor());
            window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == scaled && quad.border_widths == gpui::Edges::default())
                .and_then(|quad| quad.background.as_solid())
        })
    }

    /// Every event delivered since the last call, labelled.
    fn posted(&mut self) -> Vec<String> {
        self.events
            .take()
            .iter()
            .map(|event| match &event.kind {
                EventKind::Press => format!("press:{}", event.node.get()),
                EventKind::SlideStart => format!("start:{}", event.node.get()),
                EventKind::SlideEnd => format!("end:{}", event.node.get()),
                EventKind::ValueChange(change) => {
                    format!("value:{}={}", event.node.get(), change.value())
                }
                EventKind::Focus => format!("focus:{}", event.node.get()),
                EventKind::Blur => format!("blur:{}", event.node.get()),
                EventKind::KeyDown { .. } => format!("down:{}", event.node.get()),
                EventKind::KeyUp { .. } => format!("up:{}", event.node.get()),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn advance(&mut self, milliseconds: u64) {
        self.cx
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while self.cx.background_executor.tick() {}
        self.cx.run_until_parked();
    }

    fn shown_tooltip(&mut self) -> Option<NodeId> {
        self.cx.update(|_, cx| {
            self.entity
                .read(cx)
                .renderer
                .shown_tooltip()
                .map(|(owner, _)| owner)
        })
    }
}

fn request(token: AlertRequestId) -> AlertRequest {
    AlertRequest {
        id: token,
        root: id(0),
        title: "Discard changes?".into(),
        message: None,
        buttons: vec![AlertButton {
            text: "OK".into(),
            style: AlertButtonStyle::Default,
        }],
        level: AlertLevel::Info,
    }
}

fn hsla(value: Color) -> Hsla {
    crate::style::color(value)
}

fn background(value: Color) -> Style {
    Style {
        background: Some(value),
        ..Style::default()
    }
}

/// A focusable pressable 100 x 40 button with hover and pressed fills, then a plain box.
fn button() -> Vec<Op> {
    vec![
        view(
            BUTTON,
            Props {
                style: Style {
                    background: Some(BASE),
                    ..sized(100.0, 40.0)
                }
                .into(),
                hover_style: Overlay::new(background(HOVER)),
                pressed_style: Overlay::new(background(PRESSED)),
                press: true,
                focusable: true,
                ..Props::default()
            },
        ),
        append(0, BUTTON),
        view(OTHER, styled(sized(100.0, 40.0))),
        append(0, OTHER),
    ]
}

/// A subscribed 0..=100 slider in steps of 10 on a 100-point track at x 0..100.
fn slider() -> Vec<Op> {
    let mut props = SliderProps {
        max: 100.0,
        step: 10.0,
        default_value: Some(0.0),
        value_change: true,
        slide: true,
        ..SliderProps::default()
    };
    *props.props.style = sized(100.0, 20.0);
    vec![
        Op::Create {
            id: id(SLIDER),
            kind: Kind::Slider(Box::new(props)),
        },
        append(0, SLIDER),
    ]
}

fn text_input(text: &str) -> Vec<Op> {
    let mut props = TextInputProps::default();
    *props.props.style = sized(300.0, 30.0);
    props.default_value = text.into();
    vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(props)),
        },
        append(0, INPUT),
    ]
}

fn tipped() -> Result<Op, Box<dyn Error>> {
    Ok(view(
        TIPPED,
        Props {
            style: sized(100.0, 40.0).into(),
            accessibility: Some(Box::new(Accessibility {
                tooltip: AccessibilityText::new("Details".to_owned())?,
                ..Accessibility::default()
            })),
            ..Props::default()
        },
    ))
}

#[test]
fn a_held_press_ends_unfinished_and_a_fresh_press_completes() -> TestResult {
    for taker in TAKERS {
        let mut harness = Harness::new(button())?;
        let target = harness.center(BUTTON)?;
        harness.hover(target);
        harness.down(target);
        assert_eq!(harness.pressed(), [id(0), id(BUTTON)], "{taker:?}");
        assert_eq!(harness.fill(BUTTON), Some(hsla(PRESSED)), "{taker:?}");
        harness.posted();

        harness.take(taker);
        assert!(harness.pressed().is_empty(), "{taker:?}");
        assert_eq!(harness.fill(BUTTON), Some(hsla(HOVER)), "{taker:?}");
        // The release the sheet or other window did not take completes nothing.
        harness.up(target);
        assert!(harness.posted().is_empty(), "{taker:?}");

        harness.give_back(taker)?;
        harness.down(target);
        assert_eq!(harness.fill(BUTTON), Some(hsla(PRESSED)), "{taker:?}");
        harness.up(target);
        assert_eq!(harness.posted(), ["press:65536"], "{taker:?}");
        assert_eq!(harness.fill(BUTTON), Some(hsla(HOVER)), "{taker:?}");
    }
    Ok(())
}

#[test]
fn a_later_focus_change_does_not_restore_a_cancelled_press() -> TestResult {
    for taker in TAKERS {
        let mut ops = button();
        ops.push(Op::Patch {
            id: id(OTHER),
            props: tansy_core::PropsPatch {
                focusable: tansy_core::Patch::Set(true),
                ..tansy_core::PropsPatch::default()
            },
        });
        let mut harness = Harness::new(ops)?;
        let target = harness.center(BUTTON)?;
        harness.hover(target);
        harness.down(target);
        harness.take(taker);
        harness.give_back(taker)?;
        // Moving focus re-derives the pressed chain from the pointer press it records.
        harness.cx.simulate_keystrokes("tab");
        assert_eq!(
            harness.posted(),
            ["focus:65536", "down:65536", "blur:65536", "focus:65537"],
            "{taker:?}"
        );
        assert!(harness.pressed().is_empty(), "{taker:?}");
        assert_eq!(harness.fill(BUTTON), Some(hsla(HOVER)), "{taker:?}");
    }
    Ok(())
}

#[test]
fn a_held_space_press_ends_unfinished() -> TestResult {
    for taker in TAKERS {
        let mut harness = Harness::new(button())?;
        harness.cx.simulate_keystrokes("tab");
        assert_eq!(harness.posted(), ["focus:65536"], "{taker:?}");
        let space = gpui::Keystroke {
            key: "space".into(),
            ..Default::default()
        };
        harness.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        assert_eq!(harness.pressed(), [id(0), id(BUTTON)], "{taker:?}");

        harness.take(taker);
        assert!(harness.pressed().is_empty(), "{taker:?}");
        harness.cx.simulate_event(gpui::KeyUpEvent {
            keystroke: space.clone(),
        });
        // Key events still pair; only the press is withheld.
        assert_eq!(harness.posted(), ["down:65536", "up:65536"], "{taker:?}");

        harness.give_back(taker)?;
        harness.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        harness
            .cx
            .simulate_event(gpui::KeyUpEvent { keystroke: space });
        assert_eq!(
            harness.posted(),
            ["down:65536", "up:65536", "press:65536"],
            "{taker:?}"
        );
    }
    Ok(())
}

#[test]
fn a_slider_drag_ends_with_exactly_one_slide_end() -> TestResult {
    for taker in TAKERS {
        let mut harness = Harness::new(slider())?;
        harness.down(point(px(50.0), px(10.0)));
        assert_eq!(
            harness.posted(),
            ["focus:65538", "start:65538", "value:65538=50"],
            "{taker:?}"
        );

        harness.take(taker);
        assert_eq!(harness.posted(), ["end:65538"], "{taker:?}");
        let dragged = harness
            .cx
            .update(|_, cx| harness.entity.read(cx).renderer.dragged_slider());
        assert_eq!(dragged, None, "{taker:?}");
        // A held-button move no longer drags, and the release ends nothing again.
        harness.drag(point(px(90.0), px(10.0)));
        harness.up(point(px(90.0), px(10.0)));
        assert!(harness.posted().is_empty(), "{taker:?}");
        let value = harness.cx.update(|_, cx| {
            harness
                .entity
                .read(cx)
                .tree
                .slider_state(id(SLIDER))
                .map(tansy_core::SliderState::value)
        });
        assert_eq!(value, Some(50.0), "{taker:?}");
    }
    Ok(())
}

#[test]
fn a_text_drag_ends_and_keeps_its_selection() -> TestResult {
    let text = "hello world";
    for taker in TAKERS {
        let mut harness = Harness::new(text_input(text))?;
        let painted = harness
            .cx
            .update(|_, cx| harness.entity.read(cx).renderer.painted_input(id(INPUT)))
            .ok_or("input was painted")?;
        let at = |offset: usize| {
            point(
                painted.origin.x + painted.line.x_for_index(offset) + px(1.0),
                px(15.0),
            )
        };
        let selection = |harness: &mut Harness| {
            harness.cx.update(|_, cx| {
                harness
                    .entity
                    .read(cx)
                    .tree
                    .edit_state(id(INPUT))
                    .map(|state| {
                        let selection = state.selection();
                        (selection.anchor.0, selection.head.0)
                    })
            })
        };
        harness.down(at(1));
        harness.drag(at(9));
        assert_eq!(selection(&mut harness), Some((1, 9)), "{taker:?}");

        harness.take(taker);
        assert_eq!(selection(&mut harness), Some((1, 9)), "{taker:?}");
        harness.drag(at(3));
        harness.up(at(3));
        assert_eq!(selection(&mut harness), Some((1, 9)), "{taker:?}");
    }
    Ok(())
}

#[test]
fn cancelling_with_nothing_held_or_twice_changes_nothing() -> TestResult {
    let mut harness = Harness::new(button())?;
    let target = harness.center(BUTTON)?;
    harness.hover(target);
    let cancel = |harness: &mut Harness| {
        harness.cx.update(|_, cx| {
            harness.entity.update(cx, |surface, _| {
                surface.renderer.cancel_press(&surface.tree)
            })
        })
    };
    assert!(!cancel(&mut harness));
    // The surface path schedules no frame either.
    let frames = harness.frames();
    harness.cx.update(|_, cx| {
        harness.entity.update(cx, Surface::cancel_press);
    });
    harness.cx.run_until_parked();
    assert_eq!(harness.frames(), frames);

    harness.down(target);
    assert_eq!(harness.posted(), ["focus:65536"]);
    assert!(cancel(&mut harness));
    assert!(!cancel(&mut harness));
    assert!(harness.pressed().is_empty());
    harness.up(target);
    assert!(harness.posted().is_empty());
    Ok(())
}

#[test]
fn a_tooltip_shows_after_a_cancelled_press() -> TestResult {
    let mut harness = Harness::new(button())?;
    let target = harness.center(BUTTON)?;
    harness.hover(target);
    harness.down(target);
    harness.take(Taker::Alert);
    harness.give_back(Taker::Alert)?;
    // A tooltip owner moves under the stationary pointer, then the pointer moves on it.
    commit(
        &mut harness.cx,
        &harness.entity,
        vec![
            tipped()?,
            Op::Insert {
                parent: id(0),
                child: id(TIPPED),
                before: id(BUTTON),
            },
        ],
    )?;
    harness.hover(target + point(px(1.0), px(0.0)));
    harness.advance(499);
    assert_eq!(harness.shown_tooltip(), None);
    harness.advance(1);
    assert_eq!(harness.shown_tooltip(), Some(id(TIPPED)));
    Ok(())
}

#[test]
fn a_consumed_press_cancelled_does_not_swallow_the_next_release() -> TestResult {
    let modal = view(
        MODAL,
        Props {
            view: Layer::Modal(ModalLayer {
                open: true,
                animation: LayerAnimation::None,
            })
            .into(),
            style: sized(200.0, 100.0).into(),
            ..Props::default()
        },
    );
    let mut harness = Harness::new(vec![])?;
    // A press before the new modal's first frame is consumed until its release.
    let consumed = harness.cx.update(|_, cx| {
        harness.entity.update(cx, |surface, cx| {
            surface
                .apply(
                    batch(vec![
                        modal,
                        append(0, MODAL),
                        view(MODAL_BUTTON, pressable(sized(100.0, 40.0))),
                        append(MODAL, MODAL_BUTTON),
                    ]),
                    cx,
                )
                .map(|()| {
                    surface
                        .renderer
                        .consume_popover_press(point(px(5.0), px(5.0)))
                })
        })
    })?;
    assert!(consumed);
    harness.take(Taker::Alert);
    harness.give_back(Taker::Alert)?;
    let target = harness.center(MODAL_BUTTON)?;
    assert_eq!(harness.posted(), ["Show"]);
    harness.down(target);
    harness.up(target);
    assert_eq!(harness.posted(), ["press:65542"]);
    Ok(())
}

#[test]
fn review_alert_sheet_ends_file_drag_without_exit() -> TestResult {
    let mut harness = Harness::new(vec![
        view(
            BUTTON,
            Props {
                style: sized(100.0, 100.0).into(),
                view: tansy_core::ViewDeclarations {
                    drop: Some(tansy_core::Drop { files: true }),
                    drop_style: Overlay::new(background(PRESSED)),
                    ..Default::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, BUTTON),
    ])?;
    harness.cx.simulate_event(gpui::FileDropEvent::Entered {
        position: point(px(10.0), px(10.0)),
        paths: gpui::ExternalPaths::default(),
    });
    assert!(
        harness
            .cx
            .update(|_, cx| harness.entity.read(cx).renderer.file_dragging())
    );
    assert_eq!(harness.fill(BUTTON), Some(hsla(PRESSED)));
    harness.take(Taker::Alert);
    assert!(
        !harness
            .cx
            .update(|_, cx| harness.entity.read(cx).renderer.file_dragging()),
        "an alert sheet must cancel the external file session"
    );
    assert_eq!(harness.fill(BUTTON), None);
    assert!(harness.posted().is_empty());
    Ok(())
}

#[test]
fn review_alert_sheet_cancels_armed_and_dragging_reorders() -> TestResult {
    for dragging in [false, true] {
        let mut harness = Harness::new(vec![
            view(
                BUTTON,
                Props {
                    list: Some(Box::new(tansy_core::ListConfig {
                        outline: false,
                        row_metadata: tansy_core::ListMetadata::default(),
                        windowed: false,
                        reorder: true,
                        selection: None,
                        axis: tansy_core::ListAxis::Vertical,
                        extent: tansy_core::ListExtent::Fixed(tansy_core::ItemExtent::new(40.0)?),
                        overscan: None,
                    })),
                    style: sized(100.0, 120.0).into(),
                    ..Props::default()
                },
            ),
            append(0, BUTTON),
            view(OTHER, pressable(sized(100.0, 40.0))),
            append(BUTTON, OTHER),
            view(TIPPED, styled(sized(100.0, 40.0))),
            append(BUTTON, TIPPED),
            view(MODAL_BUTTON, styled(sized(100.0, 40.0))),
            append(BUTTON, MODAL_BUTTON),
        ])?;
        let origin = harness.center(OTHER)?;
        harness.down(origin);
        let destination = origin + point(px(0.0), px(65.0));
        if dragging {
            harness.drag(destination);
        }
        assert_eq!(
            harness.cx.update(|_, cx| harness
                .entity
                .read(cx)
                .renderer
                .reorder_probe()
                .map(|probe| probe.0)),
            Some(dragging),
        );
        harness.posted();
        harness.take(Taker::Alert);
        assert!(
            harness
                .cx
                .update(|_, cx| harness.entity.read(cx).renderer.reorder_probe().is_none())
        );
        harness.up(destination);
        assert!(harness.posted().is_empty());
    }
    Ok(())
}
