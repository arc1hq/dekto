//! Behind an open sheet everything takes its look for a window that is not key, as behind
//! `AppKit`'s, with no batch from JS beyond the one that opens the sheet (hue-11c). What
//! keys and the pointer do inside the sheet does not change.
use super::support::{TestWindow, hsla};
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, StepperColors};
use dekto_core::{
    Chevron, ChevronDirection, Color, Layer, Overlay, Patch, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, PropsPatch, SheetLayer,
    SliderProps, StepperProps, TransitionEasing, ViewDeclarations, ViewPatch,
};
use gpui::Hsla;

const PAGE: u64 = 65_536;
const BOX: u64 = 65_537;
const SHEET: u64 = 65_538;
const INNER: u64 = 65_539;
const UPPER: u64 = 65_540;
const UPPER_BOX: u64 = 65_541;
const POPOVER: u64 = 65_542;
const POPOVER_BOX: u64 = 65_543;
const ADDED: u64 = 65_544;

const ACTIVE: Color = grey(240);
const DIMMED: Color = grey(120);
const OTHER: Color = grey(60);

const fn grey(level: u8) -> Color {
    Color {
        r: level,
        g: level,
        b: level,
        a: 255,
    }
}

/// Whether `node` draws its inactive look; neither look is a failure.
fn grey_at(window: &mut TestWindow, node: u64) -> bool {
    let fill = window.fill(node);
    assert!(
        fill == Some(hsla(ACTIVE)) || fill == Some(hsla(DIMMED)),
        "{node} draws {fill:?}"
    );
    fill == Some(hsla(DIMMED))
}

/// The sheet's wash in the latest frame.
fn wash(window: &mut TestWindow) -> Option<Hsla> {
    let wash = SelectionColors::FALLBACK.sheet_backdrop;
    window.cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| quad.background.as_solid())
            .find(|fill| (fill.h, fill.s, fill.l) == (wash.h, wash.s, wash.l) && fill.a < 1.0)
    })
}

/// A box of `width` whose `inactive_style` swaps its fill.
fn dimming(width: f64) -> Props {
    let mut props = styled(Style {
        background: Some(ACTIVE.into()),
        ..sized(width, 20.0)
    });
    props.inactive_style = Overlay::new(background(DIMMED));
    props
}

/// A 200 x 100 sheet.
fn panel(open: bool) -> Props {
    Props {
        style: sized(200.0, 100.0).into(),
        ..sheet(open)
    }
}

fn set_layer(node: u64, layer: Layer) -> Op {
    patch(
        node,
        PropsPatch {
            view: Patch::Set(layer).into(),
            ..PropsPatch::default()
        },
    )
}

fn open(node: u64, open: bool) -> Op {
    set_layer(node, Layer::Sheet(SheetLayer { open }))
}

fn set_inactive(node: u64, inactive_style: Patch<Overlay>) -> Op {
    patch(
        node,
        PropsPatch {
            view: ViewPatch {
                inactive_style,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    )
}

/// Moves `child` from `parent` to the end of `to`, in one commit.
fn moved(child: u64, parent: u64, to: u64) -> Vec<Op> {
    vec![remove(parent, child), append(to, child)]
}

fn popover(anchor: u64) -> Props {
    Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(anchor)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::Menu,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        ..styled(sized(90.0, 40.0))
    }
}

/// A page with one dimming box, and a sheet with another, in root order.
fn page_and_sheet(opened: bool) -> Vec<Op> {
    vec![
        view(PAGE, styled(sized(300.0, 200.0))),
        view(BOX, dimming(100.0)),
        view(SHEET, panel(opened)),
        view(INNER, dimming(60.0)),
        append(PAGE, BOX),
        append(0, PAGE),
        append(SHEET, INNER),
        append(0, SHEET),
    ]
}

/// As a window that loses key does (hue-10): a Switch behind a sheet does not fade to grey.
#[test]
fn a_declared_transition_does_not_fade_what_a_sheet_changes() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    let mut track = animation::fading([0, 0, 255, 255], 150.0, TransitionEasing::Linear);
    track.width = Some(points(100.0));
    window.commit(vec![animation::restyle(BOX, track)])?;
    window.step(1000);
    for (opened, shown) in [(true, DIMMED), (false, Color::from([0, 0, 255, 255]))] {
        window.commit(vec![open(SHEET, opened)])?;
        for _ in 0..3 {
            assert_eq!(window.fill(BOX), Some(hsla(shown)), "opened {opened}");
            window.step(50);
        }
    }
    Ok(())
}

