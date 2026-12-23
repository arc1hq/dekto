//! `--dev` as a child process over real pipes, with real engines and the headless renderer:
//! `dekto-runner-headless` is `dekto-runner --dev` without its window. Every wait is for a
//! line or for the end of a stream.
#![cfg(unix)]
#![cfg(test)]
use serde_json::{Value as Json, json};
use std::{
    error::Error,
    io::{BufRead, BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, ExitStatus, Stdio},
    sync::mpsc,
    time::Duration,
};
use support::Directory;

mod support;

type TestResult = Result<(), Box<dyn Error>>;

/// Hang guard only: a correct run receives each signal without waiting on time.
const WATCHDOG: Duration = Duration::from_secs(120);

/// Acknowledges the protocol; every script starts with it.
const HELLO: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

const EMPTY_COMMIT: &str = "__dekto.commit({version:__dekto.startup.version,ops:[]});";

/// The CLI's side of one runner process.
struct Runner {
    child: Child,
    /// `None` once closed.
    stdin: Option<ChildStdin>,
    /// `Some` until the CLI starts to read it.
    stdout: Option<ChildStdout>,
    lines: mpsc::Receiver<Json>,
    printed: mpsc::Sender<Json>,
    errors: mpsc::Receiver<String>,
    /// Every line read so far.
    seen: Vec<Json>,
    directory: Directory,
}

impl Runner {
    /// A process whose stdout nobody reads yet.
    fn unread(arguments: &[&str]) -> Result<Self, Box<dyn Error>> {
        Self::unread_with(arguments, &[], None)
    }

