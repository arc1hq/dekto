//! Windows beside the startup window (MW-1): the live decoder's `open_window` and
//! `close_window`, the per-root environment lane, `getEnvironment(root)` and the events
//! native posts on a window root.
use super::*;
use dekto_core::{
    EnvironmentError, EnvironmentSnapshot, EventKind, FIRST_NODE_ID, NodeId, Op, TitlebarHeight,
    WindowExtent, WindowSpec, WindowTitlebar,
};

/// A sample of `root` at `revision`.
fn sample(root: u64, revision: u64) -> EnvironmentSnapshot {
    EnvironmentSnapshot {
        root: NodeId::new(root).unwrap(),
        revision,
        ..sample_environment()
    }
}

fn extent(points: f64) -> WindowExtent {
    WindowExtent::new(points).unwrap()
}

#[test]
fn open_and_close_window_decode_to_the_ops_core_applies() -> TestResult {
    let batch = decoded_ops(
        "{op:'open_window',root:1,window:{width:480,height:360}},\
         {op:'open_window',root:2,window:{width:800.5,height:600,min_width:400,min_height:300,\
            resizable:false,closable:false,titlebar:{transparent:{height:52}}}},\
         {op:'open_window',root:3,window:{width:1,height:16777216,resizable:true,closable:true,\
            titlebar:'standard'}},\
         {op:'close_window',root:1}",
    )?;
    assert_eq!(
        batch.ops,
        [
            Op::OpenWindow {
                root: NodeId::new(1)?,
                window: WindowSpec::new(extent(480.0), extent(360.0)),
            },
            Op::OpenWindow {
                root: NodeId::new(2)?,
                window: WindowSpec {
                    width: extent(800.5),
                    height: extent(600.0),
                    min_width: Some(extent(400.0)),
                    min_height: Some(extent(300.0)),
                    resizable: false,
                    closable: false,
                    titlebar: WindowTitlebar::Transparent {
                        height: TitlebarHeight::new(52.0)?,
                    },
                },
            },
            Op::OpenWindow {
                root: NodeId::new(3)?,
                window: WindowSpec::new(extent(1.0), extent(16_777_216.0)),
            },
            Op::CloseWindow {
                root: NodeId::new(1)?,
            },
        ]
    );
    Ok(())
}

#[test]
fn a_window_decode_error_names_the_field() -> TestResult {
    let open = |window: &str| format!("{{op:'open_window',root:1,window:{window}}}");
    for (op, message) in [
        (
            open("{width:480}"),
            "ops[0].window.height: missing required field",
        ),
        (
            open("{width:0,height:360}"),
            "ops[0].window.width: 0 must be finite points above 0 and at most 16777216",
        ),
        (
            open("{width:480,height:360,min_height:16777217}"),
            "ops[0].window.min_height: 16777217 must be finite points above 0 and at most 16777216",
        ),
        (
            open("{width:480,height:360,min_width:null}"),
            "ops[0].window.min_width: expected number",
        ),
        (
            open("{width:480,height:360,resizable:0}"),
            "ops[0].window.resizable: expected boolean",
        ),
        (
            open("{width:480,height:360,minWidth:100}"),
            "ops[0].window.minWidth: unknown field",
        ),
        (
            open("{width:480,height:360,titlebar:'transparent'}"),
            "ops[0].window.titlebar: unknown variant",
        ),
        (
            open("{width:480,height:360,titlebar:'x'.repeat(1048576)}"),
            "ops[0].window.titlebar: string bytes budget exceeded",
        ),
        (
            open("{width:480,height:360,titlebar:{standard:null}}"),
            "ops[0].window.titlebar.standard: unknown field",
        ),
        (
            open("{width:480,height:360,titlebar:{transparent:[52]}}"),
            "ops[0].window.titlebar.transparent: expected object",
        ),
        (
            open("{width:480,height:360,titlebar:{transparent:{}}}"),
            "ops[0].window.titlebar.transparent.height: missing required field",
        ),
        (
            open("{width:480,height:360,titlebar:{transparent:{height:20}}}"),
            "ops[0].window.titlebar.transparent.height: 20 must be finite points in 28..=96",
        ),
        (open("[480,360]"), "ops[0].window: expected object"),
        (
            "{op:'open_window',root:1.5,window:{width:480,height:360}}".to_owned(),
            "ops[0].root: expected nonnegative safe integer",
        ),
        (
            "{op:'close_window'}".to_owned(),
            "ops[0].root: missing required field",
        ),
        (
            "{op:'close_window',root:1,window:{}}".to_owned(),
            "ops[0].window: unknown field",
        ),
    ] {
        let outputs = evaluate(&try_commit(&ops(&op), "error.message"))?;
        assert_eq!(console_text(&outputs), [message], "{op}");
        assert!(batches(&outputs).is_empty(), "{op}");
    }
    Ok(())
}

#[test]
fn the_lane_keeps_each_roots_latest_and_delivers_in_admission_order() -> TestResult {
    let inbox = transport::Inbox::new(16);
    inbox.environment.initialize(&sample_environment())?;
    assert!(inbox.environment.post(sample(1, 1))?);
    assert!(inbox.environment.post(sample(0, 1))?);
    assert!(inbox.environment.post(sample(2, 1))?);
    // A newer sample replaces the root's pending one and takes its place in line.
    assert!(inbox.environment.post(sample(1, 2))?);
    // Revisions are per root: equal or older ones of the same root are ignored.
    assert!(!inbox.environment.post(sample(1, 2))?);
    assert!(!inbox.environment.post(sample(0, 0))?);
    assert!(!inbox.park()?);
    let taken: Vec<_> = std::iter::from_fn(|| inbox.environment.take().unwrap())
        .map(|snapshot| (snapshot.root.get(), snapshot.revision))
        .collect();
    assert_eq!(taken, [(0, 1), (2, 1), (1, 2)]);
    // A taken root still refuses its stale revisions.
    assert!(!inbox.environment.post(sample(2, 1))?);
    // The last native root is admitted; an element identity is no root.
    assert!(inbox.environment.post(sample(FIRST_NODE_ID - 1, 1))?);
    assert!(matches!(
        inbox.environment.post(sample(FIRST_NODE_ID, 1)),
        Err(Error::Environment(EnvironmentError::Root))
    ));
    Ok(())
}

