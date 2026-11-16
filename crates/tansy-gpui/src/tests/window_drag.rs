//! Native window-drag claims through the production element in GPUI's test window:
//! which presses claim a move (TL-3), the 1 pt move threshold, double-click, every
//! disarm rule, layers, full screen and a blocked JS queue. Platform calls go to a
//! recorder installed through `window_drag::Controls`, because the test window does
//! not implement window moves.
use super::{fixtures::*, *};
use crate::retained::window_drag::{CLAIM_VISITS, Controls, Recorded};
use gpui::{MouseDownEvent, MouseUpEvent, VisualTestContext};
use tansy_core::{
    Direction, DividerDrag, ItemExtent, Layer, ListAxis, ListConfig, ListExtent, ModalLayer,
    Overlay, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, PropsPatch, SheetLayer, SliderProps, Split, SplitPane,
    SplitThickness, StepperProps, TextInputProps, Titlebar, TitlebarStyle, ViewDeclarations,
    ViewPatch,
};

const TOOLBAR: u64 = 65_536;

const ITEM: u64 = 65_537;

const RAW: u64 = 65_538;

const OTHER: u64 = 65_539;

const LAYER: u64 = 65_540;

const BELOW: u64 = 65_541;

const FIRST_ROW: u64 = 70_000;

/// Points of the transparent strip; the toolbar is as tall.
const STRIP: f64 = 52.0;

fn transparent() -> Titlebar {
    Titlebar {
        style: TitlebarStyle::Transparent,
        height: STRIP,
        leading: 78.0,
    }
}

fn region(style: Style) -> Props {
    Props {
        view: ViewDeclarations {
            window_drag: true,
            ..ViewDeclarations::default()
        }
        .into(),
        style: style.into(),
        ..Props::default()
    }
}

/// A 400 × 52 `window_drag` toolbar at the window origin holding `items` in a row.
fn toolbar(items: Vec<Op>) -> Vec<Op> {
    let mut ops = vec![
        view(
            TOOLBAR,
            region(Style {
                direction: Some(Direction::Row),
                ..sized(400.0, STRIP)
            }),
        ),
        append(0, TOOLBAR),
    ];
    ops.extend(items);
    ops
}

/// `ITEM` in the toolbar as a View with `props`, 40 × 30.
fn item(props: Props) -> Vec<Op> {
    toolbar(vec![
        view(
            ITEM,
            Props {
                style: sized(40.0, 30.0).into(),
                ..props
            },
        ),
        append(TOOLBAR, ITEM),
    ])
}

fn created(kind: Kind) -> Vec<Op> {
    toolbar(vec![
        Op::Create { id: id(ITEM), kind },
        append(TOOLBAR, ITEM),
    ])
}

fn label(selectable: bool) -> Vec<Op> {
    toolbar(vec![
        text(
            ITEM,
            Props {
                selectable,
                ..Props::default()
            },
        ),
        raw(RAW, "Drag the window"),
        append(ITEM, RAW),
        append(TOOLBAR, ITEM),
    ])
}

fn slider() -> Kind {
    let mut props = SliderProps {
        max: 100.0,
        step: 1.0,
        slide: true,
        ..SliderProps::default()
    };
    *props.props.style = sized(100.0, 30.0);
    Kind::Slider(Box::new(props))
}

fn stepper() -> Kind {
    let mut props = StepperProps {
        max: 10.0,
        step: 1.0,
        value_change: true,
        ..StepperProps::default()
    };
    *props.props.style = sized(20.0, 26.0);
    Kind::Stepper(Box::new(props))
}

fn input() -> Kind {
    let mut props = TextInputProps::default();
    *props.props.style = sized(100.0, 30.0);
    Kind::TextInput(Box::new(props))
}

/// A reorderable list of three 40 × 10 rows without pointer interest of their own.
fn list() -> Result<Vec<Op>, Box<dyn Error>> {
    let mut ops = vec![
        view(
            ITEM,
            Props {
                list: Some(Box::new(ListConfig {
                    outline: false,
                    reorder: true,
                    selection: None,
                    row_metadata: tansy_core::ListMetadata::default(),
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(10.0)?),
                    overscan: None,
                })),
                style: Style {
                    shrink: Some(NonNegative::new(0.0)?),
                    ..sized(40.0, 30.0)
                }
                .into(),
                ..Props::default()
            },
        ),
        append(TOOLBAR, ITEM),
    ];
    for row in 0..3 {
        ops.push(view(FIRST_ROW + row, styled(sized(40.0, 10.0))));
        ops.push(append(ITEM, FIRST_ROW + row));
    }
    Ok(toolbar(ops))
}

