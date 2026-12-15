//! Host interface 10: `__dekto.quitRequests` end to end on a spawned JS thread: what native
//! hears of the app's listener, which question reaches it, and what its answer is.
use super::*;
use dekto_core::{AlertRequestId, AlertResult, QuitRequestId, files::DialogResult};

/// Acknowledges, and names what every bundle here uses.
const START: &str = r#"
    __dekto.acknowledge({version: __dekto.startup.version});
    const log = (...values) => console.log(...values);
    const onQuit = __dekto.quitRequests;
    let pressed = () => {};
    __dekto.listen({event() { pressed(); }, fatal() {}});
    const ALERT = {root: 0, title: "Save?", buttons: [{text: "Quit"}, {text: "Stay"}], level: "info"};
    const PANEL = {root: 0, op: "open", files: true, folders: false, multiple: false, types: [], writable: false};
"#;

/// Logged where a test's sink holds the JS thread.
const HOLD: &str = "hold";

fn app(source: &str) -> Options {
    options(&format!("{START}{source}"))
}

/// The first `count` questions.
fn questions(count: usize) -> Vec<QuitRequestId> {
    std::iter::successors(Some(QuitRequestId::FIRST), |request| request.next())
        .take(count)
        .collect()
}

fn two_questions() -> (QuitRequestId, QuitRequestId) {
    let first = QuitRequestId::FIRST;
    (first, first.next().unwrap())
}

/// One output as these tests compare it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    /// What native heard of the listener.
    Listener(bool),
    Answer(QuitRequestId, bool),
    Log(String),
    Rejection(String),
    Exception(String),
    Stopped(StopReason),
    Other,
}

fn log(text: &str) -> Seen {
    Seen::Log(text.into())
}

fn seen(outputs: &[Output]) -> Vec<Seen> {
    outputs
        .iter()
        .map(|output| match output {
            Output::QuitRequests(mounted) => Seen::Listener(*mounted),
            Output::QuitAnswer { request, quit } => Seen::Answer(*request, *quit),
            Output::Console { text, .. } => Seen::Log(text.clone()),
            Output::Exception {
                message,
                rejection: true,
                ..
            } => Seen::Rejection(message.clone()),
            Output::Exception { message, .. } => Seen::Exception(message.clone()),
            Output::Stopped(reason) => Seen::Stopped(reason.clone()),
            _ => Seen::Other,
        })
        .collect()
}

/// What `outputs` said of the app's listener, in order.
fn heard(outputs: &[Output]) -> Vec<bool> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::QuitRequests(mounted) => Some(*mounted),
            _ => None,
        })
        .collect()
}

fn answers(outputs: &[Output]) -> Vec<(QuitRequestId, bool)> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::QuitAnswer { request, quit } => Some((*request, *quit)),
            _ => None,
        })
        .collect()
}

