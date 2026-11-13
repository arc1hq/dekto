use super::*;
use std::fmt::Write as _;
use tansy_core::{AlertDismissReason, AlertResult, AlertServiceError, NodeId};

fn alert_options(source: &str) -> Result<Options, tansy_core::ValueError> {
    let mut options = options(source);
    options.startup.roots = vec![NodeId::new(0)?];
    options.limits.message_capacity = 1;
    Ok(options)
}

const REQUEST: &str = r#"{root:0,title:"Title",buttons:[{text:"OK"}],level:"info"}"#;

#[test]
fn decoder_matrix_is_recoverable_and_never_submits_partially() -> TestResult {
    let source = format!(
        r#"
        __tansy.acknowledge({{version:__tansy.startup.version}});
        const request = () => ({REQUEST});
        const cases = [
          null, [], {{}},
          {{...request(),root:65536}},
          {{...request(),root:1}},
          {{...request(),title:"x".repeat(4097)}},
          {{...request(),title:"é".repeat(2049)}},
          {{...request(),message:"x".repeat(16385)}},
          {{...request(),title:"",message:""}},
          {{...request(),message:undefined}},
          {{...request(),message:"\ud800"}},
          {{...request(),title:"a\0b"}},
          {{...request(),buttons:[]}},
          {{...request(),buttons:[{{text:""}}]}},
          {{...request(),buttons:[{{text:"a\nb"}}]}},
          {{...request(),buttons:[{{text:"a\rb"}}]}},
          {{...request(),buttons:[{{text:"\udfff"}}]}},
          {{...request(),buttons:[{{text:"a\0"}}]}},
          {{...request(),buttons:[{{text:"x".repeat(257)}}]}},
          {{...request(),buttons:[{{text:"OK",style:"destructive"}}]}},
          {{...request(),buttons:[{{text:"A",style:"cancel"}},{{text:"B",style:"cancel"}}]}},
          {{...request(),buttons:[{{text:"A",isPreferred:true}}]}},
          {{...request(),level:"fatal"}},
          Object.defineProperty(request(),"unknown",{{value:0}}),
          {{...request(),[Symbol("unknown")]:0}},
          {{...request(),get title(){{throw new Error("getter");}}}},
        ];
        for (const invalid of cases) {{
          try {{ __tansy.alert(invalid); console.log("BAD accepted"); }}
          catch (error) {{ console.log(error instanceof TypeError ? "invalid" : "BAD error"); }}
        }}
        let lengthReads=0, elementReads=0;
        const huge = new Proxy(new Array(1000), {{
          get(target,key) {{
            if(key==="length") {{lengthReads++; return 1000;}}
            elementReads++; throw new Error("must not traverse");
          }}
        }});
        try {{ __tansy.alert({{...request(),buttons:huge}}); }}
        catch (_) {{ console.log("proxy",lengthReads,elementReads); }}
        __tansy.alert({{...request(),message:"",buttons:[{{text:"Cancel",style:"cancel"}}]}});
        "#
    );
    let outputs = evaluate_options(alert_options(&source)?)?;
    let logs = console_text(&outputs);
    assert_eq!(
        logs.iter().filter(|text| **text == "invalid").count(),
        26,
        "{logs:?}"
    );
    assert!(logs.contains(&"proxy 1 0"), "{logs:?}");
    assert!(!logs.iter().any(|text| text.starts_with("BAD")), "{logs:?}");
    let requests: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::AlertRequest(request) => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests.first().ok_or("missing request")?.message, None);
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn decode_guards_reject_alert_commit_and_acknowledge_reentry() -> TestResult {
    let source = format!(
        r#"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      const request = () => ({REQUEST});
      __tansy.alert({{...request(),get title(){{
        for (const call of [
          () => __tansy.alert(request()),
          () => __tansy.commit({{version:__tansy.startup.version,ops:[]}}),
          () => __tansy.acknowledge({{version:__tansy.startup.version}})
        ]) {{
          try {{ call(); console.log("BAD"); }} catch (_) {{console.log("guard");}}
        }}
        return "Title";
      }}}});
      try {{__tansy.alert(request());}} catch(error) {{console.log(error.message);}}
    "#
    );
    let outputs = evaluate_options(alert_options(&source)?)?;
    assert_eq!(
        console_text(&outputs)
            .iter()
            .filter(|text| **text == "guard")
            .count(),
        3
    );
    assert!(
        console_text(&outputs)
            .iter()
            .any(|text| text.contains("Busy"))
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn admission_requires_acknowledgement_and_sole_native_root() -> TestResult {
    for roots in [vec![], vec![NodeId::new(0)?, NodeId::new(1)?]] {
        let mut options = alert_options(&format!(
            r"
          __tansy.acknowledge({{version:__tansy.startup.version}});
          try {{ __tansy.alert({REQUEST}); }} catch(error) {{ console.log(error.message); }}
        "
        ))?;
        options.startup.roots = roots;
        assert!(matches!(
            spawn(options, |_| {}),
            Err(Error::StartupEnvironment(_))
        ));
    }
    let outputs = evaluate_options(alert_options(&format!(
        r"
        try {{__tansy.alert({REQUEST});}} catch(error) {{console.log(error.message);}}
    "
    ))?)?;
    assert!(
        console_text(&outputs)
            .iter()
            .any(|text| text.contains("running"))
    );
    Ok(())
}

fn press() -> Result<Event, tansy_core::ValueError> {
    Ok(Event {
        node: NodeId::new(0)?,
        kind: tansy_core::EventKind::Press,
    })
}

/// Blocks only inside the test sink, making the completion/queue state deterministic.
fn completion_run(
    stop: Option<bool>,
    result: Result<AlertResult, AlertServiceError>,
) -> Result<Vec<Output>, Box<dyn StdError>> {
    let source = format!(
        r#"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      __tansy.listen({{event(){{console.log("event");}},fatal(){{console.log("fatal");}}}});
      const request = () => ({REQUEST});
      __tansy.alert(request()).then(
        result => {{
          console.log("completed",result.kind,result.index ?? result.reason);
          __tansy.alert(request());
        }},
        error => console.log("rejected",error.code)
      );
      try {{__tansy.alert(request());}} catch(error) {{console.log("busy",error.message.includes("Busy"));}}
      console.log("after call");
      queueMicrotask(() => console.log("microtask"));
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let (resume, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let handle = spawn(alert_options(&source)?, move |output| {
        let pause = matches!(output, Output::AlertRequest(_));
        let _ = sender.send(output);
        if pause {
            let _ = blocked.lock().map(|receiver| receiver.recv());
        }
    })?;
    let mut outputs = Vec::new();
    let id = loop {
        let output = receiver.recv()?;
        let id = match &output {
            Output::AlertRequest(request) => Some(request.id),
            _ => None,
        };
        outputs.push(output);
        if let Some(id) = id {
            break id;
        }
    };
    handle.event(press()?)?;
    assert!(matches!(
        handle.event(press()?),
        Err(Error::QueueFull { .. })
    ));
    handle.alert_result(id, result)?;
    assert!(matches!(
        handle.alert_result(id, result),
        Err(Error::AlertReply(_))
    ));
    match stop {
        Some(true) => handle.shutdown(),
        Some(false) => handle.apply_error(ApplyError::Batch {
            reason: tansy_core::Reason::Revision,
        })?,
        None => {}
    }
    resume.send(())?;
    loop {
        let output = receiver.recv()?;
        let finish = match &output {
            Output::Stopped(_) => true,
            Output::AlertRequest(next) => {
                assert_ne!(next.id, id);
                assert!(matches!(
                    handle.alert_result(id, result),
                    Err(Error::AlertReply(_))
                ));
                handle.alert_result(
                    next.id,
                    Ok(AlertResult::Dismissed {
                        reason: AlertDismissReason::WindowClosed,
                    }),
                )?;
                handle.shutdown();
                resume.send(())?;
                true
            }
            Output::Console { text, .. } if text.starts_with("rejected") => true,
            _ => false,
        };
        outputs.push(output);
        if finish {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    outputs.extend(receiver.try_iter());
    Ok(outputs)
}

#[test]
fn completion_is_a_later_reliable_task_that_can_overtake_queued_events() -> TestResult {
    let outputs = completion_run(None, Ok(AlertResult::Button { index: 0 }))?;
    let logs = console_text(&outputs);
    assert_eq!(
        logs,
        ["busy true", "after call", "microtask", "completed button 0"]
    );
    assert!(outputs.iter().position(|output| matches!(output, Output::Ready))
        < outputs.iter().position(|output| matches!(output, Output::Console { text, .. } if text.starts_with("completed"))));
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn fatal_and_shutdown_discard_completion_before_any_resolver_runs() -> TestResult {
    for stop in [true, false] {
        let outputs = completion_run(Some(stop), Ok(AlertResult::Button { index: 0 }))?;
        let logs = console_text(&outputs);
        assert!(
            !logs
                .iter()
                .any(|text| text.starts_with("completed") || *text == "event"),
            "{logs:?}"
        );
        assert_eq!(logs.contains(&"fatal"), !stop);
    }
    Ok(())
}

#[test]
fn invalid_native_index_rejects_with_stable_code() -> TestResult {
    let outputs = completion_run(None, Ok(AlertResult::Button { index: 99 }))?;
    assert!(console_text(&outputs).contains(&"rejected invalid_button"));
    Ok(())
}

#[test]
fn alert_getter_oom_is_fatal_instead_of_recoverable_validation() -> TestResult {
    let outputs = evaluate_options(alert_options(&format!(
        r"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      try {{__tansy.alert({{...{REQUEST},get title(){{throw null;}}}});}} catch (_) {{}}
    "
    ))?)?;
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::AlertRequest(_)))
    );
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::OutOfMemory { .. })))
    );
    Ok(())
}

