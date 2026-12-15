//! Refreshes as the CLI asks for them (HOT-1): from a line of the input to its one answer in
//! the output, with the real engine between them.
use super::*;
use crate::files::tests::make_fifo;
use serde_json::{Value as Json, json};
use std::{fs::File, path::Path, path::PathBuf};

/// A path no refresh can read.
const MISSING: &str = "/nonexistent/refresh.js";

/// The first batch of a session.
const COMMIT: &str = "__dekto.commit({version:__dekto.startup.version,ops:[]});";

/// Whether `line` answers a refresh.
fn is_answer(line: &Json) -> bool {
    line["type"] == "refreshed" || line["type"] == "refresh_failed"
}

fn parsed(lines: &[String]) -> Vec<Json> {
    lines
        .iter()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect()
}

/// `answers`, each as its refresh and `done`, `done: <result>` or the reason it failed for.
fn told(lines: &[Json]) -> Vec<(u64, String)> {
    lines
        .iter()
        .filter(|line| is_answer(line))
        .map(|line| {
            let end = match (line["type"].as_str(), line["result"].as_str()) {
                (Some("refreshed"), None) => "done".to_owned(),
                (Some("refreshed"), Some(result)) => format!("done: {result}"),
                _ => line["reason"].as_str().expect("a reason").to_owned(),
            };
            (line["refresh"].as_u64().expect("a number"), end)
        })
        .collect()
}

fn ended(number: u64, end: &str) -> (u64, String) {
    (number, end.to_owned())
}

/// The place in `lines` of the first one that has every member of `members`.
fn place(lines: &[Json], members: &Json) -> usize {
    let members = members.as_object().expect("an object");
    lines
        .iter()
        .position(|line| members.iter().all(|(name, value)| line[name] == *value))
        .unwrap_or_else(|| panic!("no {members:?} in {lines:?}"))
}

/// The place in `lines` of the answer to refresh `number`.
fn answered(lines: &[Json], number: u64) -> usize {
    lines
        .iter()
        .position(|line| is_answer(line) && line["refresh"] == number)
        .unwrap_or_else(|| panic!("no answer to {number} in {lines:?}"))
}

impl Dev {
    /// A process whose session 1 of `source` has loaded.
    fn running(source: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let mut dev = Self::start()?;
        dev.load(1, source);
        dev.until_read(r#""type":"loaded","session":1"#);
        Ok(dev)
    }

    fn script(&self, number: u64) -> PathBuf {
        self.directory.0.join(format!("refresh.{number}.js"))
    }

    /// Asks for refresh `number` of `session` with the script at `bundle`.
    fn ask(&mut self, session: u64, number: u64, bundle: impl AsRef<Path>) {
        let line = json!({
            "type": "refresh", "session": session, "refresh": number, "bundle": bundle.as_ref(),
        });
        self.send(&line.to_string());
    }

    /// Asks for refresh `number` of `session` with a script of `source`.
    fn refresh(&mut self, session: u64, number: u64, source: &str) {
        let script = self.script(number);
        std::fs::write(&script, source).expect("a writable directory");
        self.ask(session, number, script);
    }

    /// Waits for the answer to refresh `number` and returns it.
    fn answer(&mut self, number: u64) -> Json {
        let find = |dev: &Self| {
            parsed(&dev.lines.lock().unwrap())
                .into_iter()
                .find(|line| is_answer(line) && line["refresh"] == number)
        };
        self.until(|dev| find(dev).is_some());
        find(self).expect("it was there")
    }

    /// Asks for refresh `number` of `session` with a script that is being read once this
    /// returns, until the returned file is closed.
    fn refresh_slowly(
        &mut self,
        session: u64,
        number: u64,
    ) -> Result<File, Box<dyn std::error::Error>> {
        let script = self.script(number);
        make_fifo(&script);
        self.ask(session, number, &script);
        // Opening a pipe to write waits until it is open to be read.
        let (opened, open) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = opened.send(File::options().write(true).open(script));
        });
        Ok(open.recv_timeout(WATCHDOG)??)
    }

    /// Waits until every line sent so far has been taken in.
    fn all_lines_taken(&mut self) {
        self.send("marker");
        self.until_read("an input line was ignored: it is not a JSON object");
    }

    /// Quits and returns the whole output.
    fn quit(&mut self) -> Vec<Json> {
        self.send(r#"{"type":"quit"}"#);
        assert_eq!(self.quits(), [Outcome::Success]);
        let output = parsed(&self.output());
        assert_eq!(output.last(), Some(&json!({ "type": "bye", "code": 0 })));
        output
    }
}

