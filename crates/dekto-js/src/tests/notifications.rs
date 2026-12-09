//! Host interface 9: `__dekto.notifications` and `__dekto.listenNotifications` end to end
//! on a spawned JS thread: the commands native receives, settlement in later turns, the
//! in-flight bound, replies native may store, and the click lane.
use super::*;
use dekto_core::{
    HostApiError, HostApiReplyError, MAX_PENDING_NOTIFICATION_REQUESTS,
    MAX_QUEUED_NOTIFICATION_RESPONSES, NotificationCommand, NotificationPermission,
    NotificationRequest, NotificationResponse, NotificationResult,
};

const ACK: &str = "__dekto.acknowledge({version:__dekto.startup.version});";

/// Runs `source`, handing each notification call to `answer` as the sink receives it,
/// until the bundle logs `last`. Replies `answer` keeps stay alive until the run ends.
fn answering(
    source: &str,
    last: &str,
    answer: impl FnMut(NotificationCommand, crate::NotificationReply) + Send + 'static,
) -> Result<Vec<Output>, Box<dyn StdError>> {
    let (sender, receiver) = mpsc::channel();
    let answer = Mutex::new(answer);
    let handle = spawn(options(source), move |output| match output {
        Output::NotificationRequest { command, reply } => {
            let _ = sender.send(Output::Console {
                level: crate::ConsoleLevel::Log,
                text: format!("native {command:?}"),
            });
            (*answer.lock().unwrap())(command, reply);
        }
        output => {
            let _ = sender.send(output);
        }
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

fn post(title: &str, id: Option<&str>) -> NotificationCommand {
    NotificationCommand::Post(NotificationRequest {
        title: title.into(),
        subtitle: None,
        body: None,
        id: id.map(Into::into),
        data: None,
        sound: false,
    })
}

#[test]
fn results_settle_later_and_a_reaction_can_call_again() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      const call = (request) => __dekto.notifications(request);
      call({{op:"listen"}}).then((value)=>{{
        console.log("listen", value);
        return call({{op:"get_permission"}});
      }}).then((permission)=>{{
        console.log("permission", permission);
        return call({{op:"request_permission"}});
      }}).then((permission)=>{{
        console.log("requested", permission);
        return call({{op:"post",title:"Hi",id:"chat-1"}});
      }}).then((id)=>{{
        console.log("posted", id);
        return call({{op:"post",title:"Hello"}});
      }}).then((id)=>console.log("generated", id));
      console.log("task"); queueMicrotask(()=>console.log("microtask"));
    "#
    );
    let outputs = answering(&source, "generated native-1", |command, reply| {
        let result = match &command {
            NotificationCommand::Listen => NotificationResult::Listening,
            NotificationCommand::GetPermission => {
                NotificationResult::Permission(NotificationPermission::Granted)
            }
            NotificationCommand::RequestPermission => {
                NotificationResult::Permission(NotificationPermission::Denied)
            }
            NotificationCommand::Post(request) => {
                NotificationResult::Posted(request.id.clone().unwrap_or_else(|| "native-1".into()))
            }
        };
        assert_eq!(reply.op(), command.op());
        assert_eq!(reply.complete(Ok(result)), Ok(()));
    })?;
    assert_eq!(
        console_text(&outputs),
        [
            "native Listen",
            "task",
            "microtask",
            "listen undefined",
            "native GetPermission",
            "permission granted",
            "native RequestPermission",
            "requested denied",
            &format!("native {:?}", post("Hi", Some("chat-1"))),
            "posted chat-1",
            &format!("native {:?}", post("Hello", None)),
            "generated native-1",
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
fn a_ninth_call_in_flight_is_busy_until_one_settles() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      for (let index = 0; index < {MAX_PENDING_NOTIFICATION_REQUESTS}; index++)
        __dekto.notifications({{op:"get_permission"}}).then((permission)=>{{
          console.log("settled", permission);
          return __dekto.notifications({{op:"listen"}}).then(()=>console.log("next"));
        }});
      try {{ __dekto.notifications({{op:"listen"}}); console.log("BAD"); }}
      catch (error) {{ console.log(error.code); }}
    "#
    );
    let mut held = Vec::new();
    let outputs = answering(&source, "next", move |command, reply| match command {
        // The first call settles; the other seven stay in flight while the run lasts.
        NotificationCommand::GetPermission if held.is_empty() => {
            held.push(None);
            let granted = NotificationResult::Permission(NotificationPermission::Granted);
            assert_eq!(reply.complete(Ok(granted)), Ok(()));
        }
        NotificationCommand::GetPermission => held.push(Some(reply)),
        _ => assert_eq!(reply.complete(Ok(NotificationResult::Listening)), Ok(())),
    })?;
    let text = console_text(&outputs);
    let native = text
        .iter()
        .filter(|line| line.starts_with("native"))
        .count();
    assert_eq!(native, MAX_PENDING_NOTIFICATION_REQUESTS + 1);
    assert_eq!(
        text.into_iter()
            .filter(|line| !line.starts_with("native"))
            .collect::<Vec<_>>(),
        ["busy", "settled granted", "next"]
    );
    Ok(())
}

#[test]
fn a_reply_of_the_wrong_kind_or_a_lost_reply_rejects_notification_failed() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      const failed = (label) => (error)=>console.log(label, error.code);
      __dekto.notifications({{op:"listen"}}).then(()=>console.log("BAD"), failed("kind"));
      __dekto.notifications({{op:"post",title:"T"}}).then(()=>console.log("BAD"), failed("size"));
      __dekto.notifications({{op:"get_permission"}}).then(()=>console.log("BAD"), failed("lost"));
    "#
    );
    let outputs = answering(
        &source,
        "lost notification_failed",
        |command, reply| match command {
            NotificationCommand::Listen => assert_eq!(
                reply.complete(Ok(NotificationResult::Posted("x".into()))),
                Err(HostApiReplyError::Kind)
            ),
            NotificationCommand::Post(_) => assert_eq!(
                reply.complete(Ok(NotificationResult::Posted("x".repeat(257)))),
                Err(HostApiReplyError::TooLarge)
            ),
            _ => drop(reply),
        },
    )?;
    let text = console_text(&outputs);
    assert!(text.contains(&"kind notification_failed"), "{text:?}");
    assert!(text.contains(&"size notification_failed"), "{text:?}");
    Ok(())
}

