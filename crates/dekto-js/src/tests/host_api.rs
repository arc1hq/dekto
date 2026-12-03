use super::*;
use dekto_core::{ClipboardResult, HostApiError, HostApiReplyError, LinkResult};

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

#[test]
fn admission_precedes_payload_reads_and_families_are_independent() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      const poison = new Proxy({{}}, {{ownKeys(){{throw "read";}},get(){{throw "read";}}}});
      try {{ __dekto.clipboard(poison); }} catch(error) {{ console.log(error.code); }}
      {ACK}
      __dekto.clipboard({{root:0,op:"get_string"}});
      __dekto.linking({{root:0,op:"open_url",url:"https://example.org"}});
      __dekto.alert({{root:0,title:"Independent",buttons:[{{text:"OK"}}],level:"info"}});
      for (const method of ["clipboard","linking"]) {{
        try {{ __dekto[method](poison); }} catch(error) {{ console.log(error.code); }}
      }}
    "#
    ))?;
    assert_eq!(console_text(&outputs), ["not_ready", "busy", "busy"]);
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(
                output,
                Output::ClipboardRequest { .. }
                    | Output::LinkRequest { .. }
                    | Output::AlertRequest(_)
            ))
            .count(),
        3
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn exact_bounded_decode_is_recoverable_and_getters_cannot_reenter() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      const calls = [
        () => __dekto.clipboard(null),
        () => __dekto.clipboard([]),
        () => __dekto.clipboard({{root:0,op:"get_string",text:undefined}}),
        () => __dekto.clipboard({{root:0,op:"set_string",text:"x".repeat(1048577)}}),
        () => __dekto.clipboard({{root:0,op:"set_string",text:"é".repeat(524289)}}),
        () => __dekto.clipboard({{root:0,op:"set_string",text:"\ud800"}}),
        () => __dekto.clipboard({{root:1,op:"get_string"}}),
        () => __dekto.clipboard(Object.defineProperty({{root:0,op:"get_string"}},"extra",{{value:1}})),
        () => __dekto.clipboard({{root:0,op:"get_string",[Symbol()]:1}}),
        () => __dekto.linking({{root:0,op:"open_url",url:"https://h/"+"x".repeat(8192)}}),
        () => __dekto.linking({{root:0,op:"open_url",url:"https://h/\ud800"}}),
        () => __dekto.linking({{root:0,op:"open_url",url:"https://h/%00"}}),
        () => __dekto.linking({{root:0,op:"open_url",url:17}}),
        () => __dekto.linking({{root:0,op:"open_url",get url(){{throw new Error("private");}}}}),
      ];
      for(const call of calls) {{try{{call();console.log("BAD");}}catch(error){{console.log(error.code);}}}}
      __dekto.clipboard({{root:0,op:"set_string",get text(){{
        for(const call of [
          ()=>__dekto.clipboard({{get root(){{throw "BAD";}}}}),
          ()=>__dekto.linking({{get root(){{throw "BAD";}}}}),
          ()=>__dekto.alert({{}}),
          ()=>__dekto.commit({{}})
        ]){{try{{call();console.log("BAD");}}catch(error){{console.log(error.code ?? "guard");}}}}
        return "😀".repeat(262144);
      }}}});
      __dekto.linking({{root:0,op:"can_open_url",url:"https://h/"+"x".repeat(8182)}});
    "#
    ))?;
    assert_eq!(
        console_text(&outputs),
        [
            "invalid_argument",
            "invalid_argument",
            "invalid_argument",
            "too_large",
            "too_large",
            "invalid_argument",
            "invalid_root",
            "invalid_argument",
            "invalid_argument",
            "too_large",
            "invalid_argument",
            "invalid_argument",
            "invalid_argument",
            "invalid_argument",
            "reentrant",
            "reentrant",
            "guard",
            "guard",
        ]
    );
    let request = outputs
        .iter()
        .find_map(|output| match output {
            Output::ClipboardRequest { command, .. } => Some(&command.request),
            _ => None,
        })
        .ok_or("missing clipboard")?;
    assert!(
        matches!(&request.operation, dekto_core::ClipboardOperation::SetString { text } if text.len() == 1_048_576)
    );
    assert!(outputs.iter().any(|output| matches!(output, Output::LinkRequest { command, .. } if command.request.url.len() == 8192)));
    Ok(())
}

