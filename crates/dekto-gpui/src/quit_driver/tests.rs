//! Every quit the person asks for goes through the quit driver (QUIT-2), run through the
//! production process wiring with the test as the app's JS: what each route does with and
//! without a handler, how each effect of the gate is carried out, and that nothing of a
//! session that ended reaches the next. What the sender of a quit Apple Event hears is in
//! `sender_tests.rs`, the gate's own rules are in `quit_gate/tests.rs`, and what ends Dekto's
//! alert in `prompt/quit_alert/tests.rs`.

mod sender_tests;

use super::alert::WINDOW_CLOSED;
use super::file_dialog::{Results, dialog, on_main, open_dialog, taken};
use super::session_states::alert;
use super::session_support::{Stage, WaitingQuit, first_batch};
use super::status_items::declare;
use super::windows::{second_window, windows};
use super::*;
use crate::application::quit_routes::{SystemQuits, answer_at_app_quit, receive_system_quit};
use crate::headless::{MainWindowCall, StatusRow};
use crate::quit_gate::{
    QUIT_DELIVERY, QUIT_REFUSAL_WINDOW, QUIT_REFUSALS, QUIT_REFUSALS_TOTAL, QUIT_REPEAT,
};
use crate::status_item::recorded::Recorded;
use dekto_core::{HostApiError, QuitRequestId, StatusItem, StatusMenuItem, StatusRole};
use std::time::Duration;

use sender_tests::Senders;

const NOT_RESPONDING: &str = "“Notes” is not responding.";
const NOT_FINISHED: &str = "“Notes” has not finished closing.";
const ASKED_TO_STAY: &str = "“Notes” asked to stay open.";

/// The button indices of Dekto's alert.
const CANCEL: usize = 0;
const QUIT_ANYWAY: usize = 1;

fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).expect("a short time")
}

/// A way the person asks to quit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Route {
    /// Cmd-Q, the app menu's Quit and a `quit` role item, which share one action.
    Menu,
    /// The status item's `quit` role.
    Status,
    /// The quit Apple Event: Dock Quit, a scripted quit, logout.
    System,
    /// The main window's close button.
    CloseButton,
    /// Close Window, or Cmd-W, on the main window.
    CloseWindow,
}

impl Route {
    const ALL: [Self; 5] = [
        Self::Menu,
        Self::Status,
        Self::System,
        Self::CloseButton,
        Self::CloseWindow,
    ];
}

/// A running session whose app the test plays, and every route to its quit.
struct Scene {
    stage: Stage,
    status: Rc<Recorded>,
    system: SystemQuits,
    /// Who sent the quit Apple Events.
    senders: Senders,
}

impl Scene {
    /// A windowed app, its first batch on screen.
    fn open() -> Result<Self, Box<dyn Error>> {
        Ok(Self::on(Stage::open()?))
    }

    /// [`Scene::open`], with a handler.
    fn handled() -> Result<Self, Box<dyn Error>> {
        let scene = Self::open()?;
        scene.stage.handle().set_quit_requests(true);
        Ok(scene)
    }

    fn on(mut stage: Stage) -> Self {
        let status = Rc::new(Recorded::default());
        let platform = status.clone();
        let main = stage.process.window.into();
        stage
            .cx
            .cx
            .update(|cx| crate::status_item::install(|_| platform, main, cx));
        let quits = stage.process.quits.clone();
        let (system, requests) = SystemQuits::new(quits.clone());
        let exit = stage.process.exit.clone();
        stage.cx.cx.update(|cx| {
            answer_at_app_quit(cx, &exit);
            receive_system_quit(cx, requests, quits, ());
        });
        let senders = Senders::new(&stage.shared.log);
        let mut ops = first_batch().ops;
        ops.push(declare(vec![StatusItem {
            icon: None,
            title: Some("Notes".to_owned()),
            tooltip: None,
            label: None,
            menu: vec![StatusMenuItem::Role {
                role: StatusRole::Quit,
            }],
        }]));
        stage.commit(ops);
        let mut scene = Self {
            stage,
            status,
            system,
            senders,
        };
        scene.forget();
        scene
    }

