//! Refresh scripts: evaluated in the live context of a running session, and only in one
//! started with `Options::refresh`.

use super::*;
use dekto_core::{EventKind, NodeId, Op, Reason};

/// Logged where a test's sink holds the JS thread.
const HOLD: &str = "hold";

fn refreshable(source: &str) -> Options {
    Options {
        refresh: true,
        ..options(source)
    }
}

/// A bundle that acknowledges, then logs `hold` for the first press and `press` for each
/// later one.
fn logs_presses() -> String {
    format!(
        "let presses = 0;
        __dekto.acknowledge({{version: __dekto.startup.version}});
        __dekto.listen({{event() {{ console.log(presses++ ? 'press' : {HOLD:?}); }}, fatal() {{}}}});"
    )
}

fn holds(output: &Output) -> bool {
    matches!(output, Output::Console { text, .. } if text == HOLD)
}

fn script(number: u64, source: &str) -> Refresh {
    Refresh {
        number,
        name: format!("app.{number}.refresh.js"),
        source: source.into(),
    }
}

/// One output as these tests compare it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seen {
    Batch,
    Log(String),
    Exception { message: String, rejection: bool },
    Refreshed(u64, Option<String>),
    Stopped(StopReason),
    Other,
}

impl From<&Output> for Seen {
    fn from(output: &Output) -> Self {
        match output {
            Output::Batch(_) => Self::Batch,
            Output::Console { text, .. } => Self::Log(text.clone()),
            Output::Exception {
                message, rejection, ..
            } => Self::Exception {
                message: message.clone(),
                rejection: *rejection,
            },
            Output::Refreshed { number, result } => Self::Refreshed(*number, result.clone()),
            Output::Stopped(reason) => Self::Stopped(reason.clone()),
            _ => Self::Other,
        }
    }
}

fn log(text: &str) -> Seen {
    Seen::Log(text.into())
}

fn refreshed(number: u64, result: &str) -> Seen {
    Seen::Refreshed(number, Some(result.into()))
}

fn seen(outputs: &[Output]) -> Vec<Seen> {
    outputs.iter().map(Seen::from).collect()
}

impl Running {
    fn refresh(&self, number: u64, source: &str) {
        self.handle
            .refreshes()
            .post(script(number, source))
            .unwrap();
    }

    fn press(&self) {
        self.handle
            .event(Event {
                node: NodeId::new(1).unwrap(),
                kind: EventKind::Press,
            })
            .unwrap();
    }

    /// The outputs up to the first one `last` matches, which is included.
    fn until(&self, last: impl Fn(&Output) -> bool) -> Vec<Output> {
        let mut outputs = Vec::new();
        loop {
            match self.outputs.recv_timeout(DEADLINE) {
                Ok(output) => {
                    let done = last(&output);
                    outputs.push(output);
                    if done {
                        return outputs;
                    }
                }
                Err(error) => panic!("{error} after {outputs:?}"),
            }
        }
    }

    /// The outputs up to the next answer, which is included.
    fn until_refreshed(&self) -> Vec<Output> {
        self.until(|output| matches!(output, Output::Refreshed { .. }))
    }

    /// Posts `source` and returns every output up to its answer.
    fn answer(&self, number: u64, source: &str) -> Vec<Seen> {
        self.refresh(number, source);
        seen(&self.until_refreshed())
    }
}

#[test]
fn a_script_runs_in_the_live_context() {
    let running = Running::start(refreshable(
        "const base = 40; let count = 0; globalThis.bump = () => ++count; bump();",
    ));
    // Both the global object and the bundle's own top-level bindings are there.
    assert_eq!(
        running.answer(
            1,
            "bump(); count += base; globalThis.kept = {}; `count ${count}`"
        ),
        [refreshed(1, "count 42")]
    );
    // What one script defines stays for the next, and sloppy code runs as in the bundle.
    assert_eq!(
        running.answer(
            2,
            "undeclared = typeof kept; `${undeclared} ${bump()} ${this === globalThis}`"
        ),
        [refreshed(2, "object 43 true")]
    );
    running.stop();
}