#[test]
fn service_errors_reject_with_own_codes_despite_poisoning() -> TestResult {
    for code in [
        HostApiError::Unavailable,
        HostApiError::NotAllowed,
        HostApiError::NotificationFailed,
        HostApiError::RateLimited,
        HostApiError::Submission,
    ] {
        let source = format!(
            r#"
          {ACK}
          __dekto.notifications({{op:"post",title:"T"}})
            .catch(error=>console.log(error.code,Object.keys(error).includes("code")));
          Object.defineProperty(Error.prototype,"code",{{set(){{throw "poison";}},configurable:true}});
        "#
        );
        let expected = format!("{} true", code.code());
        let outputs = answering(&source, &expected, move |_, reply| {
            assert_eq!(reply.complete(Err(code)), Ok(()));
        })?;
        assert!(console_text(&outputs).contains(&expected.as_str()));
    }
    Ok(())
}

#[test]
fn a_getter_cannot_reenter_and_the_members_are_immutable() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      try {{ __dekto.notifications({{op:"listen"}}); }} catch (error) {{ console.log(error.code); }}
      {ACK}
      __dekto.notifications({{op:"post",get title(){{
        for (const call of [
          ()=>__dekto.notifications({{op:"listen"}}),
          ()=>__dekto.dialog({{root:0,op:"save",types:[]}}),
        ]) {{ try {{ call(); console.log("BAD"); }} catch (error) {{ console.log(error.code); }} }}
        return "Title";
      }}}});
      for (const name of ["notifications", "listenNotifications"]) {{
        const descriptor = Object.getOwnPropertyDescriptor(__dekto, name);
        console.log(name, typeof descriptor.value, descriptor.writable, descriptor.configurable);
      }}
      try {{ __dekto.listenNotifications(1); }} catch (error) {{ console.log(error.name); }}
    "#
    ))?;
    assert_eq!(
        console_text(&outputs),
        [
            "not_ready",
            "reentrant",
            "reentrant",
            "notifications function false false",
            "listenNotifications function false false",
            "TypeError",
        ]
    );
    let sent = outputs
        .iter()
        .filter_map(|output| match output {
            Output::NotificationRequest { command, .. } => Some(command.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(sent, [post("Title", None)]);
    Ok(())
}

/// A reply completed on another thread while JS is idle wakes it: the reply lane sends
/// the wake itself, as `dekto-gpui` will complete it from the main thread or from a
/// notification centre callback.
#[test]
fn a_reply_completed_off_the_js_thread_wakes_an_idle_engine() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      __dekto.notifications({{op:"get_permission"}}).then((value)=>console.log("settled", value));
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let running = spawn(options(&source), move |output| {
        let _ = sender.send(output);
    })?;
    let mut reply = None;
    loop {
        match receiver.recv_timeout(Duration::from_secs(10))? {
            Output::NotificationRequest { reply: sent, .. } => reply = Some(sent),
            Output::Ready => break,
            _ => {}
        }
    }
    // A heap answer is emitted only after the runtime has armed its idle wait, so the
    // completion below finds JS parked.
    running.collected_heap()?.recv()?;
    let reply = reply.ok_or("no notification request")?;
    std::thread::spawn(move || {
        reply.complete(Ok(NotificationResult::Permission(
            NotificationPermission::Undetermined,
        )))
    })
    .join()
    .map_err(|_| "the completing thread panicked")??;
    loop {
        if let Output::Console { text, .. } = receiver.recv_timeout(Duration::from_secs(10))?
            && text == "settled undetermined"
        {
            break;
        }
    }
    running.shutdown();
    running.join()?;
    Ok(())
}

fn click(id: &str, data: Option<&str>) -> Result<NotificationResponse, Box<dyn StdError>> {
    NotificationResponse::from_os(id.into(), data.map(Into::into)).ok_or_else(|| "refused".into())
}

/// The lane holds at most `MAX_QUEUED_NOTIFICATION_RESPONSES` clicks JS has not taken;
/// JS hands each to the listener as own data, in the order they were posted.
#[test]
fn the_click_lane_is_bounded_and_delivers_in_order() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      const seen = [];
      __dekto.listenNotifications((response)=>{{
        seen.push(response.id);
        if (response.data !== null) console.log("data", response.data, Object.keys(response).join());
        if (seen.length === {MAX_QUEUED_NOTIFICATION_RESPONSES}) console.log("seen", seen.join());
      }});
      console.log("blocked");
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let (resume, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let running = spawn(options(&source), move |output| {
        let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
        let _ = sender.send(output);
        if pause {
            let _ = blocked.lock().map(|receiver| receiver.recv());
        }
    })?;
    // Bound after `running`, so a failing assertion drops it first: the held JS
    // thread is released before dropping `running` joins it.
    let release = resume;
    loop {
        if let Output::Console { text, .. } = receiver.recv_timeout(Duration::from_secs(10))?
            && text == "blocked"
        {
            break;
        }
    }
    // JS is held inside its first task, so nothing is taken while the lane fills.
    let responses = running.notification_responses();
    for index in 0..MAX_QUEUED_NOTIFICATION_RESPONSES {
        let data = (index == 0).then_some("chat-7");
        responses.post(click(&index.to_string(), data)?)?;
    }
    assert_eq!(
        responses.post(click("over", None)?),
        Err(crate::NotificationResponseError::Full)
    );
    release.send(())?;
    let expected = format!(
        "seen {}",
        (0..MAX_QUEUED_NOTIFICATION_RESPONSES)
            .map(|index| index.to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    let mut text = Vec::new();
    loop {
        if let Output::Console { text: line, .. } =
            receiver.recv_timeout(Duration::from_secs(10))?
        {
            let done = line == expected;
            text.push(line);
            if done {
                break;
            }
        }
    }
    assert_eq!(text, ["data chat-7 id,data", expected.as_str()]);
    // Taken clicks free their room.
    running.collected_heap()?.recv()?;
    responses.post(click("again", None)?)?;
    running.shutdown();
    running.join()?;
    Ok(())
}

/// A click taken while no listener is set is dropped; a later listener sees only later
/// clicks.
#[test]
fn a_click_without_a_listener_is_dropped() -> TestResult {
    let source = format!(
        r#"
      {ACK}
      __dekto.notifications({{op:"listen"}}).then(()=>{{
        __dekto.listenNotifications((response)=>console.log("click", response.id));
        console.log("listening");
      }});
    "#
    );
    let (sender, receiver) = mpsc::channel();
    let running = spawn(options(&source), move |output| {
        let _ = sender.send(output);
    })?;
    let mut reply = None;
    loop {
        match receiver.recv_timeout(Duration::from_secs(10))? {
            Output::NotificationRequest { reply: sent, .. } => reply = Some(sent),
            Output::Ready => break,
            _ => {}
        }
    }
    let responses = running.notification_responses();
    responses.post(click("early", None)?)?;
    // JS answers a heap request only once every lane is empty, so the early click has
    // been taken, with no listener set.
    running.collected_heap()?.recv()?;
    reply
        .ok_or("no notification request")?
        .complete(Ok(NotificationResult::Listening))?;
    let mut text = Vec::new();
    loop {
        if let Output::Console { text: line, .. } =
            receiver.recv_timeout(Duration::from_secs(10))?
        {
            let listening = line == "listening";
            text.push(line);
            if listening {
                break;
            }
        }
    }
    responses.post(click("late", None)?)?;
    loop {
        if let Output::Console { text: line, .. } =
            receiver.recv_timeout(Duration::from_secs(10))?
        {
            let done = line == "click late";
            text.push(line);
            if done {
                break;
            }
        }
    }
    assert_eq!(text, ["listening", "click late"]);
    running.shutdown();
    running.join()?;
    Ok(())
}

/// Fatal and shutdown close both lanes at once: a completed reply and a queued click are
/// dropped without running JS, and later clicks are refused as no session.
#[test]
fn fatal_and_shutdown_drop_ready_replies_and_clicks() -> TestResult {
    for shutdown in [false, true] {
        let source = format!(
            r#"
          {ACK}
          __dekto.listen({{event(){{}},fatal(){{console.log("fatal");}}}});
          __dekto.listenNotifications(()=>console.log("BAD"));
          __dekto.notifications({{op:"get_permission"}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
          console.log("blocked");
        "#
        );
        let (sender, receiver) = mpsc::channel();
        let (resume, blocked) = mpsc::channel::<()>();
        let blocked = Mutex::new(blocked);
        let running = spawn(options(&source), move |output| {
            if let Output::NotificationRequest { reply, .. } = output {
                let granted = NotificationResult::Permission(NotificationPermission::Granted);
                assert_eq!(reply.complete(Ok(granted)), Ok(()));
                return;
            }
            let pause = matches!(&output, Output::Console { text, .. } if text == "blocked");
            let _ = sender.send(output);
            if pause {
                let _ = blocked.lock().map(|receiver| receiver.recv());
            }
        })?;
        // Bound after `running`, so a failing assertion drops it first: the held JS
        // thread is released before dropping `running` joins it.
        let release = resume;
        loop {
            if let Output::Console { text, .. } = receiver.recv_timeout(Duration::from_secs(10))?
                && text == "blocked"
            {
                break;
            }
        }
        let responses = running.notification_responses();
        responses.post(click("queued", None)?)?;
        if shutdown {
            running.shutdown();
        } else {
            running.apply_error(ApplyError::Batch {
                reason: dekto_core::Reason::Revision,
            })?;
        }
        assert_eq!(
            responses.post(click("late", None)?),
            Err(crate::NotificationResponseError::NoSession)
        );
        release.send(())?;
        running.join()?;
        let outputs: Vec<_> = receiver.try_iter().collect();
        assert!(!console_text(&outputs).contains(&"BAD"), "{outputs:?}");
    }
    Ok(())
}

#[test]
fn heap_exhaustion_in_a_getter_stops_the_session_without_callbacks() -> TestResult {
    let outputs = evaluate(&format!(
        r#"
      {ACK}
      __dekto.clipboard({{root:0,op:"get_string"}}).then(()=>console.log("BAD"),()=>console.log("BAD"));
      try {{ __dekto.notifications({{op:"post",get title(){{throw null;}}}}); }} catch (_) {{}}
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
            .any(|output| matches!(output, Output::NotificationRequest { .. }))
    );
    Ok(())
}