#[test]
fn maximum_payload_is_owned_and_button_order_preserved() -> TestResult {
    let outputs = evaluate_options(alert_options(
        r#"
        __tansy.acknowledge({version:__tansy.startup.version});
        __tansy.alert({
          root:0,title:"x".repeat(4096),message:"y".repeat(16384),level:"critical",
          buttons:[
            {text:"a".repeat(256),style:"default"},
            {text:"b".repeat(256)},
            {text:"c".repeat(256),style:"cancel"}
          ]
        });
    "#,
    )?)?;
    let request = outputs
        .iter()
        .find_map(|output| match output {
            Output::AlertRequest(request) => Some(request),
            _ => None,
        })
        .ok_or("missing request")?;
    assert_eq!(request.title.len(), tansy_core::MAX_ALERT_TITLE_BYTES);
    assert_eq!(
        request.message.as_ref().map(String::len),
        Some(tansy_core::MAX_ALERT_MESSAGE_BYTES)
    );
    assert_eq!(request.level, tansy_core::AlertLevel::Critical);
    assert_eq!(
        request
            .buttons
            .iter()
            .map(|button| button.text.len())
            .sum::<usize>()
            + request.title.len()
            + request.message.as_ref().map_or(0, String::len),
        tansy_core::MAX_ALERT_PAYLOAD_BYTES
    );
    assert_eq!(
        request.buttons.get(2).ok_or("missing button")?.style,
        tansy_core::AlertButtonStyle::Cancel
    );
    Ok(())
}

