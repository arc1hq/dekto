use super::*;
use dekto_core::PROTOCOL_VERSION;
use std::error::Error as StdError;

type TestResult = Result<(), Box<dyn StdError>>;

fn options(source: &str) -> Options {
    Options {
        source: source.into(),
        name: "test-bundle.js".into(),
        startup: Startup {
            version: dekto_core::PROTOCOL_VERSION,
            roots: vec![dekto_core::NodeId::new(0).unwrap()],
            environment: sample_environment(),
            fonts: dekto_core::FontFamilies::default(),
        },
        limits: Limits::default(),
        updates: crate::UpdateFeed::default(),
        modules: crate::NativeModules::default(),
        http: crate::NativeHttp::default(),
        sockets: crate::NativeSockets::default(),
        files: crate::NativeFiles::default(),
        storage: Options::memory_storage(),
        refresh: false,
        random: crate::web::random::system,
    }
}

fn evaluate(source: &str) -> Result<Vec<Output>, Box<dyn StdError>> {
    evaluate_options(options(source))
}

fn evaluate_options(options: Options) -> Result<Vec<Output>, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options, move |output| {
        let _ = sender.send(output);
    })?;
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv()?;
        let ready = matches!(output, Output::Ready);
        outputs.push(output);
        if ready {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    outputs.extend(receiver.try_iter());
    Ok(outputs)
}

enum Step {
    /// Posts by the event's delivery class, as `Handle::event` does.
    Post(Event),
    Apply(ApplyError),
    Wake,
    /// Asks for the collected heap, as `Handle::collected_heap` does.
    Heap(SyncSender<rquickjs::qjs::JSMemoryUsage>),
}

impl Step {
    fn apply(self, inbox: &transport::Inbox, sender: &SyncSender<Message>) -> TestResult {
        match self {
            Self::Post(event) => inbox.post(event, sender)?,
            Self::Apply(error) => sender.try_send(Message::Apply(error))?,
            Self::Wake => sender.try_send(Message::Wake)?,
            Self::Heap(reply) => sender.try_send(Message::Heap(reply))?,
        }
        Ok(())
    }
}

struct ManualClock {
    inbox: Arc<transport::Inbox>,
    sender: SyncSender<Message>,
    steps: RefCell<std::collections::VecDeque<Step>>,
    wakes: Cell<usize>,
    milliseconds: Cell<f64>,
    shutdown: Arc<AtomicBool>,
}

impl Clock for ManualClock {
    fn now(&self) -> f64 {
        self.milliseconds.get()
    }
    fn wait(&self, receiver: &Receiver<Message>, delay: Option<Duration>) -> Option<Message> {
        if let Some(step) = self.steps.borrow_mut().pop_front() {
            // This runs exactly after the runtime arms idle and before it receives.
            let result = step.apply(&self.inbox, &self.sender);
            assert!(result.is_ok(), "scripted step failed: {result:?}");
        }
        if let Ok(message) = receiver.try_recv() {
            if matches!(message, Message::Wake) {
                self.wakes.set(self.wakes.get() + 1);
            }
            return Some(message);
        }
        if let Some(delay) = delay {
            self.milliseconds
                .set(self.milliseconds.get() + delay.as_secs_f64() * 1000.0);
        } else {
            self.shutdown.store(true, Ordering::Release);
        }
        None
    }
}

fn manual(source: &str, messages: Vec<Step>) -> Result<Vec<Output>, Box<dyn StdError>> {
    Ok(manual_options(options(source), messages)?.0)
}

/// Runs the event loop on the test thread with a scripted clock until it idles, and
/// returns its outputs and the reason it stopped.
fn manual_options(
    options: Options,
    messages: Vec<Step>,
) -> Result<(Vec<Output>, StopReason), Box<dyn StdError>> {
    manual_inbox(options, transport::Inbox::new(1024), messages)
}

/// [`manual_options`] with the runtime's `inbox`, for a test that needs its update feed.
fn manual_inbox(
    options: Options,
    inbox: transport::Inbox,
    messages: Vec<Step>,
) -> Result<(Vec<Output>, StopReason), Box<dyn StdError>> {
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(inbox);
    for message in messages {
        message.apply(&inbox, &sender)?;
    }
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock: Rc<dyn Clock> = Rc::new(ManualClock {
        inbox: inbox.clone(),
        sender,
        steps: RefCell::default(),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown: shutdown.clone(),
    });
    let outputs = Rc::new(RefCell::new(Vec::new()));
    let collected = outputs.clone();
    let sink: Rc<dyn Fn(Output)> = Rc::new(move |output| collected.borrow_mut().push(output));
    let reason = run(
        options,
        &receiver,
        &shutdown,
        &sink,
        &clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    drop(sink);
    Ok((outputs.take(), reason))
}

/// A script that acknowledges the startup version and commits `batch`, a JS expression.
fn commit(batch: &str) -> String {
    format!("__dekto.acknowledge({{version:__dekto.startup.version}});__dekto.commit({batch});")
}

/// Like [`commit`], inside `try`: a throw logs `log`, JS arguments to `console.log` that
/// may name the thrown `error`.
fn try_commit(batch: &str, log: &str) -> String {
    format!(
        "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({batch})}}catch(error){{console.log({log})}}"
    )
}

/// A batch expression at the startup version holding `ops`, comma-separated op
/// expressions.
fn ops(ops: &str) -> String {
    format!("{{version:__dekto.startup.version,ops:[{ops}]}}")
}

/// The batches `outputs` holds, in order.
fn batches(outputs: &[Output]) -> Vec<&Batch> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .collect()
}

