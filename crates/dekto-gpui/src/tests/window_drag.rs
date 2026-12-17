//! Native window-drag claims through the production element in GPUI's test window:
//! which presses claim a move (TL-3), the 1 pt move threshold, double-click, every
//! disarm rule, layers, full screen and a blocked JS queue. Platform calls go to a
//! recorder installed through `window_drag::Controls`, because the test window does
//! not implement window moves.
use super::{
    fixtures::*,
    support::{TestWindow, test_window_harness},
    *,
};
use crate::retained::window_drag::{CLAIM_VISITS, Controls, Recorded};
use dekto_core::{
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
                    row_metadata: dekto_core::ListMetadata::default(),
                    windowed: false,
                    axis: ListAxis::Vertical,
                    extent: ListExtent::Fixed(ItemExtent::new(10.0)?),
                    overscan: None,
                    stick_to_end: false,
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
                        divider_color: dekto_core::Color::from([0, 0, 0, 255]).into(),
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
                dekto_core::Finite::new(x)?,
                dekto_core::Finite::new(y)?,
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
    base: TestWindow,
    control: Rc<Recorded>,
}

test_window_harness!(Harness);

impl Harness {
    fn new(
        app: &mut TestAppContext,
        ops: Vec<Op>,
        titlebar: Titlebar,
    ) -> Result<Self, Box<dyn Error>> {
        let mut base = TestWindow::open(app).parking();
        let control = Rc::new(Recorded::default());
        let installed = control.clone();
        let entity = base.entity.clone();
        base.cx.update(|window, cx| {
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
                Ok::<_, dekto_core::EnvironmentError>(())
            })
        })?;
        base.commit(ops)?;
        let mut harness = Self { base, control };
        harness.posted();
        Ok(harness)
    }

    /// A primary-button press of `clicks` clicks at `at`.
    fn down(&mut self, at: (f32, f32), clicks: usize) {
        self.press_with(at, clicks, Modifiers::default(), MouseButton::Left);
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
        self.read(|surface| surface.renderer.window_drag_armed())
    }

    /// Short labels of every event delivered since the last call.
    fn posted(&mut self) -> Vec<String> {
        self.take_events()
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
                focusable: true.into(),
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

/// A nested Text in the toolbar's label, declared as `nested`, after `label`'s own words.
fn nested(nested: Props) -> Vec<Op> {
    const LINK_RAW: u64 = 65_541;
    let mut ops = label(false);
    ops.extend([
        text(OTHER, nested),
        raw(LINK_RAW, " and a link"),
        append(OTHER, LINK_RAW),
        append(ITEM, OTHER),
    ]);
    ops
}

/// `AppKit` gives a press on a link to its label, with no look of its own under the pointer
/// too. The words beside it move the window.
#[test]
fn a_link_without_a_hover_style_is_pressed_and_moves_nothing() -> TestResult {
    let link = |hover_style| Props {
        press: true,
        hover_style,
        ..Props::default()
    };
    let menu = Props {
        context_menu: true,
        ..Props::default()
    };
    for (name, props, posts) in [
        ("plain link", link(Overlay::default()), vec!["press:65539"]),
        (
            "link with a hover look",
            link(hover_tint()),
            vec!["press:65539"],
        ),
        ("words with a menu", menu, vec![]),
    ] {
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, nested(props))?;
        let label = harness.bounds(ITEM)?;
        let on_link = (f32::from(label.right()) - 10.0, 10.0);
        harness.press(on_link);
        assert!(!harness.armed(), "{name}: the press claimed");
        harness.drag((on_link.0 + 2.0, on_link.1));
        harness.release((on_link.0 + 2.0, on_link.1));
        assert_eq!(harness.moves(), 0, "{name}");
        assert_eq!(harness.posted(), posts, "{name}");
        harness.drag_from((10.0, 10.0));
        assert_eq!(harness.moves(), 1, "beside the {name}");
        assert_eq!(harness.posted(), Vec::<String>::new());
    }
    Ok(())
}

