use super::*;
use crate::{
    observer::{Line, console_level, stop_reason},
    session::{Overflow, Phase, Session, forward_event},
};
use dekto_core::{ApplyError, Batch, PROTOCOL_VERSION, Reason, Startup};
use dekto_gpui::headless::Headless;
use dekto_js::{ConsoleLevel, Output, StopReason};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Mutex, atomic::Ordering, mpsc},
};
type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Keeps the lines [`Terminal`] would print.
#[derive(Default)]
struct Printed(Mutex<Vec<Line>>);

impl Observer for Printed {
    fn observe(&self, observation: Observation) {
        if let Some(line) = Line::of(&observation) {
            self.0.lock().unwrap().push(line);
        }
    }
}

/// The session of a process that runs one, as the command line starts it.
fn single_session() -> Session {
    observed_session(Arc::new(Terminal))
}

impl Bundle {
    /// `source` as a process's one bundle, with no assets.
    fn of(source: &str) -> Self {
        Self::new(
            SessionNumber::FIRST,
            session::Script {
                source: source.into(),
                name: "app.js".into(),
            },
            image_roots(None).expect("no assets directory to open"),
            dekto_assets::fonts::FontSet::default(),
        )
    }
}

fn observed_session(observer: Arc<dyn Observer>) -> Session {
    let settings = Settings::of(observer, false, Scope::Single);
    Session::new(SessionNumber::FIRST, &settings, None)
}

fn options(source: &str) -> dekto_js::Options {
    dekto_js::Options {
        source: source.into(),
        name: "lifecycle.js".into(),
        startup: Startup {
            version: PROTOCOL_VERSION,
            roots: vec![dekto_core::NodeId::new(0).unwrap()],
            environment: crate::initial_environment(
                dekto_core::NodeId::new(0).unwrap(),
                640.0,
                480.0,
            ),
            fonts: dekto_core::FontFamilies::default(),
        },
        limits: dekto_js::Limits::default(),
        updates: dekto_js::UpdateFeed::default(),
        modules: dekto_js::NativeModules::default(),
        http: dekto_js::NativeHttp::default(),
        sockets: dekto_js::NativeSockets::default(),
        files: dekto_js::NativeFiles::default(),
        storage: dekto_js::Options::memory_storage(),
        refresh: false,
    }
}

