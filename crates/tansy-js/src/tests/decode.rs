use super::*;
use tansy_core::{
    Color, Cursor, Kind, NodeId, Op, Overflow, Overlay, Patch, Props, PropsPatch, Scroll, Style,
    TextInputPatch,
};

#[test]
fn fixtures_agree_with_core_serde() -> TestResult {
    for entry in std::fs::read_dir(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/protocol"
    ))? {
        let path = entry?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let fixture: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
        if let Some(steps) = fixture.get("steps").and_then(serde_json::Value::as_array) {
            for step in steps {
                let Some(batch) = step.get("batch") else {
                    continue;
                };
                let outputs = evaluate(&format!(
                    "__tansy.acknowledge({{version:__tansy.startup.version}}); try {{ __tansy.commit({batch}); }} catch(error) {{ console.log(error instanceof TypeError); }}"
                ))?;
                if step.get("decode_error").is_some() {
                    assert!(
                        outputs
                            .iter()
                            .all(|output| !matches!(output, Output::Batch(_))),
                        "{}: {batch}",
                        path.display()
                    );
                    assert!(outputs.iter().any(|output| matches!(output, Output::Console { text, .. } if text == "true")), "{outputs:?}");
                } else {
                    let expected: Batch = serde_json::from_value(batch.clone())?;
                    assert!(
                        outputs.iter().any(
                            |output| matches!(output, Output::Batch(actual) if *actual == expected)
                        ),
                        "{}: {batch}: {outputs:?}",
                        path.display()
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn hostile_decode_and_reentrancy() -> TestResult {
    for (expression, path) in [
        (
            "{version:__tansy.startup.version,ops:[{op:'text',id:1,text:undefined}]}",
            "ops[0].text",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'destroy',id:1.5}]}",
            "ops[0].id",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'destroy',id:9007199254740992}]}",
            "ops[0].id",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{gap:null}}}}]}",
            "ops[0].kind.view.style.gap",
        ),
        (
            "{version:__tansy.startup.version,ops:new Proxy([], {get(t,k){if(k==='length')return 100001;return t[k]}})}",
            "ops",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'text',id:1,text:'x'.repeat(1048577)}]}",
            "ops[0].text",
        ),
        (
            "{version:__tansy.startup.version,ops:[{get op(){throw Error('getter')},id:1}]}",
            "ops[0]",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}}); try {{__tansy.commit({expression})}} catch(e) {{console.log(e instanceof TypeError, e.message)}}"
        ))?;
        assert!(outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with("true ") && text.contains(path))), "{expression}: {outputs:?}");
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version}); __tansy.commit({version:__tansy.startup.version,get ops(){try{__tansy.commit({version:__tansy.startup.version,ops:[]})}catch(e){console.log('reentrant')}return []}});",
    )?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Console {text,..} if text == "reentrant"))
    );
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
fn exact_style_paths_and_batch_text_budget() -> TestResult {
    for (expression, path) in [
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{gap:-1}}}}]}",
            "ops[0].kind.view.style.gap",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{width:{points:-1}}}}}]}",
            "ops[0].kind.view.style.width",
        ),
        (
            "{version:__tansy.startup.version,ops:Array.from({length:17},(_,id)=>({op:'text',id,text:'x'.repeat(1048576)}))}",
            "ops[16].text",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{color:[0,0,0,256]}}}}]}",
            "ops[0].kind.view.style.color",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output,Output::Console {text,..} if text.starts_with(path))),
            "{outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn scroll_and_overflow_decode_errors_name_their_path() -> TestResult {
    for (expression, message) in [
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{scroll:'none'}}}]}",
            "ops[0].kind.text.scroll: unknown field",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{scroll:'diagonal'}}}]}",
            "ops[0].kind.view.scroll: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{scroll:null}}}]}",
            "ops[0].kind.view.scroll: expected string",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{scroll:{set:'up'}}}]}",
            "ops[0].props.scroll.set: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{overflow:'scroll'}}}}]}",
            "ops[0].kind.view.style.overflow: unknown variant",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == message)),
            "{expression}: {outputs:?}"
        );
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{scroll:'both',style:{overflow:'hidden'}}}},{op:'patch',id:65536,props:{scroll:'reset'}}]})",
    )?;
    let expected = Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: NodeId::new(65_536)?,
                kind: Kind::View(Props {
                    scroll: Scroll::Both,
                    style: Style {
                        overflow: Some(Overflow::Hidden),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                }),
            },
            Op::Patch {
                id: NodeId::new(65_536)?,
                props: PropsPatch {
                    scroll: Patch::Reset,
                    ..PropsPatch::default()
                },
            },
        ],
    };
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(batch) if *batch == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn overlay_and_cursor_decode_errors_name_their_path() -> TestResult {
    for (expression, message) in [
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{hover_style:null}}}]}",
            "ops[0].kind.view.hover_style: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{pressed_style:[]}}}]}",
            "ops[0].kind.text.pressed_style: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{hover_style:{cursor:null}}}}]}",
            "ops[0].kind.text.hover_style.cursor: expected string",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{cursor:'hand'}}}}]}",
            "ops[0].kind.view.style.cursor: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{hover_style:{set:{shadow:1}}}}]}",
            "ops[0].props.hover_style.set.shadow: unknown field",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{pressed_style:'clear'}}]}",
            "ops[0].props.pressed_style: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{pressed_style:{set:{color:[0,0,0,256]}}}}]}",
            "ops[0].props.pressed_style.set.color[3]: expected nonnegative safe integer",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == message)),
            "{expression}: {outputs:?}"
        );
    }
    // Valid overlays decode on View and Text, and an empty one decodes as none.
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{style:{cursor:'text'},hover_style:{color:[1,2,3,255]},pressed_style:{}}}},{op:'patch',id:65536,props:{hover_style:'reset',pressed_style:{set:{cursor:'pointer'}}}}]})",
    )?;
    let expected = Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: NodeId::new(65_536)?,
                kind: Kind::Text(Props {
                    style: Style {
                        cursor: Some(Cursor::Text),
                        ..Style::default()
                    }
                    .into(),
                    hover_style: Overlay::new(Style {
                        color: Some(Color::from([1, 2, 3, 255])),
                        ..Style::default()
                    }),
                    ..Props::default()
                }),
            },
            Op::Patch {
                id: NodeId::new(65_536)?,
                props: PropsPatch {
                    hover_style: Patch::Reset,
                    pressed_style: Patch::Set(Overlay::new(Style {
                        cursor: Some(Cursor::Pointer),
                        ..Style::default()
                    })),
                    ..PropsPatch::default()
                },
            },
        ],
    };
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(batch) if *batch == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn startup_fixture_and_invalid_configuration() -> TestResult {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/protocol/startup.json"))?;
    let startup: Startup =
        serde_json::from_value(fixture.get("startup").cloned().ok_or("missing startup")?)?;
    let ack = fixture.get("acknowledgement").ok_or("missing ack")?;
    let (sender, receiver) = mpsc::channel();
    let mut config = options(&format!(
        "__tansy.acknowledge({ack});console.log(__tansy.startup.roots)"
    ));
    config.startup = startup;
    let handle = spawn(config, move |output| {
        let _ = sender.send(output);
    })?;
    let mut outputs = Vec::new();
    loop {
        let output = receiver.recv()?;
        let ready = matches!(output, Output::Ready);
        outputs.push(output);
        if ready {
            break;
        }
    }
    handle.shutdown();
    handle.join()?;
    assert_eq!(console_text(&outputs), ["[0]"]);
    let mut config = options("");
    config.startup.version = 1;
    assert!(matches!(
        spawn(config, |_| {}),
        Err(Error::StartupVersion(1))
    ));
    let mut config = options("");
    config.limits.stack_bytes = 0;
    assert!(matches!(spawn(config, |_| {}), Err(Error::Limits)));
    Ok(())
}

#[test]
fn hidden_and_symbol_keys_are_rejected() -> TestResult {
    for value in [
        "Object.defineProperty({version:__tansy.startup.version,ops:[]},'hidden',{value:1})",
        "Object.assign({version:__tansy.startup.version,ops:[]},{[Symbol('extra')]:1})",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({value})}}catch(e){{console.log(e instanceof TypeError)}}"
        ))?;
        assert_eq!(console_text(&outputs), ["true"]);
    }
    Ok(())
}

#[test]
fn acknowledgement_getters_cannot_acknowledge_twice() -> TestResult {
    let outputs = evaluate(
        "__tansy.acknowledge({get version(){try{__tansy.acknowledge({version:__tansy.startup.version})}catch(e){console.log('nested')}try{__tansy.commit({version:__tansy.startup.version,ops:[]})}catch(e){console.log('not running')}return __tansy.startup.version}})",
    )?;
    assert_eq!(console_text(&outputs), ["nested", "not running"]);
    assert_eq!(
        outputs
            .iter()
            .filter(|output| matches!(output, Output::Acknowledged(_)))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn lone_surrogates_are_rejected_in_batches_and_replaced_in_console() -> TestResult {
    let outputs = evaluate(
        "console.log('\\ud800');__tansy.acknowledge({version:__tansy.startup.version});try{__tansy.commit({version:__tansy.startup.version,ops:[{op:'text',id:1,text:'\\ud800'}]})}catch(e){console.log(e instanceof TypeError)}",
    )?;
    assert_eq!(console_text(&outputs), ["\u{fffd}", "true"]);
    Ok(())
}

#[test]
fn magnitude_error_reports_path_value_and_bound() -> TestResult {
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});try{__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{gap:16777217}}}}]})}catch(error){console.log(error.message)}",
    )?;
    assert!(
        console_text(&outputs)
            .iter()
            .any(|text| text.contains("ops[0].kind.view.style.gap")
                && text.contains("16777217")
                && text.contains("16777216"))
    );
    Ok(())
}

