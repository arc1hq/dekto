//! The system's focus ring round a control that declares `focus_ring` (hue-11e), through the
//! production element in GPUI's scale-2 test window: which box has it, when it shows, and
//! where a clip leaves it room. Text fields have theirs in `field_ring`, a slider's thumb and
//! a stepper's face in `slider` and `stepper_paint`.
use super::support::{TestWindow, bounds, logical};
use super::{fixtures::*, *};
use crate::{retained::a11y::AccessibilityAction, selection_colors::SelectionColors};
use dekto_core::{
    Accessibility, AccessibilityRole, Corners, Edges, FocusGroup, Layer, Overflow, Overlay, Patch,
    PropsPatch, SheetLayer, SliderProps, StepperProps, TextInputProps, ViewPatch,
};
use gpui::{Hsla, Pixels};

/// A padded View at (20, 20), so no ring in it reaches the window's edge.
const PAGE: u64 = 65_536;
const OUTER: u64 = 65_537;
const GROUP: u64 = 65_538;
const CONTROL: u64 = 65_539;
const MARK: u64 = 65_540;
const LABEL: u64 = 65_541;
const OTHER: u64 = 65_542;
const SHEET: u64 = 65_543;

const RING: Hsla = SelectionColors::FALLBACK.stepper.ring;

/// A ring and its outer corner radii, clockwise from the top left one.
type Drawn = (Bounds<Pixels>, [f32; 4]);

/// The one ring of the latest frame, with its band of 3.5 points on every side.
fn ring(window: &mut TestWindow) -> Option<Drawn> {
    window.cx.update(|window, _| {
        let scale = window.scale_factor();
        let mut rings: Vec<_> = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.border_color == RING)
            .map(|quad| {
                let widths = quad.border_widths;
                assert_eq!(widths, gpui::Edges::all(gpui::ScaledPixels(3.5 * scale)));
                let corners = quad.corner_radii;
                (
                    logical(quad.bounds, scale),
                    [
                        corners.top_left,
                        corners.top_right,
                        corners.bottom_right,
                        corners.bottom_left,
                    ]
                    .map(|radius| radius.0 / scale),
                )
            })
            .collect();
        // GPUI draws a border-only quad as strips that keep its bounds.
        rings.dedup();
        assert!(rings.len() < 2, "one ring a frame: {rings:?}");
        rings.pop()
    })
}

/// The ring of a whole box: 3 points outside it, its corners concentric with the box's.
#[expect(clippy::unnecessary_wraps, reason = "compared with `ring`")]
fn around(x: f32, y: f32, width: f32, height: f32, radius: f32) -> Option<Drawn> {
    Some((
        bounds(x - 3.0, y - 3.0, width + 6.0, height + 6.0),
        [radius + 3.0; 4],
    ))
}

fn rounded(width: f64, height: f64, radius: f64) -> Style {
    Style {
        border_radius: Some(Corners::all(number(radius))),
        shrink: Some(number(0.0)),
        ..sized(width, height)
    }
}

fn ringed(mut props: Props) -> Props {
    props.focus_ring = true;
    props
}

/// A focusable, pressable box.
fn control_box(style: Style) -> Props {
    Props {
        focusable: true.into(),
        ..pressable(style)
    }
}

fn page(children: Vec<Op>) -> Vec<Op> {
    let mut ops = vec![
        view(
            PAGE,
            styled(Style {
                padding: Some(Edges::all(number(20.0))),
                ..sized(400.0, 300.0)
            }),
        ),
        append(0, PAGE),
    ];
    ops.extend(children);
    ops
}

/// A key window holding `children` in a page.
fn open(app: &mut TestAppContext, children: Vec<Op>) -> Result<TestWindow, Box<dyn Error>> {
    let mut window = TestWindow::new(app, page(children))?.parking();
    window.activate();
    window.cx.run_until_parked();
    Ok(window)
}

