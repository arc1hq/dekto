//! QUIT-2 in whole sessions: a real bundle's quit listener, the real gate and Dekto's own
//! alert, in the main window of a process. The question goes to the app's JS thread and the
//! answer comes back through the production wiring.
use super::{
    TestResult, options,
    reports::{bundle, watched},
    single_session,
    stage::{Single, Stage, WATCHDOG},
    stops::REJECTED,
    uncaught::MOUNT,
};
use crate::Outcome;
use dekto_core::QuitRequestId;
use dekto_gpui::headless::{Headless, MainWindowCall, StatusRow};
use dekto_js::Output;
use std::sync::{atomic::Ordering, mpsc};

/// The repeat time of a held Cmd-Q, after which the next press counts.
const NEXT_PRESS: u64 = 1_000;

/// How long JS has to take a question.
const DELIVERY: u64 = 2_000;

/// Sets `body` as the app's quit listener. Each call logs `asked` first, and `answered` from
/// a later task, so once a listener that decided at once is reported `answered`, native has
/// its answer.
fn listening(body: &str) -> String {
    format!(
        "__dekto.quitRequests(()=>{{console.log('asked');
            setTimeout(()=>console.log('answered'));{body}}});"
    )
}

/// Loads `source` after [`MOUNT`], and waits until its script has run and the window shows
/// what it mounted: until then the window's own menu actions reach no session.
fn mounted(stage: &mut Stage, source: &str) -> u64 {
    let app = stage.load(&format!("{MOUNT}{source}"));
    stage.wait(app, "loaded");
    stage.wait(app, "applied");
    app
}

/// The title of the alert that is up, without the app's name.
fn alert(stage: &Stage) -> Option<String> {
    let title = stage.native.pending_alert()?.title;
    Some(match title.split_once("” ") {
        Some((_, said)) => said.into(),
        None => title,
    })
}

/// How often `session` reported `what`.
fn times(stage: &Stage, session: u64, what: &str) -> usize {
    stage
        .of(session)
        .iter()
        .filter(|seen| *seen == what)
        .count()
}

#[test]
fn the_app_accepts_and_quits_as_successful() -> TestResult {
    let mut stage = Stage::open()?;
    let app = mounted(&mut stage, &listening("return Promise.resolve(true);"));
    stage.native.choose_close_window();
    assert_eq!(stage.wait_exit(), Outcome::Success);
    assert_eq!(times(&stage, app, "log: asked"), 1);
    assert_eq!(alert(&stage), None);
    Ok(())
}

#[test]
fn the_close_button_leaves_the_window_open_while_the_app_decides() -> TestResult {
    let mut stage = Stage::open()?;
    mounted(&mut stage, &listening("return true;"));
    assert!(!stage.native.press_close_button());
    assert_eq!(stage.wait_exit(), Outcome::Success);
    Ok(())
}

#[test]
fn the_app_refuses_goes_on_and_accepts_the_next_request() -> TestResult {
    let mut stage = Stage::open()?;
    let app = mounted(
        &mut stage,
        &format!("let asked=0;{}", listening("return ++asked===2;")),
    );
    stage.native.choose_close_window();
    stage.wait(app, "log: answered");
    // Nothing is open any more: the delivery time ends and no alert follows.
    stage.native.advance_clock(DELIVERY);
    assert!(!stage.native.stopped());
    assert_eq!(alert(&stage), None);
    stage.native.choose_close_window();
    assert_eq!(stage.wait_exit(), Outcome::Success);
    assert_eq!(times(&stage, app, "log: asked"), 2);
    Ok(())
}

/// A bundle without a listener and one that took its listener away both quit in the call that
/// asks, with no JS in between.
#[test]
fn an_app_without_a_listener_quits_at_once() -> TestResult {
    for source in [
        "",
        "__dekto.quitRequests(()=>false);__dekto.quitRequests(null);",
    ] {
        let mut stage = Stage::open()?;
        mounted(&mut stage, source);
        stage.native.choose_close_window();
        assert!(stage.native.stopped(), "{source}");
        assert_eq!(stage.wait_exit(), Outcome::Success);
    }
    Ok(())
}

