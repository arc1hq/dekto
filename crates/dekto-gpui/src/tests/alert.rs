use super::*;
use crate::headless::PendingAlert;
use crate::prompt::{
    Answer, Controller, EndSheet, Focus, Presented, Presenter, PromptButton, Spec,
};
use crate::quit_driver::QuitDriver;
use crate::session::Submissions;
use dekto_core::{
    AlertButton, AlertButtonStyle, AlertDismissReason, AlertLevel, AlertRequest, AlertRequestId,
    AlertResult, AlertServiceError,
};
use gpui::{PromptLevel, WindowHandle};

pub(super) type Completions = Rc<RefCell<Vec<crate::headless::AlertCompletion>>>;

/// Answer senders, in presentation order; dropping one cancels its receiver.
pub(super) type Answers = Rc<RefCell<Vec<async_channel::Sender<usize>>>>;

pub(super) fn second() -> AlertRequestId {
    AlertRequestId::FIRST
        .next()
        .expect("the second token exists")
}

pub(super) fn request(token: AlertRequestId) -> AlertRequest {
    AlertRequest {
        id: token,
        root: id(0),
        title: "Delete item?".into(),
        message: Some("This cannot be undone.".into()),
        buttons: vec![
            AlertButton {
                text: "Keep".into(),
                style: AlertButtonStyle::Default,
            },
            AlertButton {
                text: "Cancel".into(),
                style: AlertButtonStyle::Cancel,
            },
        ],
        level: AlertLevel::Warning,
    }
}

fn boxed(node: u64) -> Op {
    fixtures::view(
        node,
        Props {
            style: fixtures::sized(10.0, 10.0).into(),
            ..Props::default()
        },
    )
}

pub(super) const WINDOW_CLOSED: Result<AlertResult, AlertServiceError> =
    Ok(AlertResult::Dismissed {
        reason: AlertDismissReason::WindowClosed,
    });

const NATIVE_CANCELLED: Result<AlertResult, AlertServiceError> = Ok(AlertResult::Dismissed {
    reason: AlertDismissReason::NativeCancelled,
});

/// Sends `index` as the answer to the `prompt`th presentation; false if that prompt
/// does not exist or its receiver is gone.
pub(super) fn answer(answers: &Answers, prompt: usize, index: usize) -> bool {
    answers
        .borrow()
        .get(prompt)
        .is_some_and(|sender| sender.try_send(index).is_ok())
}

/// Work a test runs inside the seam's end-sheet call, standing in for `AppKit`
/// calling the alert's completion synchronously from `endSheet:returnCode:`.
pub(super) type DuringEnd = Rc<RefCell<Option<Box<dyn FnOnce()>>>>;

/// A presenter seam that records each spec and hands its answer channel to the test.
/// Each presentation's end-sheet work appends "end sheet" to `log`, then runs the
/// work in `during`, if any.
pub(super) fn sheet_seam(
    log: &Log,
    during: &DuringEnd,
) -> (Presenter, Rc<RefCell<Vec<Spec>>>, Answers) {
    let specs = Rc::new(RefCell::new(Vec::new()));
    let answers: Answers = Rc::default();
    let (recorded, senders) = (specs.clone(), answers.clone());
    let (log, during) = (log.clone(), during.clone());
    let presenter: Presenter = Rc::new(move |spec, _, _| {
        recorded.borrow_mut().push(spec);
        let (sender, receiver) = async_channel::bounded(1);
        senders.borrow_mut().push(sender);
        let answer: Answer = Box::pin(async move { receiver.recv().await.ok() });
        let (log, during) = (log.clone(), during.clone());
        let end_sheet: EndSheet = Box::new(move || {
            log.borrow_mut().push("end sheet");
            let work = during.borrow_mut().take();
            if let Some(work) = work {
                work();
            }
        });
        Presented {
            answer,
            end_sheet: Some(end_sheet),
        }
    });
    (presenter, specs, answers)
}

/// [`sheet_seam`] for tests that never end a sheet.
pub(super) fn seam() -> (Presenter, Rc<RefCell<Vec<Spec>>>, Answers) {
    sheet_seam(&Log::default(), &DuringEnd::default())
}

