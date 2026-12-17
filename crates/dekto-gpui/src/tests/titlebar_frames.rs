//! While the wash of a page changes, its frame reaches the screen in the transaction the
//! title bar's change goes out with; every other frame goes the way it always went (hue-14).
//! [`Screen`] stands for `AppKit` and the display link, which `tests/platform_titlebar.rs`
//! checks with a real window.
use super::session_support::{Stage, first_batch};
use super::sheet_titlebar::{
    SHEET, beside, one_colour, painted, panel, recorded, set_open, show_sheet, stop,
};
use super::support::TestWindow;
use super::{fixtures::*, *};
use crate::selection_colors::{SelectionColors, TestReader};
use crate::titlebar_wash::Route;
use dekto_core::{Patch, PropsPatch, TitlebarHeight, WindowTitlebar};
use gpui::{Hsla, Window, WindowAppearance};
use std::cell::{Cell, RefCell};

/// How long one picture of the display stands.
const PICTURE: u64 = 16;

/// What `AppKit` does for a window: it draws the frame asked of it as the turn ends.
#[derive(Default)]
struct Screen {
    /// A frame drawn now is in the transaction.
    joined: Cell<bool>,
    asked: Cell<u32>,
    /// The frames asked for do not come, as under a GPUI that presents another way.
    puts_off: Cell<bool>,
    /// GPUI holds the window's frames apart.
    holds_back: Cell<bool>,
    /// Each wash the bar was given, and whether a frame drawn then was in the transaction.
    given: RefCell<Vec<(Option<Hsla>, bool)>>,
}

impl Route for Screen {
    fn joined(&self, _: &Window) -> bool {
        self.joined.get()
    }

    fn ask(&self, _: &Window) -> bool {
        self.asked.set(self.asked.get() + 1);
        self.joined.set(!self.puts_off.get());
        true
    }

    fn holds_back(&self, _: &Window, _: &gpui::App) -> bool {
        self.holds_back.get()
    }
}

impl Screen {
    /// Reaches the title bar of `window`, and of each one it opens from now on.
    fn of(window: &mut TestWindow) -> Rc<Self> {
        let screen = Rc::new(Self::default());
        let shown = screen.clone();
        window.handler(move |surface, _, _| shown.serve(surface));
        screen
    }

    fn serve(self: Rc<Self>, surface: &mut crate::application::Surface) {
        let bar = self.clone();
        surface.titlebar_wash.effect = Rc::new(move |_: &Window, wash| {
            bar.given.borrow_mut().push((wash, bar.joined.get()));
        });
        surface.titlebar_wash.route = self;
    }

    fn take_asked(&self) -> u32 {
        self.asked.take()
    }

    /// Ends the turn: a frame drawn from now on is not in its transaction.
    fn end_turn(&self) {
        self.joined.set(false);
    }

    /// The display link's update after one more picture, which draws if anything is due.
    /// Returns how many callbacks waited for it.
    fn link(window: &mut TestWindow) -> usize {
        window.step(PICTURE)
    }

    /// Ends the turn after [`Self::link`] with the frame `AppKit` was asked for, if it was.
    fn display(&self, window: &mut TestWindow) {
        if self.joined.get() {
            window.cx.update(Window::simulate_next_frame);
            self.end_turn();
        }
    }

    fn picture(&self, window: &mut TestWindow) {
        Self::link(window);
        self.display(window);
    }

    /// The strength of each wash the bar was given since the last take. Every one was given
    /// as a frame in the transaction was drawn.
    fn take_joined(&self) -> Vec<f32> {
        let given = self.given.take();
        assert!(given.iter().all(|(_, joined)| *joined), "{given:?}");
        strengths(&given)
    }
}

fn strengths(given: &[(Option<Hsla>, bool)]) -> Vec<f32> {
    given
        .iter()
        .map(|(wash, _)| wash.map_or(0.0, |wash| wash.a))
        .collect()
}

fn full() -> Hsla {
    SelectionColors::FALLBACK.sheet_backdrop
}

fn frames(window: &mut TestWindow) -> u64 {
    window.read(|surface| surface.renderer.frames())
}

/// A window with a page, whose screen is recorded.
fn on_screen(app: &mut TestAppContext) -> (TestWindow, Rc<Screen>) {
    let (mut window, _) = recorded(app);
    let screen = Screen::of(&mut window);
    (window, screen)
}

