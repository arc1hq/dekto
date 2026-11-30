use super::*;
use serde_json::json;
use tansy_core::{AlignContent, Kind, Op};

#[test]
fn line_fields_decode_in_styles_and_overlays_without_loss() -> TestResult {
    for (spelling, align) in [
        ("start", AlignContent::Start),
        ("center", AlignContent::Center),
        ("end", AlignContent::End),
        ("stretch", AlignContent::Stretch),
        ("space_between", AlignContent::SpaceBetween),
        ("space_around", AlignContent::SpaceAround),
        ("space_evenly", AlignContent::SpaceEvenly),
    ] {
        let style = format!("{{align_content:'{spelling}',row_gap:0,column_gap:16777216}}");
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});__tansy.commit({{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{style},pressed_style:{style}}}}}}},{{op:'create',id:65537,kind:{{text:{{style:{{align_content:'{spelling}',row_gap:0.25,column_gap:3}}}}}}}}]}});"
        ))?;
        let decoded = outputs
            .iter()
            .find_map(|output| match output {
                Output::Batch(batch) => Some(batch),
                _ => None,
            })
            .ok_or("missing decoded batch")?;
        let Some(Op::Create {
            kind: Kind::View(props),
            ..
        }) = decoded.ops.first()
        else {
            return Err("expected view create".into());
        };
        let fields = |style: &tansy_core::Style| {
            (
                style.align_content,
                style.row_gap.map(tansy_core::NonNegative::get),
                style.column_gap.map(tansy_core::NonNegative::get),
                style.gap,
            )
        };
        assert_eq!(
            fields(&props.style),
            (Some(align), Some(0.0), Some(16_777_216.0), None)
        );
        let pressed = props.pressed_style.style().ok_or("missing pressed style")?;
        assert_eq!(fields(pressed), fields(&props.style));
        let Some(Op::Create {
            kind: Kind::Text(text),
            ..
        }) = decoded.ops.get(1)
        else {
            return Err("expected text create".into());
        };
        assert_eq!(
            fields(&text.style),
            (Some(align), Some(0.25), Some(3.0), None)
        );
        let encoded = serde_json::to_value(decoded)?;
        for (pointer, expected) in [
            ("/ops/0/kind/view/style/align_content", json!(spelling)),
            ("/ops/0/kind/view/style/row_gap", json!(0.0)),
            ("/ops/0/kind/view/style/column_gap", json!(16_777_216.0)),
            (
                "/ops/0/kind/view/pressed_style/align_content",
                json!(spelling),
            ),
            ("/ops/1/kind/text/style/row_gap", json!(0.25)),
            ("/ops/1/kind/text/style/column_gap", json!(3.0)),
        ] {
            assert_eq!(
                encoded.pointer(pointer).ok_or(pointer)?,
                &expected,
                "{pointer}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_line_field_outside_its_values_is_a_decode_error_naming_its_path() -> TestResult {
    let long = "s".repeat(64);
    let create = |field: &str, value: &str| {
        format!(
            "{{version:__tansy.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{{field}:{value}}}}}}}}}]}}"
        )
    };
    let mut cases = Vec::new();
    for value in [
        "'flex-start'",
        "'flex_start'",
        "'space-between'",
        "'baseline'",
        "'normal'",
        "'Center'",
    ] {
        cases.push((
            create("align_content", value),
            "ops[0].kind.view.style.align_content: unknown variant".to_owned(),
        ));
    }
    for value in ["null", "0", "true"] {
        cases.push((
            create("align_content", value),
            "ops[0].kind.view.style.align_content: expected string".to_owned(),
        ));
    }
    cases.push((
        create("align_content", &format!("'{long}'")),
        "ops[0].kind.view.style.align_content:".to_owned(),
    ));
    // Each specific gap fails exactly where and as `gap` does.
    for field in ["gap", "row_gap", "column_gap"] {
        for value in [
            "-1",
            "-0.25",
            "16777218",
            "NaN",
            "Infinity",
            "null",
            "'4'",
            "{points:4}",
        ] {
            cases.push((
                create(field, value),
                format!("ops[0].kind.view.style.{field}:"),
            ));
        }
    }
    cases.push((
        "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{hover_style:{set:{row_gap:-1}}}}]}".to_owned(),
        "ops[0].props.hover_style.set.row_gap:".to_owned(),
    ));
    cases.push((
        "{version:__tansy.startup.version,ops:[{op:'patch',id:65536,props:{style:{set:{align_content:'Stretch'}}}}]}".to_owned(),
        "ops[0].props.style.set.align_content: unknown variant".to_owned(),
    ));
    for (expression, message) in cases {
        let outputs = evaluate(&format!(
            "__tansy.acknowledge({{version:__tansy.startup.version}});try{{__tansy.commit({expression})}}catch(e){{console.log(e.message)}}"
        ))?;
        assert!(
            outputs.iter().any(
                |output| matches!(output, Output::Console { text, .. } if text.starts_with(&message))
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