pub(super) fn controlled(
    cx: &mut TestAppContext,
    presenter: Presenter,
) -> (WindowHandle<Surface>, Controller, Completions) {
    let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let completions: Completions = Rc::default();
    let recorded = completions.clone();
    let controller = cx.update(|cx| {
        Controller::install(
            cx,
            window,
            id(0),
            presenter,
            Rc::new(move |token, result| recorded.borrow_mut().push((token, result))),
        )
    });
    (window, controller, completions)
}

pub(super) fn open(cx: &mut TestAppContext, controller: &Controller, request: AlertRequest) {
    cx.update(|cx| controller.open(request, cx));
    cx.run_until_parked();
}

fn close(cx: &mut TestAppContext, window: WindowHandle<Surface>) {
    assert!(
        window
            .update(cx, |_, window, _| window.remove_window())
            .is_ok()
    );
    cx.run_until_parked();
}

fn handle(capacity: usize) -> (Handle, async_channel::Receiver<crate::Command>) {
    let (commands, receiver) = async_channel::bounded(capacity);
    let (quit, _) = async_channel::bounded(1);
    (
        Handle::new(
            commands,
            quit,
            std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
                id(0),
                dekto_core::HostApiPolicy::default(),
            ))),
        ),
        receiver,
    )
}

#[gpui::test]
fn commit_alert_commit_stay_fifo_and_the_alert_never_touches_the_tree(cx: &mut TestAppContext) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let alert_log = log.clone();
    let presenter: Presenter = Rc::new(move |spec, _, _| {
        alert_log.borrow_mut().push(format!("alert {}", spec.title));
        Presented {
            answer: Box::pin(std::future::pending()),
            end_sheet: None,
        }
    });
    let (window, controller, completions) = controlled(cx, presenter);
    let view = window.root(cx).expect("test window");
    let (native, receiver) = handle(64);
    let applied = log.clone();
    cx.update(|cx| {
        support::receive_commands(
            cx,
            window,
            Submissions::of(receiver),
            controller,
            Box::new(|error| unreachable!("valid commits: {error}")),
            Some(Box::new(move |revision| {
                applied.borrow_mut().push(format!("commit {revision}"));
            })),
        )
        .detach();
    });
    let worker = std::thread::spawn(move || {
        assert!(
            native
                .submit(batch(vec![Op::Create {
                    id: id(65536),
                    kind: Kind::Raw("first".into()),
                }]))
                .is_ok()
        );
        assert!(
            native
                .alert_blocking(request(AlertRequestId::FIRST))
                .is_ok()
        );
        assert!(
            native
                .submit(batch(vec![Op::Text {
                    id: id(65536),
                    text: "second".into(),
                }]))
                .is_ok()
        );
    });
    assert!(worker.join().is_ok());
    cx.run_until_parked();
    assert_eq!(
        *log.borrow(),
        ["commit 2", "alert Delete item?", "commit 3"]
    );
    cx.read(|cx| {
        let surface = view.read(cx);
        assert_eq!(surface.tree(cx).revision(), 3);
        assert_eq!(surface.tree(cx).nodes().count(), 2);
    });
    assert!(completions.borrow().is_empty());
}

#[gpui::test]
fn requests_map_to_gpui_prompts_in_button_order(cx: &mut TestAppContext) {
    let (presenter, specs, answers) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    let mut critical = request(second());
    critical.level = AlertLevel::Critical;
    critical.message = None;
    critical.buttons = vec![
        AlertButton {
            text: "Cancel".into(),
            style: AlertButtonStyle::Cancel,
        },
        AlertButton {
            text: "One".into(),
            style: AlertButtonStyle::Default,
        },
        AlertButton {
            text: "Two".into(),
            style: AlertButtonStyle::Default,
        },
    ];
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert!(answer(&answers, 0, 0));
    cx.run_until_parked();
    open(cx, &controller, critical);
    let mut info = request(second().next().expect("the third token exists"));
    info.level = AlertLevel::Info;
    assert!(answer(&answers, 1, 2));
    cx.run_until_parked();
    open(cx, &controller, info);
    assert_eq!(
        *specs.borrow(),
        [
            Spec {
                level: PromptLevel::Warning,
                title: "Delete item?".into(),
                detail: Some("This cannot be undone.".into()),
                buttons: vec![
                    PromptButton::Other("Keep".into()),
                    PromptButton::Cancel("Cancel".into()),
                ],
                focus: Focus::Gpui,
            },
            Spec {
                level: PromptLevel::Critical,
                title: "Delete item?".into(),
                detail: None,
                buttons: vec![
                    PromptButton::Cancel("Cancel".into()),
                    PromptButton::Other("One".into()),
                    PromptButton::Other("Two".into()),
                ],
                focus: Focus::Gpui,
            },
            Spec {
                level: PromptLevel::Info,
                title: "Delete item?".into(),
                detail: Some("This cannot be undone.".into()),
                buttons: vec![
                    PromptButton::Other("Keep".into()),
                    PromptButton::Cancel("Cancel".into()),
                ],
                focus: Focus::Gpui,
            },
        ]
    );
    assert_eq!(
        *completions.borrow(),
        [
            (AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 })),
            (second(), Ok(AlertResult::Button { index: 2 })),
        ]
    );
}

