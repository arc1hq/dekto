use super::*;

/// A wide string that fits the production heap but whose UTF-8 copy would not must
/// reject `too_large` without converting, and leave the session running.
#[test]
fn oversized_wide_text_rejects_too_large_before_any_copy() -> Result<(), Box<dyn std::error::Error>>
{
    let runtime = super::super::Runtime::new()?;
    let limits = super::super::Limits::default();
    runtime.set_memory_limit(limits.memory_bytes);
    let context = super::super::Context::full(&runtime)?;
    let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = super::super::ReserveGuard(&reserve);
    context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
        let state = Session::new(
            limits.memory_bytes,
            Arc::default(),
            reserve.clone(),
            Arc::default(),
        );
        *state.phase.borrow_mut() = Phase::Running;
        let keys = ServiceKeys::new(&ctx)?;
        let roots = [dekto_core::NodeId::new(0)?];
        // 27,000,000 CJK code units: a 54 MB string whose UTF-8 copy needs 81 MB more.
        for (text, expected) in [
            ("'\\u4e00'.repeat(27000000)", "too_large"),
            // Within the unit bound but over the byte cap: the exact check still runs.
            ("'\\u4e00'.repeat(349526)", "too_large"),
            ("'\\ud800'", "invalid_argument"),
        ] {
            let request =
                ctx.eval::<Value, _>(format!("({{root:0, op:'set_string', text:{text}}})"))?;
            let result = state.service(&ctx, request, true, &roots, &|_| {}, &keys);
            assert!(result.is_err());
            let thrown = ctx.catch();
            let code = thrown
                .as_object()
                .and_then(|object| object.get::<_, String>("code").ok());
            assert_eq!(code.as_deref(), Some(expected), "{text}");
            assert!(!state.stopped() && !state.exhausted(), "{text}");
            assert!(matches!(*state.phase.borrow(), Phase::Running), "{text}");
        }
        let sent = std::cell::Cell::new(0);
        let request =
            ctx.eval::<Value, _>("({root:0, op:'set_string', text:'\\u4e00'.repeat(349525)})")?;
        state.service(
            &ctx,
            request,
            true,
            &roots,
            &|output| {
                if let Output::ClipboardRequest { command, .. } = output
                    && let dekto_core::ClipboardOperation::SetString { text } =
                        command.request.operation
                {
                    sent.set(text.len());
                }
            },
            &keys,
        )?;
        assert_eq!(sent.get(), 349_525 * 3);
        Ok(())
    })
}

#[test]
fn service_token_exhaustion_precedes_payload_reads() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = super::super::Runtime::new()?;
    let context = super::super::Context::full(&runtime)?;
    let limits = super::super::Limits::default();
    let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = super::super::ReserveGuard(&reserve);
    context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
        let state = Session::new(
            limits.memory_bytes,
            Arc::default(),
            reserve.clone(),
            Arc::default(),
        );
        *state.phase.borrow_mut() = Phase::Running;
        state.next_clipboard.set(None);
        state.next_link.set(None);
        let keys = ServiceKeys::new(&ctx)?;
        for clipboard in [true, false] {
            let payload = ctx.eval("new Proxy({}, {ownKeys(){throw 'BAD'},get(){throw 'BAD'}})")?;
            assert!(
                state
                    .service(
                        &ctx,
                        payload,
                        clipboard,
                        &[dekto_core::NodeId::new(0)?],
                        &|_| {},
                        &keys
                    )
                    .is_err()
            );
            let error = ctx.catch().into_object().ok_or("missing error")?;
            assert_eq!(error.get::<_, String>("code")?, "token_exhausted");
        }
        Ok(())
    })
}

#[test]
fn all_service_stop_paths_clear_resolvers_and_reply_storage()
-> Result<(), Box<dyn std::error::Error>> {
    let runtime = super::super::Runtime::new()?;
    let context = super::super::Context::full(&runtime)?;
    let limits = super::super::Limits::default();
    let reserve = Rc::new(Reserve::arm(&context, limits.memory_bytes)?);
    let _guard = super::super::ReserveGuard(&reserve);
    context.with(|ctx| -> Result<(), Box<dyn std::error::Error>> {
        let keys = ServiceKeys::new(&ctx)?;
        for stop in 0..3 {
            let clipboard = Arc::new(super::super::transport::ClipboardSlot::default());
            let linking = Arc::new(super::super::transport::LinkSlot::default());
            let state = Session::new(
                limits.memory_bytes,
                Arc::default(),
                reserve.clone(),
                Arc::default(),
            )
            .with_services(clipboard.clone(), linking.clone());
            *state.phase.borrow_mut() = Phase::Running;
            let roots = [dekto_core::NodeId::new(0)?];
            let get = state.service(
                &ctx,
                ctx.eval("({root:0,op:'get_string'})")?,
                true,
                &roots,
                &|_| {},
                &keys,
            )?;
            let open = state.service(
                &ctx,
                ctx.eval("({root:0,op:'open_url',url:'https://h'})")?,
                false,
                &roots,
                &|_| {},
                &keys,
            )?;
            clipboard.complete(
                dekto_core::ClipboardRequestId::FIRST,
                Err(dekto_core::HostApiError::Unavailable),
            )?;
            linking.complete(
                dekto_core::LinkRequestId::FIRST,
                Err(dekto_core::HostApiError::Unavailable),
            )?;
            match stop {
                0 => state.stop(
                    StopReason::Decode {
                        message: "test".into(),
                    },
                    encode::Fatal::Decode("test".into()),
                ),
                1 => {
                    assert!(state.exhaust());
                }
                _ => state.clear_services(),
            }
            assert!(!state.clipboard_resolvers.pending());
            assert!(!state.linking_resolvers.pending());
            assert!(clipboard.take()?.is_none());
            assert!(linking.take()?.is_none());
            assert_eq!(get.state(), rquickjs::promise::PromiseState::Pending);
            assert_eq!(open.state(), rquickjs::promise::PromiseState::Pending);
        }
        Ok(())
    })
}