#[test]
fn reliable_completion_is_later_and_reactions_can_admit_again() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).then(text=>{{
        console.log("text",text);
        __dekto.clipboard({{root:0,op:"set_string",text:"\0\r\n"}}).then(value=>console.log("written",value));
      }});
      __dekto.linking({{root:0,op:"can_open_url",url:"https://h"}}).then(value=>console.log("can",value));
      console.log("task"); queueMicrotask(()=>console.log("microtask"));
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options(&source), move |output| {
        match &output {
            Output::ClipboardRequest { command, reply } => {
                let result = match command.request.operation {
                    dekto_core::ClipboardOperation::GetString => {
                        ClipboardResult::String("exact".into())
                    }
                    dekto_core::ClipboardOperation::SetString { .. } => ClipboardResult::Written,
                };
                assert!(reply.complete(Ok(result.clone())).is_ok());
                assert!(matches!(
                    reply.complete(Ok(result)),
                    Err(Error::HostApiReply(HostApiReplyError::Token))
                ));
            }
            Output::LinkRequest { reply, .. } => {
                assert!(matches!(
                    reply.complete(Ok(LinkResult::Opened)),
                    Err(Error::HostApiReply(HostApiReplyError::Kind))
                ));
                assert!(reply.complete(Ok(LinkResult::CanOpen(false))).is_ok());
            }
            _ => {}
        }
        let _ = sender.send(output);
    })?;
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv_timeout(Duration::from_secs(10))?;
        let done = matches!(&output, Output::Console { text, .. } if text == "written undefined");
        outputs.push(output);
        if done {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    assert_eq!(
        console_text(&outputs),
        [
            "task",
            "microtask",
            "text exact",
            "can false",
            "written undefined"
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
fn submission_and_unavailable_rejections_have_own_codes_despite_poisoning() -> TestResult {
    for code in [HostApiError::Submission, HostApiError::Unavailable] {
        let source = format!(
            r#"
          {ACK}
          __dekto.clipboard({{root:0,op:"set_string",text:""}}).catch(error=>console.log(error.code,Object.keys(error).includes("code")));
          __dekto.linking({{root:0,op:"open_url",url:"https://h"}}).catch(error=>console.log(error.code,Object.keys(error).includes("code")));
          Object.defineProperty(Error.prototype,"code",{{set(){{throw "poison";}}, configurable:true}});
        "#
        );
        let (sender, receiver) = mpsc::channel();
        let handle = spawn(options(&source), move |output| {
            match &output {
                Output::ClipboardRequest { reply, .. } => {
                    assert!(reply.complete(Err(code)).is_ok());
                }
                Output::LinkRequest { reply, .. } => {
                    assert!(reply.complete(Err(code)).is_ok());
                }
                _ => {}
            }
            let _ = sender.send(output);
        })?;
        let mut logs = Vec::new();
        while logs.len() < 2 {
            if let Output::Console { text, .. } = receiver.recv_timeout(Duration::from_secs(10))? {
                logs.push(text);
            }
        }
        handle.shutdown();
        handle.join()?;
        assert_eq!(
            logs,
            [
                format!("{} true", code.code()),
                format!("{} true", code.code())
            ]
        );
    }
    Ok(())
}

#[test]
fn reply_validation_does_not_consume_the_reserved_request() -> TestResult {
    let slot = transport::ClipboardSlot::default();
    let first = dekto_core::ClipboardRequestId::FIRST;
    slot.reserve(first, true)?;
    for (id, result, error) in [
        (
            first.next().ok_or("next")?,
            Ok(ClipboardResult::String(String::new())),
            HostApiReplyError::Token,
        ),
        (first, Ok(ClipboardResult::Written), HostApiReplyError::Kind),
        (
            first,
            Ok(ClipboardResult::String("x".repeat(1_048_577))),
            HostApiReplyError::TooLarge,
        ),
    ] {
        assert!(
            matches!(slot.complete(id, result), Err(Error::HostApiReply(found)) if found == error)
        );
    }
    assert!(slot.take()?.is_none());
    slot.complete(first, Ok(ClipboardResult::String(String::new())))?;
    assert!(slot.take()?.is_some());
    assert!(matches!(
        slot.complete(first, Err(HostApiError::Unavailable)),
        Err(Error::HostApiReply(HostApiReplyError::Token))
    ));
    Ok(())
}

#[test]
fn getter_oom_discards_other_family_without_callbacks() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
      try {{__dekto.linking({{root:0,op:"open_url",get url(){{throw null;}}}});}}catch(_){{}}
    "#
    ))?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::OutOfMemory { .. })))
    );
    assert!(console_text(&outputs).is_empty());
    Ok(())
}