    /// The person asks to quit by `route`; no task has run yet.
    fn press(&mut self, route: Route) {
        match route {
            Route::Menu => {
                let app = &mut self.stage.cx.cx;
                app.update(|cx| cx.dispatch_action(&crate::app_menu::Quit));
            }
            Route::Status => {
                let shown = self.status.shown();
                let StatusRow::Item { tag: Some(tag), .. } = &shown[0].menu[0] else {
                    panic!("a Quit row: {shown:?}")
                };
                let app = &mut self.stage.cx.cx;
                app.update(|cx| {
                    cx.global::<crate::status_item::StatusBar>().offer(tag.0);
                });
            }
            Route::System => self.senders.send_to(&self.system),
            Route::CloseButton => {
                if self.stage.cx.simulate_close() {
                    // As the platform does then.
                    self.stage.cx.update(|window, _| window.remove_window());
                }
            }
            Route::CloseWindow => self.stage.cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_action(Box::new(crate::app_menu::CloseWindow), cx);
            }),
        }
    }

    /// The person asks to quit by the menu bar, and everything that follows runs.
    fn quit(&mut self) {
        self.press(Route::Menu);
        self.stage.park();
    }

    fn pause(&mut self, time: Duration) {
        self.stage.advance(milliseconds(time));
    }

    /// The app's JS takes the request that waits, if one does.
    fn take(&self) -> Option<QuitRequestId> {
        let waiting = self.stage.shared.waiting_quit.take();
        waiting.map(|WaitingQuit { session, request }| {
            assert_eq!(session, self.stage.running());
            request
        })
    }

    /// The person asks by the menu bar and the app's JS takes the request.
    fn ask(&mut self) -> QuitRequestId {
        self.quit();
        self.take().expect("the app was asked")
    }

    fn answer(&mut self, request: QuitRequestId, quit: bool) {
        self.stage.handle().answer_quit(request, quit);
        self.stage.park();
    }

    /// The person clicks `button` of the alert shown last.
    fn click(&mut self, button: usize) {
        let answer = self.stage.shared.answers.borrow().last().cloned();
        let answer = answer.expect("an alert is shown");
        answer
            .try_send(button)
            .expect("the alert waits for a click");
        self.stage.park();
    }

    /// The titles of the alerts shown since the last call, Dekto's and the app's.
    fn alerts(&self) -> Vec<String> {
        self.stage.shared.titles.take()
    }

    /// The sheets ended and the quits since the last call.
    fn log(&self) -> Vec<&'static str> {
        self.stage.shared.log.take()
    }

    /// What every session heard about quits and alerts since the last call.
    fn heard(&self) -> Vec<String> {
        let calls = self.stage.shared.calls.take();
        calls
            .into_iter()
            .filter(|call| call.what.ends_with("quit") || call.what.starts_with("alert "))
            .map(|call| format!("{}: {}", call.session, call.what))
            .collect()
    }

    /// How often the main window was hidden and shown since the last call.
    fn main_window(&self) -> Vec<MainWindowCall> {
        self.stage.menu.main_window.take()
    }

    /// Forgets everything recorded so far.
    fn forget(&mut self) {
        self.alerts();
        self.log();
        self.heard();
        self.main_window();
    }

    /// Nothing about a quit has happened since the last call.
    fn assert_quiet(&self, case: &str) {
        assert_eq!(self.log(), [""; 0], "{case}");
        assert_eq!(self.heard(), [""; 0], "{case}");
        assert_eq!(self.alerts(), [""; 0], "{case}");
    }
}

/// A sheet of the app's that is up when the person asks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sheet {
    None,
    Alert,
    Panel,
    About,
}

impl Sheet {
    const ALL: [Self; 4] = [Self::None, Self::Alert, Self::Panel, Self::About];

    /// Shows it over `scene`. `panels` receives a panel's result.
    fn show(self, scene: &mut Scene, panels: &Results) -> TestResult {
        match self {
            Self::None => {}
            Self::Alert => scene.stage.handle().alert_blocking(alert())?,
            Self::Panel => dialog(&scene.stage, on_main(open_dialog(false, false)), panels),
            Self::About => scene.stage.cx.dispatch_action(crate::app_menu::About),
        }
        scene.stage.park();
        scene.forget();
        Ok(())
    }

    /// What its native end logs.
    fn ended(self) -> Vec<&'static str> {
        match self {
            Self::None => vec![],
            Self::Alert | Self::About => vec!["end sheet"],
            Self::Panel => vec!["end panel"],
        }
    }

    /// What session 1 hears of its alert when the sheet is ended.
    fn heard(self) -> Vec<String> {
        match self {
            Self::Alert => vec![format!("1: alert {:?} {WINDOW_CLOSED:?}", alert().id)],
            Self::None | Self::Panel | Self::About => vec![],
        }
    }

    fn assert_result(self, panels: &Results) {
        let expected = match self {
            Self::Panel => vec![Err(HostApiError::WindowClosed)],
            Self::None | Self::Alert | Self::About => vec![],
        };
        assert_eq!(taken(panels), expected, "{self:?}");
    }
}

