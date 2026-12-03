use super::*;
use dekto_core::{FontFamily, Kind, Op};

#[test]
fn font_families_decode_on_text_inputs_and_overlays_and_serialize_without_loss() -> TestResult {
    for (spelling, family) in [
        ("system", FontFamily::System),
        ("monospace", FontFamily::Monospace),
    ] {
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});__dekto.commit({{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{text:{{style:{{font_family:'{spelling}'}},hover_style:{{font_family:'{spelling}'}}}}}}}},{{op:'create',id:65537,kind:{{text_input:{{style:{{font_family:'{spelling}'}}}}}}}}]}});"
        ))?;
        let decoded = outputs
            .iter()
            .find_map(|output| match output {
                Output::Batch(batch) => Some(batch),
                _ => None,
            })
            .ok_or("missing decoded font family batch")?;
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
