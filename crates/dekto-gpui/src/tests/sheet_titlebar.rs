//! A standard title bar takes the wash an open sheet lays over the page, in the frame that
//! paints it, and is free of it when the sheet has gone (hue-11f). The recorded effect
//! stands for the platform's, which `tests/platform_titlebar.rs` checks in `AppKit` windows.
//! So it does with the wash of a stopped app's notice (hue-13).
use super::session_support::{Stage, first_batch};
use super::support::TestWindow;
use super::windows::{SECOND, spec};
use super::{fixtures::*, *};
use crate::Titlebar;
use crate::selection_colors::{SelectionColors, TestReader};
use crate::titlebar_wash::shown;
use dekto_core::{
    Layer, Patch, PropsPatch, SheetLayer, TitlebarHeight, WindowSpec, WindowTitlebar,
};
use gpui::{Hsla, Window, WindowAppearance};
use std::cell::{Cell, RefCell};

const PAGE: u64 = 65_536;
pub(super) const SHEET: u64 = 65_538;
const UPPER: u64 = 65_540;

pub(super) type Washes = Rc<RefCell<Vec<Option<Hsla>>>>;

/// Records what the window's title bar is given from now on.
pub(super) fn record(window: &mut TestWindow) -> Washes {
    let washes = Washes::default();
    let given = washes.clone();
    window.handler(move |surface, _, _| {
        surface.titlebar_wash.effect = Rc::new(move |_: &Window, wash| {
            given.borrow_mut().push(wash);
        });
    });
    washes
}

/// A window with a page and nothing else, whose title bar is recorded.
pub(super) fn recorded(app: &mut TestAppContext) -> (TestWindow, Washes) {
    let mut window = TestWindow::open(app);
    let washes = record(&mut window);
    window
        .commit(vec![
            view(PAGE, styled(sized(300.0, 200.0))),
            append(0, PAGE),
        ])
        .unwrap();
    (window, washes)
}

pub(super) fn panel(node: u64) -> Vec<Op> {
    vec![
        view(
            node,
            Props {
                style: sized(200.0, 100.0).into(),
                ..sheet(true)
            },
        ),
        append(0, node),
    ]
}

pub(super) fn set_open(node: u64, open: bool) -> Vec<Op> {
    one_patch(
        node,
        PropsPatch {
            view: Patch::Set(Layer::Sheet(SheetLayer { open })).into(),
            ..PropsPatch::default()
        },
    )
}

/// The washes the latest frame painted over the whole page, from the lowest.
pub(super) fn painted(window: &mut TestWindow) -> Vec<Hsla> {
    window.cx.update(|window, _| {
        let viewport = window.viewport_size();
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds.size == viewport.scale(scale))
            .filter_map(|quad| quad.background.as_solid())
            .filter(|fill| fill.a < 1.0)
            .collect()
    })
}

/// A grey with `washes` laid over it, one after the other.
fn under(grey: f32, washes: &[Hsla]) -> f32 {
    washes
        .iter()
        .fold(grey, |below, wash| below + (wash.l - below) * wash.a)
}

/// Whether the bar's last wash does to a white and a Dark title bar what the latest frame
/// does to a page of the same colour: the two are one colour at the seam.
pub(super) fn one_colour(window: &mut TestWindow, washes: &Washes) {
    let page = painted(window);
    assert!(!page.is_empty(), "the page has no wash");
    let bar = washes.borrow().last().copied().flatten().unwrap();
    for grey in [1.0, 38.0 / 255.0] {
        assert!((under(grey, &[bar]) - under(grey, &page)).abs() < 1e-5);
    }
}

#[test]
fn only_a_standard_bar_shows_the_wash_of_the_page_and_as_it_is() {
    let transparent = Titlebar::Transparent { height: 52.0 };
    for appearance in [WindowAppearance::Light, WindowAppearance::Dark] {
        let wash = SelectionColors::FALLBACK
            .with_appearance(appearance)
            .sheet_backdrop;
        for strength in [0.01, 0.5, 1.0] {
            let page = Some(wash.opacity(strength));
            assert_eq!(shown(Titlebar::Standard, page), page);
            // The page lies under the bar, and its wash with it.
            assert_eq!(shown(transparent, page), None);
        }
    }
    assert_eq!(shown(Titlebar::Standard, None), None);
    assert_eq!(shown(transparent, None), None);
}

