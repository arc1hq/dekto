use super::*;

#[test]
fn fatal_slot_survives_full_queue_and_rejects_later_events() -> TestResult {
    let (sender, receiver) = mpsc::channel();
    let (resume, blocked) = mpsc::channel();
    let blocked = Mutex::new(blocked);
    let mut config = options(
        "__dekto.listen({event(){console.log('event')},fatal(e){console.log(e.kind)}});console.log('blocked')",
    );
    config.limits.message_capacity = 1;
    let handle = spawn(config, move |output| {
        let pause = matches!(&output, Output::Console {text,..} if text == "blocked");
        let _ = sender.send(output);
        if pause {
            let _ = blocked.lock().map(|receiver| receiver.recv());
        }
    })?;
    assert!(matches!(receiver.recv()?, Output::Console { .. }));
    let event = Event {
        node: dekto_core::NodeId::new(0)?,
        kind: dekto_core::EventKind::Press,
    };
    handle.event(event.clone())?;
    assert!(matches!(
        handle.event(event.clone()),
        Err(Error::QueueFull {
            reason: QueueFullReason::Capacity
        })
    ));
    handle.apply_error(ApplyError::Batch {
        reason: dekto_core::Reason::Revision,
    })?;
    handle.apply_error(ApplyError::Batch {
        reason: dekto_core::Reason::Version {
            actual: 1,
            expected: dekto_core::PROTOCOL_VERSION,
        },
    })?;
    assert!(matches!(handle.event(event), Err(Error::Stopped)));
    resume.send(())?;
    handle.join()?;
    let outputs: Vec<_> = receiver.try_iter().collect();
    assert_eq!(console_text(&outputs), ["apply"]);
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Stopped(StopReason::Apply)))
    );
    Ok(())
}

#[test]
fn captured_console_intrinsics_survive_tampering() -> TestResult {
    for mutation in [
        "Math.max = Math.min = () => {throw 1}",
        "globalThis.Number = null",
        "Array.prototype.map = Array.prototype.join = Array.prototype.slice = Array.prototype.includes = () => {throw 1}",
        "Array.prototype[Symbol.iterator] = () => {throw 1}",
        "Object.entries = Object.keys = Object.defineProperty = Object.freeze = () => {throw 1}",
        "Reflect.apply = () => {throw 1}",
        "Function.prototype.call = Function.prototype.bind = () => {throw 1}",
        "String.prototype.toWellFormed = () => {throw 1};globalThis.String = null",
    ] {
        let outputs = evaluate(&format!(
            "{mutation};console.log('still',[1,2],{{value:3}});setTimeout(()=>console.log('timer'),0)"
        ))?;
        assert!(
            console_text(&outputs).contains(&"still [1, 2] {value: 3}"),
            "{mutation}: {outputs:?}"
        );
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Exception { .. })),
            "{outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn large_timer_population_fires_and_clears() -> TestResult {
    let outputs = manual(
        "let count=0;for(let index=0;index<100000;index++)setTimeout(()=>count++,0);setTimeout(()=>console.log(count),0)",
        vec![],
    )?;
    assert_eq!(console_text(&outputs), ["100000"]);
    Ok(())
}