/// JS never takes the question, native takes it back, and the person decides in Dekto's
/// alert; a question JS got no chance to see is never shown to it.
#[test]
fn an_app_in_an_endless_loop_gets_dekto_s_alert_and_quit_anyway_ends_it() -> TestResult {
    let mut stage = Stage::open()?;
    let app = mounted(
        &mut stage,
        &format!(
            "{}setTimeout(()=>{{console.log('looping');for(;;);}});",
            listening("return true;")
        ),
    );
    stage.wait(app, "log: looping");
    stage.native.choose_close_window();
    assert_eq!(alert(&stage), None);
    stage.native.advance_clock(DELIVERY);
    assert_eq!(alert(&stage).as_deref(), Some("is not responding."));
    stage.native.answer_alert("Cancel");
    assert!(!stage.native.stopped());
    // The next press asks again, and has the same end.
    stage.native.choose_close_window();
    stage.native.advance_clock(DELIVERY);
    assert_eq!(alert(&stage).as_deref(), Some("is not responding."));
    stage.native.answer_alert("Quit Anyway");
    assert!(stage.native.stopped());
    assert_eq!(stage.wait_exit(), Outcome::Success);
    assert_eq!(times(&stage, app, "log: asked"), 0);
    Ok(())
}

/// JS took the question and is stuck in it: the app has all the time it wants until the
/// person asks again.
#[test]
fn a_listener_in_an_endless_loop_gets_dekto_s_alert_at_the_next_press() -> TestResult {
    let mut stage = Stage::open()?;
    let app = mounted(&mut stage, &listening("for(;;);"));
    stage.native.choose_close_window();
    stage.wait(app, "log: asked");
    stage.native.advance_clock(DELIVERY);
    assert_eq!(alert(&stage), None);
    stage.native.choose_close_window();
    assert_eq!(alert(&stage).as_deref(), Some("has not finished closing."));
    stage.native.answer_alert("Quit Anyway");
    assert_eq!(stage.wait_exit(), Outcome::Success);
    Ok(())
}

/// The whole of what an editor does: its alert, then a stored draft, then the decision. The
/// alert the app had up when the person asked has ended by then, so the second is not refused
/// as `busy`.
#[test]
fn the_listener_s_alert_replaces_the_app_s_own_and_decides() -> TestResult {
    const SAVE: &str =
        "{root:0,title:'Save?',buttons:[{text:'Discard'},{text:'Stay'}],level:'info'}";
    for (choice, quits) in [("Discard", true), ("Stay", false)] {
        let mut stage = Stage::open()?;
        let app = mounted(
            &mut stage,
            &format!(
                "__dekto.alert({{root:0,title:'First',buttons:[{{text:'OK'}}],level:'info'}})
                .then((result)=>console.log('first '+result.kind));
            __dekto.quitRequests(async()=>{{
                console.log('asked');
                const asking=__dekto.alert({SAVE});
                console.log('showing');
                const chosen=await asking;
                __dekto.storage({{op:'set',keys:['draft'],values:['kept']}});
                await new Promise((resolve)=>setTimeout(resolve));
                console.log(__dekto.storage({{op:'get',keys:['draft']}}).join());
                setTimeout(()=>console.log('answered'));
                return chosen.index===0;
            }});"
            ),
        );
        stage.native.settle();
        assert_eq!(alert(&stage).as_deref(), Some("First"));
        // The sheet withdraws Close Window; a quit still asks.
        assert!(!stage.native.press_close_button());
        stage.wait(app, "log: showing");
        let reports = stage.of(app);
        let at = |what: &str| reports.iter().position(|report| report == what);
        assert!(at("log: first dismissed").is_some(), "{reports:?}");
        assert!(at("log: first dismissed") < at("log: asked"), "{reports:?}");
        // The test platform cannot end a prompt, so the first is still the oldest; its late
        // answer reaches nothing.
        stage.native.answer_alert("OK");
        assert_eq!(alert(&stage).as_deref(), Some("Save?"));
        stage.native.answer_alert(choice);
        if quits {
            assert_eq!(stage.wait_exit(), Outcome::Success);
        } else {
            stage.wait(app, "log: answered");
            stage.native.settle();
            assert!(!stage.native.stopped());
        }
        assert_eq!(times(&stage, app, "log: kept"), 1);
    }
    Ok(())
}