#[test]
fn focus_group_columns_decode_errors_name_their_path() -> TestResult {
    for (focus_group, message) in [
        (
            "{columns:0}",
            "columns: focus_group columns must be an integer in 1..=1024",
        ),
        (
            "{columns:1025}",
            "columns: focus_group columns must be an integer in 1..=1024",
        ),
        (
            "{columns:65536}",
            "columns: focus_group columns must be an integer in 1..=1024",
        ),
        (
            "{columns:7.5}",
            "columns: expected nonnegative safe integer",
        ),
        ("{columns:'7'}", "columns: expected number"),
        ("{columns:null}", "columns: expected number"),
        (
            "{orientation:'horizontal',columns:7}",
            "columns: focus_group columns requires orientation both",
        ),
        (
            "{orientation:'vertical',columns:7}",
            "columns: focus_group columns requires orientation both",
        ),
    ] {
        for (expression, path) in [
            (
                format!(
                    "{{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{focus_group:{focus_group}}}}}}}]}}"
                ),
                "ops[0].kind.view.focus_group.",
            ),
            (
                format!(
                    "{{version:__tansy.startup.version,ops:[{{op:'patch',id:65536,props:{{focus_group:{{set:{focus_group}}}}}}}]}}"
                ),
                "ops[0].props.focus_group.set.",
            ),
        ] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
            ))?;
            let expected = format!("{path}{message}");
            assert!(
                outputs.iter().any(
                    |output| matches!(output, Output::Console { text, .. } if *text == expected)
                ),
                "{expression}: {outputs:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn focus_overlay_decode_errors_name_their_path() -> TestResult {
    for (expression, message) in [
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{focus_style:null}}}]}",
            "ops[0].kind.view.focus_style: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{pressed_style:[]}}}]}",
            "ops[0].kind.text.pressed_style: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{focus_style:{cursor:null}}}}]}",
            "ops[0].kind.text.focus_style.cursor: expected string",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{cursor:'hand'}}}}]}",
            "ops[0].kind.view.style.cursor: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{focus_style:{set:{shadow:1}}}}]}",
            "ops[0].props.focus_style.set.shadow: unknown field",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{pressed_style:'clear'}}]}",
            "ops[0].props.pressed_style: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{pressed_style:{set:{color:[0,0,0,256]}}}}]}",
            "ops[0].props.pressed_style.set.color[3]: expected nonnegative safe integer",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == message)),
            "{expression}: {outputs:?}"
        );
    }
    // Valid overlays decode on View and Text, and an empty one decodes as none.
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{style:{cursor:'text'},focus_style:{color:[1,2,3,255]},pressed_style:{}}}},{op:'patch',id:65536,props:{focus_style:'reset',pressed_style:{set:{cursor:'pointer'}}}}]})",
    )?;
    let expected = Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: NodeId::new(65_536)?,
                kind: Kind::Text(Props {
                    style: Style {
                        cursor: Some(Cursor::Text),
                        ..Style::default()
                    }
                    .into(),
                    focus_style: Overlay::new(Style {
                        color: Some(Color::from([1, 2, 3, 255])),
                        ..Style::default()
                    }),
                    ..Props::default()
                }),
            },
            Op::Patch {
                id: NodeId::new(65_536)?,
                props: PropsPatch {
                    focus_style: Patch::Reset,
                    pressed_style: Patch::Set(Overlay::new(Style {
                        cursor: Some(Cursor::Pointer),
                        ..Style::default()
                    })),
                    ..PropsPatch::default()
                },
            },
        ],
    };
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(batch) if *batch == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn focusable_live_decode_and_patch_are_exact() -> TestResult {
    for expression in [
        "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{focusable:null}}}]}",
        "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{focusable:1}}}]}",
        "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{focusable:{set:'true'}}}]}",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(error){{console.log(error.message)}}"
        ))?;
        assert!(outputs.iter().any(|output| matches!(output, Output::Console { text, .. } if text.contains("focusable") && text.contains("expected boolean"))));
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{focusable:true}}},{op:'patch',id:65536,props:{focusable:'reset',focus_style:'keep'}}]})",
    )?;
    assert!(outputs.iter().any(|output| matches!(output, Output::Batch(batch) if matches!(batch.ops.first(), Some(Op::Create {kind: Kind::View(props), ..}) if props.focusable) && matches!(batch.ops.get(1),Some(Op::Patch {props,..}) if props.focusable == Patch::Reset && props.focus_style == Patch::Keep))));
    Ok(())
}

#[test]
fn live_list_measurements_reject_nonfinite_and_boundaries() -> TestResult {
    for field in ["item_extent", "estimated_item_extent", "overscan"] {
        for value in ["0", "-1", "NaN", "Infinity", "16777216", "16777217"] {
            let valid = value == "16777216" || (field == "overscan" && value == "0");
            let list = if field == "overscan" {
                format!("{{axis:'vertical',item_extent:40,overscan:{value}}}")
            } else {
                format!("{{axis:'vertical',{field}:{value}}}")
            };
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{list:{list}}}}}}}]}})}}catch(error){{console.log(error.message)}}"
            ))?;
            assert_eq!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Batch(_))),
                valid,
                "{field}: {value}: {outputs:?}"
            );
            if !valid {
                assert!(outputs.iter().any(
                    |output| matches!(output, Output::Console { text, .. } if text.contains(field))
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn input_wire_rejects_hostile_fields_before_core_application() -> TestResult {
    for (props, field) in [
        ("{default_value:'\\ud800'}", "default_value"),
        ("{placeholder:'\\udfff'}", "placeholder"),
        ("{editable:null}", "editable"),
        ("{max_length_utf16:1.5}", "max_length_utf16"),
        ("{change_text:1}", "change_text"),
        ("{submit:undefined}", "submit"),
        ("{scroll:'none'}", "scroll"),
        ("{multiline:true}", "multiline"),
        ("{secure:true}", "secure"),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{text_input:{props}}}}}]}})}}catch(error){{console.log(error.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_)))
        );
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if text.contains(field))
            ),
            "{outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn input_wire_and_core_reject_controlled_mode_atomically() -> TestResult {
    for expression in [
        "{op:'create',id:65536,kind:{text_input:{value:'controlled',default_value:'both'}}}",
        "{op:'patch',id:65536,props:{value:'reset'}}",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({{version:__tansy.startup.version,ops:[{expression}]}})"
        ))?;
        let mut tree = tansy_core::Tree::new();
        if expression.contains("patch") {
            tree.apply(Batch {
                version: tansy_core::PROTOCOL_VERSION,
                ops: vec![Op::Create {
                    id: NodeId::new(65536)?,
                    kind: Kind::TextInput(Box::default()),
                }],
            })?;
        }
        let before = tree.clone();
        let decoded = outputs
            .into_iter()
            .find_map(|output| match output {
                Output::Batch(batch) => Some(batch),
                _ => None,
            })
            .ok_or("input batch missing")?;
        assert!(matches!(
            tree.apply(decoded),
            Err(tansy_core::ApplyError::Op {
                reason: tansy_core::Reason::InputMode { .. },
                ..
            })
        ));
        assert_eq!(tree, before);
    }
    Ok(())
}

#[test]
fn submit_encodes_without_payload() -> TestResult {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        let event = Event {
            node: NodeId::new(65536)?,
            kind: tansy_core::EventKind::Submit,
        };
        ctx.globals().set("encoded", encode::event(&ctx, &event)?)?;
        let json: String = ctx.eval("JSON.stringify(encoded)")?;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json)?,
            serde_json::json!({"node":65536,"kind":"submit","priority":"discrete"})
        );
        Ok(())
    })
}

#[test]
fn input_error_encoders_match_core_wire_shape() -> TestResult {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        for reason in [
            tansy_core::Reason::StepperRange {
                id: NodeId::new(65536)?,
            },
            tansy_core::Reason::StepperMode {
                id: NodeId::new(65536)?,
            },
            tansy_core::Reason::StepperRevision {
                id: NodeId::new(65536)?,
            },
            tansy_core::Reason::InputMode {
                id: NodeId::new(65536)?,
            },
            tansy_core::Reason::InputText {
                id: NodeId::new(65536)?,
            },
        ] {
            let error = tansy_core::ApplyError::Op { op: 1, reason };
            ctx.globals().set("encoded", encode::apply(&ctx, &error)?)?;
            let json: String = ctx.eval("JSON.stringify(encoded)")?;
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&json)?,
                serde_json::to_value(&error)?
            );
        }
        Ok(())
    })
}