#[test]
fn a_script_that_returns_a_text_and_one_that_returns_none_run_in_the_session_that_goes_on()
-> TestResult {
    let mut dev = Dev::running(&format!("globalThis.count=40;{COMMIT}"))?;
    dev.refresh(1, 5, "count+=1;JSON.stringify({refreshed:['a.tsx']})");
    assert_eq!(
        dev.answer(5),
        json!({
            "type": "refreshed", "session": 1, "refresh": 5,
            "result": r#"{"refreshed":["a.tsx"]}"#,
        })
    );
    dev.refresh(1, 6, "count+=1;console.log('count '+count,Error().stack);");
    assert_eq!(
        dev.answer(6),
        json!({ "type": "refreshed", "session": 1, "refresh": 6 })
    );
    let output = dev.quit();
    assert_eq!(told(&output).len(), 2, "{output:?}");
    let logged = output[place(&output, &json!({ "type": "console" }))]["text"]
        .as_str()
        .expect("a text");
    // The state of the bundle, and the script under its own name.
    assert!(logged.starts_with("count 42 "), "{logged}");
    let name = dev.script(6).display().to_string();
    assert!(logged.contains(&name), "{logged}");
    let started = output.iter().filter(|line| line["type"] == "started");
    assert_eq!(started.count(), 1);
    Ok(())
}

#[test]
fn a_script_that_throws_fails_after_its_exception_and_so_does_the_next_refresh() -> TestResult {
    let mut dev = Dev::running("")?;
    // A rejection nobody handles is only reported, before the answer.
    dev.refresh(1, 1, "Promise.reject(Error('only reported'));'on'");
    assert_eq!(dev.answer(1)["result"], "on");
    dev.refresh(1, 2, "\nthrow new TypeError('row 2');");
    let failed = dev.answer(2);
    assert_eq!(
        failed,
        json!({
            "type": "refresh_failed", "session": 1, "refresh": 2, "reason": "failed",
            "message": "an exception failed the session first",
        })
    );
    // Refused before its script is looked for, or it would be unreadable.
    dev.ask(1, 3, MISSING);
    let refused = dev.answer(3);
    assert_eq!(refused["reason"], "failed");
    assert_eq!(refused["message"], "the session has failed");
    let output = dev.quit();
    assert_eq!(
        told(&output),
        [ended(1, "done: on"), ended(2, "failed"), ended(3, "failed")]
    );
    let rejected = place(
        &output,
        &json!({ "type": "exception", "message": "Error: only reported", "rejection": true }),
    );
    assert!(rejected < answered(&output, 1));
    let thrown = place(
        &output,
        &json!({ "type": "exception", "message": "TypeError: row 2", "rejection": false }),
    );
    assert!(thrown < answered(&output, 2));
    let stack = output[thrown]["stack"].as_str().expect("a stack");
    let script = format!("{}:2:", dev.script(2).display());
    assert!(stack.contains(&script), "{stack}");
    Ok(())
}

/// As the renderer throws what escaped a render: from a task of its own.
#[test]
fn an_exception_of_a_later_task_comes_after_the_answer() -> TestResult {
    let mut dev = Dev::running("")?;
    dev.refresh(1, 1, "setTimeout(()=>{throw Error('later');});'ran'");
    assert_eq!(dev.answer(1)["result"], "ran");
    dev.until_read("Error: later");
    let output = dev.quit();
    assert!(answered(&output, 1) < place(&output, &json!({ "message": "Error: later" })));
    Ok(())
}