#[cfg(target_os = "macos")]
#[test]
fn a_bar_is_covered_only_above_the_content_and_across_the_window() {
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    // A window 400 wide, y up: the content below, a 32-point bar on it.
    let rect = |x, y, width, height| NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    let content = Some(rect(0.0, 0.0, 400.0, 100.0));
    let covers = |bar, content| crate::appkit::titlebar::covers_titlebar(bar, 400.0, content);
    assert!(covers(rect(0.0, 100.0, 400.0, 32.0), content));
    // Taller, as with a toolbar or tabs.
    assert!(covers(rect(0.0, 100.0, 400.0, 68.0), content));
    // Taken into a window of its own, as in full screen.
    assert!(covers(rect(0.0, 0.0, 400.0, 32.0), None));

    // Over the content, whose own wash is there already.
    assert!(!covers(rect(0.0, 68.0, 400.0, 32.0), content));
    // The buttons in a view of their own, in a bar that has no height, off its window.
    assert!(!covers(rect(0.0, 100.0, 78.0, 32.0), content));
    assert!(!covers(rect(0.0, 100.0, 400.0, 0.0), content));
    assert!(!covers(rect(9.0, 100.0, 400.0, 32.0), content));
}

#[gpui::test]
fn every_frame_of_the_fade_washes_the_bar_as_it_washes_the_page(app: &mut TestAppContext) {
    let (mut window, washes) = recorded(app);
    window.redraw();
    assert!(washes.borrow().is_empty(), "no sheet, no platform call");
    window.commit(panel(SHEET)).unwrap();
    // The first frame of the entry paints no wash.
    assert!(painted(&mut window).is_empty());
    assert!(washes.borrow().is_empty());

    let mut alphas = Vec::new();
    for _ in 0..5 {
        window.step(50);
        one_colour(&mut window, &washes);
        alphas.push(washes.borrow().last().unwrap().unwrap().a);
    }
    assert!(alphas.is_sorted_by(|one, next| one < next), "{alphas:?}");
    let full = SelectionColors::FALLBACK.sheet_backdrop;
    assert_eq!(*washes.borrow().last().unwrap(), Some(full));

    window.commit(set_open(SHEET, false)).unwrap();
    for _ in 0..3 {
        window.step(50);
        one_colour(&mut window, &washes);
        let alpha = washes.borrow().last().unwrap().unwrap().a;
        assert!(alpha < *alphas.last().unwrap());
        alphas.push(alpha);
    }
    washes.borrow_mut().clear();
    window.advance(50);
    assert!(painted(&mut window).is_empty());
    assert_eq!(*washes.borrow(), [Some(full.alpha(0.0)), None]);
    // Then the bar is left alone.
    window.redraw();
    assert_eq!(washes.borrow().len(), 2);
}

#[gpui::test]
fn reduce_motion_washes_and_clears_the_bar_at_once(app: &mut TestAppContext) {
    let (mut window, washes) = recorded(app);
    window.cx.update(|_, cx| cx.set_reduce_motion(true));
    window.commit(panel(SHEET)).unwrap();
    one_colour(&mut window, &washes);
    let full = SelectionColors::FALLBACK.sheet_backdrop;
    // Its view first, which covers nothing yet.
    assert_eq!(*washes.borrow(), [Some(full.alpha(0.0)), Some(full)]);
    window.commit(set_open(SHEET, false)).unwrap();
    window.cx.run_until_parked();
    assert_eq!(washes.borrow().last(), Some(&None));
}

#[gpui::test]
fn a_sheet_over_a_sheet_washes_the_bar_twice_as_the_page(app: &mut TestAppContext) {
    let (mut window, washes) = recorded(app);
    window.commit(panel(SHEET)).unwrap();
    window.step(250);
    window.commit(panel(UPPER)).unwrap();
    for _ in 0..3 {
        window.step(80);
        assert_eq!(painted(&mut window).len(), 2);
        one_colour(&mut window, &washes);
    }
    window.commit(set_open(UPPER, false)).unwrap();
    window.advance(200);
    assert_eq!(painted(&mut window).len(), 1);
    one_colour(&mut window, &washes);
}

#[gpui::test]
fn every_painted_frame_gives_an_open_sheet_s_wash_again(app: &mut TestAppContext) {
    let (mut window, washes) = recorded(app);
    window.commit(panel(SHEET)).unwrap();
    window.step(250);
    washes.borrow_mut().clear();
    // `AppKit` may have moved its title above the wash since the last frame.
    window.redraw();
    window.redraw();
    let full = SelectionColors::FALLBACK.sheet_backdrop;
    assert_eq!(*washes.borrow(), [Some(full); 2]);
}

