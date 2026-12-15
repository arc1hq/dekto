//! Text a user types, through the real renderer, React and engine (trap-0). Whatever an
//! app makes of an edit (a slice through an emoji, a line break, a long mirror) must
//! reach native as text it accepts: a refused batch stops the session for good.
//!
//! The ordering signal is a probe, never a clock: a press is an ordered event, so JS
//! logs the probe's marker only after it has handled everything native posted before
//! the press, and every batch JS sent for those events precedes the marker.
use super::{observed_session, test_app};
use crate::{Outcome, session::Session};
use dekto_core::{Event, EventKind, Kind, NodeId, NodeKind, NodeRef, Tree};
use dekto_gpui::headless::Headless;
use dekto_js::Output;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, mpsc},
    time::Duration,
};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

/// Failure watchdog for cross-thread deliveries; channels establish the ordering.
const WATCHDOG: Duration = Duration::from_secs(20);

/// Request and answer rounds one keystroke may need before JS and native are quiet; an
/// app whose answers loop never gets there.
const MAX_ROUNDS: usize = 16;

/// JS output in the order the JS thread produced it.
enum Seen {
    Batch,
    Log(String),
    Stopped(String),
}

struct Harness {
    native: Headless,
    session: Rc<RefCell<Session>>,
    outputs: mpsc::Receiver<Seen>,
    /// Events native posted to JS since the last probe.
    posted: Rc<Cell<usize>>,
}

/// The column's first child, the probe `typed_text.js` declares.
fn probe(tree: &Tree) -> Option<NodeId> {
    Some(
        tree.roots()
            .next()?
            .children()
            .next()?
            .children()
            .next()?
            .id(),
    )
}

fn input(tree: &Tree) -> Option<NodeId> {
    tree.nodes()
        .find(|node| matches!(node.kind(), NodeKind::Element(Kind::TextInput(_))))
        .map(NodeRef::id)
}

impl Harness {
    fn start(source: &str, scenario: &str) -> Result<Self> {
        let session = Rc::new(RefCell::new(observed_session(Arc::new(Silent))));
        let posted = Rc::new(Cell::new(0));
        let (events, count) = (session.clone(), posted.clone());
        let native = Headless::with_events(move |event| {
            count.set(count.get() + 1);
            events.borrow_mut().event(event);
        })?;
        let (sent, outputs) = mpsc::channel();
        let handler = session.borrow().output_handler(native.handle());
        session.borrow_mut().start_with_output(
            dekto_js::Options {
                source: format!("globalThis.typedText = {scenario:?};\n{source}"),
                name: "typed_text.js".into(),
                startup: dekto_core::Startup {
                    version: dekto_core::PROTOCOL_VERSION,
                    roots: vec![native.root()],
                    environment: crate::initial_environment(native.root(), 640.0, 480.0),
                    fonts: dekto_core::FontFamilies::default(),
                },
                limits: dekto_js::Limits::development(),
                updates: dekto_js::UpdateFeed::default(),
                modules: dekto_js::NativeModules::default(),
                http: dekto_js::NativeHttp::default(),
                sockets: dekto_js::NativeSockets::default(),
                files: dekto_js::NativeFiles::default(),
                storage: dekto_js::Options::memory_storage(),
                refresh: false,
            },
            native.handle(),
            move |output| {
                let seen = match &output {
                    Output::Batch(_) => Some(Seen::Batch),
                    Output::Console { text, .. } => Some(Seen::Log(text.clone())),
                    Output::Stopped(reason) => Some(Seen::Stopped(format!("{reason:?}"))),
                    _ => None,
                };
                handler(output);
                if let Some(seen) = seen {
                    let _ = sent.send(seen);
                }
            },
        );
        let mut harness = Self {
            native,
            session,
            outputs,
            posted,
        };
        // The first commit is not an answer to an event, so no probe can precede it.
        loop {
            match harness.outputs.recv_timeout(WATCHDOG)? {
                Seen::Batch => break,
                Seen::Log(_) => {}
                Seen::Stopped(reason) => return Err(format!("JS stopped: {reason}").into()),
            }
        }
        harness.settle()?;
        Ok(harness)
    }

    /// Presses the probe and returns how many batches JS sent before its marker.
    fn through_probe(&mut self) -> Result<usize> {
        let node = self.native.inspect(probe).ok_or("no probe")?;
        self.session.borrow_mut().event(Event {
            node,
            kind: EventKind::Press,
        });
        let mut batches = 0;
        loop {
            match self.outputs.recv_timeout(WATCHDOG)? {
                Seen::Batch => batches += 1,
                Seen::Log(text) if text == "probe" => return Ok(batches),
                Seen::Log(_) => {}
                Seen::Stopped(reason) => return Err(format!("JS stopped: {reason}").into()),
            }
        }
    }