/// A row split of two 100-point panes with no pointer interest; its divider band is
/// at x = 100.
fn split() -> Result<Vec<Op>, Box<dyn Error>> {
    let pane = || -> Result<Props, Box<dyn Error>> {
        Ok(Props {
            view: ViewDeclarations {
                split_pane: Some(SplitPane {
                    default_size: Some(NonNegative::new(100.0)?),
                    ..SplitPane::default()
                }),
                ..ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        })
    };
    Ok(toolbar(vec![
        view(
            ITEM,
            Props {
                view: ViewDeclarations {
                    split: Some(Split {
                        direction: Direction::Row,
                        thickness: SplitThickness::new(1.0)?,
                        divider_color: tansy_core::Color::from([0, 0, 0, 255]),
                        split_change: false,
                        drag: DividerDrag::Adjacent,
                        divider_inset: NonNegative::ZERO,
                    }),
                    ..ViewDeclarations::default()
                }
                .into(),
                style: sized(201.0, STRIP).into(),
                ..Props::default()
            },
        ),
        append(TOOLBAR, ITEM),
        view(OTHER, pane()?),
        append(ITEM, OTHER),
        view(BELOW, pane()?),
        append(ITEM, BELOW),
    ]))
}

fn layer(layer: Layer, style: Style) -> Props {
    Props {
        view: layer.into(),
        style: style.into(),
        ..Props::default()
    }
}

fn popover_at(x: f64, y: f64) -> Result<Props, Box<dyn Error>> {
    Ok(layer(
        Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Point([
                tansy_core::Finite::new(x)?,
                tansy_core::Finite::new(y)?,
            ]),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Tab,
            initial_focus: PopoverInitialFocus::First,
        }),
        sized(100.0, 80.0),
    ))
}

fn view_patch(node: u64, patch: ViewPatch) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: patch.into(),
            ..PropsPatch::default()
        },
    }
}

struct Harness {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
    events: Rc<RefCell<Vec<Event>>>,
    control: Rc<Recorded>,
}

impl Harness {
    fn new(
        app: &mut TestAppContext,
        ops: Vec<Op>,
        titlebar: Titlebar,
    ) -> Result<Self, Box<dyn Error>> {
        let events: Rc<RefCell<Vec<Event>>> = Rc::default();
        let emitted = events.clone();
        let (entity, cx) = app.add_window_view(move |window, cx| {
            surface(
                Rc::new(move |event| emitted.borrow_mut().push(event)),
                window,
                cx,
            )
        });
        let mut cx = cx.clone();
        let control = Rc::new(Recorded::default());
        let installed = control.clone();
        cx.update(|window, cx| {
            cx.set_global(Controls(installed));
            entity.update(cx, |surface, cx| {
                surface.install_environment(
                    window,
                    cx,
                    Rc::new(|_| {}),
                    Rc::new(|_| {}),
                    crate::Titlebar::Standard,
                    crate::application::environment::NativeLocale::fixed(
                        crate::locale::Captured::en_us(),
                    ),
                )?;
                // The test window has no AppKit traffic lights to measure, so the
                // published titlebar is set directly instead of through the launch option.
                if let Some(environment) = surface.environment.as_mut() {
                    environment.state.published.titlebar = titlebar;
                }
                Ok::<_, tansy_core::EnvironmentError>(())
            })
        })?;
        commit(&mut cx, &entity, ops)?;
        cx.run_until_parked();
        let mut harness = Self {
            entity,
            cx,
            events,
            control,
        };
        harness.posted();
        Ok(harness)
    }

    fn commit(&mut self, ops: Vec<Op>) -> Result<(), tansy_core::ApplyError> {
        commit(&mut self.cx, &self.entity, ops)?;
        self.cx.run_until_parked();
        Ok(())
    }

