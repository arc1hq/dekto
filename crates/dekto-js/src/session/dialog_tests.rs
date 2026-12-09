//! `__dekto.dialog` admission and decoding against a real engine, without a JS thread.
use super::*;
use dekto_core::files::{
    Choose, DialogKind, DialogRequest, DialogRequestId, DialogResult, OpenDialog, SaveDialog,
};
use dekto_core::{HostApiError, NodeId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Runs `test` with a running session whose dialog replies arrive in `slot`.
fn with_session(
    test: impl FnOnce(
        &Ctx<'_>,
        &Session,
        &ServiceKeys,
        &Arc<super::super::transport::DialogSlot>,
    ) -> TestResult,
) -> TestResult {
    let runtime = super::super::Runtime::new()?;
    let limits = super::super::Limits::default();
    let context = super::super::Context::full(&runtime)?;
    let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = super::super::ReserveGuard(&reserve);
    context.with(|ctx| -> TestResult {
        let slot = Arc::new(super::super::transport::DialogSlot::default());
        let state = Session::new(
            limits.memory_bytes,
            Arc::default(),
            reserve.clone(),
            Arc::default(),
        )
        .with_dialogs(slot.clone());
        *state.phase.borrow_mut() = Phase::Running;
        let keys = ServiceKeys::new(&ctx)?;
        let result = test(&ctx, &state, &keys, &slot);
        state.clear_services();
        result
    })
}

/// The `code` of the exception `ctx` has pending.
pub(super) fn thrown_code(ctx: &Ctx<'_>) -> Option<String> {
    ctx.catch()
        .as_object()
        .and_then(|object| object.get::<_, String>("code").ok())
}

/// Calls the member with `source` and returns the code it threw, or `None` when it
/// admitted the request, with what it sent.
fn call(
    ctx: &Ctx<'_>,
    state: &Session,
    keys: &ServiceKeys,
    source: &str,
) -> Result<(Option<String>, Option<crate::DialogCommand>), Box<dyn std::error::Error>> {
    let sent = RefCell::new(None);
    let request = ctx.eval::<Value, _>(source)?;
    let result = state.dialog(
        ctx,
        request,
        &|output| {
            if let Output::DialogRequest { command, .. } = output {
                *sent.borrow_mut() = Some(command);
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

/// A request that throws on every trap: admission must refuse it unread.
pub(super) const POISON: &str = "new Proxy({}, {ownKeys(){throw 'BAD'},get(){throw 'BAD'}})";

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
        state.next_dialog.set(None);
        assert_eq!(
            call(ctx, state, keys, POISON)?.0.as_deref(),
            Some("token_exhausted")
        );
        Ok(())
    })
}

#[test]
fn a_second_dialog_is_busy_until_the_first_is_taken() -> TestResult {
    with_session(|ctx, state, keys, slot| {
        let save = "({root:0,op:'save',types:[]})";
        let (code, sent) = call(ctx, state, keys, save)?;
        assert_eq!(code, None);
        let first = sent.ok_or("nothing sent")?.id;
        assert_eq!(first, DialogRequestId::FIRST);
        assert_eq!(call(ctx, state, keys, POISON)?.0.as_deref(), Some("busy"));
        // A completion waiting for JS still holds the slot.
        slot.complete(first, Ok(DialogResult::Cancelled))?;
        assert_eq!(call(ctx, state, keys, POISON)?.0.as_deref(), Some("busy"));
        let result = slot.take()?.ok_or("no completion")?;
        state.complete_dialog(ctx, result)?;
        let (code, sent) = call(ctx, state, keys, save)?;
        assert_eq!(code, None);
        assert_eq!(sent.ok_or("nothing sent")?.id, first.next().ok_or("next")?);
        Ok(())
    })
}

#[test]
fn a_request_decodes_exactly_into_the_validated_core_request() -> TestResult {
    with_session(|ctx, state, keys, slot| {
        let open =
            "({root:3,op:'open',files:true,folders:true,multiple:true,types:['png','tar-gz'],
            message:'Pick',buttonLabel:'Import',writable:true})";
        let (code, sent) = call(ctx, state, keys, open)?;
        assert_eq!(code, None);
        let command = sent.ok_or("nothing sent")?;
        // Root 3 is no startup root: any root below FIRST_NODE_ID may name a window.
        assert_eq!(
            command.request,
            DialogRequest {
                root: NodeId::new(3)?,
                kind: DialogKind::Open(OpenDialog {
                    choose: Choose::FilesAndFolders,
                    multiple: true,
                    types: vec!["png".into(), "tar-gz".into()],
                    message: Some("Pick".into()),
                    button_label: Some("Import".into()),
                    writable: true,
                }),
            }
        );
        slot.complete(command.id, Ok(DialogResult::Cancelled))?;
        state.complete_dialog(ctx, slot.take()?.ok_or("no completion")?)?;
        let save = "({root:0,op:'save',defaultName:'Untitled.txt',types:[]})";
        let (code, sent) = call(ctx, state, keys, save)?;
        assert_eq!(code, None);
        assert_eq!(
            sent.ok_or("nothing sent")?.request,
            DialogRequest {
                root: NodeId::new(0)?,
                kind: DialogKind::Save(SaveDialog {
                    default_name: Some("Untitled.txt".into()),
                    types: Vec::new(),
                    message: None,
                    button_label: None,
                }),
            }
        );
        Ok(())
    })
}