/// [`on_screen`] with a sheet fully faded in, and nothing recorded yet.
fn with_sheet(app: &mut TestAppContext) -> (TestWindow, Rc<Screen>) {
    let (mut window, screen) = on_screen(app);
    window.commit(panel(SHEET)).unwrap();
    for _ in 0..20 {
        screen.picture(&mut window);
    }
    assert_eq!(strengths(&screen.given.take()).last(), Some(&full().a));
    screen.take_asked();
    (window, screen)
}

fn hide(hidden: bool) -> Vec<Op> {
    one_patch(
        SHEET,
        PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    )
}

#[gpui::test]
fn each_frame_of_a_fade_is_drawn_once_and_together_with_the_bar(app: &mut TestAppContext) {
    let (mut window, screen) = on_screen(app);
    for open in [true, false] {
        let ops = if open {
            panel(SHEET)
        } else {
            set_open(SHEET, false)
        };
        window.commit(ops).unwrap();
        assert_eq!(screen.take_asked(), 0, "a fade starts with an equal wash");
        screen.given.take();
        let mut pictures = 0;
        let mut strengths = Vec::new();
        // Shorter than either fade.
        for _ in 0..10 {
            let drawn = frames(&mut window);
            assert_eq!(Screen::link(&mut window), 1);
            assert_eq!(
                frames(&mut window),
                drawn,
                "the link's update draws nothing"
            );
            assert!(screen.given.borrow().is_empty());
            screen.display(&mut window);
            assert_eq!(frames(&mut window), drawn + 1);
            let given = screen.take_joined();
            assert_eq!(given.len(), 1);
            let page: Vec<_> = painted(&mut window).iter().map(|wash| wash.a).collect();
            assert_eq!(page, given);
            strengths.extend(given);
            pictures += 1;
        }
        assert_eq!(screen.take_asked(), pictures);
        if !open {
            strengths.reverse();
        }
        assert!(strengths.is_sorted_by(|one, next| one < next));
        for _ in 0..10 {
            screen.picture(&mut window);
        }
        let last = screen.take_joined().last().copied();
        assert_eq!(last, Some(if open { full().a } else { 0.0 }));
        // The fade is over: nothing is asked for and nothing is drawn.
        screen.take_asked();
        let drawn = frames(&mut window);
        screen.picture(&mut window);
        assert_eq!((screen.take_asked(), frames(&mut window)), (0, drawn));
    }
}

#[gpui::test]
fn a_bar_whose_frame_goes_out_by_itself_gets_the_wash_one_frame_later(app: &mut TestAppContext) {
    let (mut window, screen) = on_screen(app);
    screen.puts_off.set(true);
    for ops in [panel(SHEET), set_open(SHEET, false)] {
        window.commit(ops).unwrap();
        screen.given.take();
        let mut before: Option<f32> = None;
        for picture in 0..10 {
            Screen::link(&mut window);
            let page = painted(&mut window).first().map(|wash| wash.a);
            let given = strengths(&screen.given.take());
            // The first update asked, and GPUI put that frame off until the second.
            if picture > 1 {
                assert_eq!(given, [before.unwrap()], "picture {picture}");
                assert_ne!(page, before);
            }
            before = page;
        }
        // Asked once, and then no more: every later update draws its frame itself.
        assert_eq!(screen.take_asked(), 1);
        for _ in 0..10 {
            Screen::link(&mut window);
        }
        screen.take_asked();
    }
    assert_eq!(strengths(&screen.given.take()).last(), Some(&0.0));
}

#[gpui::test]
fn a_fade_whose_frames_gpui_holds_apart_asks_for_none_and_loses_none(app: &mut TestAppContext) {
    let (mut window, screen) = on_screen(app);
    screen.holds_back.set(true);
    for ops in [panel(SHEET), set_open(SHEET, false)] {
        window.commit(ops).unwrap();
        screen.given.take();
        let mut before = painted(&mut window).first().map_or(0.0, |wash| wash.a);
        // The first update already draws the next step. The bar has the one before it.
        for picture in 0..10 {
            let drawn = frames(&mut window);
            Screen::link(&mut window);
            assert_eq!(frames(&mut window), drawn + 1);
            let page = painted(&mut window)[0].a;
            assert!((page - before).abs() > 1e-3, "picture {picture}");
            let given = strengths(&screen.given.take());
            if picture == 0 {
                assert!(given.is_empty(), "the bar has this one already");
            } else {
                assert_eq!(given, [before]);
            }
            before = page;
        }
        assert_eq!(screen.take_asked(), 0);
        for _ in 0..10 {
            Screen::link(&mut window);
        }
        screen.take_asked();
    }
}