/// An 80 × 24 button of radius 6 at (20, 20) that declares the ring, and a 40 × 24 one
/// beside it that does not.
fn buttons() -> Vec<Op> {
    vec![
        view(OUTER, styled(Style::default())),
        append(PAGE, OUTER),
        view(CONTROL, ringed(control_box(rounded(80.0, 24.0, 6.0)))),
        append(OUTER, CONTROL),
        view(OTHER, control_box(rounded(40.0, 24.0, 6.0))),
        append(OUTER, OTHER),
    ]
}

fn declare(node: u64, focus_ring: Patch<bool>) -> Op {
    patch(
        node,
        PropsPatch {
            view: ViewPatch {
                focus_ring,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// Runs `act` with no commit, and asserts that it asked for a frame by itself and that the
/// frame laid nothing out, measured nothing and converted no style.
fn paints_only(window: &mut TestWindow, act: impl FnOnce(&mut TestWindow)) {
    let (frames, before) = (window.frames(), window.counters());
    act(window);
    window.cx.run_until_parked();
    assert!(window.frames() > frames, "no frame was asked for");
    let work = window.counters() - before;
    assert_eq!(
        (work.layout_writes, work.measures, work.shapes, work.styled),
        (0, 0, 0, 0)
    );
}

#[test]
fn a_key_rings_the_control_with_no_commit_and_no_layout_and_a_click_does_not() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, buttons())?;
    let whole = around(20.0, 20.0, 80.0, 24.0, 6.0);
    assert_eq!(ring(&mut window), None);
    paints_only(&mut window, |window| window.key("tab"));
    assert_eq!(window.focus_target(), Some(id(CONTROL)));
    assert_eq!(ring(&mut window), whole);
    // The next control declares no ring and has no other look either.
    paints_only(&mut window, |window| window.key("tab"));
    assert_eq!(window.focus_target(), Some(id(OTHER)));
    assert_eq!(ring(&mut window), None);
    // A click focuses the first one again, with nothing drawn round it.
    paints_only(&mut window, |window| window.click((40.0, 30.0)));
    assert_eq!(window.focus_target(), Some(id(CONTROL)));
    assert_eq!(ring(&mut window), None);
    // The next key shows where the focus is, as for every look of the focus, and a click
    // on the other control takes it away.
    paints_only(&mut window, |window| window.key("a"));
    assert_eq!(ring(&mut window), whole);
    let other = window.bounds(OTHER)?.center();
    paints_only(&mut window, |window| window.click(other));
    assert_eq!(window.focus_target(), Some(id(OTHER)));
    assert_eq!(ring(&mut window), None);
    Ok(())
}

#[test]
fn the_ring_goes_and_comes_with_the_key_window() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, buttons())?;
    window.key("tab");
    let whole = around(20.0, 20.0, 80.0, 24.0, 6.0);
    assert_eq!(ring(&mut window), whole);
    paints_only(&mut window, |window| window.cx.deactivate_window());
    assert_eq!(ring(&mut window), None);
    paints_only(&mut window, TestWindow::activate);
    assert_eq!(ring(&mut window), whole);
    Ok(())
}

#[test]
fn a_commit_that_gives_or_takes_the_ring_of_the_focused_control_shows_at_once() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, buttons())?;
    window.key("tab");
    for (declared, expected) in [
        (Patch::Reset, None),
        (Patch::Set(true), around(20.0, 20.0, 80.0, 24.0, 6.0)),
    ] {
        paints_only(&mut window, |window| {
            window
                .commit(vec![declare(CONTROL, declared)])
                .unwrap_or_else(|error| panic!("{error}"));
        });
        assert_eq!(ring(&mut window), expected);
    }
    Ok(())
}

#[test]
fn a_focus_style_of_the_controls_own_replaces_the_ring() -> TestResult {
    let mut app = TestAppContext::single();
    let mut props = ringed(control_box(rounded(80.0, 24.0, 6.0)));
    props.focus_style = Overlay::new(Style {
        background: Some(GREEN.into()),
        ..Style::default()
    });
    let mut window = open(&mut app, vec![view(CONTROL, props), append(PAGE, CONTROL)])?;
    window.key("tab");
    assert_eq!(window.fill(CONTROL), Some(super::support::hsla(GREEN)));
    assert_eq!(ring(&mut window), None);
    Ok(())
}