#[test]
fn typed_encoders_match_all_core_wire_variants() -> TestResult {
    use dekto_core::{NodeId, Reason, Resource};
    let id = NodeId::new(65536)?;
    let parent = NodeId::new(0)?;
    let mut reasons = vec![
        Reason::Version {
            actual: 1,
            expected: dekto_core::PROTOCOL_VERSION,
        },
        Reason::Revision,
        Reason::Id {
            id,
            high_water: None,
        },
        Reason::Id {
            id,
            high_water: Some(id),
        },
        Reason::ListRows { id },
        Reason::ListMetadata { id },
        Reason::Missing { id },
        Reason::Kind { id },
        Reason::Attached { id, parent },
        Reason::ChildKind { parent, child: id },
        Reason::Cycle { parent, child: id },
        Reason::NotChild { parent, child: id },
    ];
    for resource in [
        Resource::ListMetadataEntries,
        Resource::BatchListMetadataEntries,
        Resource::TotalListMetadataEntries,
        Resource::Depth,
        Resource::Nodes,
        Resource::Ops,
        Resource::TextBytes,
        Resource::TotalTextBytes,
        Resource::BatchTextBytes,
    ] {
        reasons.push(Reason::Limit {
            resource,
            limit: 42,
            value: 43,
        });
    }
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        check_envelope_encoders(&ctx, parent)?;
        for reason in reasons {
            for error in [
                ApplyError::Batch {
                    reason: reason.clone(),
                },
                ApplyError::Op { op: 7, reason },
            ] {
                ctx.globals().set("encoded", encode::apply(&ctx, &error)?)?;
                let json: String = ctx.eval("JSON.stringify(encoded)")?;
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&json)?,
                    serde_json::to_value(&error)?
                );
                ctx.globals().set(
                    "encoded",
                    encode::fatal(&ctx, &encode::Fatal::Apply(error.clone()))?,
                )?;
                let json: String = ctx.eval("JSON.stringify(encoded)")?;
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&json)?,
                    serde_json::json!({"kind":"apply","error":error})
                );
            }
        }
        let event = Event {
            node: id,
            kind: dekto_core::EventKind::Press,
        };
        ctx.globals().set("encoded", encode::event(&ctx, &event)?)?;
        let json: String = ctx.eval("JSON.stringify(encoded)")?;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json)?,
            serde_json::to_value(&event)?
        );
        let keys = crate::decode::Keys::new(&ctx)?;
        let value: Value = ctx.eval(format!(
            "({{version:{},ops:[]}})",
            dekto_core::PROTOCOL_VERSION
        ))?;
        assert_eq!(
            crate::decode::batch(value, &keys, &dekto_core::FontFamilies::default())?,
            dekto_core::Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops: Vec::new(),
            }
        );
        Ok(())
    })
}

#[test]
fn malformed_registration_preserves_session_and_listeners() -> TestResult {
    let outputs = manual(
        "try{__dekto.acknowledge({version:null})}catch(e){console.log(e instanceof TypeError)};__dekto.acknowledge({version:__dekto.startup.version});__dekto.listen({event(){console.log('retained')},fatal(){}});try{__dekto.listen({event(){}})}catch(e){console.log(e instanceof TypeError)};__dekto.commit({version:__dekto.startup.version,ops:[]})",
        vec![Step::Post(Event {
            node: dekto_core::NodeId::new(0)?,
            kind: dekto_core::EventKind::Press,
        })],
    )?;
    assert_eq!(console_text(&outputs), ["true", "true", "retained"]);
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
fn scheduler_clamps_delays_and_skips_missed_interval_ticks() -> TestResult {
    let runtime = Runtime::new()?;
    let context = Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        let callback: Function = ctx.eval("()=>{}")?;
        let mut scheduler = Scheduler::default();
        let interval =
            scheduler.schedule(&ctx, Persistent::save(&ctx, callback.clone()), 2, 10.0, 0.0)?;
        assert!(scheduler.take(Source::Timer, 1000.0).is_some());
        assert!(scheduler.take(Source::Timer, 1000.0).is_none());
        assert_eq!(scheduler.delay(1000.0), Some(Duration::from_millis(10)));
        scheduler.clear(interval);
        for delay in [f64::NAN, -1.0] {
            scheduler.schedule(
                &ctx,
                Persistent::save(&ctx, callback.clone()),
                1,
                delay,
                0.0,
            )?;
            assert!(scheduler.take(Source::Timer, 0.0).is_some());
        }
        scheduler.schedule(
            &ctx,
            Persistent::save(&ctx, callback),
            1,
            f64::INFINITY,
            0.0,
        )?;
        assert_eq!(
            scheduler.delay(0.0),
            Some(Duration::from_millis(2_147_483_647))
        );
        Ok(())
    })
}

#[test]
fn inspector_uses_defined_placeholder_for_poisoned_array_species() -> TestResult {
    let outputs = evaluate(
        "Object.defineProperty(Array,Symbol.species,{get(){throw 1}});console.log({value:1})",
    )?;
    assert_eq!(console_text(&outputs), ["[Uninspectable]"]);
    Ok(())
}

