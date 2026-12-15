//! What the sender of a quit Apple Event hears, and that it hears it exactly once, however
//! the question ends (QUIT-2). The senders here are stand-ins that go through the route the
//! real handler uses; `tests/platform_quit_event.rs` checks the real events.

use super::*;
use crate::quit_replies::{MAX_WAITING, Reply, Waiting};

/// Where one sender stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sender {
    /// Its event was never suspended: it got the handler's empty reply, success, at once.
    AnsweredAtOnce,
    Waits,
    Heard(Reply),
}

use Sender::{AnsweredAtOnce, Heard, Waits};

/// The senders of the events so far, oldest first.
#[derive(Clone)]
pub(super) struct Senders {
    all: Rc<RefCell<Vec<Sender>>>,
    log: Log,
}

/// One suspended event, resumed when it is dropped, as `quit_event`'s is.
struct Suspended {
    sender: usize,
    reply: Reply,
    senders: Senders,
}

impl Suspended {
    fn answer(mut self, reply: Reply) {
        self.reply = reply;
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        if self.reply == Reply::Quits {
            assert!(
                !self.senders.log.borrow().contains(&"quit"),
                "a sender hears of the quit before the platform does"
            );
        }
        let before = std::mem::replace(
            &mut self.senders.all.borrow_mut()[self.sender],
            Heard(self.reply),
        );
        assert_eq!(before, Waits, "an event is resumed once");
    }
}

impl Senders {
    pub(super) fn new(log: &Log) -> Self {
        Self {
            all: Rc::default(),
            log: log.clone(),
        }
    }

    /// One more sender's event arrives at `system`.
    pub(super) fn send_to(&self, system: &SystemQuits) {
        let sender = self.all.borrow().len();
        self.all.borrow_mut().push(AnsweredAtOnce);
        system.request(|| {
            self.all.borrow_mut()[sender] = Waits;
            let suspended = Suspended {
                sender,
                reply: Reply::StaysOpen,
                senders: self.clone(),
            };
            let waiting: Waiting = Box::new(move |reply| suspended.answer(reply));
            Some(waiting)
        });
    }

    fn all(&self) -> Vec<Sender> {
        self.all.borrow().clone()
    }

    pub(super) fn assert_nobody_waits(&self, case: &str) {
        assert!(!self.all().contains(&Waits), "{case}");
    }
}

/// How a question ends: what it is called, when it can, how it does, and what that means for
/// a sender.
struct Ending {
    name: &'static str,
    ends: fn(Open) -> bool,
    end: fn(&mut Scene, QuitRequestId),
    heard: Reply,
}

fn any(_: Open) -> bool {
    true
}

fn by_the_app(open: Open) -> bool {
    matches!(open, Open::Deciding)
}

fn by_the_alert(open: Open) -> bool {
    matches!(open, Open::Alert)
}

const ENDINGS: [Ending; 13] = [
    Ending {
        name: "the app agrees",
        ends: by_the_app,
        end: |scene, request| scene.answer(request, true),
        heard: Reply::Quits,
    },
    Ending {
        name: "the app refuses",
        ends: by_the_app,
        end: |scene, request| scene.answer(request, false),
        heard: Reply::StaysOpen,
    },
    Ending {
        name: "Cancel",
        ends: by_the_alert,
        end: |scene, _| scene.click(CANCEL),
        heard: Reply::StaysOpen,
    },
    Ending {
        name: "Quit Anyway",
        ends: by_the_alert,
        end: |scene, _| scene.click(QUIT_ANYWAY),
        heard: Reply::Quits,
    },
    Ending {
        name: "the alert could not be shown",
        ends: by_the_alert,
        end: |scene, _| scene.stage.shared.answers.borrow_mut().clear(),
        heard: Reply::Quits,
    },
    Ending {
        name: "the session is replaced",
        ends: any,
        end: |scene, _| {
            scene.stage.replace();
        },
        heard: Reply::StaysOpen,
    },
    Ending {
        name: "the session stops",
        ends: any,
        end: |scene, _| scene.stage.handle().try_show_stopped().unwrap(),
        heard: Reply::StaysOpen,
    },
    Ending {
        name: "the session fails",
        ends: any,
        end: |scene, _| scene.stage.commit(vec![Op::Destroy { id: id(99_999) }]),
        heard: Reply::StaysOpen,
    },
    Ending {
        name: "the runner quits",
        ends: any,
        end: |scene, _| scene.stage.handle().quit(),
        heard: Reply::Quits,
    },
    Ending {
        name: "dekto dev quits",
        ends: any,
        end: |scene, _| scene.stage.replacer.quit(),
        heard: Reply::Quits,
    },
    Ending {
        name: "the main window goes",
        ends: any,
        end: |scene, _| scene.stage.cx.update(|window, _| window.remove_window()),
        heard: Reply::Quits,
    },
    Ending {
        name: "the process's own exit",
        ends: any,
        end: |scene, _| {
            let exit = scene.stage.process.exit.clone();
            scene.stage.cx.cx.update(|cx| exit.quit(cx));
        },
        heard: Reply::Quits,
    },
    Ending {
        name: "the platform quits by itself",
        ends: any,
        end: |scene, _| scene.stage.cx.cx.update(gpui::App::shutdown),
        heard: Reply::Quits,
    },
];