    fn down(&mut self, (x, y): (f32, f32), clicks: usize) {
        self.cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count: clicks,
            first_mouse: false,
        });
    }

    fn press(&mut self, at: (f32, f32)) {
        self.down(at, 1);
    }

    fn drag(&mut self, (x, y): (f32, f32)) {
        self.cx
            .simulate_mouse_move(point(px(x), px(y)), MouseButton::Left, Modifiers::default());
    }

    fn hover(&mut self, (x, y): (f32, f32)) {
        self.cx
            .simulate_mouse_move(point(px(x), px(y)), None, Modifiers::default());
    }

    fn release(&mut self, (x, y): (f32, f32)) {
        self.cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(x), px(y)),
            modifiers: Modifiers::default(),
            click_count: 1,
        });
    }

    /// Press at `at`, drag 10 points right and release there.
    fn drag_from(&mut self, (x, y): (f32, f32)) {
        self.press((x, y));
        self.drag((x + 10.0, y));
        self.release((x + 10.0, y));
    }

    fn moves(&self) -> usize {
        self.control.moves.get()
    }

    fn double_clicks(&self) -> usize {
        self.control.double_clicks.get()
    }

    fn armed(&mut self) -> bool {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.window_drag_armed())
    }

    fn focus(&mut self) -> Option<NodeId> {
        self.cx
            .update(|_, cx| self.entity.read(cx).renderer.blocking_test_focus_target())
    }

    fn read<R>(&mut self, read: impl FnOnce(&Surface) -> R) -> R {
        self.cx.update(|_, cx| read(self.entity.read(cx)))
    }

    /// Short labels of every event delivered since the last call.
    fn posted(&mut self) -> Vec<String> {
        self.events
            .take()
            .iter()
            .map(|event| {
                let node = event.node.get();
                match &event.kind {
                    EventKind::Focus => format!("focus:{node}"),
                    EventKind::Blur => format!("blur:{node}"),
                    EventKind::Press => format!("press:{node}"),
                    EventKind::RequestClose => format!("close:{node}"),
                    EventKind::SlideStart => format!("slide_start:{node}"),
                    EventKind::ContextMenu { .. } => format!("context_menu:{node}"),
                    other => format!("{other:?}"),
                }
            })
            .collect()
    }
}

fn harness(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Harness, Box<dyn Error>> {
    Harness::new(app, ops, transparent())
}

type Reacted = fn(&mut Harness, &[String]) -> bool;

/// A press-step trigger: its mount, where to press and how its step shows it ran.
type Trigger = (&'static str, Vec<Op>, (f32, f32), Reacted);

/// Each trigger of an ordinary press step, inside a `window_drag` toolbar: the press
/// claims nothing and that step still runs. Together with the next test this pins the
/// claim's interactive test to the steps' own trigger set.
#[test]
fn every_press_step_trigger_on_the_path_ends_the_walk_with_no_claim() -> TestResult {
    let reorder = list()?;
    let divider = split()?;
    let cases: Vec<Trigger> = vec![
        (
            "button",
            item(Props {
                press: true,
                ..Props::default()
            }),
            (10.0, 10.0),
            |_, posted| posted.iter().any(|event| event == "press:65537"),
        ),
        (
            "focusable",
            item(Props {
                focusable: true,
                ..Props::default()
            }),
            (10.0, 10.0),
            |_, posted| posted == ["focus:65537"],
        ),
        (
            "context menu",
            item(Props {
                context_menu: true,
                ..Props::default()
            }),
            (10.0, 10.0),
            |_, posted| posted.is_empty(),
        ),
        ("input", created(input()), (10.0, 10.0), |_, posted| {
            posted.first().is_some_and(|event| event == "focus:65537")
        }),
        ("slider", created(slider()), (10.0, 10.0), |_, posted| {
            posted.iter().any(|event| event == "slide_start:65537")
        }),
        ("stepper", created(stepper()), (5.0, 5.0), |_, posted| {
            posted.iter().any(|event| event.starts_with("ValueChange"))
        }),
        ("selectable text", label(true), (5.0, 5.0), |harness, _| {
            harness.read(|surface| surface.renderer.selected_text().is_some())
        }),
        ("reorderable list", reorder, (10.0, 5.0), |harness, _| {
            harness.read(|surface| surface.renderer.reordering())
        }),
        ("divider", divider, (100.5, 10.0), |harness, _| {
            harness.read(|surface| surface.renderer.dragged_panes().is_some())
        }),
    ];
    for (name, ops, (x, y), reacted) in cases {
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, ops)?;
        harness.press((x, y));
        assert!(!harness.armed(), "{name}: the press claimed");
        harness.drag((x + 8.0, y));
        assert_eq!(harness.moves(), 0, "{name}: the window moved");
        // Steps that react on release see it before the check; drags are still held.
        let held = matches!(name, "selectable text" | "reorderable list" | "divider");
        if !held {
            harness.release((x + 8.0, y));
        }
        let posted = harness.posted();
        assert!(
            reacted(&mut harness, &posted),
            "{name}: its step did not run: {posted:?}"
        );
    }
    Ok(())
}

/// Nodes no press step takes: the walk passes them and the toolbar claims, with no
/// event, focus or press, and the window moves.
#[test]
fn nodes_no_press_step_takes_claim_through_to_the_toolbar() -> TestResult {
    let hover_label = item(Props {
        hover_style: Overlay::new(Style {
            background: Some(tansy_core::Color::from([1, 2, 3, 255])),
            ..Style::default()
        }),
        style: Style {
            cursor: Some(tansy_core::Cursor::Pointer),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    });
    let cases: Vec<(&str, Vec<Op>, (f32, f32))> = vec![
        ("toolbar background", toolbar(Vec::new()), (200.0, 10.0)),
        ("plain view", item(Props::default()), (10.0, 10.0)),
        ("hover-only label", hover_label, (10.0, 10.0)),
        ("static text", label(false), (5.0, 5.0)),
    ];
    for (name, ops, at) in cases {
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, ops)?;
        harness.press(at);
        assert!(harness.armed(), "{name}: no claim");
        harness.drag((at.0 + 8.0, at.1 + 60.0));
        harness.release((at.0 + 8.0, at.1 + 60.0));
        assert_eq!(harness.moves(), 1, "{name}");
        assert_eq!(harness.posted(), Vec::<String>::new(), "{name}");
        assert_eq!(harness.focus(), None, "{name}");
    }
    Ok(())
}

#[test]
fn a_region_takes_hover_but_never_pressed_state_or_press_events() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    harness.hover((200.0, 30.0));
    assert!(harness.read(|surface| surface.renderer.hovered().contains(&id(TOOLBAR))));
    harness.press((200.0, 30.0));
    assert!(harness.read(|surface| surface.renderer.pressed().is_empty()));
    harness.release((200.0, 30.0));
    assert_eq!(harness.posted(), Vec::<String>::new());
    assert_eq!(harness.moves(), 0);
    Ok(())
}