#[test]
fn usage_and_bounded_bundle() -> TestResult {
    for input in [
        vec![],
        vec!["--help"],
        vec!["bundle", "--width", "NaN"],
        vec!["bundle", "--height", "0"],
        vec!["bundle", "--other"],
        vec!["bundle", "--title"],
        vec!["bundle", "--timings", "--timings"],
    ] {
        assert!(Arguments::parse(input.into_iter().map(Into::into)).is_err());
    }
    let arguments = Arguments::parse(
        [
            "bundle",
            "--width",
            "800",
            "--height",
            "600",
            "--title",
            "Counter",
            "--timings",
        ]
        .into_iter()
        .map(Into::into),
    )?;
    assert_eq!(arguments.window.width.to_bits(), 800.0_f32.to_bits());
    assert_eq!(arguments.window.height.to_bits(), 600.0_f32.to_bits());
    assert!(arguments.timings);
    let path = std::env::temp_dir().join(format!("dekto-runner-test-{}", std::process::id()));
    std::fs::create_dir_all(&path)?;
    let bundle = path.join("bundle.js");
    std::fs::write(&bundle, "hello")?;
    assert_eq!(read_bundle(&bundle)?, "hello");
    std::fs::write(&bundle, [255])?;
    assert!(matches!(read_bundle(&bundle), Err(Error::Utf8(_))));
    std::fs::File::create(&bundle)?.set_len(MAX_BUNDLE_BYTES + 1)?;
    assert!(matches!(read_bundle(&bundle), Err(Error::Size)));
    std::fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn fatal_decode_version_and_evaluation_exception_preserve_frame() -> TestResult {
    for source in [
        "__dekto.acknowledge({version:__dekto.startup.version});__dekto.commit({bad:true})",
        "__dekto.acknowledge({version:3})",
        "throw Error('evaluation failed')",
    ] {
        let mut renderer = Headless::new()?;
        let native = renderer.handle();
        let root = renderer.root();
        let text = dekto_core::NodeId::new(65536)?;
        native.submit(Batch {
            version: PROTOCOL_VERSION,
            ops: vec![
                dekto_core::Op::Create {
                    id: text,
                    kind: dekto_core::Kind::Text(dekto_core::Props::default()),
                },
                dekto_core::Op::Append {
                    parent: root,
                    child: text,
                },
            ],
        })?;
        renderer.apply_pending()?;
        let before = renderer.inspect(|tree| (tree.revision(), tree.nodes().count()));
        let outputs = single_session().outputs;
        let failed = outputs.failed.clone();
        let (sender, stops) = mpsc::channel();
        let runtime = dekto_js::spawn(options(source), move |output| {
            let ready = matches!(output, Output::Ready | Output::Stopped(_));
            outputs.received(output, &native);
            if ready {
                let _ = sender.send(());
            }
        })?;
        stops.recv()?;
        assert!(failed.load(Ordering::Acquire));
        renderer.apply_pending()?;
        assert_eq!(
            renderer.inspect(|tree| (tree.revision(), tree.nodes().count())),
            before
        );
        assert!(renderer.inspect(|tree| tree.get(text).is_some()));
        renderer.handle().close_submissions();
        runtime.shutdown();
        runtime.join()?;
    }
    Ok(())
}

#[test]
fn heap_exhaustion_marks_failure_and_preserves_frame() -> TestResult {
    let mut renderer = Headless::new()?;
    let native = renderer.handle();
    let root = renderer.root();
    let text = dekto_core::NodeId::new(65536)?;
    native.submit(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![
            dekto_core::Op::Create {
                id: text,
                kind: dekto_core::Kind::Text(dekto_core::Props::default()),
            },
            dekto_core::Op::Append {
                parent: root,
                child: text,
            },
        ],
    })?;
    renderer.apply_pending()?;
    let before = renderer.inspect(|tree| (tree.revision(), tree.nodes().count()));
    let outputs = single_session().outputs;
    let failed = outputs.failed.clone();
    let (sender, stops) = mpsc::channel();
    let mut config = options("setTimeout(() => { const hog = []; for (;;) hog.push({}); })");
    config.limits.memory_bytes = 8 * 1024 * 1024;
    let runtime = dekto_js::spawn(config, move |output| {
        let stopped = match &output {
            Output::Stopped(reason) => Some(reason.clone()),
            _ => None,
        };
        outputs.received(output, &native);
        if let Some(reason) = stopped {
            let _ = sender.send(reason);
        }
    })?;
    assert_eq!(
        stops.recv_timeout(std::time::Duration::from_secs(60))?,
        StopReason::OutOfMemory {
            limit_bytes: 8 * 1024 * 1024
        }
    );
    assert!(failed.load(Ordering::Acquire));
    renderer.apply_pending()?;
    assert_eq!(
        renderer.inspect(|tree| (tree.revision(), tree.nodes().count())),
        before
    );
    renderer.handle().close_submissions();
    runtime.join()?;
    Ok(())
}

#[test]
fn apply_failure_reaches_runtime_and_stops_it() -> TestResult {
    let (sender, outputs) = mpsc::channel();
    let runtime = dekto_js::spawn(
        options(
            "__dekto.acknowledge({version:__dekto.startup.version});__dekto.listen({event(){},fatal(e){console.log(e.kind)}})",
        ),
        move |output| {
            let _ = sender.send(output);
        },
    )?;
    while !matches!(outputs.recv()?, Output::Ready) {}
    runtime.apply_error(ApplyError::Batch {
        reason: Reason::Revision,
    })?;
    runtime.join()?;
    let outputs: Vec<_> = outputs.try_iter().collect();
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Console {text,..} if text == "apply"))
    );
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::Apply)))
    );
    Ok(())
}

