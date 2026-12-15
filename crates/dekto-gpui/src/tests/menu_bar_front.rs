//! When a menu-bar-only app gives the front back (TRAY-1 Stage B): its last window left
//! the screen while it was in front. The platform's calls are recorded, so this holds when
//! they are made and in which order; that macOS then puts the next app in front is only
//! seen on screen.
use super::TestResult;
use super::session_support::Stage;
use super::windows::{close_second, second_window, spec, windows};
use crate::headless::MainWindowCall::{self, GiveFront, Hide, Show, Unhide};
use dekto_core::Op;

/// A window root no other test window has.
const THIRD: u64 = 2;

/// The calls made since the last time this was asked.
fn calls(stage: &Stage) -> Vec<MainWindowCall> {
    stage.menu.main_window.take()
}

/// Clicks the main window's close button, which hides it, and settles.
fn hide_main(stage: &mut Stage) {
    assert!(!stage.cx.simulate_close());
    stage.park();
}

fn open_third() -> Op {
    Op::OpenWindow {
        root: super::id(THIRD),
        window: spec(),
    }
}

#[test]
fn the_last_window_to_hide_gives_the_front_back_each_time() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    for _ in 0..2 {
        hide_main(&mut stage);
        // The front goes last: the window has left the screen by then.
        assert_eq!(calls(&stage), [Hide, GiveFront]);
        // Hidden already, and another app is in front.
        hide_main(&mut stage);
        assert_eq!(calls(&stage), [Hide]);
        stage.cx.cx.update(crate::main_window::reopen);
        assert_eq!(calls(&stage), [Unhide, Show]);
    }
    Ok(())
}

#[test]
fn an_app_behind_another_gives_nothing() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.menu.in_front.set(false);
    hide_main(&mut stage);
    assert_eq!(calls(&stage), [Hide]);
    // So there is nothing to undo either.
    stage.commit(second_window());
    assert_eq!(calls(&stage), []);
    Ok(())
}

#[test]
fn a_window_beside_the_hidden_one_keeps_the_front_until_it_closes() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.commit(second_window());
    hide_main(&mut stage);
    assert_eq!(calls(&stage), [Hide]);
    stage.commit(close_second());
    assert_eq!(windows(&mut stage.cx.cx), 1);
    assert_eq!(calls(&stage), [GiveFront]);
    Ok(())
}

#[test]
fn closing_a_window_while_the_main_one_shows_gives_nothing() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.commit(second_window());
    stage.commit(close_second());
    assert_eq!(windows(&mut stage.cx.cx), 1);
    assert_eq!(calls(&stage), []);
    Ok(())
}

#[test]
fn a_commit_that_swaps_the_only_window_on_screen_keeps_the_front() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.commit(second_window());
    hide_main(&mut stage);
    calls(&stage);
    let mut swap = close_second();
    swap.push(open_third());
    stage.commit(swap);
    assert_eq!(windows(&mut stage.cx.cx), 2);
    assert_eq!(calls(&stage), []);
    Ok(())
}

#[test]
fn a_window_opened_after_the_front_was_given_comes_on_screen() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    hide_main(&mut stage);
    calls(&stage);
    stage.commit(second_window());
    assert_eq!(calls(&stage), [Unhide]);
    // Once: the app is not hidden any more.
    stage.commit(vec![open_third()]);
    assert_eq!(calls(&stage), []);
    // Opening it activated nothing.
    assert_eq!(stage.menu.counts().activate, 0);
    Ok(())
}

#[test]
fn an_app_the_person_hid_stays_hidden_when_it_opens_a_window() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    hide_main(&mut stage);
    calls(&stage);
    // Hidden again by the person, however it came to the front in between.
    stage
        .cx
        .cx
        .update(|cx| cx.dispatch_action(&crate::app_menu::Hide));
    assert_eq!(stage.menu.counts().hide, 1);
    stage.commit(second_window());
    assert_eq!(windows(&mut stage.cx.cx), 2);
    assert_eq!(calls(&stage), []);
    Ok(())
}

#[test]
fn a_quit_gives_nothing() -> TestResult {
    let mut stage = Stage::menu_bar_app()?;
    stage.cx.update(|window, _| window.remove_window());
    stage.park();
    assert_eq!(calls(&stage), []);
    assert_eq!(*stage.shared.log.borrow(), ["quit"]);
    Ok(())
}

#[test]
fn a_windowed_app_never_gives_the_front() -> TestResult {
    let mut stage = Stage::open()?;
    stage.commit(second_window());
    // As if its main window were in the Dock, which takes it off screen too.
    let main = stage.process.window;
    main.update(&mut stage.cx.cx, |_, window, _| {
        crate::app_menu::PlatformEffects::hide_main(&*stage.menu, window);
    })?;
    calls(&stage);
    stage.commit(close_second());
    assert_eq!(calls(&stage), []);
    Ok(())
}