/// How long a menu-bar-only app waits for a status item before it shows its own.
const FALLBACK_WAIT: u64 = 1_000;

/// Chooses Quit, the last row of the status item a menu-bar-only app shows of itself.
fn quit_from_the_menu_bar(stage: &mut Stage) {
    let shown = stage.native.status_items();
    let Some(StatusRow::Item { tag: Some(tag), .. }) = shown[0].menu.last() else {
        panic!("a Quit row: {shown:?}")
    };
    stage.native.select_status(*tag);
}

/// A menu-bar-only app's window is hidden most of the time, and its quit comes from the
/// status item then. The listener's alert is a sheet on that window, so the window is back
/// on screen before the app is asked, and a second time after the app stayed.
#[test]
fn a_menu_bar_app_whose_window_is_hidden_is_asked_and_answers_in_its_alert() -> TestResult {
    let mut stage = Stage::open_menu_bar_app()?;
    let app = mounted(
        &mut stage,
        "let asked=0;__dekto.quitRequests(async()=>{
            const turn=++asked;
            console.log('asked '+turn);
            const asking=__dekto.alert({root:0,title:'Save?',
                buttons:[{text:'Discard'},{text:'Stay'}],level:'info'});
            console.log('showing '+turn);
            const chosen=await asking;
            setTimeout(()=>console.log('answered '+turn));
            return chosen.index===0;
        });",
    );
    stage.native.advance_clock(FALLBACK_WAIT);
    for (turn, choice) in [(1, "Stay"), (2, "Discard")] {
        // Hiding asks nothing.
        stage.native.choose_close_window();
        assert_eq!(
            stage.native.take_main_window_calls(),
            [MainWindowCall::Hide, MainWindowCall::GiveFront]
        );
        assert_eq!(times(&stage, app, &format!("log: asked {turn}")), 0);
        quit_from_the_menu_bar(&mut stage);
        // In the call that asks, so before any JS ran.
        assert_eq!(
            stage.native.take_main_window_calls(),
            [MainWindowCall::Unhide, MainWindowCall::Show]
        );
        stage.wait(app, &format!("log: showing {turn}"));
        stage.native.settle();
        assert_eq!(alert(&stage).as_deref(), Some("Save?"));
        assert!(!stage.native.stopped());
        stage.native.answer_alert(choice);
        if choice == "Stay" {
            stage.wait(app, "log: answered 1");
            stage.native.advance_clock(DELIVERY);
            assert!(!stage.native.stopped());
        }
    }
    assert_eq!(stage.wait_exit(), Outcome::Success);
    Ok(())
}

/// An exception ends the app while the question is open: the window says so, and what the
/// listener decides later reaches nothing. The next request quits at once.
#[test]
fn an_app_that_stops_while_asked_is_asked_no_more() -> TestResult {
    let process = watched(|output| {
        matches!(
            output,
            Output::Ready | Output::Exception { .. } | Output::QuitAnswer { .. }
        )
    });
    let source = format!(
        "{MOUNT}{}",
        listening(
            "setTimeout(()=>{throw Error('late')});
             return new Promise((resolve)=>setTimeout(()=>resolve(true),1));"
        )
    );
    let mut single = Single::open(process.settings, bundle(&source), None)?;
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    single.native.choose_close_window();
    // The exception, then the answer of an engine that goes on.
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert!(single.native.stop_notice().is_some());
    process.signals.recv_timeout(WATCHDOG)?;
    single.native.settle();
    assert!(!single.native.stopped());
    single.native.choose_close_window();
    assert!(single.native.stopped());
    assert_eq!(single.outcome(), Outcome::Failed);
    Ok(())
}