#[test]
fn commit_decode_reentry_cannot_submit_an_alert() -> TestResult {
    let source = format!(
        r"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      __tansy.commit({{version:__tansy.startup.version,get ops(){{
        try {{__tansy.alert({REQUEST});}} catch(error) {{console.log(error.message);}}
        return [];
      }}}});
      __tansy.alert({REQUEST});
    "
    );
    let outputs = evaluate_options(alert_options(&source)?)?;
    assert!(
        console_text(&outputs)
            .iter()
            .any(|text| text.contains("cannot re-enter"))
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::AlertRequest(_)))
            .count(),
        1
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::Batch(_)))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn submission_failure_rejects_with_stable_code() -> TestResult {
    let outputs = completion_run(None, Err(AlertServiceError::Submission))?;
    assert!(console_text(&outputs).contains(&"rejected submission"));
    Ok(())
}

#[test]
fn destructive_style_explains_native_limit_and_host_member_is_immutable() -> TestResult {
    let outputs = evaluate_options(alert_options(&format!(
        r#"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      const property = Object.getOwnPropertyDescriptor(__tansy,"alert");
      console.log(property.writable,property.configurable);
      try {{__tansy.alert({{...{REQUEST},buttons:[{{text:"Delete",style:"destructive"}}]}});}}
      catch(error) {{console.log(error.message);}}
      __tansy.alert({REQUEST});
    "#
    ))?)?;
    let logs = console_text(&outputs);
    assert!(logs.contains(&"false false"));
    assert!(
        logs.iter()
            .any(|text| text.contains("destructive") && text.contains("unavailable"))
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::AlertRequest(_)))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn both_native_dismissal_causes_resolve_as_ordinary_results() -> TestResult {
    for (reason, expected) in [
        (
            AlertDismissReason::WindowClosed,
            "completed dismissed window_closed",
        ),
        (
            AlertDismissReason::NativeCancelled,
            "completed dismissed native_cancelled",
        ),
    ] {
        let outputs = completion_run(None, Ok(AlertResult::Dismissed { reason }))?;
        assert!(console_text(&outputs).contains(&expected));
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Exception { .. }))
        );
    }
    Ok(())
}