#[test]
fn shutdown_interrupts_busy_engine_and_releases_full_renderer_queue() -> TestResult {
    for full in [false, true] {
        let renderer = Headless::new()?;
        let native = renderer.handle();
        if full {
            for _ in 0..64 {
                native.submit(Batch {
                    version: PROTOCOL_VERSION,
                    ops: vec![],
                })?;
            }
        }
        let (sender, outputs) = mpsc::channel();
        let runtime = dekto_js::spawn(
            options(if full {
                "__dekto.acknowledge({version:__dekto.startup.version});__dekto.commit({version:__dekto.startup.version,ops:[]})"
            } else {
                "console.log('entering loop');while(true){}"
            }),
            move |output| {
                if matches!(output, Output::Batch(_) | Output::Console { .. }) {
                    let _ = sender.send(());
                }
                if let Output::Batch(batch) = output {
                    assert!(matches!(
                        native.submit_blocking(batch),
                        Err(dekto_gpui::SubmitError::Closed(_))
                    ));
                }
            },
        )?;
        outputs.recv()?;
        renderer.handle().close_submissions();
        runtime.shutdown();
        runtime.join()?;
    }
    Ok(())
}

#[test]
fn overflowing_events_are_dropped_and_latch_the_warning() -> TestResult {
    let (entered, paused) = mpsc::channel();
    let resume = Arc::new(std::sync::Barrier::new(2));
    let blocked = resume.clone();
    let mut config = options("console.log('pause')");
    config.limits.message_capacity = 1;
    let runtime = dekto_js::spawn(config, move |output| {
        if matches!(output, Output::Console { .. }) {
            let _ = entered.send(());
            blocked.wait();
        }
    })?;
    paused.recv()?;
    let warning = Overflow::default();
    let event = dekto_core::Event {
        node: dekto_core::NodeId::new(0)?,
        kind: dekto_core::EventKind::Press,
    };
    forward_event(&runtime, event.clone(), &warning, |_| {});
    assert!(!warning.capacity.load(Ordering::Relaxed));
    forward_event(&runtime, event.clone(), &warning, |_| {});
    assert!(warning.capacity.load(Ordering::Relaxed));
    forward_event(&runtime, event.clone(), &warning, |_| {});
    let repeat = dekto_core::Event {
        node: event.node,
        kind: dekto_core::EventKind::KeyDown {
            key: dekto_core::Key::new("space".into())?,
            modifiers: dekto_core::Modifiers::default(),
            repeat: true,
        },
    };
    assert!(matches!(
        runtime.event(repeat.clone()),
        Err(dekto_js::Error::QueueFull { .. })
    ));
    forward_event(&runtime, repeat, &warning, |_| {});
    assert!(warning.capacity.load(Ordering::Relaxed));
    runtime.shutdown();
    resume.wait();
    runtime.join()?;
    let warning = Overflow::default();
    forward_event(&runtime, event, &warning, |_| {});
    assert!(!warning.capacity.load(Ordering::Relaxed));
    Ok(())
}

#[test]
fn session_start_failure_and_returned_loop_are_idempotent() -> TestResult {
    let renderer = Headless::new()?;
    let mut session = single_session();
    assert!(matches!(session.phase, Phase::Starting));
    let mut invalid = options("");
    invalid.limits.memory_bytes = 0;
    session.start(invalid, renderer.handle());
    assert_eq!(session.finish(Ok(())), Outcome::Failed);
    assert_eq!(session.finish(Ok(())), Outcome::Failed);
    assert!(matches!(session.phase, Phase::Finished(Outcome::Failed)));

    let renderer = Headless::new()?;
    let mut session = single_session();
    session.start(options("while(true){}"), renderer.handle());
    assert!(matches!(session.phase, Phase::Running(_)));
    assert_eq!(session.finish(Ok(())), Outcome::Success);
    assert_eq!(session.finish(Ok(())), Outcome::Success);
    Ok(())
}