#[gpui::test]
fn the_bar_follows_the_appearance_and_keeps_its_wash_in_a_window_not_key(app: &mut TestAppContext) {
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    let (mut window, washes) = recorded(app);
    window.commit(panel(SHEET)).unwrap();
    window.step(250);
    window.cx.deactivate_window();
    window.redraw();
    one_colour(&mut window, &washes);

    let dark = SelectionColors::FALLBACK.with_appearance(WindowAppearance::Dark);
    palette.set(dark);
    // What `observe_window_appearance` runs; the test window cannot change its own.
    window.handler(|surface, window, cx| surface.refresh_selection_colors(window, cx));
    window.cx.run_until_parked();
    assert_eq!(washes.borrow().last(), Some(&Some(dark.sheet_backdrop)));
    one_colour(&mut window, &washes);
}

#[gpui::test]
fn a_hidden_sheet_and_a_destroyed_one_leave_the_bar_alone(app: &mut TestAppContext) {
    let (mut window, washes) = recorded(app);
    window.commit(panel(SHEET)).unwrap();
    window.step(250);
    assert!(washes.borrow().last().unwrap().is_some());
    let hidden = |hidden| {
        one_patch(
            SHEET,
            PropsPatch {
                hidden: Patch::Set(hidden),
                ..PropsPatch::default()
            },
        )
    };
    window.commit(hidden(true)).unwrap();
    window.cx.run_until_parked();
    assert_eq!(washes.borrow().last(), Some(&None));
    window.commit(hidden(false)).unwrap();
    window.step(250);
    assert!(washes.borrow().last().unwrap().is_some());
    window
        .commit(vec![remove(0, SHEET), Op::Destroy { id: id(SHEET) }])
        .unwrap();
    window.cx.run_until_parked();
    assert_eq!(washes.borrow().last(), Some(&None));
}

/// Opens window [`SECOND`] with `titlebar` and a sheet in it, and returns it fully faded in.
pub(super) fn beside(main: &mut TestWindow, titlebar: WindowTitlebar) -> TestWindow {
    let window = WindowSpec { titlebar, ..spec() };
    main.commit(vec![
        Op::OpenWindow {
            root: id(SECOND),
            window,
        },
        view(
            SHEET,
            Props {
                style: sized(200.0, 100.0).into(),
                ..sheet(true)
            },
        ),
        append(SECOND, SHEET),
    ])
    .unwrap();
    let mut beside = main.beside(SECOND);
    beside.step(250);
    beside.redraw();
    beside
}

#[gpui::test]
fn a_window_the_app_opened_washes_its_own_bar(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let given: Rc<RefCell<Vec<(gpui::WindowId, bool)>>> = Rc::default();
    let recorded = given.clone();
    main.handler(move |surface, _, _| {
        surface.titlebar_wash.effect = Rc::new(move |window: &Window, wash| {
            let window = window.window_handle().window_id();
            recorded.borrow_mut().push((window, wash.is_some()));
        });
    });
    let mut beside = beside(&mut main, WindowTitlebar::Standard);
    let own = beside
        .cx
        .update(|window, _| window.window_handle().window_id());
    main.redraw();
    assert!(!given.borrow().is_empty());
    assert!(given.borrow().iter().all(|call| *call == (own, true)));
}

#[gpui::test]
fn a_transparent_bar_is_never_washed_the_page_below_it_is(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let washes = record(&mut main);
    let height = TitlebarHeight::new(52.0).unwrap();
    let mut beside = beside(&mut main, WindowTitlebar::Transparent { height });
    assert!(!painted(&mut beside).is_empty());
    assert!(washes.borrow().is_empty());
}

/// Commits the running session's first batch with an open sheet after it, and lets the
/// sheet's fade end.
pub(super) fn show_sheet(stage: &mut Stage) {
    stage.commit(first_batch().ops);
    stage.commit(panel(SHEET));
    for _ in 0..2 {
        stage.advance(250);
        stage.redraw();
        stage.park();
    }
}

#[test]
fn the_main_window_s_transparent_bar_is_never_washed() -> TestResult {
    for (titlebar, washed) in [
        (Titlebar::Standard, true),
        (Titlebar::Transparent { height: 52.0 }, false),
    ] {
        let mut stage = Stage::with_titlebar(titlebar)?;
        show_sheet(&mut stage);
        let given = stage.shared.titlebar_washes.borrow();
        assert_eq!(given.iter().any(Option::is_some), washed, "{titlebar:?}");
        assert!(washed || given.is_empty());
    }
    Ok(())
}