#[test]
fn live_patch_decoder_boxes_input_fields_only_when_one_changes() -> TestResult {
    let decode = |props: &str| -> Result<PropsPatch, Box<dyn std::error::Error>> {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'patch',id:65536,props:{props}}}]}})"
        ))?;
        outputs
            .into_iter()
            .find_map(|output| match output {
                Output::Batch(batch) => batch.ops.into_iter().next(),
                _ => None,
            })
            .and_then(|op| match op {
                Op::Patch { props, .. } => Some(props),
                _ => None,
            })
            .ok_or_else(|| "no patch decoded".into())
    };
    assert_eq!(decode("{style:'reset',focusable:{set:true}}")?.input, None);
    assert_eq!(decode("{default_value:'keep',submit:'keep'}")?.input, None);
    let patch = decode("{placeholder:{set:'hint'},change_text:'reset',hidden:'reset'}")?;
    assert_eq!(
        patch.input.as_deref(),
        Some(&TextInputPatch {
            placeholder: Patch::Set("hint".into()),
            change_text: Patch::Reset,
            ..TextInputPatch::default()
        })
    );
    assert_eq!(patch.hidden, Patch::Reset);
    Ok(())
}

#[test]
fn shared_image_source_byte_boundaries() -> TestResult {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/protocol/image.json"))?;
    for boundary in fixture
        .get("source_boundaries")
        .and_then(serde_json::Value::as_array)
        .ok_or("missing source boundaries")?
    {
        let variant = boundary
            .get("variant")
            .and_then(serde_json::Value::as_str)
            .ok_or("variant")?;
        let limit = boundary
            .get("limit")
            .and_then(serde_json::Value::as_u64)
            .ok_or("limit")?;
        for excess in [0, 1] {
            let expression = format!(
                "{{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{image:{{source:{{request:1,value:{{{variant}:'a'.repeat({})}}}}}}}}}}]}}",
                limit + excess
            );
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(error){{console.log(error instanceof TypeError)}}"
            ))?;
            assert_eq!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Batch(_))),
                excess == 0
            );
            let size = usize::try_from(limit + excess)?;
            let source = serde_json::json!({variant: "a".repeat(size)});
            assert_eq!(
                serde_json::from_value::<tansy_core::ImageSource>(source).is_ok(),
                excess == 0
            );
        }
    }
    Ok(())
}

#[test]
fn image_batch_source_budget_counts_replacements_before_later_fields() -> TestResult {
    let cap = tansy_core::MAX_IMAGE_DATA_BYTES;
    let remainder = tansy_core::MAX_BATCH_IMAGE_BYTES - 2 * cap;
    for excess in [0, 1] {
        let script = format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{image:{{source:{{request:1,value:{{data:'a'.repeat({cap})}}}}}}}}}},{{op:'patch',id:65536,props:{{source:{{set:{{request:2,value:{{data:'b'.repeat({cap})}}}}}}}}}},{{op:'patch',id:65536,props:{{source:{{set:{{request:3,value:{{data:'c'.repeat({})}}}}}}}}}}]}})}}catch(error){{console.log(error instanceof TypeError)}}",
            remainder + excess
        );
        let outputs = evaluate(&script)?;
        assert_eq!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Batch(_))),
            excess == 0
        );
    }
    Ok(())
}

#[test]
fn accessibility_text_is_bounded_before_copying_and_charged_to_the_batch() -> TestResult {
    // Sixteen raw strings leave three bytes of the batch text budget.
    let raw = "Array.from({length:16},(_,index)=>({op:'text',id:index,text:'x'.repeat(index===15?1048573:1048576)}))";
    for (label, accepted, message) in [
        ("'abc'", true, ""),
        ("'abcd'", false, "batch_text_bytes"),
        ("'\u{e9}'.repeat(2)", false, "batch_text_bytes"),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[...{raw},{{op:'patch',id:65536,props:{{accessibility:{{set:{{label:{label}}}}}}}}}]}})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert_eq!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Batch(_))),
            accepted,
            "{label}: {outputs:?}"
        );
        if !accepted {
            assert!(
                outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with("ops[16].props.accessibility.set.label") && text.contains(message))),
                "{label}: {outputs:?}"
            );
        }
    }
    for (value, path) in [
        ("{label:'a'.repeat(4097)}", "accessibility.label"),
        ("{hint:'\u{1F600}'.repeat(1024)+'a'}", "accessibility.hint"),
        ("{state:{checked:'Mixed'}}", "accessibility.state.checked"),
        ("{role:'slider'}", "accessibility.role"),
        ("{state:{busy:null}}", "accessibility.state.busy"),
        ("{[Symbol('extra')]:1}", "accessibility"),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{image:{{source:{{request:1,value:{{file:'a'}}}},accessibility:{value}}}}}}}]}})}}catch(e){{console.log(e instanceof TypeError, e.message)}}"
        ))?;
        assert!(
            outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with(&format!("true ops[0].kind.image.{path}")))),
            "{value}: {outputs:?}"
        );
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text_input:{accessibility:{get label(){try{__tansy.commit({version:__tansy.startup.version,ops:[]})}catch(e){console.log('reentrant')}return 'Name'}}}}}]});",
    )?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Console {text,..} if text == "reentrant"))
    );
    let batches: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .collect();
    let [batch] = batches.as_slice() else {
        return Err(format!("{outputs:?}").into());
    };
    let Some(Op::Create {
        kind: Kind::TextInput(input),
        ..
    }) = batch.ops.first()
    else {
        return Err(format!("{batch:?}").into());
    };
    assert_eq!(
        input
            .props
            .accessibility
            .as_deref()
            .and_then(|declaration| declaration.label.as_ref())
            .map(tansy_core::AccessibilityText::as_str),
        Some("Name")
    );
    // An explicit keep decodes to no accessibility change at all.
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{accessibility:'keep'}}]});",
    )?;
    assert!(outputs.iter().any(|output| matches!(output, Output::Batch(batch) if matches!(batch.ops.first(), Some(Op::Patch { props, .. }) if props.accessibility.is_none()))));
    Ok(())
}

#[test]
fn tooltip_text_is_bounded_before_copying_and_charged_to_the_batch() -> TestResult {
    // Sixteen raw strings leave three bytes of the batch text budget.
    let raw = "Array.from({length:16},(_,index)=>({op:'text',id:index,text:'x'.repeat(index===15?1048573:1048576)}))";
    for (tooltip, accepted) in [("'abc'", true), ("'abcd'", false)] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[...{raw},{{op:'patch',id:65536,props:{{accessibility:{{set:{{tooltip:{tooltip}}}}}}}}}]}})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert_eq!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Batch(_))),
            accepted,
            "{tooltip}: {outputs:?}"
        );
        if !accepted {
            assert!(
                outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with("ops[16].props.accessibility.set.tooltip") && text.contains("batch_text_bytes"))),
                "{tooltip}: {outputs:?}"
            );
        }
    }
    for value in [
        "null",
        "5",
        "['x']",
        "{}",
        "'a'.repeat(4097)",
        "'\u{1F600}'.repeat(1024)+'a'",
    ] {
        for kind in [
            "view:{",
            "text:{",
            "text_input:{",
            "image:{source:{request:1,value:{file:'a'}},",
        ] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{{kind}accessibility:{{tooltip:{value}}}}}}}}}]}})}}catch(e){{console.log(e instanceof TypeError, e.message)}}"
            ))?;
            let name = kind.split(':').next().unwrap_or_default();
            assert!(
                outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with(&format!("true ops[0].kind.{name}.accessibility.tooltip")))),
                "{kind} {value}: {outputs:?}"
            );
            assert!(
                !outputs
                    .iter()
                    .any(|output| matches!(output, Output::Batch(_))),
                "{kind} {value}: {outputs:?}"
            );
        }
    }
    // A tooltip alone is a declaration; an empty one equals absence.
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{accessibility:{tooltip:'Bold'}}}},{op:'create',id:65537,kind:{view:{accessibility:{tooltip:''}}}}]});",
    )?;
    let batches: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .collect();
    let [batch] = batches.as_slice() else {
        return Err(format!("{outputs:?}").into());
    };
    let declarations: Vec<_> = batch
        .ops
        .iter()
        .map(|op| match op {
            Op::Create {
                kind: Kind::View(props),
                ..
            } => Ok(props.accessibility.as_deref().cloned()),
            _ => Err(format!("{op:?}")),
        })
        .collect::<Result<_, _>>()?;
    assert_eq!(
        declarations,
        [
            Some(tansy_core::Accessibility {
                tooltip: tansy_core::AccessibilityText::new("Bold".into())?,
                ..tansy_core::Accessibility::default()
            }),
            None,
        ]
    );
    Ok(())
}

/// The one batch `outputs` holds, or an error naming what it held instead.
fn only_batch(outputs: &[Output]) -> Result<&Batch, Box<dyn std::error::Error>> {
    let batches: Vec<_> = outputs
        .iter()
        .filter_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .collect();
    match batches.as_slice() {
        [batch] => Ok(batch),
        _ => Err(format!("{outputs:?}").into()),
    }
}