#[test]
fn render_diagnostics_are_warnings_that_leave_the_session_running() -> TestResult {
    let printed = Arc::new(Printed::default());
    let bundle = Bundle::of("while(true){}");
    let settings = Settings::of(printed.clone(), false, Scope::Single);
    let wiring = Wiring::single(
        settings,
        dekto_gpui::Options::default(),
        bundle,
        None,
        Box::new(|_| {}),
        None,
    );
    let renderer = Headless::new()?;
    (wiring.first.ready)(
        renderer.root(),
        renderer.handle(),
        crate::initial_environment(renderer.root(), 640.0, 480.0),
    );
    (wiring.first.callbacks.diagnostic)(dekto_gpui::RenderDiagnostic::InvalidExtent {
        list: dekto_core::NodeId::new(65_536)?,
        row: dekto_core::NodeId::new(65_537)?,
    });
    assert_eq!(
        *printed.0.lock().unwrap(),
        [Line::Error(
            "[warn] render: list 65536 row 65537 measured an invalid extent; keeping its previous extent"
                .into()
        )]
    );
    let session = wiring
        .sessions
        .borrow()
        .current
        .clone()
        .expect("a single session is current from the start");
    assert!(matches!(session.borrow().phase, Phase::Running(_)));
    assert!(!session.borrow().outputs.failed.load(Ordering::Acquire));
    assert_eq!(session.borrow_mut().finish(Ok(())), Outcome::Success);
    Ok(())
}

#[test]
fn a_failed_session_s_queue_stays_open_and_its_engine_is_not_heard() -> TestResult {
    let batch = || Batch {
        version: PROTOCOL_VERSION,
        ops: Vec::new(),
    };
    for scope in [Scope::Single, Scope::Replaceable] {
        let mut native = Headless::new()?;
        let settings = Settings::of(Arc::new(Terminal), false, scope);
        let session = Session::new(SessionNumber::FIRST, &settings, None);
        let handler = session.output_handler(native.handle());
        handler(Output::Exception {
            name: None,
            message: "expected by the test".into(),
            stack: String::new(),
            rejection: false,
        });
        assert!(session.outputs.failed.load(Ordering::Acquire));
        let revision = native.inspect(dekto_core::Tree::revision);
        handler(Output::Batch(batch()));
        native.handle().submit_blocking(batch())?;
        native.apply_pending()?;
        assert_eq!(native.inspect(dekto_core::Tree::revision), revision + 1);
    }
    Ok(())
}

#[test]
fn output_labels_are_stable_lowercase() {
    for (level, label) in [
        (ConsoleLevel::Log, "log"),
        (ConsoleLevel::Info, "info"),
        (ConsoleLevel::Warn, "warn"),
        (ConsoleLevel::Error, "error"),
        (ConsoleLevel::Debug, "debug"),
    ] {
        assert_eq!(console_level(level), label);
    }
    let decode = StopReason::Decode {
        message: "ops[0]: unknown variant".into(),
    };
    assert_eq!(stop_reason(&decode, false), "invalid batch");
    assert_eq!(stop_reason(&StopReason::Apply, false), "batch rejected");
    assert_eq!(
        stop_reason(&StopReason::OutOfMemory { limit_bytes: 1 }, true),
        "JS heap exhausted (out of memory)"
    );
}

#[test]
#[cfg(debug_assertions)]
fn native_applies_and_paints_while_js_sink_is_blocked() -> TestResult {
    let session = Rc::new(RefCell::new(single_session()));
    let events = session.clone();
    let mut native = Headless::with_events(move |event| events.borrow_mut().event(event))?;
    let (entered, blocked) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (submitted, batches) = mpsc::channel();
    let handler = session.borrow().output_handler(native.handle());
    let output = move |output| {
        let batch = matches!(output, Output::Batch(_));
        let block = matches!(output, Output::Console { .. });
        handler(output);
        if batch {
            submitted.send(()).unwrap();
        }
        if block {
            entered.send(()).unwrap();
            resume.recv().unwrap();
        }
    };
    let source = r"
        __dekto.acknowledge({version:__dekto.startup.version});
        __dekto.listen({event(){
            __dekto.commit({version:__dekto.startup.version,ops:[]});
        },fatal(){}});
        __dekto.commit({version:__dekto.startup.version,ops:[
            {op:'create',id:65536,kind:{view:{
                press:true,style:{width:{percent:100},height:{percent:100}}
            }}},
            {op:'append',parent:0,child:65536}
        ]});
        console.log('block');
    ";
    session
        .borrow_mut()
        .start_with_output(options(source), native.handle(), output);
    blocked.recv()?;
    batches.recv()?;
    native.apply_next()?;
    assert_eq!(native.inspect(dekto_core::Tree::revision), 2);
    native.render_pass();
    assert!(native.click_node(dekto_core::NodeId::new(65_536)?));
    assert!(!session.borrow().overflow.capacity.load(Ordering::Relaxed));
    assert!(batches.try_recv().is_err());
    release.send(())?;
    // Failure watchdog only; channel delivery establishes ordering.
    batches.recv_timeout(std::time::Duration::from_secs(10))?;
    native.apply_next()?;
    assert_eq!(native.inspect(dekto_core::Tree::revision), 3);
    assert_eq!(session.borrow_mut().finish(Ok(())), Outcome::Success);
    Ok(())
}