#[test]
fn a_commit_of_a_script_is_one_batch_ahead_of_its_answer() {
    let running = Running::start(refreshable(&logs_presses()));
    let create = ops("{op:'create',id:65536,kind:{view:{}}},{op:'create',id:65537,kind:{view:{}}}");
    running.refresh(1, &format!("__dekto.commit({create}); 'committed'"));
    let outputs = running.until_refreshed();
    assert_eq!(seen(&outputs), [Seen::Batch, refreshed(1, "committed")]);
    assert_eq!(only_batch(&outputs).unwrap().ops.len(), 2);
    running.stop();
}

#[test]
fn two_state_changes_of_a_script_are_one_batch_of_the_real_renderer() -> TestResult {
    let bundle = bundle_app(
        br#"
        import { createElement, useState } from "react";
        import { render, Text, View } from "./src/index.ts";
        function Label({ name }) {
          const [text, setText] = useState("old " + name);
          globalThis["set" + name] = setText;
          return createElement(Text, null, text);
        }
        render(createElement(View, null,
          createElement(Label, { name: "First" }), createElement(Label, { name: "Second" })));
        "#,
    )?;
    let mut running = Running::start(refreshable(&bundle));
    running.settled();
    running.refresh(1, "setFirst('new first'); setSecond('new second'); 'set'");
    let mut outputs = running.until_refreshed();
    running.handle.collected_heap()?.recv_timeout(DEADLINE)?;
    outputs.extend(running.outputs.try_iter());
    let batch = only_batch(&outputs)?;
    let described = format!("{:?}", batch.ops);
    assert!(
        described.contains("new first") && described.contains("new second"),
        "{described}"
    );
    assert!(
        !batch.ops.iter().any(|op| matches!(op, Op::Create { .. })),
        "{described}"
    );
    running.stop();
    Ok(())
}

#[test]
fn only_the_newest_of_the_waiting_scripts_runs() {
    let (mut running, release) = Running::holding(refreshable(&logs_presses()), holds);
    running.press();
    running.until(holds);
    for number in 1..=3 {
        running.refresh(number, &format!("console.log('ran {number}'); 'done'"));
    }
    release.send(()).unwrap();
    assert_eq!(
        seen(&running.until_refreshed()),
        [log("ran 3"), refreshed(3, "done")]
    );
    // The two it replaced are neither evaluated nor answered later.
    assert_eq!(running.settled(), Vec::<String>::new());
    running.stop();
}

#[test]
fn a_runtime_without_the_option_refuses_every_script_and_evaluates_none() {
    let mut running = Running::start(options(&logs_presses()));
    let refreshes = running.handle.refreshes();
    assert_eq!(
        refreshes.post(script(1, "console.log('ran')")),
        Err(RefreshError::Disabled)
    );
    // It neither woke JS nor waits for the next turn.
    running.press();
    assert_eq!(running.settled(), [HOLD]);
    running.stop();
    assert_eq!(
        refreshes.post(script(2, "console.log('ran')")),
        Err(RefreshError::Disabled)
    );
}

#[test]
fn a_throw_is_reported_under_the_script_s_own_name_and_the_session_goes_on() {
    let running = Running::start(refreshable("globalThis.state = 'kept';"));
    running.refresh(
        1,
        "state = 'changed';\nfunction failing() { throw new TypeError('broken module'); }\nfailing();",
    );
    let outputs = running.until_refreshed();
    let [
        Output::Exception {
            name,
            message,
            stack,
            rejection: false,
        },
        Output::Refreshed {
            number: 1,
            result: None,
        },
    ] = outputs.as_slice()
    else {
        panic!("{outputs:?}");
    };
    assert_eq!(name.as_deref(), Some("TypeError"));
    assert_eq!(message, "broken module");
    assert!(
        stack.starts_with("    at failing (app.1.refresh.js:2:"),
        "{stack}"
    );
    assert_eq!(running.answer(2, "state"), [refreshed(2, "changed")]);
    running.stop();
}