fn logs(text: &'static str) -> impl Fn(&Output) -> bool + Send + 'static {
    move |output| matches!(output, Output::Console { text: logged, .. } if logged == text)
}

fn is_answer(output: &Output) -> bool {
    matches!(output, Output::QuitAnswer { .. })
}

impl Running {
    fn ask(&self, request: QuitRequestId) {
        self.handle.quit_requests().ask(request);
    }

    fn withdraw(&self, request: QuitRequestId) -> bool {
        self.handle.quit_requests().withdraw(request)
    }

    /// Everything left once the runtime was told to stop and has.
    fn stopped(self) -> Vec<Output> {
        self.handle.shutdown();
        self.handle.join().unwrap();
        self.outputs.try_iter().collect()
    }
}

#[test]
fn a_listener_is_told_at_once_and_its_loss_once_the_task_has_ended() -> TestResult {
    let outputs = evaluate(&format!(
        r#"{START}
        onQuit(() => true); log("set");
        onQuit(null); log("taken away");
        queueMicrotask(() => log("microtask"));
        "#
    ))?;
    let outputs = seen(&outputs);
    let first = outputs
        .iter()
        .position(|output| *output == Seen::Listener(true))
        .ok_or("no listener")?;
    assert_eq!(
        outputs[first..],
        [
            Seen::Listener(true),
            log("set"),
            log("taken away"),
            log("microtask"),
            Seen::Listener(false),
            // Ready, and the shutdown.
            Seen::Other,
            Seen::Stopped(StopReason::Shutdown),
        ]
    );
    Ok(())
}

#[test]
fn a_listener_replaced_within_one_task_or_its_microtasks_never_dips_the_flag() {
    let running = Running::start(app(r"
        onQuit(() => true);
        const steps = [
            () => { onQuit(() => false); },
            () => { onQuit(null); onQuit(() => true); },
            async () => { onQuit(null); await null; await null; onQuit(() => true); },
            () => { onQuit(null); },
            () => { onQuit(null); onQuit(() => true); onQuit(null); },
            () => { onQuit(() => true); },
        ];
        pressed = () => steps.shift()();
    "));
    let mut told = Vec::new();
    for _ in 0..6 {
        running.press();
        told.push(heard(&running.quiet()));
    }
    let nothing = Vec::new();
    assert_eq!(
        told,
        [
            nothing.clone(),
            nothing.clone(),
            nothing,
            vec![false],
            vec![true, false],
            vec![true]
        ]
    );
    running.stop();
}

#[test]
fn thousands_of_toggles_in_one_task_are_told_as_one() {
    let running = Running::start(app(r"
        let last = null;
        pressed = () => {
            for (let i = 0; i < 20000; i++) onQuit(i % 2 ? null : () => true);
            onQuit(last);
            last = () => true;
        };
    "));
    running.press();
    assert_eq!(heard(&running.quiet()), [true, false]);
    running.press();
    assert_eq!(heard(&running.quiet()), [true]);
    running.press();
    assert_eq!(heard(&running.quiet()), Vec::<bool>::new());
    running.stop();
}

#[test]
fn only_a_function_or_null_is_accepted_and_a_refusal_changes_nothing() {
    let running = Running::start(app(r#"
        onQuit(() => { log("the first listener"); return true; });
        for (const wrong of [[], [undefined], [true], ["f"], [{}], [1], [Symbol("s")]]) {
            try { onQuit(...wrong); log("accepted"); }
            catch (error) { log(error instanceof TypeError, error.message); }
        }
        const {writable, configurable, enumerable} =
            Object.getOwnPropertyDescriptor(__dekto, "quitRequests");
        log(writable, configurable, enumerable, onQuit(() => true));
        onQuit(() => { log("a detached call sets it"); return true; });
        log(["quitListening", "quitListener", "answerQuit", "askToQuit"].some((name) => name in __dekto));
    "#));
    let mut expected = vec!["true quitRequests requires a function or null"; 7];
    expected.push("false false true undefined");
    expected.push("false");
    assert_eq!(running.evaluated, expected);
    running.ask(QuitRequestId::FIRST);
    assert_eq!(
        seen(&running.until(is_answer)),
        [
            log("a detached call sets it"),
            Seen::Answer(QuitRequestId::FIRST, true)
        ]
    );
    running.stop();
}

/// Every way a listener can return, throw or lie, in one session that answers each question
/// once and goes on.
#[test]
fn only_true_quits_and_every_question_is_answered_once() {
    let quits = [
        "() => true",
        "async () => true",
        "() => new Promise((resolve) => setTimeout(() => resolve(true), 5))",
        "() => ({then(resolve) { resolve(true); }})",
        "() => ({then(resolve) { resolve({then(again) { again(true); }}); }})",
        // Only its first word counts.
        "() => ({then(resolve, reject) { resolve(true); resolve(false); reject(Error('late')); }})",
        "() => ({then(resolve) { resolve(true); throw Error('late'); }})",
        "new Proxy(() => true, {})",
    ];
    let stays = [
        "() => {}",
        "() => false",
        "() => null",
        "() => 1",
        "() => 'true'",
        "() => ({})",
        "() => [true]",
        "() => new Boolean(true)",
        "async () => 1",
        "() => ({valueOf: () => true})",
        "() => ({then(resolve) { resolve(false); resolve(true); }})",
        "() => ({then(resolve) { resolve(1); }})",
        // Not a thenable: its `then` is no function.
        "() => ({then: true})",
        // The listener gets nothing it could answer with.
        "(...given) => given.length > 0",
        "function () { return this !== globalThis; }",
    ];
    let fails = [
        "() => { throw Error('fails'); }",
        "async () => { throw Error('fails'); }",
        "() => Promise.reject(Error('fails'))",
        "() => ({then(resolve, reject) { reject(Error('fails')); resolve(true); }})",
        "() => ({then() { throw Error('fails'); }})",
        "() => ({get then() { throw Error('fails'); }})",
    ];
    let cases: Vec<(&str, bool, bool)> = quits
        .map(|listener| (listener, true, false))
        .into_iter()
        .chain(stays.map(|listener| (listener, false, false)))
        .chain(fails.map(|listener| (listener, false, true)))
        .collect();
    let listeners: Vec<&str> = cases.iter().map(|(listener, ..)| *listener).collect();
    let running = Running::start(app(&format!(
        "const listeners = [{}]; pressed = () => onQuit(listeners.shift());",
        listeners.join(",\n")
    )));
    for ((listener, quit, fails), request) in cases.iter().zip(questions(cases.len())) {
        running.press();
        running.quiet();
        running.ask(request);
        let outputs = running.until(is_answer);
        let mut outputs = seen(&outputs);
        outputs.extend(seen(&running.quiet()));
        let mut expected = vec![Seen::Answer(request, *quit)];
        if *fails {
            // Reported like any other rejection nobody handled, and the session goes on.
            expected.push(Seen::Rejection("fails".into()));
        }
        assert_eq!(outputs, expected, "{listener}");
    }
    running.stop();
}

#[test]
fn a_listener_that_never_settles_answers_nothing_and_the_app_goes_on() {
    let running = Running::start(app(r#"
        onQuit(() => { log("asked"); return new Promise(() => {}); });
        pressed = () => log("pressed");
    "#));
    running.ask(QuitRequestId::FIRST);
    assert_eq!(seen(&running.quiet()), [log("asked")]);
    assert!(!running.withdraw(QuitRequestId::FIRST));
    running.press();
    assert_eq!(seen(&running.quiet()), [log("pressed")]);
    running.stop();
}

#[test]
fn the_listener_set_when_js_took_the_question_answers_it_whatever_is_set_later() {
    let running = Running::start(app(r#"
        let decide;
        onQuit(() => new Promise((resolve) => { decide = resolve; }));
        const steps = [
            () => onQuit(() => { log("the second"); return false; }),
            () => onQuit(null),
            () => decide(true),
        ];
        pressed = () => steps.shift()();
    "#));
    let (first, second) = two_questions();
    running.ask(first);
    assert_eq!(seen(&running.quiet()), []);
    running.press();
    running.ask(second);
    // The new listener answers the next question; the first is still the old one's.
    assert_eq!(
        seen(&running.quiet()),
        [log("the second"), Seen::Answer(second, false)]
    );
    running.press();
    assert_eq!(seen(&running.quiet()), [Seen::Listener(false)]);
    running.press();
    assert_eq!(seen(&running.quiet()), [Seen::Answer(first, true)]);
    running.stop();
}

/// The question is already waiting when a task replaces the listener, or takes it away.
#[test]
fn a_question_goes_to_the_listener_there_is_when_js_takes_it() {
    for (replacement, expected) in [
        (
            "() => { log('the second'); return false; }",
            vec![log("the second"), Seen::Answer(QuitRequestId::FIRST, false)],
        ),
        // With no listener left nothing is in the way of the quit.
        (
            "null",
            vec![
                Seen::Listener(false),
                Seen::Answer(QuitRequestId::FIRST, true),
            ],
        ),
    ] {
        let (running, release) = Running::holding(
            app(&format!(
                "onQuit(() => {{ log('the first'); return true; }});
                pressed = () => {{ log({HOLD:?}); onQuit({replacement}); }};"
            )),
            logs(HOLD),
        );
        running.press();
        running.until(logs(HOLD));
        running.ask(QuitRequestId::FIRST);
        release.send(()).unwrap();
        assert_eq!(seen(&running.quiet()), expected);
        running.stop();
    }
}

#[test]
fn js_never_sees_a_question_native_took_back() {
    let (running, release) = Running::holding(
        app(&format!(
            "onQuit(() => {{ log('asked'); return true; }}); pressed = () => log({HOLD:?});"
        )),
        logs(HOLD),
    );
    let (first, second) = two_questions();
    running.press();
    running.until(logs(HOLD));
    running.ask(first);
    assert!(running.withdraw(first));
    release.send(()).unwrap();
    assert_eq!(seen(&running.quiet()), []);
    // The next one is delivered, and then is not taken back.
    running.ask(second);
    assert_eq!(
        seen(&running.quiet()),
        [log("asked"), Seen::Answer(second, true)]
    );
    assert!(!running.withdraw(second));
    running.stop();
}

/// Native takes each question back while the JS thread may be taking it, after waits of
/// different lengths: the listener is called, and answers, for exactly those that native did
/// not get back.
#[test]
fn a_question_is_answered_or_taken_back_and_never_both_however_the_two_race() {
    let running = Running::start(app(
        "let asked = 0; onQuit(() => { log(++asked); return true; });",
    ));
    let mut delivered = 0_usize;
    for (round, request) in questions(3000).into_iter().enumerate() {
        running.ask(request);
        for _ in 0..round % 97 {
            std::thread::yield_now();
        }
        if !running.withdraw(request) {
            delivered += 1;
            assert_eq!(
                seen(&running.until(is_answer)),
                [log(&delivered.to_string()), Seen::Answer(request, true)],
                "round {round}"
            );
        }
    }
    // Nothing is left over from those native took back.
    assert_eq!(seen(&running.quiet()), []);
    running.stop();
}

/// The rotation stands at the quit question, with an alert's or a panel's result ready too:
/// the question waits for the result, so the listener can open a sheet of its own.
#[test]
fn js_takes_the_question_after_the_result_of_an_alert_or_a_panel() {
    for (waits, refused) in [
        ("alert", "__dekto.alert(ALERT)"),
        ("panel", "__dekto.dialog(PANEL)"),
    ] {
        // Settling the first panel ends the turn right before the quit question's.
        let (running, release) = Running::holding(
            app(&format!(
                r#"
                let open = false;
                const opened = (sheet) => {{ open = true; sheet.then(() => {{ open = false; log("settled"); }}); }};
                onQuit(() => {{
                    log("asked", open);
                    try {{ {refused}; log("opened one"); }} catch (error) {{ log(error.code); }}
                    return true;
                }});
                pressed = () => {{
                    if ({waits:?} === "alert") opened(__dekto.alert(ALERT));
                    __dekto.dialog(PANEL).then(() => {{
                        if ({waits:?} === "panel") opened(__dekto.dialog(PANEL));
                        log({HOLD:?});
                    }});
                }};"#
            )),
            logs(HOLD),
        );
        running.press();
        let mut outputs = running.until(|output| matches!(output, Output::DialogRequest { .. }));
        complete_panel(&outputs);
        outputs.extend(running.until(logs(HOLD)));
        if waits == "alert" {
            running
                .handle
                .alert_result(alert_id(&outputs), Ok(AlertResult::Button { index: 0 }))
                .unwrap();
        } else {
            complete_panel(&outputs);
        }
        running.ask(QuitRequestId::FIRST);
        release.send(()).unwrap();
        let outputs = seen(&running.until(is_answer));
        let logged: Vec<&Seen> = outputs
            .iter()
            .filter(|output| !matches!(output, Seen::Other))
            .collect();
        assert_eq!(
            logged,
            [
                &log("settled"),
                &log("asked false"),
                &log("opened one"),
                &Seen::Answer(QuitRequestId::FIRST, true)
            ],
            "{waits}"
        );
        running.stop();
    }
}

/// The newest alert `outputs` asked for.
fn alert_id(outputs: &[Output]) -> AlertRequestId {
    outputs
        .iter()
        .rev()
        .find_map(|output| match output {
            Output::AlertRequest(request) => Some(request.id),
            _ => None,
        })
        .unwrap()
}

/// Cancels the newest panel `outputs` asked for.
fn complete_panel(outputs: &[Output]) {
    outputs
        .iter()
        .rev()
        .find_map(|output| match output {
            Output::DialogRequest { reply, .. } => Some(reply),
            _ => None,
        })
        .unwrap()
        .complete(Ok(DialogResult::Cancelled))
        .unwrap();
}

/// What JS does while the quit waits is an ordinary turn: it shows an alert, stores, waits
/// for a timer and commits, and the person's choice decides.
#[test]
fn a_listener_can_show_an_alert_store_and_commit_before_it_answers() {
    for (button, quit) in [(0, true), (1, false)] {
        let running = Running::start(app(r#"
            onQuit(async () => {
                const chosen = await __dekto.alert(ALERT);
                __dekto.storage({op: "set", keys: ["draft"], values: ["kept"]});
                await new Promise((resolve) => setTimeout(resolve, 1));
                __dekto.commit({version: __dekto.startup.version, ops: []});
                log(__dekto.storage({op: "get", keys: ["draft"]}).join());
                return chosen.index === 0;
            });
        "#));
        running.ask(QuitRequestId::FIRST);
        let outputs = running.until(|output| matches!(output, Output::AlertRequest(_)));
        assert!(!running.withdraw(QuitRequestId::FIRST));
        running
            .handle
            .alert_result(
                alert_id(&outputs),
                Ok(AlertResult::Button { index: button }),
            )
            .unwrap();
        let outputs = running.until(is_answer);
        assert_eq!(
            seen(&outputs),
            [
                Seen::Other,
                log("kept"),
                Seen::Answer(QuitRequestId::FIRST, quit)
            ]
        );
        assert_eq!(batches(&outputs).len(), 1);
        running.stop();
    }
}

#[test]
fn a_listener_that_hangs_is_interrupted_by_a_shutdown_and_answers_nothing() {
    let running = Running::start(app("onQuit(() => { log('asked'); for (;;); });"));
    let (first, second) = two_questions();
    running.ask(first);
    running.until(logs("asked"));
    // JS has the first question and cannot take the second.
    assert!(!running.withdraw(first));
    running.ask(second);
    running.handle.shutdown();
    let questions = running.handle.quit_requests();
    let outputs = running.stopped();
    assert_eq!(answers(&outputs), []);
    assert_eq!(
        seen(&outputs).last(),
        Some(&Seen::Stopped(StopReason::Shutdown))
    );
    assert!(questions.withdraw(first));
    assert!(questions.withdraw(second));
    // A dead engine is asked nothing.
    questions.ask(second);
    assert!(questions.withdraw(second));
}

/// The engine stops in the middle of the listener's task, which then never ends: the question
/// it took gets no answer any more, so native has it back without waiting for the task.
#[test]
fn a_question_is_taken_back_once_its_listener_stopped_the_session() {
    let running = Running::start(app(r#"
        onQuit(() => {
            try { __dekto.commit({bad: true}); } catch {}
            log("stopped");
            for (;;);
        });
    "#));
    running.ask(QuitRequestId::FIRST);
    running.until(logs("stopped"));
    assert!(running.withdraw(QuitRequestId::FIRST));
    assert_eq!(answers(&running.stopped()), []);
}

/// The stop is told before the app's fatal handler runs, which may never return, and
/// nothing that handler does mounts a listener or answers.
#[test]
fn a_stopped_session_has_no_listener_before_its_fatal_handler_runs() {
    let running = Running::start(app(r#"
        let decide;
        onQuit(() => new Promise((resolve) => { decide = resolve; log("asked"); }));
        __dekto.listen({event() {}, fatal() {
            onQuit(() => true);
            decide(true);
            Promise.resolve().then(() => Promise.resolve()).then(() => { log("fatal"); for (;;); });
        }});
    "#));
    let (first, second) = two_questions();
    running.ask(first);
    assert_eq!(seen(&running.until(logs("asked"))), [log("asked")]);
    running
        .handle
        .apply_error(ApplyError::Batch {
            reason: dekto_core::Reason::Revision,
        })
        .unwrap();
    assert_eq!(
        seen(&running.until(logs("fatal"))),
        [Seen::Listener(false), log("fatal")]
    );
    running.ask(second);
    assert!(running.withdraw(second));
    assert!(running.withdraw(first));
    assert_eq!(answers(&running.stopped()), []);
}

#[test]
fn heap_exhaustion_takes_the_listener_and_the_question_away() {
    let mut options = app(r#"
        onQuit(() => { log("asked"); const kept = []; for (;;) kept.push("x".repeat(1 << 16) + kept.length); });
    "#);
    let limit_bytes = 8 * 1024 * 1024;
    options.limits.memory_bytes = limit_bytes;
    let running = Running::start(options);
    running.ask(QuitRequestId::FIRST);
    let outputs = running.until(|output| matches!(output, Output::Stopped(_)));
    assert_eq!(heard(&outputs), [false]);
    // It threw, which keeps the app open, if the full heap let the prelude say so.
    assert!(answers(&outputs).iter().all(|(_, quit)| !quit));
    assert_eq!(
        seen(&outputs).last(),
        Some(&Seen::Stopped(StopReason::OutOfMemory { limit_bytes }))
    );
    assert!(running.withdraw(QuitRequestId::FIRST));
    running.handle.join().unwrap();
}

/// A stack trace hands a bundle every function its listener, and the `then` of what it
/// returns, were called through. Whatever it calls them with, only what a listener returns
/// decides, and only the question that listener was asked.
#[test]
fn a_bundle_cannot_answer_through_the_functions_on_the_stack() {
    let running = Running::start(app(r#"
        const reached = new Set();
        const collect = () => {
            Error.prepareStackTrace = (error, sites) => {
                for (const site of sites) {
                    const called = site.getFunction();
                    if (typeof called === "function" && !own.has(called)) reached.add(called);
                }
                return "";
            };
            void new Error("collect").stack;
            Error.prepareStackTrace = undefined;
            // What the prelude handed on, and who called, if a function tells.
            for (const called of [...reached])
                for (const key of ["caller", "arguments"])
                    try {
                        const held = called[key];
                        for (const value of typeof held === "function" ? [held] : Array.from(held))
                            if (typeof value === "function" && !own.has(value)) reached.add(value);
                    } catch {}
        };
        const probe = () => {
            for (const called of reached)
                for (const given of [[], [true], [1, true], [2, true], [true, 1], [true, null],
                    ["quit", true], ["quit", 2], ["quit"], ["quit", () => {}]])
                    try { called(...given); } catch {}
        };
        // A probe can call the listener too, some in later microtasks: it plays its part
        // once for each question, and what it returns to a probe would quit.
        let parts = [() => ({ then })];
        const then = (resolve) => { collect(); log("reached", reached.size > 1); probe(); resolve(false); };
        const last = () => { probe(); return new Promise(() => {}); };
        const listener = () => {
            const part = parts.shift();
            if (!part) return true;
            collect();
            return part();
        };
        onQuit(listener);
        let presses = 0;
        const press = () => {
            if (++presses === 1) parts = [last];
            else probe();
        };
        pressed = press;
        const own = new Set([collect, probe, then, last, listener, press]);
    "#));
    let (first, second) = two_questions();
    running.ask(first);
    let outputs = running.quiet();
    // Among them the prelude's two: the one native calls and the one that asks the listener.
    assert!(seen(&outputs).contains(&log("reached true")), "{outputs:?}");
    assert_eq!(answers(&outputs), [(first, false)]);
    running.press();
    assert_eq!(answers(&running.quiet()), []);
    running.ask(second);
    assert_eq!(answers(&running.quiet()), []);
    running.press();
    assert_eq!(answers(&running.quiet()), []);
    assert!(!running.withdraw(second));
    running.stop();
}

/// The first thing a listener does after a poisoned prototype or a replaced built-in: the
/// prelude uses its own.
#[test]
fn a_bundle_that_replaces_built_ins_changes_no_answer() {
    let running = Running::start(app(r#"
        onQuit(() => false);
        Object.defineProperty(Object.prototype, "then", { set() {}, get() { return undefined; }, configurable: true });
        Reflect.apply = () => true;
        Function.prototype.call = Function.prototype.apply = () => true;
        Promise.prototype.then = function () { return true; };
        Promise.resolve = () => true;
    "#));
    running.ask(QuitRequestId::FIRST);
    assert_eq!(
        seen(&running.quiet()),
        [Seen::Answer(QuitRequestId::FIRST, false)]
    );
    running.stop();
}

/// What the prelude is handed for a question: the test plays the prelude.
#[test]
fn the_answer_function_counts_its_first_call_and_none_once_the_session_stopped() -> TestResult {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    let memory_bytes = Limits::default().memory_bytes;
    let reserve = Rc::new(Reserve::arm(&context, memory_bytes)?);
    let _guard = ReserveGuard(&reserve);
    let state = Rc::new(Session::new(
        memory_bytes,
        Arc::default(),
        reserve.clone(),
        Arc::default(),
    ));
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| collected.borrow_mut().push(output));
    let (first, second) = two_questions();
    context.with(|ctx| -> TestResult {
        let answer =
            |request| crate::session::quit::answer(&ctx, state.clone(), sink.clone(), request);
        let answered = answer(first)?;
        let late = answer(second)?;
        // Only a boolean is an answer, and a refused call spends nothing.
        assert!(answered.call::<_, ()>((1,)).is_err());
        assert!(answered.call::<_, ()>(()).is_err());
        let _ = ctx.catch();
        answered.call::<_, ()>((false,))?;
        answered.call::<_, ()>((true,))?;
        state.stop(
            StopReason::Apply,
            crate::encode::Fatal::Apply(ApplyError::Batch {
                reason: dekto_core::Reason::Revision,
            }),
        );
        late.call::<_, ()>((true,))?;
        Ok(())
    })?;
    assert_eq!(answers(&outputs.take()), [(first, false)]);
    Ok(())
}