mod alert;

mod appearance;

mod blocked_flip;

mod counter;

mod dialogs;

#[cfg(unix)]
mod files;

mod notifications;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod apply;
mod fallback;

mod fetch;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod fonts;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod https_source;

mod native_modules;

#[cfg(unix)]
mod packaged;

mod quit;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod refresh;

mod reorder_layout;

mod reports;

mod sessions;

// With an update, as `apply` has.
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod socket;

pub(crate) mod stage;

mod stall;

#[cfg(unix)]
mod storage;

mod stops;

mod test_app;

mod typed_text;

mod uncaught;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod updates;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod update_modules;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod update_source;

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod update_status;

mod windowed;

#[test]
fn session_apply_failure_freezes_input_and_retains_live_resources_until_finish() -> TestResult {
    let native = Headless::new()?;
    let mut session = single_session();
    session.start(
        options("__dekto.acknowledge({version:__dekto.startup.version})"),
        native.handle(),
    );
    session.apply_error(ApplyError::Batch {
        reason: Reason::Revision,
    });
    assert!(matches!(session.phase, Phase::Failed(_)));
    session.event(dekto_core::Event {
        node: native.root(),
        kind: dekto_core::EventKind::Press,
    });
    assert!(!session.overflow.capacity.load(Ordering::Relaxed));
    assert_eq!(session.finish(Ok(())), Outcome::Failed);
    Ok(())
}

#[test]
fn dimension_errors_name_the_dimension() {
    for (flag, dimension) in [
        ("--width", Dimension::Width),
        ("--height", Dimension::Height),
    ] {
        let result = Arguments::parse(["bundle", flag, "NaN"].into_iter().map(Into::into));
        assert_eq!(result.err(), Some(UsageError::Dimension(dimension)));
    }
    assert_eq!(Dimension::Width.to_string(), "width");
    assert_eq!(Dimension::Height.to_string(), "height");
}

#[test]
fn overflow_reasons_report_independently_and_success_starts_a_new_episode() {
    let overflow = Overflow::default();
    for _ in 0..2 {
        for repeat in 0..2 {
            let first = repeat == 0;
            for reason in [
                dekto_js::QueueFullReason::Capacity,
                dekto_js::QueueFullReason::StateBudget,
            ] {
                assert_eq!(
                    overflow
                        .observe(&Err(dekto_js::Error::QueueFull { reason }))
                        .is_some(),
                    first
                );
            }
            // Inject the backstop error: real posts assert before returning it in debug builds.
            for resource in [
                dekto_js::StateResource::TailKeys,
                dekto_js::StateResource::TailBytes,
            ] {
                let reported = overflow.observe(&Err(dekto_js::Error::StateFull { resource }));
                assert_eq!(
                    reported.is_some(),
                    first && resource == dekto_js::StateResource::TailKeys
                );
            }
        }
        assert!(overflow.observe(&Err(dekto_js::Error::Stopped)).is_none());
        assert!(overflow.capacity.load(Ordering::Relaxed));
        assert!(overflow.observe(&Ok(())).is_none());
    }
}

fn text_event(
    node: dekto_core::NodeId,
    revision: u64,
    text: String,
) -> Result<dekto_core::Event, Box<dyn std::error::Error>> {
    Ok(dekto_core::Event {
        node,
        kind: dekto_core::EventKind::ChangeText(dekto_core::TextChange::new(
            text,
            revision,
            dekto_core::TextSelection {
                anchor: dekto_core::editing::Utf16Offset(0),
                head: dekto_core::editing::Utf16Offset(0),
            },
            None,
        )?),
    })
}