    /// A process whose stdout nobody reads yet, started with `arguments` before `--dev`,
    /// `flags` after it and, when given, `home` as `HOME`.
    fn unread_with(
        arguments: &[&str],
        flags: &[&str],
        home: Option<&Path>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dekto-runner-headless"));
        command.args(arguments).arg("--dev").args(flags);
        if let Some(home) = home {
            command.env("HOME", home);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (printed, errors) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = printed.send(line);
            }
        });
        let (printed, lines) = mpsc::channel();
        Ok(Self {
            stdin: child.stdin.take(),
            stdout: child.stdout.take(),
            child,
            lines,
            printed,
            errors,
            seen: Vec::new(),
            directory: Directory::new()?,
        })
    }

    fn start(arguments: &[&str]) -> Result<Self, Box<dyn Error>> {
        let mut runner = Self::unread(arguments)?;
        runner.read();
        Ok(runner)
    }

    /// `--dev --app` [`APP`], with `home` as `HOME`.
    fn app(home: &Directory) -> Result<Self, Box<dyn Error>> {
        let mut runner = Self::unread_with(&[], &["--app", APP], Some(&home.0))?;
        runner.read();
        Ok(runner)
    }

    /// Reads stdout from now on, where every line must be one JSON object.
    fn read(&mut self) {
        let stdout = self.stdout.take().expect("stdout is read once");
        let (nobody, _) = mpsc::channel();
        let printed = std::mem::replace(&mut self.printed, nobody);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let line = line.expect("a UTF-8 line");
                let line: Json = serde_json::from_str(&line).expect("a JSON line");
                assert!(line.is_object(), "{line}");
                let _ = printed.send(line);
            }
        });
    }

    fn send_bytes(&mut self, line: &[u8]) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        stdin.write_all(line).expect("the process reads");
        stdin.write_all(b"\n").expect("the process reads");
    }

    fn send(&mut self, line: &Json) {
        self.send_bytes(line.to_string().as_bytes());
    }

    fn request(&mut self, session: u64, bundle: &Path) {
        self.send(&json!({ "type": "load", "session": session, "bundle": bundle }));
    }

    fn write(&self, session: u64, source: impl AsRef<[u8]>) -> PathBuf {
        let bundle = self.directory.0.join(format!("app.{session}.js"));
        std::fs::write(&bundle, source).expect("a writable directory");
        bundle
    }

    /// Asks for a session of `source`, after [`HELLO`].
    fn load(&mut self, session: u64, source: &str) {
        let bundle = self.write(session, format!("{HELLO}{source}"));
        self.request(session, &bundle);
    }

    /// The next line; `None` at the end of stdout.
    fn next(&mut self) -> Option<Json> {
        match self.lines.recv_timeout(WATCHDOG) {
            Ok(line) => {
                self.seen.push(line.clone());
                Some(line)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("no line came: {:?}", self.tail()),
        }
    }

    fn tail(&self) -> &[Json] {
        &self.seen[self.seen.len().saturating_sub(20)..]
    }

    /// Waits for a line of `kind`, of `session` if it names one.
    fn wait(&mut self, kind: &str, session: u64) -> Json {
        loop {
            let Some(line) = self.next() else {
                panic!("{kind} of {session} never came: {:?}", self.tail())
            };
            if line["type"] == kind && line.get("session").is_none_or(|of| *of == session) {
                return line;
            }
        }
    }

    /// Waits for a console line of `session`.
    fn console(&mut self, session: u64, text: &str) {
        while self.wait("console", session)["text"] != text {}
    }

    /// The text of the next console line of `session`.
    fn logged(&mut self, session: u64) -> String {
        let line = self.wait("console", session);
        line["text"].as_str().expect("a text").to_owned()
    }

    /// Asks the process to quit, and returns every line it then printed on stderr.
    fn quit_printing(&mut self) -> Vec<String> {
        self.send(&json!({ "type": "quit" }));
        std::iter::from_fn(|| self.error_line()).collect()
    }

    fn diagnostic(&mut self) -> String {
        let line = self.wait("diagnostic", 0);
        line["text"].as_str().expect("a text").to_owned()
    }

    /// Waits until `count` scripts have completed, without reading stdout.
    fn loaded_unread(&self, count: usize) {
        for _ in 0..count {
            while self.error_line().expect("the process runs") != "loaded" {}
        }
    }

    /// The next line of stderr; `None` at its end, which is the process's.
    fn error_line(&self) -> Option<String> {
        match self.errors.recv_timeout(WATCHDOG) {
            Ok(line) => Some(line),
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("the process did nothing"),
        }
    }

    /// Waits for the end of the process, reading what it still prints.
    fn exit(&mut self) -> ExitStatus {
        while self.error_line().is_some() {}
        while self.stdout.is_none() && self.next().is_some() {}
        self.child.wait().expect("a child")
    }

    /// Asks the process to quit and checks that it does so in order.
    fn quit(mut self) -> Vec<Json> {
        self.send(&json!({ "type": "quit" }));
        self.ended()
    }

    /// Checks that the process ends in order, and returns every line it wrote.
    fn ended(mut self) -> Vec<Json> {
        assert_eq!(self.exit().code(), Some(0), "{:?}", self.tail());
        assert_eq!(self.seen.last(), Some(&json!({ "type": "bye", "code": 0 })));
        assert_eq!(self.seen[0]["type"], "hello");
        std::mem::take(&mut self.seen)
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        // It may be in an endless loop, and starts no process of its own.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The types of `lines` about `session`, without its console lines.
fn types(lines: &[Json], session: u64) -> Vec<&str> {
    lines
        .iter()
        .filter(|line| line["session"] == session && line["type"] != "console")
        .filter_map(|line| line["type"].as_str())
        .collect()
}

/// A named pipe at `name`, which opening for reading waits on until someone writes.
fn pipe(directory: &Directory, name: &str) -> Result<PathBuf, Box<dyn Error>> {
    let path = directory.0.join(name);
    if !Command::new("mkfifo").arg(&path).status()?.success() {
        return Err("mkfifo failed".into());
    }
    Ok(path)
}

#[test]
fn a_session_loads_and_another_replaces_it() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, &format!("console.log('one');{EMPTY_COMMIT}"));
    runner.wait("applied", 1);
    runner.load(2, "console.warn('two');");
    runner.wait("loaded", 2);
    let lines = runner.quit();
    assert_eq!(lines[1], json!({ "type": "window" }));
    let mut first = types(&lines, 1);
    // The batch is applied on another thread than the script's end is reported on.
    first.sort_unstable();
    assert_eq!(first, ["applied", "loaded", "started"]);
    assert_eq!(types(&lines, 2), ["started", "loaded"]);
    for (session, level, text) in [(1, "log", "one"), (2, "warn", "two")] {
        let line = json!({ "type": "console", "session": session, "level": level, "text": text });
        assert!(lines.contains(&line), "{line}");
    }
    let replaced = lines
        .iter()
        .position(|line| line["type"] == "started" && line["session"] == 2)
        .expect("session 2 started");
    assert!(lines[replaced..].iter().all(|line| line["session"] != 1));
    Ok(())
}