/// The window takes a batch in on the main thread, later than JS answers.
#[test]
fn the_stop_of_a_batch_the_window_rejects_can_come_after_the_answer() -> TestResult {
    let mut dev = Dev::running("")?;
    dev.refresh(
        1,
        1,
        "__dekto.commit({version:__dekto.startup.version,ops:[
            {op:'append',parent:0,child:65536}]});'ran'",
    );
    // Without a turn of the main thread, which is this one.
    let read = |dev: &Dev| parsed(&dev.lines.lock().unwrap());
    while !read(&dev).iter().any(is_answer) {
        dev.nudged.recv_timeout(WATCHDOG)?;
    }
    dev.until_read(r#""type":"stopped""#);
    let output = dev.quit();
    assert_eq!(told(&output), [ended(1, "done: ran")]);
    let stop = json!({ "type": "stopped", "session": 1, "reason": "apply" });
    assert!(answered(&output, 1) < place(&output, &stop));
    Ok(())
}

#[test]
fn a_script_that_cannot_be_read_and_a_session_without_the_window_leave_the_session_alone()
-> TestResult {
    let mut dev = Dev::start()?;
    // No session has the window yet.
    dev.ask(1, 1, MISSING);
    let refused = json!({
        "type": "refresh_failed", "session": 1, "refresh": 1, "reason": "not_running",
        "message": "the session does not have the window",
    });
    assert_eq!(dev.answer(1), refused);
    dev.load(1, "");
    dev.until_read(r#""type":"loaded","session":1"#);
    dev.ask(1, 2, MISSING);
    let unreadable = dev.answer(2);
    assert_eq!(unreadable["reason"], "unreadable");
    let message = unreadable["message"].as_str().expect("a text");
    assert!(message.starts_with("could not read bundle: "), "{message}");
    dev.ask(2, 3, MISSING);
    assert_eq!(dev.answer(3)["reason"], "not_running");
    dev.refresh(1, 4, "'goes on'");
    assert_eq!(dev.answer(4)["result"], "goes on");
    let output = dev.quit();
    assert_eq!(
        told(&output),
        [
            ended(1, "not_running"),
            ended(2, "unreadable"),
            ended(3, "not_running"),
            ended(4, "done: goes on")
        ]
    );
    Ok(())
}

#[test]
fn of_the_refreshes_behind_one_that_is_being_read_the_newest_runs() -> TestResult {
    let mut dev = Dev::running("globalThis.ran=[];")?;
    let mut slow = dev.refresh_slowly(1, 1)?;
    dev.refresh(1, 2, "ran.push(2);");
    dev.refresh(1, 3, "ran.push(3);ran.join()");
    // Said while the first is still being read.
    let superseded = dev.answer(2);
    assert_eq!(superseded["reason"], "superseded");
    assert_eq!(
        superseded["message"],
        "a newer refresh or a load took its place"
    );
    slow.write_all(b"ran.push(1);")?;
    drop(slow);
    assert_eq!(dev.answer(3)["result"], "1,3");
    assert_eq!(
        told(&dev.quit()),
        [
            ended(2, "superseded"),
            ended(1, "done"),
            ended(3, "done: 1,3")
        ]
    );
    Ok(())
}

#[test]
fn a_load_goes_before_the_refreshes_around_it_and_replaces_the_one_that_runs() -> TestResult {
    let mut dev = Dev::running("")?;
    let mut slow = dev.refresh_slowly(1, 1)?;
    dev.ask(1, 2, MISSING);
    dev.load(2, "console.log('new');");
    // The load waits, and will replace the session of this one.
    dev.ask(1, 3, MISSING);
    let overtaken = dev.answer(2);
    assert_eq!(overtaken["reason"], "superseded");
    let refused = dev.answer(3);
    assert_eq!(refused["reason"], "superseded");
    assert_eq!(
        refused["message"],
        "a load waits that will replace the session"
    );
    // Runs until the load takes the window from its session.
    slow.write_all(b"for(;;){}")?;
    drop(slow);
    let replaced = dev.answer(1);
    assert_eq!(replaced["reason"], "replaced");
    assert_eq!(replaced["message"], "another session took the window first");
    dev.until_read(r#""type":"loaded","session":2"#);
    dev.ask(1, 4, MISSING);
    assert_eq!(dev.answer(4)["reason"], "not_running");
    dev.refresh(2, 5, "'of the new one'");
    assert_eq!(dev.answer(5)["result"], "of the new one");
    let output = dev.quit();
    assert_eq!(
        told(&output),
        [
            ended(2, "superseded"),
            ended(3, "superseded"),
            ended(1, "replaced"),
            ended(4, "not_running"),
            ended(5, "done: of the new one")
        ]
    );
    let started = place(&output, &json!({ "type": "started", "session": 2 }));
    assert!(answered(&output, 1) < started);
    Ok(())
}

#[test]
fn a_session_that_stops_and_an_app_that_ends_answer_what_still_runs() -> TestResult {
    let mut dev = Dev::running("")?;
    dev.refresh(1, 1, "try{__dekto.commit(null)}catch{}");
    let stopped = dev.answer(1);
    assert_eq!(stopped["reason"], "stopped");
    assert_eq!(
        stopped["message"],
        "the session stopped or the app ended first"
    );
    dev.ask(1, 2, MISSING);
    assert_eq!(dev.answer(2)["reason"], "failed");
    dev.load(2, "");
    dev.until_read(r#""type":"loaded","session":2"#);
    dev.refresh(2, 3, "console.log('spinning');for(;;){}");
    dev.until_read("spinning");
    let output = dev.quit();
    assert_eq!(
        told(&output),
        [ended(1, "stopped"), ended(2, "failed"), ended(3, "stopped")]
    );
    let stop = place(&output, &json!({ "type": "stopped", "reason": "decode" }));
    assert!(stop < answered(&output, 1));
    Ok(())
}

/// The worst case of JSON escaping: six bytes for each byte of the longest result there is.
#[test]
fn the_longest_result_is_one_whole_line_however_much_escaping_adds() -> TestResult {
    const LONGEST: usize = dekto_js::MAX_REFRESH_RESULT_BYTES;
    let mut dev = Dev::running("")?;
    dev.refresh(1, 1, &format!("'\\u0000'.repeat({})", LONGEST + 1));
    let answer = dev.answer(1);
    assert_eq!(answer["result"], "\0".repeat(LONGEST));
    assert_eq!(answer.as_object().expect("an object").len(), 4, "no mark");
    let longest = dev.lines.lock().unwrap().iter().map(String::len).max();
    assert!(longest > Some(6 * LONGEST), "{longest:?}");
    dev.refresh(1, 2, &format!("'x'.repeat({})+'é'", LONGEST - 1));
    assert_eq!(dev.answer(2)["result"], "x".repeat(LONGEST - 1));
    dev.quit();
    Ok(())
}

#[test]
fn a_script_that_is_never_read_to_its_end_holds_up_neither_the_input_nor_the_end() -> TestResult {
    let mut dev = Dev::running("")?;
    let slow = dev.refresh_slowly(1, 1)?;
    dev.all_lines_taken();
    assert_eq!(told(&dev.quit()), [], "the process ended first");
    drop(slow);
    Ok(())
}

#[test]
fn a_refresh_line_that_cannot_be_parsed_is_a_diagnostic_and_no_answer() -> TestResult {
    let mut dev = Dev::running("")?;
    for line in [
        json!({ "type": "refresh", "session": 1, "bundle": MISSING }),
        json!({ "type": "refresh", "session": 1, "refresh": 1_u64 << 53, "bundle": MISSING }),
        json!({ "type": "refresh", "session": 1, "refresh": 1, "bundle": [MISSING] }),
    ] {
        dev.send(&line.to_string());
    }
    dev.refresh(1, 1, "'served'");
    assert_eq!(dev.answer(1)["result"], "served");
    let output = dev.quit();
    assert_eq!(told(&output), [ended(1, "done: served")]);
    let diagnostics = output.iter().filter(|line| {
        line["type"] == "diagnostic"
            && line["text"]
                .as_str()
                .is_some_and(|text| text.starts_with("an input line was ignored: "))
    });
    assert_eq!(diagnostics.count(), 3, "{output:?}");
    Ok(())
}