/// Asserts that committing one create of `kind` (a props prefix such as `view:{`)
/// with `props` is a `TypeError` at `path` and emits no batch.
fn assert_create_rejected(kind: &str, props: &str, path: &str) -> TestResult {
    let outputs = evaluate(&format!(
        "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{{kind}{props}}}}}}}]}})}}catch(e){{console.log(e instanceof TypeError, e.message)}}"
    ))?;
    assert!(
        outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with(&format!("true {path}")))),
        "{kind}{props}: {outputs:?}"
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_))),
        "{kind}{props}: {outputs:?}"
    );
    Ok(())
}

#[test]
fn value_text_is_bounded_before_copying_and_charged_to_the_batch() -> TestResult {
    // Sixteen raw strings leave three bytes of the batch text budget.
    let raw = "Array.from({length:16},(_,index)=>({op:'text',id:index,text:'x'.repeat(index===15?1048573:1048576)}))";
    for (value, accepted) in [("'abc'", true), ("'abcd'", false)] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[...{raw},{{op:'patch',id:65536,props:{{accessibility:{{set:{{value:{{text:{value}}}}}}}}}}}]}})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert_eq!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Batch(_))),
            accepted,
            "{value}: {outputs:?}"
        );
        if !accepted {
            assert!(
                outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with("ops[16].props.accessibility.set.value.text") && text.contains("batch_text_bytes"))),
                "{value}: {outputs:?}"
            );
        }
    }
    for kind in [
        "view:{",
        "text:{",
        "text_input:{",
        "image:{source:{request:1,value:{file:'a'}},",
    ] {
        let name = kind.split(':').next().unwrap_or_default();
        let at = format!("ops[0].kind.{name}.accessibility.value");
        for value in ["null", "'x'", "5", "true", "[]", "[{text:'x'}]"] {
            assert_create_rejected(kind, &format!("accessibility:{{value:{value}}}"), &at)?;
        }
        for text in [
            "null",
            "5",
            "['x']",
            "{}",
            "'a'.repeat(4097)",
            "'\u{1F600}'.repeat(1024)+'a'",
        ] {
            assert_create_rejected(
                kind,
                &format!("accessibility:{{value:{{text:{text}}}}}"),
                &format!("{at}.text"),
            )?;
        }
        for extra in ["{text:'x',now:1}", "{Text:'x'}"] {
            assert_create_rejected(kind, &format!("accessibility:{{value:{extra}}}"), &at)?;
        }
    }
    // A value alone is a declaration; `{}` and an empty text equal absence.
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{accessibility:{role:'combobox',value:{text:'Medium'}}}}},{op:'create',id:65537,kind:{view:{accessibility:{value:{}}}}},{op:'create',id:65538,kind:{view:{accessibility:{value:{text:''}}}}},{op:'create',id:65539,kind:{view:{accessibility:{label:'Size',value:{text:''}}}}}]});",
    )?;
    let declarations: Vec<_> = only_batch(&outputs)?
        .ops
        .iter()
        .map(|op| match op {
            Op::Create {
                kind: Kind::View(props),
                ..
            } => Ok(props.accessibility.as_deref().cloned()),
            _ => Err(format!("{op:?}")),
        })
        .collect::<Result<_, _>>()?;
    let text = |value: &str| tansy_core::AccessibilityText::new(value.into());
    assert_eq!(
        declarations,
        [
            Some(tansy_core::Accessibility {
                role: Some(tansy_core::AccessibilityRole::ComboBox),
                value: text("Medium")?.map(tansy_core::AccessibilityValue::text),
                ..tansy_core::Accessibility::default()
            }),
            None,
            None,
            Some(tansy_core::Accessibility {
                label: text("Size")?,
                ..tansy_core::Accessibility::default()
            }),
        ]
    );
    for role in ["'comboBox'", "'ComboBox'", "'combo_box'"] {
        assert_create_rejected(
            "view:{",
            &format!("accessibility:{{role:{role}}}"),
            "ops[0].kind.view.accessibility.role",
        )?;
    }
    Ok(())
}

#[test]
fn popover_initial_focus_is_a_closed_enum_that_defaults_to_first() -> TestResult {
    let at = "ops[0].kind.view.layer.popover.initial_focus";
    for value in [
        "null",
        "''",
        "'Checked'",
        "'selected'",
        "0",
        "true",
        "['checked']",
        "{}",
    ] {
        assert_create_rejected(
            "view:{",
            &format!("layer:{{popover:{{anchor:{{node:65536}},initial_focus:{value}}}}}"),
            at,
        )?;
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:{popover:{anchor:{node:65536},navigation:'menu'}}}}},{op:'create',id:65537,kind:{view:{layer:{popover:{anchor:{node:65536},navigation:'menu',initial_focus:'first'}}}}},{op:'create',id:65538,kind:{view:{layer:{popover:{anchor:{node:65536},navigation:'menu',initial_focus:'checked'}}}}},{op:'create',id:65539,kind:{view:{layer:{popover:{anchor:{node:65536},initial_focus:'checked'}}}}},{op:'patch',id:65536,props:{layer:{set:{popover:{anchor:{node:65536},initial_focus:'checked'}}}}}]});",
    )?;
    let focus: Vec<_> = only_batch(&outputs)?
        .ops
        .iter()
        .map(|op| {
            let layer = match op {
                Op::Create {
                    kind: Kind::View(props),
                    ..
                } => props.layer.as_deref(),
                Op::Patch { props, .. } => match props.layer.as_deref() {
                    Some(Patch::Set(layer)) => Some(layer),
                    _ => None,
                },
                _ => None,
            };
            match layer {
                Some(tansy_core::Layer::Popover(popover)) => Ok(popover.initial_focus),
                _ => Err(format!("{op:?}")),
            }
        })
        .collect::<Result<_, _>>()?;
    let (first, checked) = (
        tansy_core::PopoverInitialFocus::First,
        tansy_core::PopoverInitialFocus::Checked,
    );
    assert_eq!(focus, [first, first, checked, checked, checked]);
    Ok(())
}

#[test]
fn set_input_state_live_decode_is_exact_and_names_the_path() -> TestResult {
    for (op, message) in [
        (
            "{op:'set_input_state',id:65536,expected_revision:0}",
            "input state request needs text",
        ),
        (
            "{op:'set_input_state',id:65536,text:'a'}",
            "ops[0].expected_revision: missing",
        ),
        (
            "{op:'set_input_state',expected_revision:0,text:'a'}",
            "ops[0].id: missing",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0.5,text:'a'}",
            "ops[0].expected_revision: expected nonnegative",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:-1,text:'a'}",
            "ops[0].expected_revision: expected nonnegative",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:9007199254740992,text:'a'}",
            "ops[0].expected_revision: expected nonnegative",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:'0',text:'a'}",
            "ops[0].expected_revision: expected number",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,text:null}",
            "ops[0].text: expected string",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,text:undefined}",
            "ops[0].text: expected string",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,text:'\\ud800'}",
            "ops[0].text",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,text:'a'.repeat(1048577)}",
            "ops[0].text: text_bytes budget",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,selection:null}",
            "ops[0].selection: expected object",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,selection:[0,0]}",
            "ops[0].selection: expected object",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,selection:{anchor:0}}",
            "ops[0].selection.head: missing",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,selection:{anchor:0,head:0,extra:1}}",
            "ops[0].selection.extra: unknown field",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,selection:{anchor:1.5,head:0}}",
            "ops[0].selection.anchor: expected nonnegative",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,selection:{anchor:0,head:9007199254740992}}",
            "ops[0].selection.head: expected nonnegative",
        ),
        (
            "{op:'set_input_state',id:65536,expected_revision:0,text:'a',value:'a'}",
            "ops[0].value: unknown field",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{op}]}})}}catch(error){{console.log(error instanceof TypeError, error.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_))),
            "{op}: {outputs:?}"
        );
        assert!(
            outputs.iter().any(|output| matches!(
                output,
                Output::Console { text, .. } if text.starts_with("true ") && text.contains(message)
            )),
            "{op}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn set_input_state_live_decode_copies_fields_and_charges_the_batch() -> TestResult {
    // Absent optional fields stay absent; present ones are copied exactly, and request
    // text is charged to the batch text budget like every other string.
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'set_input_state',id:65536,expected_revision:9007199254740991,selection:{anchor:3,head:0}},{op:'set_input_state',id:65537,expected_revision:0,text:'a\u{1F600}'}]})",
    )?;
    let batch = outputs
        .into_iter()
        .find_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .ok_or("batch missing")?;
    let selection = tansy_core::TextSelection {
        anchor: tansy_core::editing::Utf16Offset(3),
        head: tansy_core::editing::Utf16Offset(0),
    };
    assert_eq!(
        batch.ops,
        [
            Op::SetInputState(tansy_core::InputStateRequest::new(
                NodeId::new(65536)?,
                tansy_core::editing::MAX_EDIT_REVISION,
                None,
                Some(selection),
            )?),
            Op::SetInputState(tansy_core::InputStateRequest::new(
                NodeId::new(65537)?,
                0,
                Some("a😀".into()),
                None,
            )?),
        ]
    );
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});try{__tansy.commit({version:__tansy.startup.version,ops:Array.from({length:17},(_,index)=>({op:'set_input_state',id:65536+index,expected_revision:0,text:'x'.repeat(1048576)}))})}catch(error){console.log(error.message)}",
    )?;
    assert!(
        outputs.iter().any(|output| matches!(
            output,
            Output::Console { text, .. } if text.starts_with("ops[16].text: batch_text_bytes budget")
        )),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn input_revision_errors_encode_like_core() -> TestResult {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        let error = tansy_core::ApplyError::Op {
            op: 2,
            reason: tansy_core::Reason::InputRevision {
                id: NodeId::new(65536)?,
            },
        };
        ctx.globals().set("encoded", encode::apply(&ctx, &error)?)?;
        let json: String = ctx.eval("JSON.stringify(encoded)")?;
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&json)?,
            serde_json::json!({"level":"op","op":2,"reason":{"code":"input_revision","id":65536}})
        );
        Ok(())
    })
}