/// Nodes no press step takes: the walk passes them and the toolbar claims, with no
/// event, focus or press, and the window moves.
#[test]
fn nodes_no_press_step_takes_claim_through_to_the_toolbar() -> TestResult {
    let hover_label = item(Props {
        hover_style: Overlay::new(Style {
            background: Some(dekto_core::Color::from([1, 2, 3, 255]).into()),
            ..Style::default()
        }),
        style: Style {
            cursor: Some(dekto_core::Cursor::Pointer),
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
        assert_eq!(harness.blocking_focus_target(), None, "{name}");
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
        entity.update(cx, |surface, cx| {
            surface.lease(cx, |renderer, core, _| {
                let tree = &mut core.tree;
                renderer.window_active(tree, false);
            });
        });
    });
    harness.drag((120.0, 20.0));
    harness.release((120.0, 20.0));
    assert_eq!(harness.moves(), 0);
    Ok(())
}

/// A first click on a toolbar behind arms a move before the window hears that it is key.
/// Hearing it ends nothing; going behind again does.
#[test]
fn a_first_click_moves_the_window_unless_it_goes_behind_again() -> TestResult {
    for (notices, moves) in [(0, 1), (1, 1), (2, 0)] {
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, toolbar(Vec::new()))?;
        harness.cx.deactivate_window();
        harness.cx.run_until_parked();
        harness.press_behind((100.0, 20.0), Modifiers::default());
        if notices > 0 {
            harness.activate();
        }
        if notices > 1 {
            harness.cx.deactivate_window();
            harness.cx.run_until_parked();
        }
        harness.drag((120.0, 20.0));
        harness.release((120.0, 20.0));
        assert_eq!(harness.moves(), moves, "{notices}");
    }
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
    assert_eq!(harness.blocking_focus_target(), Some(id(OTHER)));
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
        entity.update(cx, |surface, cx| {
            surface.core.update(cx, |core, _| {
                core.event = Rc::new(move |event| {
                    let _ = sender.try_send(event);
                });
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
                    background: Some(dekto_core::Color::from([1, 2, 3, 255]).into()),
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

/// An accessibility declaration of a button whose state is `disabled` or not.
fn button_state(disabled: bool) -> dekto_core::Accessibility {
    dekto_core::Accessibility {
        role: Some(dekto_core::AccessibilityRole::Button),
        state: dekto_core::AccessibilityState {
            disabled,
            ..dekto_core::AccessibilityState::default()
        },
        ..dekto_core::Accessibility::default()
    }
}

/// `props` declaring a disabled button, as a disabled `ToolbarItem` sends: no press,
/// no focus, no overlay and no cursor.
fn disabled(props: Props) -> Props {
    Props {
        accessibility: Some(Box::new(button_state(true))),
        ..props
    }
}

/// A patch of `node`'s accessibility declaration alone.
fn accessibility_patch(node: u64, update: Patch<dekto_core::Accessibility>) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(update)),
            ..PropsPatch::default()
        },
    }
}

fn hover_tint() -> Overlay {
    Overlay::new(Style {
        background: Some(dekto_core::Color::from([1, 2, 3, 255]).into()),
        ..Style::default()
    })
}

/// A disabled `ITEM` and the static text `OTHER` beside it in the toolbar row.
fn disabled_item_beside_a_label() -> Vec<Op> {
    toolbar(vec![
        view(ITEM, disabled(styled(sized(40.0, 30.0)))),
        append(TOOLBAR, ITEM),
        raw(RAW, "Drag the window"),
        text(OTHER, Props::default()),
        append(OTHER, RAW),
        append(TOOLBAR, OTHER),
    ])
}

/// The measured CUA-1 bug: a disabled toolbar item dragged the window. It takes the
/// press and does nothing; an enabled static label beside it still drags.
#[test]
fn a_disabled_control_in_a_region_takes_the_press_and_moves_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, disabled_item_beside_a_label())?;
    harness.press((10.0, 10.0));
    assert!(!harness.armed(), "the disabled item claimed");
    harness.drag((20.0, 70.0));
    harness.release((20.0, 70.0));
    assert_eq!(harness.moves(), 0);
    assert_eq!(harness.posted(), Vec::<String>::new());
    assert_eq!(harness.blocking_focus_target(), None);
    // A second click on it is no titlebar double-click either.
    harness.down((10.0, 10.0), 2);
    harness.release((10.0, 10.0));
    assert_eq!(harness.double_clicks(), 0);
    harness.drag_from((45.0, 5.0));
    assert_eq!(harness.moves(), 1, "the label beside it");
    harness.drag_from((300.0, 10.0));
    assert_eq!(harness.moves(), 2, "the toolbar background");
    Ok(())
}