#[test]
fn error_classification_keeps_the_decode_guard_until_admission_is_restored() -> TestResult {
    let outputs = evaluate_options(alert_options(&format!(
        r#"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      const request=()=>({REQUEST});
      const error=new Error();
      Object.defineProperty(error,"message",{{get(){{
        try {{__tansy.alert(request());console.log("BAD");}}
        catch(error) {{console.log("classification guard",error.message.includes("cannot re-enter"));}}
        return "ordinary getter error";
      }}}});
      try {{__tansy.alert({{...request(),get title(){{throw error;}}}});}}
      catch(error) {{console.log(error instanceof TypeError);}}
      __tansy.alert(request());
    "#
    ))?)?;
    assert_eq!(
        console_text(&outputs),
        ["classification guard true", "true"]
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::AlertRequest(_)))
            .count(),
        1
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn public_facade_completes_through_real_quickjs_and_discrete_react_commit() -> TestResult {
    let source = bundle_app(
        br"
      import React, {useEffect, useState} from 'react';
      import {Alert, render, Text} from './src/index.ts';
      let update;
      function App() {
        const [value,setValue] = useState('before'); update=setValue;
        useEffect(runAlert, []);
        return React.createElement(Text,null,value);
      }
      render(React.createElement(App));
      function runAlert() {
        for (const attempt of [
          () => Alert.show(''),
          () => Alert.alert('Invalid', undefined, [{text:'Delete',style:'destructive'}]),
          () => Alert.show('Invalid', undefined, [{text:'A',style:'cancel'},{text:'B',style:'cancel'}]),
          () => Alert.show('Invalid', undefined, [{text:'line\nfeed'}]),
        ]) {
          let rejected = false;
          try { attempt(); } catch (error) { rejected = error instanceof TypeError; }
          if (!rejected) throw new Error('facade failed synchronous native validation');
        }
        Alert.show('Facade', undefined, [{text:'Next', onPress() {
          update('after');
          Alert.alert('Next alert');
          console.log('callback');
        }}]).then(result => console.log('resolved',result.kind,result.index));
        console.log('submitted');
      }
    ",
    )?;
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(alert_options(&source)?, move |output| {
        let _ = sender.send(output);
    })?;
    let mut outputs = Vec::new();
    let mut requests = 0;
    loop {
        let output = receiver.recv()?;
        match &output {
            Output::AlertRequest(request) => {
                requests += 1;
                if requests == 1 {
                    assert_eq!(request.title, "Facade");
                    handle.alert_result(request.id, Ok(AlertResult::Button { index: 0 }))?;
                } else {
                    assert_eq!(request.title, "Next alert");
                    assert_eq!(request.buttons.first().ok_or("missing default")?.text, "OK");
                }
            }
            Output::Console { text, .. } if text == "resolved button 0" => {
                outputs.push(output);
                break;
            }
            Output::Stopped(reason) => return Err(format!("early stop: {reason:?}").into()),
            _ => {}
        }
        outputs.push(output);
    }
    handle.shutdown();
    handle.join()?;
    assert_eq!(requests, 2);
    assert_eq!(
        console_text(&outputs),
        ["submitted", "callback", "resolved button 0"]
    );
    let batches: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .collect();
    assert_eq!(
        batches.len(),
        2,
        "only initial render and callback state update commit"
    );
    assert!(serde_json::to_string(batches.last().ok_or("missing update")?)?.contains("after"));
    Ok(())
}