#[test]
fn live_list_rejects_ambiguous_and_explicit_missing_extents() -> TestResult {
    for fields in [
        "",
        "item_extent:40,estimated_item_extent:40",
        "estimated_item_extent:null",
        "estimated_item_extent:undefined",
        "estimated_item_extent:40,unknown:1",
        "item_extent:undefined,estimated_item_extent:40",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{list:{{axis:'vertical',{fields}}}}}}}}}]}})}}catch(error){{console.log(error.message)}}"
        ))?;
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Batch(_))),
            "{fields}"
        );
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { .. })),
            "{fields}"
        );
    }
    Ok(())
}

#[test]
fn live_transition_values_reject_nonfinite_and_fractional_numbers() -> TestResult {
    for value in [
        "NaN",
        "Infinity",
        "-Infinity",
        "1.5",
        "-1",
        "10001",
        "null",
        "'100'",
        "true",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{transition_duration:{value}}}}}}}}}]}})}}catch(error){{console.log(error.message)}}"
        ))?;
        assert!(
            outputs.iter().any(|output| matches!(output, Output::Console { text, .. } if text.contains("transition_duration"))),
            "{value}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn live_split_drag_and_inset_reject_hostile_values() -> TestResult {
    for (field, value) in [
        ("divider_inset", "NaN"),
        ("divider_inset", "Infinity"),
        ("divider_inset", "-Infinity"),
        ("divider_inset", "-1"),
        ("divider_inset", "16777217"),
        ("divider_inset", "'6'"),
        ("divider_inset", "null"),
        ("drag", "'Last'"),
        ("drag", "'neighbour'"),
        ("drag", "1"),
        ("drag", "null"),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{split:{{{field}:{value}}}}}}}}}]}})}}catch(error){{console.log(error.message)}}"
        ))?;
        assert!(
            !outputs
                .iter()
                .any(|output| matches!(output, Output::Batch(_))),
            "{field}: {value}"
        );
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if text.contains(field))
            ),
            "{field}: {value}: {outputs:?}"
        );
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});__tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{split:{drag:'last',divider_inset:6}}}}]})",
    )?;
    let expected: tansy_core::Batch = serde_json::from_value(serde_json::json!({
        "version": tansy_core::PROTOCOL_VERSION,
        "ops": [{"op":"create","id":65536,"kind":{"view":{"split":{"drag":"last","divider_inset":6}}}}],
    }))?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(batch) if *batch == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn slider_numbers_reject_hostile_live_values() -> TestResult {
    for field in ["min", "max", "step", "default_value"] {
        for value in [
            "NaN",
            "Infinity",
            "-Infinity",
            "9007199254740992",
            "undefined",
            "null",
        ] {
            for operation in [
                format!("{{op:'create',id:65536,kind:{{slider:{{{field}:{value}}}}}}}"),
                format!("{{op:'patch',id:65536,props:{{{field}:{{set:{value}}}}}}}"),
            ] {
                let outputs = evaluate(&format!(
                    "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{operation}]}})}}catch(error){{console.log(error instanceof TypeError)}}"
                ))?;
                assert!(
                    !outputs
                        .iter()
                        .any(|output| matches!(output, Output::Batch(_))),
                    "{operation}"
                );
                assert!(
                    outputs.iter().any(
                        |output| matches!(output, Output::Console {text,..} if text == "true")
                    ),
                    "{outputs:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn slider_default_patch_reads_a_live_payload_once() -> TestResult {
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});let reads=0;__tansy.commit({version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{default_value:{get set(){reads++;return reads===1?0.5:NaN}}}}]});console.log(reads)",
    )?;
    assert!(outputs.iter().any(|output| matches!(output, Output::Batch(batch) if matches!(batch.ops.first(), Some(Op::Patch {props,..}) if props.input.is_none() && props.slider.as_deref().is_some_and(|slider| slider.default_value == Patch::Set(0.5))))));
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Console {text,..} if text == "1"))
    );
    Ok(())
}

#[test]
fn controlled_slider_request_rejects_nonfinite_numbers() -> TestResult {
    for value in ["NaN", "Infinity", "-Infinity"] {
        for operation in [
            format!("{{op:'set_slider_value',id:65536,expected_revision:0,value:{value}}}"),
            format!("{{op:'create',id:65536,kind:{{slider:{{value:{value}}}}}}}"),
            format!("{{op:'patch',id:65536,props:{{value:{{set:{value}}}}}}}"),
        ] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{operation}]}})}}catch(error){{console.log(error instanceof TypeError)}}"
            ))?;
            assert_eq!(console_text(&outputs), ["true"]);
            assert!(
                outputs
                    .iter()
                    .all(|output| !matches!(output, Output::Batch(_)))
            );
        }
    }
    Ok(())
}

#[test]
fn windowed_live_arrays_are_bounded_before_reading_entries() -> TestResult {
    for (field, cap) in [
        ("mounted", tansy_core::MAX_LIST_RUNS),
        ("splices", tansy_core::MAX_LIST_SPLICES),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});const values = Array({});Object.defineProperty(values,'0',{{get(){{console.log('entry accessed');throw Error('entry')}}}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'list_rows',id:65536,revision:0,count:0,mounted:[],{field}:values}}]}})}}catch(error){{console.log(error instanceof TypeError, error.message)}}",
            cap + 1
        ))?;
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_)))
        );
        assert!(outputs.iter().any(
            |output| matches!(output,Output::Console{text,..} if text.contains("array entries"))
        ));
        assert!(outputs.iter().all(
            |output| !matches!(output,Output::Console{text,..} if text.contains("entry accessed"))
        ));
    }
    Ok(())
}

#[test]
fn layer_decode_errors_name_their_path() -> TestResult {
    for (expression, message) in [
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:null}}}]}",
            "ops[0].kind.view.layer: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:{}}}}]}",
            "ops[0].kind.view.layer: expected exactly one variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:{popover:{}}}}}]}",
            "ops[0].kind.view.layer.popover.anchor: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:{modal:{animation:'spin'}}}}}]}",
            "ops[0].kind.view.layer.modal.animation: unknown variant",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:{modal:{open:null}}}}}]}",
            "ops[0].kind.view.layer.modal.open: expected boolean",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{layer:{modal:[]}}}}]}",
            "ops[0].kind.view.layer.modal: expected object",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{text:{layer:{modal:{}}}}}]}",
            "ops[0].kind.text.layer: unknown field",
        ),
        (
            "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{layer:{set:{modal:{extra:1}}}}}]}",
            "ops[0].props.layer.set.modal.extra: unknown field",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == message)),
            "{expression}: {outputs:?}"
        );
    }
    Ok(())
}