#[test]
fn malformed_requests_are_refused_and_the_session_goes_on() -> TestResult {
    const OPEN: &str = "root:0,op:'open',files:true,folders:false,multiple:false,writable:false";
    let cases: Vec<(String, &str)> =
        vec![
        ("null".into(), "invalid_argument"),
        ("undefined".into(), "invalid_argument"),
        ("'open'".into(), "invalid_argument"),
        ("[]".into(), "invalid_argument"),
        ("(()=>{})".into(), "invalid_argument"),
        (format!("({{{OPEN}}})"), "invalid_argument"),
        ("({op:'save',types:[]})".into(), "invalid_argument"),
        ("({root:0,types:[]})".into(), "invalid_argument"),
        ("({root:0,op:'opened',types:[]})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],files:true})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],message:undefined})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],extra:1})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],[Symbol()]:1})".into(), "invalid_argument"),
        (
            "Object.defineProperty({root:0,op:'save',types:[]},'hidden',{value:1})".into(),
            "invalid_argument",
        ),
        (format!("({{{OPEN},types:[],defaultName:'a'}})"), "invalid_argument"),
        (
            "({root:0,op:'open',files:false,folders:false,multiple:false,writable:false,types:[]})"
                .into(),
            "invalid_argument",
        ),
        (
            "({root:0,op:'open',files:1,folders:false,multiple:false,writable:false,types:[]})"
                .into(),
            "invalid_argument",
        ),
        ("({root:-1,op:'save',types:[]})".into(), "invalid_root"),
        ("({root:0.5,op:'save',types:[]})".into(), "invalid_root"),
        ("({root:'0',op:'save',types:[]})".into(), "invalid_root"),
        ("({root:65536,op:'save',types:[]})".into(), "invalid_root"),
        ("({root:Infinity,op:'save',types:[]})".into(), "invalid_root"),
        ("({root:0,op:'save',types:'png'})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:new Proxy([],{})})".into(), "invalid_argument"),
        (
            "({root:0,op:'save',types:Object.setPrototypeOf(['png'],null)})".into(),
            "invalid_argument",
        ),
        ("({root:0,op:'save',types:[,'png']})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[7]})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:['.png']})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:['']})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:['p/g']})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:['\\ud800']})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:Array(65).fill('png')})".into(), "too_large"),
        ("({root:0,op:'save',types:['x'.repeat(33)]})".into(), "too_large"),
        ("({root:0,op:'save',types:[],defaultName:''})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],defaultName:'.hidden'})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],defaultName:'a/b'})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],defaultName:'x'.repeat(256)})".into(), "too_large"),
        ("({root:0,op:'save',types:[],message:'a\\0b'})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],message:'x'.repeat(4097)})".into(), "too_large"),
        ("({root:0,op:'save',types:[],buttonLabel:''})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],buttonLabel:'a\\nb'})".into(), "invalid_argument"),
        ("({root:0,op:'save',types:[],buttonLabel:'x'.repeat(257)})".into(), "too_large"),
        (
            "({root:0,op:'save',types:[],get message(){throw new Error('private')}})".into(),
            "invalid_argument",
        ),
    ];
    with_session(|ctx, state, keys, _| {
        for (source, expected) in &cases {
            let (code, sent) = call(ctx, state, keys, source)?;
            assert_eq!(code.as_deref(), Some(*expected), "{source}");
            assert!(sent.is_none(), "{source}");
            assert!(matches!(*state.phase.borrow(), Phase::Running), "{source}");
            assert!(!state.dialog_resolvers.pending(), "{source}");
        }
        // Every cap admits its boundary.
        let fits = "({root:65535,op:'save',types:Array(64).fill('x'.repeat(32)),
            defaultName:'x'.repeat(255),message:'x'.repeat(4096),buttonLabel:'x'.repeat(256)})";
        assert_eq!(call(ctx, state, keys, fits)?.0, None);
        Ok(())
    })
}

#[test]
fn every_stop_path_clears_the_resolvers_and_the_reply() -> TestResult {
    for stop in 0..3 {
        with_session(|ctx, state, keys, slot| {
            let (code, sent) = call(ctx, state, keys, "({root:0,op:'save',types:[]})")?;
            assert_eq!(code, None);
            let id = sent.ok_or("nothing sent")?.id;
            slot.complete(id, Err(HostApiError::Unavailable))?;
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
            assert!(!state.dialog_resolvers.pending());
            assert!(slot.take()?.is_none());
            // The old token can no longer store a reply.
            assert!(slot.complete(id, Ok(DialogResult::Cancelled)).is_err());
            Ok(())
        })?;
    }
    Ok(())
}
