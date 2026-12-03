use super::*;
use dekto_core::{FontNumericSpacing, Kind, Op};
use text_emphasis::decoded;

#[test]
fn numeric_spacings_decode_on_text_inputs_overlays_and_patches_without_loss() -> TestResult {
    for (spelling, spacing) in [
        ("proportional", FontNumericSpacing::Proportional),
        ("tabular", FontNumericSpacing::Tabular),
    ] {
        let batch = decoded(&format!(
            "{{op:'create',id:65536,kind:{{text:{{style:{{font_numeric_spacing:'{spelling}'}},hover_style:{{font_numeric_spacing:'{spelling}'}}}}}}}},{{op:'create',id:65537,kind:{{text_input:{{style:{{font_numeric_spacing:'{spelling}'}}}}}}}},{{op:'patch',id:65536,props:{{selected_style:{{set:{{font_numeric_spacing:'{spelling}'}}}}}}}}"
        ))?;
        let Some(Op::Create {
            kind: Kind::Text(props),
            ..
        }) = batch.ops.first()
        else {
            return Err("expected text create".into());
        };
        assert_eq!(props.style.font_numeric_spacing, Some(spacing));
        assert_eq!(
            props
                .hover_style
                .style()
                .and_then(|style| style.font_numeric_spacing),
            Some(spacing)
        );
        let Some(Op::Create {
            kind: Kind::TextInput(input),
            ..
        }) = batch.ops.get(1)
        else {
            return Err("expected text input create".into());
        };
        assert_eq!(input.props.style.font_numeric_spacing, Some(spacing));
        let encoded = serde_json::to_value(&batch)?;
        for pointer in [
            "/ops/0/kind/text/style/font_numeric_spacing",
            "/ops/0/kind/text/hover_style/font_numeric_spacing",
            "/ops/1/kind/text_input/style/font_numeric_spacing",
            "/ops/2/props/selected_style/set/font_numeric_spacing",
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
fn a_numeric_spacing_outside_its_names_is_a_decode_error_naming_its_path() -> TestResult {
    let long = "t".repeat(64);
    let create = |value: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{text:{{style:{{font_numeric_spacing:{value}}}}}}}}}]}}"
        )
    };
    for (expression, message) in [
        (
            create("'tabular-nums'"),
            "ops[0].kind.text.style.font_numeric_spacing: unknown variant",
        ),
        (
            create("'Tabular'"),
            "ops[0].kind.text.style.font_numeric_spacing: unknown variant",
        ),
        (
            create("''"),
            "ops[0].kind.text.style.font_numeric_spacing: unknown variant",
        ),
        (
            create("['tabular']"),
            "ops[0].kind.text.style.font_numeric_spacing: expected string",
        ),
        (
            create("null"),
            "ops[0].kind.text.style.font_numeric_spacing: expected string",
        ),
        (
            create("1"),
            "ops[0].kind.text.style.font_numeric_spacing: expected string",
        ),
        (
            create(&format!("'{long}'")),
            "ops[0].kind.text.style.font_numeric_spacing:",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{hover_style:{set:{font_numeric_spacing:'monospace'}}}}]}".to_owned(),
            "ops[0].props.hover_style.set.font_numeric_spacing: unknown variant",
        ),
    ] {
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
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