/// Under `dekto dev` the window keeps a stopped app's frame with no notice, so nothing but
/// the flag keeps native from asking it: neither a listener it had nor one it sets later.
#[test]
fn a_failed_session_s_listener_is_not_asked() -> TestResult {
    let listener = listening("return false;");
    for (ends, last) in [
        // The engine goes on after an exception, and so does the listener.
        (
            "setTimeout(()=>{setTimeout(()=>console.log('last'));throw Error('boom');});"
                .to_owned(),
            "log: last",
        ),
        // Or the app takes it away and sets another.
        (
            "setTimeout(()=>{setTimeout(()=>{__dekto.quitRequests(null);
                setTimeout(()=>{__dekto.quitRequests(()=>false);console.log('last');});});
                throw Error('boom');});"
                .to_owned(),
            "log: last",
        ),
        // Its JS never returns to hear that the window refused its commit.
        (
            format!("setTimeout(()=>{{{REJECTED}console.log('looping');for(;;);}});"),
            "stopped: ",
        ),
        (
            "setTimeout(()=>{try{__dekto.commit({bad:true})}catch{}});".into(),
            "stopped: ",
        ),
    ] {
        let mut stage = Stage::open()?;
        let app = mounted(&mut stage, &format!("{listener}{ends}"));
        stage.wait_prefix(app, last);
        stage.native.settle();
        stage.native.choose_close_window();
        assert!(stage.native.stopped(), "{ends}");
        assert_eq!(times(&stage, app, "log: asked"), 0, "{ends}");
    }
    Ok(())
}

/// The app fails after native saw its listener and before native asks. No press can be timed
/// into that gap, so the test plays the window. JS never takes the question, and native gets
/// it back instead of hearing that the app has it.
#[test]
fn a_question_asked_just_as_the_app_fails_is_taken_back() -> TestResult {
    let native = Headless::new()?;
    let mut session = single_session();
    let (sender, looping) = mpsc::channel();
    session.start_with_output(
        options("console.log('looping');for(;;);"),
        native.handle(),
        move |output| {
            if matches!(output, Output::Console { .. }) {
                let _ = sender.send(());
            }
        },
    );
    looping.recv_timeout(WATCHDOG)?;
    session.outputs.failed.store(true, Ordering::Release);
    session.ask_quit(QuitRequestId::FIRST);
    assert!(session.take_back_quit(QuitRequestId::FIRST));
    assert_eq!(session.finish(Ok(())), Outcome::Failed);
    // Nor does the app of a session that ended answer.
    assert!(session.take_back_quit(QuitRequestId::FIRST));
    Ok(())
}

/// The session the question went to is replaced while its listener decides. Its answer
/// reaches nothing, and the next request asks the new session's app.
#[test]
fn a_reload_while_asked_drops_the_question_and_the_old_answer() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    mounted(
        &mut stage,
        "__dekto.quitRequests(()=>{console.log('asked');console.log('hold');return true;});",
    );
    stage.native.choose_close_window();
    held.wait();
    let new = mounted(&mut stage, &listening("return true;"));
    held.release();
    stage.join_replaced();
    stage.native.advance_clock(DELIVERY);
    assert!(!stage.native.stopped());
    assert_eq!(alert(&stage), None);
    assert_eq!(times(&stage, new, "log: asked"), 0);
    stage.native.advance_clock(NEXT_PRESS);
    stage.native.choose_close_window();
    assert_eq!(stage.wait_exit(), Outcome::Success);
    assert_eq!(times(&stage, new, "log: asked"), 1);
    Ok(())
}