#[test]
fn without_a_handler_every_route_quits_at_once_and_asks_nobody() -> TestResult {
    for route in Route::ALL {
        // An app that never had a handler, and one that has none any more.
        for had_one in [false, true] {
            let mut scene = Scene::open()?;
            if had_one {
                scene.stage.handle().set_quit_requests(true);
                scene.stage.handle().set_quit_requests(false);
            }
            scene.press(route);
            match route {
                // The person's click reaches these two through one task.
                Route::Status | Route::System => {
                    assert_eq!(scene.log(), [""; 0], "{route:?}");
                    assert!(scene.stage.cx.executor().tick(), "{route:?}");
                }
                Route::Menu | Route::CloseButton | Route::CloseWindow => {}
            }
            assert_eq!(scene.log(), ["quit"], "{route:?}");
            scene.stage.advance(milliseconds(QUIT_DELIVERY));
            scene.assert_quiet(&format!("{route:?}"));
            assert_eq!(scene.main_window(), [], "{route:?}");
        }
    }
    Ok(())
}

#[test]
fn without_a_handler_a_quit_ends_the_sheet_that_is_up_as_before() -> TestResult {
    for sheet in Sheet::ALL {
        // The other two routes need the main window's own controls, which a sheet covers.
        for route in [Route::Menu, Route::Status, Route::System] {
            let mut scene = Scene::open()?;
            let panels = Results::default();
            sheet.show(&mut scene, &panels)?;
            scene.press(route);
            scene.stage.park();
            let mut log = sheet.ended();
            log.push("quit");
            assert_eq!(scene.log(), log, "{route:?} over {sheet:?}");
            assert_eq!(scene.heard(), sheet.heard(), "{route:?} over {sheet:?}");
            sheet.assert_result(&panels);
        }
    }
    Ok(())
}

#[test]
fn with_a_handler_every_route_asks_and_the_answer_decides() -> TestResult {
    for route in Route::ALL {
        for quit in [false, true] {
            let case = format!("{route:?}, answered {quit}");
            let mut scene = Scene::handled()?;
            scene.press(route);
            // The close button and the menu ask from inside an update of the window: the
            // window is not brought forward and JS hears nothing before that ended.
            scene.assert_quiet(&case);
            assert_eq!(scene.main_window(), [], "{case}");
            scene.stage.park();
            assert_eq!(scene.heard(), ["1: ask quit"], "{case}");
            assert_eq!(scene.main_window(), [MainWindowCall::Show], "{case}");
            assert!(
                scene
                    .stage
                    .process
                    .window
                    .update(&mut scene.stage.cx.cx, |_, _, _| ())
                    .is_ok()
            );
            let request = scene.take().expect("the app was asked");
            // However long the person looks at the app's own question.
            scene.pause(Duration::from_secs(3_600));
            scene.heard();
            scene.assert_quiet(&case);
            scene.answer(request, quit);
            assert_eq!(
                scene.log(),
                if quit { vec!["quit"] } else { vec![] },
                "{case}"
            );
            assert_eq!(scene.alerts(), [""; 0], "{case}");
        }
    }
    Ok(())
}