/// `layer` is the 33rd key of the patch scan list, past a 32-bit presence mask, so a
/// patch naming it together with the 32nd key must decode both.
#[test]
fn a_layer_patch_decodes_beside_every_other_patch_key() -> TestResult {
    let wire = serde_json::json!({
        "version": tansy_core::PROTOCOL_VERSION,
        "ops": [
            {"op": "patch", "id": 65536, "props": {
                "thumb_color": {"set": [1, 2, 3, 4]},
                "layer": {"set": {"modal": {"animation": "slide", "open": false}}}
            }},
            {"op": "patch", "id": 65536, "props": {"layer": "reset"}},
            {"op": "patch", "id": 65536, "props": {"layer": "keep", "hidden": "keep"}}
        ]
    });
    let outputs = evaluate(&format!(
        "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({wire})"
    ))?;
    let expected: Batch = serde_json::from_value(wire)?;
    let Some(Op::Patch { props, .. }) = expected.ops.first() else {
        return Err("missing patch".into());
    };
    assert_eq!(
        props.layer.as_deref(),
        Some(&Patch::Set(tansy_core::Layer::Modal(
            tansy_core::ModalLayer {
                animation: tansy_core::LayerAnimation::Slide,
                open: false,
            }
        )))
    );
    assert!(props.slider.is_some());
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(actual) if *actual == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn dialog_roles_decode_live() -> TestResult {
    for (role, expected) in [
        ("dialog", tansy_core::AccessibilityRole::Dialog),
        ("alertdialog", tansy_core::AccessibilityRole::AlertDialog),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{accessibility:{{role:'{role}'}}}}}}}}]}})"
        ))?;
        assert!(
            outputs.iter().any(|output| matches!(
                output,
                Output::Batch(Batch { ops, .. }) if matches!(
                    ops.first(),
                    Some(Op::Create { kind: Kind::View(props), .. })
                        if props.accessibility.as_ref().and_then(|declared| declared.role)
                            == Some(expected)
                )
            )),
            "{role}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn multiline_serde_serialization_round_trips_through_live_decoder() -> TestResult {
    let batch = Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: NodeId::new(tansy_core::FIRST_NODE_ID)?,
                kind: Kind::TextInput(Box::new(tansy_core::TextInputProps {
                    value: Some("a\nb".into()),
                    multiline: Some(tansy_core::Multiline::new(
                        tansy_core::InputEnter::Submit,
                        2,
                        Some(9),
                    )?),
                    ..tansy_core::TextInputProps::default()
                })),
            },
            Op::Patch {
                id: NodeId::new(tansy_core::FIRST_NODE_ID)?,
                props: PropsPatch {
                    input: Some(Box::new(TextInputPatch {
                        multiline: Patch::Set(tansy_core::Multiline::new(
                            tansy_core::InputEnter::Newline,
                            1,
                            None,
                        )?),
                        ..TextInputPatch::default()
                    })),
                    ..PropsPatch::default()
                },
            },
        ],
    };
    let serialized = serde_json::to_string(&batch)?;
    let outputs = evaluate(&format!(
        "__tansy.acknowledge({{version:__tansy.startup.version}}); __tansy.commit({serialized});"
    ))?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(actual) if *actual == batch)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn inset_and_position_decode_errors_name_their_path_and_send_nothing() -> TestResult {
    let auto = "'auto','auto','auto'";
    for (style, message) in [
        (
            format!("{{inset:[{{points:NaN}},{auto}]}}"),
            "ops[0].kind.view.style.inset[0].points: NaN must be finite",
        ),
        (
            format!("{{inset:[{auto},{{percent:Infinity}}]}}"),
            "ops[0].kind.view.style.inset[3].percent: inf must be finite",
        ),
        (
            "{inset:['auto',{points:-Infinity},'auto','auto']}".to_owned(),
            "ops[0].kind.view.style.inset[1].points: -inf must be finite",
        ),
        (
            "{inset:['auto','auto',{percent:-16777217},'auto']}".to_owned(),
            "ops[0].kind.view.style.inset[2].percent: magnitude of -16777217 exceeds 16777216",
        ),
        (
            format!("{{inset:[{auto}]}}"),
            "ops[0].kind.view.style.inset: expected four tuple entries, got 3",
        ),
        (
            format!("{{inset:[{{points:1,percent:1}},{auto}]}}"),
            "ops[0].kind.view.style.inset[0]: expected exactly one variant",
        ),
        (
            format!("{{inset:['none',{auto}]}}"),
            "ops[0].kind.view.style.inset[0]: unknown variant",
        ),
        (
            "{position:'fixed'}".to_owned(),
            "ops[0].kind.view.style.position: unknown variant",
        ),
        (
            "{position:null}".to_owned(),
            "ops[0].kind.view.style.position: expected string",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{style}}}}}}}]}})}}catch(e){{console.log(e instanceof TypeError, e.message)}}"
        ))?;
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if *text == format!("true {message}"))
            ),
            "{style}: {outputs:?}"
        );
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_))),
            "{style}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn metadata_live_arrays_check_length_and_batch_budget_before_entry_getters() -> TestResult {
    for expression in [
        format!("Array({})", tansy_core::MAX_LIST_METADATA_ENTRIES + 1),
        "new Proxy([], {get(target, key) {if(key === 'length') return 65537; return Reflect.get(target,key)}})".to_owned(),
    ] {
        let outputs = evaluate(&format!("__tansy.acknowledge({{version:__tansy.startup.version}});const entries={expression};Object.defineProperty(entries,'0',{{get(){{console.log('entry accessed');throw Error('entry')}}}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{list:{{axis:'vertical',item_extent:20,row_metadata:entries}}}}}}}}]}})}}catch(error){{console.log(error instanceof TypeError)}}"))?;
        assert_eq!(console_text(&outputs), ["true"]);
        assert!(outputs.iter().all(|output| !matches!(output, Output::Batch(_))));
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version});const entries=Array.from({length:65536},(_,index)=>({index,kind:'header'}));const hostile=Array(65536);Object.defineProperty(hostile,'0',{get(){console.log('entry accessed');throw Error('entry')}});const config=table=>({axis:'vertical',item_extent:20,row_metadata:table});const patch=table=>({op:'patch',id:65536,props:{list:{set:config(table)}}});try{__tansy.commit({version:__tansy.startup.version,ops:[patch(entries),patch(entries),patch(entries),patch(entries),patch(hostile)]})}catch(error){console.log(error instanceof TypeError,error.message.includes('batch_list_metadata_entries'))}",
    )?;
    assert_eq!(console_text(&outputs), ["true true"]);
    Ok(())
}

#[test]
fn metadata_live_rejects_hostile_entries_and_nonfinite_values() -> TestResult {
    for expression in [
        "[{get index(){throw Error('hostile')},kind:'header'}]",
        "[{index:NaN,kind:'header'}]",
        "[{index:Infinity,kind:'header'}]",
        "[{index:0,kind:'header',sticky:undefined}]",
        "[{index:0,kind:'header'}, {index:0,kind:'header'}]",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{list:{{axis:'vertical',item_extent:20,row_metadata:{expression}}}}}}}}}]}})}}catch(error){{console.log(error instanceof TypeError)}}"
        ))?;
        assert_eq!(console_text(&outputs), ["true"]);
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_)))
        );
    }
    Ok(())
}

#[test]
fn popover_live_rejects_nonfinite_and_undefined_fields() -> TestResult {
    for value in ["NaN", "Infinity", "-Infinity", "undefined"] {
        for declaration in [
            format!("{{anchor:{{point:[{value},0]}}}}"),
            format!("{{anchor:{{point:[0,{value}]}}}}"),
            format!("{{anchor:{{node:{value}}}}}"),
            format!("{{anchor:{{node:0}},offset:{value}}}"),
        ] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{layer:{{popover:{declaration}}}}}}}}}]}})}}catch(error){{console.log(error instanceof TypeError)}}"
            ))?;
            assert!(
                outputs
                    .iter()
                    .all(|output| !matches!(output, Output::Batch(_))),
                "{declaration}"
            );
            assert!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Console { text, .. } if text == "true")),
                "{outputs:?}"
            );
        }
    }
    Ok(())
}

/// Runs one commit of `ops` (a JS expression) and returns the console line its decode
/// error logs, if any, beside every output.
fn commit_error(ops: &str) -> Result<Vec<Output>, Box<dyn std::error::Error>> {
    evaluate(&format!(
        "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:{ops}}})}}catch(e){{console.log(e.message)}}"
    ))
}

fn logged(outputs: &[Output], message: &str) -> bool {
    outputs
        .iter()
        .any(|output| matches!(output, Output::Console { text, .. } if text == message))
        && outputs
            .iter()
            .all(|output| !matches!(output, Output::Batch(_)))
}

#[test]
fn popover_enum_errors_name_their_field() -> TestResult {
    for (field, value, reason) in [
        ("side", "1", "expected string"),
        ("side", "null", "expected string"),
        ("side", "'x'.repeat(33)", "string bytes budget exceeded"),
        ("side", "'Top'", "unknown variant"),
        ("align", "true", "expected string"),
        ("align", "'x'.repeat(33)", "string bytes budget exceeded"),
        ("navigation", "{}", "expected string"),
        (
            "navigation",
            "'x'.repeat(33)",
            "string bytes budget exceeded",
        ),
    ] {
        for (ops, path) in [
            (
                format!(
                    "[{{op:'create',id:65536,kind:{{view:{{layer:{{popover:{{anchor:{{node:0}},{field}:{value}}}}}}}}}}}]"
                ),
                format!("ops[0].kind.view.layer.popover.{field}: {reason}"),
            ),
            (
                format!(
                    "[{{op:'patch',id:65536,props:{{layer:{{set:{{popover:{{anchor:{{point:[0,0]}},{field}:{value}}}}}}}}}}}]"
                ),
                format!("ops[0].props.layer.set.popover.{field}: {reason}"),
            ),
        ] {
            let outputs = commit_error(&ops)?;
            assert!(logged(&outputs, &path), "{ops}: {outputs:?}");
        }
    }
    Ok(())
}