#[test]
fn the_page_greys_as_the_sheet_opens_and_returns_as_it_starts_to_close() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    assert!(!grey_at(&mut window, BOX));
    window.take_events();
    window.commit(vec![open(SHEET, true)])?;
    // In the frame that opens it, before the wash has drawn anything.
    assert_eq!(wash(&mut window), None);
    assert!(grey_at(&mut window, BOX));
    window.step(1000);
    assert!(wash(&mut window).is_some());
    assert!(grey_at(&mut window, BOX));
    assert!(
        !grey_at(&mut window, INNER),
        "the sheet's own control stays live"
    );
    // It closes: the colours return at once, under a wash that is still fading.
    window.commit(vec![open(SHEET, false)])?;
    assert!(wash(&mut window).is_some());
    assert!(!grey_at(&mut window, BOX));
    assert!(!grey_at(&mut window, INNER));
    window.step(100);
    assert!(wash(&mut window).is_some(), "the exit still runs");
    assert!(!grey_at(&mut window, BOX));
    window.step(1000);
    assert_eq!(wash(&mut window), None);
    assert!(!grey_at(&mut window, BOX));
    let kinds: Vec<_> = window
        .take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect();
    assert_eq!(
        kinds,
        [EventKind::Show, EventKind::Dismiss],
        "JS is told of the sheet alone"
    );
    Ok(())
}

#[test]
fn only_the_front_sheet_of_a_stack_is_live() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(true))?;
    window.commit(vec![
        view(UPPER, panel(true)),
        view(UPPER_BOX, dimming(50.0)),
        append(UPPER, UPPER_BOX),
        append(0, UPPER),
    ])?;
    window.step(1000);
    let look = |window: &mut TestWindow| [BOX, INNER, UPPER_BOX].map(|node| grey_at(window, node));
    assert_eq!(look(&mut window), [true, true, false]);
    // The upper sheet closes; the lower one is the front sheet again, under its exit.
    window.commit(vec![open(UPPER, false)])?;
    assert_eq!(look(&mut window), [true, false, false]);
    // Destroyed instead of closed, the other way to end.
    window.commit(vec![open(UPPER, true)])?;
    window.step(1000);
    assert_eq!(look(&mut window), [true, true, false]);
    window.commit(vec![remove(0, UPPER), Op::Destroy { id: id(UPPER) }])?;
    assert_eq!(
        [BOX, INNER].map(|node| grey_at(&mut window, node)),
        [true, false]
    );
    Ok(())
}

#[test]
fn a_hidden_sheet_greys_nothing_until_it_shows() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    window.commit(vec![hide(SHEET, true), open(SHEET, true)])?;
    assert!(!grey_at(&mut window, BOX));
    window.commit(vec![hide(SHEET, false)])?;
    assert!(grey_at(&mut window, BOX));
    window.commit(vec![hide(SHEET, true)])?;
    assert!(!grey_at(&mut window, BOX));
    Ok(())
}

#[test]
fn a_modal_greys_nothing() -> TestResult {
    // A modal is the app's own overlay, not a window of its own as a sheet is.
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    window.commit(vec![view(UPPER, modal(true)), append(0, UPPER)])?;
    assert!(!grey_at(&mut window, BOX));
    Ok(())
}

