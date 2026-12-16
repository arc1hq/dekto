//! The text-field focus ring (TI-1) through the production element in GPUI's scale-2
//! test window: an editable single-line input rings its visible field box after a click
//! as well as after Tab, as `NSTextField`, `NSSearchField` and `NSComboBox` do, while
//! a button and a read-only input keep the keyboard-only rule. A multiline input has no
//! ring, as a text view has none, but a focus style it declares applies after a click too.
use super::support::{TestWindow, logical, rgba8, test_window_harness};
use super::{fixtures::*, *};
use crate::selection_colors::SelectionColors;
use crate::tests::support::bounds;
use dekto_core::{
    Align, Color, Combobox, Direction, Edges, Finite, Layer, ModalLayer, Overlay, Patch,
    PropsPatch, TextInputPatch, TextInputProps,
};
use gpui::{Hsla, Pixels};

/// A padded column holding every control, so no ring reaches the window edge.
const PARENT: u64 = 65_536;

/// A ComboBox-shaped field box: a bordered row holding `INPUT` and `CHEVRON`.
const FIELD: u64 = 65_537;

/// The borderless, transparent input inside `FIELD`, linked to `CHEVRON`.
const INPUT: u64 = 65_538;

/// `FIELD`'s chevron button, outside Tab order.
const CHEVRON: u64 = 65_539;

/// A bordered input that is its own field box.
const PLAIN: u64 = 65_540;

/// A focusable button.
const BUTTON: u64 = 65_541;

const GREY: Color = Color {
    r: 198,
    g: 198,
    b: 200,
    a: 255,
};

const WHITE: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 255,
};

/// What JS sends for `backgroundColor: "transparent"`, as `SearchField` and `ComboBox`
/// style their input.
const TRANSPARENT: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

/// The ring colour of the test window, which has no `AppKit` view to resolve one.
const RING: Hsla = SelectionColors::FALLBACK.stepper.ring;

/// A `width` × `height` box with a 1-point grey border, `radius` corners and a white
/// fill: the look of a native bezel.
fn bezel(width: f64, height: f64, radius: f64) -> Style {
    Style {
        border_width: Some(dekto_core::Edges::all(number(1.0))),
        border_color: Some(GREY.into()),
        border_radius: Some(dekto_core::Corners::all(number(radius))),
        background: Some(WHITE.into()),
        ..sized(width, height)
    }
}

fn input(node: u64, style: Style, combobox: Option<Combobox>) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            props: Props {
                focusable: true.into(),
                style: style.into(),
                ..Props::default()
            },
            combobox: combobox.map(Box::new),
            ..TextInputProps::default()
        })),
    }
}

/// The scene every test starts from: `FIELD` at (10, 10), 200 × 22 with radius 6;
/// `PLAIN` at (10, 42), 200 × 22 with radius 5; `BUTTON` at (10, 74), 80 × 22.
fn scene(plain: Style) -> Vec<Op> {
    vec![
        view(
            PARENT,
            styled(Style {
                direction: Some(Direction::Column),
                align: Some(Align::Start),
                gap: Some(number(10.0)),
                padding: Some(Edges {
                    top: number(10.0),
                    right: number(10.0),
                    bottom: number(10.0),
                    left: number(10.0),
                }),
                ..Style::default()
            }),
        ),
        append(0, PARENT),
        view(
            FIELD,
            styled(Style {
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                ..bezel(200.0, 22.0, 6.0)
            }),
        ),
        append(PARENT, FIELD),
        input(
            INPUT,
            Style {
                grow: Some(number(1.0)),
                height: Some(points(20.0)),
                border_width: Some(dekto_core::Edges::all(number(0.0))),
                background: Some(TRANSPARENT.into()),
                ..Style::default()
            },
            Some(Combobox {
                list: None,
                button: Some(id(CHEVRON)),
            }),
        ),
        append(FIELD, INPUT),
        view(
            CHEVRON,
            Props {
                press: true,
                style: sized(20.0, 18.0).into(),
                ..Props::default()
            },
        ),
        append(FIELD, CHEVRON),
        input(PLAIN, plain, None),
        append(PARENT, PLAIN),
        view(
            BUTTON,
            Props {
                focusable: true.into(),
                press: true,
                style: sized(80.0, 22.0).into(),
                ..Props::default()
            },
        ),
        append(PARENT, BUTTON),
    ]
}