const GREEN: dekto_core::Color = dekto_core::Color {
    r: 0,
    g: 255,
    b: 0,
    a: 255,
};

/// `OUTER` 200 × 100 of radius 2 at (20, 20) around `GROUP` 180 × 80 of radius 4 around
/// `CONTROL` 100 × 40 of radius 8 around `MARK` 14 × 14 of radius 5 and `LABEL`. `grouped`
/// makes `GROUP` a focus group; `declares` are the nodes with the ring.
fn nested(grouped: bool, declares: &[u64]) -> Vec<Op> {
    let props = |node: u64, props: Props| {
        if declares.contains(&node) {
            ringed(props)
        } else {
            props
        }
    };
    let mut group = styled(rounded(180.0, 80.0, 4.0));
    group.focus_group = grouped.then(FocusGroup::default);
    vec![
        view(OUTER, props(OUTER, styled(rounded(200.0, 100.0, 2.0)))),
        append(PAGE, OUTER),
        view(GROUP, props(GROUP, group)),
        append(OUTER, GROUP),
        view(
            CONTROL,
            props(CONTROL, control_box(rounded(100.0, 40.0, 8.0))),
        ),
        append(GROUP, CONTROL),
        view(MARK, props(MARK, styled(rounded(14.0, 14.0, 5.0)))),
        append(CONTROL, MARK),
        view(LABEL, props(LABEL, styled(sized(50.0, 14.0)))),
        append(CONTROL, LABEL),
    ]
}

#[test]
fn the_ring_goes_round_the_control_its_mark_its_group_or_the_groups_parent() -> TestResult {
    let outer = around(20.0, 20.0, 200.0, 100.0, 2.0);
    let group = around(20.0, 20.0, 180.0, 80.0, 4.0);
    let control = around(20.0, 20.0, 100.0, 40.0, 8.0);
    let mark = around(20.0, 20.0, 14.0, 14.0, 5.0);
    let cases: [(bool, &[u64], Option<Drawn>); 10] = [
        (true, &[CONTROL], control),
        (true, &[MARK], mark),
        (true, &[GROUP], group),
        (true, &[OUTER], outer),
        // The nearest wins, in that order.
        (true, &[OUTER, GROUP, CONTROL, MARK], control),
        (true, &[OUTER, GROUP, MARK], mark),
        (true, &[OUTER, GROUP], group),
        // Only the first child is a control's mark, and only a focus group is ringed for
        // the member that has the focus: a card that declares a ring is no control.
        (true, &[LABEL], None),
        (false, &[OUTER, GROUP], None),
        (true, &[PAGE], None),
    ];
    for (grouped, declares, expected) in cases {
        let mut app = TestAppContext::single();
        let mut window = open(&mut app, nested(grouped, declares))?;
        window.key("tab");
        assert_eq!(window.focus_target(), Some(id(CONTROL)));
        assert_eq!(ring(&mut window), expected, "{grouped} {declares:?}");
    }
    Ok(())
}

/// `nested(true, declares)` whose group has the role of a grid, as `DateCalendar`'s has, or
/// another.
fn calendar(role: AccessibilityRole, declares: &[u64]) -> Vec<Op> {
    let mut ops = nested(true, declares);
    let group = ops
        .iter_mut()
        .find_map(|op| match op {
            Op::Create {
                id: node,
                kind: Kind::View(props),
            } if *node == id(GROUP) => Some(props),
            _ => None,
        })
        .expect("the group is created");
    group.accessibility = Some(Box::new(Accessibility {
        role: Some(role),
        ..Accessibility::default()
    }));
    ops
}