#[gpui::test]
fn a_destructive_and_a_preferred_button_reach_the_presenter_and_answer_by_index(
    cx: &mut TestAppContext,
) {
    let (presenter, specs, answers) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    let mut asked = request(AlertRequestId::FIRST);
    asked.buttons = vec![
        AlertButton {
            text: "Keep".into(),
            style: AlertButtonStyle::Default,
        },
        AlertButton {
            text: "Archive".into(),
            style: AlertButtonStyle::Preferred,
        },
        AlertButton {
            text: "Delete".into(),
            style: AlertButtonStyle::Destructive,
        },
    ];
    open(cx, &controller, asked);
    assert_eq!(
        *specs.borrow(),
        [Spec {
            level: PromptLevel::Warning,
            title: "Delete item?".into(),
            detail: Some("This cannot be undone.".into()),
            buttons: vec![
                PromptButton::Other("Keep".into()),
                PromptButton::Preferred("Archive".into()),
                PromptButton::Destructive("Delete".into()),
            ],
            focus: Focus::Gpui,
        }]
    );
    assert!(answer(&answers, 0, 2));
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 2 }))]
    );
}

/// GPUI's test window has no `AppKit` view, so the alert goes through GPUI's prompt here,
/// as it does off macOS.
#[gpui::test]
fn where_dekto_has_no_alert_of_its_own_gpuis_prompt_shows_a_destructive_one(
    cx: &mut TestAppContext,
) {
    let (_, controller, completions) = controlled(cx, crate::prompt::native());
    let mut asked = request(AlertRequestId::FIRST);
    asked.buttons = vec![
        AlertButton {
            text: "Cancel".into(),
            style: AlertButtonStyle::Cancel,
        },
        AlertButton {
            text: "Delete".into(),
            style: AlertButtonStyle::Destructive,
        },
    ];
    open(cx, &controller, asked);
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 1 }))]
    );
}

#[gpui::test]
fn native_prompt_is_invoked_once_answers_by_index_and_ignores_late_duplicates(
    cx: &mut TestAppContext,
) {
    let (_, controller, completions) = controlled(cx, crate::prompt::native());
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert_eq!(
        cx.pending_prompt(),
        Some(("Delete item?".into(), "This cannot be undone.".into()))
    );
    // A second request while one is pending never reaches GPUI's prompt.
    open(cx, &controller, request(second()));
    assert_eq!(controller.invocations.get(), 1);
    assert_eq!(
        *completions.borrow(),
        [(second(), Err(AlertServiceError::Submission))]
    );
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(!controller.finish(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 })));
    assert!(!controller.finish(second(), Ok(AlertResult::Button { index: 0 })));
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [
            (second(), Err(AlertServiceError::Submission)),
            (AlertRequestId::FIRST, Ok(AlertResult::Button { index: 1 })),
        ]
    );
}

#[gpui::test]
fn a_foreign_root_is_refused_without_a_prompt(cx: &mut TestAppContext) {
    let (presenter, specs, _) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    let mut foreign = request(AlertRequestId::FIRST);
    foreign.root = id(1);
    open(cx, &controller, foreign);
    assert!(specs.borrow().is_empty());
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, Err(AlertServiceError::Submission))]
    );
}

#[gpui::test]
fn a_canceled_receiver_on_a_live_window_is_a_native_cancellation(cx: &mut TestAppContext) {
    let (presenter, _, answers) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert!(completions.borrow().is_empty());
    answers.borrow_mut().clear();
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, NATIVE_CANCELLED)]
    );
}