/// An accessibility declaration whose only content is the disabled state.
fn disabled_state(disabled: bool) -> dekto_core::Accessibility {
    dekto_core::Accessibility {
        state: dekto_core::AccessibilityState {
            disabled,
            ..dekto_core::AccessibilityState::default()
        },
        ..dekto_core::Accessibility::default()
    }
}

fn patch_input(node: u64, input: TextInputPatch) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            input: Some(Box::new(input)),
            ..PropsPatch::default()
        },
    }
}

/// The ring around a box at (`x`, `y`), `width` × `height` with corner `radius`: 2
/// points outside it to 1.5 inside, its outer corners 2.75 rounder than the box's, as
/// `AppKit`'s (CB-FIX-4). The scene's radii leave the ring's own clamp untouched.
fn ring_around(x: f32, y: f32, width: f32, height: f32, radius: f32) -> (Bounds<Pixels>, f32, f32) {
    (
        bounds(x - 2.0, y - 2.0, width + 4.0, height + 4.0),
        3.5,
        radius + 2.75,
    )
}

fn field_ring() -> (Bounds<Pixels>, f32, f32) {
    ring_around(10.0, 10.0, 200.0, 22.0, 6.0)
}

fn plain_ring() -> (Bounds<Pixels>, f32, f32) {
    ring_around(10.0, 42.0, 200.0, 22.0, 5.0)
}

struct Window {
    base: TestWindow,
}

test_window_harness!(Window);

impl Window {
    /// An active window holding `ops`. The test platform starts with no active window.
    fn new(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut window = Self::inactive(app, ops)?;
        super::activate(&mut window.cx);
        Ok(window)
    }

    /// A window holding `ops`, left inactive as the test platform opens it.
    fn inactive(app: &mut TestAppContext, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut window = Self {
            base: TestWindow::open_inactive(app),
        };
        window.commit(ops)?;
        Ok(window)
    }

    /// [`TestWindow::commit`], then settles the executor, even after a rejected batch.
    fn commit(&mut self, ops: Vec<Op>) -> Result<(), dekto_core::ApplyError> {
        let result = self.base.commit(ops);
        self.cx.run_until_parked();
        result
    }

    /// [`TestWindow::click`], then settles the executor.
    fn click(&mut self, x: f32, y: f32) {
        self.base.click((x, y));
        self.cx.run_until_parked();
    }

    /// [`TestWindow::key`], then settles the executor.
    fn key(&mut self, name: &str) {
        self.base.key(name);
        self.cx.run_until_parked();
    }

    /// Focus and blur events delivered since the last call, labelled.
    fn focus_events(&mut self) -> Vec<String> {
        self.events
            .take()
            .iter()
            .filter_map(|event| match &event.kind {
                EventKind::Focus => Some(format!("focus:{}", event.node.get())),
                EventKind::Blur => Some(format!("blur:{}", event.node.get())),
                _ => None,
            })
            .collect()
    }

    fn focus_ring_on(&mut self, node: u64) -> bool {
        self.read(|surface| surface.renderer.focus_ring_on(id(node)))
    }

    /// Focus rings of the latest frame: a clear fill and a border in `RING`, with the
    /// border width and corner radius, in logical points. GPUI emits a border-only quad
    /// as several strips that keep its bounds; each ring is listed once.
    fn rings(&mut self) -> Vec<(Bounds<Pixels>, f32, f32)> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    quad.border_color == RING
                        && quad
                            .background
                            .as_solid()
                            .is_some_and(|solid| solid.a == 0.0)
                })
                .map(|quad| {
                    (
                        logical(quad.bounds, scale),
                        quad.border_widths.top.0 / scale,
                        quad.corner_radii.top_left.0 / scale,
                    )
                })
                .fold(Vec::new(), |mut rings, ring| {
                    if !rings.contains(&ring) {
                        rings.push(ring);
                    }
                    rings
                })
        })
    }

    /// Bounds of the latest frame's quads bordered in `color`, in logical points.
    fn bordered(&mut self, color: Color) -> Vec<Bounds<Pixels>> {
        self.cx.update(|window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| rgba8(quad.border_color) == color)
                .map(|quad| logical(quad.bounds, scale))
                .fold(Vec::new(), |mut found, bounds| {
                    if !found.contains(&bounds) {
                        found.push(bounds);
                    }
                    found
                })
        })
    }

    /// Paint order of the latest frame: the index of the first quad bordered in
    /// `color`, and of the first ring quad.
    fn first_border_and_ring(&mut self, color: Color) -> (Option<usize>, Option<usize>) {
        self.cx.update(|window, _| {
            let quads = window.painted_quads();
            (
                quads
                    .iter()
                    .position(|quad| rgba8(quad.border_color) == color),
                quads.iter().position(|quad| quad.border_color == RING),
            )
        })
    }
}

