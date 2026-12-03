use super::*;
use dekto_core::{FontStyle, Kind, Op, TextDecorationLine};

/// The first batch `script` committed, after acknowledging startup; tx-2 shares it.
pub(super) fn decoded(script: &str) -> Result<dekto_core::Batch, Box<dyn std::error::Error>> {
    let outputs = evaluate(&format!(
        "__dekto.acknowledge({{version:__dekto.startup.version}});__dekto.commit({{version:__dekto.startup.version,ops:[{script}]}});"
    ))?;
    outputs
        .into_iter()
        .find_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .ok_or_else(|| format!("no batch decoded from {script}").into())
}

#[test]
fn font_styles_decode_on_text_inputs_and_overlays_and_serialize_without_loss() -> TestResult {
    for (spelling, face) in [("normal", FontStyle::Normal), ("italic", FontStyle::Italic)] {
        let batch = decoded(&format!(
            "{{op:'create',id:65536,kind:{{text:{{style:{{font_style:'{spelling}'}},hover_style:{{font_style:'{spelling}'}}}}}}}},{{op:'create',id:65537,kind:{{text_input:{{style:{{font_style:'{spelling}'}}}}}}}}"
        ))?;
        let Some(Op::Create {
            kind: Kind::Text(props),
            ..
        }) = batch.ops.first()
        else {
            return Err("expected text create".into());
        };
        assert_eq!(props.style.font_style, Some(face));
        assert_eq!(
            props.hover_style.style().and_then(|style| style.font_style),
            Some(face)
        );
        let Some(Op::Create {
            kind: Kind::TextInput(input),
            ..
        }) = batch.ops.get(1)
        else {
            return Err("expected text input create".into());
        };
        assert_eq!(input.props.style.font_style, Some(face));
        let encoded = serde_json::to_value(&batch)?;
        for pointer in [
            "/ops/0/kind/text/style/font_style",
            "/ops/0/kind/text/hover_style/font_style",
            "/ops/1/kind/text_input/style/font_style",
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
fn decoration_lines_and_colours_decode_in_styles_and_patches() -> TestResult {
    for (spelling, line) in [
        ("none", TextDecorationLine::None),
        ("underline", TextDecorationLine::Underline),
        ("line_through", TextDecorationLine::LineThrough),
        (
            "underline_line_through",
            TextDecorationLine::UnderlineLineThrough,
        ),
    ] {
        let batch = decoded(&format!(
            "{{op:'create',id:65536,kind:{{text:{{style:{{text_decoration_line:'{spelling}',text_decoration_color:[1,2,3,4]}},pressed_style:{{text_decoration_line:'{spelling}'}}}}}}}},{{op:'patch',id:65536,props:{{style:{{set:{{text_decoration_line:'{spelling}'}}}}}}}}"
        ))?;
        let Some(Op::Create {
            kind: Kind::Text(props),
            ..
        }) = batch.ops.first()
        else {
            return Err("expected text create".into());
        };
        assert_eq!(props.style.text_decoration_line, Some(line));
        assert_eq!(props.style.text_decoration_color, Some([1, 2, 3, 4].into()));
        assert_eq!(
            props
                .pressed_style
                .style()
                .and_then(|style| style.text_decoration_line),
            Some(line)
        );
        let encoded = serde_json::to_value(&batch)?;
        assert_eq!(
            encoded
                .pointer("/ops/1/props/style/set/text_decoration_line")
                .ok_or("patched line")?,
            spelling
        );
        assert_eq!(
            encoded
                .pointer("/ops/0/kind/text/style/text_decoration_color")
                .ok_or("colour")?,
            &serde_json::json!([1, 2, 3, 4])
        );
    }
    Ok(())
}

#[test]
fn an_emphasis_value_outside_its_names_is_a_decode_error_naming_its_path() -> TestResult {
    let long = "u".repeat(64);
    let create = |field: &str, value: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{text:{{style:{{{field}:{value}}}}}}}}}]}}"
        )
    };
    for (expression, message) in [
        (
            create("font_style", "'oblique'"),
            "ops[0].kind.text.style.font_style: unknown variant",
        ),
        (
            create("font_style", "'Italic'"),
            "ops[0].kind.text.style.font_style: unknown variant",
        ),
        (
            create("font_style", "null"),
            "ops[0].kind.text.style.font_style: expected string",
        ),
        (
            create("text_decoration_line", "'line-through'"),
            "ops[0].kind.text.style.text_decoration_line: unknown variant",
        ),
        (
            create("text_decoration_line", "'underline line-through'"),
            "ops[0].kind.text.style.text_decoration_line: unknown variant",
        ),
        (
            create("text_decoration_line", "1"),
            "ops[0].kind.text.style.text_decoration_line: expected string",
        ),
        (
            create("text_decoration_line", &format!("'{long}'")),
            "ops[0].kind.text.style.text_decoration_line:",
        ),
        (
            create("text_decoration_color", "'red'"),
            "ops[0].kind.text.style.text_decoration_color:",
        ),
        (
            create("text_decoration_color", "[0,0,0]"),
            "ops[0].kind.text.style.text_decoration_color:",
        ),
        (
            create("text_decoration_color", "null"),
            "ops[0].kind.text.style.text_decoration_color:",
        ),
        (
            "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{hover_style:{set:{font_style:'oblique'}}}}]}".to_owned(),
            "ops[0].props.hover_style.set.font_style: unknown variant",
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