#[gpui::test]
fn an_out_of_range_native_index_is_a_typed_service_error(cx: &mut TestAppContext) {
    let (presenter, _, answers) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert!(answer(&answers, 0, 2));
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, Err(AlertServiceError::InvalidButton))]
    );
}

#[gpui::test]
fn closing_before_presentation_dismisses_once_without_a_prompt(cx: &mut TestAppContext) {
    let (presenter, specs, _) = seam();
    let (window, controller, completions) = controlled(cx, presenter);
    let (native, receiver) = handle(64);
    cx.update(|cx| {
        crate::application::close_on_window_exit(
            cx,
            window.window_id(),
            Submissions::of(receiver.clone()),
            quits().0,
        );
        support::receive_commands(
            cx,
            window,
            Submissions::of(receiver),
            controller.clone(),
            Box::new(|error| unreachable!("valid commits: {error}")),
            None,
        )
        .detach();
    });
    // The commit fails on the removed window first; the queued alert must still drain.
    assert!(native.submit(batch(vec![])).is_ok());
    assert!(
        native
            .alert_blocking(request(AlertRequestId::FIRST))
            .is_ok()
    );
    close(cx, window);
    assert!(specs.borrow().is_empty());
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
    // A request handed over after closure also resolves without presenting.
    open(cx, &controller, request(second()));
    assert!(specs.borrow().is_empty());
    assert_eq!(completions.borrow().len(), 2);
}

#[gpui::test]
fn closing_after_presentation_dismisses_once_and_ignores_the_late_answer(cx: &mut TestAppContext) {
    let (presenter, _, answers) = seam();
    let (window, controller, completions) = controlled(cx, presenter);
    open(cx, &controller, request(AlertRequestId::FIRST));
    close(cx, window);
    let expected = [(AlertRequestId::FIRST, WINDOW_CLOSED)];
    assert_eq!(*completions.borrow(), expected);
    // The wait was dropped on close, so the late native answer has no receiver.
    assert_eq!(answers.borrow().len(), 1);
    assert!(!answer(&answers, 0, 0));
    cx.run_until_parked();
    assert!(!controller.finish(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 })));
    assert_eq!(*completions.borrow(), expected);
}

#[gpui::test]
fn completion_runs_outside_surface_leases_while_frames_continue(cx: &mut TestAppContext) {
    let (presenter, _, answers) = seam();
    let window = cx.add_active_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let view = window.root(cx).expect("test window");
    let completions: Completions = Rc::default();
    let recorded = completions.clone();
    let reentrant = view.clone();
    let callback_context = cx.clone();
    let controller = cx.update(|cx| {
        Controller::install(
            cx,
            window,
            id(0),
            presenter,
            Rc::new(move |token, result| {
                // This read panics if the completion ran with the surface leased.
                callback_context.read(|cx| assert_eq!(reentrant.read(cx).tree(cx).revision(), 2));
                recorded.borrow_mut().push((token, result));
            }),
        )
    });
    open(cx, &controller, request(AlertRequestId::FIRST));
    let mut visual = gpui::VisualTestContext::from_window(window.into(), cx);
    assert!(
        commit(
            &mut visual,
            &view,
            vec![boxed(65536), fixtures::append(0, 65536),],
        )
        .is_ok()
    );
    visual.run_until_parked();
    // The pending alert never holds back the frame that draws the commit.
    assert!(painted(&mut visual, &view, id(65536)).is_some());
    assert!(completions.borrow().is_empty());
    let frames = visual.update(|_, cx| view.read(cx).renderer.frames());
    assert!(answer(&answers, 0, 0));
    visual.run_until_parked();
    assert_eq!(
        visual.update(|_, cx| view.read(cx).renderer.frames()),
        frames + 1
    );
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 }))]
    );
}

#[::core::prelude::v1::test]
fn closing_submissions_wakes_a_blocked_alert_with_its_request() -> TestResult {
    let (native, receiver) = handle(1);
    native.submit(batch(vec![]))?;
    let (entered, waiting) = std::sync::mpsc::channel();
    let sender = native.clone();
    let worker = std::thread::spawn(move || {
        assert!(entered.send(()).is_ok());
        sender.alert_blocking(request(AlertRequestId::FIRST))
    });
    waiting.recv()?;
    native.close_submissions();
    let result = worker.join().map_err(|_| "sender panicked")?;
    assert!(
        matches!(result, Err(crate::AlertSubmitError::Closed(returned)) if returned == request(AlertRequestId::FIRST))
    );
    assert!(matches!(receiver.try_recv(), Ok(crate::Command::Commit(_))));
    Ok(())
}