#[test]
fn a_disabled_control_in_the_transparent_strip_moves_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        vec![
            view(ITEM, disabled(styled(sized(40.0, 30.0)))),
            append(0, ITEM),
        ],
    )?;
    assert_eq!(
        harness.read(|surface| surface.renderer.hit_regions()),
        0,
        "no region: the walk would start at the root"
    );
    harness.drag_from((10.0, 10.0));
    assert_eq!(harness.moves(), 0);
    assert_eq!(harness.posted(), Vec::<String>::new());
    harness.drag_from((300.0, 10.0));
    assert_eq!(harness.moves(), 1, "the strip beside it");
    Ok(())
}

/// Text that says it is a link and `disabled`, as a Text sends its accessibility state.
fn disabled_link() -> Props {
    Props {
        accessibility: Some(Box::new(dekto_core::Accessibility {
            role: Some(dekto_core::AccessibilityRole::Link),
            ..button_state(true)
        })),
        ..Props::default()
    }
}

/// A disabled link has no press and, without a look under the pointer, nothing that hover
/// sees. It takes the press all the same, a whole Text as well as one in a sentence, whose
/// other words move the window. JS does send a press for a Text that says it is disabled and
/// has `onPress`; that one always took it.
#[test]
fn a_disabled_link_takes_the_press_and_moves_nothing() -> TestResult {
    let whole = |props| {
        toolbar(vec![
            text(ITEM, props),
            raw(RAW, "Read more"),
            append(ITEM, RAW),
            append(TOOLBAR, ITEM),
        ])
    };
    let pressable = || Props {
        press: true,
        ..disabled_link()
    };
    let hoverable = || Props {
        hover_style: hover_tint(),
        ..disabled_link()
    };
    for (name, props, posts) in [
        ("link", disabled_link(), None),
        ("link with a hover look", hoverable(), None),
        ("link with a press", pressable(), Some("press")),
    ] {
        for (shape, node, ops) in [
            ("whole", ITEM, whole(props.clone())),
            ("in a sentence", OTHER, nested(props.clone())),
        ] {
            let mut app = TestAppContext::single();
            let mut harness = harness(&mut app, ops)?;
            let text = harness.bounds(ITEM)?;
            let on_link = (f32::from(text.right()) - 10.0, 10.0);
            harness.press(on_link);
            assert!(!harness.armed(), "{name}, {shape}: the press claimed");
            harness.drag((on_link.0 + 2.0, on_link.1));
            harness.release((on_link.0 + 2.0, on_link.1));
            assert_eq!(harness.moves(), 0, "{name}, {shape}");
            let posted: Vec<_> = posts.iter().map(|post| format!("{post}:{node}")).collect();
            assert_eq!(harness.posted(), posted, "{name}, {shape}");
            let beside = if node == OTHER { 10.0 } else { 300.0 };
            harness.drag_from((beside, 10.0));
            assert_eq!(harness.moves(), 1, "beside the {name}, {shape}");
        }
    }
    Ok(())
}

