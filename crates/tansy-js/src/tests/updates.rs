//! Host interface 4: the update status cache JS reads before its bundle runs, and the
//! one delivery per different status native posts later.
use super::*;

fn stored(sequence: u64, trial: bool) -> RunningPackage {
    RunningPackage {
        kind: PackageKind::Stored,
        sequence,
        trial,
    }
}

fn status(running: RunningPackage, pending: Option<u64>, check: UpdateCheck) -> UpdateStatus {
    UpdateStatus::new(running, pending, check).unwrap()
}

/// Logs the status JSON, then each later delivery as `change <json>`.
const LOGS_UPDATES: &str = r"
    const show = status => JSON.stringify(status);
    console.log(show(__tansy.getUpdates()));
    __tansy.listenUpdates(status => console.log('change ' + show(status)));
";

/// A spawned runtime and the outputs it sends.
struct Running {
    handle: Handle,
    outputs: Receiver<Output>,
    /// What the bundle logged before it was ready.
    evaluated: Vec<String>,
}

impl Running {
    fn spawn(source: &str, updates: UpdateFeed) -> Self {
        let (sender, outputs) = mpsc::channel();
        let handle = spawn(
            Options {
                updates,
                ..options(source)
            },
            move |output| {
                let _ = sender.send(output);
            },
        )
        .unwrap();
        let mut evaluated = Vec::new();
        loop {
            match outputs.recv().unwrap() {
                Output::Ready => break,
                Output::Console { text, .. } => evaluated.push(text),
                _ => {}
            }
        }
        Self {
            handle,
            outputs,
            evaluated,
        }
    }

