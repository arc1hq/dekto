//! Live decoding of accessibility declarations: text budgets, tooltips, values, roles
//! and the searchbox rule.
use super::*;
use dekto_core::{Kind, Op};

#[test]
fn accessibility_text_is_bounded_before_copying_and_charged_to_the_batch() -> TestResult {
    // Sixteen raw strings leave three bytes of the batch text budget.
    let raw = "Array.from({length:16},(_,index)=>({op:'text',id:index,text:'x'.repeat(index===15?1048573:1048576)}))";
    for (open, close, path) in [
        ("label:", "", "label"),
        ("tooltip:", "", "tooltip"),
        ("value:{text:", "}", "value.text"),
    ] {
        for (text, accepted) in [
            ("'abc'", true),
            ("'abcd'", false),
            ("'\u{e9}'.repeat(2)", false),
        ] {
            let outputs = evaluate(&try_commit(
                &ops(&format!(
                    "...{raw},{{op:'patch',id:65536,props:{{accessibility:{{set:{{{open}{text}{close}}}}}}}}}"
                )),
                "error.message",
            ))?;
            assert_eq!(
                outputs
                    .iter()
                    .any(|output| matches!(output, Output::Batch(_))),
                accepted,
                "{path} {text}: {outputs:?}"
            );
            if !accepted {
                let at = format!("ops[16].props.accessibility.set.{path}");
                assert!(
                    outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with(&at) && text.contains("batch_text_bytes"))),
                    "{path} {text}: {outputs:?}"
                );
            }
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
        let outputs = evaluate(&try_commit(
            &ops(&format!(
                "{{op:'create',id:65536,kind:{{image:{{source:{{request:1,value:{{file:'a'}}}},accessibility:{value}}}}}}}"
            )),
            "error instanceof TypeError, error.message",
        ))?;
        assert!(
            outputs.iter().any(|output| matches!(output, Output::Console {text,..} if text.starts_with(&format!("true ops[0].kind.image.{path}")))),
            "{value}: {outputs:?}"
        );
    }
    let outputs = evaluate(
        "__dekto.acknowledge({version:__dekto.startup.version});__dekto.commit({version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{text_input:{accessibility:{get label(){try{__dekto.commit({version:__dekto.startup.version,ops:[]})}catch(e){console.log('reentrant')}return 'Name'}}}}}]});",
    )?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Console {text,..} if text == "reentrant"))
    );
    let batch = only_batch(&outputs)?;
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
            .map(dekto_core::AccessibilityText::as_str),
        Some("Name")
    );
    // An explicit keep decodes to no accessibility change at all.
    let outputs = evaluate(&commit(&ops(
        "{op:'patch',id:65536,props:{accessibility:'keep'}}",
    )))?;
    assert!(outputs.iter().any(|output| matches!(output, Output::Batch(batch) if matches!(batch.ops.first(), Some(Op::Patch { props, .. }) if props.accessibility.is_none()))));
    Ok(())
}

#[test]
fn tooltip_text_rejects_hostile_values_and_alone_is_a_declaration() -> TestResult {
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
            let name = kind.split(':').next().unwrap_or_default();
            assert_create_rejected(
                kind,
                &format!("accessibility:{{tooltip:{value}}}"),
                &format!("ops[0].kind.{name}.accessibility.tooltip"),
            )?;
        }
    }
    // A tooltip alone is a declaration; an empty one equals absence.
    let outputs = evaluate(&commit(&ops(
        "{op:'create',id:65536,kind:{view:{accessibility:{tooltip:'Bold'}}}},{op:'create',id:65537,kind:{view:{accessibility:{tooltip:''}}}}",
    )))?;
    let batch = only_batch(&outputs)?;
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
            Some(dekto_core::Accessibility {
                tooltip: dekto_core::AccessibilityText::new("Bold".into())?,
                ..dekto_core::Accessibility::default()
            }),
            None,
        ]
    );
    Ok(())
}

#[test]
fn value_text_rejects_hostile_values_and_alone_is_a_declaration() -> TestResult {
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
    let outputs = evaluate(&commit(&ops(
        "{op:'create',id:65536,kind:{view:{accessibility:{role:'combobox',value:{text:'Medium'}}}}},{op:'create',id:65537,kind:{view:{accessibility:{value:{}}}}},{op:'create',id:65538,kind:{view:{accessibility:{value:{text:''}}}}},{op:'create',id:65539,kind:{view:{accessibility:{label:'Size',value:{text:''}}}}}",
    )))?;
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
    let text = |value: &str| dekto_core::AccessibilityText::new(value.into());
    assert_eq!(
        declarations,
        [
            Some(dekto_core::Accessibility {
                role: Some(dekto_core::AccessibilityRole::ComboBox),
                value: text("Medium")?.map(dekto_core::AccessibilityValue::text),
                ..dekto_core::Accessibility::default()
            }),
            None,
            None,
            Some(dekto_core::Accessibility {
                label: text("Size")?,
                ..dekto_core::Accessibility::default()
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
fn dialog_roles_decode_live() -> TestResult {
    for (role, expected) in [
        ("dialog", dekto_core::AccessibilityRole::Dialog),
        ("alertdialog", dekto_core::AccessibilityRole::AlertDialog),
    ] {
        let outputs = evaluate(&commit(&ops(&format!(
            "{{op:'create',id:65536,kind:{{view:{{accessibility:{{role:'{role}'}}}}}}}}"
        ))))?;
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
            let outputs = evaluate(&try_commit(&ops(&op), "error.message"))?;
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
fn searchbox_on_non_input_is_a_reported_decode_error() -> TestResult {
    let outputs = evaluate(&try_commit(
        &ops("{op:'create',id:65536,kind:{view:{accessibility:{role:'searchbox'}}}}"),
        "error.message",
    ))?;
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
