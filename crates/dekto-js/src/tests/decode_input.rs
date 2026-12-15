//! Live decoding of text input props, patches and `set_input_state`, and the input
//! errors the encoder reports.
use super::*;
use dekto_core::{Kind, NodeId, Op, Patch, PropsPatch, TextInputPatch};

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
        ("{secure:1}", "secure"),
        ("{secure:null}", "secure"),
    ] {
        let outputs = evaluate(&try_commit(
            &ops(&format!(
                "{{op:'create',id:65536,kind:{{text_input:{props}}}}}"
            )),
            "error.message",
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
        let decoded = decoded_ops(expression)?;
        let mut tree = dekto_core::Tree::new();
        if expression.contains("patch") {
            tree.apply(Batch {
                version: dekto_core::PROTOCOL_VERSION,
                ops: vec![Op::Create {
                    id: NodeId::new(65536)?,
                    kind: Kind::TextInput(Box::default()),
                }],
            })?;
        }
        let before = tree.clone();
        assert!(matches!(
            tree.apply(decoded),
            Err(dekto_core::ApplyError::Op {
                reason: dekto_core::Reason::InputMode { .. },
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
            kind: dekto_core::EventKind::Submit,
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
            dekto_core::Reason::StepperRange {
                id: NodeId::new(65536)?,
            },
            dekto_core::Reason::StepperMode {
                id: NodeId::new(65536)?,
            },
            dekto_core::Reason::StepperRevision {
                id: NodeId::new(65536)?,
            },
            dekto_core::Reason::InputMode {
                id: NodeId::new(65536)?,
            },
            dekto_core::Reason::InputText {
                id: NodeId::new(65536)?,
            },
        ] {
            let error = dekto_core::ApplyError::Op { op: 1, reason };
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
        let outputs = evaluate(&commit(&ops(&format!(
            "{{op:'patch',id:65536,props:{props}}}"
        ))))?;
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
fn secure_decodes_on_create_and_in_every_patch_form() -> TestResult {
    for (expression, secure) in [
        ("{}", false),
        ("{secure:false}", false),
        ("{secure:true}", true),
    ] {
        let batch = decoded_ops(&format!(
            "{{op:'create',id:65536,kind:{{text_input:{expression}}}}}"
        ))?;
        let [
            Op::Create {
                kind: Kind::TextInput(input),
                ..
            },
        ] = batch.ops.as_slice()
        else {
            return Err("no input decoded".into());
        };
        assert_eq!(input.secure, secure, "{expression}");
    }
    for (expression, secure) in [
        ("{set:true}", Some(Patch::Set(true))),
        ("{set:false}", Some(Patch::Set(false))),
        ("'reset'", Some(Patch::Reset)),
        // An explicit keep decodes as no input change at all.
        ("'keep'", None),
    ] {
        let batch = decoded_ops(&format!(
            "{{op:'patch',id:65536,props:{{secure:{expression}}}}}"
        ))?;
        let [Op::Patch { props, .. }] = batch.ops.as_slice() else {
            return Err("no patch decoded".into());
        };
        let expected = secure.map(|secure| TextInputPatch {
            secure,
            ..TextInputPatch::default()
        });
        assert_eq!(props.input.as_deref(), expected.as_ref(), "{expression}");
    }
    Ok(())
}

#[test]
fn a_secure_patch_that_is_no_boolean_names_its_place() -> TestResult {
    for value in ["1", "'true'", "null", "{}"] {
        let outputs = evaluate(&try_commit(
            &ops(&format!(
                "{{op:'patch',id:65536,props:{{secure:{{set:{value}}}}}}}"
            )),
            "error.message",
        ))?;
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. }
                    if text.contains("ops[0].props.secure.set: expected boolean"))),
            "{value}: {outputs:?}"
        );
    }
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
        let outputs = evaluate(&try_commit(
            &ops(op),
            "error instanceof TypeError, error.message",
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
    let batch = decoded_ops(
        "{op:'set_input_state',id:65536,expected_revision:9007199254740991,selection:{anchor:3,head:0}},{op:'set_input_state',id:65537,expected_revision:0,text:'a\u{1F600}'}",
    )?;
    let selection = dekto_core::TextSelection {
        anchor: dekto_core::editing::Utf16Offset(3),
        head: dekto_core::editing::Utf16Offset(0),
    };
    assert_eq!(
        batch.ops,
        [
            Op::SetInputState(dekto_core::InputStateRequest::new(
                NodeId::new(65536)?,
                dekto_core::editing::MAX_EDIT_REVISION,
                None,
                Some(selection),
            )?),
            Op::SetInputState(dekto_core::InputStateRequest::new(
                NodeId::new(65537)?,
                0,
                Some("a😀".into()),
                None,
            )?),
        ]
    );
    let outputs = evaluate(&try_commit(
        "{version:__dekto.startup.version,ops:Array.from({length:17},(_,index)=>({op:'set_input_state',id:65536+index,expected_revision:0,text:'x'.repeat(1048576)}))}",
        "error.message",
    ))?;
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
        let error = dekto_core::ApplyError::Op {
            op: 2,
            reason: dekto_core::Reason::InputRevision {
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
fn multiline_serde_serialization_round_trips_through_live_decoder() -> TestResult {
    let batch = Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops: vec![
            Op::Create {
                id: NodeId::new(dekto_core::FIRST_NODE_ID)?,
                kind: Kind::TextInput(Box::new(dekto_core::TextInputProps {
                    value: Some("a\nb".into()),
                    multiline: Some(dekto_core::Multiline::new(
                        dekto_core::InputEnter::Submit,
                        2,
                        Some(9),
                    )?),
                    ..dekto_core::TextInputProps::default()
                })),
            },
            Op::Patch {
                id: NodeId::new(dekto_core::FIRST_NODE_ID)?,
                props: PropsPatch {
                    input: Some(Box::new(TextInputPatch {
                        multiline: Patch::Set(dekto_core::Multiline::new(
                            dekto_core::InputEnter::Newline,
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
    let outputs = evaluate(&commit(&serialized))?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Batch(actual) if *actual == batch)),
        "{outputs:?}"
    );
    Ok(())
}