/// Something that happens to a scene: what it is called, and how it starts.
type Happening = (&'static str, fn(&mut Scene));

#[test]
fn a_quit_the_person_did_not_ask_for_asks_nobody() -> TestResult {
    let ends: [Happening; 4] = [
        ("the runner's quit", |scene| scene.stage.handle().quit()),
        ("dekto dev's quit", |scene| scene.stage.replacer.quit()),
        ("the main window is gone", |scene| {
            scene.stage.cx.update(|window, _| window.remove_window());
        }),
        ("the process's own exit", |scene| {
            let exit = scene.stage.process.exit.clone();
            scene.stage.cx.cx.update(|cx| exit.quit(cx));
        }),
    ];
    for (how, quit) in ends {
        let mut scene = Scene::handled()?;
        quit(&mut scene);
        scene.stage.park();
        assert_eq!(scene.log(), ["quit"], "{how}");
        scene.assert_quiet(how);
    }
    // Nor does a replacement, which does not quit.
    let mut scene = Scene::handled()?;
    scene.stage.replace();
    scene.stage.show();
    scene.assert_quiet("a replacement");
    Ok(())
}

#[test]
fn a_menu_bar_app_hides_on_a_close_and_shows_its_window_before_it_asks() -> TestResult {
    for handled in [false, true] {
        let mut scene = Scene::on(Stage::menu_bar_app()?);
        scene.stage.handle().set_quit_requests(handled);
        // The first hide leaves nothing on screen, so it gives the front back too.
        for (route, calls) in [
            (
                Route::CloseButton,
                &[MainWindowCall::Hide, MainWindowCall::GiveFront][..],
            ),
            (Route::CloseWindow, &[MainWindowCall::Hide][..]),
        ] {
            scene.press(route);
            scene.stage.park();
            assert_eq!(scene.main_window(), calls, "{route:?}");
            scene.assert_quiet(&format!("{route:?}"));
        }
        let shown_when_asked = Rc::new(RefCell::new(Vec::new()));
        let (seen, menu) = (shown_when_asked.clone(), scene.stage.menu.clone());
        *scene.stage.shared.on_ask.borrow_mut() = Some(Box::new(move || {
            seen.borrow_mut()
                .extend_from_slice(&menu.main_window.borrow());
        }));
        scene.press(Route::Status);
        scene.stage.park();
        if handled {
            assert_eq!(scene.heard(), ["1: ask quit"]);
            assert_eq!(*shown_when_asked.borrow(), REVEALED);
            scene.assert_quiet("asked");
        } else {
            assert_eq!(scene.log(), ["quit"]);
            assert_eq!(scene.main_window(), []);
            scene.assert_quiet("not asked");
        }
    }
    Ok(())
}

/// What brings the hidden window of an app that gave the front back on screen.
const REVEALED: [MainWindowCall; 2] = [MainWindowCall::Unhide, MainWindowCall::Show];

#[test]
fn a_menu_bar_app_s_hidden_window_comes_back_for_its_question_and_for_the_next_one() -> TestResult {
    let mut scene = Scene::on(Stage::menu_bar_app()?);
    scene.stage.handle().set_quit_requests(true);
    for quit in [false, true] {
        scene.press(Route::CloseWindow);
        scene.stage.park();
        assert_eq!(
            scene.main_window(),
            [MainWindowCall::Hide, MainWindowCall::GiveFront]
        );
        scene.press(Route::Status);
        scene.stage.park();
        let request = scene.take().expect("the app was asked");
        assert_eq!(scene.main_window(), REVEALED);
        // "Save changes?", a sheet on the window that is on screen again.
        scene.stage.handle().alert_blocking(alert())?;
        scene.stage.park();
        assert_eq!(scene.alerts(), [alert().title]);
        scene.click(0);
        scene.log();
        scene.answer(request, quit);
        assert_eq!(scene.log(), if quit { vec!["quit"] } else { vec![] });
        scene.pause(QUIT_REFUSAL_WINDOW);
    }
    Ok(())
}

#[test]
fn a_menu_bar_app_hidden_while_it_is_asked_comes_back_for_dektos_alert() -> TestResult {
    let mut scene = Scene::on(Stage::menu_bar_app()?);
    scene.stage.handle().set_quit_requests(true);
    scene.ask();
    scene.pause(QUIT_REPEAT);
    scene.forget();
    scene.press(Route::CloseWindow);
    scene.stage.park();
    assert_eq!(
        scene.main_window(),
        [MainWindowCall::Hide, MainWindowCall::GiveFront]
    );
    // Hiding is no second request, and the first one is still open.
    scene.assert_quiet("hidden while asked");
    scene.press(Route::Status);
    scene.stage.park();
    assert_eq!(scene.main_window(), REVEALED);
    assert_eq!(scene.alerts(), [NOT_FINISHED]);
    scene.click(QUIT_ANYWAY);
    assert_eq!(scene.log(), ["quit"]);
    Ok(())
}

#[test]
fn the_app_hears_how_its_sheet_ended_before_it_is_asked_and_can_show_the_next() -> TestResult {
    for sheet in Sheet::ALL {
        let mut scene = Scene::handled()?;
        let panels = Results::default();
        sheet.show(&mut scene, &panels)?;
        let when_asked = Rc::new(std::cell::Cell::new(0));
        let (seen, results) = (when_asked.clone(), panels.clone());
        *scene.stage.shared.on_ask.borrow_mut() = Some(Box::new(move || {
            seen.set(results.lock().unwrap().len());
        }));
        scene.quit();
        let mut heard = sheet.heard();
        heard.push("1: ask quit".to_owned());
        assert_eq!(scene.heard(), heard, "{sheet:?}");
        assert_eq!(when_asked.get(), usize::from(sheet == Sheet::Panel));
        sheet.assert_result(&panels);
        assert_eq!(scene.log(), sheet.ended(), "{sheet:?}");
        let request = scene.take().expect("the app was asked");
        // "Save changes?"
        scene.stage.handle().alert_blocking(alert())?;
        scene.stage.park();
        assert_eq!(scene.alerts(), [alert().title], "{sheet:?}");
        scene.click(0);
        scene.answer(request, true);
        assert_eq!(scene.log(), ["quit"], "{sheet:?}");
    }
    Ok(())
}

#[test]
fn a_request_js_never_takes_is_withdrawn_at_exactly_the_delivery_time() -> TestResult {
    let mut scene = Scene::handled()?;
    scene.quit();
    scene.forget();
    scene.stage.advance(milliseconds(QUIT_DELIVERY) - 1);
    scene.assert_quiet("a moment before");
    scene.stage.advance(1);
    assert_eq!(scene.heard(), ["1: take back quit"]);
    assert_eq!(scene.alerts(), [NOT_RESPONDING]);
    assert_eq!(scene.take(), None);
    Ok(())
}

#[test]
fn a_request_js_took_in_time_is_left_to_the_app() -> TestResult {
    let mut scene = Scene::handled()?;
    scene.quit();
    scene.stage.advance(milliseconds(QUIT_DELIVERY) - 1);
    let request = scene.take().expect("the app was asked");
    scene.forget();
    scene.stage.advance(1);
    assert_eq!(scene.heard(), ["1: take back quit"]);
    scene.assert_quiet("taken");
    scene.answer(request, true);
    assert_eq!(scene.log(), ["quit"]);
    Ok(())
}

#[test]
fn an_answer_in_time_leaves_the_delivery_time_nothing_to_do() -> TestResult {
    let mut scene = Scene::handled()?;
    let request = scene.ask();
    scene.forget();
    scene.stage.advance(milliseconds(QUIT_DELIVERY) - 1);
    scene.answer(request, false);
    scene.pause(QUIT_DELIVERY);
    scene.assert_quiet("refused");

    // The next request has a delivery time of its own, whole.
    scene.quit();
    scene.forget();
    scene.stage.advance(milliseconds(QUIT_DELIVERY) - 1);
    scene.assert_quiet("asked again");
    scene.stage.advance(1);
    assert_eq!(scene.alerts(), [NOT_RESPONDING]);
    Ok(())
}

#[test]
fn a_held_cmd_q_asks_once_and_offers_nothing_more() -> TestResult {
    let mut scene = Scene::handled()?;
    scene.ask();
    scene.pause(QUIT_DELIVERY);
    scene.forget();
    // The key repeats for ten seconds, each time sooner than a new press would come.
    for _ in 0..100 {
        scene.stage.advance(100);
        scene.quit();
    }
    // The first repeat came after a pause, so it was a press: it opened Dekto's alert.
    assert_eq!(scene.alerts(), [NOT_FINISHED]);
    scene.assert_quiet("held over Dekto's alert");

    let mut scene = Scene::handled()?;
    for _ in 0..100 {
        scene.quit();
        scene.take();
        scene.stage.advance(milliseconds(QUIT_REPEAT) - 1);
    }
    assert_eq!(
        scene.heard(),
        ["1: ask quit", "1: take back quit"],
        "one question and its delivery time"
    );
    scene.assert_quiet("held");
    Ok(())
}

#[test]
fn presses_in_one_turn_are_one_press() -> TestResult {
    let mut scene = Scene::handled()?;
    for route in Route::ALL {
        scene.press(route);
    }
    scene.stage.park();
    assert_eq!(scene.heard(), ["1: ask quit"]);
    scene.assert_quiet("one press");
    Ok(())
}

#[test]
fn asking_again_offers_dektos_alert_and_every_end_of_it_is_carried_out() -> TestResult {
    for taken in [false, true] {
        for (button, quits) in [
            (Some(CANCEL), false),
            (Some(QUIT_ANYWAY), true),
            (None, true),
        ] {
            let case = format!("taken {taken}, {button:?}");
            let mut scene = Scene::handled()?;
            scene.quit();
            let request = if taken { scene.take() } else { None };
            scene.pause(QUIT_REPEAT);
            scene.forget();
            scene.quit();
            let title = if taken { NOT_FINISHED } else { NOT_RESPONDING };
            assert_eq!(scene.alerts(), [title], "{case}");
            assert_eq!(scene.main_window(), [MainWindowCall::Show], "{case}");
            assert_eq!(scene.take(), None, "{case}");

            // Asking while it is up only brings the window forward.
            scene.pause(QUIT_REPEAT);
            scene.forget();
            scene.quit();
            assert_eq!(scene.main_window(), [MainWindowCall::Show], "{case}");
            scene.assert_quiet(&case);
            // And a late answer decides nothing.
            if let Some(request) = request {
                scene.answer(request, true);
                scene.assert_quiet(&case);
            }

            if let Some(button) = button {
                scene.click(button);
            } else {
                // The platform gave it up without an answer: it was never shown.
                scene.stage.shared.answers.borrow_mut().clear();
                scene.stage.park();
            }
            assert_eq!(
                scene.log(),
                if quits { vec!["quit"] } else { vec![] },
                "{case}"
            );
            if !quits {
                scene.pause(QUIT_REPEAT);
                scene.quit();
                assert_eq!(scene.heard(), ["1: ask quit"], "{case}");
            }
        }
    }
    Ok(())
}

#[test]
fn every_route_counts_as_asking_again() -> TestResult {
    for first in Route::ALL {
        for second in Route::ALL {
            let mut scene = Scene::handled()?;
            scene.press(first);
            scene.stage.park();
            assert!(scene.take().is_some(), "{first:?}");
            scene.pause(QUIT_REPEAT);
            scene.forget();
            scene.press(second);
            scene.stage.park();
            assert_eq!(scene.alerts(), [NOT_FINISHED], "{first:?}, {second:?}");
        }
    }
    Ok(())
}

#[test]
fn an_app_with_several_windows_is_asked_once_and_keeps_them_all_until_it_quits() -> TestResult {
    let mut scene = Scene::handled()?;
    scene.stage.commit(second_window());
    assert_eq!(windows(&mut scene.stage.cx.cx), 2);
    let request = scene.ask();
    assert_eq!(scene.heard(), ["1: ask quit"]);
    scene.answer(request, false);
    assert_eq!(windows(&mut scene.stage.cx.cx), 2);
    scene.assert_quiet("refused");
    Ok(())
}

#[test]
fn an_app_that_refused_twice_is_not_asked_a_third_time() -> TestResult {
    let mut scene = Scene::handled()?;
    for _ in 0..QUIT_REFUSALS {
        let request = scene.ask();
        scene.answer(request, false);
        scene.pause(QUIT_REPEAT);
    }
    scene.forget();
    scene.quit();
    assert_eq!(scene.alerts(), [ASKED_TO_STAY]);
    scene.assert_quiet("not asked");
    Ok(())
}

#[test]
fn only_the_open_requests_first_answer_counts() -> TestResult {
    let mut scene = Scene::handled()?;
    let first = scene.ask();
    scene.answer(first, false);
    scene.pause(QUIT_REPEAT);
    let open = scene.ask();
    let later = open.next().expect("an identity left");
    scene.forget();
    for spent in [first, later] {
        scene.answer(spent, true);
    }
    scene.assert_quiet("spent answers");
    // A good answer is not lost between spent ones the main thread has not looked at yet.
    let handle = scene.stage.handle();
    handle.answer_quit(first, false);
    handle.answer_quit(open, true);
    handle.answer_quit(open, false);
    handle.answer_quit(later, false);
    scene.stage.park();
    assert_eq!(scene.log(), ["quit"]);
    Ok(())
}

#[test]
fn a_full_command_queue_holds_up_neither_the_handler_nor_the_answer() -> TestResult {
    let fill = |scene: &Scene| {
        let handle = scene.stage.handle();
        while handle.submit(batch(vec![])).is_ok() {}
        handle
    };
    let mut scene = Scene::open()?;
    fill(&scene).set_quit_requests(true);
    // Nothing of the queue has run when the close button decides.
    assert!(!scene.stage.cx.simulate_close());
    scene.stage.park();
    let request = scene.take().expect("the app was asked");
    scene.forget();
    fill(&scene).answer_quit(request, true);
    scene.stage.park();
    assert_eq!(scene.log(), ["quit"]);
    Ok(())
}

#[test]
fn an_unmounted_handler_decides_the_next_request_and_not_the_open_one() -> TestResult {
    let mut scene = Scene::handled()?;
    let request = scene.ask();
    scene.stage.handle().set_quit_requests(false);
    scene.pause(QUIT_REPEAT);
    scene.forget();
    // The app may still be saving.
    scene.quit();
    assert_eq!(scene.log(), [""; 0]);
    assert_eq!(scene.alerts(), [NOT_FINISHED]);
    scene.click(CANCEL);
    scene.answer(request, true);
    scene.pause(QUIT_REPEAT);
    scene.forget();
    scene.press(Route::CloseButton);
    assert_eq!(scene.log(), ["quit"]);
    Ok(())
}

#[test]
fn once_the_person_quit_nothing_is_asked_again() -> TestResult {
    let mut scene = Scene::handled()?;
    let request = scene.ask();
    scene.answer(request, true);
    scene.pause(QUIT_REPEAT);
    scene.forget();
    // The platform has the first one; a menu Quit asks it again, as it always did.
    scene.press(Route::Menu);
    assert_eq!(scene.log(), ["quit"]);
    scene.stage.park();
    scene.assert_quiet("quitting");

    // Nor for a press still waiting for its turn when a later one quit.
    let mut scene = Scene::handled()?;
    scene.press(Route::Menu);
    scene.stage.handle().set_quit_requests(false);
    scene.press(Route::Menu);
    assert_eq!(scene.log(), ["quit"]);
    scene.stage.handle().set_quit_requests(true);
    scene.stage.park();
    scene.assert_quiet("a press before the quit");
    Ok(())
}

/// How far a question is when its session ends.
#[derive(Clone, Copy, Debug)]
enum Open {
    Asked,
    Deciding,
    Alert,
}

/// How a session ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Replaced,
    Stopped,
    Failed,
}

