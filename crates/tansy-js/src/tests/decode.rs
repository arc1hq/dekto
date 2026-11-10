use super::*;
use tansy_core::{
    Color, Cursor, Kind, NodeId, Op, Overflow, Overlay, Patch, Props, PropsPatch, Scroll, Style,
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
                    "__tansy.acknowledge({{version:8}}); try {{ __tansy.commit({batch}); }} catch(error) {{ console.log(error instanceof TypeError); }}"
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
            "{version:8,ops:[{op:'text',id:1,text:undefined}]}",
            "ops[0].text",
        ),
        ("{version:8,ops:[{op:'destroy',id:1.5}]}", "ops[0].id"),
        (
            "{version:8,ops:[{op:'destroy',id:9007199254740992}]}",
            "ops[0].id",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{gap:null}}}}]}",
            "ops[0].kind.view.style.gap",
        ),
        (
            "{version:8,ops:new Proxy([], {get(t,k){if(k==='length')return 100001;return t[k]}})}",
            "ops",
        ),
        (
            "{version:8,ops:[{op:'text',id:1,text:'x'.repeat(1048577)}]}",
            "ops[0].text",
        ),
        (
            "{version:8,ops:[{get op(){throw Error('getter')},id:1}]}",
            "ops[0]",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}}); try {{__tansy.commit({expression})}} catch(e) {{console.log(e instanceof TypeError, e.message)}}"
        ))?;
        assert!(outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with("true ") && text.contains(path))), "{expression}: {outputs:?}");
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:8}); __tansy.commit({version:8,get ops(){try{__tansy.commit({version:8,ops:[]})}catch(e){console.log('reentrant')}return []}});",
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
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{gap:-1}}}}]}",
            "ops[0].kind.view.style.gap",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{width:{points:-1}}}}}]}",
            "ops[0].kind.view.style.width",
        ),
        (
            "{version:8,ops:Array.from({length:17},(_,id)=>({op:'text',id,text:'x'.repeat(1048576)}))}",
            "ops[16].text",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{color:[0,0,0,256]}}}}]}",
            "ops[0].kind.view.style.color",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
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
            "{version:8,ops:[{op:'create',id:65536,kind:{text:{scroll:'none'}}}]}",
            "ops[0].kind.text.scroll: unknown field",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{scroll:'diagonal'}}}]}",
            "ops[0].kind.view.scroll: unknown variant",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{scroll:null}}}]}",
            "ops[0].kind.view.scroll: expected string",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{scroll:{set:'up'}}}]}",
            "ops[0].props.scroll.set: unknown variant",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{overflow:'scroll'}}}}]}",
            "ops[0].kind.view.style.overflow: unknown variant",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if text == message)),
            "{expression}: {outputs:?}"
        );
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:8});__tansy.commit({version:8,ops:[{op:'create',id:65536,kind:{view:{scroll:'both',style:{overflow:'hidden'}}}},{op:'patch',id:65536,props:{scroll:'reset'}}]})",
    )?;
    let expected = Batch {
        version: 8,
        ops: vec![
            Op::Create {
                id: NodeId::new(65_536)?,
                kind: Kind::View(Props {
                    scroll: Scroll::Both,
                    style: Style {
                        overflow: Some(Overflow::Hidden),
                        ..Style::default()
                    },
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
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{hover_style:null}}}]}",
            "ops[0].kind.view.hover_style: expected object",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{text:{pressed_style:[]}}}]}",
            "ops[0].kind.text.pressed_style: expected object",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{text:{hover_style:{cursor:null}}}}]}",
            "ops[0].kind.text.hover_style.cursor: expected string",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{cursor:'hand'}}}}]}",
            "ops[0].kind.view.style.cursor: unknown variant",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{hover_style:{set:{shadow:1}}}}]}",
            "ops[0].props.hover_style.set.shadow: unknown field",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{pressed_style:'clear'}}]}",
            "ops[0].props.pressed_style: unknown variant",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{pressed_style:{set:{color:[0,0,0,256]}}}}]}",
            "ops[0].props.pressed_style.set.color[3]: expected nonnegative safe integer",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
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
        "__tansy.acknowledge({version:8});__tansy.commit({version:8,ops:[{op:'create',id:65536,kind:{text:{style:{cursor:'text'},hover_style:{color:[1,2,3,255]},pressed_style:{}}}},{op:'patch',id:65536,props:{hover_style:'reset',pressed_style:{set:{cursor:'pointer'}}}}]})",
    )?;
    let expected = Batch {
        version: 8,
        ops: vec![
            Op::Create {
                id: NodeId::new(65_536)?,
                kind: Kind::Text(Props {
                    style: Style {
                        cursor: Some(Cursor::Text),
                        ..Style::default()
                    },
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
    assert_eq!(console_text(&outputs), ["[0, 65535]"]);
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
        "Object.defineProperty({version:8,ops:[]},'hidden',{value:1})",
        "Object.assign({version:8,ops:[]},{[Symbol('extra')]:1})",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}});try{{__tansy.commit({value})}}catch(e){{console.log(e instanceof TypeError)}}"
        ))?;
        assert_eq!(console_text(&outputs), ["true"]);
    }
    Ok(())
}