/// Inherited setters `body` on `target.prototype` for each key, installed after admission.
struct Pollution<'a> {
    target: &'a str,
    keys: &'a [&'a str],
    body: &'a str,
}

impl Pollution<'_> {
    fn install(&self) -> Result<String, std::fmt::Error> {
        let mut script = String::new();
        for key in self.keys {
            write!(
                script,
                "Object.defineProperty({}.prototype,{key:?},{{set(value){{{}}},configurable:true}});",
                self.target, self.body
            )?;
        }
        Ok(script)
    }

    fn remove(&self) -> Result<String, std::fmt::Error> {
        let mut script = String::new();
        for key in self.keys {
            write!(script, "delete {}.prototype[{key:?}];", self.target)?;
        }
        Ok(script)
    }
}

const THROWS: &str = r#"throw new Error("poisoned completion");"#;

/// Bounds only a broken harness: a Promise that never settles produces no reaction log, and
/// a dead runtime produces nothing at all, so the wait would otherwise never end.
const HARNESS_BOUND: Duration = Duration::from_secs(10);

/// Where the JS thread's native rotation stands when the completion becomes ready.
///
/// Native turns rotate Alert, Clipboard, Linking, environment, ordinary Events
/// (`docs/host.md`, Tasks and ordering), so a ready completion is not guaranteed to run
/// before an Event posted after it: that depends on where the rotation stands.
#[derive(Clone, Copy, Debug)]
enum Rotation {
    /// Nothing is held: the completion arrives whenever the JS thread next looks, usually
    /// while it is parked after startup.
    Parked,
    /// JS is inside an environment turn when the completion is posted, so the next native
    /// turn looks at ordinary Events before Alert. This is the order a JS thread under load
    /// can reach by itself when a post lands between its Alert and Event checks.
    PastAlert,
}

const ROTATIONS: [Rotation; 2] = [Rotation::Parked, Rotation::PastAlert];

/// Logged by the environment listener; the test sink holds the JS thread on it.
const ENVIRONMENT_TURN: &str = "environment turn";

fn polluted_source(install: &str, remove: &str) -> String {
    format!(
        r#"
      __tansy.acknowledge({{version:__tansy.startup.version}});
      let settled = false;
      __tansy.listen({{event(){{console.log("settled",settled);}},fatal(){{}}}});
      __tansy.listenEnvironment(() => console.log({ENVIRONMENT_TURN:?}));
      __tansy.alert({REQUEST}).then(
        result => {{
          {remove}
          settled = true;
          console.log("resolved",Object.keys(result).join(),result.kind,result.index ?? result.reason);
        }},
        error => {{
          {remove}
          settled = true;
          console.log("rejected",error instanceof Error,Object.hasOwn(error,"code"),error.code,
            Object.hasOwn(error,"message"),error.message);
        }}
      );
      {install}
    "#
    )
}

/// A runtime whose sink holds the JS thread on every [`ENVIRONMENT_TURN`] log until the
/// test releases it, so the test can post while a native turn is in progress.
struct Held {
    handle: Handle,
    receiver: mpsc::Receiver<Output>,
    release: mpsc::Sender<()>,
    outputs: Vec<Output>,
}

impl Held {
    fn spawn(source: &str) -> Result<Self, Box<dyn StdError>> {
        let (sender, receiver) = mpsc::channel();
        let (release, releases) = mpsc::channel::<()>();
        let releases = Mutex::new(releases);
        let handle = spawn(alert_options(source)?, move |output| {
            let environment_turn =
                matches!(&output, Output::Console { text, .. } if text == ENVIRONMENT_TURN);
            let _ = sender.send(output);
            if environment_turn {
                let _ = releases.lock().map(|receiver| receiver.recv());
            }
        })?;
        Ok(Self {
            handle,
            receiver,
            release,
            outputs: Vec::new(),
        })
    }