#[test]
fn a_session_that_ends_takes_its_question_with_it() -> TestResult {
    for open in [Open::Asked, Open::Deciding, Open::Alert] {
        for end in [End::Replaced, End::Stopped, End::Failed] {
            let case = format!("{open:?}, {end:?}");
            let mut scene = Scene::handled()?;
            scene.quit();
            let request = scene.stage.shared.waiting_quit.get().expect(&case).request;
            match open {
                Open::Asked => {}
                Open::Deciding => assert!(scene.take().is_some()),
                Open::Alert => {
                    scene.take();
                    scene.pause(QUIT_REPEAT);
                    scene.quit();
                }
            }
            scene.forget();
            let old = scene.stage.handle();
            match end {
                End::Replaced => {
                    scene.stage.replace();
                }
                End::Stopped => old.try_show_stopped()?,
                End::Failed => scene.stage.commit(vec![Op::Destroy { id: id(99_999) }]),
            }
            scene.stage.park();
            // Only Dekto's alert goes, and what it would have decided with it.
            let ended: &[&str] = match open {
                Open::Alert => &["end sheet"],
                Open::Asked | Open::Deciding => &[],
            };
            assert_eq!(scene.log(), ended, "{case}");
            scene.assert_quiet(&case);
            scene.stage.shared.waiting_quit.set(None);

            // Its flag, its answer and its timer are nobody's.
            old.set_quit_requests(true);
            old.answer_quit(request, true);
            scene.pause(QUIT_DELIVERY);
            scene.assert_quiet(&case);

            scene.press(Route::CloseButton);
            assert_eq!(scene.log(), ["quit"], "{case}");
            scene.stage.park();
            scene.assert_quiet(&case);
        }
    }
    Ok(())
}

