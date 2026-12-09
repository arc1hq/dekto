//! `__dekto.notifications` admission and decoding against a real engine, without a JS
//! thread.
use super::dialog_tests::{POISON, thrown_code};
use super::*;
use crate::notification::{CallId, Completion, ReplyLane, ResponseLane};
use dekto_core::{
    HostApiError, MAX_PENDING_NOTIFICATION_REQUESTS, NotificationCommand, NotificationPermission,
    NotificationRequest, NotificationResponse, NotificationResult,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The lanes a test session's notification replies and clicks arrive in.
struct Lanes {
    replies: Arc<ReplyLane>,
    responses: Arc<ResponseLane>,
}

/// Runs `test` with a running session whose notification lanes are `Lanes`.
fn with_session(
    test: impl FnOnce(&Ctx<'_>, &Session, &ServiceKeys, &Lanes) -> TestResult,
) -> TestResult {
    let runtime = super::super::Runtime::new()?;
    let limits = super::super::Limits::default();
    runtime.set_memory_limit(limits.memory_bytes);
    let context = super::super::Context::full(&runtime)?;
    let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = super::super::ReserveGuard(&reserve);
    context.with(|ctx| -> TestResult {
        let lanes = Lanes {
            replies: Arc::default(),
            responses: Arc::default(),
        };
        let state = Session::new(
            limits.memory_bytes,
            Arc::default(),
            reserve.clone(),
            Arc::default(),
        )
        .with_notifications(lanes.replies.clone(), lanes.responses.clone());
        *state.phase.borrow_mut() = Phase::Running;
        let keys = ServiceKeys::new(&ctx)?;
        let result = test(&ctx, &state, &keys, &lanes);
        state.clear_services();
        result
    })
}

/// What a call sent native: its command and the reply, kept alive by the caller.
type Sent = Option<(NotificationCommand, crate::NotificationReply)>;

/// Calls the member with `source` and returns the code it threw, or `None` when it
/// admitted the call, with what it sent.
fn call(
    ctx: &Ctx<'_>,
    state: &Session,
    keys: &ServiceKeys,
    source: &str,
) -> Result<(Option<String>, Sent), Box<dyn std::error::Error>> {
    let sent = RefCell::new(None);
    let request = ctx.eval::<Value, _>(source)?;
    let result = state.notifications(
        ctx,
        request,
        &|output| {
            if let Output::NotificationRequest { command, reply } = output {
                *sent.borrow_mut() = Some((command, reply));
            }
        },
        keys,
    );
    let code = match result {
        Ok(_) => None,
        Err(_) => Some(thrown_code(ctx).ok_or("no code on the exception")?),
    };
    Ok((code, sent.into_inner()))
}

#[test]
fn admission_refuses_before_any_member_is_read() -> TestResult {
    with_session(|ctx, state, keys, _| {
        let cases: [(Phase, &str); 4] = [
            (Phase::Awaiting, "not_ready"),
            (Phase::Decoding, "reentrant"),
            (Phase::Acknowledging, "reentrant"),
            (
                Phase::Stopped {
                    reason: StopReason::Shutdown,
                    fatal: None,
                },
                "stopped",
            ),
        ];
        for (phase, expected) in cases {
            *state.phase.borrow_mut() = phase;
            let (code, sent) = call(ctx, state, keys, POISON)?;
            assert_eq!(code.as_deref(), Some(expected));
            assert!(sent.is_none());
        }
        *state.phase.borrow_mut() = Phase::Running;
        state.interrupt.store(true, Ordering::Release);
        assert_eq!(
            call(ctx, state, keys, POISON)?.0.as_deref(),
            Some("stopped")
        );
        state.interrupt.store(false, Ordering::Release);
        state.next_notification.set(None);
        assert_eq!(
            call(ctx, state, keys, POISON)?.0.as_deref(),
            Some("token_exhausted")
        );
        Ok(())
    })
}

#[test]
fn a_call_past_the_pending_bound_is_busy_until_js_takes_a_reply() -> TestResult {
    with_session(|ctx, state, keys, lanes| {
        let mut replies = Vec::new();
        for _ in 0..MAX_PENDING_NOTIFICATION_REQUESTS {
            let (code, sent) = call(ctx, state, keys, "({op:'listen'})")?;
            assert_eq!(code, None);
            replies.push(sent.ok_or("nothing sent")?.1);
        }
        assert_eq!(call(ctx, state, keys, POISON)?.0.as_deref(), Some("busy"));
        // A completion waiting for JS still holds its slot.
        let first = replies.remove(0);
        assert_eq!(first.complete(Ok(NotificationResult::Listening)), Ok(()));
        assert_eq!(call(ctx, state, keys, POISON)?.0.as_deref(), Some("busy"));
        let completion = lanes.replies.take().ok_or("no completion")?;
        assert_eq!(completion.id, CallId::FIRST);
        state.complete_notification(ctx, completion)?;
        let (code, sent) = call(ctx, state, keys, "({op:'get_permission'})")?;
        assert_eq!(code, None);
        assert_eq!(
            sent.ok_or("nothing sent")?.0,
            NotificationCommand::GetPermission
        );
        Ok(())
    })
}

#[test]
fn a_request_decodes_exactly_into_the_validated_core_command() -> TestResult {
    with_session(|ctx, state, keys, lanes| {
        let cases = [
            ("({op:'listen'})", NotificationCommand::Listen),
            (
                "({op:'get_permission'})",
                NotificationCommand::GetPermission,
            ),
            (
                "({op:'request_permission'})",
                NotificationCommand::RequestPermission,
            ),
            (
                "({op:'post',title:'T'})",
                NotificationCommand::Post(NotificationRequest {
                    title: "T".into(),
                    subtitle: None,
                    body: None,
                    id: None,
                    data: None,
                    sound: false,
                }),
            ),
            (
                "({sound:true,data:'{\"chat\":7}',id:'chat-7',body:'a\\nb\\tc',subtitle:'S',
                  title:'T\\u007f\\u0085',op:'post'})",
                NotificationCommand::Post(NotificationRequest {
                    title: "T\u{7f}\u{85}".into(),
                    subtitle: Some("S".into()),
                    body: Some("a\nb\tc".into()),
                    id: Some("chat-7".into()),
                    data: Some("{\"chat\":7}".into()),
                    sound: true,
                }),
            ),
        ];
        for (source, expected) in cases {
            let (code, sent) = call(ctx, state, keys, source)?;
            assert_eq!(code, None, "{source}");
            let (command, reply) = sent.ok_or("nothing sent")?;
            assert_eq!(command, expected, "{source}");
            assert_eq!(reply.op(), expected.op());
            let result = match expected {
                NotificationCommand::Listen => NotificationResult::Listening,
                NotificationCommand::Post(_) => NotificationResult::Posted("id".into()),
                _ => NotificationResult::Permission(NotificationPermission::Granted),
            };
            assert_eq!(reply.complete(Ok(result)), Ok(()));
            state.complete_notification(ctx, lanes.replies.take().ok_or("no completion")?)?;
        }
        Ok(())
    })
}