#[gpui::test]
fn gpui_holds_the_frames_of_a_window_that_is_not_key_apart(app: &mut TestAppContext) {
    let mut window = TestWindow::open(app);
    let holds_back = |window: &mut TestWindow| {
        window.handler(|surface, window, cx| surface.titlebar_wash.route.holds_back(window, cx))
    };
    assert!(!holds_back(&mut window));
    window.cx.deactivate_window();
    assert!(holds_back(&mut window));
}

#[gpui::test]
fn a_fade_after_one_that_was_put_off_is_drawn_together_again(app: &mut TestAppContext) {
    let (mut window, screen) = on_screen(app);
    screen.puts_off.set(true);
    window.commit(panel(SHEET)).unwrap();
    for _ in 0..20 {
        Screen::link(&mut window);
    }
    assert_eq!(strengths(&screen.given.take()).last(), Some(&full().a));
    screen.puts_off.set(false);
    screen.take_asked();
    window.commit(set_open(SHEET, false)).unwrap();
    screen.given.take();
    for picture in 1..5 {
        screen.picture(&mut window);
        assert_eq!(screen.take_joined().len(), 1);
        assert_eq!(screen.asked.get(), picture);
    }
}

#[gpui::test]
fn a_frame_drawn_for_another_reason_leaves_the_fade_one_request(app: &mut TestAppContext) {
    let (mut window, screen) = on_screen(app);
    window.commit(panel(SHEET)).unwrap();
    for _ in 0..3 {
        screen.picture(&mut window);
    }
    screen.take_asked();
    for picture in 1..4 {
        // As a spinner's or the pointer's, between two pictures of the fade.
        window.redraw();
        window.redraw();
        let drawn = frames(&mut window);
        assert_eq!(Screen::link(&mut window), 1);
        assert_eq!((screen.asked.get(), frames(&mut window)), (picture, drawn));
        screen.display(&mut window);
        one_bar(&mut window, &screen);
    }
}

/// The bar has what the latest frame laid over the page.
fn one_bar(window: &mut TestWindow, screen: &Screen) {
    let given = screen.given.borrow();
    let washes = given.iter().map(|(wash, _)| *wash).collect();
    one_colour(window, &Rc::new(RefCell::new(washes)));
}

#[gpui::test]
fn a_wash_that_comes_or_goes_at_one_stroke_is_drawn_together_with_the_bar(
    app: &mut TestAppContext,
) {
    // Reduce Motion.
    let (mut window, screen) = on_screen(app);
    window.cx.update(|_, cx| cx.set_reduce_motion(true));
    for (ops, strength) in [(panel(SHEET), full().a), (set_open(SHEET, false), 0.0)] {
        window.commit(ops).unwrap();
        window.cx.run_until_parked();
        assert!(screen.take_asked() >= 1, "to {strength}");
        assert_eq!(screen.take_joined().last(), Some(&strength));
        screen.end_turn();
    }
    // Hidden, and destroyed.
    for ops in [
        hide(true),
        vec![remove(0, SHEET), Op::Destroy { id: id(SHEET) }],
    ] {
        let (mut window, screen) = with_sheet(app);
        window.commit(ops).unwrap();
        assert_eq!(screen.take_asked(), 1);
        assert_eq!(screen.take_joined(), [0.0]);
    }
}

#[gpui::test]
fn a_sheet_hidden_in_a_window_beside_is_drawn_together_with_that_bar(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let screen = Screen::of(&mut main);
    let mut beside = beside(&mut main, WindowTitlebar::Standard);
    beside.step(PICTURE);
    screen.end_turn();
    screen.take_asked();
    screen.given.take();
    main.commit(hide(true)).unwrap();
    assert_eq!(screen.take_asked(), 1);
    assert_eq!(screen.take_joined(), [0.0]);
}

#[gpui::test]
fn the_end_of_an_exit_is_drawn_together_with_the_bar(app: &mut TestAppContext) {
    let (mut window, screen) = with_sheet(app);
    window.commit(set_open(SHEET, false)).unwrap();
    screen.picture(&mut window);
    screen.take_asked();
    screen.given.take();
    // No update of the display comes before the exit's clock runs out.
    window.advance(250);
    assert_eq!(screen.take_asked(), 1);
    assert_eq!(screen.take_joined(), [0.0]);
}

