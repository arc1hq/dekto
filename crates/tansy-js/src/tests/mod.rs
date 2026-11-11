use super::*;
use std::error::Error as StdError;

type TestResult = Result<(), Box<dyn StdError>>;

fn options(source: &str) -> Options {
    Options {
        source: source.into(),
        name: "test-bundle.js".into(),
        startup: Startup {
            version: 16,
            roots: vec![],
        },
        limits: Limits::default(),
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
}

impl Step {
    fn apply(self, inbox: &transport::Inbox, sender: &SyncSender<Message>) -> TestResult {
        match self {
            Self::Post(event) => inbox.post(event, sender)?,
            Self::Apply(error) => sender.try_send(Message::Apply(error))?,
            Self::Wake => sender.try_send(Message::Wake)?,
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
    let (sender, receiver) = mpsc::sync_channel(4);
    let inbox = Arc::new(transport::Inbox::new(1024));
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
    run(
        options(source),
        &receiver,
        &shutdown,
        &sink,
        &clock,
        &mpsc::sync_channel(1).1,
        &inbox,
    )?;
    drop(sink);
    Ok(outputs.take())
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

mod decode;
mod delivery;
mod host;
mod list;
mod log;
mod log_fuzz;
mod regression;
mod tasks;
