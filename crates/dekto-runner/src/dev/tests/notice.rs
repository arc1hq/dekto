//! What the CLI has the window say over the app while its build fails (HOT-1): from a line of
//! the input to the strip, and what takes the strip away.
use super::*;
use serde_json::json;

const FAILED: &str = "Build failed: src/app.tsx:12:5: Expected expression";

/// The first batch of a session, without which the window still shows the one before.
const COMMIT: &str = "__dekto.commit({version:__dekto.startup.version,ops:[]});";

impl Dev {
    /// A process whose session 1 is shown and has the strip.
    fn failing() -> Result<Self, Box<dyn std::error::Error>> {
        let mut dev = Self::start()?;
        dev.load(1, COMMIT);
        dev.until_read(r#""type":"applied","session":1"#);
        dev.notice(1, Some(FAILED));
        assert_eq!(dev.said().as_deref(), Some(FAILED));
        Ok(dev)
    }

    fn notice(&mut self, session: u64, text: Option<&str>) {
        self.send(&json!({ "type": "notice", "session": session, "text": text }).to_string());
    }

    /// What the strip says once every line sent so far was served.
    fn said(&mut self) -> Option<String> {
        self.send("served");
        let sent = |lines: &[String]| {
            let ignored = |line: &&String| line.contains("it is not a JSON object");
            lines.iter().filter(ignored).count()
        };
        let before = sent(&self.lines.lock().unwrap());
        self.until(|dev| sent(&dev.lines.lock().unwrap()) > before);
        self.native.settle();
        self.native.dev_notice()
    }
}

#[test]
fn a_line_shows_the_strip_and_another_changes_it_or_takes_it_away() -> TestResult {
    let mut dev = Dev::start()?;
    dev.load(1, COMMIT);
    dev.until_read(r#""type":"applied","session":1"#);
    assert_eq!(dev.said(), None);
    dev.notice(1, Some(FAILED));
    assert_eq!(dev.said().as_deref(), Some(FAILED));
    dev.notice(1, Some("Build failed: two\nlines"));
    assert_eq!(
        dev.said().as_deref(),
        Some("Build failed: two\u{fffd}lines")
    );
    dev.notice(1, None);
    assert_eq!(dev.said(), None);
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    // No line answers a notice.
    let output = dev.output();
    assert!(!output.iter().any(|line| line.contains("unknown type")));
    assert_eq!(output.last().map(String::as_str), Some(BYE));
    Ok(())
}

#[test]
fn a_load_takes_the_strip_away_before_its_session_has_drawn() -> TestResult {
    let mut dev = Dev::failing()?;
    // It commits nothing, so the window still shows the last frame of session 1.
    dev.load(2, "");
    dev.until_read(r#""type":"loaded","session":2"#);
    assert_eq!(dev.said(), None);
    // The session that is gone gets no other.
    dev.notice(1, Some(FAILED));
    assert_eq!(dev.said(), None);
    Ok(())
}

#[test]
fn an_app_that_fails_under_the_strip_is_replaced_by_the_error_screen_without_it() -> TestResult {
    let mut dev = Dev::failing()?;
    let script = dev.directory.0.join("refresh.js");
    std::fs::write(&script, "throw new Error('gone');")?;
    dev.send(
        &json!({ "type": "refresh", "session": 1, "refresh": 1, "bundle": script }).to_string(),
    );
    dev.until_read(r#""type":"exception","session":1"#);
    // Under `--dev` no stop notice covers the last frame: the error screen follows, which is
    // one more bundle to this process.
    assert_eq!(dev.native.stop_notice(), None);
    dev.load(2, COMMIT);
    dev.until_read(r#""type":"applied","session":2"#);
    assert_eq!(dev.said(), None);
    Ok(())
}

#[test]
fn a_notice_waits_for_its_session_to_be_shown_and_one_for_another_is_dropped() -> TestResult {
    let mut dev = Dev::start()?;
    dev.notice(1, Some(FAILED));
    assert_eq!(dev.said(), None, "no session has the window");
    dev.load(1, COMMIT);
    dev.until_read(r#""type":"applied","session":1"#);
    assert_eq!(dev.said(), None);
    dev.load(
        2,
        &format!("globalThis.commit=()=>{{{COMMIT}}};console.log('waits');"),
    );
    dev.until_read("waits");
    dev.notice(2, Some(FAILED));
    assert_eq!(dev.said(), None, "the frame before is still shown");
    let script = dev.directory.0.join("refresh.js");
    std::fs::write(&script, "commit();")?;
    dev.send(
        &json!({ "type": "refresh", "session": 2, "refresh": 1, "bundle": script }).to_string(),
    );
    dev.until_read(r#""type":"applied","session":2"#);
    assert_eq!(dev.said().as_deref(), Some(FAILED));
    for another in [1, 3] {
        dev.notice(another, Some("Build failed: another"));
        assert_eq!(dev.said().as_deref(), Some(FAILED), "{another}");
    }
    Ok(())
}

#[test]
fn a_hidden_main_window_has_the_strip_when_it_is_shown_again() -> TestResult {
    let mut dev = Dev::with_window(dekto_gpui::Options {
        menu_bar_app: true,
        ..dekto_gpui::Options::default()
    })?;
    dev.load(1, COMMIT);
    dev.until_read(r#""type":"applied","session":1"#);
    dev.native.press_close_button();
    dev.native.settle();
    dev.native.take_main_window_calls();
    dev.notice(1, Some(FAILED));
    assert_eq!(dev.said().as_deref(), Some(FAILED));
    assert_eq!(dev.native.take_main_window_calls(), [], "it stays hidden");
    dev.native.reopen();
    assert!(!dev.native.take_main_window_calls().is_empty());
    assert_eq!(dev.said().as_deref(), Some(FAILED));
    Ok(())
}
