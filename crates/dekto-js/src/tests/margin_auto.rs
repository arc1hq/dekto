use super::*;
use dekto_core::{Edges, Finite, Kind, MarginEdge, Op};
use serde_json::json;

#[test]
fn auto_margin_edges_decode_beside_points_in_styles_and_overlays() -> TestResult {
    let outputs = evaluate(
        "__dekto.acknowledge({version:__dekto.startup.version});__dekto.commit({version:__dekto.startup.version,ops:[{op:'create',id:65536,kind:{view:{style:{margin:['auto',0,-1.5,'auto']},hover_style:{margin:[4,'auto',0,16777216]}}}},{op:'create',id:65537,kind:{text:{style:{margin:['auto','auto','auto','auto']}}}}]});",
    )?;
    let decoded = outputs
        .iter()
        .find_map(|output| match output {
            Output::Batch(batch) => Some(batch),
            _ => None,
        })
        .ok_or("missing decoded batch")?;
    let points = |value: f64| -> Result<MarginEdge, Box<dyn StdError>> {
        Ok(MarginEdge::Points(Finite::new(value)?))
    };
    let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = decoded.ops.first()
    else {
        return Err("expected view create".into());
    };
    assert_eq!(
        props.style.margin,
        Some(Edges::from([
            MarginEdge::Auto,
            points(0.0)?,
            points(-1.5)?,
            MarginEdge::Auto,
        ]))
    );
    let hover = props.hover_style.style().ok_or("missing hover style")?;
    assert_eq!(
        hover.margin,
        Some(Edges::from([
            points(4.0)?,
            MarginEdge::Auto,
            points(0.0)?,
            points(16_777_216.0)?,
        ]))
    );
    let Some(Op::Create {
        kind: Kind::Text(text),
        ..
    }) = decoded.ops.get(1)
    else {
        return Err("expected text create".into());
    };
    assert_eq!(text.style.margin, Some(Edges::from([MarginEdge::Auto; 4])));
    // The decoder and core serde agree on the wire form.
    let encoded = serde_json::to_value(decoded)?;
    for (pointer, expected) in [
        (
            "/ops/0/kind/view/style/margin",
            json!(["auto", 0.0, -1.5, "auto"]),
        ),
        (
            "/ops/0/kind/view/hover_style/margin",
            json!([4.0, "auto", 0.0, 16_777_216.0]),
        ),
        (
            "/ops/1/kind/text/style/margin",
            json!(["auto", "auto", "auto", "auto"]),
        ),
    ] {
        assert_eq!(
            encoded.pointer(pointer).ok_or(pointer)?,
            &expected,
            "{pointer}"
        );
    }
    Ok(())
}

#[test]
fn a_margin_edge_that_is_neither_points_nor_auto_is_a_decode_error_naming_its_path() -> TestResult {
    let long = "a".repeat(64);
    let create = |margin: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{margin:{margin}}}}}}}}}]}}"
        )
    };
    let mut cases = Vec::new();
    for edge in ["'Auto'", "'50%'", "''", "'auto '"] {
        cases.push((
            create(&format!("[0,0,{edge},0]")),
            "ops[0].kind.view.style.margin[2]: unknown variant".to_owned(),
        ));
    }
    for edge in ["{percent:5}", "{points:5}", "true", "null", "[0]"] {
        cases.push((
            create(&format!("[{edge},0,0,0]")),
            "ops[0].kind.view.style.margin[0]: expected number".to_owned(),
        ));
    }
    for edge in [
        "16777218",
        "-16777218",
        "NaN",
        "Infinity",
        &format!("'{long}'"),
    ] {
        cases.push((
            create(&format!("[0,{edge},0,0]")),
            "ops[0].kind.view.style.margin[1]:".to_owned(),
        ));
    }
    for margin in ["['auto',0,0]", "['auto',0,0,0,0]", "'auto'", "null"] {
        cases.push((create(margin), "ops[0].kind.view.style.margin:".to_owned()));
    }
    cases.push((
        "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{hover_style:{set:{margin:[0,0,0,'AUTO']}}}}]}".to_owned(),
        "ops[0].props.hover_style.set.margin[3]: unknown variant".to_owned(),
    ));
    for (expression, message) in cases {
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});try{{__dekto.commit({expression})}}catch(e){{console.log(e.message)}}"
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