/// The one batch `outputs` holds, or an error naming what it held instead.
fn only_batch(outputs: &[Output]) -> Result<&Batch, Box<dyn StdError>> {
    match batches(outputs).as_slice() {
        [batch] => Ok(batch),
        _ => Err(format!("{outputs:?}").into()),
    }
}

/// The batch the live decoder produced for `batch`, a commit's argument.
fn decoded(batch: &str) -> Result<Batch, Box<dyn StdError>> {
    evaluate(&commit(batch))?
        .into_iter()
        .find_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .ok_or_else(|| format!("no batch decoded from {batch}").into())
}

/// The batch the live decoder produced for `ops`, comma-separated op expressions.
fn decoded_ops(ops: &str) -> Result<Batch, Box<dyn StdError>> {
    decoded(&self::ops(ops))
}

/// Asserts that committing one create of `kind` (a props prefix such as `view:{`)
/// with `props` is a `TypeError` at `path` and emits no batch.
fn assert_create_rejected(kind: &str, props: &str, path: &str) -> TestResult {
    let outputs = evaluate(&try_commit(
        &ops(&format!(
            "{{op:'create',id:65536,kind:{{{kind}{props}}}}}}}"
        )),
        "error instanceof TypeError, error.message",
    ))?;
    assert!(
        outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with(&format!("true {path}")))),
        "{kind}{props}: {outputs:?}"
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_))),
        "{kind}{props}: {outputs:?}"
    );
    Ok(())
}

/// A press on `node`.
fn press(node: u64) -> Result<Event, Box<dyn StdError>> {
    Ok(Event {
        node: dekto_core::NodeId::new(node)?,
        kind: dekto_core::EventKind::Press,
    })
}

/// Pops every event of `log`, auditing it after each pop.
fn drain(log: &mut crate::log::EventLog) -> Result<Vec<Event>, crate::log::AuditError> {
    let mut popped = Vec::new();
    while let Some(event) = log.pop() {
        popped.push(event);
        log.audit()?;
    }
    Ok(popped)
}