#[test]
fn a_popover_of_the_sheet_is_live_and_one_before_the_sheet_is_not() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = page_and_sheet(false);
    // This one was open over the page when the sheet came.
    ops.truncate(2);
    ops.extend([
        append(PAGE, BOX),
        append(0, PAGE),
        view(SHEET, panel(false)),
        view(INNER, dimming(60.0)),
        append(SHEET, INNER),
        view(UPPER, popover(BOX)),
        view(UPPER_BOX, dimming(50.0)),
        append(UPPER, UPPER_BOX),
        append(0, UPPER),
        append(0, SHEET),
    ]);
    let mut window = TestWindow::new(&mut app, ops)?;
    assert!(!grey_at(&mut window, UPPER_BOX));
    window.commit(vec![open(SHEET, true)])?;
    window.step(1000);
    assert!(grey_at(&mut window, UPPER_BOX));
    assert!(!grey_at(&mut window, INNER));
    // A menu opened from the sheet: it and the sheet under it keep their colours.
    window.commit(vec![
        view(POPOVER, popover(INNER)),
        view(POPOVER_BOX, dimming(70.0)),
        append(POPOVER, POPOVER_BOX),
        append(0, POPOVER),
    ])?;
    window.step(1000);
    assert_eq!(
        [BOX, UPPER_BOX, INNER, POPOVER_BOX].map(|node| grey_at(&mut window, node)),
        [true, true, false, false]
    );
    window.commit(vec![remove(0, POPOVER), Op::Destroy { id: id(POPOVER) }])?;
    assert_eq!(
        [BOX, UPPER_BOX, INNER].map(|node| grey_at(&mut window, node)),
        [true, true, false]
    );
    Ok(())
}

#[test]
fn what_a_commit_creates_moves_or_restyles_behind_an_open_sheet_follows_its_place() -> TestResult {
    const WRAPPER: u64 = 65_545;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(true))?;
    window.step(1000);
    // Created behind it.
    window.commit(vec![view(ADDED, dimming(40.0)), append(PAGE, ADDED)])?;
    assert!(grey_at(&mut window, ADDED));
    // Moved into the sheet, then back, as the child of a plain View too.
    window.commit(moved(ADDED, PAGE, SHEET))?;
    assert!(!grey_at(&mut window, ADDED));
    window.commit(moved(ADDED, SHEET, PAGE))?;
    assert!(grey_at(&mut window, ADDED));
    window.commit(vec![
        view(WRAPPER, styled(sized(50.0, 30.0))),
        remove(PAGE, ADDED),
        append(WRAPPER, ADDED),
        append(PAGE, WRAPPER),
    ])?;
    assert!(grey_at(&mut window, ADDED));
    window.commit(moved(WRAPPER, PAGE, SHEET))?;
    assert!(!grey_at(&mut window, ADDED));
    // An overlay that changes, goes and returns behind the sheet.
    window.commit(vec![set_inactive(
        BOX,
        Patch::Set(Overlay::new(background(OTHER))),
    )])?;
    assert_eq!(window.fill(BOX), Some(hsla(OTHER)));
    window.commit(vec![set_inactive(BOX, Patch::Reset)])?;
    assert_eq!(window.fill(BOX), Some(hsla(ACTIVE)));
    window.commit(vec![set_inactive(
        BOX,
        Patch::Set(Overlay::new(background(DIMMED))),
    )])?;
    assert!(grey_at(&mut window, BOX));
    window.commit(vec![open(SHEET, false)])?;
    assert!(!grey_at(&mut window, BOX));
    Ok(())
}

#[test]
fn an_overlay_that_goes_as_the_sheet_closes_leaves_no_size_behind() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = page_and_sheet(true);
    let mut narrowing = dimming(100.0);
    narrowing.inactive_style = Overlay::new(Style {
        width: Some(points(80.0)),
        ..Style::default()
    });
    ops[1] = view(BOX, narrowing);
    let mut window = TestWindow::new(&mut app, ops)?;
    assert_eq!(window.bounds(BOX)?.size.width, px(80.0));
    window.commit(vec![open(SHEET, false), set_inactive(BOX, Patch::Reset)])?;
    assert_eq!(window.bounds(BOX)?.size.width, px(100.0));
    Ok(())
}