#[test]
fn acknowledgement_getters_cannot_acknowledge_twice() -> TestResult {
    let outputs = evaluate(
        "__tansy.acknowledge({get version(){try{__tansy.acknowledge({version:8})}catch(e){console.log('nested')}try{__tansy.commit({version:8,ops:[]})}catch(e){console.log('not running')}return 8}})",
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
        "console.log('\\ud800');__tansy.acknowledge({version:8});try{__tansy.commit({version:8,ops:[{op:'text',id:1,text:'\\ud800'}]})}catch(e){console.log(e instanceof TypeError)}",
    )?;
    assert_eq!(console_text(&outputs), ["\u{fffd}", "true"]);
    Ok(())
}

#[test]
fn magnitude_error_reports_path_value_and_bound() -> TestResult {
    let outputs = evaluate(
        "__tansy.acknowledge({version:8});try{__tansy.commit({version:8,ops:[{op:'create',id:65536,kind:{view:{style:{gap:16777217}}}}]})}catch(error){console.log(error.message)}",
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
fn focus_overlay_decode_errors_name_their_path() -> TestResult {
    for (expression, message) in [
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{focus_style:null}}}]}",
            "ops[0].kind.view.focus_style: expected object",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{text:{pressed_style:[]}}}]}",
            "ops[0].kind.text.pressed_style: expected object",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{text:{focus_style:{cursor:null}}}}]}",
            "ops[0].kind.text.focus_style.cursor: expected string",
        ),
        (
            "{version:8,ops:[{op:'create',id:65536,kind:{view:{style:{cursor:'hand'}}}}]}",
            "ops[0].kind.view.style.cursor: unknown variant",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{focus_style:{set:{shadow:1}}}}]}",
            "ops[0].props.focus_style.set.shadow: unknown field",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{pressed_style:'clear'}}]}",
            "ops[0].props.pressed_style: unknown variant",
        ),
        (
            "{version:8,ops:[{op:'patch',id:65536,props:{pressed_style:{set:{color:[0,0,0,256]}}}}]}",
            "ops[0].props.pressed_style.set.color[3]: expected nonnegative safe integer",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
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
        "__tansy.acknowledge({version:8});__tansy.commit({version:8,ops:[{op:'create',id:65536,kind:{text:{style:{cursor:'text'},focus_style:{color:[1,2,3,255]},pressed_style:{}}}},{op:'patch',id:65536,props:{focus_style:'reset',pressed_style:{set:{cursor:'pointer'}}}}]})",
    )?;
    let expected = Batch {
        version: 8,
        ops: vec![
            Op::Create {
                id: NodeId::new(65_536)?,
                kind: Kind::Text(Props {
                    style: Style {
                        cursor: Some(Cursor::Text),
                        ..Style::default()
                    },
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
        "{version:8,ops:[{op:'create',id:65536,kind:{view:{focusable:null}}}]}",
        "{version:8,ops:[{op:'create',id:65536,kind:{text:{focusable:1}}}]}",
        "{version:8,ops:[{op:'patch',id:65536,props:{focusable:{set:'true'}}}]}",
    ] {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:8}});try{{__tansy.commit({expression})}}catch(error){{console.log(error.message)}}"
        ))?;
        assert!(outputs.iter().any(|output| matches!(output, Output::Console { text, .. } if text.contains("focusable") && text.contains("expected boolean"))));
    }
    let outputs = evaluate(
        "__tansy.acknowledge({version:8});__tansy.commit({version:8,ops:[{op:'create',id:65536,kind:{view:{focusable:true}}},{op:'patch',id:65536,props:{focusable:'reset',focus_style:'keep'}}]})",
    )?;
    assert!(outputs.iter().any(|output| matches!(output, Output::Batch(batch) if matches!(batch.ops.first(), Some(Op::Create {kind: Kind::View(props), ..}) if props.focusable) && matches!(batch.ops.get(1),Some(Op::Patch {props,..}) if props.focusable == Patch::Reset && props.focus_style == Patch::Keep))));
    Ok(())
}

#[test]
fn live_list_measurements_reject_nonfinite_and_boundaries() -> TestResult {
    for field in ["item_extent", "overscan"] {
        for value in ["0", "-1", "NaN", "Infinity", "16777216", "16777217"] {
            let valid = value == "16777216" || (field == "overscan" && value == "0");
            let list = if field == "item_extent" {
                format!("{{axis:'vertical',item_extent:{value}}}")
            } else {
                format!("{{axis:'vertical',item_extent:40,overscan:{value}}}")
            };
            let outputs = evaluate(&format!(
                "__tansy.acknowledge({{version:8}});try{{__tansy.commit({{version:8,ops:[{{op:'create',id:65536,kind:{{view:{{list:{list}}}}}}}]}})}}catch(error){{console.log(error.message)}}"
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