#[test]
fn latest_routing_and_session_retirement_free_pending_text_budget() -> TestResult {
    use dekto_core::{Event, EventKind};
    let native = Headless::new()?;
    let mut session = single_session();
    let (entered, paused) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    session.start_with_output(
        options("console.log('pause')"),
        native.handle(),
        move |output| {
            if matches!(output, Output::Console { .. }) {
                let _ = entered.send(());
                let _ = resume.recv();
            }
        },
    );
    paused.recv()?;
    let Phase::Running(live) = &session.phase else {
        unreachable!("spawn succeeded")
    };
    let node = dekto_core::NodeId::new(65536)?;
    let mut tree = dekto_core::Tree::default();
    tree.add_root(native.root())?;
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![dekto_core::Op::Create {
            id: node,
            kind: dekto_core::Kind::TextInput(Box::new(dekto_core::TextInputProps {
                default_value: "x".repeat(dekto_core::MAX_TEXT_BYTES),
                change_text: true,
                ..Default::default()
            })),
        }],
    })?;
    let press = Event {
        node,
        kind: EventKind::Press,
    };
    let mut reports = Vec::new();
    // Each snapshot is sealed behind a press until the byte budget refuses the press.
    for revision in 0..8 {
        forward_event(
            &live.runtime,
            text_event(node, revision, "x".repeat(dekto_core::MAX_TEXT_BYTES))?,
            &session.overflow,
            |warning| reports.push(warning.to_owned()),
        );
        forward_event(&live.runtime, press.clone(), &session.overflow, |warning| {
            reports.push(warning.to_owned());
        });
    }
    assert_eq!(reports.len(), 1);
    assert!(session.overflow.state_budget.load(Ordering::Relaxed));
    // Latest still succeeds while ordered admission is refused, and resets the episode.
    session.event(text_event(node, 9, "y".repeat(dekto_core::MAX_TEXT_BYTES))?);
    assert!(!session.overflow.state_budget.load(Ordering::Relaxed));
    let Phase::Running(live) = &session.phase else {
        unreachable!("session remains running")
    };
    assert!(matches!(
        live.runtime.event(press.clone()),
        Err(dekto_js::Error::QueueFull {
            reason: dekto_js::QueueFullReason::StateBudget
        })
    ));
    let changes = tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![dekto_core::Op::Destroy { id: node }],
    })?;
    assert_eq!(changes.retired_channels, [node]);
    session.retired(&changes.retired_channels);
    let Phase::Running(live) = &session.phase else {
        unreachable!("session remains running")
    };
    assert!(
        live.runtime.event(press).is_ok(),
        "retire must free sealed as well as tail bytes"
    );
    live.runtime.shutdown();
    release.send(())?;
    assert_eq!(session.finish(Ok(())), Outcome::Success);
    Ok(())
}

#[test]
fn image_roots_grant_only_assets_subdirectory_and_no_files() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let path = &directory.0;
    std::fs::create_dir_all(path.join("assets"))?;
    std::fs::write(path.join("assets/red.png"), RED_PNG)?;
    let roots = bundle_image_roots(&path.join("app.js"))?;
    let decoded = dekto_assets::load(
        &dekto_assets::Source::Bundle {
            relative: "red.png".into(),
        },
        &roots,
    )?;
    assert_eq!((decoded.width, decoded.height), (1, 1));
    assert!(roots.files.is_none());
    assert!(matches!(
        dekto_assets::load(
            &dekto_assets::Source::File {
                path: "assets/red.png".into()
            },
            &roots
        ),
        Err(dekto_assets::LoadError::FileDenied)
    ));
    std::fs::write(path.join("private.png"), b"outside assets")?;
    for relative in ["../private.png", "../assets/red.png"] {
        assert!(matches!(
            dekto_assets::load(
                &dekto_assets::Source::Bundle {
                    relative: relative.into()
                },
                &roots
            ),
            Err(dekto_assets::LoadError::ParentTraversal)
        ));
    }
    assert!(matches!(
        dekto_assets::load(&dekto_assets::Source::Bundle { relative: "private.png".into() }, &roots),
        Err(dekto_assets::LoadError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound
    ));
    Ok(())
}