#[test]
fn only_the_newest_unserved_load_is_served() -> TestResult {
    let mut runner = Runner::start(&[])?;
    let slow = pipe(&runner.directory, "slow.js")?;
    runner.request(1, &slow);
    // Opened only once the process has opened it too, and it reads until this one is
    // closed: the loads after it are certainly not served yet.
    let (opened, writers) = mpsc::channel();
    let name = slow.clone();
    std::thread::spawn(move || {
        let _ = opened.send(std::fs::OpenOptions::new().write(true).open(name));
    });
    let mut writer = writers.recv_timeout(WATCHDOG)??;
    for session in 2..=4 {
        runner.load(session, "console.log('loaded');");
    }
    // The loads before this line have been received.
    runner.send_bytes(b"marker");
    runner.diagnostic();
    writer.write_all(HELLO.as_bytes())?;
    drop(writer);
    runner.wait("loaded", 4);
    let lines = runner.quit();
    for session in 2..=3 {
        assert_eq!(types(&lines, session), Vec::<&str>::new());
    }
    assert_eq!(types(&lines, 4), ["started", "loaded"]);
    Ok(())
}

#[test]
fn a_bundle_that_cannot_be_read_leaves_the_running_session_alone() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, "let n=0;setInterval(()=>console.log('tick '+n++),1);");
    runner.console(1, "tick 0");
    let huge = runner.directory.0.join("huge.js");
    std::fs::File::create(&huge)?.set_len(33 * 1024 * 1024)?;
    let binary = runner.write(90, [0xff]);
    let directory = runner.directory.0.clone();
    let missing = directory.join("missing.js");
    for (session, bundle, message) in [
        (2, missing, "could not read bundle: No such file"),
        (3, directory, "could not read bundle: "),
        (4, huge, "bundle exceeds 32 MiB"),
        (5, binary.clone(), "bundle is not UTF-8: "),
    ] {
        runner.request(session, &bundle);
        let line = runner.wait("load_failed", session);
        let text = line["message"].as_str().ok_or("no message")?;
        assert!(text.starts_with(message), "{text}");
    }
    let good = runner.write(6, HELLO);
    runner.send(&json!({ "type": "load", "session": 6, "bundle": good, "assets": binary }));
    runner.wait("load_failed", 6);
    // Still ticking, as the same session.
    runner.wait("console", 1);
    let lines = runner.quit();
    let started: Vec<_> = lines
        .iter()
        .filter(|line| line["type"] == "started")
        .collect();
    assert_eq!(started, [&json!({ "type": "started", "session": 1 })]);
    Ok(())
}

#[test]
fn a_bundle_that_never_ends_is_replaced() -> TestResult {
    let mut runner = Runner::start(&[])?;
    // Each bundle commits before it spins, and the test waits for its `applied`, a line
    // the runner never drops. Two of them flood the command with console and exception
    // lines, which may be dropped while the test reads slowly, and a console line of the
    // next session can be dropped with them.
    let endless = [
        "for(;;){}",
        "for(;;)console.log('spinning');",
        "for(;;){try{for(;;){}}catch{}}",
        &format!("for(;;){{{EMPTY_COMMIT}}}"),
        "const next=()=>Promise.resolve().then(next);next();",
        "setInterval(()=>{throw Error('again')});",
    ];
    let mut session = 0;
    for source in endless {
        session += 1;
        runner.load(session, &format!("{EMPTY_COMMIT}{source}"));
        runner.wait("applied", session);
    }
    // A session after them still runs to its end.
    session += 1;
    runner.load(session, "");
    runner.wait("loaded", session);
    runner.quit();
    Ok(())
}