#[test]
fn nothing_of_a_replaced_session_touches_the_next_ones_question() -> TestResult {
    let mut scene = Scene::handled()?;
    let first = scene.ask();
    let old = scene.stage.handle();
    scene.stage.advance(milliseconds(QUIT_DELIVERY) - 500);
    scene.stage.replace();
    scene.stage.commit(first_batch().ops);
    scene.stage.handle().set_quit_requests(true);
    scene.forget();
    // Neither the press nor the refusals of the old session count in this one.
    scene.quit();
    assert_eq!(scene.heard(), ["2: ask quit"]);
    let waiting = scene.stage.shared.waiting_quit.get().expect("asked");
    assert_ne!(waiting.request, first);

    old.set_quit_requests(false);
    for request in [first, waiting.request] {
        old.answer_quit(request, true);
    }
    // The old request's delivery time ends now; this one's has 1.5 s to go.
    scene.stage.advance(500);
    scene.assert_quiet("the old session");
    scene.stage.advance(milliseconds(QUIT_DELIVERY) - 501);
    scene.assert_quiet("a moment before");
    scene.stage.advance(1);
    assert_eq!(scene.heard(), ["2: take back quit"]);
    assert_eq!(scene.alerts(), [NOT_RESPONDING]);
    Ok(())
}

