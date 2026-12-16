//! A whole `--dev` process in this one: its threads and its streams, with the headless
//! renderer, and what ends it recorded instead of ending the tests.
use super::*;
use crate::modules::ModuleVersions;
use crate::tests::{
    ImageTestDirectory,
    stage::{HELLO, WATCHDOG},
};
use std::{
    cell::RefCell,
    io::PipeWriter,
    rc::Rc,
    sync::{Mutex, mpsc},
    thread::JoinHandle,
};

mod notice;
mod refresh;
mod reload;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BYE: &str = r#"{"type":"bye","code":0}"#;

/// A process, its pipes and its main thread, which is the test's.
struct Dev {
    native: dekto_gpui::headless::Sessions,
    /// Told when the main thread may have something to do, or the CLI has.
    nudged: mpsc::Receiver<()>,
    /// `None` once the CLI closed it.
    input: Option<PipeWriter>,
    /// The lines the CLI has read.
    lines: Arc<Mutex<Vec<String>>>,
    /// Ends at the end of the process's output.
    reader: Option<JoinHandle<()>>,
    exits: Rc<RefCell<Vec<Outcome>>>,
    directory: ImageTestDirectory,
}

impl Dev {
    fn start() -> Result<Self, Box<dyn std::error::Error>> {
        Self::read_up_to(usize::MAX)
    }

    /// A process whose CLI closes its output after `most` lines.
    fn read_up_to(most: usize) -> Result<Self, Box<dyn std::error::Error>> {
        Self::naming(most, ModuleVersions::default())
    }

    /// A process that opens `window`.
    fn with_window(window: dekto_gpui::Options) -> Result<Self, Box<dyn std::error::Error>> {
        Self::opening(usize::MAX, ModuleVersions::default(), window)
    }

    /// A process whose `hello` names `modules`, and whose CLI closes its output after
    /// `most` lines.
    fn naming(most: usize, modules: ModuleVersions) -> Result<Self, Box<dyn std::error::Error>> {
        Self::opening(most, modules, dekto_gpui::Options::default())
    }

    fn opening(
        most: usize,
        modules: ModuleVersions,
        window: dekto_gpui::Options,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (nudge, nudged) = mpsc::sync_channel(1);
        let wake = move || {
            let _ = nudge.try_send(());
        };
        let (stdin, input) = std::io::pipe()?;
        let (output, stdout) = std::io::pipe()?;
        let Process { lines, host } =
            Process::start(BufReader::new(stdin), stdout, window, modules, wake.clone())?;
        let mut settings = host.settings();
        let engine_wake = wake.clone();
        settings.spawn = Rc::new(move |options, sink| {
            let wake = engine_wake.clone();
            dekto_js::spawn(options, move |output| {
                sink(output);
                wake();
            })
        });
        let exits = Rc::new(RefCell::new(Vec::new()));
        let exited = exits.clone();
        let wiring = host.wiring(
            settings,
            ends(lines, move |outcome| exited.borrow_mut().push(outcome)),
        );
        let read = Arc::new(Mutex::new(Vec::new()));
        let reading = read.clone();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(output).lines().take(most) {
                reading.lock().unwrap().push(line.expect("a UTF-8 line"));
                wake();
            }
        });
        Ok(Self {
            native: dekto_gpui::headless::Sessions::run(
                wiring.window,
                wiring.first,
                wiring.hooks,
                wiring.source,
            )?,
            nudged,
            input: Some(input),
            lines: read,
            reader: Some(reader),
            exits,
            directory: ImageTestDirectory::new()?,
        })
    }

    fn send(&mut self, line: &str) {
        let input = self.input.as_mut().expect("the input is open");
        writeln!(input, "{line}").expect("the process reads");
    }

    /// Asks for a session of `source`.
    fn load(&mut self, session: u64, source: &str) {
        let bundle = self.directory.0.join(format!("app.{session}.js"));
        std::fs::write(&bundle, format!("{HELLO}{source}")).expect("a writable directory");
        self.send(
            &serde_json::json!({ "type": "load", "session": session, "bundle": bundle })
                .to_string(),
        );
    }

    /// Gives the main thread turns until `done`.
    fn until(&mut self, done: impl Fn(&Self) -> bool) {
        loop {
            self.native.settle();
            if done(self) {
                return;
            }
            self.nudged
                .recv_timeout(WATCHDOG)
                .expect("something happens");
        }
    }

    fn until_read(&mut self, text: &str) {
        self.until(|dev| {
            let lines = dev.lines.lock().unwrap();
            lines.iter().any(|line| line.contains(text))
        });
    }

    /// Waits until the app has quit, and returns what it exited with.
    fn quits(&mut self) -> Vec<Outcome> {
        self.until(|dev| dev.native.stopped());
        self.exits.borrow().clone()
    }

    /// Waits for the end of the output, and returns all of it.
    fn output(&mut self) -> Vec<String> {
        let reader = self.reader.take().expect("the output is read once");
        reader.join().expect("the reader does not panic");
        std::mem::take(&mut *self.lines.lock().unwrap())
    }
}