#[test]
fn a_click_rings_a_text_field_but_not_a_button() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    assert_eq!(window.rings(), []);
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert!(window.focus_ring_on(PLAIN));
    assert_eq!(window.rings(), [plain_ring()]);
    // AppKit draws the ring over the bezel line, so it paints after the border.
    let (border, ring) = window.first_border_and_ring(GREY);
    assert!(border.is_some() && ring.is_some() && border < ring);
    window.click(50.0, 85.0);
    assert_eq!(window.focus_events(), ["blur:65540", "focus:65541"]);
    assert!(!window.focus_ring_on(BUTTON));
    assert_eq!(window.rings(), []);
    Ok(())
}

#[test]
fn the_combobox_ring_surrounds_the_field_box_and_the_chevron_rings_it_too() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    window.click(50.0, 21.0);
    assert_eq!(window.focus_events(), ["focus:65538"]);
    // The field box, not the borderless input inside it nor the chevron.
    assert_eq!(window.rings(), [field_ring()]);
    window.click(50.0, 53.0);
    assert_eq!(window.rings(), [plain_ring()]);
    window.focus_events();
    // A press on the chevron focuses its input, and the field box rings again.
    window.click(200.0, 21.0);
    assert_eq!(window.focus_events(), ["blur:65540", "focus:65538"]);
    assert_eq!(window.rings(), [field_ring()]);
    Ok(())
}

#[test]
fn tab_rings_the_field_box_too() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    window.key("tab");
    assert_eq!(window.focus_events(), ["focus:65538"]);
    assert_eq!(window.rings(), [field_ring()]);
    window.key("tab");
    assert_eq!(window.rings(), [plain_ring()]);
    // A button stays unringed after Tab here only because it declares no focus style.
    window.key("tab");
    assert_eq!(window.rings(), []);
    Ok(())
}

#[test]
fn an_inactive_window_hides_the_ring_and_activation_restores_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    window.click(50.0, 21.0);
    window.focus_events();
    assert_eq!(window.rings(), [field_ring()]);
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert!(!window.focus_ring_on(INPUT));
    assert_eq!(window.rings(), []);
    window.cx.update(|window, _| window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(window.rings(), [field_ring()]);
    assert!(window.focus_events().is_empty(), "no events for activation");
    Ok(())
}

#[test]
fn a_window_opened_inactive_draws_no_ring_until_its_first_activation() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::inactive(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    // The creation-time sync posts nothing and arms no timer.
    assert!(window.events.borrow().is_empty());
    let (tooltip, date) = window.base.cx.update(|_, cx| {
        let surface = window.base.entity.read(cx);
        (surface.tooltip_timer.starts, surface.date_timer.starts)
    });
    assert_eq!((tooltip, date), (0, 0));
    window.key("tab");
    assert_eq!(window.focus_events(), ["focus:65538"]);
    assert!(!window.focus_ring_on(INPUT));
    assert_eq!(window.rings(), []);
    super::activate(&mut window.cx);
    assert_eq!(window.rings(), [field_ring()]);
    assert!(window.focus_events().is_empty(), "no events for activation");
    Ok(())
}

/// The declaration of `PLAIN` in a `scene`.
fn plain(ops: &mut [Op]) -> &mut TextInputProps {
    let Some(Op::Create {
        kind: Kind::TextInput(plain),
        ..
    }) = ops
        .iter_mut()
        .find(|op| matches!(op, Op::Create { id: created, .. } if *created == id(PLAIN)))
    else {
        unreachable!("the scene creates PLAIN as a TextInput");
    };
    plain
}

fn red_border() -> Overlay {
    Overlay::new(Style {
        border_color: Some(RED.into()),
        ..Style::default()
    })
}