#[test]
fn a_spinning_bundle_does_not_delay_the_end() -> TestResult {
    for close in [true, false] {
        let mut runner = Runner::start(&[])?;
        runner.load(1, "console.log('spinning');for(;;){}");
        runner.console(1, "spinning");
        if close {
            runner.stdin = None;
            runner.ended();
        } else {
            runner.quit();
        }
    }
    Ok(())
}

#[test]
fn lines_that_ask_for_nothing_are_diagnostics() -> TestResult {
    let mut runner = Runner::start(&[])?;
    let deep = format!("{{\"type\":{}{}}}", "[".repeat(30_000), "]".repeat(30_000));
    let oversized = format!("{{\"type\":\"quit\",\"x\":\"{}\"}}", "x".repeat(65_536));
    let cases: [(&[u8], &str); 8] = [
        (b"", "it is not a JSON object"),
        (b"{\"type\":\"quit\"", "EOF while parsing"),
        (b"[\"quit\"]", "it is not a JSON object"),
        (b"{\"type\":\"restart\"}", "unknown type \"restart\""),
        (
            b"{\"type\":\"load\",\"session\":0,\"bundle\":\"a\"}",
            "nonzero",
        ),
        (b"{\"type\":\"quit\xff\"}", "invalid utf-8"),
        (deep.as_bytes(), "invalid type: sequence"),
        (oversized.as_bytes(), "it is over 65536 bytes"),
    ];
    for (line, problem) in cases {
        runner.send_bytes(line);
        let text = runner.diagnostic();
        assert!(text.starts_with("an input line was ignored: "), "{text}");
        assert!(text.contains(problem), "{text}");
    }
    runner.load(1, "console.log('still served');");
    runner.console(1, "still served");
    runner.load(1, "");
    assert!(runner.diagnostic().contains("not greater than 1"));
    runner.quit();
    Ok(())
}

#[test]
fn a_cli_that_does_not_read_delays_nothing_and_is_told_what_it_missed() -> TestResult {
    const LOGGED: u64 = 1_000_000;
    let mut runner = Runner::unread(&[])?;
    runner.load(
        1,
        &format!(
            "{EMPTY_COMMIT}for(let i=0;i<{LOGGED};i++)console.log(String(i));throw Error('last')"
        ),
    );
    // The bundle has run to its end, and a newer one has replaced it.
    runner.loaded_unread(1);
    runner.load(2, "console.log('second');");
    runner.loaded_unread(1);
    runner.read();
    runner.send(&json!({ "type": "quit" }));
    let lines = runner.ended();
    assert_eq!(types(&lines, 2), ["started", "loaded"]);
    let mut first = types(&lines, 1);
    first.sort_unstable();
    assert_eq!(first, ["applied", "exception", "loaded", "started"]);
    let written: Vec<u64> = lines
        .iter()
        .filter(|line| line["type"] == "console" && line["session"] == 1)
        .map(|line| line["text"].as_str().and_then(|text| text.parse().ok()))
        .map(|index| index.expect("a number"))
        .collect();
    assert!(written.is_sorted());
    assert_eq!(written[0], 0);
    let dropped: u64 = lines
        .iter()
        .filter(|line| line["type"] == "diagnostic")
        .filter_map(|line| {
            line["text"]
                .as_str()?
                .split_once(" line")?
                .0
                .parse::<u64>()
                .ok()
        })
        .sum();
    let second = lines
        .iter()
        .filter(|line| line["type"] == "console" && line["session"] == 2)
        .count() as u64;
    // The second session's one line may have been dropped too.
    assert_eq!(written.len() as u64 + second + dropped, LOGGED + 1);
    assert!(dropped > LOGGED / 2, "{dropped}");
    Ok(())
}

#[test]
fn a_cli_that_never_reads_can_still_end_the_process() -> TestResult {
    for close in [true, false] {
        let mut runner = Runner::unread(&[])?;
        runner.load(1, "for(let i=0;i<10000;i++)console.log('x'.repeat(100));");
        runner.loaded_unread(1);
        if close {
            runner.stdin = None;
        } else {
            runner.send(&json!({ "type": "quit" }));
        }
        assert_eq!(runner.exit().code(), Some(0));
    }
    Ok(())
}

