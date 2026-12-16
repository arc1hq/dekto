use super::*;
use crate::modules::ModuleVersions;

fn line(message: &Message) -> String {
    serde_json::to_string(message).unwrap()
}

fn refreshed(result: Option<&str>) -> Message {
    Message::Refreshed {
        session: 1,
        refresh: 7,
        result: result.map(str::to_owned),
    }
}

#[test]
fn every_line_is_the_frozen_one() {
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    let kept = "x".repeat(MAX_TEXT_BYTES);
    for (message, expected) in [
        (
            Message::Hello {
                line_protocol: 1,
                versions: Versions {
                    runner: "0.0.0",
                    protocol: 53,
                    host_interface: 3,
                    modules: ModuleVersions::default(),
                },
                refresh: 1,
                notice: 1,
            },
            r#"{"type":"hello","line_protocol":1,"runner":"0.0.0","protocol":53,"host_interface":3,"modules":{},"refresh":1,"notice":1}"#
                .to_owned(),
        ),
        (
            Message::Hello {
                line_protocol: 1,
                versions: Versions {
                    runner: "0.0.0",
                    protocol: 53,
                    host_interface: 5,
                    // In registration order, not sorted.
                    modules: ModuleVersions::listing(&[("zeta", 2), ("alpha", 1)]),
                },
                refresh: 1,
                notice: 1,
            },
            r#"{"type":"hello","line_protocol":1,"runner":"0.0.0","protocol":53,"host_interface":5,"modules":{"zeta":2,"alpha":1},"refresh":1,"notice":1}"#
                .to_owned(),
        ),
        (Message::Window, r#"{"type":"window"}"#.into()),
        (
            Message::Started { session: 1 },
            r#"{"type":"started","session":1}"#.into(),
        ),
        (
            Message::Loaded { session: 1 },
            r#"{"type":"loaded","session":1}"#.into(),
        ),
        (
            Message::Applied { session: 1 },
            r#"{"type":"applied","session":1}"#.into(),
        ),
        (
            Message::load_failed(2, "gone".into()),
            r#"{"type":"load_failed","session":2,"message":"gone"}"#.into(),
        ),
        (
            Message::console(1, "log", "a\n\u{2028}\"\0".into()),
            "{\"type\":\"console\",\"session\":1,\"level\":\"log\",\"text\":\"a\\n\u{2028}\\\"\\u0000\"}"
                .into(),
        ),
        (
            Message::console(1, "warn", long.clone()),
            format!(
                r#"{{"type":"console","session":1,"level":"warn","text":"{kept}","truncated":true}}"#
            ),
        ),
        (
            Message::exception(1, None, "m".into(), "s".into(), false),
            r#"{"type":"exception","session":1,"message":"m","stack":"s","rejection":false}"#.into(),
        ),
        (
            Message::exception(1, None, "m".into(), long.clone(), true),
            format!(
                r#"{{"type":"exception","session":1,"message":"m","stack":"{kept}","rejection":true,"truncated":true}}"#
            ),
        ),
        (
            Message::stopped(1, Reason::OutOfMemory, "d".into()),
            r#"{"type":"stopped","session":1,"reason":"out_of_memory","detail":"d"}"#.into(),
        ),
        (Message::Reload, r#"{"type":"reload"}"#.into()),
        (
            Message::diagnostic(long),
            format!(r#"{{"type":"diagnostic","text":"{kept}","truncated":true}}"#),
        ),
        (
            Message::Bye { code: 0 },
            r#"{"type":"bye","code":0}"#.into(),
        ),
    ] {
        assert_eq!(line(&message), expected);
    }
    for (reason, name) in [
        (Reason::Decode, "decode"),
        (Reason::Version, "version"),
        (Reason::Apply, "apply"),
        (Reason::Engine, "engine"),
        (Reason::OutOfMemory, "out_of_memory"),
    ] {
        assert!(line(&Message::stopped(1, reason, String::new())).contains(name));
    }
}

#[test]
fn every_answer_to_a_refresh_is_the_frozen_one() {
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    let kept = "x".repeat(MAX_TEXT_BYTES);
    for (message, expected) in [
        (
            refreshed(Some("{\"refreshed\":[\"a.tsx\"]}")),
            r#"{"type":"refreshed","session":1,"refresh":7,"result":"{\"refreshed\":[\"a.tsx\"]}"}"#
                .into(),
        ),
        (
            refreshed(None),
            r#"{"type":"refreshed","session":1,"refresh":7}"#.into(),
        ),
        (
            refreshed(Some("")),
            r#"{"type":"refreshed","session":1,"refresh":7,"result":""}"#.into(),
        ),
        (
            Message::refresh_failed(1, 7, RefreshFailure::NotRunning, "m".into()),
            r#"{"type":"refresh_failed","session":1,"refresh":7,"reason":"not_running","message":"m"}"#
                .into(),
        ),
        (
            Message::refresh_failed(1, 7, RefreshFailure::Unreadable, long),
            format!(
                r#"{{"type":"refresh_failed","session":1,"refresh":7,"reason":"unreadable","message":"{kept}","truncated":true}}"#
            ),
        ),
    ] {
        assert_eq!(line(&message), expected);
    }
    for (reason, name) in [
        (RefreshFailure::Failed, "failed"),
        (RefreshFailure::Superseded, "superseded"),
        (RefreshFailure::Replaced, "replaced"),
        (RefreshFailure::Stopped, "stopped"),
        (RefreshFailure::NotRunning, "not_running"),
        (RefreshFailure::Unreadable, "unreadable"),
    ] {
        let said = line(&Message::refresh_failed(1, 7, reason, String::new()));
        assert!(said.contains(&format!(r#""reason":"{name}""#)), "{said}");
    }
}

#[test]
fn a_refresh_s_texts_are_charged_while_its_answer_waits() {
    let empty = refreshed(None).weight();
    assert_eq!(empty, OVERHEAD_BYTES);
    assert_eq!(refreshed(Some("four")).weight(), empty + 4);
    let failed = Message::refresh_failed(1, 7, RefreshFailure::Failed, "four".into());
    assert_eq!(failed.weight(), empty + 4);
}

#[test]
fn a_text_is_cut_on_a_code_point_s_boundary() {
    for (text, kept) in [
        ("x".repeat(MAX_TEXT_BYTES), MAX_TEXT_BYTES),
        (
            format!("{}é", "x".repeat(MAX_TEXT_BYTES - 1)),
            MAX_TEXT_BYTES - 1,
        ),
        (
            format!("{}😀", "x".repeat(MAX_TEXT_BYTES - 3)),
            MAX_TEXT_BYTES - 3,
        ),
        (
            format!("{}é", "x".repeat(MAX_TEXT_BYTES - 2)),
            MAX_TEXT_BYTES,
        ),
        ("é".repeat(MAX_TEXT_BYTES), MAX_TEXT_BYTES),
    ] {
        let mut truncated = false;
        let result = cut(text.clone(), &mut truncated);
        assert_eq!(result, text[..kept]);
        assert_eq!(truncated, text.len() > kept);
    }
}

#[test]
fn a_cut_text_gives_its_memory_back() {
    let text = cut("x".repeat(64 * MAX_TEXT_BYTES), &mut false);
    assert!(text.capacity() < 2 * MAX_TEXT_BYTES);
}

#[test]
fn an_exception_s_message_starts_with_the_error_s_name() {
    let message = |name: Option<&str>, message: &str| {
        let Message::Exception {
            message, truncated, ..
        } = Message::exception(
            1,
            name.map(Into::into),
            message.into(),
            String::new(),
            false,
        )
        else {
            panic!("an exception")
        };
        (message, truncated)
    };
    let whole = |text: &str| (text.to_owned(), false);
    assert_eq!(
        message(Some("TypeError"), "row 2"),
        whole("TypeError: row 2")
    );
    assert_eq!(message(Some("Error"), ""), whole("Error"));
    assert_eq!(message(Some(""), "row 2"), whole("row 2"));
    assert_eq!(message(None, "row 2"), whole("row 2"));
    let filling = "x".repeat(MAX_TEXT_BYTES - 2);
    assert_eq!(
        message(Some("E"), &filling),
        (format!("E: {filling}")[..MAX_TEXT_BYTES].to_owned(), true)
    );
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    let cut = long[..MAX_TEXT_BYTES].to_owned();
    assert_eq!(message(Some(&long), "m"), (cut, true));
}

#[test]
fn the_versions_are_this_build_s() {
    let modules = ModuleVersions::listing(&[("files", 1)]);
    let Versions {
        runner,
        protocol,
        host_interface,
        modules: listed,
    } = Versions::of(modules.clone());
    assert_eq!(runner, env!("CARGO_PKG_VERSION"));
    assert_eq!(protocol, dekto_core::PROTOCOL_VERSION);
    assert_eq!(host_interface, dekto_js::HOST_INTERFACE_VERSION);
    assert_eq!(listed, modules);
    assert_eq!(
        Versions {
            runner: "1.2.3",
            protocol: 53,
            host_interface: 3,
            modules,
        }
        .to_string(),
        "dekto-runner 1.2.3 (protocol 53, host interface 3)"
    );
}
