use super::*;
use tansy_gpui::headless::PendingAlert;

/// Hang guard only: a correct run receives each output without waiting on time.
const DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

const SOURCE: &str = r#"
__tansy.acknowledge({version:__tansy.startup.version});
__tansy.alert({root:0,title:"Delete?",message:"Gone.",
  buttons:[{text:"Keep"},{text:"Cancel",style:"cancel"}],level:"warning"})
  .then((result) => console.log(JSON.stringify(result)),
        (error) => console.log("rejected " + error.code));
"#;

#[test]
fn alert_output_reaches_the_native_prompt_and_its_answer_survives_a_full_event_queue() -> TestResult
{
    let session = Rc::new(RefCell::new(single_session()));
    let completions = session.clone();
    let mut native = Headless::with_alerts(move |id, result| {
        completions.borrow_mut().alert_result(id, result);
    })?;
    let root = native.root();
    let (sender, outputs) = mpsc::channel();
    // Dropping `resume` (also on a failed assertion) releases JS, so a failure
    // cannot leave the runtime join waiting forever.
    let (resume, blocked) = mpsc::channel::<()>();
    let received = session.borrow().outputs.clone();
    let sink = native.handle();
    let mut config = options(SOURCE);
    config.limits.message_capacity = 1;
    session
        .borrow_mut()
        .start_with_output(config, native.handle(), move |output| {
            let alert = matches!(output, Output::AlertRequest(_));
            let console = match &output {
                Output::Console { text, .. } => Some(text.clone()),
                _ => None,
            };
            received.received(output, &sink);
            if alert {
                let _ = sender.send("alert submitted".to_owned());
                // Hold JS inside its sink so the ordered event queue stays full.
                let _ = blocked.recv();
            }
            if let Some(text) = console {
                let _ = sender.send(text);
            }
        });
    assert_eq!(outputs.recv_timeout(DEADLINE)?, "alert submitted");
    let press = tansy_core::Event {
        node: root,
        kind: tansy_core::EventKind::Press,
    };
    session.borrow_mut().event(press.clone());
    session.borrow_mut().event(press);
    assert!(session.borrow().overflow.capacity.load(Ordering::Relaxed));
    native.apply_pending()?;
    assert_eq!(
        native.pending_alert(),
        Some(PendingAlert {
            title: "Delete?".into(),
            detail: "Gone.".into(),
        })
    );
    native.answer_alert("Cancel");
    assert!(matches!(
        native.take_alert_results().as_slice(),
        [(_, Ok(tansy_core::AlertResult::Button { index: 1 }))]
    ));
    drop(resume);
    assert_eq!(
        outputs.recv_timeout(DEADLINE)?,
        r#"{"kind":"button","index":1}"#
    );
    assert_eq!(session.borrow_mut().finish(Ok(())), Outcome::Success);
    Ok(())
}

#[test]
fn a_failed_session_submits_no_alert() -> TestResult {
    let mut native = Headless::new()?;
    let outputs = single_session().outputs;
    outputs.failed.store(true, Ordering::Release);
    let request = tansy_core::AlertRequest {
        id: tansy_core::AlertRequestId::FIRST,
        root: native.root(),
        title: "Ignored".into(),
        message: None,
        buttons: vec![tansy_core::AlertButton {
            text: "OK".into(),
            style: tansy_core::AlertButtonStyle::Default,
        }],
        level: tansy_core::AlertLevel::Info,
    };
    outputs.received(Output::AlertRequest(request), &native.handle());
    native.apply_pending()?;
    assert_eq!(native.pending_alert(), None);
    Ok(())
}
