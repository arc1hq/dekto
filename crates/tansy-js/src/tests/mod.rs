use super::*;
use std::error::Error as StdError;

type TestResult = Result<(), Box<dyn StdError>>;

fn options(source: &str) -> Options {
    Options {
        source: source.into(),
        name: "test-bundle.js".into(),
        startup: Startup {
            version: 8,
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

struct ManualClock {
    milliseconds: Cell<f64>,
    shutdown: Arc<AtomicBool>,
}

impl Clock for ManualClock {
    fn now(&self) -> f64 {
        self.milliseconds.get()
    }
    fn wait(&self, receiver: &Receiver<Message>, delay: Option<Duration>) -> Option<Message> {
        if let Ok(message) = receiver.try_recv() {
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

fn manual(source: &str, messages: Vec<Message>) -> Result<Vec<Output>, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::sync_channel(1024);
    for message in messages {
        sender.try_send(message)?;
    }
    let shutdown = Arc::new(AtomicBool::new(false));
    let clock: Rc<dyn Clock> = Rc::new(ManualClock {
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
mod host;
mod log;
mod regression;
mod tasks;