#[test]
fn malformed_requests_are_refused_and_the_session_goes_on() -> TestResult {
    let cases: Vec<(String, &str)> = vec![
        ("null".into(), "invalid_argument"),
        ("undefined".into(), "invalid_argument"),
        ("'listen'".into(), "invalid_argument"),
        ("[]".into(), "invalid_argument"),
        ("(()=>{})".into(), "invalid_argument"),
        ("new Proxy({op:'listen'},{})".into(), "invalid_argument"),
        ("({})".into(), "invalid_argument"),
        ("({op:'dismiss'})".into(), "invalid_argument"),
        ("({op:7})".into(), "invalid_argument"),
        ("({op:'x'.repeat(19)})".into(), "invalid_argument"),
        ("({op:'listen',title:'T'})".into(), "invalid_argument"),
        (
            "({op:'get_permission',sound:true})".into(),
            "invalid_argument",
        ),
        ("({op:'post'})".into(), "invalid_argument"),
        ("({op:'post',body:'B'})".into(), "invalid_argument"),
        ("({op:'post',title:undefined})".into(), "invalid_argument"),
        (
            "({op:'post',title:'T',subtitle:undefined})".into(),
            "invalid_argument",
        ),
        (
            "({op:'post',title:'T',sound:undefined})".into(),
            "invalid_argument",
        ),
        ("({op:'post',title:'T',sound:1})".into(), "invalid_argument"),
        ("({op:'post',title:7})".into(), "invalid_argument"),
        (
            "({op:'post',title:'T',data:null})".into(),
            "invalid_argument",
        ),
        ("({op:'post',title:'T',extra:1})".into(), "invalid_argument"),
        (
            "({op:'post',title:'T',[Symbol()]:1})".into(),
            "invalid_argument",
        ),
        (
            "Object.defineProperty({op:'listen'},'hidden',{value:1})".into(),
            "invalid_argument",
        ),
    ];
    refuses_each(&cases)
}