#[test]
fn a_session_that_stops_keeps_the_app_s_own_alert() -> TestResult {
    for end in [End::Stopped, End::Failed] {
        let mut scene = Scene::open()?;
        Sheet::Alert.show(&mut scene, &Results::default())?;
        match end {
            End::Stopped => scene.stage.handle().try_show_stopped()?,
            _ => scene.stage.commit(vec![Op::Destroy { id: id(99_999) }]),
        }
        scene.stage.park();
        scene.assert_quiet(&format!("{end:?}"));
        scene.click(0);
        assert_eq!(scene.heard().len(), 1, "{end:?}");
    }
    Ok(())
}

#[test]
fn a_refused_replacement_keeps_the_question_open() -> TestResult {
    let mut scene = Scene::handled()?;
    let request = scene.ask();
    scene
        .stage
        .cx
        .update(|window, _| window.set_scale_factor(0.0));
    scene.stage.replace();
    assert_eq!(scene.stage.shared.refused.borrow().len(), 1);
    scene
        .stage
        .cx
        .update(|window, _| window.set_scale_factor(2.0));
    scene.forget();
    scene.answer(request, true);
    assert_eq!(scene.log(), ["quit"]);
    Ok(())
}

/// A session that replaced another shows that one's last frame until its first commit, for
/// at most two seconds, and no sheet can be shown over it. A person who asks twice in that
/// time gets out, as the alert that cannot be shown quits: the new session has drawn
/// nothing yet, so there is nothing of it to lose.
#[test]
fn a_session_still_held_is_asked_and_asking_it_again_quits() -> TestResult {
    let mut scene = Scene::open()?;
    scene.stage.replace();
    assert!(scene.stage.held().is_some());
    scene.stage.handle().set_quit_requests(true);
    scene.forget();
    scene.quit();
    assert_eq!(scene.heard(), ["2: ask quit"]);
    assert_eq!(scene.main_window(), [MainWindowCall::Show]);
    scene.pause(QUIT_REPEAT);
    assert!(scene.stage.held().is_some());
    scene.quit();
    assert_eq!(scene.log(), ["quit"]);
    assert_eq!(scene.alerts(), [""; 0]);
    Ok(())
}