/// One red pixel.
const RED_PNG: [u8; 70] = [
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 0,
    5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

/// Logs the kind of every event the bundle hears, such as `image_load`.
const LOGS_EVENTS: &str = "__dekto.listen({event(e){console.log(e.kind);},fatal(){}});";

/// Commits one image of the bundle image `red.png` that reports its load and its error.
/// Its id is not [`uncaught::MOUNT`]'s, so it can follow it.
const SHOWS_RED_PNG: &str = "__dekto.commit({version:__dekto.startup.version,ops:[
    {op:'create',id:65537,kind:{image:{source:{request:1,value:{bundle:'red.png'}},
        load:true,error:true,style:{width:{points:10},height:{points:10}}}}},
    {op:'append',parent:0,child:65537}]});";

/// A fresh temporary directory, its path first; the second field removes it on drop.
pub(crate) struct ImageTestDirectory(
    pub(crate) std::path::PathBuf,
    #[expect(
        dead_code,
        reason = "held only for its drop, which removes the directory"
    )]
    dekto_fs::testing::TempDirectory,
);

impl ImageTestDirectory {
    pub(crate) fn new() -> Result<Self, std::io::Error> {
        let directory = dekto_fs::testing::TempDirectory::new("dekto-runner-image")?;
        Ok(Self(directory.path().to_owned(), directory))
    }
}

#[test]
fn missing_assets_allows_bundle_startup_and_data_but_denies_bundle_images() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let bundle = directory.0.join("app.js");
    let script = "__dekto.acknowledge({version:__dekto.startup.version});";
    std::fs::write(&bundle, script)?;
    assert_eq!(read_bundle(&bundle)?, script);
    let roots = bundle_image_roots(&bundle)?;
    assert!(roots.assets.is_none());
    assert!(roots.files.is_none());
    assert!(matches!(
        dekto_assets::load(
            &dekto_assets::Source::Bundle {
                relative: "logo.png".into()
            },
            &roots
        ),
        Err(dekto_assets::LoadError::BundleDenied)
    ));
    let uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    let decoded = dekto_assets::load(&dekto_assets::Source::DataUri(uri.into()), &roots)?;
    assert_eq!((decoded.width, decoded.height), (1, 1));
    // Exercise the JS startup handshake without opening a native application window.
    let (sender, outputs) = mpsc::channel();
    let runtime = dekto_js::spawn(options(&read_bundle(&bundle)?), move |output| {
        let _ = sender.send(output);
    })?;
    assert!(matches!(outputs.recv()?, Output::Acknowledged(_)));
    assert!(matches!(outputs.recv()?, Output::Ready));
    runtime.shutdown();
    runtime.join()?;
    Ok(())
}

#[test]
fn development_flag_selects_only_the_development_heap() -> TestResult {
    let production = Arguments::parse(["bundle.development.js"].map(Into::into))?;
    let development = Arguments::parse(["bundle.js", "--development"].map(Into::into))?;
    assert!(!production.development);
    assert!(development.development);
    let production = args::limits(production.development);
    let development = args::limits(development.development);
    assert_eq!(production.memory_bytes, 128 * 1024 * 1024);
    assert_eq!(development.memory_bytes, 256 * 1024 * 1024);
    assert_eq!(production.stack_bytes, development.stack_bytes);
    assert_eq!(production.message_capacity, development.message_capacity);
    assert_eq!(
        Arguments::parse(["bundle", "--development", "--development"].map(Into::into)).err(),
        Some(UsageError::Syntax)
    );
    let reason = StopReason::OutOfMemory {
        limit_bytes: production.memory_bytes,
    };
    assert_eq!(
        stop_reason(&reason, false),
        "JS heap exhausted (out of memory); for development bundles, retry with --development (256 MiB heap)"
    );
    assert_eq!(
        stop_reason(&reason, true),
        "JS heap exhausted (out of memory)"
    );
    Ok(())
}