#[test]
fn a_script_the_engine_cannot_read_is_one_exception_and_an_answer() {
    let running = Running::start(refreshable("const taken = 1;"));
    for (number, source, message) in [
        (1, "const = ;", "variable name expected"),
        (2, "const taken = 2;", "'taken'"),
        // The binding passes no NUL on, so the engine never sees this one.
        (3, "'a\0b'", "internal null bytes"),
    ] {
        match running.answer(number, source).as_slice() {
            [
                Seen::Exception {
                    message: thrown,
                    rejection: false,
                },
                Seen::Refreshed(answered, None),
            ] => {
                assert!(thrown.contains(message), "{thrown}");
                assert_eq!(*answered, number);
            }
            other => panic!("{source:?}: {other:?}"),
        }
    }
    running.stop();
}

#[test]
fn the_answer_follows_the_script_s_microtasks_but_not_its_tasks() {
    let running = Running::start(refreshable(""));
    running.refresh(
        1,
        "setImmediate(() => { throw new Error('task'); });
        queueMicrotask(() => console.log('microtask'));
        Promise.reject(new Error('rejected'));
        'ran'",
    );
    let outputs = running
        .until(|output| matches!(output, Output::Exception { message, .. } if message == "task"));
    // The renderer throws an uncaught render error again from a task, so that one comes
    // after the answer.
    assert_eq!(
        seen(&outputs),
        [
            log("microtask"),
            Seen::Exception {
                message: "rejected".into(),
                rejection: true,
            },
            refreshed(1, "ran"),
            Seen::Exception {
                message: "task".into(),
                rejection: false,
            },
        ]
    );
    running.stop();
}

#[test]
fn only_text_is_a_result_and_it_is_cut_on_a_character_boundary() {
    let running = Running::start(refreshable(""));
    let others = ["undefined", "null", "42", "({})", "['text']", "'\\ud800'"];
    for (number, source) in (1..).zip(others) {
        assert_eq!(
            running.answer(number, source),
            [Seen::Refreshed(number, None)],
            "{source}"
        );
    }
    let fits = MAX_REFRESH_RESULT_BYTES - 1;
    for (source, expected) in [
        ("''".to_owned(), String::new()),
        (
            format!("'x'.repeat({MAX_REFRESH_RESULT_BYTES})"),
            "x".repeat(MAX_REFRESH_RESULT_BYTES),
        ),
        (
            format!("'x'.repeat({MAX_REFRESH_RESULT_BYTES}) + 'y'"),
            "x".repeat(MAX_REFRESH_RESULT_BYTES),
        ),
        // The limit falls inside the last character, so all of it goes.
        (format!("'x'.repeat({fits}) + 'é'"), "x".repeat(fits)),
        (format!("'x'.repeat({fits}) + '😀'"), "x".repeat(fits)),
    ] {
        let answer = running.answer(9, &source);
        assert!(
            answer == [refreshed(9, &expected)],
            "{source}: {} outputs",
            answer.len()
        );
    }
    running.stop();
}

/// The outputs of `body` run as a timer of the bundle, then as a refresh script, each in a
/// session of its own with a heap of `memory_bytes`. `act` sees each output first.
fn as_timer_and_as_refresh(
    body: &str,
    memory_bytes: usize,
    act: impl Fn(&Handle, &Output),
) -> [Vec<Seen>; 2] {
    let sources = [format!("setTimeout(() => {{ {body} }});"), String::new()];
    sources.map(|source| {
        let refreshes = source.is_empty();
        let running = Running::start(Options {
            refresh: true,
            ..limited(&source, memory_bytes)
        });
        if refreshes {
            running.refresh(1, body);
        }
        let outputs = running.until(|output| {
            act(&running.handle, output);
            matches!(output, Output::Stopped(_))
        });
        running.handle.join().unwrap();
        seen(&outputs)
    })
}

#[test]
fn an_endless_script_is_interrupted_as_an_endless_timer_is() {
    let [timer, refresh] = as_timer_and_as_refresh(
        "console.log('looping'); for (;;) { try { for (;;); } catch {} }",
        Limits::default().memory_bytes,
        |handle, output| {
            if matches!(output, Output::Console { .. }) {
                handle.shutdown();
            }
        },
    );
    assert_eq!(refresh, timer);
    assert_eq!(refresh.first(), Some(&log("looping")));
    assert_eq!(
        refresh.last(),
        Some(&Seen::Stopped(StopReason::Shutdown)),
        "{refresh:?}"
    );
}