/// What the app's JS does once it has refused as often as a case says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Misbehaviour {
    NeverTakes,
    TakesAndNeverAnswers,
    AlwaysRefuses,
    /// Takes, then answers with identities that are not the open one's.
    AnswersSpent,
    /// Mounts and unmounts its handler around every request.
    TogglesTheHandler,
}

impl Misbehaviour {
    const ALL: [Self; 5] = [
        Self::NeverTakes,
        Self::TakesAndNeverAnswers,
        Self::AlwaysRefuses,
        Self::AnswersSpent,
        Self::TogglesTheHandler,
    ];

    /// What JS does after the person's press number `press`.
    fn react(self, scene: &mut Scene, press: usize) {
        match self {
            Self::NeverTakes => {}
            Self::TakesAndNeverAnswers => {
                scene.take();
            }
            Self::AlwaysRefuses => refuse(scene),
            Self::AnswersSpent => {
                if let Some(open) = scene.take() {
                    let handle = scene.stage.handle();
                    if open != QuitRequestId::FIRST {
                        handle.answer_quit(QuitRequestId::FIRST, true);
                    }
                    handle.answer_quit(open.next().expect("an identity left"), true);
                }
            }
            Self::TogglesTheHandler => {
                // Refuses with none left to ask, or holds the request with one mounted.
                if press % 2 == 1 {
                    refuse(scene);
                } else {
                    scene.take();
                }
                scene
                    .stage
                    .handle()
                    .set_quit_requests(press.is_multiple_of(2));
            }
        }
    }
}

fn refuse(scene: &mut Scene) {
    if let Some(request) = scene.take() {
        scene.stage.handle().answer_quit(request, false);
    }
}

/// The gate's promise over the whole driver: a person who keeps asking, with pauses of at
/// least a second, gets out or is offered Dekto's alert by their sixth request, and by the
/// third when the app refuses quickly.
#[test]
fn whatever_the_app_does_a_person_who_keeps_asking_gets_out() -> TestResult {
    let pauses = [
        QUIT_REPEAT,
        QUIT_REFUSAL_WINDOW / 2 + Duration::from_millis(1),
        Duration::from_secs(3_600),
    ];
    for misbehaviour in Misbehaviour::ALL {
        for pause in pauses {
            for route in [Route::Menu, Route::System, Route::CloseButton] {
                let mut scene = Scene::handled()?;
                for refusals in 0..=QUIT_REFUSALS_TOTAL {
                    let case = format!("{misbehaviour:?}, {pause:?}, {route:?}, {refusals}");
                    let mut presses = 0;
                    let offered = loop {
                        presses += 1;
                        assert!(presses <= QUIT_REFUSALS_TOTAL + 1, "{case}");
                        scene.press(route);
                        scene.stage.park();
                        if presses <= refusals {
                            refuse(&mut scene);
                        } else {
                            misbehaviour.react(&mut scene, presses);
                        }
                        scene.pause(pause);
                        if !scene.alerts().is_empty() {
                            break true;
                        }
                        if scene.log().contains(&"quit") {
                            break false;
                        }
                    };
                    if pause == QUIT_REPEAT {
                        assert!(presses <= QUIT_REFUSALS + 1, "{case}: {presses}");
                    }
                    if offered {
                        // Cancel starts afresh, whatever the app did before.
                        scene.click(CANCEL);
                        scene.pause(pause);
                        scene.stage.handle().set_quit_requests(true);
                        scene.stage.shared.waiting_quit.set(None);
                        assert_eq!(scene.log(), [""; 0], "{case}");
                        scene.senders.assert_nobody_waits(&case);
                    } else {
                        assert_eq!(misbehaviour, Misbehaviour::TogglesTheHandler, "{case}");
                        scene.senders.assert_nobody_waits(&case);
                        scene = Scene::handled()?;
                    }
                }
            }
        }
    }
    Ok(())
}