/// What is in a disabled link is disabled with it, and a disabled link in the sentence of
/// another link takes nothing from that one's press.
#[test]
fn a_disabled_link_holds_for_the_text_in_it_and_for_no_other() -> TestResult {
    const INNER: u64 = 65_542;
    const INNER_RAW: u64 = 65_543;
    let mut inside = nested(disabled_link());
    inside.extend([
        text(INNER, Props::default()),
        raw(INNER_RAW, " with more words"),
        append(INNER, INNER_RAW),
        append(OTHER, INNER),
    ]);
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, inside)?;
    let text = harness.bounds(ITEM)?;
    harness.drag_from((f32::from(text.right()) - 15.0, 10.0));
    assert_eq!(harness.moves(), 0, "the words in the link");
    harness.drag_from((10.0, 10.0));
    assert_eq!(harness.moves(), 1, "the words before it");

    let pressable = PropsPatch {
        press: Patch::Set(true),
        ..PropsPatch::default()
    };
    harness.commit(vec![patch(ITEM, pressable)])?;
    let on_link = (f32::from(text.right()) - 15.0, 10.0);
    harness.press(on_link);
    harness.release(on_link);
    assert_eq!(harness.posted(), ["press:65537"]);
    Ok(())
}

/// Hover passes over a disabled link, as it does over a disabled View.
#[test]
fn hover_resolves_to_an_enabled_ancestor_over_a_disabled_link() -> TestResult {
    let hoverable = Props {
        hover_style: hover_tint(),
        style: Style {
            cursor: Some(dekto_core::Cursor::Pointer),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        toolbar(vec![
            text(ITEM, disabled_link()),
            raw(RAW, "Read more"),
            append(ITEM, RAW),
            view(OTHER, hoverable),
            append(OTHER, ITEM),
            append(TOOLBAR, OTHER),
        ]),
    )?;
    harness.hover((10.0, 10.0));
    let hovered = harness.read(|surface| surface.renderer.hovered());
    assert_eq!(hovered.last(), Some(&id(OTHER)), "{hovered:?}");
    assert!(
        harness.read(|surface| surface.renderer.cursor()) == dekto_core::Cursor::Pointer,
        "the ancestor's cursor"
    );
    harness.drag_from((10.0, 10.0));
    assert_eq!(harness.moves(), 0);
    Ok(())
}

/// A commit of the accessibility state alone builds no paragraph anew for anything else.
#[test]
fn toggling_a_disabled_link_through_accessibility_patches_updates_the_rule() -> TestResult {
    for (shape, node, ops) in [
        ("whole", ITEM, label(false)),
        ("in a sentence", OTHER, nested(Props::default())),
    ] {
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, ops)?;
        let text = harness.bounds(ITEM)?;
        let on_link = (f32::from(text.right()) - 10.0, 10.0);
        let steps = [
            ("plain", None, 1),
            ("disabled", Some(Patch::Set(button_state(true))), 1),
            ("enabled", Some(Patch::Set(button_state(false))), 2),
            ("disabled again", Some(Patch::Set(button_state(true))), 2),
            ("reset", Some(Patch::Reset), 3),
        ];
        for (name, update, moves) in steps {
            if let Some(update) = update {
                harness.commit(vec![accessibility_patch(node, update)])?;
            }
            harness.drag_from(on_link);
            assert_eq!(harness.moves(), moves, "{shape}: {name}");
            assert_eq!(harness.posted(), Vec::<String>::new(), "{shape}: {name}");
        }
    }
    Ok(())
}

/// Accessibility-only patches skip the props refresh; the flag still follows them
/// on the next frame, through set, clear and reset.
#[test]
fn toggling_disabled_through_accessibility_patches_updates_the_rule() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, disabled_item_beside_a_label())?;
    let steps = [
        ("disabled", None, 0),
        ("enabled", Some(Patch::Set(button_state(false))), 1),
        ("disabled again", Some(Patch::Set(button_state(true))), 1),
        ("reset", Some(Patch::Reset), 2),
        (
            "disabled once more",
            Some(Patch::Set(button_state(true))),
            2,
        ),
    ];
    for (name, update, moves) in steps {
        if let Some(update) = update {
            harness.commit(vec![accessibility_patch(ITEM, update)])?;
        }
        harness.drag_from((10.0, 10.0));
        assert_eq!(harness.moves(), moves, "{name}");
        assert_eq!(harness.posted(), Vec::<String>::new(), "{name}");
    }
    Ok(())
}