#[test]
fn a_session_that_ends_with_a_sheet_open_leaves_the_bar_clean_to_the_next() -> TestResult {
    let mut stage = Stage::open()?;
    show_sheet(&mut stage);
    let full = SelectionColors::FALLBACK.sheet_backdrop;
    stage.replace();
    stage.advance(100);
    // The old session's last frame is still there, with its sheet and its wash.
    assert!(stage.held().is_some());
    let last = stage.shared.titlebar_washes.borrow().last().copied();
    assert_eq!(last, Some(Some(full)));

    stage.shared.titlebar_washes.borrow_mut().clear();
    stage.commit(first_batch().ops);
    assert!(stage.held().is_none());
    assert_eq!(
        *stage.shared.titlebar_washes.borrow(),
        [Some(full.alpha(0.0)), None]
    );
    stage.redraw();
    stage.park();
    assert_eq!(stage.shared.titlebar_washes.borrow().len(), 2);
    Ok(())
}

pub(super) fn stop(window: &mut TestWindow) {
    window.handler(|surface, _, cx| surface.show_stopped(cx));
    window.redraw();
}

#[gpui::test]
fn the_notice_of_a_stopped_app_washes_the_bar_with_the_page(app: &mut TestAppContext) {
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    for appearance in [WindowAppearance::Light, WindowAppearance::Dark] {
        palette.set(SelectionColors::FALLBACK.with_appearance(appearance));
        let (mut window, washes) = recorded(app);
        stop(&mut window);
        let backdrop = palette.get().sheet_backdrop;
        assert_eq!(washes.borrow().last(), Some(&Some(backdrop)));
        one_colour(&mut window, &washes);
        // Asked for again and drawn again, the bar has it once.
        stop(&mut window);
        assert_eq!(washes.borrow().last(), Some(&Some(backdrop)));
    }
}

#[gpui::test]
fn the_notice_washes_the_bar_over_an_open_sheet_once(app: &mut TestAppContext) {
    let (mut window, washes) = recorded(app);
    window.commit(panel(SHEET)).unwrap();
    window.step(250);
    stop(&mut window);
    let full = SelectionColors::FALLBACK.sheet_backdrop;
    assert_eq!(painted(&mut window), [full, full]);
    one_colour(&mut window, &washes);
    let both = washes.borrow().last().copied().flatten().unwrap();
    assert!(both.a > full.a);
    window.redraw();
    assert_eq!(washes.borrow().last(), Some(&Some(both)));
    // A commit that came before the stop may still close the sheet. The notice stays.
    window.commit(set_open(SHEET, false)).unwrap();
    window.step(250);
    window.redraw();
    assert_eq!(painted(&mut window), [full]);
    assert_eq!(washes.borrow().last(), Some(&Some(full)));
}

#[gpui::test]
fn the_notice_washes_each_standard_bar_of_the_session(app: &mut TestAppContext) {
    let height = TitlebarHeight::new(52.0).unwrap();
    for (titlebar, washed) in [
        (WindowTitlebar::Standard, 2),
        (WindowTitlebar::Transparent { height }, 1),
    ] {
        let mut main = TestWindow::open(app);
        let given: Rc<RefCell<Vec<gpui::WindowId>>> = Rc::default();
        let recorded = given.clone();
        main.handler(move |surface, _, _| {
            surface.titlebar_wash.effect = Rc::new(move |window: &Window, wash| {
                if wash == Some(SelectionColors::FALLBACK.sheet_backdrop) {
                    let window = window.window_handle().window_id();
                    recorded.borrow_mut().push(window);
                }
            });
        });
        let mut beside = beside(&mut main, titlebar);
        main.commit(vec![remove(SECOND, SHEET), Op::Destroy { id: id(SHEET) }])
            .unwrap();
        beside.redraw();
        given.borrow_mut().clear();
        stop(&mut main);
        beside.redraw();
        let windows: std::collections::HashSet<_> = given.borrow().iter().copied().collect();
        assert_eq!(windows.len(), washed, "{titlebar:?}");
    }
}

#[test]
fn the_notice_s_wash_goes_from_the_bar_when_the_next_session_starts() -> TestResult {
    let full = SelectionColors::FALLBACK.sheet_backdrop;
    for sheet in [false, true] {
        let mut stage = Stage::open()?;
        if sheet {
            show_sheet(&mut stage);
        } else {
            stage.commit(first_batch().ops);
        }
        stage.handle().show_stopped()?;
        stage.park();
        stage.redraw();
        stage.park();
        let last = |stage: &Stage| stage.shared.titlebar_washes.borrow().last().copied();
        let both = last(&stage).flatten().ok_or("the bar is washed")?;
        assert_eq!(both.a > full.a, sheet);
        // The last frame is held without the notice, with its sheet.
        stage.replace();
        stage.advance(100);
        assert!(stage.held().is_some());
        assert_eq!(last(&stage), Some(sheet.then_some(full)));
        stage.commit(first_batch().ops);
        assert!(stage.held().is_none());
        assert_eq!(last(&stage), Some(None));
    }
    Ok(())
}