#[test]
fn a_region_nested_in_a_pressable_makes_no_claim() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = Harness::new(
        &mut app,
        vec![
            view(TOOLBAR, region(sized(200.0, 100.0))),
            view(OTHER, pressable(sized(300.0, 200.0))),
            append(0, OTHER),
            append(OTHER, TOOLBAR),
        ],
        Titlebar::default(),
    )?;
    harness.drag_from((100.0, 80.0));
    assert_eq!(harness.moves(), 0);
    assert_eq!(harness.posted(), ["press:65539"]);
    Ok(())
}

#[test]
fn the_implicit_strip_claims_above_its_height_only_when_transparent() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, Vec::new())?;
    harness.drag_from((300.0, 51.0));
    assert_eq!(harness.moves(), 1, "just inside the strip");
    harness.drag_from((300.0, 52.0));
    assert_eq!(harness.moves(), 1, "the strip ends at its height");
    let mut app = TestAppContext::single();
    let mut standard = Harness::new(&mut app, Vec::new(), Titlebar::default())?;
    standard.drag_from((300.0, 10.0));
    assert_eq!(standard.moves(), 0, "a standard titlebar has no strip");
    // A region claims in either style.
    let mut app = TestAppContext::single();
    let mut standard = Harness::new(&mut app, toolbar(Vec::new()), Titlebar::default())?;
    standard.drag_from((300.0, 10.0));
    assert_eq!(standard.moves(), 1);
    Ok(())
}

#[test]
fn nothing_inside_a_layer_claims() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        vec![
            view(TOOLBAR, region(sized(400.0, 200.0))),
            view(
                LAYER,
                layer(Layer::Modal(ModalLayer::default()), Style::default()),
            ),
            append(LAYER, TOOLBAR),
            append(0, LAYER),
        ],
    )?;
    // In the strip and below it, a region inside the modal is a region inside a layer.
    harness.drag_from((100.0, 10.0));
    harness.drag_from((100.0, 100.0));
    assert_eq!(harness.moves(), 0);
    // The modal's backdrop, which no region inside it covers, drags in the strip only.
    harness.drag_from((500.0, 10.0));
    assert_eq!(harness.moves(), 1);
    harness.drag_from((500.0, 300.0));
    assert_eq!(harness.moves(), 1);
    Ok(())
}