#[test]
fn a_span_behind_a_sheet_draws_its_inactive_ink() -> TestResult {
    const PARAGRAPH: u64 = 65_550;
    const SPAN: u64 = 65_551;
    const WORDS: u64 = 65_552;
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    let mut span = styled(Style {
        color: Some(ACTIVE.into()),
        ..Style::default()
    });
    span.inactive_style = Overlay::new(Style {
        color: Some(DIMMED.into()),
        ..Style::default()
    });
    window.commit(vec![
        text(PARAGRAPH, Props::default()),
        text(SPAN, span),
        raw(WORDS, "Count"),
        append(SPAN, WORDS),
        append(PARAGRAPH, SPAN),
        append(PAGE, PARAGRAPH),
    ])?;
    // The probe underlines each run in its ink.
    let inks = |window: &mut TestWindow| {
        window.cx.update(|window, _| {
            window
                .painted_underlines()
                .iter()
                .map(|underline| underline.color)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(inks(&mut window), [hsla(ACTIVE)]);
    window.commit(vec![open(SHEET, true)])?;
    assert_eq!(inks(&mut window), [hsla(DIMMED)]);
    window.commit(vec![open(SHEET, false)])?;
    assert_eq!(inks(&mut window), [hsla(ACTIVE)]);
    Ok(())
}

/// A slider, a Stepper and a chevron in `parent`, from identity `first`: what native
/// paints itself and no `inactive_style` reaches.
fn marks(parent: u64, first: u64) -> Vec<Op> {
    let mut slider = SliderProps {
        max: 100.0,
        default_value: Some(50.0),
        fill_color: Some(ACTIVE.into()),
        ..SliderProps::default()
    };
    *slider.props.style = sized(100.0, 20.0);
    let chevron = Props {
        view: ViewDeclarations {
            chevron: Some(Chevron {
                direction: ChevronDirection::Down,
                color: ACTIVE.into(),
                inactive_color: Some(DIMMED.into()),
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    };
    vec![
        Op::Create {
            id: id(first),
            kind: Kind::Slider(Box::new(slider)),
        },
        Op::Create {
            id: id(first + 1),
            kind: Kind::Stepper(Box::new(StepperProps {
                max: 10.0,
                value: Some(5.0),
                ..StepperProps::default()
            })),
        },
        view(first + 2, chevron),
        append(parent, first),
        append(parent, first + 1),
        append(parent, first + 2),
    ]
}

#[test]
fn the_marks_native_paints_grey_behind_the_sheet_and_not_in_it() -> TestResult {
    const STEPPER: StepperColors = SelectionColors::FALLBACK.stepper;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    window.commit(marks(PAGE, 65_560))?;
    window.commit(marks(SHEET, 65_570))?;
    let inks = |window: &mut TestWindow| {
        let mut inks: Vec<_> = window.paths().into_iter().map(|path| path.color).collect();
        // Both chevrons of a Stepper share one ink, in one path or two.
        inks.dedup();
        inks
    };
    let live = [STEPPER.ink, hsla(ACTIVE)];
    let grey = [STEPPER.inactive_ink, hsla(DIMMED)];
    let fills = |window: &mut TestWindow| {
        window.cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background.as_solid() == Some(hsla(ACTIVE)))
                .filter(|quad| quad.corner_radii.top_left.0 > 0.0)
                .count()
        })
    };
    assert_eq!(inks(&mut window), live);
    assert_eq!(fills(&mut window), 1, "the page's slider fill");
    window.commit(vec![open(SHEET, true)])?;
    window.step(1000);
    assert_eq!(inks(&mut window), [grey, live].concat());
    assert_eq!(fills(&mut window), 1, "the sheet's slider fill");
    // The whole window resigns key: the sheet's go grey too.
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    assert_eq!(inks(&mut window), [grey, grey].concat());
    assert_eq!(fills(&mut window), 0);
    assert!(grey_at(&mut window, BOX) && grey_at(&mut window, INNER));
    window.activate();
    assert_eq!(inks(&mut window), [grey, live].concat());
    assert!(grey_at(&mut window, BOX) && !grey_at(&mut window, INNER));
    Ok(())
}

#[test]
fn a_slider_drags_and_a_stepper_steps_inside_the_sheet() -> TestResult {
    // A Stepper refuses the press in a window that is not key, so it would tell a sheet
    // that changed the window's state instead of its look.
    const SLIDER: u64 = 65_570;
    const STEPPER: u64 = 65_571;
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(true))?;
    window.commit(marks(SHEET, SLIDER))?;
    window.step(1000);
    let slid = |window: &mut TestWindow| {
        window.read_with(|surface, cx| {
            surface
                .tree(cx)
                .slider_state(id(SLIDER))
                .map(dekto_core::SliderState::value)
        })
    };
    assert_eq!(slid(&mut window), Some(50.0));
    let track = window.bounds(SLIDER)?;
    window.press(track.center());
    window.drag(point(track.right(), track.center().y));
    window.release(point(track.right(), track.center().y));
    assert_eq!(slid(&mut window), Some(100.0));
    let stepper = window.bounds(STEPPER)?;
    window.click(point(stepper.center().x, stepper.top() + px(3.0)));
    assert_eq!(window.stepper_value(STEPPER), Some(6.0));
    Ok(())
}

#[test]
fn a_popover_is_live_in_the_frame_that_opens_it_with_its_sheet() -> TestResult {
    // At the start of its entry the sheet itself draws nothing, not even its wash.
    let mut app = TestAppContext::single();
    let mut window = TestWindow::new(&mut app, page_and_sheet(false))?;
    let mut ops = vec![
        open(SHEET, true),
        view(POPOVER, popover(BOX)),
        append(0, POPOVER),
    ];
    ops.extend(marks(POPOVER, 65_560));
    window.commit(ops)?;
    assert_eq!(wash(&mut window), None);
    let inks: Vec<_> = window.paths().into_iter().map(|path| path.color).collect();
    assert!(inks.contains(&hsla(ACTIVE)), "{inks:?}");
    assert!(!inks.contains(&hsla(DIMMED)), "{inks:?}");
    Ok(())
}

#[test]
fn a_sheet_greys_its_own_window_only_and_what_moves_under_it() -> TestResult {
    const SECOND: u64 = 1;
    const BESIDE: u64 = 65_550;
    let extent = |points| dekto_core::WindowExtent::new(points);
    let mut app = TestAppContext::single();
    let mut main = TestWindow::new(&mut app, page_and_sheet(false))?;
    main.commit(vec![
        Op::OpenWindow {
            root: id(SECOND),
            window: dekto_core::WindowSpec::new(extent(480.0)?, extent(360.0)?),
        },
        view(BESIDE, dimming(100.0)),
        append(SECOND, BESIDE),
    ])?;
    let mut beside = main.beside(SECOND);
    beside.activate();
    assert_eq!(beside.fill(BESIDE), Some(hsla(ACTIVE)));
    // The sheet opens in the window that is not key; the key one keeps its colours.
    main.commit(vec![open(SHEET, true)])?;
    assert_eq!(beside.fill(BESIDE), Some(hsla(ACTIVE)));
    main.activate();
    main.step(1000);
    assert_eq!(main.fill(BOX), Some(hsla(DIMMED)));
    assert_eq!(main.fill(INNER), Some(hsla(ACTIVE)));
    // A node moves here from the other window, below the sheet and then into it.
    main.commit(moved(BESIDE, SECOND, PAGE))?;
    assert_eq!(main.fill(BESIDE), Some(hsla(DIMMED)));
    main.commit(moved(BESIDE, PAGE, SECOND))?;
    let kept = main.read(|surface| surface.renderer.kept());
    assert!(!kept.contains(&("covered", id(BESIDE))), "{kept:?}");
    beside.activate();
    assert_eq!(beside.fill(BESIDE), Some(hsla(ACTIVE)));
    main.activate();
    main.commit(moved(BESIDE, SECOND, SHEET))?;
    assert_eq!(main.fill(BESIDE), Some(hsla(ACTIVE)));
    main.commit(vec![open(SHEET, false)])?;
    assert_eq!(main.fill(BOX), Some(hsla(ACTIVE)));
    Ok(())
}

// Headless counts restyles, and shows the tooltip, only under test-support.
#[cfg(feature = "test-support")]
mod headless {
    use super::*;
    use crate::headless::Headless;

    /// `count` dimming boxes on a page, and a closed sheet with one more.
    fn mounted(count: u64) -> Result<Headless, Box<dyn Error>> {
        let mut native = Headless::new()?;
        let mut ops = page_and_sheet(false);
        for added in 0..count - 1 {
            ops.extend([
                view(ADDED + added, dimming(10.0)),
                append(PAGE, ADDED + added),
            ]);
        }
        apply(&mut native, ops)?;
        let _ = native.take_restyles();
        Ok(native)
    }

    #[test]
    fn a_commit_restyles_only_what_the_sheet_changed() -> TestResult {
        let mut native = mounted(40)?;
        let mut cost = |ops| -> Result<usize, Box<dyn Error>> {
            apply(&mut native, ops)?;
            Ok(native.take_restyles())
        };
        // Without a sheet a commit restyles nothing.
        assert_eq!(cost(one_patch(PAGE, PropsPatch::default()))?, 0);
        assert_eq!(cost(vec![hide(BOX, true)])?, 0);
        assert_eq!(cost(vec![hide(BOX, false)])?, 0);
        // It opens over 40 boxes; the sheet's own is not touched.
        assert_eq!(cost(vec![open(SHEET, true)])?, 40);
        // While it is open a commit pays for what it moves, and nothing for the rest.
        assert_eq!(cost(vec![hide(BOX, true)])?, 0);
        assert_eq!(
            cost(vec![
                view(UPPER_BOX + 1000, dimming(9.0)),
                append(PAGE, UPPER_BOX + 1000)
            ])?,
            0,
            "a created node is styled once, as it is derived"
        );
        assert_eq!(cost(moved(BOX, PAGE, SHEET))?, 1);
        assert_eq!(cost(moved(BOX, SHEET, PAGE))?, 1);
        assert_eq!(
            cost(vec![
                view(POPOVER + 2000, popover(INNER)),
                append(0, POPOVER + 2000)
            ])?,
            0
        );
        assert_eq!(cost(vec![open(SHEET, false)])?, 41);
        assert_eq!(cost(vec![hide(BOX, false)])?, 0);
        Ok(())
    }

    #[test]
    fn keys_pointer_and_tooltip_work_inside_the_sheet() -> TestResult {
        const FIRST: u64 = 65_600;
        const SECOND: u64 = 65_601;
        let mut native = mounted(1)?;
        let mut first = control();
        first.accessibility = Some(Box::new(dekto_core::Accessibility {
            tooltip: dekto_core::AccessibilityText::new("Saves the file".to_owned())?,
            ..dekto_core::Accessibility::default()
        }));
        apply(
            &mut native,
            vec![
                open(SHEET, true),
                view(FIRST, first),
                view(SECOND, control()),
                append(SHEET, FIRST),
                append(SHEET, SECOND),
            ],
        )?;
        native.advance_clock(1000);
        native.next_frame();
        assert_eq!(native.painted_background(id(BOX)), Some(DIMMED));
        native.take_events();
        native.key("tab", dekto_core::Modifiers::default(), true, false);
        let focused: Vec<_> = native
            .take_events()
            .into_iter()
            .filter(|event| event.kind == EventKind::Focus)
            .map(|event| event.node)
            .collect();
        assert_eq!(focused.len(), 1, "Tab moves the focus in the sheet");
        native.key("enter", dekto_core::Modifiers::default(), true, false);
        let pressed = |native: &mut Headless| {
            native
                .take_events()
                .into_iter()
                .filter(|event| event.kind == EventKind::Press)
                .map(|event| event.node)
                .collect::<Vec<_>>()
        };
        assert_eq!(pressed(&mut native), focused);
        let at = native.painted_bounds(id(FIRST)).ok_or("drawn")?.center();
        native.move_pointer(at);
        native.advance_clock(5000);
        assert_eq!(
            native.tooltip(),
            Some((id(FIRST), "Saves the file".to_owned()))
        );
        native.press_down(at);
        native.release(at);
        assert_eq!(pressed(&mut native), [id(FIRST)]);
        Ok(())
    }
}