#[test]
fn context_menu_prop_decodes_live_on_view_text_and_spans_like_serde() -> TestResult {
    let wire = serde_json::json!({
        "version": tansy_core::PROTOCOL_VERSION,
        "ops": [
            {"op": "create", "id": 65536, "kind": {"view": {"context_menu": true}}},
            {"op": "create", "id": 65537, "kind": {"text": {"context_menu": true, "press": true}}},
            {"op": "create", "id": 65538, "kind": {"text": {"context_menu": false}}},
            {"op": "append", "parent": 65537, "child": 65538},
            {"op": "patch", "id": 65536, "props": {"context_menu": {"set": false}}},
            {"op": "patch", "id": 65537, "props": {"context_menu": "reset"}},
            {"op": "patch", "id": 65538, "props": {"context_menu": "keep"}},
            // `context_menu` is the 35th patch key, past the 32-bit boundary beside
            // `thumb_color` (32nd) and `layer` (33rd).
            {"op": "patch", "id": 65536, "props": {
                "thumb_color": {"set": [1, 2, 3, 4]},
                "layer": "reset",
                "context_menu": {"set": true}
            }}
        ]
    });
    let outputs = evaluate(&format!(
        "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({wire})"
    ))?;
    let expected: Batch = serde_json::from_value(wire)?;
    let interest = |op: Option<&Op>| match op {
        Some(Op::Create {
            kind: Kind::View(props) | Kind::Text(props),
            ..
        }) => Some(Patch::Set(props.context_menu)),
        Some(Op::Patch { props, .. }) => Some(props.context_menu.clone()),
        _ => None,
    };
    assert_eq!(interest(expected.ops.first()), Some(Patch::Set(true)));
    assert_eq!(interest(expected.ops.get(4)), Some(Patch::Set(false)));
    assert_eq!(interest(expected.ops.get(5)), Some(Patch::Reset));
    assert_eq!(interest(expected.ops.get(6)), Some(Patch::Keep));
    assert_eq!(interest(expected.ops.get(7)), Some(Patch::Set(true)));
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(actual) if *actual == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn context_menu_prop_live_errors_name_their_path() -> TestResult {
    for (ops, message) in [
        (
            "[{op:'create',id:65536,kind:{text_input:{context_menu:false}}}]",
            "ops[0].kind.text_input.context_menu: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{image:{source:{request:1,value:{bundle:'a.png'}},context_menu:true}}}]",
            "ops[0].kind.image.context_menu: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{activity_indicator:{context_menu:true}}}]",
            "ops[0].kind.activity_indicator.context_menu: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{slider:{context_menu:true}}}]",
            "ops[0].kind.slider.context_menu: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{view:{context_menu:null}}}]",
            "ops[0].kind.view.context_menu: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{view:{context_menu:undefined}}}]",
            "ops[0].kind.view.context_menu: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{text:{context_menu:NaN}}}]",
            "ops[0].kind.text.context_menu: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{text:{context_menu:'true'}}}]",
            "ops[0].kind.text.context_menu: expected boolean",
        ),
        (
            "[{op:'patch',id:65536,props:{context_menu:true}}]",
            "ops[0].props.context_menu: expected object",
        ),
        (
            "[{op:'patch',id:65536,props:{context_menu:{set:1}}}]",
            "ops[0].props.context_menu.set: expected boolean",
        ),
        (
            "[{op:'patch',id:65536,props:{context_menu:'Keep'}}]",
            "ops[0].props.context_menu: unknown variant",
        ),
    ] {
        let outputs = commit_error(ops)?;
        assert!(logged(&outputs, message), "{ops}: {outputs:?}");
    }
    Ok(())
}

#[test]
fn menu_item_roles_decode_live_and_miscasings_fail() -> TestResult {
    for (role, expected) in [
        (
            "menuitemcheckbox",
            tansy_core::AccessibilityRole::MenuItemCheckBox,
        ),
        (
            "menuitemradio",
            tansy_core::AccessibilityRole::MenuItemRadio,
        ),
    ] {
        let outputs = commit_error(&format!(
            "[{{op:'create',id:65536,kind:{{view:{{accessibility:{{role:'{role}',state:{{checked:'mixed'}}}}}}}}}}]"
        ))?;
        assert!(
            outputs.iter().any(|output| matches!(
                output,
                Output::Batch(Batch { ops, .. }) if matches!(
                    ops.first(),
                    Some(Op::Create { kind: Kind::View(props), .. })
                        if props.accessibility.as_ref().is_some_and(|declared| {
                            declared.role == Some(expected)
                                && declared.state.checked == Some(tansy_core::Checked::Mixed)
                        })
                )
            )),
            "{role}: {outputs:?}"
        );
    }
    for role in ["menuItemCheckbox", "MENUITEMRADIO", "menuitem_radio"] {
        let outputs = commit_error(&format!(
            "[{{op:'create',id:65536,kind:{{view:{{accessibility:{{role:'{role}'}}}}}}}}]"
        ))?;
        assert!(
            logged(
                &outputs,
                "ops[0].kind.view.accessibility.role: unknown variant"
            ),
            "{role}: {outputs:?}"
        );
    }
    Ok(())
}

#[test]
fn context_menu_events_encode_their_point() -> TestResult {
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    let bound = tansy_core::MAX_MAGNITUDE;
    context.with(|ctx| -> TestResult {
        // JSON.stringify prints integral numbers without a fraction, so the expected
        // integral coordinates are written as integers.
        for (x, y, expected_x, expected_y) in [
            (120.5, 44.0, serde_json::json!(120.5), serde_json::json!(44)),
            (
                -bound,
                bound,
                serde_json::json!(-16_777_216),
                serde_json::json!(16_777_216),
            ),
            (-0.25, 0.0, serde_json::json!(-0.25), serde_json::json!(0)),
        ] {
            let event = tansy_core::Event {
                node: NodeId::new(65536)?,
                kind: tansy_core::EventKind::ContextMenu(tansy_core::WindowPoint {
                    x: tansy_core::Finite::new(x)?,
                    y: tansy_core::Finite::new(y)?,
                }),
            };
            ctx.globals()
                .set("encoded", crate::encode::event(&ctx, &event)?)?;
            let json: String = ctx.eval("JSON.stringify(encoded)")?;
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&json)?,
                serde_json::json!({
                    "node": 65536, "kind": "context_menu",
                    "x": expected_x, "y": expected_y, "priority": "discrete"
                })
            );
        }
        Ok(())
    })
}

#[test]
fn numeric_accessibility_value_matrix() -> TestResult {
    for (value, accepted) in [
        ("{}", true),
        ("{text:''}", true),
        ("{text:'Medium'}", true),
        ("{now:0,min:0,max:0}", true),
        ("{text:'Uploading',now:0.4,min:0,max:1}", true),
        (
            "{now:-2.5,min:-9007199254740991,max:9007199254740991}",
            true,
        ),
        ("null", false),
        ("[]", false),
        ("1", false),
        ("{now:0}", false),
        ("{min:0}", false),
        ("{max:1}", false),
        ("{now:0,min:0}", false),
        ("{now:0,max:1}", false),
        ("{min:0,max:1}", false),
        ("{now:2,min:0,max:1}", false),
        ("{now:0,min:1,max:2}", false),
        ("{now:NaN,min:0,max:1}", false),
        ("{now:0,min:-Infinity,max:1}", false),
        ("{now:0,min:0,max:Infinity}", false),
        ("{now:0,min:0,max:9007199254740992}", false),
        ("{now:0,min:-9007199254740992,max:1}", false),
        ("{now:null,min:0,max:1}", false),
        ("{now:undefined,min:0,max:1}", false),
        ("{now:'0',min:0,max:1}", false),
        ("{now:false,min:0,max:1}", false),
        ("{now:[],min:0,max:1}", false),
        ("{now:0,min:0,max:1,extra:0}", false),
    ] {
        for op in [
            format!(
                "{{op:'create',id:65536,kind:{{view:{{accessibility:{{role:'progressbar',value:{value}}}}}}}}}"
            ),
            format!(
                "{{op:'patch',id:65536,props:{{accessibility:{{set:{{role:'progressbar',value:{value}}}}}}}}}"
            ),
        ] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({{version:__tansy.startup.version,ops:[{op}]}})}}catch(error){{console.log(error.message)}}"
            ))?;
            assert_eq!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Batch(_))),
                accepted,
                "{value}: {outputs:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn selectable_prop_live_errors_name_their_path() -> TestResult {
    for (ops, message) in [
        (
            "[{op:'create',id:65536,kind:{view:{selectable:false}}}]",
            "ops[0].kind.view.selectable: unknown field",
        ),
        (
            "[{op:'patch',id:65536,props:{selectable:{set:null}}}]",
            "ops[0].props.selectable.set: expected boolean",
        ),
        (
            "[{op:'patch',id:65536,props:{selectable:{set:'true'}}}]",
            "ops[0].props.selectable.set: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{text_input:{selectable:false}}}]",
            "ops[0].kind.text_input.selectable: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{image:{source:{request:1,value:{bundle:'a.png'}},selectable:true}}}]",
            "ops[0].kind.image.selectable: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{activity_indicator:{selectable:true}}}]",
            "ops[0].kind.activity_indicator.selectable: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{slider:{selectable:true}}}]",
            "ops[0].kind.slider.selectable: unknown field",
        ),
        (
            "[{op:'create',id:65536,kind:{text:{selectable:null}}}]",
            "ops[0].kind.text.selectable: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{text:{selectable:undefined}}}]",
            "ops[0].kind.text.selectable: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{text:{selectable:NaN}}}]",
            "ops[0].kind.text.selectable: expected boolean",
        ),
        (
            "[{op:'create',id:65536,kind:{text:{selectable:'true'}}}]",
            "ops[0].kind.text.selectable: expected boolean",
        ),
        (
            "[{op:'patch',id:65536,props:{selectable:true}}]",
            "ops[0].props.selectable: expected object",
        ),
        (
            "[{op:'patch',id:65536,props:{selectable:{set:1}}}]",
            "ops[0].props.selectable.set: expected boolean",
        ),
        (
            "[{op:'patch',id:65536,props:{selectable:'Keep'}}]",
            "ops[0].props.selectable: unknown variant",
        ),
    ] {
        let outputs = commit_error(ops)?;
        assert!(logged(&outputs, message), "{ops}: {outputs:?}");
    }
    Ok(())
}