#[test]
fn a_cli_that_closes_stdout_ends_the_process_without_a_signal() -> TestResult {
    let mut runner = Runner::unread(&[])?;
    let mut hello = [0; 1];
    let mut stdout = runner.stdout.take().ok_or("no stdout")?;
    stdout.read_exact(&mut hello)?;
    // Written while stdout is open, no write of the process can have failed, so it still runs
    // and this write succeeds. Written after the close, it raced the exit at the first failed
    // write (the `window` line can be that one) and could meet a closed pipe. After the close,
    // the next line the process writes fails: `window` or one of the session's logs.
    runner.load(1, "setInterval(()=>console.log('unread'),1);");
    drop(stdout);
    // Nothing reads the lines channel either.
    runner.printed = mpsc::channel().0;
    let status = runner.exit();
    assert_eq!(status.code(), Some(0), "{status}");
    Ok(())
}

#[test]
fn the_end_of_stdin_during_a_load_ends_the_process() -> TestResult {
    let mut runner = Runner::start(&[])?;
    // Opening it to read never ends: nobody opens it to write.
    let endless = pipe(&runner.directory, "endless.js")?;
    runner.request(1, &endless);
    runner.send_bytes(b"marker");
    runner.diagnostic();
    runner.stdin = None;
    let lines = runner.ended();
    assert_eq!(types(&lines, 1), Vec::<&str>::new());
    Ok(())
}

#[test]
fn an_unfinished_last_line_asks_for_nothing() -> TestResult {
    let mut runner = Runner::start(&[])?;
    let bundle = runner.write(1, HELLO);
    let line = json!({ "type": "load", "session": 1, "bundle": bundle }).to_string();
    let mut stdin = runner.stdin.take().ok_or("no stdin")?;
    stdin.write_all(line.as_bytes())?;
    drop(stdin);
    let lines = runner.ended();
    assert_eq!(lines.len(), 3, "{lines:?}");
    Ok(())
}

#[test]
fn every_reason_to_stop_says_what_it_is() -> TestResult {
    let mut runner = Runner::start(&["--heap-bytes", "16777216"])?;
    let commit =
        |ops: &str| format!("__dekto.commit({{version:__dekto.startup.version,ops:[{ops}]}});");
    let scripts = [
        (
            commit("{op:'append',parent:0,child:'x'}"),
            "decode",
            "ops[0].child: expected number",
        ),
        (
            commit("{op:'append',parent:0,child:65536}"),
            "apply",
            "65536",
        ),
        // What `dekto dev` shows as the reason: the count, never the array budget.
        (
            format!(
                "__dekto.commit({{version:__dekto.startup.version,ops:new Array({})}});",
                dekto_core::MAX_OPS + 1
            ),
            "decode",
            "one commit needs 100001 native operations; native takes 100000. Use a windowed List",
        ),
        (
            "const hog=[];for(;;)hog.push({});".to_owned(),
            "out_of_memory",
            "the limit is 16 MiB",
        ),
    ];
    let mut session = 0;
    for (source, reason, detail) in scripts {
        session += 1;
        runner.load(session, &source);
        let line = runner.wait("stopped", session);
        assert_eq!(line["reason"], reason);
        let text = line["detail"].as_str().ok_or("no detail")?;
        assert!(text.contains(detail), "{text}");
        assert!(!text.contains("array entries"), "{text}");
    }
    let old = runner.write(9, "__dekto.acknowledge({version:1});");
    runner.request(9, &old);
    let line = runner.wait("stopped", 9);
    assert_eq!(line["reason"], "version");
    let protocol = dekto_core::PROTOCOL_VERSION;
    assert_eq!(
        line["detail"],
        format!("the bundle speaks protocol 1, the runner protocol {protocol}")
    );
    // The window is as good as before.
    runner.load(10, EMPTY_COMMIT);
    runner.wait("applied", 10);
    let lines = runner.quit();
    for session in [1, 2, 3, 4, 9] {
        let stops = types(&lines, session);
        let stops = stops.iter().filter(|kind| **kind == "stopped");
        assert_eq!(stops.count(), 1, "session {session}");
    }
    Ok(())
}