/// An open question, with a sender that asked it, or joined the menu's, and one that
/// repeats the last press.
fn open_question(first: Route, open: Open) -> Result<(Scene, QuitRequestId), Box<dyn Error>> {
    let mut scene = Scene::handled()?;
    scene.press(first);
    scene.stage.park();
    let request = scene
        .stage
        .shared
        .waiting_quit
        .get()
        .expect("asked")
        .request;
    if !matches!(open, Open::Asked) {
        scene.take();
    }
    if matches!(open, Open::Alert) {
        scene.pause(QUIT_REPEAT);
        // This one takes the app's question over.
        scene.press(Route::System);
        scene.stage.park();
        assert_eq!(scene.alerts(), [NOT_FINISHED]);
    }
    scene.press(Route::System);
    scene.stage.park();
    Ok((scene, request))
}

#[test]
fn every_sender_waits_for_the_open_question_and_hears_how_it_ends_once() -> TestResult {
    for ending in ENDINGS {
        for open in [Open::Asked, Open::Deciding, Open::Alert] {
            if !(ending.ends)(open) {
                continue;
            }
            for first in [Route::System, Route::Menu] {
                let case = format!("{}, {open:?}, {first:?}", ending.name);
                let (mut scene, request) = open_question(first, open)?;
                let waiting = scene.senders.all();
                assert_eq!(waiting, vec![Waits; waiting.len()], "{case}");
                let senders = usize::from(first == Route::System)
                    + usize::from(matches!(open, Open::Alert))
                    + 1;
                assert_eq!(waiting.len(), senders, "{case}");

                (ending.end)(&mut scene, request);
                scene.stage.park();
                let heard = scene.senders.all();
                assert_eq!(heard, vec![Heard(ending.heard); senders], "{case}");
            }
        }
    }
    Ok(())
}

#[test]
fn without_anything_to_ask_a_sender_is_answered_inside_its_handler() -> TestResult {
    let ways: [Happening; 4] = [
        ("never a handler", |_| {}),
        ("none any more", |scene| {
            scene.stage.handle().set_quit_requests(true);
            scene.stage.handle().set_quit_requests(false);
        }),
        ("stopped", |scene| {
            scene.stage.handle().set_quit_requests(true);
            scene.stage.handle().try_show_stopped().unwrap();
        }),
        ("the next session", |scene| {
            scene.stage.handle().set_quit_requests(true);
            scene.stage.replace();
        }),
    ];
    for (way, prepare) in ways {
        let mut scene = Scene::open()?;
        prepare(&mut scene);
        scene.stage.park();
        scene.forget();
        scene.press(Route::System);
        assert_eq!(scene.senders.all(), [AnsweredAtOnce], "{way}");
        assert_eq!(scene.log(), [""; 0], "{way}");
        scene.stage.park();
        assert_eq!(scene.log(), ["quit"], "{way}");
        assert_eq!(scene.senders.all(), [AnsweredAtOnce], "{way}");
    }
    Ok(())
}

/// The app may still be saving, so its open question outlives its handler.
#[test]
fn a_sender_waits_for_an_open_question_whose_handler_is_gone() -> TestResult {
    let mut scene = Scene::handled()?;
    let request = scene.ask();
    scene.stage.handle().set_quit_requests(false);
    scene.press(Route::System);
    scene.stage.park();
    assert_eq!(scene.senders.all(), [Waits]);
    scene.answer(request, false);
    assert_eq!(scene.senders.all(), [Heard(Reply::StaysOpen)]);
    Ok(())
}

#[test]
fn an_event_that_repeats_a_refused_press_hears_that_the_app_stays_open() -> TestResult {
    for first in [Route::Menu, Route::System] {
        let mut scene = Scene::handled()?;
        scene.press(first);
        scene.stage.park();
        let request = scene.take().expect("the app was asked");
        scene.answer(request, false);
        scene.stage.advance(milliseconds(QUIT_REPEAT) - 1);
        scene.forget();
        scene.press(Route::System);
        scene.stage.park();
        scene.assert_quiet(&format!("{first:?}"));
        let senders = scene.senders.all();
        assert_eq!(senders.last(), Some(&Heard(Reply::StaysOpen)), "{first:?}");
    }
    Ok(())
}