/// `NSDatePicker`'s calendar is ringed after a click on a day, as a text field is and no
/// other control (desk-23). Dekto's is a focus group with the role of a grid that is ringed
/// as a whole.
#[test]
fn a_click_on_a_day_rings_the_whole_calendar() -> TestResult {
    let outer = around(20.0, 20.0, 200.0, 100.0, 2.0);
    let group = around(20.0, 20.0, 180.0, 80.0, 4.0);
    for (role, declares, expected) in [
        (AccessibilityRole::Grid, &[OUTER][..], outer),
        (AccessibilityRole::Grid, &[GROUP][..], group),
        // A grid whose cells have the ring themselves, or none at all, is no calendar, nor
        // is any other group that is ringed as a whole.
        (AccessibilityRole::Grid, &[CONTROL][..], None),
        (AccessibilityRole::Grid, &[OUTER, MARK][..], None),
        (AccessibilityRole::Grid, &[][..], None),
        (AccessibilityRole::RadioGroup, &[OUTER][..], None),
    ] {
        let mut app = TestAppContext::single();
        let mut window = open(&mut app, calendar(role, declares))?;
        assert_eq!(ring(&mut window), None);
        paints_only(&mut window, |window| window.click((100.0, 50.0)));
        assert_eq!(window.focus_target(), Some(id(CONTROL)));
        assert_eq!(ring(&mut window), expected, "{role:?} {declares:?}");
    }
    Ok(())
}

/// A grid that an app draws without a ring keeps the rule of every other control: the focus
/// style of a cell shows after a key and not after a click.
#[test]
fn a_click_shows_no_focus_style_in_a_grid_that_is_not_ringed() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = calendar(AccessibilityRole::Grid, &[]);
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && *node == id(CONTROL)
        {
            props.focus_style = Overlay::new(Style {
                background: Some(GREEN.into()),
                ..Style::default()
            });
        }
    }
    let mut window = open(&mut app, ops)?;
    window.click((100.0, 50.0));
    assert_eq!(window.focus_target(), Some(id(CONTROL)));
    assert_eq!(window.fill(CONTROL), None);
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(CONTROL)));
    assert_eq!(window.fill(CONTROL), Some(super::support::hsla(GREEN)));
    Ok(())
}

#[test]
fn the_ring_of_a_clicked_calendar_goes_with_the_key_window_the_focus_and_its_declaration()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = calendar(AccessibilityRole::Grid, &[OUTER]);
    ops.extend([
        view(OTHER, ringed(control_box(rounded(40.0, 24.0, 6.0)))),
        append(PAGE, OTHER),
    ]);
    let mut window = open(&mut app, ops)?;
    let outer = around(20.0, 20.0, 200.0, 100.0, 2.0);
    window.click((100.0, 50.0));
    assert_eq!(ring(&mut window), outer);
    paints_only(&mut window, |window| window.cx.deactivate_window());
    assert_eq!(ring(&mut window), None);
    paints_only(&mut window, TestWindow::activate);
    assert_eq!(ring(&mut window), outer);
    // A commit that takes the declaration away, or gives it back, is followed at once.
    for (declared, expected) in [(Patch::Reset, None), (Patch::Set(true), outer)] {
        paints_only(&mut window, |window| {
            window
                .commit(vec![declare(OUTER, declared)])
                .unwrap_or_else(|error| panic!("{error}"));
        });
        assert_eq!(ring(&mut window), expected);
    }
    // The button beside it takes the focus with a click, and shows nothing.
    let other = window.bounds(OTHER)?.center();
    paints_only(&mut window, |window| window.click(other));
    assert_eq!(window.focus_target(), Some(id(OTHER)));
    assert_eq!(ring(&mut window), None);
    Ok(())
}

/// A card with a button first in it: the button's ring is for the button's own focus.
#[test]
fn a_first_child_that_takes_the_focus_itself_is_no_mark_of_its_parent() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(
        &mut app,
        vec![
            view(CONTROL, control_box(rounded(100.0, 40.0, 8.0))),
            append(PAGE, CONTROL),
            view(MARK, ringed(control_box(rounded(50.0, 24.0, 6.0)))),
            append(CONTROL, MARK),
        ],
    )?;
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(CONTROL)));
    assert_eq!(ring(&mut window), None);
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(MARK)));
    assert_eq!(ring(&mut window), around(20.0, 20.0, 50.0, 24.0, 6.0));
    Ok(())
}