    /// Applies what JS sent and answers what native posted until a round has neither.
    fn settle(&mut self) -> Result {
        for _ in 0..MAX_ROUNDS {
            self.native
                .apply_pending()
                .map_err(|error| format!("native rejected a batch: {error}"))?;
            self.native.render_pass();
            let posted = self.posted.take();
            if self.through_probe()? == 0 && posted == 0 {
                return Ok(());
            }
        }
        Err("JS and native never settled".into())
    }

    /// Clicks the field, types `keys` one character at a time, settling after each, and
    /// returns the text native holds.
    fn type_keys(&mut self, keys: &str) -> Result<String> {
        let field = self.native.inspect(input).ok_or("no field was mounted")?;
        assert!(self.native.click_node(field), "field not painted");
        self.settle()?;
        for key in keys.chars() {
            self.native.type_text(&key.to_string());
            self.settle()?;
        }
        Ok(self
            .native
            .inspect(|tree| tree.edit_state(field).map(|state| state.text().to_owned()))
            .ok_or("the field is gone")?)
    }
}

struct Silent;

impl crate::Observer for Silent {
    fn observe(&self, _: crate::Observation) {}
}

/// One typing run: the `typed_text.js` scenario, the keys typed one at a time, and the
/// text native must hold afterwards.
struct Typed {
    scenario: &'static str,
    keys: &'static str,
    text: &'static str,
}

const fn typed(scenario: &'static str, keys: &'static str, text: &'static str) -> Typed {
    Typed {
        scenario,
        keys,
        text,
    }
}

/// Types each case's keys into its scenario's field and asserts that the session
/// survives and native holds the case's text, reporting every scenario at once.
fn assert_typed(cases: &[Typed]) -> Result {
    let source = test_app::bundle("typed_text.js")?;
    let mut outcomes = Vec::new();
    let mut expected = Vec::new();
    for &Typed {
        scenario,
        keys,
        text,
    } in cases
    {
        let outcome = Harness::start(&source, scenario).and_then(|mut harness| {
            let typed = harness.type_keys(keys)?;
            assert_eq!(
                harness.session.borrow_mut().finish(Ok(())),
                Outcome::Success
            );
            Ok(typed)
        });
        outcomes.push((scenario, outcome.map_err(|error| error.to_string())));
        expected.push((scenario, Ok(text.to_owned())));
    }
    assert_eq!(outcomes, expected);
    Ok(())
}

#[test]
fn typed_text_reaches_native_as_text_it_accepts() -> Result {
    assert_typed(&[
        typed("echo", "a\u{1F600}e\u{301}", "a\u{1F600}e\u{301}"),
        typed("echo_max", "a\u{1F600}bcd", "a\u{1F600}b"),
        typed("echo_text", "a\u{1F600}", "a\u{1F600}"),
        // The app keeps "ab" and a lone high surrogate; the field holds U+FFFD.
        typed("slice", "ab\u{1F600}", "ab\u{FFFD}"),
        typed("slice_search", "ab\u{1F600}", "ab\u{FFFD}"),
        typed("initial", "\u{1F600}", "\u{1F600}"),
        typed("initial_button", "\u{1F600}", "\u{1F600}"),
        // The app's "a\n" is one line: the field holds "a ".
        typed("unescape", "a\\n", "a "),
        typed("label", "abc", "abc"),
        typed("combo", "ab", "abc def"),
        typed("combo_crlf", "ab", "abc def"),
    ])
}

#[test]
fn app_text_over_max_length_is_shown_and_the_limit_bounds_only_typing() -> Result {
    assert_typed(&[
        // "1234" is the app's "1,234"; the fifth digit would add to it and is refused.
        typed("digits", "12345", "1,234"),
        // "ASSß" is four units, the app's "ASSSS" five; a further key is refused.
        typed("upper", "a\u{df}\u{df}x", "ASSSS"),
        typed("upper_search", "a\u{df}\u{df}x", "ASSSS"),
        typed("lowered", "x", "abcd"),
        // "a" lowers the limit to three and becomes "a!"; "a!b" fits, the app's "a!b!"
        // does not, and "c" is refused.
        typed("lowered_later", "abc", "a!b!"),
    ])
}