    /// Collects outputs until one matches `until` (inclusive) or the runtime stops.
    fn collect_until(
        &mut self,
        until: impl Fn(&Output) -> bool,
    ) -> Result<bool, Box<dyn StdError>> {
        loop {
            let output = self
                .receiver
                .recv_timeout(HARNESS_BOUND)
                .map_err(|error| format!("{error}; outputs so far: {:?}", self.outputs))?;
            let found = until(&output);
            let stopped = matches!(output, Output::Stopped(_));
            self.outputs.push(output);
            if found || stopped {
                return Ok(found);
            }
        }
    }

    /// Waits until the JS thread is held inside an environment turn.
    fn hold_in_environment_turn(&mut self) -> Result<(), Box<dyn StdError>> {
        self.handle.environment(tansy_core::EnvironmentSnapshot {
            revision: 1,
            ..sample_environment()
        })?;
        let held = self.collect_until(
            |output| matches!(output, Output::Console { text, .. } if text == ENVIRONMENT_TURN),
        )?;
        if held {
            Ok(())
        } else {
            Err(format!("stopped before the environment turn: {:?}", self.outputs).into())
        }
    }

    fn finish(mut self) -> Result<Vec<Output>, Box<dyn StdError>> {
        self.handle.shutdown();
        self.handle.join()?;
        self.outputs.extend(self.receiver.try_iter());
        Ok(self.outputs)
    }
}

/// Collects startup outputs and returns the admitted alert's id.
fn startup_request(held: &mut Held) -> Result<tansy_core::AlertRequestId, Box<dyn StdError>> {
    let ready = held.collect_until(|output| matches!(output, Output::Ready))?;
    if !ready {
        return Err(format!("stopped during startup: {:?}", held.outputs).into());
    }
    held.outputs
        .iter()
        .find_map(|output| match output {
            Output::AlertRequest(request) => Some(request.id),
            _ => None,
        })
        .ok_or_else(|| "missing alert request".into())
}

fn is_settlement_log(output: &Output) -> bool {
    matches!(output, Output::Console { text, .. }
        if text.starts_with("resolved ") || text.starts_with("rejected "))
}

/// Installs `pollution` after admission and completes the alert with `result` at
/// `rotation`. Once a reaction has logged the settlement, it delivers an ordinary Event
/// whose listener logs whether the Promise settled; that Event is a fence, so anything the
/// completion task or its microtasks reported has been collected before shutdown.
///
/// The Event is posted only after the settlement log, never together with the result:
/// a completion and an Event that are both ready have no ordering fence, and the rotation
/// may deliver the Event first (`ready_event_may_run_before_a_ready_completion`).
/// Each reaction removes the pollution first, so the probe runs on clean prototypes.
fn polluted_completion(
    pollution: &Pollution<'_>,
    rotation: Rotation,
    result: Result<AlertResult, AlertServiceError>,
) -> Result<Vec<Output>, Box<dyn StdError>> {
    let mut held = Held::spawn(&polluted_source(
        &pollution.install()?,
        &pollution.remove()?,
    ))?;
    let request = startup_request(&mut held)?;
    match rotation {
        Rotation::Parked => held.handle.alert_result(request, result)?,
        Rotation::PastAlert => {
            held.hold_in_environment_turn()?;
            held.handle.alert_result(request, result)?;
            held.release.send(())?;
        }
    }
    if held.collect_until(is_settlement_log)? {
        held.handle.event(press()?)?;
        held.collect_until(
            |output| matches!(output, Output::Console { text, .. } if text.starts_with("settled ")),
        )?;
    }
    held.finish()
}

fn assert_clean_settlement(outputs: &[Output], rotation: Rotation, expected: &str) {
    let logs = console_text(outputs);
    match rotation {
        Rotation::Parked => assert_eq!(logs, [expected, "settled true"], "{outputs:?}"),
        Rotation::PastAlert => assert_eq!(
            logs,
            [ENVIRONMENT_TURN, expected, "settled true"],
            "{outputs:?}"
        ),
    }
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Exception { .. })),
        "{outputs:?}"
    );
}