#[test]
fn a_read_only_input_takes_no_ring_from_a_click() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    window.commit(vec![patch_input(
        PLAIN,
        TextInputPatch {
            editable: Patch::Set(false),
            ..TextInputPatch::default()
        },
    )])?;
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert!(!window.focus_ring_on(PLAIN));
    assert_eq!(window.rings(), []);
    // Making the focused input editable rings it in that commit, and back again.
    window.commit(vec![patch_input(
        PLAIN,
        TextInputPatch {
            editable: Patch::Set(true),
            ..TextInputPatch::default()
        },
    )])?;
    assert_eq!(window.rings(), [plain_ring()]);
    window.commit(vec![patch_input(
        PLAIN,
        TextInputPatch {
            editable: Patch::Set(false),
            ..TextInputPatch::default()
        },
    )])?;
    assert_eq!(window.rings(), []);
    assert!(window.focus_events().is_empty());
    Ok(())
}

#[test]
fn a_multiline_input_has_no_ring_but_its_focus_style_applies_after_a_click() -> TestResult {
    let multiline = || {
        dekto_core::Multiline::new(dekto_core::InputEnter::Newline, 1, None).expect("test config")
    };
    let mut app = TestAppContext::single();
    let mut ops = scene(bezel(200.0, 22.0, 5.0));
    plain(&mut ops).multiline = Some(multiline());
    let mut window = Window::new(&mut app, ops)?;
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert_eq!(window.rings(), [], "after a click");
    // Back to the field by the keyboard, which shows focus on every control.
    window.key("tab");
    window.key("shift-tab");
    assert_eq!(window.rings(), [], "after Tab");

    let mut app = TestAppContext::single();
    let mut ops = scene(bezel(200.0, 22.0, 5.0));
    let field = plain(&mut ops);
    field.multiline = Some(multiline());
    field.props.focus_style = red_border();
    let mut window = Window::new(&mut app, ops)?;
    window.click(50.0, 53.0);
    assert_eq!(window.bordered(RED), [bounds(10.0, 42.0, 200.0, 22.0)]);
    assert_eq!(window.rings(), []);
    // As on a single-line field, it leaves with the window's activation and with focus,
    // and a read-only field has it from the keyboard alone.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(window.bordered(RED), []);
    window.cx.update(|window, _| window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(window.bordered(RED), [bounds(10.0, 42.0, 200.0, 22.0)]);
    window.commit(vec![patch_input(
        PLAIN,
        TextInputPatch {
            editable: Patch::Set(false),
            ..TextInputPatch::default()
        },
    )])?;
    assert_eq!(window.bordered(RED), []);
    Ok(())
}

type Configure = fn(&mut TextInputProps);

/// `PLAIN` with the native frame and no style but its size: 200 × 24 at (10, 42).
fn framed_scene(configure: impl FnOnce(&mut TextInputProps)) -> Vec<Op> {
    let mut ops = scene(sized(200.0, 24.0));
    let field = plain(&mut ops);
    field.frame = true;
    configure(field);
    ops
}

#[test]
fn a_framed_input_is_ringed_at_its_frame_as_any_bezel_is() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, framed_scene(|_| {}))?;
    assert_eq!(window.rings(), []);
    window.click(50.0, 53.0);
    let ring = ring_around(10.0, 42.0, 200.0, 24.0, 6.375);
    assert_eq!(window.rings(), [ring]);
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(window.rings(), []);
    window.cx.update(|window, _| window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(window.rings(), [ring]);

    let configure: [(&str, Configure); 3] = [
        ("read-only", |field| field.editable = false),
        ("disabled", |field| {
            field.props.accessibility = Some(Box::new(disabled_state(true)));
        }),
        ("with a focus style", |field| {
            field.props.focus_style = red_border();
        }),
    ];
    for (name, configure) in configure {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, framed_scene(configure))?;
        window.click(50.0, 53.0);
        assert_eq!(window.rings(), [], "{name}");
    }
    Ok(())
}

#[test]
fn a_declared_disabled_input_takes_no_ring_until_it_is_enabled() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    let accessibility = |disabled: bool| Op::Patch {
        id: id(PLAIN),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(disabled_state(disabled)))),
            ..PropsPatch::default()
        },
    };
    window.commit(vec![accessibility(true)])?;
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert!(!window.focus_ring_on(PLAIN));
    assert_eq!(window.rings(), []);
    // An accessibility patch alone re-reads the field, in that commit.
    window.commit(vec![accessibility(false)])?;
    assert_eq!(window.rings(), [plain_ring()]);
    window.commit(vec![accessibility(true)])?;
    assert_eq!(window.rings(), []);
    assert!(window.focus_events().is_empty());
    Ok(())
}