#[test]
fn a_full_lane_replaces_the_lowest_window_root_never_the_startup_root() -> TestResult {
    let inbox = transport::Inbox::new(16);
    inbox.environment.initialize(&sample_environment())?;
    let windows = u64::try_from(transport::MAX_ENVIRONMENT_ROOTS - 1)?;
    assert_eq!(windows, 31);
    for root in 1..=windows {
        assert!(inbox.environment.post(sample(root, 1))?);
    }
    let roots = |inbox: &transport::Inbox| -> Vec<u64> {
        std::iter::from_fn(|| inbox.environment.take().unwrap())
            .map(|snapshot| snapshot.root.get())
            .collect()
    };
    assert_eq!(
        inbox.environment.take()?.map(|taken| taken.root.get()),
        Some(1)
    );
    assert_eq!(
        inbox.environment.take()?.map(|taken| taken.root.get()),
        Some(2)
    );
    // Taken roots make room first, lowest first; then the lowest pending root.
    for root in 32..=34 {
        assert!(inbox.environment.post(sample(root, 1))?);
    }
    assert!(inbox.environment.post(sample(0, 1))?);
    let expected: Vec<u64> = (4..=34).chain([0]).collect();
    assert_eq!(roots(&inbox), expected);
    // Roots 1 to 3 are forgotten, so their revisions start over; 34 is still held.
    assert!(inbox.environment.post(sample(3, 1))?);
    assert!(!inbox.environment.post(sample(34, 1))?);
    Ok(())
}

#[test]
fn get_environment_reads_each_roots_latest_snapshot() -> TestResult {
    let mut running = Running::start(options(
        r"
        const probe = (...roots) => roots.map(root => {
            try {
                const snapshot = __dekto.getEnvironment(root);
                return `${snapshot.root}:${snapshot.revision}`;
            } catch (error) {
                return error.code;
            }
        }).join(' ');
        __dekto.listenEnvironment(snapshot => console.log(
            snapshot.root,
            snapshot === __dekto.getEnvironment(snapshot.root) && Object.isFrozen(snapshot),
            probe(undefined, 0, 1, 2),
        ));
        console.log(probe(undefined, 0, 1));
    ",
    ));
    let mut lines = running.settled();
    // One delivery at a time, so each line shows the caches after exactly one.
    for (root, revision) in [(1, 3), (0, 1), (1, 4), (2, 1), (0, 2)] {
        running.handle.environment(sample(root, revision))?;
        lines.extend(running.settled());
    }
    running.stop();
    assert_eq!(
        lines,
        [
            "0:0 0:0 invalid_argument",
            "1 true 0:0 0:0 1:3 invalid_argument",
            // Revisions are per root: the startup root's 1 follows window 1's 3.
            "0 true 0:1 0:1 1:3 invalid_argument",
            "1 true 0:1 0:1 1:4 invalid_argument",
            "2 true 0:1 0:1 1:4 2:1",
            "0 true 0:2 0:2 1:4 2:1",
        ]
    );
    Ok(())
}

#[test]
fn get_environment_refuses_a_root_no_snapshot_reached() -> TestResult {
    let mut running = Running::start(options(
        r"
        const probe = (...roots) => roots.map(root => {
            try {
                const snapshot = __dekto.getEnvironment(root);
                return `${snapshot.root}:${snapshot.revision}`;
            } catch (error) {
                return `${error instanceof Error}/${error.code}/${Object.keys(error)}`;
            }
        }).join(' ');
        __dekto.listenEnvironment(snapshot => console.log(snapshot.root, probe(1, 2)));
        console.log(probe(undefined, 0, 1, '0', null, 0.5, -1, 65536));
    ",
    ));
    let refused = "true/invalid_argument/code";
    assert_eq!(
        running.settled(),
        [format!(
            "0:0 0:0 {refused} {refused} {refused} {refused} {refused} {refused}"
        )]
    );
    // The JS cache holds the same number of roots as the lane; past it, the lowest
    // window root is forgotten.
    let windows = u64::try_from(transport::MAX_ENVIRONMENT_ROOTS)?;
    let mut lines = Vec::new();
    for root in 1..=windows {
        running.handle.environment(sample(root, 1))?;
        lines.extend(running.settled());
    }
    running.stop();
    assert_eq!(lines[30], "31 1:1 2:1");
    assert_eq!(lines[31], format!("32 {refused} 2:1"));
    Ok(())
}

#[test]
fn request_close_and_window_key_on_a_window_root_reach_js() -> TestResult {
    let mut running = Running::start(options(
        "__dekto.listen({event(event) { console.log(JSON.stringify(event)); }, fatal() {}});",
    ));
    for kind in [EventKind::WindowKey, EventKind::RequestClose] {
        running.handle.event(Event {
            node: NodeId::new(1)?,
            kind,
        })?;
    }
    let lines = running.settled();
    running.stop();
    assert_eq!(
        lines,
        [
            r#"{"node":1,"kind":"window_key","priority":"discrete"}"#,
            r#"{"node":1,"kind":"request_close","priority":"discrete"}"#,
        ]
    );
    Ok(())
}