#[test]
fn fatal_and_shutdown_discard_ready_service_replies() -> TestResult {
    for shutdown in [false, true] {
        let source = format!(
            r#"
          {ACK}
          __dekto.listen({{event(){{console.log("BAD event");}},fatal(){{console.log("fatal");}}}});
          __dekto.clipboard({{root:0,op:"get_string"}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
          __dekto.linking({{root:0,op:"open_url",url:"https://h"}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
          console.log("blocked");
        "#
        );
        let (sender, receiver) = mpsc::channel();
        let (resume, blocked) = mpsc::channel();
        let blocked = Mutex::new(blocked);
        let handle = spawn(options(&source), move |output| {
            match &output {
                Output::ClipboardRequest { reply, .. } => {
                    assert!(
                        reply
                            .complete(Ok(ClipboardResult::String(String::new())))
                            .is_ok()
                    );
                }
                Output::LinkRequest { reply, .. } => {
                    assert!(reply.complete(Ok(LinkResult::Opened)).is_ok());
                }
                _ => {}
            }
            let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
            let _ = sender.send(output);
            if pause {
                let _ = blocked.lock().map(|receiver| receiver.recv());
            }
        })?;
        let mut outputs = Vec::new();
        loop {
            let output = receiver.recv_timeout(Duration::from_secs(10))?;
            let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
            outputs.push(output);
            if pause {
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
        outputs.extend(receiver.try_iter());
        assert_eq!(
            console_text(&outputs),
            if shutdown {
                vec!["blocked"]
            } else {
                vec!["blocked", "fatal"]
            }
        );
    }
    Ok(())
}

#[test]
fn full_outgoing_queue_rejects_without_waiting_or_emitting_a_batch() -> TestResult {
    let (commands, held_commands) = mpsc::sync_channel(1);
    // Represents the earlier successfully submitted command in the ordered native FIFO.
    commands.try_send(())?;
    let (sender, receiver) = mpsc::channel();
    let source = format!(
        r#"{ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).catch(error=>console.log(error.code));
      __dekto.linking({{root:0,op:"open_url",url:"https://h"}}).catch(error=>console.log(error.code));
    "#
    );
    let handle = spawn(options(&source), move |output| {
        match &output {
            Output::ClipboardRequest { reply, .. } => {
                assert!(matches!(
                    commands.try_send(()),
                    Err(mpsc::TrySendError::Full(()))
                ));
                assert!(reply.complete(Err(HostApiError::Submission)).is_ok());
            }
            Output::LinkRequest { reply, .. } => {
                assert!(matches!(
                    commands.try_send(()),
                    Err(mpsc::TrySendError::Full(()))
                ));
                assert!(reply.complete(Err(HostApiError::Submission)).is_ok());
            }
            _ => {}
        }
        let _ = sender.send(output);
    })?;
    let mut outputs = Vec::new();
    let mut replies = 0;
    while replies < 2 {
        let output = receiver.recv_timeout(Duration::from_secs(10))?;
        if matches!(&output, Output::Console { text, .. } if text == "submission") {
            replies += 1;
        }
        outputs.push(output);
    }
    handle.shutdown();
    handle.join()?;
    assert!(held_commands.try_recv().is_ok());
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn proxy_reentry_and_poisoned_intrinsics_do_not_bypass_decoding() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      Array.isArray=()=>false;
      String.prototype.isWellFormed=()=>true;
      for(const request of [[],{{root:0,op:"set_string",text:"\ud800"}}]){{
        try{{__dekto.clipboard(request);console.log("BAD");}}catch(error){{console.log(error.code);}}
      }}
      const request = new Proxy({{root:0,op:"get_string"}}, {{
        ownKeys(target){{
          try{{__dekto.linking({{get root(){{throw "BAD";}}}});}}
          catch(error){{console.log(error.code);}}
          return Reflect.ownKeys(target);
        }}
      }});
      __dekto.clipboard(request);
    "#
    ))?;
    assert_eq!(
        console_text(&outputs),
        ["invalid_argument", "invalid_argument", "reentrant"]
    );
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::ClipboardRequest { .. }))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn service_output_preserves_admission_order_after_commit() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      __dekto.commit({{version:__dekto.startup.version,ops:[]}});
      __dekto.clipboard({{root:0,op:"get_string"}});
      __dekto.linking({{root:0,op:"open_url",url:"https://h"}});
      __dekto.alert({{root:0,title:"Title",buttons:[{{text:"OK"}}],level:"info"}});
    "#
    ))?;
    let commands: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Batch(_) => Some("commit"),
            Output::ClipboardRequest { .. } => Some("clipboard"),
            Output::LinkRequest { .. } => Some("linking"),
            Output::AlertRequest(_) => Some("alert"),
            _ => None,
        })
        .collect();
    assert_eq!(commands, ["commit", "clipboard", "linking", "alert"]);
    Ok(())
}