#[test]
fn selectable_prop_decodes_live_on_view_text_and_spans_like_serde() -> TestResult {
    let wire = serde_json::json!({
        "version": tansy_core::PROTOCOL_VERSION,
        "ops": [
            {"op": "create", "id": 65536, "kind": {"text": {"selectable": true}}},
            {"op": "create", "id": 65537, "kind": {"text": {"selectable": true, "press": true}}},
            {"op": "create", "id": 65538, "kind": {"text": {"selectable": false}}},
            {"op": "append", "parent": 65537, "child": 65538},
            {"op": "patch", "id": 65536, "props": {"selectable": {"set": false}}},
            {"op": "patch", "id": 65537, "props": {"selectable": "reset"}},
            {"op": "patch", "id": 65538, "props": {"selectable": "keep"}},
            // `selectable` is the 36th patch key, past the 32-bit boundary beside
            // `thumb_color` (32nd) and `layer` (33rd).
            {"op": "patch", "id": 65536, "props": {
                "thumb_color": {"set": [1, 2, 3, 4]},
                "layer": "reset",
                "selectable": {"set": true}
            }}
        ]
    });
    let outputs = evaluate(&format!(
        "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({wire})"
    ))?;
    let expected: Batch = serde_json::from_value(wire)?;
    let interest = |op: Option<&Op>| match op {
        Some(Op::Create {
            kind: Kind::View(props) | Kind::Text(props),
            ..
        }) => Some(Patch::Set(props.selectable)),
        Some(Op::Patch { props, .. }) => Some(props.selectable.clone()),
        _ => None,
    };
    assert_eq!(interest(expected.ops.first()), Some(Patch::Set(true)));
    assert_eq!(interest(expected.ops.get(4)), Some(Patch::Set(false)));
    assert_eq!(interest(expected.ops.get(5)), Some(Patch::Reset));
    assert_eq!(interest(expected.ops.get(6)), Some(Patch::Keep));
    assert_eq!(interest(expected.ops.get(7)), Some(Patch::Set(true)));
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(actual) if *actual == expected)),
        "{outputs:?}"
    );
    Ok(())
}

#[test]
fn drag_drop_events_encode_like_the_shared_wire_fixture() -> TestResult {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../../fixtures/protocol/drag-drop.json"))?;
    let entries = fixture
        .get("events")
        .and_then(serde_json::Value::as_array)
        .ok_or("missing events")?;
    let runtime = rquickjs::Runtime::new()?;
    let context = rquickjs::Context::full(&runtime)?;
    context.with(|ctx| -> TestResult {
        for entry in entries {
            if entry.get("decode_error").is_some() {
                continue;
            }
            let wire = entry.get("event").ok_or("missing event")?;
            let event: tansy_core::Event = serde_json::from_value(wire.clone())?;
            ctx.globals()
                .set("encoded", crate::encode::event(&ctx, &event)?)?;
            let encoded: String = ctx.eval("JSON.stringify(encoded)")?;
            assert_eq!(serde_json::from_str::<serde_json::Value>(&encoded)?, *wire);
        }
        Ok(())
    })
}

#[test]
fn overlay_values_and_set_patches_require_maps() -> TestResult {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/protocol/overlay-map-only.json"
    ))?;
    for step in fixture
        .get("steps")
        .and_then(serde_json::Value::as_array)
        .ok_or("missing fixture steps")?
    {
        let batch = step.get("batch").ok_or("missing fixture batch")?;
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});\
             try{{__tansy.commit({batch})}}\
             catch(error){{console.log(error instanceof TypeError, error.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_))),
            "{batch}: {outputs:?}"
        );
        let reported = outputs.iter().any(|output| {
            matches!(
                output,
                Output::Console { text, .. }
                    if text.starts_with("true ") && text.contains("expected object")
            )
        });
        assert!(reported, "{batch}: {outputs:?}");
    }
    Ok(())
}

#[test]
fn searchbox_on_non_input_is_a_reported_decode_error() -> TestResult {
    let outputs = evaluate(
        "__tansy.acknowledge({version:__tansy.startup.version}); try { __tansy.commit({version:__tansy.startup.version,ops:[{op:'create',id:65536,kind:{view:{accessibility:{role:'searchbox'}}}}]}); } catch(error) { console.log(error.message); }",
    )?;
    assert!(outputs.iter().any(|output| {
        matches!(output, Output::Console { text, .. }
            if text.contains("searchbox role requires TextInput"))
    }));
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(_)))
    );
    Ok(())
}

#[test]
fn outline_rejects_explicit_undefined() -> TestResult {
    for props in [
        "{outline_row:undefined}",
        "{outline_row:{level:undefined,expandable:true,expanded:false}}",
        "{outline_row:{level:1,expandable:undefined,expanded:false}}",
        "{outline_row:{level:1,expandable:true,expanded:undefined}}",
        "{list:{axis:'vertical',item_extent:20,outline:undefined}}",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}}); try {{ __tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{props}}}}}]}}); }} catch(error) {{ console.log(error instanceof TypeError); }}"
        ))?;
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_)))
        );
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == "true"))
        );
    }
    Ok(())
}

#[test]
fn table_declarations_reject_explicit_undefined() -> TestResult {
    for (op, props) in [
        ("create", "{table:undefined}"),
        ("create", "{table:{alternating:undefined}}"),
        ("create", "{table_cell:undefined}"),
        ("create", "{table_cell:{column:undefined}}"),
        ("create", "{table_cell:{column:2**32}}"),
        ("patch", "{table:undefined}"),
        ("patch", "{table:{set:{alternating:undefined}}}"),
        ("patch", "{table_cell:{set:undefined}}"),
        ("patch", "{table_cell:{set:{column:undefined}}}"),
    ] {
        let field = if op == "create" {
            format!("kind:{{view:{props}}}")
        } else {
            format!("props:{props}")
        };
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}}); try {{ __tansy.commit({{version:__tansy.startup.version,ops:[{{op:'{op}',id:65536,{field}}}]}}); }} catch(error) {{ console.log(error instanceof TypeError); }}"
        ))?;
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_))),
            "{props}"
        );
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == "true")),
            "{props}"
        );
    }
    Ok(())
}

#[test]
fn stepper_rejects_nonfinite_and_explicit_undefined() -> TestResult {
    for field in ["min", "max", "step", "value", "default_value"] {
        for value in ["NaN", "Infinity", "-Infinity", "undefined"] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}}); try {{ __tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{stepper:{{{field}:{value}}}}}}}]}}); }} catch(error) {{ console.log(error instanceof TypeError); }}"
            ))?;
            assert!(
                outputs
                    .iter()
                    .all(|output| !matches!(output, Output::Batch(_))),
                "{field}: {value}: {outputs:?}"
            );
            assert!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Console { text, .. } if text == "true"))
            );
        }
    }
    Ok(())
}

#[test]
fn font_weights_decode_and_serialize_without_loss() -> TestResult {
    for (spelling, weight) in [
        ("normal", tansy_core::FontWeight::Normal),
        ("medium", tansy_core::FontWeight::Medium),
        ("semibold", tansy_core::FontWeight::Semibold),
        ("bold", tansy_core::FontWeight::Bold),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{text:{{style:{{font_weight:'{spelling}'}}}}}}}}]}});"
        ))?;
        let decoded = outputs
            .iter()
            .find_map(|output| match output {
                Output::Batch(batch) => Some(batch),
                _ => None,
            })
            .ok_or("missing decoded font weight batch")?;
        let Some(Op::Create {
            kind: Kind::Text(props),
            ..
        }) = decoded.ops.first()
        else {
            return Err("expected text create".into());
        };
        assert_eq!(props.style.font_weight, Some(weight));
        let encoded = serde_json::to_value(decoded)?;
        assert_eq!(
            encoded
                .pointer("/ops/0/kind/text/style/font_weight")
                .ok_or("missing encoded font weight")?,
            spelling
        );
    }
    Ok(())
}

#[test]
fn date_mode_rejects_explicit_undefined_and_non_map_configs() -> TestResult {
    for date in ["undefined", "{arrows:undefined}", "[]"] {
        for operation in [
            format!("{{op:'create',id:65536,kind:{{stepper:{{date:{date}}}}}}}"),
            format!("{{op:'patch',id:65536,props:{{date:{{set:{date}}}}}}}"),
        ] {
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:__tansy.startup.version}}); try {{ __tansy.commit({{version:__tansy.startup.version,ops:[{operation}]}}); }} catch(error) {{ console.log(error instanceof TypeError); }}"
            ))?;
            assert!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Console {text, ..} if text == "true"))
            );
            assert!(
                !outputs
                    .iter()
                    .any(|output| matches!(output, Output::Batch(_)))
            );
        }
    }
    Ok(())
}