/// Pins the reason `polluted_completion` waits for the settlement log before its probe:
/// with the rotation past Alert, an Event posted right after a completion runs first.
#[test]
fn ready_event_may_run_before_a_ready_completion() -> TestResult {
    let mut held = Held::spawn(&polluted_source("", ""))?;
    let request = startup_request(&mut held)?;
    held.hold_in_environment_turn()?;
    held.handle
        .alert_result(request, Ok(AlertResult::Button { index: 0 }))?;
    held.handle.event(press()?)?;
    held.release.send(())?;
    held.collect_until(is_settlement_log)?;
    let outputs = held.finish()?;
    assert_eq!(
        console_text(&outputs),
        [
            ENVIRONMENT_TURN,
            "settled false",
            "resolved kind,index button 0"
        ],
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn button_completion_survives_throwing_inherited_setters() -> TestResult {
    let pollution = Pollution {
        target: "Object",
        keys: &["kind", "index"],
        body: THROWS,
    };
    for rotation in ROTATIONS {
        let outputs =
            polluted_completion(&pollution, rotation, Ok(AlertResult::Button { index: 0 }))?;
        assert_clean_settlement(&outputs, rotation, "resolved kind,index button 0");
    }
    Ok(())
}

#[test]
fn dismissed_completion_survives_throwing_inherited_setters() -> TestResult {
    let pollution = Pollution {
        target: "Object",
        keys: &["kind", "reason"],
        body: THROWS,
    };
    for rotation in ROTATIONS {
        let outputs = polluted_completion(
            &pollution,
            rotation,
            Ok(AlertResult::Dismissed {
                reason: AlertDismissReason::NativeCancelled,
            }),
        )?;
        assert_clean_settlement(
            &outputs,
            rotation,
            "resolved kind,reason dismissed native_cancelled",
        );
    }
    Ok(())
}

#[test]
fn completion_has_own_index_despite_swallowing_inherited_setter() -> TestResult {
    let pollution = Pollution {
        target: "Object",
        keys: &["index"],
        body: "",
    };
    for rotation in ROTATIONS {
        let outputs =
            polluted_completion(&pollution, rotation, Ok(AlertResult::Button { index: 0 }))?;
        assert_clean_settlement(&outputs, rotation, "resolved kind,index button 0");
    }
    Ok(())
}

#[test]
fn failure_completion_survives_throwing_inherited_code_setter() -> TestResult {
    let expected = format!(
        "rejected true true submission true {}",
        AlertServiceError::Submission
    );
    for target in ["Object", "Error"] {
        let pollution = Pollution {
            target,
            keys: &["code"],
            body: THROWS,
        };
        for rotation in ROTATIONS {
            let outputs =
                polluted_completion(&pollution, rotation, Err(AlertServiceError::Submission))?;
            assert_clean_settlement(&outputs, rotation, &expected);
        }
    }
    Ok(())
}

#[test]
fn failure_completion_keeps_own_message_and_code_despite_swallowing_setters() -> TestResult {
    let pollution = Pollution {
        target: "Error",
        keys: &["code", "message"],
        body: "",
    };
    let expected = format!(
        "rejected true true submission true {}",
        AlertServiceError::Submission
    );
    for rotation in ROTATIONS {
        let outputs =
            polluted_completion(&pollution, rotation, Err(AlertServiceError::Submission))?;
        assert_clean_settlement(&outputs, rotation, &expected);
    }
    Ok(())
}

#[test]
fn failure_completion_rejects_with_value_thrown_by_inherited_message_setter() -> TestResult {
    // rquickjs 0.14 assigns `message` with `[[Set]]` while creating the Error, so this setter
    // still runs; the Promise must reject with what it threw instead of staying pending.
    let pollution = Pollution {
        target: "Error",
        keys: &["message"],
        body: THROWS,
    };
    for rotation in ROTATIONS {
        let outputs =
            polluted_completion(&pollution, rotation, Err(AlertServiceError::Submission))?;
        assert_clean_settlement(
            &outputs,
            rotation,
            "rejected true false undefined true poisoned completion",
        );
    }
    Ok(())
}