#[test]
fn a_sheet_wash_in_the_strip_claims_but_a_lower_region_does_not() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        vec![
            view(TOOLBAR, region(sized(640.0, 300.0))),
            append(0, TOOLBAR),
            view(
                LAYER,
                layer(Layer::Sheet(SheetLayer { open: true }), sized(200.0, 100.0)),
            ),
            append(0, LAYER),
        ],
    )?;
    let panel = harness
        .read(|surface| surface.renderer.painted_bounds(id(LAYER)))
        .ok_or("the sheet panel painted")?;
    assert!(panel.origin.y > px(52.0), "the panel lies below the strip");
    harness.drag_from((10.0, 10.0));
    assert_eq!(harness.moves(), 1, "the wash in the strip");
    harness.drag_from((10.0, 100.0));
    assert_eq!(harness.moves(), 1, "the region under the wash is blocked");
    let inside = (
        f32::from(panel.origin.x) + 5.0,
        f32::from(panel.origin.y) + 5.0,
    );
    harness.drag_from(inside);
    assert_eq!(harness.moves(), 1, "the panel never moves the window");
    Ok(())
}

#[test]
fn the_move_starts_at_the_first_step_of_one_point_and_only_once() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    harness.press((100.0, 20.0));
    harness.drag((100.6, 20.7));
    assert_eq!(harness.moves(), 0, "0.92 points is a slip");
    assert!(harness.armed());
    harness.drag((101.0, 20.0));
    assert_eq!(harness.moves(), 1, "one point starts the move");
    harness.drag((110.0, 20.0));
    harness.release((110.0, 20.0));
    assert_eq!(harness.moves(), 1);
    assert_eq!(harness.double_clicks(), 0);
    Ok(())
}

#[test]
fn a_press_outside_an_open_popover_closes_it_and_moves_the_window() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        toolbar(vec![
            view(LAYER, popover_at(300.0, 200.0)?),
            view(BELOW, styled(sized(640.0, 300.0))),
            append(0, BELOW),
            append(0, LAYER),
        ]),
    )?;
    harness.press((10.0, 10.0));
    assert_eq!(harness.posted(), ["close:65540"]);
    harness.drag((10.0, 20.0));
    harness.release((10.0, 20.0));
    assert_eq!(harness.moves(), 1);
    // Outside the strip and every region, the same light dismiss moves nothing.
    harness.drag_from((10.0, 400.0));
    assert_eq!(harness.posted(), ["close:65540"]);
    assert_eq!(harness.moves(), 1);
    // Inside the popover's box nothing closes and nothing moves.
    harness.drag_from((310.0, 210.0));
    assert_eq!(harness.posted(), Vec::<String>::new());
    assert_eq!(harness.moves(), 1);
    Ok(())
}

#[test]
fn a_double_click_is_an_unmoved_release_of_a_second_click() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    for clicks in [1, 3] {
        harness.down((100.0, 20.0), clicks);
        harness.release((100.0, 20.0));
    }
    assert_eq!(harness.double_clicks(), 0);
    harness.down((100.0, 20.0), 2);
    harness.release((100.0, 20.0));
    assert_eq!(harness.double_clicks(), 1);
    harness.down((100.0, 20.0), 2);
    harness.drag((102.0, 20.0));
    harness.release((102.0, 20.0));
    assert_eq!((harness.double_clicks(), harness.moves()), (1, 1));
    Ok(())
}

#[test]
fn a_move_with_the_button_up_disarms() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    harness.press((100.0, 20.0));
    harness.hover((100.5, 20.0));
    assert!(!harness.armed());
    harness.drag((120.0, 20.0));
    assert_eq!(harness.moves(), 0);
    Ok(())
}

#[test]
fn deactivation_disarms() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    harness.press((100.0, 20.0));
    let entity = harness.entity.clone();
    harness.cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let Surface { tree, renderer, .. } = surface;
            renderer.window_active(tree, false);
        });
    });
    harness.drag((120.0, 20.0));
    harness.release((120.0, 20.0));
    assert_eq!(harness.moves(), 0);
    Ok(())
}