#[test]
fn each_question_answers_its_own_senders() -> TestResult {
    let mut scene = Scene::handled()?;
    scene.press(Route::System);
    scene.stage.park();
    let request = scene.take().expect("the app was asked");
    scene.answer(request, false);
    assert_eq!(scene.senders.all(), [Heard(Reply::StaysOpen)]);

    scene.pause(QUIT_REPEAT);
    scene.press(Route::System);
    scene.stage.park();
    assert_eq!(scene.senders.all(), [Heard(Reply::StaysOpen), Waits]);
    let request = scene.take().expect("the app was asked again");
    scene.answer(request, true);
    assert_eq!(
        scene.senders.all(),
        [Heard(Reply::StaysOpen), Heard(Reply::Quits)]
    );
    Ok(())
}

/// The refusal of the question before it is none of an event's whose own request waits for
/// its turn: that request asks again.
#[test]
fn an_event_not_decided_yet_is_not_answered_by_the_question_before_it() -> TestResult {
    let mut scene = Scene::handled()?;
    let request = scene.ask();
    scene.pause(QUIT_REPEAT);
    scene.stage.handle().answer_quit(request, false);
    scene.press(Route::System);
    scene.stage.park();
    assert_eq!(scene.senders.all(), [Waits]);
    let request = scene.take().expect("the app was asked again");
    scene.answer(request, true);
    assert_eq!(scene.senders.all(), [Heard(Reply::Quits)]);
    Ok(())
}

#[test]
fn an_event_not_decided_yet_hears_of_a_quit_that_comes_first() -> TestResult {
    let ways: [Happening; 4] = [
        ("the process's own exit", |scene| {
            let exit = scene.stage.process.exit.clone();
            scene.stage.cx.cx.update(|cx| exit.quit(cx));
        }),
        ("the platform quits by itself", |scene| {
            scene.stage.cx.cx.update(gpui::App::shutdown);
        }),
        ("the handler goes", |scene| {
            scene.stage.handle().set_quit_requests(false);
            scene.stage.park();
        }),
        ("the session is replaced, and the next has none", |scene| {
            scene.stage.replace_now().unwrap();
            scene.stage.park();
        }),
    ];
    for (way, quit) in ways {
        let mut scene = Scene::handled()?;
        scene.press(Route::System);
        assert_eq!(scene.senders.all(), [Waits], "{way}");
        quit(&mut scene);
        assert_eq!(scene.senders.all(), [Heard(Reply::Quits)], "{way}");
    }
    Ok(())
}

#[test]
fn once_the_app_quits_a_sender_is_answered_at_once() -> TestResult {
    let ways: [Happening; 2] = [
        ("the app agreed", |scene| {
            let request = scene.ask();
            scene.answer(request, true);
        }),
        ("the runner quit", |scene| scene.stage.handle().quit()),
    ];
    for (way, quit) in ways {
        let mut scene = Scene::handled()?;
        quit(&mut scene);
        scene.stage.park();
        scene.press(Route::System);
        assert_eq!(scene.senders.all(), [AnsweredAtOnce], "{way}");
    }
    Ok(())
}

#[test]
fn a_platform_quit_answers_before_the_hooks_after_it_run() -> TestResult {
    let mut scene = Scene::handled()?;
    let heard = Rc::new(RefCell::new(Vec::new()));
    let (seen, senders) = (heard.clone(), scene.senders.clone());
    // Where `run_process` has the shutdown hook, which may end the process.
    scene.stage.cx.cx.update(|cx| {
        cx.on_app_quit(move |_| {
            *seen.borrow_mut() = senders.all();
            async {}
        })
        .detach();
    });
    scene.press(Route::System);
    scene.stage.cx.cx.update(gpui::App::shutdown);
    assert_eq!(*heard.borrow(), [Heard(Reply::Quits)]);
    Ok(())
}

#[test]
fn an_event_nobody_waits_for_asks_the_app_all_the_same() -> TestResult {
    let mut scene = Scene::handled()?;
    scene.system.request(|| None);
    scene.stage.park();
    assert_eq!(scene.heard(), ["1: ask quit"]);
    Ok(())
}

#[test]
fn past_the_limit_a_sender_is_answered_at_once_and_the_rest_wait() -> TestResult {
    let mut scene = Scene::handled()?;
    // Some wait for the open question and some for their own request's turn.
    for _ in 0..MAX_WAITING / 2 {
        scene.press(Route::System);
    }
    scene.stage.park();
    for _ in 0..=MAX_WAITING / 2 {
        scene.press(Route::System);
    }
    let mut expected = vec![Waits; MAX_WAITING];
    expected.push(AnsweredAtOnce);
    assert_eq!(scene.senders.all(), expected);

    scene.stage.park();
    let request = scene.take().expect("the app was asked");
    scene.answer(request, false);
    scene.senders.assert_nobody_waits("refused");
    // Their places are free again.
    scene.press(Route::System);
    assert_eq!(scene.senders.all().last(), Some(&Waits));
    Ok(())
}