#[::core::prelude::v1::test]
fn headless_presents_through_the_native_prompt_after_earlier_commits() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    native
        .handle()
        .submit(batch(vec![boxed(65536), fixtures::append(0, 65536)]))?;
    native
        .handle()
        .alert_blocking(request(AlertRequestId::FIRST))?;
    assert_eq!(native.pending_alert(), None);
    native.apply_pending()?;
    assert_eq!(
        native.pending_alert(),
        Some(PendingAlert {
            title: "Delete item?".into(),
            detail: "This cannot be undone.".into(),
        })
    );
    assert!(native.painted_bounds(id(65536)).is_some());
    assert!(native.take_alert_results().is_empty());
    native.answer_alert("Keep");
    assert_eq!(native.pending_alert(), None);
    assert_eq!(
        native.take_alert_results(),
        [(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 }))]
    );
    Ok(())
}

#[::core::prelude::v1::test]
fn presenting_an_alert_dismisses_a_shown_tooltip() -> TestResult {
    let mut native = crate::headless::Headless::new()?;
    native.handle().submit(batch(vec![
        fixtures::view(
            65536,
            Props {
                style: fixtures::sized(100.0, 40.0).into(),
                accessibility: Some(Box::new(dekto_core::Accessibility {
                    tooltip: dekto_core::AccessibilityText::new("native text".to_owned())?,
                    ..dekto_core::Accessibility::default()
                })),
                ..Props::default()
            },
        ),
        fixtures::append(0, 65536),
    ]))?;
    native.apply_next()?;
    native.move_pointer((10.0, 10.0));
    native.advance_clock(500);
    assert_eq!(
        native.tooltip(),
        Some((id(65536), "native text".to_owned()))
    );
    native
        .handle()
        .alert_blocking(request(AlertRequestId::FIRST))?;
    native.apply_pending()?;
    assert!(native.pending_alert().is_some());
    assert_eq!(native.tooltip(), None);
    Ok(())
}

/// A seam controller with a presented alert, its exit, and what the test observes.
struct TornDown {
    window: WindowHandle<Surface>,
    controller: Controller,
    completions: Completions,
    answers: Answers,
    specs: Rc<RefCell<Vec<Spec>>>,
    exit: crate::application::Exit,
    log: Log,
    during: DuringEnd,
}

fn presented(cx: &mut TestAppContext) -> TornDown {
    let (exit, log) = quits();
    let during = DuringEnd::default();
    let (presenter, specs, answers) = sheet_seam(&log, &during);
    let (window, controller, completions) = controlled(cx, presenter);
    exit.attach(controller.clone());
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert!(completions.borrow().is_empty());
    TornDown {
        window,
        controller,
        completions,
        answers,
        specs,
        exit,
        log,
        during,
    }
}

fn quit(cx: &mut TestAppContext, exit: &crate::application::Exit) {
    cx.update(|cx| exit.quit(cx));
}

#[gpui::test]
fn quit_resolves_the_pending_alert_once_before_ending_its_sheet_and_then_quits(
    cx: &mut TestAppContext,
) {
    let torn = presented(cx);
    // The answer AppKit delivers from inside `endSheet:returnCode:` arrives while the
    // sheet is being ended, after the request was resolved.
    let late: Rc<RefCell<Vec<bool>>> = Rc::default();
    let (seen, answers, controller) = (late.clone(), torn.answers.clone(), torn.controller.clone());
    *torn.during.borrow_mut() = Some(Box::new(move || {
        seen.borrow_mut().push(answer(&answers, 0, 0));
        seen.borrow_mut()
            .push(controller.finish(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 0 })));
    }));
    quit(cx, &torn.exit);
    let expected = [(AlertRequestId::FIRST, WINDOW_CLOSED)];
    // Resolved at once; the sheet is ended in a later task, outside this update.
    assert_eq!(*torn.completions.borrow(), expected);
    assert!(torn.log.borrow().is_empty());
    cx.run_until_parked();
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(*late.borrow(), [false, false]);
    assert_eq!(*torn.completions.borrow(), expected);
}