#[test]
fn a_declared_focus_style_applies_after_a_click_instead_of_the_ring() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = scene(bezel(200.0, 22.0, 5.0));
    plain(&mut ops).props.focus_style = red_border();
    let mut window = Window::new(&mut app, ops)?;
    assert_eq!(window.bordered(RED), []);
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert_eq!(window.bordered(RED), [bounds(10.0, 42.0, 200.0, 22.0)]);
    assert_eq!(window.rings(), []);
    // Like the ring, the overlay leaves with the window's activation and comes back.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(window.bordered(RED), []);
    window.cx.update(|window, _| window.activate_window());
    window.cx.run_until_parked();
    assert_eq!(window.bordered(RED), [bounds(10.0, 42.0, 200.0, 22.0)]);
    window.click(50.0, 85.0);
    assert_eq!(window.bordered(RED), []);
    Ok(())
}

#[test]
fn a_modal_opened_after_a_click_in_a_field_keeps_its_button_unringed() -> TestResult {
    const MODAL: u64 = 65_542;
    const ACTION: u64 = 65_543;
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    window.click(50.0, 21.0);
    window.focus_events();
    assert_eq!(window.rings(), [field_ring()]);
    window.commit(vec![
        view(
            MODAL,
            Props {
                view: Layer::Modal(ModalLayer {
                    open: true,
                    ..ModalLayer::default()
                })
                .into(),
                ..Props::default()
            },
        ),
        append(0, MODAL),
        view(
            ACTION,
            Props {
                focusable: true.into(),
                press: true,
                focus_style: Overlay::new(Style {
                    border_color: Some(RED.into()),
                    border_width: Some(dekto_core::Edges::all(number(2.0))),
                    ..Style::default()
                }),
                style: sized(80.0, 22.0).into(),
                ..Props::default()
            },
        ),
        append(MODAL, ACTION),
    ])?;
    assert_eq!(window.focus_events(), ["blur:65538", "focus:65543"]);
    // Modal initial focus inherits keyboard modality, which a click never set.
    assert!(!window.focus_ring_on(ACTION));
    assert_eq!(window.bordered(RED), []);
    assert_eq!(window.rings(), []);
    Ok(())
}

#[test]
fn an_appkit_bezel_radius_gives_appkits_ring_radius() -> TestResult {
    // CUA-4's captures fit AppKit's text-field bezel as a 6.375 pt corner and its ring
    // as a 9.125 pt one, the radii ComboBox declares and draws. (SearchField's ends are
    // round; the pill test below covers its ring.)
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 6.375)))?;
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert_eq!(
        window.rings(),
        [(bounds(8.0, 40.0, 204.0, 26.0), 3.5, 9.125)]
    );
    Ok(())
}

#[test]
fn a_pill_field_clamps_the_ring_radius_to_half_its_height() -> TestResult {
    // An 11 pt radius on a 22 pt box is a pill; 11 + 2.75 would exceed half the
    // 26 pt ring, and `Window::paint_quad` passes radii to the shader unclamped.
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 11.0)))?;
    window.click(50.0, 53.0);
    assert_eq!(window.focus_events(), ["focus:65540"]);
    assert_eq!(
        window.rings(),
        [(bounds(8.0, 40.0, 204.0, 26.0), 3.5, 13.0)]
    );
    Ok(())
}

/// Clockwise logical-point margins, negative ones included.
fn margin(
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
) -> Result<Edges<dekto_core::MarginEdge>, Box<dyn Error>> {
    Ok(super::support::margins([
        Finite::new(top)?,
        Finite::new(right)?,
        Finite::new(bottom)?,
        Finite::new(left)?,
    ]))
}

