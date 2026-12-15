use super::*;
use crate::{Error, JoinError, RefreshNumber, Report, SessionNumber};
use dekto_core::ApplyError;
use dekto_js::ConsoleLevel;
use std::num::NonZeroU64;

type Json = serde_json::Value;

fn number(session: u64) -> SessionNumber {
    SessionNumber::new(NonZeroU64::new(session).unwrap())
}

fn session(session: u64, report: Report) -> Observation {
    Observation::Session {
        session: number(session),
        report,
    }
}

/// The end of refresh 8 of session 3.
fn ended_refresh(end: RefreshEnd) -> Observation {
    Observation::Refresh {
        session: number(3),
        number: RefreshNumber::new(8),
        end,
    }
}

/// The lines for `observations`, as JSON.
fn lines(observations: impl IntoIterator<Item = Observation>) -> Vec<Json> {
    let lines = Lines::new();
    let reports = Reports::new(lines.clone());
    for observation in observations {
        reports.observe(observation);
    }
    let writer = std::thread::spawn({
        let lines = lines.clone();
        move || {
            let mut output = Vec::new();
            lines.write_to(&mut output).unwrap();
            output
        }
    });
    crate::dev::guard_tests::guarded("finishing", move || lines.finish(None));
    String::from_utf8(writer.join().unwrap())
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn json(text: &str) -> Json {
    serde_json::from_str(text).unwrap()
}

fn exception(message: &str) -> Report {
    Report::Exception {
        name: Some("TypeError".into()),
        message: message.into(),
        stack: "at a".into(),
        rejection: true,
    }
}

fn ended(reason: StopReason) -> Report {
    Report::Stopped(Stop::Ended {
        reason,
        development: true,
    })
}

#[test]
fn every_report_is_its_line() {
    let all = lines([
        Observation::Window,
        session(1, Report::Started),
        session(
            1,
            Report::Console {
                level: ConsoleLevel::Warn,
                text: "hm".into(),
            },
        ),
        session(1, Report::Loaded),
        session(1, Report::Applied),
        session(1, exception("row 2")),
        session(1, Report::Warning("render: odd".into())),
        session(
            1,
            Report::JoinFailed(JoinError::Thread(dekto_js::Error::Thread)),
        ),
        Observation::Refused {
            session: number(2),
            error: dekto_gpui::RunError::WindowClosed,
        },
    ]);
    let refused = format!(
        r#"{{"type":"load_failed","session":2,"message":"{}"}}"#,
        dekto_gpui::RunError::WindowClosed
    );
    let expected = [
        r#"{"type":"window"}"#,
        r#"{"type":"started","session":1}"#,
        r#"{"type":"console","session":1,"level":"warn","text":"hm"}"#,
        r#"{"type":"loaded","session":1}"#,
        r#"{"type":"applied","session":1}"#,
        r#"{"type":"exception","session":1,"message":"TypeError: row 2","stack":"at a","rejection":true}"#,
        r#"{"type":"diagnostic","text":"render: odd"}"#,
        r#"{"type":"diagnostic","text":"session 1: JS thread failed"}"#,
        &refused,
    ]
    .map(json);
    assert_eq!(all, expected);
}

#[test]
fn every_end_of_a_refresh_is_one_line_with_the_code_the_cli_acts_on() {
    let refused = RefreshEnd::Refused;
    let ends = [
        (RefreshEnd::Superseded, "superseded"),
        (refused(RefreshRefusal::LoadWaiting), "superseded"),
        (RefreshEnd::Failed, "failed"),
        (refused(RefreshRefusal::Failed), "failed"),
        (RefreshEnd::Stopped, "stopped"),
        (refused(RefreshRefusal::Stopped), "stopped"),
        (RefreshEnd::Replaced, "replaced"),
        (refused(RefreshRefusal::NotRunning), "not_running"),
        (
            refused(RefreshRefusal::Unreadable(Error::Size)),
            "unreadable",
        ),
    ];
    for (end, reason) in ends {
        let what = format!("{end:?}");
        let says = match &end {
            RefreshEnd::Refused(refusal) => Some(refusal.to_string()),
            _ => None,
        };
        let all = lines([ended_refresh(end)]);
        let [line] = all.as_slice() else {
            panic!("{what}: {all:?}")
        };
        let message = line["message"].as_str().unwrap();
        assert!(!message.is_empty(), "{what}");
        assert_eq!(message, says.as_deref().unwrap_or(message), "{what}");
        let expected = serde_json::json!({
            "type": "refresh_failed", "session": 3, "refresh": 8, "reason": reason,
            "message": message,
        });
        assert_eq!(*line, expected, "{what}");
    }
    let done = |result: Option<&str>| {
        ended_refresh(RefreshEnd::Done {
            result: result.map(str::to_owned),
        })
    };
    assert_eq!(
        lines([done(None), done(Some("{}"))]),
        [
            json(r#"{"type":"refreshed","session":3,"refresh":8}"#),
            json(r#"{"type":"refreshed","session":3,"refresh":8,"result":"{}"}"#),
        ]
    );
}

#[test]
fn no_answer_to_a_refresh_is_dropped() {
    let filling = (0..=super::super::output::MAX_OFFERED_LINES).map(|_| {
        session(
            3,
            Report::Console {
                level: ConsoleLevel::Log,
                text: String::new(),
            },
        )
    });
    let all = lines(filling.chain([
        ended_refresh(RefreshEnd::Done { result: None }),
        ended_refresh(RefreshEnd::Superseded),
    ]));
    let last: Vec<_> = all.iter().rev().take(3).rev().collect();
    assert_eq!(
        last.iter().map(|line| &line["type"]).collect::<Vec<_>>(),
        ["diagnostic", "refreshed", "refresh_failed"]
    );
}

#[test]
fn a_stop_s_detail_is_the_reason_itself() {
    let rejected = ApplyError::Batch {
        reason: dekto_core::Reason::Revision,
    };
    let stops = [
        (
            Stop::NotStarted(dekto_js::Error::Limits),
            "engine",
            dekto_js::Error::Limits.to_string(),
        ),
        (
            Stop::Rejected(rejected.clone()),
            "apply",
            rejected.to_string(),
        ),
        (
            Stop::Ended {
                reason: StopReason::Decode {
                    message: "ops[0].child: expected number".into(),
                },
                development: true,
            },
            "decode",
            "ops[0].child: expected number".into(),
        ),
        (
            Stop::Ended {
                reason: StopReason::Version {
                    expected: 53,
                    actual: 52,
                },
                development: true,
            },
            "version",
            "the bundle speaks protocol 52, the runner protocol 53".into(),
        ),
        (
            Stop::Ended {
                reason: StopReason::Engine {
                    message: "no heap".into(),
                },
                development: true,
            },
            "engine",
            "no heap".into(),
        ),
        (
            Stop::Ended {
                reason: StopReason::OutOfMemory {
                    limit_bytes: 256 * 1024 * 1024,
                },
                development: true,
            },
            "out_of_memory",
            "the limit is 256 MiB".into(),
        ),
        (
            Stop::Ended {
                reason: StopReason::OutOfMemory { limit_bytes: 1000 },
                development: true,
            },
            "out_of_memory",
            "the limit is 1000 bytes".into(),
        ),
        (
            Stop::Ended {
                reason: StopReason::Apply,
                development: true,
            },
            "apply",
            "batch rejected".into(),
        ),
    ];
    for (stop, reason, detail) in stops {
        let all = lines([session(1, Report::Stopped(stop))]);
        let expected = serde_json::json!({
            "type": "stopped", "session": 1, "reason": reason, "detail": detail,
        });
        assert_eq!(all, [expected]);
    }
}

#[test]
fn only_the_first_stop_of_a_session_is_told() {
    let rejected = || {
        Report::Stopped(Stop::Rejected(ApplyError::Batch {
            reason: dekto_core::Reason::Revision,
        }))
    };
    let all = lines([
        session(1, Report::Started),
        session(1, rejected()),
        session(1, ended(StopReason::Apply)),
        session(2, Report::Started),
        session(2, ended(StopReason::OutOfMemory { limit_bytes: 1 })),
        // An engine that could not start has no `started`.
        session(
            3,
            Report::Stopped(Stop::NotStarted(dekto_js::Error::Limits)),
        ),
    ]);
    let stops: Vec<_> = all
        .iter()
        .filter(|line| line["type"] == "stopped")
        .map(|line| {
            (
                line["session"].as_u64().unwrap(),
                line["reason"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(stops, [(1, "apply"), (2, "out_of_memory"), (3, "engine")]);
}

#[test]
fn a_session_s_first_exceptions_are_kept_and_the_rest_offered() {
    let fill = || {
        (0..super::super::output::MAX_OFFERED_LINES).map(|_| {
            session(
                1,
                Report::Console {
                    level: ConsoleLevel::Log,
                    text: String::new(),
                },
            )
        })
    };
    let thrown = |number| {
        (0..KEPT_EXCEPTIONS + 5).map(move |index| session(number, exception(&index.to_string())))
    };
    // The queue is full of console lines, so an exception is there only if it was kept.
    let all = lines(fill().chain(thrown(1)).chain(thrown(2)));
    let told: Vec<_> = all
        .iter()
        .filter(|line| line["type"] == "exception")
        .map(|line| {
            (
                line["session"].as_u64().unwrap(),
                line["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let expected: Vec<_> = [1, 2]
        .into_iter()
        .flat_map(|number| {
            (0..KEPT_EXCEPTIONS).map(move |index| (number, format!("TypeError: {index}")))
        })
        .collect();
    assert_eq!(told, expected);
    let counts: Vec<_> = all
        .iter()
        .filter(|line| line["type"] == "diagnostic")
        .map(|line| line["text"].as_str().unwrap())
        .collect();
    let count = "5 lines were dropped: they came faster than lines are read";
    assert_eq!(counts, [count, count]);
}

#[test]
fn a_late_report_of_an_older_session_changes_nothing_of_the_newest() {
    let all = lines([
        session(2, Report::Started),
        session(2, ended(StopReason::OutOfMemory { limit_bytes: 1 })),
        session(
            1,
            Report::JoinFailed(JoinError::Thread(dekto_js::Error::Thread)),
        ),
        session(2, ended(StopReason::Apply)),
    ]);
    assert_eq!(all.len(), 3);
    assert_eq!(all[2]["text"], "session 1: JS thread failed");
}