#[test]
fn app_name_comes_from_the_app_bundle_folder_else_the_title() {
    use std::path::Path;
    let bundled = Path::new("/Applications/Field Notes.app/Contents/MacOS/dekto-runner");
    assert_eq!(app_name(Some(bundled), "Window"), "Field Notes");
    let relative = Path::new("Notes.app/Contents/MacOS/notes");
    assert_eq!(app_name(Some(relative), "Window"), "Notes");
    for odd in [
        // A plain build output, not inside a bundle.
        "/Users/me/dekto/target/release/dekto-runner",
        // Bundle-like shapes that are not the executable's own bundle layout.
        "/Applications/Notes.app/Contents/Resources/notes",
        "/Applications/Notes.app/MacOS/notes",
        "/Applications/Notes/Contents/MacOS/notes",
        "/Applications/Notes.app/Contents/MacOS",
        "/Applications/.app/Contents/MacOS/notes",
        "/Applications/ .app/Contents/MacOS/notes",
        "Contents/MacOS/notes",
        "notes",
        "/",
        "",
    ] {
        assert_eq!(
            app_name(Some(Path::new(odd)), "Window"),
            "Window",
            "{odd:?}"
        );
    }
    assert_eq!(app_name(None, "Window"), "Window");
    assert_eq!(app_name(None, ""), "Dekto");
    assert_eq!(app_name(Some(Path::new("notes")), " \t"), "Dekto");
}

#[cfg(unix)]
#[test]
fn a_non_utf8_bundle_folder_falls_back_to_the_title() {
    use std::os::unix::ffi::OsStrExt;
    let mut path = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(b"/Applications/\xff.app"));
    path.push("Contents/MacOS/notes");
    assert_eq!(app_name(Some(&path), "Window"), "Window");
}

#[test]
fn environment_samples_after_a_js_stop_are_dropped_without_warnings() -> TestResult {
    let native = Headless::new()?;
    let root = native.root();
    let sample = |revision| dekto_core::EnvironmentSnapshot {
        revision,
        ..crate::initial_environment(root, 800.0, 600.0)
    };
    let printed = Arc::new(Printed::default());
    // `latched` forwards outputs to the real handler; `silent` drops them, so the
    // session stays Running after the engine has closed its environment slot.
    for latched in [true, false] {
        let mut session = observed_session(printed.clone());
        let handler = session.output_handler(native.handle());
        let (sender, stops) = mpsc::channel();
        session.start_with_output(
            options(
                "__dekto.acknowledge({version:__dekto.startup.version});__dekto.commit({bad:true})",
            ),
            native.handle(),
            move |output| {
                let stopped = matches!(output, Output::Stopped(_));
                if latched {
                    handler(output);
                }
                if stopped {
                    let _ = sender.send(());
                }
            },
        );
        stops.recv()?;
        for revision in 1..=20 {
            session.environment(sample(revision));
        }
        let lines = std::mem::take(&mut *printed.0.lock().unwrap());
        let warnings = lines
            .iter()
            .filter(|line| matches!(line, Line::Error(text) if text.starts_with("[warn]")))
            .count();
        assert_eq!(warnings, 0, "latched={latched}: {lines:?}");
        assert_eq!(matches!(session.phase, Phase::Failed(_)), latched);
        let outcome = if latched {
            Outcome::Failed
        } else {
            Outcome::Success
        };
        assert_eq!(session.finish(Ok(())), outcome);
    }
    // A sample a running engine refuses for a reason other than a stop still warns: an
    // element identity is no native root.
    let mut session = observed_session(printed.clone());
    session.start(
        options("__dekto.acknowledge({version:__dekto.startup.version})"),
        native.handle(),
    );
    let foreign = dekto_core::EnvironmentSnapshot {
        revision: 1,
        ..crate::initial_environment(
            dekto_core::NodeId::new(dekto_core::FIRST_NODE_ID)?,
            800.0,
            600.0,
        )
    };
    session.environment(foreign);
    assert!(matches!(
        printed.0.lock().unwrap().as_slice(),
        [Line::Error(text)] if text.starts_with("[warn] environment discarded: ")
    ));
    assert_eq!(session.finish(Ok(())), Outcome::Success);
    Ok(())
}
