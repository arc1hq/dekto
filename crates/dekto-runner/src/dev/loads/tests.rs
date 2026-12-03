use super::*;
use crate::{Error, SessionNumber, dev::guard_tests::guarded, tests::stage::WATCHDOG};
use std::{
    num::NonZeroU64,
    sync::{Arc, mpsc},
};

fn load(session: u64) -> Load {
    Load {
        session: SessionNumber::new(NonZeroU64::new(session).unwrap()),
        bundle: "app.js".into(),
        assets: None,
    }
}

/// Every line waiting in `lines`, which end.
fn drain(lines: &Lines) -> String {
    let writing = lines.clone();
    let writer = std::thread::spawn(move || {
        let mut output = Vec::new();
        writing.write_to(&mut output).unwrap();
        String::from_utf8(output).unwrap()
    });
    let ending = lines.clone();
    guarded("finishing", move || ending.finish(None));
    guarded("the writer", move || writer.join().unwrap())
}

#[test]
fn the_newest_load_is_served_and_the_ones_before_it_are_not() {
    let loads = Arc::new(Loads::default());
    let lines = Lines::new();
    loads.put(load(1));
    loads.put(load(2));
    let (entered, entry) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let serving = loads.clone();
    let failing = lines.clone();
    let thread = std::thread::spawn(move || {
        serving.serve(&failing, |load| {
            let _ = entered.send(load.session.get());
            let _ = released.recv_timeout(WATCHDOG);
            Ok(())
        });
    });
    assert_eq!(entry.recv_timeout(WATCHDOG), Ok(2));
    // While one is being read, the newest again replaces the others.
    for session in 3..=5 {
        loads.put(load(session));
    }
    release.send(()).unwrap();
    assert_eq!(entry.recv_timeout(WATCHDOG), Ok(5));
    loads.put(load(6));
    loads.close();
    loads.put(load(7));
    release.send(()).unwrap();
    guarded("serving", move || thread.join().unwrap());
    assert!(entry.try_recv().is_err());
    assert_eq!(drain(&lines), "");
}

#[test]
fn a_bundle_that_cannot_be_read_is_reported_and_a_closed_window_ends_the_loads() {
    let loads = Arc::new(Loads::default());
    let lines = Lines::new();
    loads.put(load(1));
    let (served, sessions) = mpsc::channel();
    let serving = loads.clone();
    let failing = lines.clone();
    let thread = std::thread::spawn(move || {
        serving.serve(&failing, |load| {
            let session = load.session.get();
            let _ = served.send(session);
            Err(if session == 1 {
                LoadError::Bundle(Error::Size)
            } else {
                LoadError::Closed
            })
        });
    });
    assert_eq!(sessions.recv_timeout(WATCHDOG), Ok(1));
    loads.put(load(2));
    guarded("serving", move || thread.join().unwrap());
    assert_eq!(
        drain(&lines),
        "{\"type\":\"load_failed\",\"session\":1,\"message\":\"bundle exceeds 32 MiB\"}\n"
    );
}

#[test]
fn a_load_waits_for_the_kept_lines_of_the_ones_before_it() {
    let loads = Arc::new(Loads::default());
    let lines = Lines::new();
    let stack = "x".repeat(60_000);
    for _ in 0..60 {
        lines.keep(Message::exception(
            1,
            None,
            String::new(),
            stack.clone(),
            false,
        ));
    }
    loads.put(load(1));
    // Its CLI reads nothing and goes: the load, here to be served since before that, is not.
    let ending = lines.clone();
    let end = std::thread::spawn(move || ending.finish(None));
    let (session, sessions) = mpsc::channel();
    guarded("serving", move || {
        loads.serve(&lines, |load| {
            let _ = session.send(load.session.get());
            loads.close();
            Ok(())
        });
    });
    assert_eq!(sessions.try_iter().count(), 0);
    guarded("finishing", move || end.join().unwrap());
}