#[test]
fn a_commit_that_removes_hides_or_destroys_the_region_disarms() -> TestResult {
    let removals: Vec<(&str, Vec<Op>)> = vec![
        (
            "reset",
            vec![view_patch(
                TOOLBAR,
                ViewPatch {
                    window_drag: Patch::Reset,
                    ..ViewPatch::default()
                },
            )],
        ),
        (
            "hidden",
            vec![Op::Patch {
                id: id(TOOLBAR),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }],
        ),
        (
            "detached",
            vec![Op::Remove {
                parent: id(0),
                child: id(TOOLBAR),
            }],
        ),
        (
            "destroyed",
            vec![
                Op::Remove {
                    parent: id(0),
                    child: id(TOOLBAR),
                },
                Op::Destroy { id: id(TOOLBAR) },
            ],
        ),
        // A commit that leaves the region alone keeps the claim.
        ("unrelated", vec![view(OTHER, Props::default())]),
    ];
    for (name, ops) in removals {
        let mut app = TestAppContext::single();
        let mut harness = Harness::new(&mut app, toolbar(Vec::new()), Titlebar::default())?;
        harness.press((100.0, 20.0));
        harness.commit(ops)?;
        harness.drag((120.0, 20.0));
        let expected = usize::from(name == "unrelated");
        assert_eq!(harness.moves(), expected, "{name}");
    }
    Ok(())
}

#[test]
fn another_press_disarms() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    harness.press((100.0, 20.0));
    harness.cx.simulate_mouse_down(
        point(px(300.0), px(300.0)),
        MouseButton::Right,
        Modifiers::default(),
    );
    assert!(!harness.armed());
    harness.drag((120.0, 20.0));
    assert_eq!(harness.moves(), 0);
    // Control + primary is a context-menu press: it never claims.
    harness.cx.simulate_mouse_down(
        point(px(100.0), px(20.0)),
        MouseButton::Left,
        Modifiers::control(),
    );
    assert!(!harness.armed());
    Ok(())
}

#[test]
fn a_claim_keeps_focus_and_posts_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        toolbar(vec![
            Op::Create {
                id: id(OTHER),
                kind: input(),
            },
            append(0, OTHER),
        ]),
    )?;
    harness.drag_from((10.0, 70.0));
    assert_eq!(harness.posted(), ["focus:65539"]);
    harness.press((300.0, 20.0));
    assert!(harness.armed());
    harness.drag((300.0, 40.0));
    harness.release((300.0, 40.0));
    assert_eq!(harness.moves(), 1);
    assert_eq!(harness.focus(), Some(id(OTHER)));
    assert_eq!(harness.posted(), Vec::<String>::new());
    Ok(())
}

#[test]
fn full_screen_makes_no_claim() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    harness.cx.update(|window, _| window.toggle_fullscreen());
    harness.drag_from((100.0, 20.0));
    harness.drag_from((500.0, 20.0));
    assert_eq!(harness.moves(), 0);
    harness.cx.update(|window, _| window.toggle_fullscreen());
    harness.drag_from((100.0, 20.0));
    harness.drag_from((500.0, 20.0));
    assert_eq!(harness.moves(), 2);
    Ok(())
}

#[test]
fn the_window_moves_while_the_js_queue_is_blocked() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, toolbar(Vec::new()))?;
    // A stalled JS thread: a full bounded queue nobody drains.
    let (sender, _receiver) = std::sync::mpsc::sync_channel::<Event>(0);
    let entity = harness.entity.clone();
    harness.cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            surface.event = Rc::new(move |event| {
                let _ = sender.try_send(event);
            });
        });
    });
    harness.drag_from((100.0, 20.0));
    harness.down((100.0, 20.0), 2);
    harness.release((100.0, 20.0));
    assert_eq!((harness.moves(), harness.double_clicks()), (1, 1));
    Ok(())
}

/// The claim visits the hit and its ancestors only: as many nodes beside 10,000
/// siblings in one toolbar row as beside none.
#[test]
fn ten_thousand_toolbar_items_do_not_slow_the_claim() -> TestResult {
    let visits = |items: u64| -> Result<usize, Box<dyn Error>> {
        let mut ops = Vec::new();
        for index in 0..items {
            // A hover tint gives every item a region of its own.
            let tinted = Props {
                hover_style: Overlay::new(Style {
                    background: Some(tansy_core::Color::from([1, 2, 3, 255])),
                    ..Style::default()
                }),
                ..styled(sized(4.0, 4.0))
            };
            ops.push(view(FIRST_ROW + index, tinted));
            ops.push(append(TOOLBAR, FIRST_ROW + index));
        }
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, toolbar(ops))?;
        CLAIM_VISITS.with(|count| count.set(0));
        harness.press((1.0, 1.0));
        assert!(harness.armed());
        Ok(CLAIM_VISITS.with(std::cell::Cell::get))
    };
    let alone = visits(1)?;
    assert_eq!(alone, 3, "the item, the toolbar and the root");
    assert_eq!(visits(10_000)?, alone);
    Ok(())
}