#[test]
fn throwing_message_setter_rejects_with_its_thrown_value_and_releases_family() -> TestResult {
    let source = format!(
        r#"{ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).catch(error=>{{
        delete Error.prototype.message;
        console.log(error);
        __dekto.clipboard({{root:0,op:"get_string"}}).catch(error=>console.log(error.code));
      }});
      Object.defineProperty(Error.prototype,"message",{{set(){{throw "poisoned message";}},configurable:true}});
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options(&source), move |output| {
        if let Output::ClipboardRequest { reply, .. } = &output {
            assert!(reply.complete(Err(HostApiError::Unavailable)).is_ok());
        }
        let _ = sender.send(output);
    })?;
    let mut logs = Vec::new();
    while logs.len() < 2 {
        if let Output::Console { text, .. } = receiver.recv_timeout(Duration::from_secs(10))? {
            logs.push(text);
        }
    }
    handle.shutdown();
    handle.join()?;
    assert_eq!(logs, ["poisoned message", "unavailable"]);
    Ok(())
}

#[test]
fn service_endpoints_wake_an_idle_runtime() -> TestResult {
    let source = format!(
        r#"{ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).then(value=>console.log("clipboard",value));
      __dekto.linking({{root:0,op:"can_open_url",url:"https://h"}}).then(value=>console.log("linking",value));
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let handle = spawn(options(&source), move |output| {
        let _ = sender.send(output);
    })?;
    let mut clipboard = None;
    let mut linking = None;
    loop {
        match receiver.recv_timeout(Duration::from_secs(10))? {
            Output::ClipboardRequest { reply, .. } => clipboard = Some(reply),
            Output::LinkRequest { reply, .. } => linking = Some(reply),
            Output::Ready => break,
            _ => {}
        }
    }
    // The heap reply proves the runtime armed its idle wait; no sleep guesses at readiness.
    handle
        .collected_heap()?
        .recv_timeout(Duration::from_secs(10))?;
    clipboard
        .ok_or("missing clipboard endpoint")?
        .complete(Ok(ClipboardResult::String("exact".into())))?;
    let output = receiver.recv_timeout(Duration::from_secs(10))?;
    assert_eq!(console_text(&[output]), ["clipboard exact"]);
    handle
        .collected_heap()?
        .recv_timeout(Duration::from_secs(10))?;
    linking
        .ok_or("missing linking endpoint")?
        .complete(Ok(LinkResult::CanOpen(true)))?;
    let output = receiver.recv_timeout(Duration::from_secs(10))?;
    assert_eq!(console_text(&[output]), ["linking true"]);
    handle.shutdown();
    handle.join()?;
    Ok(())
}

#[test]
fn service_request_outputs_never_debug_print_url_or_text() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      __dekto.clipboard({{root:0,op:"set_string",text:"secret clipboard text"}});
      __dekto.linking({{root:0,op:"open_url",url:"https://private.example/secret-token"}});
    "#
    ))?;
    let requests: Vec<String> = outputs
        .iter()
        .filter(|output| {
            matches!(
                output,
                Output::ClipboardRequest { .. } | Output::LinkRequest { .. }
            )
        })
        .flat_map(|output| [format!("{output:?}"), format!("{output:#?}")])
        .collect();
    assert_eq!(requests.len(), 4);
    for debug in requests {
        assert!(
            !debug.contains("secret") && !debug.contains("private"),
            "{debug}"
        );
        assert!(debug.contains("text_bytes: 21") || debug.contains("url_bytes: 36"));
    }
    Ok(())
}