/// A session's app fonts come from the `assets` its load names (FONTS-1): JS is told the
/// families declared there, a Text in one of them applies, a face that did not load is a
/// `fonts:` diagnostic and its family still declared, and a reload without those assets
/// declares none, so the same commit fails to decode.
#[test]
fn a_session_declares_the_font_families_in_the_assets_its_load_names() -> TestResult {
    let mut runner = Runner::start(&[])?;
    let assets = runner.directory.0.join("assets");
    let fonts = assets.join("fonts");
    std::fs::create_dir_all(fonts.join("Inter"))?;
    std::fs::create_dir_all(fonts.join("Broken"))?;
    std::fs::write(
        fonts.join("Inter/Inter-Regular.ttf"),
        include_bytes!("../../../fixtures/fonts/Inter-Regular.ttf"),
    )?;
    std::fs::write(fonts.join("Broken/x.ttf"), b"not a font")?;
    let source = format!(
        "{HELLO}console.log(JSON.stringify(__dekto.startup.fonts));__dekto.commit({{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{text:{{style:{{font_family:'Inter'}}}}}}}},{{op:'append',parent:0,child:65536}}]}});"
    );
    let bundle = runner.write(1, &source);
    runner.send(&json!({ "type": "load", "session": 1, "bundle": bundle, "assets": assets }));
    assert_eq!(runner.logged(1), r#"["Broken","Inter"]"#);
    runner.wait("applied", 1);
    let bundle = runner.write(2, &source);
    runner.request(2, &bundle);
    assert_eq!(runner.logged(2), "[]");
    let line = runner.wait("stopped", 2);
    assert_eq!(line["reason"], "decode");
    let detail = line["detail"].as_str().ok_or("no detail")?;
    assert!(detail.contains("font_family: unknown variant"), "{detail}");
    let lines = runner.quit();
    for text in [
        "fonts: Broken/x.ttf: not a single TrueType or OpenType font",
        "fonts: Broken: no face loaded, so its text uses the system font",
    ] {
        let line = json!({ "type": "diagnostic", "text": text });
        assert_eq!(
            lines.iter().filter(|seen| **seen == line).count(),
            1,
            "{line}"
        );
    }
    Ok(())
}

#[test]
fn an_engine_without_a_heap_stops() -> TestResult {
    let mut runner = Runner::start(&["--heap-bytes", "1024"])?;
    runner.load(1, "");
    let line = runner.wait("stopped", 1);
    assert_eq!(line["reason"], "engine");
    let exception = runner
        .seen
        .iter()
        .find(|line| line["type"] == "exception")
        .ok_or("the failure is also an exception")?;
    assert_eq!(line["detail"], exception["message"]);
    assert_ne!(line["detail"], "");
    runner.quit();
    Ok(())
}

#[test]
fn an_exception_carries_its_name_its_stack_and_whether_it_was_a_rejection() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, "\nthrow new TypeError('row 2');");
    let line = runner.wait("exception", 1);
    assert_eq!(line["message"], "TypeError: row 2");
    assert_eq!(line["rejection"], false);
    let bundle = runner.directory.0.join("app.1.js");
    let place = format!("{}:2:", bundle.display());
    let stack = line["stack"].as_str().ok_or("no stack")?;
    assert!(stack.contains(&place), "{stack}");
    assert!(line.get("truncated").is_none());
    runner.load(2, "Promise.reject('a string');");
    let line = runner.wait("exception", 2);
    assert_eq!(line["message"], "a string");
    assert_eq!(line["rejection"], true);
    runner.quit();
    Ok(())
}

#[test]
fn a_long_text_is_cut_on_a_code_point_s_boundary() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(
        1,
        "console.log('abc'+'😀'.repeat(20000));console.log('😀'.repeat(16384));throw Error('é'.repeat(70000));",
    );
    let long = runner.wait("console", 1);
    assert_eq!(long["truncated"], true);
    // Three bytes, then 16,383 times four: one more would pass 65,536.
    assert_eq!(long["text"], format!("abc{}", "😀".repeat(16_383)));
    let whole = runner.wait("console", 1);
    assert_eq!(whole["text"], "😀".repeat(16_384));
    assert!(whole.get("truncated").is_none());
    let thrown = runner.wait("exception", 1);
    assert_eq!(thrown["truncated"], true);
    let message = thrown["message"].as_str().ok_or("no message")?;
    assert_eq!(message, format!("Error: {}", "é".repeat(32_764)));
    runner.quit();
    Ok(())
}

