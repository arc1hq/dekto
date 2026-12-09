//! Host interface 9: `__dekto.dialog` end to end on a spawned JS thread, its outputs,
//! its later settlement and the replies native may and may not store.
use super::*;
use dekto_core::files::{DialogResult, EntryKind, FileHandle, PickedFile, SaveTarget};
use dekto_core::{HostApiError, HostApiReplyError};

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

fn handle(value: u32) -> FileHandle {
    FileHandle::new(value).unwrap()
}

/// Runs `source`, letting `answer` complete each dialog request as the sink receives it,
/// until the bundle logs `last`.
fn run_until(
    source: &str,
    last: &str,
    answer: impl Fn(&crate::DialogCommand, &crate::DialogReply) + Send + 'static,
) -> Result<Vec<Output>, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options(source), move |output| {
        if let Output::DialogRequest { command, reply } = &output {
            answer(command, reply);
        }
        let _ = sender.send(output);
    })?;
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv_timeout(Duration::from_secs(10))?;
        let done = matches!(&output, Output::Console { text, .. } if text == last);
        outputs.push(output);
        if done {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    Ok(outputs)
}

#[test]
fn results_settle_later_as_own_data_and_a_reaction_can_open_the_next() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      Object.defineProperty(Object.prototype,"handle",{{set(){{throw "poison";}},configurable:true}});
      const open = {{root:0,op:"open",files:true,folders:true,multiple:true,types:[],writable:false}};
      const save = {{root:0,op:"save",types:["txt"]}};
      __dekto.dialog(open).then((picks)=>{{
        console.log("open", JSON.stringify(picks), Object.keys(picks[0]).join());
        return __dekto.dialog(save);
      }}).then((target)=>{{
        console.log("save", JSON.stringify(target));
        return __dekto.dialog(open);
      }}).then((cancelled)=>console.log("cancel", cancelled));
      try {{ __dekto.dialog(save); }} catch (error) {{ console.log(error.code); }}
      console.log("task"); queueMicrotask(()=>console.log("microtask"));
    "#
    );
    let answers = Mutex::new(0);
    let outputs = run_until(&source, "cancel null", move |command, reply| {
        let mut answered = answers.lock().unwrap();
        let result = match *answered {
            0 => DialogResult::Opened(vec![
                PickedFile {
                    handle: handle(1),
                    name: "a.txt".into(),
                    kind: EntryKind::File,
                    path: None,
                },
                PickedFile {
                    handle: handle(2),
                    name: "Photos".into(),
                    kind: EntryKind::Directory,
                    path: Some("/Users/x/Photos".into()),
                },
            ]),
            1 => DialogResult::Saved(SaveTarget {
                handle: handle(3),
                name: "Untitled.txt".into(),
                path: None,
            }),
            _ => DialogResult::Cancelled,
        };
        *answered += 1;
        assert_eq!(command.request.root, dekto_core::NodeId::new(0).unwrap());
        assert!(reply.complete(Ok(result.clone())).is_ok());
        assert!(matches!(
            reply.complete(Ok(result)),
            Err(Error::HostApiReply(HostApiReplyError::Token))
        ));
    })?;
    assert_eq!(
        console_text(&outputs),
        [
            "busy",
            "task",
            "microtask",
            r#"open [{"handle":1,"name":"a.txt","kind":"file","path":null},{"handle":2,"name":"Photos","kind":"directory","path":"/Users/x/Photos"}] handle,name,kind,path"#,
            r#"save {"handle":3,"name":"Untitled.txt","path":null}"#,
            "cancel null",
        ]
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn a_reply_of_the_wrong_panel_or_size_is_refused_and_the_request_stays_pending() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      __dekto.dialog({{root:0,op:"open",files:true,folders:false,multiple:false,types:[],writable:true}})
        .then((picks)=>console.log("picked", picks.length));
    "#
    );
    let pick = |value| PickedFile {
        handle: handle(value),
        name: "a".into(),
        kind: EntryKind::File,
        path: None,
    };
    let outputs = run_until(&source, "picked 1", move |command, reply| {
        let wrong_panel = DialogResult::Saved(SaveTarget {
            handle: handle(1),
            name: "a".into(),
            path: None,
        });
        assert!(matches!(
            reply.complete(Ok(wrong_panel)),
            Err(Error::HostApiReply(HostApiReplyError::Kind))
        ));
        // The request did not ask for `multiple`.
        assert!(matches!(
            reply.complete(Ok(DialogResult::Opened(vec![pick(1), pick(2)]))),
            Err(Error::HostApiReply(HostApiReplyError::TooLarge))
        ));
        let stale = crate::DialogReply {
            slot: reply.slot.clone(),
            id: command.id.next().unwrap(),
        };
        assert!(matches!(
            stale.complete(Ok(DialogResult::Cancelled)),
            Err(Error::HostApiReply(HostApiReplyError::Token))
        ));
        assert!(
            reply
                .complete(Ok(DialogResult::Opened(vec![pick(1)])))
                .is_ok()
        );
    })?;
    assert_eq!(console_text(&outputs), ["picked 1"]);
    Ok(())
}

