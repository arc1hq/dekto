use super::*;
use dekto_core::{FamilyName, FontFamily, Kind, Op};

#[test]
fn font_families_decode_on_text_inputs_and_overlays_and_serialize_without_loss() -> TestResult {
    for (spelling, family) in [
        ("system", FontFamily::SYSTEM),
        ("monospace", FontFamily::MONOSPACE),
    ] {
        let decoded = decoded_ops(&format!(
            "{{op:'create',id:65536,kind:{{text:{{style:{{font_family:'{spelling}'}},hover_style:{{font_family:'{spelling}'}}}}}}}},{{op:'create',id:65537,kind:{{text_input:{{style:{{font_family:'{spelling}'}}}}}}}}"
        ))?;
        let Some(Op::Create {
            kind: Kind::Text(props),
            ..
        }) = decoded.ops.first()
        else {
            return Err("expected text create".into());
        };
        assert_eq!(props.style.font_family, Some(family));
        assert_eq!(
            props
                .hover_style
                .style()
                .and_then(|style| style.font_family),
            Some(family)
        );
        let Some(Op::Create {
            kind: Kind::TextInput(input),
            ..
        }) = decoded.ops.get(1)
        else {
            return Err("expected text input create".into());
        };
        assert_eq!(input.props.style.font_family, Some(family));
        let encoded = serde_json::to_value(decoded)?;
        for pointer in [
            "/ops/0/kind/text/style/font_family",
            "/ops/0/kind/text/hover_style/font_family",
            "/ops/1/kind/text_input/style/font_family",
        ] {
            assert_eq!(
                encoded.pointer(pointer).ok_or(pointer)?,
                spelling,
                "{pointer}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_font_family_outside_the_two_names_is_a_decode_error_naming_its_path() -> TestResult {
    let long = "m".repeat(64);
    for (expression, message) in [
        (
            "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{text:{style:{font_family:'Menlo'}}}}]}".to_owned(),
            "ops[0].kind.text.style.font_family: unknown variant",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{text:{style:{font_family:'Monospace'}}}}]}".to_owned(),
            "ops[0].kind.text.style.font_family: unknown variant",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{text:{style:{font_family:null}}}}]}".to_owned(),
            "ops[0].kind.text.style.font_family: expected string",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{text:{style:{font_family:1}}}}]}".to_owned(),
            "ops[0].kind.text.style.font_family: expected string",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{style:{set:{font_family:'serif'}}}}]}".to_owned(),
            "ops[0].props.style.set.font_family: unknown variant",
        ),
        (
            format!(
                "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{text:{{style:{{font_family:'{long}'}}}}}}}}]}}"
            ),
            "ops[0].kind.text.style.font_family:",
        ),
    ] {
        let outputs = evaluate(&try_commit(&expression, "error.message"))?;
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if text.starts_with(message))
            ),
            "{expression}: {outputs:?}"
        );
        assert!(
            outputs
                .iter()
                .all(|output| !matches!(output, Output::Batch(_))),
            "{expression}: {outputs:?}"
        );
    }
    Ok(())
}

/// A session that declares `Inter` and `Lora`.
fn declaring(source: &str) -> Result<Vec<Output>, Box<dyn StdError>> {
    let mut options = options(source);
    options.startup.fonts = declared_fonts(&["Inter", "Lora"])?;
    evaluate_options(options)
}