#[test]
fn texts_over_their_caps_or_breaking_their_rules_are_refused() -> TestResult {
    let cases: Vec<(String, &str)> = vec![
        ("({op:'post',title:''})".into(), "invalid_argument"),
        ("({op:'post',title:'a\\u0001b'})".into(), "invalid_argument"),
        ("({op:'post',title:'a\\nb'})".into(), "invalid_argument"),
        ("({op:'post',title:'\\ud800'})".into(), "invalid_argument"),
        (
            "({op:'post',title:'T',subtitle:'a\\tb'})".into(),
            "invalid_argument",
        ),
        (
            "({op:'post',title:'T',body:'a\\rb'})".into(),
            "invalid_argument",
        ),
        (
            "({op:'post',title:'T',body:'a\\0b'})".into(),
            "invalid_argument",
        ),
        ("({op:'post',title:'T',id:''})".into(), "invalid_argument"),
        (
            "({op:'post',title:'T',id:'a\\u001fb'})".into(),
            "invalid_argument",
        ),
        (
            "({op:'post',title:'T',data:'a\\0b'})".into(),
            "invalid_argument",
        ),
        (
            "({op:'post',title:'T',data:'\\udc00'})".into(),
            "invalid_argument",
        ),
        ("({op:'post',title:'x'.repeat(1025)})".into(), "too_large"),
        (
            "({op:'post',title:'T',subtitle:'x'.repeat(1025)})".into(),
            "too_large",
        ),
        (
            "({op:'post',title:'T',body:'x'.repeat(4097)})".into(),
            "too_large",
        ),
        (
            "({op:'post',title:'T',id:'x'.repeat(257)})".into(),
            "too_large",
        ),
        (
            "({op:'post',title:'T',data:'x'.repeat(4097)})".into(),
            "too_large",
        ),
        // Within the UTF-16 bound but over the byte cap: the exact check still runs.
        (
            "({op:'post',title:'\\u4e00'.repeat(342)})".into(),
            "too_large",
        ),
        // 27,000,000 code units: a 54 MB string whose UTF-8 copy would not fit the heap
        // is refused by its length, before any conversion.
        (
            "({op:'post',title:'T',data:'\\u4e00'.repeat(27000000)})".into(),
            "too_large",
        ),
        (
            "({op:'post',get title(){throw new Error('private')}})".into(),
            "invalid_argument",
        ),
    ];
    refuses_each(&cases)?;
    with_session(|ctx, state, keys, _| {
        // Every cap admits its boundary.
        let fits = "({op:'post',title:'\\u4e00'.repeat(341),subtitle:'x'.repeat(1024),
            body:'x'.repeat(4096),id:'x'.repeat(256),data:'x'.repeat(4096)})";
        let (code, sent) = call(ctx, state, keys, fits)?;
        assert_eq!(code, None);
        assert!(sent.is_some());
        Ok(())
    })
}

/// Calls the member with each source, expecting its code, nothing sent, and the session
/// still running with no call in flight.
fn refuses_each(cases: &[(String, &str)]) -> TestResult {
    with_session(|ctx, state, keys, _| {
        for (source, expected) in cases {
            let (code, sent) = call(ctx, state, keys, source)?;
            assert_eq!(code.as_deref(), Some(*expected), "{source}");
            assert!(sent.is_none(), "{source}");
            assert!(matches!(*state.phase.borrow(), Phase::Running), "{source}");
            assert!(!state.stopped() && !state.exhausted(), "{source}");
            assert_eq!(state.notification_resolvers.len(), 0, "{source}");
        }
        Ok(())
    })
}

#[test]
fn every_stop_path_clears_the_resolvers_and_closes_both_lanes() -> TestResult {
    for stop in 0..3 {
        with_session(|ctx, state, keys, lanes| {
            let (code, sent) = call(ctx, state, keys, "({op:'listen'})")?;
            assert_eq!(code, None);
            let (_, reply) = sent.ok_or("nothing sent")?;
            let (_, late) = call(ctx, state, keys, "({op:'listen'})")?
                .1
                .ok_or("nothing sent")?;
            assert_eq!(reply.complete(Err(HostApiError::Unavailable)), Ok(()));
            let click = NotificationResponse::from_os("a".into(), None).ok_or("refused")?;
            lanes
                .responses
                .offer(click.clone())
                .map_err(|_| "refused")?;
            match stop {
                0 => state.stop(
                    StopReason::Decode {
                        message: "test".into(),
                    },
                    encode::Fatal::Decode("test".into()),
                ),
                1 => assert!(state.exhaust()),
                _ => state.clear_services(),
            }
            assert_eq!(state.notification_resolvers.len(), 0);
            assert!(lanes.replies.take().is_none());
            assert!(lanes.responses.take().is_none());
            // Later completions and clicks have nowhere to go.
            assert_eq!(late.complete(Ok(NotificationResult::Listening)), Ok(()));
            assert!(!lanes.replies.ready());
            assert!(lanes.responses.offer(click).is_err());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn a_dropped_reply_completes_notification_failed() {
    let lane = Arc::new(ReplyLane::default());
    drop(crate::NotificationReply::new(
        lane.clone(),
        CallId::FIRST,
        dekto_core::NotificationOp::Post,
    ));
    let Some(Completion { id, outcome }) = lane.take() else {
        panic!("a dropped reply queues its completion");
    };
    assert_eq!(id, CallId::FIRST);
    assert_eq!(outcome, Err(HostApiError::NotificationFailed));
}