#[test]
fn what_the_process_prints_itself_goes_to_stderr() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, "");
    runner.wait("loaded", 1);
    // It prints this to its stdout; `Runner::read` refuses a line that is not JSON.
    runner.loaded_unread(1);
    runner.quit();
    Ok(())
}

#[test]
fn the_end_of_stdin_before_anything_else_is_an_orderly_quit() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.stdin = None;
    let lines = runner.ended();
    assert!(lines.len() <= 3, "{lines:?}");
    Ok(())
}

#[test]
fn the_shipped_binary_has_no_window_less_mode() -> TestResult {
    let output = Command::new(env!("CARGO_BIN_EXE_dekto-runner"))
        .args(["--heap-bytes", "1024", "--dev"])
        .output()?;
    assert_eq!(output.status.code(), Some(2));
    Ok(())
}

/// The command's lines are for `--dev` only. A file as the process's input shares its offset
/// with the test, so it tells whether the process has read any of it.
#[test]
fn a_plain_run_reads_nothing_of_its_input() -> TestResult {
    let directory = Directory::new()?;
    let path = directory.0.join("lines");
    let line = json!({ "type": "refresh", "session": 1, "refresh": 1, "bundle": "/refresh.js" });
    std::fs::write(&path, format!("{line}\n"))?;
    let read = |executable: &str, argument: &str| -> Result<_, Box<dyn Error>> {
        let mut input = std::fs::File::open(&path)?;
        let output = Command::new(executable)
            .arg(argument)
            .stdin(input.try_clone()?)
            .output()?;
        Ok((input.stream_position()?, output))
    };
    let runner = env!("CARGO_BIN_EXE_dekto-runner");
    let (offset, output) = read(runner, "/nonexistent/bundle.js")?;
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(offset, 0);
    assert_eq!(String::from_utf8(output.stdout)?, "");
    let (offset, output) = read(env!("CARGO_BIN_EXE_dekto-runner-headless"), "--dev")?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(offset, std::fs::metadata(&path)?.len());
    let output = String::from_utf8(output.stdout)?;
    // No session has the window, unless the end of the input ends the app before that is seen.
    let answer = r#"{"type":"refresh_failed","session":1,"refresh":1,"reason":""#;
    let reasons: Vec<_> = output
        .lines()
        .filter_map(|line| line.strip_prefix(answer)?.split('"').next())
        .collect();
    assert!(matches!(*reasons, ["not_running" | "stopped"]), "{output}");
    Ok(())
}

/// The app id the storage tests run as.
const APP: &str = "dev.dekto.test.storage";

/// Stores `"one"` under `k`, then logs `set`.
const SET: &str = "__dekto.storage({op:'set',keys:['k'],values:['one']});console.log('set');";

/// Logs `got <the value of k as a JSON array> <whether storage is persistent>`.
const REPORT: &str = "console.log('got '+JSON.stringify(__dekto.storage({op:'get',keys:['k']}))
    +' '+__dekto.storage({op:'persistent'}));";

/// What a run without a directory for the app's data says on stderr.
const MEMORY_ONLY: &str = "[storage] changes last only as long as this process:";

/// [`APP`]'s own directory under `home`.
fn app_directory(home: &Directory) -> PathBuf {
    home.0.join("Library/Application Support").join(APP)
}

/// The lines of `printed` that storage printed.
fn storage_lines(printed: &[String]) -> Vec<&str> {
    printed
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("[storage]"))
        .collect()
}

#[test]
fn a_reload_keeps_the_stored_data() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, SET);
    assert_eq!(runner.logged(1), "set");
    runner.load(2, REPORT);
    assert_eq!(runner.logged(2), r#"got ["one"] false"#);
    runner.quit();
    Ok(())
}