#[test]
fn a_declared_family_decodes_on_text_text_input_every_overlay_and_patch() -> TestResult {
    let named = |name: &str| -> Result<FontFamily, Box<dyn StdError>> {
        Ok(FontFamily::Named(FamilyName::new(name)?))
    };
    let overlays = "hover_style:{font_family:'Lora'},pressed_style:{font_family:'Lora'},focus_style:{font_family:'Lora'},selected_style:{font_family:'Lora'},inactive_style:{font_family:'Lora'}";
    let outputs = declaring(&commit(&ops(&format!(
        "{{op:'create',id:65536,kind:{{text:{{style:{{font_family:'Inter'}},{overlays}}}}}}},\
         {{op:'create',id:65537,kind:{{text_input:{{style:{{font_family:'Inter'}},focus_style:{{font_family:'Lora'}}}}}}}},\
         {{op:'patch',id:65536,props:{{style:{{set:{{font_family:'Lora'}}}},hover_style:{{set:{{font_family:'Inter'}}}}}}}}"
    ))))?;
    let batch = only_batch(&outputs)?;
    let Some(Op::Create {
        kind: Kind::Text(props),
        ..
    }) = batch.ops.first()
    else {
        return Err("expected text create".into());
    };
    assert_eq!(props.style.font_family, Some(named("Inter")?));
    for overlay in [
        &props.hover_style,
        &props.pressed_style,
        &props.focus_style,
        &props.selected_style,
        &props.inactive_style,
    ] {
        assert_eq!(
            overlay.style().and_then(|style| style.font_family),
            Some(named("Lora")?)
        );
    }
    let Some(Op::Create {
        kind: Kind::TextInput(input),
        ..
    }) = batch.ops.get(1)
    else {
        return Err("expected text input create".into());
    };
    assert_eq!(input.props.style.font_family, Some(named("Inter")?));
    assert_eq!(
        input
            .props
            .focus_style
            .style()
            .and_then(|style| style.font_family),
        Some(named("Lora")?)
    );
    let encoded = serde_json::to_value(batch)?;
    for (pointer, name) in [
        ("/ops/0/kind/text/style/font_family", "Inter"),
        ("/ops/0/kind/text/hover_style/font_family", "Lora"),
        ("/ops/0/kind/text/inactive_style/font_family", "Lora"),
        ("/ops/1/kind/text_input/style/font_family", "Inter"),
        ("/ops/1/kind/text_input/focus_style/font_family", "Lora"),
        ("/ops/2/props/style/set/font_family", "Lora"),
        ("/ops/2/props/hover_style/set/font_family", "Inter"),
    ] {
        assert_eq!(encoded.pointer(pointer).ok_or(pointer)?, name, "{pointer}");
    }
    // Serde reads the same batch back: the name is its own wire string.
    assert_eq!(serde_json::from_value::<Batch>(encoded)?, *batch);
    Ok(())
}

#[test]
fn a_family_the_session_does_not_declare_is_an_unknown_variant_at_its_path() -> TestResult {
    for (op, path) in [
        // Grammatical, but not declared here.
        (
            "{op:'create',id:65536,kind:{text:{style:{font_family:'Menlo'}}}}",
            "ops[0].kind.text.style.font_family",
        ),
        // Declared names compare exactly.
        (
            "{op:'create',id:65536,kind:{text:{style:{font_family:'inter'}}}}",
            "ops[0].kind.text.style.font_family",
        ),
        (
            "{op:'create',id:65536,kind:{text:{hover_style:{font_family:'Inter '}}}}",
            "ops[0].kind.text.hover_style.font_family",
        ),
        (
            "{op:'create',id:65536,kind:{text_input:{focus_style:{font_family:'Roboto'}}}}",
            "ops[0].kind.text_input.focus_style.font_family",
        ),
        (
            "{op:'create',id:65536,kind:{text:{inactive_style:{font_family:'Monospace'}}}}",
            "ops[0].kind.text.inactive_style.font_family",
        ),
        (
            "{op:'patch',id:65536,props:{pressed_style:{set:{font_family:'Lora2'}}}}",
            "ops[0].props.pressed_style.set.font_family",
        ),
    ] {
        let outputs = declaring(&try_commit(&ops(op), "error.message"))?;
        let expected = format!("{path}: unknown variant");
        assert!(
            outputs
                .iter()
                .any(|output| matches!(output, Output::Console { text, .. } if *text == expected)),
            "{op}: {outputs:?}"
        );
        assert!(batches(&outputs).is_empty(), "{op}: {outputs:?}");
    }
    // A session that declares nothing refuses a name the other session accepts.
    let outputs = evaluate(&try_commit(
        &ops("{op:'create',id:65536,kind:{text:{style:{font_family:'Inter'}}}}"),
        "error.message",
    ))?;
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, Output::Console { text, .. }
            if text == "ops[0].kind.text.style.font_family: unknown variant")),
        "{outputs:?}"
    );
    Ok(())
}