    /// The console lines JS wrote by the time it is quiescent again: a heap answer comes
    /// only once the runtime has parked with nothing pending.
    fn settled(&mut self) -> Vec<String> {
        self.handle.collected_heap().unwrap().recv().unwrap();
        let mut lines = std::mem::take(&mut self.evaluated);
        lines.extend(self.outputs.try_iter().filter_map(|output| match output {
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

#[test]
fn the_cache_holds_the_feed_s_status_before_the_bundle_runs() -> TestResult {
    let feed = UpdateFeed::new(status(stored(7, true), None, UpdateCheck::None));
    let outputs = evaluate_options(Options {
        updates: feed,
        ..options(
            r"
            const status = __tansy.getUpdates();
            console.log(JSON.stringify(status));
            console.log(Object.isFrozen(status), Object.isFrozen(status.running));
            console.log(status === __tansy.getUpdates());
            console.log(Object.keys(status).join(), Object.keys(status.running).join());
            ",
        )
    })?;
    assert_eq!(
        console_text(&outputs),
        [
            r#"{"running":{"kind":"stored","sequence":7,"trial":true},"pending":null,"check":"none"}"#,
            "true true",
            "true",
            "running,pending,check kind,sequence,trial",
        ]
    );
    Ok(())
}

#[test]
fn a_runtime_without_a_feed_of_its_own_sees_the_status_of_a_runner_without_updates() -> TestResult {
    let outputs = evaluate("console.log(JSON.stringify(__tansy.getUpdates()));")?;
    assert_eq!(
        console_text(&outputs),
        [
            r#"{"running":{"kind":"embedded","sequence":0,"trial":false},"pending":null,"check":"none"}"#
        ]
    );
    assert_eq!(UpdateStatus::default(), UpdateStatus::OFF);
    Ok(())
}

#[test]
fn every_check_state_and_a_pending_sequence_reach_js_by_name() -> TestResult {
    let cases = [
        (UpdateCheck::None, "none"),
        (UpdateCheck::Checking, "checking"),
        (UpdateCheck::Installed, "installed"),
        (UpdateCheck::NothingNewer, "nothing_newer"),
        (UpdateCheck::Failed, "failed"),
    ];
    for (check, name) in cases {
        let running = RunningPackage {
            kind: PackageKind::Embedded,
            sequence: MAX_STATUS_SEQUENCE,
            trial: false,
        };
        let feed = UpdateFeed::new(status(running, Some(MAX_STATUS_SEQUENCE), check));
        let outputs = evaluate_options(Options {
            updates: feed,
            ..options(
                r"
                const status = __tansy.getUpdates();
                console.log(status.check, status.running.kind,
                    Number.isSafeInteger(status.running.sequence) && status.running.sequence === status.pending);
                ",
            )
        })?;
        assert_eq!(console_text(&outputs), [format!("{name} embedded true")]);
    }
    Ok(())
}

#[test]
fn a_sequence_a_js_number_cannot_hold_exactly_is_refused() {
    let above = MAX_STATUS_SEQUENCE + 1;
    assert_eq!(
        UpdateStatus::new(stored(above, false), None, UpdateCheck::None),
        Err(UpdateStatusError::Sequence(above))
    );
    assert_eq!(
        UpdateStatus::new(stored(1, false), Some(u64::MAX), UpdateCheck::Installed),
        Err(UpdateStatusError::Sequence(u64::MAX))
    );
    let at_most = status(
        stored(MAX_STATUS_SEQUENCE, false),
        Some(MAX_STATUS_SEQUENCE),
        UpdateCheck::Installed,
    );
    assert_eq!(at_most.running(), stored(MAX_STATUS_SEQUENCE, false));
    assert_eq!(at_most.pending(), Some(MAX_STATUS_SEQUENCE));
    assert_eq!(at_most.check(), UpdateCheck::Installed);
}

#[test]
fn a_status_posted_before_the_runtime_starts_is_its_initial_status_not_a_change() {
    let feed = UpdateFeed::new(status(stored(4, false), None, UpdateCheck::Checking));
    let installed = status(stored(4, false), Some(5), UpdateCheck::Installed);
    feed.post(installed).unwrap();
    let mut running = Running::spawn(LOGS_UPDATES, feed.clone());
    let lines = running.settled();
    running.stop();
    assert_eq!(
        lines,
        [
            r#"{"running":{"kind":"stored","sequence":4,"trial":false},"pending":5,"check":"installed"}"#
        ]
    );
    assert_eq!(feed.status(), installed);
}

#[test]
fn each_different_status_wakes_parked_js_once_and_an_equal_one_not_at_all() {
    let checking = status(stored(4, false), None, UpdateCheck::Checking);
    let feed = UpdateFeed::new(checking);
    let mut running = Running::spawn(LOGS_UPDATES, feed.clone());
    assert_eq!(running.settled().len(), 1, "the initial status only");
    let installed = status(stored(4, false), Some(5), UpdateCheck::Installed);
    feed.post(installed).unwrap();
    let change = r#"change {"running":{"kind":"stored","sequence":4,"trial":false},"pending":5,"check":"installed"}"#;
    assert_eq!(running.settled(), [change]);
    feed.post(installed).unwrap();
    assert_eq!(running.settled(), Vec::<String>::new());
    // Two posts before JS takes either are one change: the newest.
    feed.post(checking).unwrap();
    let failed = status(stored(4, false), None, UpdateCheck::Failed);
    feed.post(failed).unwrap();
    assert_eq!(
        running.settled(),
        [
            r#"change {"running":{"kind":"stored","sequence":4,"trial":false},"pending":null,"check":"failed"}"#
        ]
    );
    running.stop();
}

#[test]
fn a_delivered_status_replaces_the_cache_frozen_even_without_a_listener() {
    let feed = UpdateFeed::new(status(stored(6, true), None, UpdateCheck::None));
    let mut running = Running::spawn(
        r"
        __tansy.listen({event() {
            const status = __tansy.getUpdates();
            console.log(status.running.trial, Object.isFrozen(status), Object.isFrozen(status.running));
        }, fatal() {}});
        ",
        feed.clone(),
    );
    feed.post(status(stored(6, false), None, UpdateCheck::None))
        .unwrap();
    assert_eq!(running.settled(), Vec::<String>::new());
    // Read in a later native turn: the cache already holds the delivered status.
    running
        .handle
        .event(Event {
            node: tansy_core::NodeId::new(1).unwrap(),
            kind: tansy_core::EventKind::Press,
        })
        .unwrap();
    assert_eq!(running.settled(), ["false true true"]);
    running.stop();
}

#[test]
fn listen_updates_takes_only_a_function_and_keeps_the_previous_one() {
    let feed = UpdateFeed::new(status(stored(2, true), None, UpdateCheck::None));
    let mut running = Running::spawn(
        r"
        __tansy.listenUpdates(status => console.log('kept', status.running.trial));
        for (const listener of [null, {}, 1, 'f']) {
            try { __tansy.listenUpdates(listener); }
            catch (error) { console.log(error instanceof TypeError, error.message); }
        }
        ",
        feed.clone(),
    );
    feed.post(status(stored(2, false), None, UpdateCheck::None))
        .unwrap();
    let refused = "true listenUpdates requires a function";
    assert_eq!(
        running.settled(),
        [refused, refused, refused, refused, "kept false"]
    );
    running.stop();
}

#[test]
fn the_host_members_of_interface_4_are_immutable() -> TestResult {
    let outputs = evaluate(
        r"
        for (const key of ['getUpdates', 'listenUpdates', 'applyUpdate']) {
            const descriptor = Object.getOwnPropertyDescriptor(__tansy, key);
            console.log(key, typeof descriptor.value, descriptor.writable, descriptor.configurable);
        }
        ",
    )?;
    assert_eq!(
        console_text(&outputs),
        [
            "getUpdates function false false",
            "listenUpdates function false false",
            "applyUpdate function false false"
        ]
    );
    Ok(())
}

#[test]
fn a_stopped_runtime_takes_no_more_status() {
    let feed = UpdateFeed::new(status(stored(3, false), None, UpdateCheck::Checking));
    let running = Running::spawn(LOGS_UPDATES, feed.clone());
    running.stop();
    assert!(matches!(
        feed.post(status(stored(3, false), None, UpdateCheck::Failed)),
        Err(Error::Stopped)
    ));
}

/// Records each request to try a pending package, and takes it when `takes` says so.
struct Requests {
    seen: Mutex<Vec<u64>>,
    takes: bool,
}

impl Apply for Requests {
    fn request(&self, pending: u64, check: UpdateCheck) -> bool {
        assert_ne!(check, UpdateCheck::Checking);
        self.seen.lock().unwrap().push(pending);
        self.takes
    }
}

/// What `__tansy.applyUpdate()` returns in a session whose feed starts as `initial` and
/// sends to an applier that `takes` or refuses, and the sequences that applier was asked.
fn apply_once(initial: UpdateStatus, takes: bool) -> (Vec<String>, Vec<u64>) {
    let requests = Arc::new(Requests {
        seen: Mutex::default(),
        takes,
    });
    let feed = UpdateFeed::applying(initial, requests.clone());
    let outputs = evaluate_options(Options {
        updates: feed,
        ..options("console.log(String(__tansy.applyUpdate()));")
    })
    .unwrap();
    let returned = console_text(&outputs)
        .into_iter()
        .map(str::to_owned)
        .collect();
    let seen = requests.seen.lock().unwrap().clone();
    (returned, seen)
}

#[test]
fn apply_update_asks_native_for_the_pending_package_and_returns_its_answer() {
    let installed = status(stored(4, false), Some(5), UpdateCheck::Installed);
    assert_eq!(
        apply_once(installed, true),
        (vec!["true".to_owned()], vec![5])
    );
    // Native refuses: an apply was already asked for in this process, say.
    assert_eq!(
        apply_once(installed, false),
        (vec!["false".to_owned()], vec![5])
    );
    // No source, but a package left pending by an earlier launch.
    let embedded = RunningPackage {
        kind: PackageKind::Embedded,
        sequence: 1,
        trial: false,
    };
    let left = status(embedded, Some(5), UpdateCheck::None);
    assert_eq!(apply_once(left, true), (vec!["true".to_owned()], vec![5]));
}

#[test]
fn apply_update_is_refused_without_asking_native_when_nothing_can_be_applied() {
    let refusals = [
        // Nothing pending.
        status(stored(4, false), None, UpdateCheck::NothingNewer),
        // The session runs a trial.
        status(stored(5, true), Some(6), UpdateCheck::None),
        // The check is still running.
        status(stored(4, false), Some(5), UpdateCheck::Checking),
        // A runner without update settings.
        UpdateStatus::OFF,
    ];
    for refused in refusals {
        assert_eq!(
            apply_once(refused, true),
            (vec!["false".to_owned()], vec![]),
            "{refused:?}"
        );
    }
    // A feed nobody applies from: a runner without update settings, `--dev`, or a session
    // that replaced another.
    let installed = status(stored(4, false), Some(5), UpdateCheck::Installed);
    let outputs = evaluate_options(Options {
        updates: UpdateFeed::new(installed),
        ..options("console.log(String(__tansy.applyUpdate()));")
    })
    .unwrap();
    assert_eq!(console_text(&outputs), ["false"]);
}

#[test]
fn apply_update_reads_the_newest_status_not_the_one_the_session_started_with() {
    let requests = Arc::new(Requests {
        seen: Mutex::default(),
        takes: true,
    });
    let feed = UpdateFeed::applying(
        status(stored(4, false), None, UpdateCheck::Checking),
        requests.clone(),
    );
    let mut running = Running::spawn(
        "__tansy.listenUpdates(() => console.log('applied ' + __tansy.applyUpdate()));\
         console.log('before ' + __tansy.applyUpdate());",
        feed.clone(),
    );
    assert_eq!(running.settled(), ["before false"]);
    feed.post(status(stored(4, false), Some(5), UpdateCheck::Installed))
        .unwrap();
    assert_eq!(running.settled(), ["applied true"]);
    assert_eq!(*requests.seen.lock().unwrap(), [5]);
    running.stop();
    // A stopped session asks for nothing.
    assert!(!feed.request_apply());
    assert_eq!(*requests.seen.lock().unwrap(), [5]);
}