/// The disabled box is not a hit region: hover, the overlay and the cursor still
/// resolve to an enabled hoverable ancestor over the disabled child.
#[test]
fn hover_resolves_to_an_enabled_ancestor_over_a_disabled_child() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        toolbar(vec![
            view(ITEM, disabled(styled(sized(40.0, 30.0)))),
            view(
                OTHER,
                Props {
                    hover_style: hover_tint(),
                    style: Style {
                        cursor: Some(dekto_core::Cursor::Pointer),
                        ..sized(100.0, 40.0)
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(TOOLBAR, OTHER),
            append(OTHER, ITEM),
        ]),
    )?;
    harness.hover((10.0, 10.0));
    let hovered = harness.read(|surface| surface.renderer.hovered());
    assert_eq!(hovered.last(), Some(&id(OTHER)), "{hovered:?}");
    assert!(
        harness.read(|surface| surface.renderer.cursor()) == dekto_core::Cursor::Pointer,
        "the ancestor's cursor"
    );
    harness.drag_from((10.0, 10.0));
    assert_eq!(
        harness.moves(),
        0,
        "the disabled child still takes the press"
    );
    harness.drag_from((60.0, 10.0));
    assert_eq!(harness.moves(), 1, "the hoverable ancestor beside it drags");
    Ok(())
}

/// Press delivery is unchanged: a disabled child of a pressable sends no press of
/// its own, and the pressable ancestor receives the press as before.
#[test]
fn a_disabled_child_receives_no_press_and_its_pressable_ancestor_still_does() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        toolbar(vec![
            view(ITEM, disabled(styled(sized(40.0, 30.0)))),
            view(OTHER, pressable(sized(100.0, 40.0))),
            append(TOOLBAR, OTHER),
            append(OTHER, ITEM),
        ]),
    )?;
    harness.press((10.0, 10.0));
    assert!(!harness.armed());
    harness.release((10.0, 10.0));
    assert_eq!(harness.posted(), ["press:65539"]);
    assert_eq!(harness.moves(), 0);
    Ok(())
}

/// A descendant region lies above the disabled box, so its claim walk meets the
/// disabled node itself, which takes the press.
#[test]
fn a_hoverable_child_of_a_disabled_control_moves_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        toolbar(vec![
            view(ITEM, disabled(styled(sized(40.0, 30.0)))),
            append(TOOLBAR, ITEM),
            view(
                OTHER,
                Props {
                    hover_style: hover_tint(),
                    ..styled(sized(20.0, 20.0))
                },
            ),
            append(ITEM, OTHER),
        ]),
    )?;
    harness.drag_from((5.0, 5.0));
    assert_eq!(harness.moves(), 0, "the hoverable child");
    harness.drag_from((30.0, 25.0));
    assert_eq!(harness.moves(), 0, "the disabled item beside its child");
    Ok(())
}

/// The box keeps its place in paint order: a modal painted above it still drags
/// from its backdrop in the strip, and a press that light-dismisses a popover above
/// it still moves nothing.
#[test]
fn a_disabled_box_lies_in_paint_order_under_layers() -> TestResult {
    let mut app = TestAppContext::single();
    let mut modal = harness(
        &mut app,
        vec![
            view(ITEM, disabled(styled(sized(40.0, 30.0)))),
            append(0, ITEM),
            view(
                LAYER,
                layer(Layer::Modal(ModalLayer::default()), Style::default()),
            ),
            append(0, LAYER),
        ],
    )?;
    modal.drag_from((10.0, 10.0));
    assert_eq!(
        modal.moves(),
        1,
        "the modal's backdrop above the disabled item"
    );

    let mut app = TestAppContext::single();
    let mut popover = harness(
        &mut app,
        toolbar(vec![
            view(ITEM, disabled(styled(sized(40.0, 30.0)))),
            append(TOOLBAR, ITEM),
            view(LAYER, popover_at(300.0, 200.0)?),
            append(0, LAYER),
        ]),
    )?;
    popover.press((10.0, 10.0));
    assert_eq!(popover.posted(), ["close:65540"]);
    popover.drag((10.0, 20.0));
    popover.release((10.0, 20.0));
    assert_eq!(
        popover.moves(),
        0,
        "the disabled item under the dismissed popover"
    );
    popover.drag_from((300.0, 10.0));
    assert_eq!(
        popover.moves(),
        1,
        "the toolbar beside it, under the same popover"
    );
    Ok(())
}