#[test]
fn without_an_app_id_storage_is_memory_only_and_says_why() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, REPORT);
    assert_eq!(runner.logged(1), "got [null] false");
    let printed = runner.quit_printing();
    assert_eq!(
        storage_lines(&printed),
        [format!(
            "{MEMORY_ONLY} the app has no app id; set \"dekto\".app in package.json, or start \
             the runner with --app <id>"
        )]
    );
    runner.ended();
    Ok(())
}

#[test]
fn with_an_app_id_the_data_outlives_the_process_in_storage_dev() -> TestResult {
    let home = Directory::new()?;
    let mut runner = Runner::app(&home)?;
    runner.load(1, SET);
    assert_eq!(runner.logged(1), "set");
    let printed = runner.quit_printing();
    assert_eq!(storage_lines(&printed), Vec::<&str>::new());
    runner.ended();
    let app = app_directory(&home);
    assert!(app.join("storage-dev/data").is_file());
    assert!(!app.join("storage").exists());
    let mut runner = Runner::app(&home)?;
    runner.load(1, REPORT);
    assert_eq!(runner.logged(1), r#"got ["one"] true"#);
    runner.quit();
    Ok(())
}

#[test]
fn a_second_process_reads_a_snapshot_and_keeps_its_changes_in_memory() -> TestResult {
    let home = Directory::new()?;
    let mut first = Runner::app(&home)?;
    first.load(1, SET);
    assert_eq!(first.logged(1), "set");
    first.quit();
    let data = app_directory(&home).join("storage-dev/data");
    let written = std::fs::read(&data)?;
    // Persistent, so this process holds the store's lock until it quits.
    let mut holder = Runner::app(&home)?;
    holder.load(1, REPORT);
    assert_eq!(holder.logged(1), r#"got ["one"] true"#);
    let mut second = Runner::app(&home)?;
    second.load(
        1,
        &format!("{REPORT}__dekto.storage({{op:'set',keys:['k'],values:['two']}});{REPORT}"),
    );
    assert_eq!(second.logged(1), r#"got ["one"] false"#);
    assert_eq!(second.logged(1), r#"got ["two"] false"#);
    let printed = second.quit_printing();
    assert_eq!(
        storage_lines(&printed),
        [format!(
            "{MEMORY_ONLY} another instance of the app is using its storage"
        )]
    );
    second.ended();
    assert_eq!(std::fs::read(&data)?, written);
    holder.quit();
    assert_eq!(std::fs::read(&data)?, written);
    let mut last = Runner::app(&home)?;
    last.load(1, REPORT);
    assert_eq!(last.logged(1), r#"got ["one"] true"#);
    last.quit();
    Ok(())
}

/// Makes every notification call at once and logs their answers in call order.
const NOTIFY: &str = "const ask=(request)=>__dekto.notifications(request)
    .then((value)=>'resolved '+value,(error)=>'code '+error.code);
  Promise.all([ask({op:'listen'}),ask({op:'get_permission'}),ask({op:'request_permission'}),
    ask({op:'post',title:'T'})]).then((answers)=>console.log(answers.join(', ')));";

/// What [`NOTIFY`] logs where notifications are unavailable.
const UNAVAILABLE: &str =
    "resolved undefined, resolved unavailable, code unavailable, code unavailable";

/// The bare runner is no `.app`, so the eligibility guard keeps it away from the system's
/// notification centre, whose use outside one aborts the process: it answers, says why
/// once for the whole process, and ends in order.
#[test]
fn outside_a_dot_app_notifications_are_unavailable_and_the_runner_says_why_once() -> TestResult {
    let mut runner = Runner::start(&[])?;
    runner.load(1, NOTIFY);
    assert_eq!(runner.logged(1), UNAVAILABLE);
    runner.load(2, NOTIFY);
    assert_eq!(runner.logged(2), UNAVAILABLE);
    let printed = runner.quit_printing();
    let said: Vec<&str> = printed
        .iter()
        .map(String::as_str)
        .filter(|line| line.starts_with("[notifications]"))
        .collect();
    assert_eq!(
        said,
        [
            "[notifications] notifications are unavailable: this runner is not inside a .app \
             with a bundle identifier; they work in a packaged app (dekto package), and under \
             dekto dev when package.json sets \"dekto\".app"
        ]
    );
    runner.ended();
    Ok(())
}
