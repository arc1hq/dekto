//! Host interface 6: `__tansy.setColorScheme` sends the app's own appearance as owned
//! output, once per change, and refuses anything but the three names.
use super::*;
use tansy_core::ColorScheme;

/// The appearance requests among `outputs`, in the order they were sent.
fn requests(outputs: &[Output]) -> Vec<Option<ColorScheme>> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::ColorScheme(scheme) => Some(*scheme),
            _ => None,
        })
        .collect()
}

#[test]
fn each_changed_request_is_sent_once_in_order() -> TestResult {
    let outputs = evaluate(
        r#"
        console.log(String(__tansy.setColorScheme("dark")));
        __tansy.setColorScheme("dark");
        __tansy.setColorScheme("light");
        __tansy.setColorScheme("unspecified");
        __tansy.setColorScheme("unspecified");
        __tansy.setColorScheme("dark");
        "#,
    )?;
    assert_eq!(
        requests(&outputs),
        [
            Some(ColorScheme::Dark),
            Some(ColorScheme::Light),
            None,
            Some(ColorScheme::Dark)
        ]
    );
    assert_eq!(console_text(&outputs), ["undefined"]);
    Ok(())
}

#[test]
fn a_session_starts_following_the_system() -> TestResult {
    let outputs = evaluate(r#"__tansy.setColorScheme("unspecified");"#)?;
    assert_eq!(requests(&outputs), []);
    Ok(())
}

#[test]
fn the_request_is_sent_synchronously_before_acknowledgement() -> TestResult {
    let outputs = evaluate(
        r#"
        __tansy.setColorScheme("dark");
        console.log("after");
        __tansy.acknowledge({version: __tansy.startup.version});
        "#,
    )?;
    let order: Vec<&str> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::ColorScheme(_) => Some("scheme"),
            Output::Console { .. } => Some("log"),
            Output::Acknowledged(_) => Some("acknowledged"),
            _ => None,
        })
        .collect();
    assert_eq!(order, ["scheme", "log", "acknowledged"]);
    Ok(())
}

#[test]
fn anything_but_the_three_names_throws_a_type_error_and_sends_nothing() -> TestResult {
    let outputs = evaluate(
        r#"
        const ran = [];
        const values = [
            null, undefined, 0, true, "", "Dark", "LIGHT", " dark", "dark ",
            "unspecified!", "system", "\ud800", "x".repeat(1 << 20),
            new String("dark"), ["dark"], Symbol("dark"), 1n,
            { toString() { ran.push("toString"); return "dark"; } },
            new Proxy({}, { get() { ran.push("trap"); return "dark"; } }),
        ];
        for (const value of values) {
            try {
                __tansy.setColorScheme(value);
                console.log("returned");
            } catch (error) {
                console.log(error instanceof TypeError, error.message);
            }
        }
        try { __tansy.setColorScheme(); } catch (error) { console.log(error instanceof TypeError); }
        console.log("ran " + ran.length);
        "#,
    )?;
    assert_eq!(requests(&outputs), []);
    let refused = r#"true setColorScheme requires "light", "dark" or "unspecified""#;
    let mut expected = vec![refused; 19];
    expected.extend(["true", "ran 0"]);
    assert_eq!(console_text(&outputs), expected);
    Ok(())
}

#[test]
fn a_refused_argument_does_not_change_what_was_asked_last() -> TestResult {
    let outputs = evaluate(
        r#"
        __tansy.setColorScheme("dark");
        try { __tansy.setColorScheme("blue"); } catch (_) {}
        __tansy.setColorScheme("dark");
        "#,
    )?;
    assert_eq!(requests(&outputs), [Some(ColorScheme::Dark)]);
    Ok(())
}

#[test]
fn a_stopped_session_sends_nothing_and_does_not_throw() -> TestResult {
    let outputs = evaluate(
        r#"
        __tansy.acknowledge({version: __tansy.startup.version});
        try { __tansy.commit({}); } catch (_) {}
        console.log(String(__tansy.setColorScheme("dark")));
        "#,
    )?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::Decode { .. }))),
        "{outputs:?}"
    );
    assert_eq!(requests(&outputs), []);
    assert_eq!(console_text(&outputs), ["undefined"]);
    Ok(())
}

#[test]
fn the_host_member_of_interface_6_is_immutable() -> TestResult {
    let outputs = evaluate(
        r"
        const descriptor = Object.getOwnPropertyDescriptor(__tansy, 'setColorScheme');
        console.log(typeof descriptor.value, descriptor.writable, descriptor.configurable);
        ",
    )?;
    assert_eq!(console_text(&outputs), ["function false false"]);
    Ok(())
}