#[test]
fn the_combobox_bezel_overflows_its_24_pt_frame_by_1_and_the_ring_lands_on_it() -> TestResult {
    // `combo-box.ts`'s three boxes (CB-FIX-4): the outer box is AppKit's 200 x 24 frame,
    // the anchor the popup frame, and the field the 202 x 26 bezel drawn 1 pt outside the
    // frame on every side, as NSComboBox draws it. `NEXT` follows the frame, not the
    // bezel, so the next sibling sits 24 pt (plus the gap) below.
    const COLUMN: u64 = 65_550;
    const OUTER: u64 = 65_551;
    const ANCHOR: u64 = 65_552;
    const BEZEL: u64 = 65_553;
    const TEXT: u64 = 65_554;
    const NEXT: u64 = 65_555;
    let mut app = TestAppContext::single();
    let ops = vec![
        view(
            COLUMN,
            styled(Style {
                direction: Some(Direction::Column),
                align: Some(Align::Start),
                gap: Some(number(10.0)),
                padding: Some(Edges {
                    top: number(10.0),
                    right: number(10.0),
                    bottom: number(10.0),
                    left: number(10.0),
                }),
                ..Style::default()
            }),
        ),
        append(0, COLUMN),
        view(
            OUTER,
            styled(Style {
                width: Some(points(200.0)),
                ..Style::default()
            }),
        ),
        append(COLUMN, OUTER),
        view(
            ANCHOR,
            styled(Style {
                margin: Some(margin(1.0, 2.0, 1.0, -10.0)?),
                padding: Some(Edges {
                    top: number(0.0),
                    right: number(0.0),
                    bottom: number(0.0),
                    left: number(9.0),
                }),
                ..Style::default()
            }),
        ),
        append(OUTER, ANCHOR),
        view(
            BEZEL,
            styled(Style {
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                height: Some(points(26.0)),
                margin: Some(margin(-2.0, -3.0, -2.0, 0.0)?),
                border_width: Some(dekto_core::Edges::all(number(1.0))),
                border_color: Some(GREY.into()),
                border_radius: Some(dekto_core::Corners::all(number(6.375))),
                background: Some(WHITE.into()),
                ..Style::default()
            }),
        ),
        append(ANCHOR, BEZEL),
        input(
            TEXT,
            Style {
                grow: Some(number(1.0)),
                height: Some(points(20.0)),
                border_width: Some(dekto_core::Edges::all(number(0.0))),
                background: Some(TRANSPARENT.into()),
                ..Style::default()
            },
            None,
        ),
        append(BEZEL, TEXT),
        input(NEXT, bezel(200.0, 22.0, 5.0), None),
        append(COLUMN, NEXT),
    ];
    let mut window = Window::new(&mut app, ops)?;
    assert_eq!(
        window.bordered(GREY),
        [
            bounds(9.0, 9.0, 202.0, 26.0),
            bounds(10.0, 44.0, 200.0, 22.0)
        ]
    );
    window.click(50.0, 22.0);
    assert_eq!(window.focus_events(), ["focus:65554"]);
    // TI-1's extent around the drawn bezel, with AppKit's 9.125 pt outer corner.
    assert_eq!(
        window.rings(),
        [(bounds(7.0, 7.0, 206.0, 30.0), 3.5, 9.125)]
    );
    Ok(())
}

#[test]
fn an_input_with_only_a_bottom_border_is_its_own_ring_box() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, scene(bezel(200.0, 22.0, 5.0)))?;
    // The borderless input inside the field box draws a visible bottom line: any side
    // wider than zero in a visible colour paints a border, so the ring leaves the field
    // box for the input itself.
    window.commit(vec![Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    grow: Some(number(1.0)),
                    height: Some(points(20.0)),
                    border_width: Some(Edges::from([
                        number(0.0),
                        number(0.0),
                        number(1.0),
                        number(0.0),
                    ])),
                    border_color: Some(RED.into()),
                    border_radius: Some(dekto_core::Corners::from([
                        number(0.0),
                        number(0.0),
                        number(3.0),
                        number(3.0),
                    ])),
                    background: Some(TRANSPARENT.into()),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    window.click(50.0, 21.0);
    assert_eq!(window.focus_events(), ["focus:65538"]);
    // Each outer corner is the input's own corner there plus 2.75.
    let corners = window.cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.border_color == RING)
            .map(|quad| quad.corner_radii.map(|radius| radius.0 / scale))
    });
    assert_eq!(
        corners,
        Some(gpui::Corners {
            top_left: 2.75,
            top_right: 2.75,
            bottom_right: 5.75,
            bottom_left: 5.75,
        })
    );
    let input = window.bounds(INPUT)?;
    assert_eq!(
        window.rings(),
        [ring_around(
            f32::from(input.origin.x),
            f32::from(input.origin.y),
            f32::from(input.size.width),
            f32::from(input.size.height),
            0.0,
        )]
    );
    // A transparent bottom line paints nothing: the field box rings again.
    window.commit(vec![Op::Patch {
        id: id(INPUT),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    grow: Some(number(1.0)),
                    height: Some(points(20.0)),
                    border_width: Some(Edges::from([
                        number(0.0),
                        number(0.0),
                        number(1.0),
                        number(0.0),
                    ])),
                    border_color: Some(TRANSPARENT.into()),
                    background: Some(TRANSPARENT.into()),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }])?;
    assert_eq!(window.rings(), [field_ring()]);
    Ok(())
}
