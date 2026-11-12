use super::*;
use crate::prompt::{Answer, Controller, Presenter, Spec};
use gpui::{PromptButton, PromptLevel, WindowHandle};
use tansy_core::{
    AlertButton, AlertButtonStyle, AlertDismissReason, AlertLevel, AlertRequest, AlertRequestId,
    AlertResult, AlertServiceError,
};

type Completions = Rc<RefCell<Vec<crate::headless::AlertCompletion>>>;

/// Answer senders, in presentation order; dropping one cancels its receiver.
type Answers = Rc<RefCell<Vec<async_channel::Sender<usize>>>>;

fn second() -> AlertRequestId {
    AlertRequestId::FIRST
        .next()
        .unwrap_or_else(|| unreachable!("the second token exists"))
}

fn request(token: AlertRequestId) -> AlertRequest {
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

const WINDOW_CLOSED: Result<AlertResult, AlertServiceError> = Ok(AlertResult::Dismissed {
    reason: AlertDismissReason::WindowClosed,
});

const NATIVE_CANCELLED: Result<AlertResult, AlertServiceError> = Ok(AlertResult::Dismissed {
    reason: AlertDismissReason::NativeCancelled,
});

/// Sends `index` as the answer to the `prompt`th presentation; false if that prompt
/// does not exist or its receiver is gone.
fn answer(answers: &Answers, prompt: usize, index: usize) -> bool {
    answers
        .borrow()
        .get(prompt)
        .is_some_and(|sender| sender.try_send(index).is_ok())
}

/// A presenter seam that records each spec and hands its answer channel to the test.
fn seam() -> (Presenter, Rc<RefCell<Vec<Spec>>>, Answers) {
    let specs = Rc::new(RefCell::new(Vec::new()));
    let answers: Answers = Rc::default();
    let (recorded, senders) = (specs.clone(), answers.clone());
    let presenter: Presenter = Rc::new(move |spec, _, _| -> Answer {
        recorded.borrow_mut().push(spec);
        let (sender, receiver) = async_channel::bounded(1);
        senders.borrow_mut().push(sender);
        Box::pin(async move { receiver.recv().await.ok() })
    });
    (presenter, specs, answers)
}

fn controlled(
    cx: &mut TestAppContext,
    presenter: Presenter,
) -> (WindowHandle<Surface>, Controller, Completions) {
    let window = cx.add_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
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

fn open(cx: &mut TestAppContext, controller: &Controller, request: AlertRequest) {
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
    (Handle { commands, quit }, receiver)
}

#[gpui::test]
fn commit_alert_commit_stay_fifo_and_the_alert_never_touches_the_tree(cx: &mut TestAppContext) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let alert_log = log.clone();
    let presenter: Presenter = Rc::new(move |spec, _, _| -> Answer {
        alert_log.borrow_mut().push(format!("alert {}", spec.title));
        Box::pin(std::future::pending())
    });
    let (window, controller, completions) = controlled(cx, presenter);
    let view = window
        .root(cx)
        .unwrap_or_else(|error| unreachable!("test window: {error}"));
    let (native, receiver) = handle(64);
    let applied = log.clone();
    cx.update(|cx| {
        crate::application::receive_commands_observed(
            cx,
            window,
            receiver,
            controller,
            Box::new(|error| unreachable!("valid commits: {error}")),
            Some(Box::new(move |revision| {
                applied.borrow_mut().push(format!("commit {revision}"));
            })),
        );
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
        assert_eq!(surface.tree.revision(), 3);
        assert_eq!(surface.tree.nodes().count(), 2);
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
    let mut info = request(
        second()
            .next()
            .unwrap_or_else(|| unreachable!("the third token exists")),
    );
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
            },
            Spec {
                level: PromptLevel::Info,
                title: "Delete item?".into(),
                detail: Some("This cannot be undone.".into()),
                buttons: vec![
                    PromptButton::Other("Keep".into()),
                    PromptButton::Cancel("Cancel".into()),
                ],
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
        crate::application::close_on_window_exit(cx, receiver.clone());
        crate::application::receive_commands_observed(
            cx,
            window,
            receiver,
            controller.clone(),
            Box::new(|error| unreachable!("valid commits: {error}")),
            None,
        );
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
    let window = cx.add_window(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let view = window
        .root(cx)
        .unwrap_or_else(|error| unreachable!("test window: {error}"));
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
                callback_context.read(|cx| assert_eq!(reentrant.read(cx).tree.revision(), 2));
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
    assert!(answer(&answers, 0, 0));
    visual.run_until_parked();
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
        Some(("Delete item?".into(), "This cannot be undone.".into()))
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
                accessibility: Some(Box::new(tansy_core::Accessibility {
                    tooltip: tansy_core::AccessibilityText::new("native text".to_owned())?,
                    ..tansy_core::Accessibility::default()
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
