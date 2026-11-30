//! Admission edges that JS alone cannot observe: what a busy host leaves behind, and an
//! exhausted token.
use super::*;
use crate::module::Lane;
use crate::module::tests::Listing;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

/// A host that hands every call back as busy and counts them.
#[derive(Default)]
struct Refusing(AtomicUsize);

impl crate::ModuleHost for Refusing {
    fn submit(&self, call: ModuleCall) -> Result<(), Busy> {
        self.0.fetch_add(1, AtomicOrdering::Relaxed);
        Err(Busy(call))
    }
}

/// Runs `body` with a running session whose module replies arrive in the returned lane.
fn with_session(
    body: impl FnOnce(&Ctx<'_>, &Session, &Lane, &ServiceKeys),
) -> Result<(), Box<dyn std::error::Error>> {
    let runtime = crate::Runtime::new()?;
    let limits = crate::Limits::default();
    let context = crate::Context::full(&runtime)?;
    let reserve = Rc::new(crate::Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = crate::ReserveGuard(&reserve);
    context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
        let lane = Arc::new(Lane::default());
        let state = Session::new(
            limits.memory_bytes,
            Arc::default(),
            reserve.clone(),
            Arc::default(),
        )
        .with_modules(lane.clone());
        *state.phase.borrow_mut() = Phase::Running;
        let keys = ServiceKeys::new(&ctx)?;
        body(&ctx, &state, &lane, &keys);
        state.clear_services();
        Ok(())
    })
}

fn thrown_code(ctx: &Ctx<'_>) -> Option<String> {
    ctx.catch()
        .as_object()
        .and_then(|object| object.get::<_, String>("code").ok())
}

const FILES: Listing = Listing {
    name: "files",
    version: 1,
    functions: &["read"],
};

#[test]
fn a_call_the_host_hands_back_as_busy_leaves_no_reply_and_no_resolver()
-> Result<(), Box<dyn std::error::Error>> {
    let host = Arc::new(Refusing::default());
    let modules = NativeModules::new([(&FILES as &dyn tansy_module::Module, host.clone() as _)])?;
    with_session(|ctx, state, lane, keys| {
        for _ in 0..3 {
            let request = ctx
                .eval::<Value, _>("({module:'files', function:'read', arguments:[1]})")
                .unwrap();
            assert!(state.module(ctx, request, &modules, keys).is_err());
            assert_eq!(thrown_code(ctx).as_deref(), Some("busy"));
        }
        assert_eq!(host.0.load(AtomicOrdering::Relaxed), 3);
        assert!(!lane.ready());
        assert_eq!(state.module_resolvers.len(), 0);
        assert!(matches!(*state.phase.borrow(), Phase::Running));
    })
}

#[test]
fn an_exhausted_token_refuses_before_the_request_is_read() -> Result<(), Box<dyn std::error::Error>>
{
    let host = Arc::new(Refusing::default());
    let modules = NativeModules::new([(&FILES as &dyn tansy_module::Module, host.clone() as _)])?;
    with_session(|ctx, state, _, keys| {
        state.next_call.set(None);
        let request = ctx
            .eval::<Value, _>(
                "({module:'files', function:'read', get arguments() { throw new Error('read'); }})",
            )
            .unwrap();
        assert!(state.module(ctx, request, &modules, keys).is_err());
        assert_eq!(thrown_code(ctx).as_deref(), Some("token_exhausted"));
        assert_eq!(host.0.load(AtomicOrdering::Relaxed), 0);
    })
}

#[test]
fn a_reply_completed_after_the_session_is_cleared_is_dropped()
-> Result<(), Box<dyn std::error::Error>> {
    let host = Arc::new(crate::module::tests::Keeping::default());
    let modules = NativeModules::new([(&FILES as &dyn tansy_module::Module, host.clone() as _)])?;
    with_session(|ctx, state, lane, keys| {
        let request = ctx
            .eval::<Value, _>("({module:'files', function:'read', arguments:[]})")
            .unwrap();
        let promise = state.module(ctx, request, &modules, keys).unwrap();
        assert_eq!(state.module_resolvers.len(), 1);
        state.clear_services();
        assert_eq!(state.module_resolvers.len(), 0);
        let call = host.0.lock().unwrap().pop().unwrap();
        call.into_parts()
            .reply
            .complete(Ok(tansy_module::Value::Null));
        assert!(!lane.ready());
        drop(promise);
    })
}

#[test]
fn a_decoded_call_leaves_no_engine_exception_pending() -> Result<(), Box<dyn std::error::Error>> {
    let host = Arc::new(crate::module::tests::Keeping::default());
    let modules = NativeModules::new([(&FILES as &dyn tansy_module::Module, host.clone() as _)])?;
    with_session(|ctx, state, _, keys| {
        // A plain object, a detached view and a detached buffer each make rquickjs's
        // buffer probes throw as they find nothing.
        for arguments in [
            "[{a: 1}, new Uint8Array(1), new ArrayBuffer(1)]",
            "(() => { const buffer = new ArrayBuffer(2); const view = new Uint8Array(buffer); buffer.transfer(); return [view]; })()",
            "(() => { const buffer = new ArrayBuffer(2); buffer.transfer(); return [buffer]; })()",
        ] {
            let request = ctx
                .eval::<Value, _>(format!(
                    "({{module:'files', function:'read', arguments:{arguments}}})"
                ))
                .unwrap();
            let _ = state.module(ctx, request, &modules, keys);
            let _ = thrown_code(ctx);
            assert!(!ctx.has_exception(), "{arguments}");
        }
        let request = ctx
            .eval::<Value, _>("({module:'files', function:'read', arguments:[{a: 1}]})")
            .unwrap();
        assert!(state.module(ctx, request, &modules, keys).is_ok());
        assert!(!ctx.has_exception());
        host.0.lock().unwrap().clear();
    })
}