/// The question waits for a busy app that is then replaced: nobody ever sees it.
#[test]
fn a_reload_before_js_takes_the_question_asks_nobody() -> TestResult {
    let mut stage = Stage::open()?;
    let held = stage.engines.hold_next();
    let old = mounted(
        &mut stage,
        &format!(
            "{}setTimeout(()=>console.log('hold'));",
            listening("return true;")
        ),
    );
    held.wait();
    stage.native.choose_close_window();
    mounted(&mut stage, "console.log('no listener')");
    held.release();
    stage.join_replaced();
    stage.native.advance_clock(DELIVERY);
    assert!(!stage.native.stopped());
    assert_eq!(alert(&stage), None);
    assert_eq!(times(&stage, old, "log: asked"), 0);
    // The new app has no listener.
    stage.native.choose_close_window();
    assert!(stage.native.stopped());
    Ok(())
}

/// What a bundle finds in the engine of a real runner, which is built without the engine's
/// test configuration.
#[test]
fn a_production_engine_has_host_interface_10() -> TestResult {
    assert_eq!(dekto_js::HOST_INTERFACE_VERSION, 10);
    let mut stage = Stage::open()?;
    let app = mounted(
        &mut stage,
        "console.log([typeof __dekto.quitRequests,typeof ReadableStream,
            typeof ReadableStreamDefaultReader,typeof ReadableStreamDefaultController].join());
         new ReadableStream({start(c){c.enqueue('chunk');c.close();}}).getReader().read()
            .then(({value})=>console.log(value));
         const draw=()=>crypto.getRandomValues(new Uint8Array(32)).join();
         console.log(draw()!==draw(),/^[0-9a-f-]{36}$/.test(crypto.randomUUID()));",
    );
    stage.wait(app, "log: function,function,function,function");
    stage.wait(app, "log: true true");
    stage.wait(app, "log: chunk");
    assert_eq!(stage.quit(), Outcome::Success);
    Ok(())
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod trial {
    //! An update on trial whose app has a quit listener.
    use super::{DELIVERY, Outcome, Output, TestResult, listening};
    use crate::tests::{
        reports::signalling,
        stage::{Single, WATCHDOG, Watch},
        updates::{Launcher, mounting, update, verdicts},
    };
    use dekto_updates::SETTLE;

    /// The listener comes first, so it is there once the window shows the commit.
    fn listening_then_mounting(body: &str) -> String {
        format!("{}{}", listening(body), mounting("package 5"))
    }

    #[test]
    fn a_trial_whose_app_accepts_the_quit_ends_cleanly() -> TestResult {
        let launcher = Launcher::new();
        launcher.install(5, &listening_then_mounting("return true;"));
        let watch = Watch::new();
        let package = launcher.launch_to(watch.recorder.clone())?;
        let (spawn, answered) = signalling(|output| matches!(output, Output::QuitAnswer { .. }));
        let mut single = Single::launched_spawning(package, spawn)?;
        watch.wait(&mut single.native, "applied");
        single.native.choose_close_window();
        answered.recv_timeout(WATCHDOG)?;
        single.native.settle();
        assert_eq!(single.outcome(), Outcome::Success);
        assert_eq!(verdicts(&watch, 5), [update("package 5 committed")]);
        assert_eq!(launcher.state()["current"], 5);
        Ok(())
    }

    #[test]
    fn a_trial_whose_app_refuses_the_quit_goes_on_to_its_verdict() {
        let launcher = Launcher::new();
        launcher.install(5, &listening_then_mounting("return false;"));
        let watch = Watch::new();
        let mut single = launcher.open(&watch);
        let ticker = single.ticker().expect("a trial is judged");
        watch.wait(&mut single.native, "applied");
        single.native.choose_close_window();
        watch.wait(&mut single.native, "log: answered");
        single.native.advance_clock(DELIVERY);
        assert!(!single.native.stopped());
        // Refusing is no verdict, and the trial is judged as if nobody had asked.
        assert_eq!(verdicts(&watch, 5), Vec::<String>::new());
        assert_eq!(launcher.trial_launches(), Some(1));
        launcher.set_clock(SETTLE);
        ticker.tick();
        watch.wait(&mut single.native, &update("package 5 committed"));
        assert_eq!(single.close(), Outcome::Success);
    }
}