fn check_envelope_encoders(ctx: &Ctx<'_>, parent: dekto_core::NodeId) -> TestResult {
    let startup = Startup {
        version: dekto_core::PROTOCOL_VERSION,
        roots: vec![parent],
        environment: sample_environment(),
        fonts: dekto_core::FontFamilies::default(),
    };
    ctx.globals()
        .set("encoded", encode::startup(ctx, &startup)?)?;
    let json: String = ctx.eval("JSON.stringify(encoded)")?;
    assert_eq!(serde_json::from_str::<Startup>(&json)?, startup);
    for (fatal, expected) in [
        (
            encode::Fatal::Decode("invalid".into()),
            serde_json::json!({"kind":"decode","message":"invalid"}),
        ),
        (
            encode::Fatal::Version {
                actual: 2,
                expected: dekto_core::PROTOCOL_VERSION,
            },
            serde_json::json!({"kind":"version","actual":2,"expected":dekto_core::PROTOCOL_VERSION}),
        ),
    ] {
        ctx.globals().set("encoded", encode::fatal(ctx, &fatal)?)?;
        let json: String = ctx.eval("JSON.stringify(encoded)")?;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&json)?, expected);
    }
    Ok(())
}

#[test]
fn keyboard_events_encode_owned_payloads() -> TestResult {
    use dekto_core::{EventKind, Key, Modifiers};
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        for kind in [
            EventKind::Focus,
            EventKind::Blur,
            EventKind::KeyDown {
                key: Key::new("é".repeat(16))?,
                modifiers: Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                repeat: true,
            },
            EventKind::KeyUp {
                key: Key::new("enter".into())?,
                modifiers: Modifiers::default(),
            },
        ] {
            let event = Event {
                node: dekto_core::NodeId::new(65536)?,
                kind,
            };
            ctx.globals().set("encoded", encode::event(&ctx, &event)?)?;
            let json: String = ctx.eval("JSON.stringify(encoded)")?;
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&json)?,
                serde_json::to_value(&event)?
            );
        }
        // An invalid key cannot enter the encoder through its owned public input.
        assert!(Key::new("a".repeat(33)).is_err());
        Ok(())
    })
}

#[test]
fn shared_event_payload_validation_precedes_live_encoding() -> TestResult {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    for source in [
        include_str!("../../../../fixtures/protocol/keyboard-events.json"),
        include_str!("../../../../fixtures/protocol/text-events.json"),
        include_str!("../../../../fixtures/protocol/slider.json"),
        include_str!("../../../../fixtures/protocol/image.json"),
        include_str!("../../../../fixtures/protocol/layer.json"),
        include_str!("../../../../fixtures/protocol/context-menu.json"),
        include_str!("../../../../fixtures/protocol/outline.json"),
        include_str!("../../../../fixtures/protocol/windows.json"),
        include_str!("../../../../fixtures/protocol/layout-interests.json"),
    ] {
        let fixture: serde_json::Value = serde_json::from_str(source)?;
        context.with(|ctx| -> TestResult {
            for entry in fixture
                .get("events")
                .and_then(serde_json::Value::as_array)
                .ok_or("missing event fixtures")?
            {
                let wire = entry.get("event").ok_or("missing event")?;
                let decoded = serde_json::from_value::<Event>(wire.clone());
                if entry.get("decode_error") == Some(&serde_json::json!(true)) {
                    assert!(decoded.is_err(), "{wire}");
                } else {
                    ctx.globals()
                        .set("encoded", encode::event(&ctx, &decoded?)?)?;
                    let json: String = ctx.eval("JSON.stringify(encoded)")?;
                    assert_eq!(serde_json::from_str::<serde_json::Value>(&json)?, *wire);
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn default_style_round_trips_through_live_decode_and_serde() -> TestResult {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        let keys = crate::decode::Keys::new(&ctx)?;
        let wire = serde_json::json!({
            "version": dekto_core::PROTOCOL_VERSION,
            "ops": [{"op": "create", "id": 65536, "kind": {"view": {}}}]
        });
        let serde_batch: dekto_core::Batch = serde_json::from_value(wire.clone())?;
        let value: Value = ctx.eval(format!("({wire})"))?;
        let live_batch = crate::decode::batch(value, &keys, &dekto_core::FontFamilies::default())?;
        assert_eq!(live_batch, serde_batch);
        let canonical = serde_json::json!({
            "version": dekto_core::PROTOCOL_VERSION,
            "ops": [{"op": "create", "id": 65536, "kind": {"view": {
                "style": {}, "press": false, "focusable": false,
                "hidden": false, "scroll": "none"
            }}}]
        });
        assert_eq!(serde_json::to_value(&live_batch)?, canonical);
        assert_eq!(
            serde_json::from_value::<dekto_core::Batch>(canonical)?,
            live_batch
        );
        Ok(())
    })
}