#[test]
fn hello_is_the_first_line_and_window_the_next() -> TestResult {
    let mut dev = Dev::start()?;
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    let hello = serde_json::json!({
        "type": "hello",
        "line_protocol": 1,
        "runner": env!("CARGO_PKG_VERSION"),
        "protocol": dekto_core::PROTOCOL_VERSION,
        "host_interface": dekto_js::HOST_INTERFACE_VERSION,
        "modules": {},
        "refresh": 1,
        "notice": 1,
    });
    let output = dev.output();
    let first: serde_json::Value = serde_json::from_str(&output[0])?;
    assert_eq!(first, hello);
    assert_eq!(output[1..], [r#"{"type":"window"}"#, BYE]);
    Ok(())
}

#[test]
fn hello_names_the_native_modules_in_registration_order() -> TestResult {
    let modules = ModuleVersions::listing(&[("zeta", 2), ("alpha", 1)]);
    let mut dev = Dev::naming(usize::MAX, modules)?;
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    let output = dev.output();
    assert!(
        output[0].contains(r#""modules":{"zeta":2,"alpha":1}"#),
        "{}",
        output[0]
    );
    Ok(())
}

#[test]
fn engines_get_the_development_heap() -> TestResult {
    let window = dekto_gpui::Options::default();
    let process = Process::start(
        std::io::empty(),
        std::io::sink(),
        window,
        ModuleVersions::default(),
        || {},
    )?;
    let settings = process.host.settings();
    assert_eq!(settings.limits.memory_bytes, 256 * 1024 * 1024);
    assert_eq!(settings.scope, crate::session::Scope::Replaceable);
    Ok(())
}

#[test]
fn engines_take_refresh_scripts() -> TestResult {
    let process = Process::start(
        std::io::empty(),
        std::io::sink(),
        dekto_gpui::Options::default(),
        ModuleVersions::default(),
        || {},
    )?;
    assert!(process.host.settings().refreshes.is_on());
    Ok(())
}

#[test]
fn every_orderly_end_says_bye_once_and_last() -> TestResult {
    let ends: [fn(&mut Dev); 3] = [
        |dev| dev.send(r#"{"type":"quit"}"#),
        |dev| dev.input = None,
        |dev| dev.native.close_window(),
    ];
    for end in ends {
        let mut dev = Dev::start()?;
        dev.load(1, "setInterval(()=>console.log('tick'));");
        // Its engine would go on reporting.
        dev.until_read("tick");
        end(&mut dev);
        assert_eq!(dev.quits(), [Outcome::Success]);
        let output = dev.output();
        assert_eq!(output.last().map(String::as_str), Some(BYE));
        let byes = output.iter().filter(|line| line.contains("bye")).count();
        assert_eq!(byes, 1);
    }
    Ok(())
}

#[test]
fn a_cli_that_closes_its_end_of_the_output_ends_the_process() -> TestResult {
    let mut dev = Dev::read_up_to(1)?;
    dev.load(1, "setInterval(()=>console.log('unread'));");
    // Its input stays open: the write that fails is what ends it.
    assert_eq!(dev.quits(), [Outcome::Success]);
    assert_eq!(dev.output().len(), 1);
    Ok(())
}

#[test]
fn a_process_that_could_not_run_says_no_bye() -> TestResult {
    let lines = Lines::new();
    lines.keep(Message::Window);
    let writing = lines.clone();
    let writer = std::thread::spawn(move || {
        let mut output = Vec::new();
        writing.write_to(&mut output).map(|()| output)
    });
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let ended = outcomes.clone();
    ends(lines, move |outcome| ended.borrow_mut().push(outcome))(Outcome::Failed);
    assert_eq!(*outcomes.borrow(), [Outcome::Failed]);
    // What was reported before is still written.
    let output = writer.join().expect("the writer does not panic")?;
    assert_eq!(output, b"{\"type\":\"window\"}\n");
    Ok(())
}

#[test]
fn a_line_that_asks_for_nothing_is_a_diagnostic_and_the_next_is_served() -> TestResult {
    let mut dev = Dev::start()?;
    dev.load(3, "");
    dev.until_read("loaded");
    dev.load(3, "");
    dev.send("nonsense");
    dev.load(4, "");
    dev.until_read(r#""loaded","session":4"#);
    dev.send(r#"{"type":"quit"}"#);
    assert_eq!(dev.quits(), [Outcome::Success]);
    let output = dev.output();
    for problem in [
        "an input line was ignored: session 3 is not greater than 3, the last one",
        "an input line was ignored: it is not a JSON object",
    ] {
        let line = serde_json::json!({ "type": "diagnostic", "text": problem }).to_string();
        let diagnostics = output.iter().filter(|found| {
            serde_json::from_str::<serde_json::Value>(found).ok()
                == serde_json::from_str(&line).ok()
        });
        assert_eq!(diagnostics.count(), 1, "{problem}");
    }
    let started = output.iter().filter(|line| line.contains("started"));
    assert_eq!(started.count(), 2);
    Ok(())
}