#[test]
fn an_open_sheet_takes_the_focus_and_the_ring_from_the_page_until_it_closes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, buttons())?;
    window.commit(vec![
        view(
            SHEET,
            Props {
                style: sized(200.0, 100.0).into(),
                ..sheet(false)
            },
        ),
        append(0, SHEET),
    ])?;
    window.key("tab");
    let whole = around(20.0, 20.0, 80.0, 24.0, 6.0);
    assert_eq!(ring(&mut window), whole);
    let show = |open| {
        patch(
            SHEET,
            PropsPatch {
                view: Patch::Set(Layer::Sheet(SheetLayer { open })).into(),
                ..PropsPatch::default()
            },
        )
    };
    // Nothing in this sheet takes the focus, so nothing has it.
    window.commit(vec![show(true)])?;
    window.cx.run_until_parked();
    assert_eq!(window.focus_target(), None);
    assert_eq!(ring(&mut window), None);
    window.commit(vec![show(false)])?;
    window.cx.run_until_parked();
    window.step(1_000);
    assert_eq!(window.focus_target(), Some(id(CONTROL)));
    assert_eq!(ring(&mut window), whole);
    // One that does has its ring in the sheet.
    window.commit(vec![
        view(OTHER + 10, ringed(control_box(rounded(60.0, 24.0, 6.0)))),
        append(SHEET, OTHER + 10),
        show(true),
    ])?;
    window.cx.run_until_parked();
    window.step(1_000);
    assert_eq!(window.focus_target(), Some(id(OTHER + 10)));
    let button = window.bounds(OTHER + 10)?;
    let drawn = ring(&mut window).map(|(outer, _)| outer);
    assert_eq!(drawn, Some(button.dilate(px(3.0))));
    Ok(())
}

/// Native refuses a focus behind a sheet, so the ring's lookup has no test for one. A text
/// field matters most, as its ring does not wait for a key.
#[test]
fn nothing_behind_an_open_sheet_can_be_given_the_focus_and_so_a_ring() -> TestResult {
    const FIELD: u64 = OTHER + 10;
    let mut app = TestAppContext::single();
    let mut window = open(&mut app, buttons())?;
    let mut input = TextInputProps::default();
    *input.props.style = sized(80.0, 30.0);
    window.commit(vec![
        Op::Create {
            id: id(FIELD),
            kind: Kind::TextInput(Box::new(input)),
        },
        append(PAGE, FIELD),
    ])?;
    window.key("tab");
    for node in [CONTROL, FIELD] {
        window.commit(vec![focus(node, true)])?;
        assert_eq!(window.focus_target(), Some(id(node)));
        assert!(
            ring(&mut window).is_some(),
            "{node} has a ring on a bare page"
        );
    }
    let mut layer = sheet(true);
    layer.style = sized(200.0, 100.0).into();
    window.commit(vec![view(FIELD + 1, layer), append(0, FIELD + 1)])?;
    for node in [CONTROL, FIELD] {
        window.commit(vec![focus(node, true)])?;
        window.act(node, AccessibilityAction::Focus);
        window.cx.run_until_parked();
        assert_eq!(window.focus_target(), None, "{node}");
        assert_eq!(ring(&mut window), None, "{node}");
    }
    Ok(())
}

/// A 100 × 60 clip at (20, 20) around a 40 × 24 control of radius 6, moved by `left` and
/// `top` from the clip's corner.
fn clipped(left: f64, top: f64) -> Result<Vec<Op>, Box<dyn Error>> {
    let inset = |value| {
        Ok::<_, Box<dyn Error>>(dekto_core::SignedLength::Points(dekto_core::Finite::new(
            value,
        )?))
    };
    Ok(vec![
        view(
            OUTER,
            styled(Style {
                overflow: Some(Overflow::Hidden),
                ..sized(100.0, 60.0)
            }),
        ),
        append(PAGE, OUTER),
        view(
            CONTROL,
            ringed(control_box(Style {
                position: Some(dekto_core::Position::Absolute),
                inset: Some(Edges {
                    left: inset(left)?,
                    top: inset(top)?,
                    right: dekto_core::SignedLength::Auto,
                    bottom: dekto_core::SignedLength::Auto,
                }),
                ..rounded(40.0, 24.0, 6.0)
            })),
        ),
        append(OUTER, CONTROL),
    ])
}

