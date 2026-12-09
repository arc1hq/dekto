use super::*;
use crate::properties::define_own;
use dekto_core::{EventKind, NodeId, Reason};

fn pollution(throws: bool) -> String {
    format!(
        r"
        let setterCalls = 0;
        const poisoned = {{set(value) {{setterCalls++; {}}}, configurable:true}};
        for (const name of ['node','kind','text','selection','anchor','head','composing',
          'start','end','revision','sync','priority','version','roots','error','level',
          'reason','code','id','op','message','expected','actual','environment','root',
          'color_scheme','window','width','height','scale','font_scale','fonts'])
          Object.defineProperty(Object.prototype,name,poisoned);
        Object.defineProperty(Array.prototype,'0',poisoned);
        ",
        if throws { "throw 'poisoned';" } else { "" }
    )
}

#[test]
fn native_events_reach_listener_despite_prototype_setters() -> TestResult {
    for throws in [false, true] {
        let source = format!(
            "{};__dekto.listen({{event(event){{delete Array.prototype[0];console.log(JSON.stringify(event));console.log(setterCalls)}},fatal(){{}}}})",
            pollution(throws)
        );
        let event = Event {
            node: NodeId::new(65536)?,
            kind: EventKind::ChangeText(dekto_core::TextChange::new(
                "typed 😀".into(),
                7,
                dekto_core::TextSelection {
                    anchor: dekto_core::editing::Utf16Offset(1),
                    head: dekto_core::editing::Utf16Offset(3),
                },
                Some(dekto_core::TextRange {
                    start: dekto_core::editing::Utf16Offset(0),
                    end: dekto_core::editing::Utf16Offset(3),
                }),
            )?),
        };
        let expected = serde_json::to_value(&event)?;
        let outputs = manual(&source, vec![Step::Post(event)])?;
        let lines = console_text(&outputs);
        assert_eq!(lines.len(), 2, "{outputs:?}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(lines.first().ok_or("missing payload")?)?,
            expected
        );
        assert_eq!(*lines.get(1).ok_or("missing count")?, "0");
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Exception { .. }))
        );
    }
    Ok(())
}

#[test]
fn native_fatal_reaches_listener_despite_prototype_setters() -> TestResult {
    for throws in [false, true] {
        let source = format!(
            "{};__dekto.listen({{event(){{}},fatal(fatal){{delete Array.prototype[0];console.log(JSON.stringify(fatal));console.log(setterCalls)}}}})",
            pollution(throws)
        );
        let error = ApplyError::Op {
            op: 3,
            reason: Reason::Missing {
                id: NodeId::new(65536)?,
            },
        };
        let expected = serde_json::json!({"kind":"apply","error":error});
        let outputs = manual(&source, vec![Step::Apply(error)])?;
        let lines = console_text(&outputs);
        assert_eq!(lines.len(), 2, "{outputs:?}");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(lines.first().ok_or("missing payload")?)?,
            expected
        );
        assert_eq!(*lines.get(1).ok_or("missing count")?, "0");
    }
    Ok(())
}

#[test]
fn native_startup_and_fatal_have_literal_descriptors_despite_prototype_setters() -> TestResult {
    for throws in [false, true] {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        context.with(|ctx| -> TestResult {
            ctx.eval::<(), _>(pollution(throws))?;
            assert_eq!(ctx.eval::<i32, _>("setterCalls")?, 0, "pollution itself");
            let startup = Startup {
                version: dekto_core::PROTOCOL_VERSION,
                roots: vec![NodeId::new(0)?],
                environment: sample_environment(),
                fonts: declared_fonts(&["Inter", "Lora"])?,
            };
            define_own(&ctx.globals(), "encoded", encode::startup(&ctx, &startup)?)?;
            // QuickJS JSON.stringify itself writes index zero on a scratch array via [[Set]].
            // Remove that trap only after native has finished constructing the payload.
            assert_eq!(ctx.eval::<i32, _>("setterCalls")?, 0);
            ctx.eval::<(), _>("delete Array.prototype[0]")?;
            let json: String = ctx.eval("JSON.stringify(encoded)")?;
            assert_eq!(serde_json::from_str::<Startup>(&json)?, startup);
            assert!(ctx.eval::<bool, _>(r"
                function literal(object) {
                  return Object.keys(object).every(key => {
                    const descriptor = Object.getOwnPropertyDescriptor(object,key);
                    return descriptor.writable && descriptor.enumerable && descriptor.configurable &&
                      Object.hasOwn(descriptor,'value');
                  });
                }
                literal(encoded) && literal(encoded.roots) && encoded.roots.length === 1 &&
                  Object.hasOwn(encoded.roots,'0') && literal(encoded.fonts) &&
                  encoded.fonts.length === 2 && Object.hasOwn(encoded.fonts,'1') &&
                  literal(encoded.environment) &&
                  literal(encoded.environment.window) && setterCalls === 0
            ")?);
            for fatal in [
                encode::Fatal::Decode("invalid".into()),
                encode::Fatal::Version { expected: 28, actual: 1 },
            ] {
                define_own(&ctx.globals(), "encoded", encode::fatal(&ctx, &fatal)?)?;
                assert!(ctx.eval::<bool, _>("literal(encoded) && setterCalls === 0")?);
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn native_host_members_ignore_prototype_setters_during_installation() -> TestResult {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    let config = options("");
    let reserve = Rc::new(Reserve::arm(&context, config.limits.memory_bytes)?);
    let _guard = crate::ReserveGuard(&reserve);
    let shutdown = Arc::new(AtomicBool::new(false));
    let inbox = Arc::new(transport::Inbox::new(4));
    let state = Rc::new(Session::new(
        config.limits.memory_bytes,
        shutdown.clone(),
        reserve.clone(),
        inbox.alerts.clone(),
    ));
    let clock: Rc<dyn Clock> = Rc::new(ManualClock {
        inbox,
        sender: mpsc::sync_channel(4).0,
        steps: RefCell::default(),
        wakes: Cell::new(0),
        milliseconds: Cell::new(0.0),
        shutdown,
    });
    let keys = context.with(|ctx| -> rquickjs::Result<_> {
        ctx.eval::<(), _>(
            r"
          let setterCalls = 0;
          for (const key of ['schedule','clear','acknowledge','commit','caught','alert'])
            Object.defineProperty(Object.prototype,key,{
              set(){setterCalls++;throw 'poisoned'}, configurable:true
            });
        ",
        )?;
        crate::decode::Keys::new(&ctx).map(Rc::new)
    })?;
    let sink: Rc<dyn Fn(Output)> = Rc::new(|_| {});
    let control = install(
        &context,
        crate::host::Installing {
            options: config,
            updates: &crate::UpdateFeed::default(),
            state: &state,
            sink: &sink,
            clock: &clock,
            scheduler: &Rc::new(RefCell::new(Scheduler::default())),
            keys: &keys,
        },
    )?;
    context.with(|ctx| -> TestResult {
        assert!(ctx.eval::<bool, _>(
            r"
          setterCalls === 0 && ['acknowledge','commit','caught','alert'].every(
            key => Object.hasOwn(__dekto,key) && typeof __dekto[key] === 'function')
        "
        )?);
        Ok(())
    })?;
    drop(control);
    Ok(())
}