#[test]
fn service_errors_reject_with_own_codes_despite_poisoning() -> TestResult {
    for code in [
        HostApiError::Submission,
        HostApiError::Unavailable,
        HostApiError::WindowClosed,
        HostApiError::Busy,
        HostApiError::PermissionDenied,
    ] {
        let source = format!(
            r#"
          {ACK}
          __dekto.dialog({{root:1,op:"save",types:[]}})
            .catch(error=>console.log(error.code,Object.keys(error).includes("code")));
          Object.defineProperty(Error.prototype,"code",{{set(){{throw "poison";}},configurable:true}});
        "#
        );
        let expected = format!("{} true", code.code());
        let outputs = run_until(&source, &expected, move |_, reply| {
            assert!(reply.complete(Err(code)).is_ok());
        })?;
        assert_eq!(console_text(&outputs), [expected.as_str()]);
    }
    Ok(())
}

#[test]
fn a_getter_cannot_reenter_and_the_member_is_immutable() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      try {{ __dekto.dialog({{root:0,op:"save",types:[]}}); }} catch (error) {{ console.log(error.code); }}
      {ACK}
      __dekto.dialog({{root:0,op:"save",types:[],get message(){{
        for (const call of [
          ()=>__dekto.dialog({{root:0,op:"save",types:[]}}),
          ()=>__dekto.clipboard({{root:0,op:"get_string"}}),
        ]) {{ try {{ call(); console.log("BAD"); }} catch (error) {{ console.log(error.code); }} }}
        return "Save";
      }}}});
      const descriptor = Object.getOwnPropertyDescriptor(__dekto, "dialog");
      console.log(typeof descriptor.value, descriptor.writable, descriptor.configurable);
    "#
    ))?;
    assert_eq!(
        console_text(&outputs),
        [
            "not_ready",
            "reentrant",
            "reentrant",
            "function false false"
        ]
    );
    let sent = outputs
        .iter()
        .filter_map(|output| match output {
            Output::DialogRequest { command, .. } => Some(&command.request),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(matches!(
        sent.as_slice(),
        [dekto_core::files::DialogRequest {
            kind: dekto_core::files::DialogKind::Save(save),
            ..
        }] if save.message.as_deref() == Some("Save")
    ));
    Ok(())
}

#[test]
fn fatal_and_shutdown_discard_a_ready_dialog_reply() -> TestResult {
    for shutdown in [false, true] {
        let source = format!(
            r#"
          {ACK}
          __dekto.listen({{event(){{}},fatal(){{console.log("fatal");}}}});
          __dekto.dialog({{root:0,op:"save",types:[]}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
          console.log("blocked");
        "#
        );
        let (sender, receiver) = mpsc::channel();
        let (resume, blocked) = mpsc::channel();
        let blocked = Mutex::new(blocked);
        let handle = spawn(options(&source), move |output| {
            if let Output::DialogRequest { reply, .. } = &output {
                assert!(reply.complete(Ok(DialogResult::Cancelled)).is_ok());
            }
            let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
            let _ = sender.send(output);
            if pause {
                let _ = blocked.lock().map(|receiver| receiver.recv());
            }
        })?;
        loop {
            let output = receiver.recv_timeout(Duration::from_secs(10))?;
            if matches!(&output, Output::Console { text, .. } if text == "blocked") {
                break;
            }
        }
        if shutdown {
            handle.shutdown();
        } else {
            handle.apply_error(ApplyError::Batch {
                reason: dekto_core::Reason::Revision,
            })?;
        }
        resume.send(())?;
        handle.join()?;
        let outputs: Vec<_> = receiver.try_iter().collect();
        assert!(!console_text(&outputs).contains(&"BAD"), "{outputs:?}");
    }
    Ok(())
}

/// A reply completed on another thread while JS is idle wakes it: the dialog slot sends
/// the wake itself, as `dekto-gpui` will complete it from the main thread.
#[test]
fn a_reply_completed_off_the_js_thread_wakes_an_idle_engine() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      __dekto.dialog({{root:0,op:"save",types:[]}}).then((value)=>console.log("settled", value));
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let running = spawn(options(&source), move |output| {
        let _ = sender.send(output);
    })?;
    let mut reply = None;
    loop {
        match receiver.recv_timeout(Duration::from_secs(10))? {
            Output::DialogRequest { reply: sent, .. } => reply = Some(sent),
            Output::Ready => break,
            _ => {}
        }
    }
    // A heap answer is emitted only after the runtime has armed its idle wait, so the
    // completion below finds JS parked.
    running.collected_heap()?.recv()?;
    reply
        .ok_or("no dialog request")?
        .complete(Ok(DialogResult::Cancelled))?;
    loop {
        if let Output::Console { text, .. } = receiver.recv_timeout(Duration::from_secs(10))?
            && text == "settled null"
        {
            break;
        }
    }
    running.shutdown();
    running.join()?;
    Ok(())
}

#[test]
fn heap_exhaustion_in_a_getter_stops_the_session_without_callbacks() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
      try {{ __dekto.dialog({{root:0,op:"save",types:[],get message(){{throw null;}}}}); }} catch (_) {{}}
    "#
    ))?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::OutOfMemory { .. })))
    );
    assert!(console_text(&outputs).is_empty());
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::DialogRequest { .. }))
    );
    Ok(())
}