#[gpui::test]
fn the_stopped_notice_is_drawn_together_with_each_bar(app: &mut TestAppContext) {
    for sheet in [false, true] {
        let (mut window, screen) = if sheet {
            with_sheet(app)
        } else {
            on_screen(app)
        };
        window.handler(|surface, _, cx| surface.show_stopped(cx));
        assert_eq!(screen.take_asked(), 1);
        one_bar(&mut window, &screen);
        let given = screen.take_joined();
        assert!(given.iter().all(|strength| (*strength > full().a) == sheet));
        screen.end_turn();
        // Shown already.
        stop(&mut window);
        assert_eq!(screen.take_asked(), 0);
    }
    let mut main = TestWindow::open(app);
    let screen = Screen::of(&mut main);
    let mut beside = beside(&mut main, WindowTitlebar::Standard);
    beside.step(PICTURE);
    screen.end_turn();
    screen.take_asked();
    main.handler(|surface, _, cx| surface.show_stopped(cx));
    assert_eq!(screen.take_asked(), 2);
}

#[gpui::test]
fn frames_that_leave_the_wash_go_the_way_they_always_went(app: &mut TestAppContext) {
    let (mut window, screen) = on_screen(app);
    let page = |window: &mut TestWindow, node| {
        window
            .commit(vec![view(node, styled(sized(10.0, 10.0))), append(0, node)])
            .unwrap();
        window.redraw();
    };
    page(&mut window, 70_000);
    assert!(screen.given.borrow().is_empty());
    assert_eq!(screen.take_asked(), 0);

    let (mut window, screen) = with_sheet(app);
    page(&mut window, 70_000);
    assert_eq!(screen.take_asked(), 0);
    // Given again in each frame, though none of them is in the transaction.
    assert_eq!(*screen.given.borrow(), [(Some(full()), false); 2]);
}

#[gpui::test]
fn another_appearance_reaches_the_bar_at_once(app: &mut TestAppContext) {
    let palette = Rc::new(Cell::new(SelectionColors::FALLBACK));
    let read = palette.clone();
    app.update(|cx| cx.set_global(TestReader(Rc::new(move |_, _| read.get()))));
    let (mut window, screen) = with_sheet(app);
    let other = Hsla { l: 0.25, ..full() };
    let dark = SelectionColors {
        sheet_backdrop: other,
        ..SelectionColors::FALLBACK.with_appearance(WindowAppearance::Dark)
    };
    palette.set(dark);
    window.handler(|surface, window, cx| surface.refresh_selection_colors(window, cx));
    window.cx.run_until_parked();
    assert_eq!(
        screen.given.borrow().last().map(|(wash, _)| *wash),
        Some(Some(other))
    );
    assert_eq!(screen.take_asked(), 0);
}

#[gpui::test]
fn a_transparent_bar_waits_for_nothing(app: &mut TestAppContext) {
    let mut main = TestWindow::open(app);
    let screen = Screen::of(&mut main);
    let height = TitlebarHeight::new(52.0).unwrap();
    let mut beside = beside(&mut main, WindowTitlebar::Transparent { height });
    main.commit(set_open(SHEET, false)).unwrap();
    for _ in 0..3 {
        assert_eq!(Screen::link(&mut beside), 1);
        assert!(painted(&mut beside)[0].a < full().a);
    }
    main.handler(|surface, _, cx| surface.show_stopped(cx));
    // The main window's own bar is a standard one.
    assert_eq!(screen.take_asked(), 1);
}

#[test]
fn a_session_that_ends_and_the_next_one_change_the_bar_with_the_page() -> TestResult {
    for (notice, first_commit) in [(false, true), (true, true), (false, false)] {
        let mut stage = Stage::open()?;
        show_sheet(&mut stage);
        let screen = Rc::new(Screen::default());
        let surface = stage.surface();
        let shown = screen.clone();
        stage
            .cx
            .update(|_, cx| surface.update(cx, |surface, _| shown.serve(surface)));
        stage.redraw();
        if notice {
            stage.handle().show_stopped()?;
            stage.park();
            assert_eq!(screen.take_asked(), 1);
            screen.end_turn();
        }
        screen.given.take();
        // The held frame has the sheet's wash and none of the notice's, so a bar that
        // showed the notice changes with it.
        stage.replace();
        assert!(stage.held().is_some());
        assert_eq!(screen.take_asked(), u32::from(notice));
        stage.cx.update(Window::simulate_next_frame);
        if notice {
            // The session's own last frame showed the notice still.
            assert_eq!(*screen.given.borrow().last().unwrap(), (Some(full()), true));
        }
        screen.end_turn();
        screen.given.take();

        if first_commit {
            stage.commit(first_batch().ops);
        } else {
            stage.show();
        }
        assert!(stage.held().is_none());
        assert!(screen.take_asked() >= 1);
        assert!(screen.joined.get());
        stage.cx.update(Window::simulate_next_frame);
        assert_eq!(screen.take_joined(), [0.0]);
    }
    Ok(())
}