fn console_text(outputs: &[Output]) -> Vec<&str> {
    outputs
        .iter()
        .filter_map(|output| match output {
            Output::Console { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// A spawned runtime and the outputs it sends.
struct Running {
    handle: Handle,
    outputs: Receiver<Output>,
    /// What the bundle logged before it was ready.
    evaluated: Vec<String>,
}

impl Running {
    /// Spawns `options` and waits until its bundle has run.
    fn start(options: Options) -> Self {
        Self::holding(options, |_| false).0
    }

    /// Like [`Running::start`], but after passing on each output `hold` matches, the sink
    /// holds the JS thread until the test sends `()` on the returned sender (or drops it),
    /// so the test can act while JS cannot.
    fn holding(
        options: Options,
        hold: impl Fn(&Output) -> bool + Send + 'static,
    ) -> (Self, mpsc::Sender<()>) {
        let (sender, outputs) = mpsc::channel();
        let (release, releases) = mpsc::channel::<()>();
        let releases = Mutex::new(releases);
        let handle = spawn(options, move |output| {
            let pause = hold(&output);
            let _ = sender.send(output);
            if pause {
                let _ = releases.lock().map(|receiver| receiver.recv());
            }
        })
        .unwrap();
        let mut evaluated = Vec::new();
        loop {
            match outputs.recv().unwrap() {
                Output::Ready => break,
                Output::Console { text, .. } => evaluated.push(text),
                _ => {}
            }
        }
        let running = Self {
            handle,
            outputs,
            evaluated,
        };
        (running, release)
    }

    /// Presses the first node an app can create.
    fn press(&self) {
        self.handle
            .event(Event {
                node: dekto_core::NodeId::new(1).unwrap(),
                kind: dekto_core::EventKind::Press,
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

    /// The outputs JS sent by the time it is quiescent again: a heap answer comes only once
    /// the runtime has parked with nothing pending.
    fn quiet(&self) -> Vec<Output> {
        self.handle
            .collected_heap()
            .unwrap()
            .recv_timeout(DEADLINE)
            .unwrap();
        self.outputs.try_iter().collect()
    }

    /// The console lines JS wrote by the time it is quiescent again.
    fn settled(&mut self) -> Vec<String> {
        let outputs = self.quiet();
        let mut lines = std::mem::take(&mut self.evaluated);
        lines.extend(outputs.into_iter().filter_map(|output| match output {
            Output::Console { text, .. } => Some(text),
            _ => None,
        }));
        lines
    }

    fn stop(self) {
        self.handle.shutdown();
        self.handle.join().unwrap();
    }
}

/// Bounds every wait: a regression must fail the test, never hang it.
const DEADLINE: Duration = Duration::from_secs(60);

fn limited(source: &str, memory_bytes: usize) -> Options {
    let mut config = options(source);
    config.limits.memory_bytes = memory_bytes;
    config
}

/// Runs `script` as a module in Node, in `directory` (from the repository root) and with
/// `input` on stdin, and returns its stdout.
fn node(directory: &str, script: &str, input: &[u8]) -> Result<String, Box<dyn StdError>> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let mut child = Command::new("node")
        .current_dir(format!("{root}/{directory}"))
        .args(["--input-type=module", "--eval", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    child
        .stdin
        .take()
        .ok_or("missing node stdin")?
        .write_all(input)?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(format!("node failed: {}", output.status).into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

/// Bundles an app entry (resolved from `packages/dekto`) with the production bundler
/// and the pinned real reconciler, not a simulated host config.
fn bundle_app(entry: &[u8]) -> Result<String, Box<dyn StdError>> {
    node(
        "packages/dekto",
        r"
        import {build} from 'esbuild';
        import {hostDefines,hostPlugins} from '../../scripts/bundle.mjs';
        let source=''; for await(const chunk of process.stdin) source+=chunk;
        const result=await build({stdin:{contents:source,resolveDir:process.cwd()},bundle:true,write:false,format:'iife',platform:'neutral',define:hostDefines(true),plugins:hostPlugins()});
        process.stdout.write(result.outputFiles[0].text);
        ",
        entry,
    )
}

#[path = "../../../dekto-core/tests/integration/support/fixture.rs"]
mod fixture;

/// The families a shared fixture's session declares under `fonts`, as its `Startup`
/// would hold them; none when it has no `fonts`.
fn fixture_fonts(
    fixture: &serde_json::Value,
) -> Result<dekto_core::FontFamilies, Box<dyn StdError>> {
    Ok(fixture
        .get("fonts")
        .map(|fonts| serde_json::from_value(fonts.clone()))
        .transpose()?
        .unwrap_or_default())
}

mod appearance;
mod aspect_ratio;
mod borders;
mod colors;
mod decode;
mod decode_accessibility;
mod decode_input;
mod decode_paths;
mod delivery;
mod dialogs;
mod encode_own;
mod environment;
mod files;
mod flex_lines;
mod flex_wrap;
mod focus_requests;
mod font_family;
mod headroom;
mod host;
mod http;
mod http_body;
mod layout_interests;
mod list;
mod log;
mod log_fuzz;
mod margin_auto;
mod memory;
mod menu_limits;
mod module_events;
mod modules;
mod notifications;
mod outline_heap;
mod quit;
mod refresh;
mod regression;
mod shadows;
mod slider;
mod socket;
mod stacks;
mod status_items;
mod storage;
mod tabular_numbers;
mod tasks;
mod text_emphasis;
mod toolbar;
mod uncaught;
mod unsafe_scope;
mod updates;
mod watchdog;
mod web_blob;
mod web_body;
mod web_clone;
mod web_fetch;
mod web_form;
mod web_globals;
mod web_random;
mod web_socket;
mod web_streams;
mod web_text;
mod web_transforms;
mod web_url;
mod windowed_heap;
mod windows;

mod alert;
mod host_api;

/// The declared set of `names`, which the caller gives sorted and unique.
fn declared_fonts(names: &[&str]) -> Result<dekto_core::FontFamilies, Box<dyn StdError>> {
    let names = names
        .iter()
        .map(|name| dekto_core::FamilyName::new(name))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(dekto_core::FontFamilies::new(names)?)
}

fn sample_environment() -> dekto_core::EnvironmentSnapshot {
    dekto_core::EnvironmentSnapshot {
        root: dekto_core::NodeId::new(0).unwrap(),
        revision: 0,
        color_scheme: None,
        titlebar: dekto_core::Titlebar::default(),
        locale: std::sync::Arc::new(dekto_core::Locale::en_us()),
        window: dekto_core::WindowDimensions {
            width: 640.0,
            height: 480.0,
            scale: 1.0,
            font_scale: 1.0,
        },
    }
}
