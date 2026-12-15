use super::*;
use crate::{
    Error, SessionNumber,
    dev::guard_tests::guarded,
    refresh::tests::{Ends, ended},
    tests::stage::WATCHDOG,
};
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

fn no_refresh(_: Asked) {
    panic!("no refresh was asked for");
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
        serving.serve(
            &failing,
            |load| {
                let _ = entered.send(load.session.get());
                let _ = released.recv_timeout(WATCHDOG);
                Ok(())
            },
            no_refresh,
        );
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
        serving.serve(
            &failing,
            |load| {
                let session = load.session.get();
                let _ = served.send(session);
                Err(if session == 1 {
                    LoadError::Bundle(Error::Size)
                } else {
                    LoadError::Closed
                })
            },
            no_refresh,
        );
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
        loads.serve(
            &lines,
            |load| {
                let _ = session.send(load.session.get());
                loads.close();
                Ok(())
            },
            no_refresh,
        );
    });
    assert_eq!(sessions.try_iter().count(), 0);
    guarded("finishing", move || end.join().unwrap());
}

#[test]
fn a_waiting_refresh_gives_way_to_a_newer_one_and_to_a_load_but_never_takes_a_load_s_place() {
    let loads = Loads::default();
    let ends = Ends::new();
    loads.refresh(ends.ask(1));
    loads.refresh(ends.ask(2));
    assert_eq!(ends.take(), [ended(1, "Superseded")]);
    loads.put(load(7));
    assert_eq!(ends.take(), [ended(2, "Superseded")]);
    loads.refresh(ends.ask(3));
    assert_eq!(ends.take(), [ended(3, "Refused(LoadWaiting)")]);
    let lines = Lines::new();
    let (served, sessions) = mpsc::channel();
    // The load kept its place through all of it.
    loads.serve(
        &lines,
        |load| {
            let _ = served.send(load.session.get());
            Err(LoadError::Closed)
        },
        no_refresh,
    );
    assert_eq!(sessions.try_iter().collect::<Vec<_>>(), [7]);
    // The window takes no more loads, so nothing serves what is asked for now.
    loads.refresh(ends.ask(4));
    assert_eq!(ends.take(), [ended(4, "Stopped")]);
}

#[test]
fn a_refresh_that_waits_when_the_loads_end_is_stopped() {
    let loads = Loads::default();
    let ends = Ends::new();
    loads.refresh(ends.ask(1));
    loads.close();
    assert_eq!(ends.take(), [ended(1, "Stopped")]);
    loads.refresh(ends.ask(2));
    assert_eq!(ends.take(), [ended(2, "Stopped")]);
}

#[test]
fn the_newest_refresh_is_served_and_others_are_asked_for_meanwhile() {
    let loads = Arc::new(Loads::default());
    let lines = Lines::new();
    let ends = Ends::new();
    let (entered, entry) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let serving = loads.clone();
    let thread = std::thread::spawn(move || {
        serving.serve(
            &lines,
            |_| panic!("no load was asked for"),
            |asked| {
                let _ = entered.send(());
                let _ = released.recv_timeout(WATCHDOG);
                asked.end(RefreshEnd::Done { result: None });
            },
        );
    });
    loads.refresh(ends.ask(1));
    assert_eq!(entry.recv_timeout(WATCHDOG), Ok(()));
    // While one is read, and may be for ever, the slot is free.
    let asking = loads.clone();
    let (second, third) = (ends.ask(2), ends.ask(3));
    guarded("asking", move || {
        asking.refresh(second);
        asking.refresh(third);
    });
    assert_eq!(ends.take(), [ended(2, "Superseded")]);
    release.send(()).unwrap();
    assert_eq!(entry.recv_timeout(WATCHDOG), Ok(()));
    release.send(()).unwrap();
    loads.close();
    guarded("serving", move || thread.join().unwrap());
    assert_eq!(
        ends.take(),
        [
            ended(1, "Done { result: None }"),
            ended(3, "Done { result: None }")
        ]
    );
}