#[test]
fn a_ring_with_no_room_at_a_clip_edge_moves_inside_and_stays_whole() -> TestResult {
    // The control's place in the clip; the ring's edges as distances outside the control
    // (left, top, right, bottom); its corner radii.
    let cases = [
        // Room for all of it.
        ((10.0, 10.0), [3.0, 3.0, 3.0, 3.0], [9.0, 9.0, 9.0, 9.0]),
        // At the left edge. The corners there are the control's own.
        ((0.0, 10.0), [0.0, 3.0, 3.0, 3.0], [6.0, 9.0, 9.0, 6.0]),
        // In the clip's corner, at either end.
        ((0.0, 0.0), [0.0, 0.0, 3.0, 3.0], [6.0, 6.0, 9.0, 6.0]),
        ((60.0, 36.0), [3.0, 3.0, 0.0, 0.0], [9.0, 6.0, 6.0, 6.0]),
        // A point and two points away from the edges.
        ((1.0, 34.0), [1.0, 3.0, 3.0, 2.0], [7.0, 9.0, 8.0, 7.0]),
        // Cut itself at the top, as while it scrolls out: that side is cut with it.
        ((0.0, -5.0), [0.0, 3.0, 3.0, 3.0], [6.0, 9.0, 9.0, 6.0]),
    ];
    for ((left, top), [out_left, out_top, out_right, out_bottom], corners) in cases {
        let mut app = TestAppContext::single();
        let mut window = open(&mut app, clipped(left, top)?)?;
        window.key("tab");
        let control = window.bounds(CONTROL)?;
        let expected = Bounds::from_corners(
            point(control.left() - px(out_left), control.top() - px(out_top)),
            point(
                control.right() + px(out_right),
                control.bottom() + px(out_bottom),
            ),
        );
        assert_eq!(
            ring(&mut window),
            Some((expected, corners)),
            "at {left}, {top}"
        );
    }
    Ok(())
}

#[test]
fn a_sliders_knob_and_a_stepper_at_a_clip_edge_keep_a_whole_ring() -> TestResult {
    let slider = SliderProps {
        props: Props {
            focusable: true.into(),
            style: sized(120.0, 20.0).into(),
            ..Props::default()
        },
        ..SliderProps::default()
    };
    let stepper = StepperProps {
        props: Props {
            focusable: true.into(),
            ..Props::default()
        },
        ..StepperProps::default()
    };
    for (kind, knob) in [
        (Kind::Slider(Box::new(slider)), Some(24.0)),
        (Kind::Stepper(Box::new(stepper)), None),
    ] {
        let mut app = TestAppContext::single();
        let mut window = open(
            &mut app,
            vec![
                view(
                    OUTER,
                    styled(Style {
                        overflow: Some(Overflow::Hidden),
                        align: Some(dekto_core::Align::Start),
                        ..sized(140.0, 60.0)
                    }),
                ),
                append(PAGE, OUTER),
                Op::Create {
                    id: id(CONTROL),
                    kind,
                },
                append(OUTER, CONTROL),
            ],
        )?;
        window.key("tab");
        let leaf = window.bounds(CONTROL)?;
        // The knob lies at the slider's left end, which the clip cuts at the top and left.
        let right = knob.map_or(leaf.right(), |width| leaf.left() + px(width));
        let drawn = ring(&mut window).map(|(outer, _)| outer);
        assert_eq!(
            drawn,
            Some(Bounds::from_corners(
                leaf.origin,
                point(right + px(3.0), leaf.bottom() + px(3.0)),
            ))
        );
    }
    Ok(())
}