#[test]
fn a_script_that_fills_the_heap_stops_the_session_as_a_timer_does() {
    let limit_bytes = 8 * 1024 * 1024;
    for body in [
        "const hog = []; for (;;) hog.push({});",
        // Only the watchdog sees this one. A chain fills the heap to the last object, where a
        // growing array would leave what its next reallocation could not use.
        "let hog = null; for (;;) try { hog = { hog }; } catch {}",
    ] {
        let [timer, refresh] = as_timer_and_as_refresh(body, limit_bytes, |_, _| {});
        assert_eq!(refresh, timer, "{body}");
        assert_eq!(
            refresh,
            [Seen::Stopped(StopReason::OutOfMemory { limit_bytes })],
            "{body}"
        );
    }
}

#[test]
fn a_script_that_stops_the_session_has_no_answer() {
    let running = Running::start(refreshable(&logs_presses()));
    running.refresh(1, "try { __dekto.commit(null); } catch {} 'survived'");
    let outputs = running.until(|output| matches!(output, Output::Stopped(_)));
    assert!(
        matches!(
            outputs.as_slice(),
            [Output::Stopped(StopReason::Decode { .. })]
        ),
        "{outputs:?}"
    );
    running.stop();
}

#[test]
fn a_session_that_failed_or_closed_refuses_and_drops_what_waits() {
    type End = fn(&Handle);
    let ends: [(&str, End); 2] = [
        ("apply", |handle| {
            handle
                .apply_error(ApplyError::Batch {
                    reason: Reason::Revision,
                })
                .unwrap();
        }),
        ("shutdown", Handle::shutdown),
    ];
    for (name, end) in ends {
        let (running, release) = Running::holding(refreshable(&logs_presses()), holds);
        let refreshes = running.handle.refreshes();
        running.press();
        running.until(holds);
        running.refresh(1, "console.log('ran')");
        end(&running.handle);
        // Refused at once, while JS is still inside the turn it was in.
        assert_eq!(
            refreshes.post(script(2, "console.log('ran')")),
            Err(RefreshError::Stopped),
            "{name}"
        );
        release.send(()).unwrap();
        let outputs = running.until(|output| matches!(output, Output::Stopped(_)));
        assert!(
            !seen(&outputs)
                .iter()
                .any(|output| matches!(output, Seen::Log(_) | Seen::Refreshed(..))),
            "{name}: {outputs:?}"
        );
        running.stop();
        assert_eq!(
            refreshes.post(script(3, "")),
            Err(RefreshError::Stopped),
            "{name}"
        );
    }
}

#[test]
fn a_session_its_own_js_stopped_refuses_before_that_turn_ends() {
    // JS is held after the failed commit, still in the turn that made it.
    let (running, release) = Running::holding(
        refreshable(&format!(
            "__dekto.acknowledge({{version: __dekto.startup.version}});
            __dekto.listen({{event() {{
              try {{ __dekto.commit(null); }} catch {{}}
              console.log({HOLD:?});
            }}, fatal() {{}}}});"
        )),
        holds,
    );
    running.press();
    running.until(holds);
    assert_eq!(
        running.handle.refreshes().post(script(1, "")),
        Err(RefreshError::Stopped)
    );
    release.send(()).unwrap();
    running.stop();
}

#[test]
fn a_script_takes_its_turn_among_the_other_sources() {
    let (running, release) = Running::holding(refreshable(&logs_presses()), holds);
    running.press();
    running.until(holds);
    // Queued behind two presses, it waits for neither: the press JS is in was the event
    // source's turn.
    running.press();
    running.press();
    running.refresh(1, &format!("console.log({HOLD:?}); 'first'"));
    release.send(()).unwrap();
    assert_eq!(seen(&running.until(holds)), [log(HOLD)]);
    // A command that always has the next script ready does not keep the events waiting.
    running.refresh(2, "'second'");
    release.send(()).unwrap();
    assert_eq!(
        seen(&running.until(|output| matches!(output, Output::Refreshed { number: 2, .. }))),
        [refreshed(1, "first"), log("press"), refreshed(2, "second"),]
    );
    assert_eq!(
        seen(&running.until(|output| matches!(output, Output::Console { .. }))),
        [log("press")]
    );
    running.stop();
}