#[gpui::test]
fn a_native_answer_after_teardown_delivers_nothing(cx: &mut TestAppContext) {
    let torn = presented(cx);
    quit(cx, &torn.exit);
    cx.run_until_parked();
    let expected = [(AlertRequestId::FIRST, WINDOW_CLOSED)];
    assert_eq!(*torn.completions.borrow(), expected);
    // The wait was dropped when the request resolved, so the answer has no receiver.
    assert!(!answer(&torn.answers, 0, 1));
    assert!(
        !torn
            .controller
            .finish(AlertRequestId::FIRST, Ok(AlertResult::Button { index: 1 }))
    );
    cx.run_until_parked();
    assert_eq!(*torn.completions.borrow(), expected);
}

#[gpui::test]
fn quit_with_no_alert_quits_at_once_and_delivers_nothing(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (presenter, specs, _) = sheet_seam(&log, &DuringEnd::default());
    let (_, controller, completions) = controlled(cx, presenter);
    exit.attach(controller);
    quit(cx, &exit);
    assert_eq!(*log.borrow(), ["quit"]);
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["quit"]);
    assert!(specs.borrow().is_empty());
    assert!(completions.borrow().is_empty());
}

#[gpui::test]
fn a_second_quit_only_quits_again(cx: &mut TestAppContext) {
    let torn = presented(cx);
    quit(cx, &torn.exit);
    cx.run_until_parked();
    quit(cx, &torn.exit);
    cx.run_until_parked();
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit", "quit"]);
    assert_eq!(
        *torn.completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
}

#[gpui::test]
fn a_request_after_teardown_resolves_window_closed_without_presenting(cx: &mut TestAppContext) {
    let torn = presented(cx);
    quit(cx, &torn.exit);
    cx.run_until_parked();
    open(cx, &torn.controller, request(second()));
    assert_eq!(torn.specs.borrow().len(), 1);
    assert_eq!(
        *torn.completions.borrow(),
        [
            (AlertRequestId::FIRST, WINDOW_CLOSED),
            (second(), WINDOW_CLOSED),
        ]
    );
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit"]);
}

#[gpui::test]
fn the_test_window_has_no_native_sheet_so_quit_is_immediate(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (_, controller, completions) = controlled(cx, crate::prompt::native());
    exit.attach(controller.clone());
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert!(cx.has_pending_prompt());
    quit(cx, &exit);
    // No sheet work was prepared, so nothing is deferred.
    assert_eq!(*log.borrow(), ["quit"]);
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
    cx.simulate_prompt_answer("Keep");
    cx.run_until_parked();
    assert_eq!(completions.borrow().len(), 1);
}

#[gpui::test]
fn closing_the_window_ends_the_sheet_before_quitting(cx: &mut TestAppContext) {
    let torn = presented(cx);
    let (_, receiver) = handle(64);
    let exit = torn.exit.clone();
    cx.update(|cx| {
        let main = torn.window.window_id();
        crate::application::close_on_window_exit(cx, main, Submissions::of(receiver), exit);
    });
    close(cx, torn.window);
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(
        *torn.completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
}

#[gpui::test]
fn a_js_quit_ends_the_sheet_before_quitting(cx: &mut TestAppContext) {
    let torn = presented(cx);
    let (sender, batches) = async_channel::bounded(64);
    let (quit_sender, quit_receiver) = async_channel::bounded(1);
    let native = Handle::new(
        sender,
        quit_sender,
        std::sync::Arc::new(std::sync::Mutex::new(crate::linking::Admission::new(
            id(0),
            dekto_core::HostApiPolicy::default(),
        ))),
    );
    let exit = torn.exit.clone();
    cx.update(|cx| {
        crate::application::receive_quit(cx, quit_receiver, Submissions::of(batches), exit)
            .detach();
    });
    native.quit();
    cx.run_until_parked();
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(
        *torn.completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
}

#[gpui::test]
fn the_quit_menu_item_ends_the_sheet_before_quitting(cx: &mut TestAppContext) {
    let torn = presented(cx);
    let effects = Rc::new(crate::app_menu::Native {
        quits: QuitDriver::new(torn.exit.clone(), "Dekto"),
    });
    assert!(
        cx.update(|cx| crate::app_menu::install(cx, "Dekto", effects))
            .is_ok()
    );
    cx.update(|cx| cx.dispatch_action(&crate::app_menu::Quit));
    cx.run_until_parked();
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(
        *torn.completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
}

#[gpui::test]
fn about_defers_one_js_alert_and_completes_it_once(cx: &mut TestAppContext) {
    let (presenter, specs, answers) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    cx.update(|cx| controller.about("Notes", cx));
    cx.run_until_parked();
    assert_eq!(
        *specs.borrow(),
        [Spec {
            level: PromptLevel::Info,
            title: "Notes".into(),
            detail: Some("Built with Dekto".into()),
            buttons: vec![PromptButton::Other("OK".into())],
            focus: Focus::Gpui,
        }]
    );
    open(cx, &controller, request(AlertRequestId::FIRST));
    assert!(completions.borrow().is_empty());
    assert_eq!(specs.borrow().len(), 1);
    open(cx, &controller, request(second()));
    assert_eq!(
        *completions.borrow(),
        [(second(), Err(AlertServiceError::Submission))]
    );
    assert!(answer(&answers, 0, 0));
    cx.run_until_parked();
    assert_eq!(specs.borrow().len(), 2);
    assert_eq!(
        specs.borrow().get(1).map(|spec| spec.title.as_str()),
        Some("Delete item?")
    );
    assert!(answer(&answers, 1, 1));
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [
            (second(), Err(AlertServiceError::Submission)),
            (AlertRequestId::FIRST, Ok(AlertResult::Button { index: 1 })),
        ]
    );
    assert!(!controller.finish(AlertRequestId::FIRST, WINDOW_CLOSED));
}

#[gpui::test]
fn about_without_a_js_request_never_completes_to_js(cx: &mut TestAppContext) {
    let (presenter, specs, answers) = seam();
    let (_, controller, completions) = controlled(cx, presenter);
    cx.update(|cx| controller.about("Notes", cx));
    cx.update(|cx| controller.about("Ignored", cx));
    cx.run_until_parked();
    assert_eq!(specs.borrow().len(), 1);
    assert!(answer(&answers, 0, 0));
    cx.run_until_parked();
    assert!(completions.borrow().is_empty());
    open(cx, &controller, request(AlertRequestId::FIRST));
    cx.update(|cx| controller.about("Ignored", cx));
    assert_eq!(specs.borrow().len(), 2);
}

#[gpui::test]
fn close_during_about_dismisses_the_deferred_alert_and_ends_the_sheet(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (presenter, specs, answers) = sheet_seam(&log, &DuringEnd::default());
    let (window, controller, completions) = controlled(cx, presenter);
    exit.attach(controller.clone());
    let (_, receiver) = handle(1);
    cx.update(|cx| {
        let main = window.window_id();
        crate::application::close_on_window_exit(cx, main, Submissions::of(receiver), exit);
    });
    cx.update(|cx| controller.about("Notes", cx));
    open(cx, &controller, request(AlertRequestId::FIRST));
    close(cx, window);
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
    assert_eq!(*log.borrow(), ["end sheet", "quit"]);
    assert_eq!(specs.borrow().len(), 1);
    assert!(!answer(&answers, 0, 0));
}

#[gpui::test]
fn quit_during_about_dismisses_the_deferred_alert_and_ends_the_sheet(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (presenter, specs, answers) = sheet_seam(&log, &DuringEnd::default());
    let (_, controller, completions) = controlled(cx, presenter);
    exit.attach(controller.clone());
    let effects = Rc::new(crate::app_menu::Native {
        quits: QuitDriver::new(exit, "Notes"),
    });
    assert!(
        cx.update(|cx| crate::app_menu::install(cx, "Notes", effects))
            .is_ok()
    );
    cx.update(|cx| controller.about("Notes", cx));
    open(cx, &controller, request(AlertRequestId::FIRST));
    cx.update(|cx| cx.dispatch_action(&crate::app_menu::Quit));
    cx.run_until_parked();
    assert_eq!(
        *completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
    assert_eq!(*log.borrow(), ["end sheet", "quit"]);
    assert_eq!(specs.borrow().len(), 1);
    assert!(!answer(&answers, 0, 0));
    open(cx, &controller, request(second()));
    assert_eq!(
        *completions.borrow(),
        [
            (AlertRequestId::FIRST, WINDOW_CLOSED),
            (second(), WINDOW_CLOSED)
        ]
    );
}

/// Routes quit requests from a stand-in for the quit Apple Event handler, which posts
/// with `try_send` on a one-slot channel exactly as `quit_event` does.
fn system_quit_route(
    cx: &mut TestAppContext,
    exit: &crate::application::Exit,
) -> async_channel::Sender<()> {
    let (requests, received) = async_channel::bounded(1);
    let quits = QuitDriver::new(exit.clone(), "Notes");
    cx.update(|cx| crate::application::quit_routes::receive_system_quit(cx, received, quits, ()));
    requests
}

#[gpui::test]
fn a_system_quit_ends_the_sheet_once_and_quits_once(cx: &mut TestAppContext) {
    let torn = presented(cx);
    let requests = system_quit_route(cx, &torn.exit);
    // Logout and a Dock Quit can both arrive before the route runs.
    assert!(requests.try_send(()).is_ok());
    assert!(requests.try_send(()).is_err());
    // Nothing runs inside the posting callback.
    assert!(torn.log.borrow().is_empty());
    assert!(torn.completions.borrow().is_empty());
    cx.run_until_parked();
    // A request while the platform quits changes nothing.
    assert!(requests.try_send(()).is_ok());
    cx.run_until_parked();
    assert_eq!(*torn.log.borrow(), ["end sheet", "quit"]);
    assert_eq!(
        *torn.completions.borrow(),
        [(AlertRequestId::FIRST, WINDOW_CLOSED)]
    );
}

#[gpui::test]
fn a_system_quit_with_no_alert_quits_at_once(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (presenter, specs, _) = sheet_seam(&log, &DuringEnd::default());
    let (_, controller, completions) = controlled(cx, presenter);
    exit.attach(controller);
    let requests = system_quit_route(cx, &exit);
    assert!(requests.try_send(()).is_ok());
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["quit"]);
    assert!(specs.borrow().is_empty());
    assert!(completions.borrow().is_empty());
}

#[gpui::test]
fn a_system_quit_keeps_its_hook_after_quitting(cx: &mut TestAppContext) {
    let (exit, log) = quits();
    let (requests, received) = async_channel::bounded(1);
    let hook = Rc::new(());
    let owned = hook.clone();
    let quits = QuitDriver::new(exit, "Notes");
    cx.update(|cx| {
        crate::application::quit_routes::receive_system_quit(cx, received, quits, owned);
    });
    assert!(requests.try_send(()).is_ok());
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["quit"]);
    // A later quit event must still meet a live handler, not an unregistered one.
    assert_eq!(Rc::strong_count(&hook), 2);
    assert!(requests.try_send(()).is_ok());
    cx.run_until_parked();
    assert_eq!(*log.borrow(), ["quit"]);
}

/// A system quit takes the same path as menu Quit: the platform quit runs the
/// existing `on_app_quit` teardown (here `App::shutdown` stands in for `AppKit`'s
/// `terminate:`), which closes transport and releases a JS thread blocked in
/// `submit_blocking`. The route itself never waits for that thread.
#[test]
fn a_system_quit_never_waits_on_a_blocked_submitter() -> TestResult {
    let mut cx = TestAppContext::single();
    let (handle, receiver) = handle(1);
    handle.submit(batch(vec![]))?;
    let blocked = std::thread::spawn({
        let handle = handle.clone();
        move || handle.submit_blocking(batch(vec![]))
    });
    let teardowns = Rc::new(std::cell::Cell::new(0));
    let observed = teardowns.clone();
    cx.update(|cx| {
        crate::application::install_shutdown(
            cx,
            Submissions::of(receiver),
            Rc::new(RefCell::new(Ok(()))),
            Box::new(move |result| {
                assert!(result.is_ok());
                observed.set(observed.get() + 1);
            }),
        );
    });
    let exit = crate::application::Exit::new(Rc::new(|cx: &mut gpui::App| cx.shutdown()));
    let requests = system_quit_route(&mut cx, &exit);
    assert!(requests.try_send(()).is_ok());
    cx.run_until_parked();
    assert_eq!(teardowns.get(), 1);
    let released = blocked.join().expect("the submitter thread does not panic");
    assert!(matches!(released, Err(crate::SubmitError::Closed(_))));
    Ok(())
}

/// A valid request for sibling menu tests.
pub(super) fn menu_request() -> AlertRequest {
    request(AlertRequestId::FIRST)
}