/// Cost: a tree without disabled nodes records no disabled box and the same regions
/// as before; a disabled node adds one box and no region.
#[test]
fn only_disabled_nodes_record_a_box_and_none_records_a_region() -> TestResult {
    let counts = |item: Props| -> Result<(usize, usize), Box<dyn Error>> {
        let mut ops = vec![
            view(
                ITEM,
                Props {
                    style: sized(40.0, 30.0).into(),
                    ..item
                },
            ),
            append(TOOLBAR, ITEM),
        ];
        for index in 0..3 {
            let tinted = Props {
                hover_style: hover_tint(),
                ..styled(sized(4.0, 4.0))
            };
            ops.push(view(FIRST_ROW + index, tinted));
            ops.push(append(TOOLBAR, FIRST_ROW + index));
        }
        let mut app = TestAppContext::single();
        let mut harness = harness(&mut app, toolbar(ops))?;
        Ok(harness.read(|surface| {
            (
                surface.renderer.hit_regions(),
                surface.renderer.disabled_boxes(),
            )
        }))
    };
    assert_eq!(
        counts(Props::default())?,
        (4, 0),
        "the toolbar and three tints"
    );
    assert_eq!(counts(disabled(Props::default()))?, (4, 1));
    Ok(())
}

/// A disabled child overflowing an open popover's box lies above the popover's
/// full-window region; a press there light-dismisses the popover and claims beneath,
/// as a press outside any of the popover's content does.
#[test]
fn a_disabled_box_above_a_dismissed_popover_does_not_block_its_strip() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(
        &mut app,
        vec![
            view(ITEM, disabled(styled(sized(200.0, 200.0)))),
            view(LAYER, popover_at(300.0, 0.0)?),
            append(LAYER, ITEM),
            append(0, LAYER),
        ],
    )?;
    let panel = harness
        .read(|surface| surface.renderer.painted_bounds(id(LAYER)))
        .ok_or("the popover painted")?;
    let child = harness
        .read(|surface| surface.renderer.painted_bounds(id(ITEM)))
        .ok_or("the disabled child painted")?;
    let outside = (
        f32::from(panel.right()) + 20.0,
        f32::from(panel.origin.y) + 10.0,
    );
    assert!(
        child.contains(&point(px(outside.0), px(outside.1))) && outside.1 < 52.0,
        "the child overflows the box into the strip: {panel:?} {child:?}"
    );
    assert_eq!(harness.read(|surface| surface.renderer.disabled_boxes()), 1);
    harness.press(outside);
    assert_eq!(harness.posted(), ["close:65540"]);
    harness.drag((outside.0, outside.1 + 10.0));
    harness.release((outside.0, outside.1 + 10.0));
    assert_eq!(harness.moves(), 1);
    Ok(())
}

/// A press whose release never arrived leaves its drag claimed; the next press's window
/// move claim ends it, with the `slide_end` it owes, and only the window follows the
/// pointer.
#[test]
fn a_claim_ends_a_drag_whose_release_never_arrived() -> TestResult {
    let mut app = TestAppContext::single();
    let mut harness = harness(&mut app, created(slider()))?;
    let value = |harness: &mut Harness| {
        harness.read_with(|surface, cx| {
            surface
                .tree(cx)
                .slider_state(id(ITEM))
                .map(dekto_core::SliderState::value)
        })
    };
    harness.press((10.0, 10.0));
    assert!(harness.posted().contains(&"slide_start:65537".to_owned()));
    let pressed = value(&mut harness);
    harness.press((300.0, 20.0));
    assert!(harness.armed());
    assert_eq!(harness.posted(), ["SlideEnd"]);
    harness.drag((310.0, 20.0));
    harness.release((310.0, 20.0));
    assert_eq!(harness.moves(), 1);
    assert_eq!(
        value(&mut harness),
        pressed,
        "the slider followed the pointer"
    );
    assert!(harness.posted().is_empty());
    Ok(())
}
