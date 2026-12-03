use super::*;
use dekto_core::{BorderStyle, Corners, Edges, Kind, NonNegative, Op};
use text_emphasis::decoded;

fn points(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap()
}

#[test]
fn border_tuples_and_styles_decode_on_every_decorated_kind_and_overlay() -> TestResult {
    let batch = decoded(
        "{op:'create',id:65536,kind:{view:{style:{border_width:[0,0,2,0],border_radius:[8,8,0,0],border_style:'dashed'},hover_style:{border_width:[1,1,2,1]}}}},\
         {op:'create',id:65537,kind:{text_input:{style:{border_width:[0,0,1,0],border_style:'solid'}}}},\
         {op:'create',id:65538,kind:{image:{source:{request:1,value:{bundle:'a.png'}},style:{border_width:[1,2,3,4],border_radius:[4,3,2,1]}}}},\
         {op:'patch',id:65536,props:{focus_style:{set:{border_radius:[0,6,0,6]}}}}",
    )?;
    let Some(Op::Create {
        kind: Kind::View(view),
        ..
    }) = batch.ops.first()
    else {
        return Err("expected view create".into());
    };
    let zero = NonNegative::ZERO;
    assert_eq!(
        view.style.border_width,
        Some(Edges::from([zero, zero, points(2.0), zero]))
    );
    assert_eq!(
        view.style.border_radius,
        Some(Corners {
            top_left: points(8.0),
            top_right: points(8.0),
            bottom_right: zero,
            bottom_left: zero,
        })
    );
    assert_eq!(view.style.border_style, Some(BorderStyle::Dashed));
    assert_eq!(
        view.hover_style
            .style()
            .and_then(|style| style.border_width),
        Some(Edges::from([
            points(1.0),
            points(1.0),
            points(2.0),
            points(1.0)
        ]))
    );
    let Some(Op::Create {
        kind: Kind::TextInput(input),
        ..
    }) = batch.ops.get(1)
    else {
        return Err("expected text input create".into());
    };
    assert_eq!(
        input.props.style.border_width,
        Some(Edges::from([zero, zero, points(1.0), zero]))
    );
    assert_eq!(input.props.style.border_style, Some(BorderStyle::Solid));
    let encoded = serde_json::to_value(&batch)?;
    for (pointer, expected) in [
        (
            "/ops/2/kind/image/style/border_width",
            serde_json::json!([1.0, 2.0, 3.0, 4.0]),
        ),
        (
            "/ops/2/kind/image/style/border_radius",
            serde_json::json!([4.0, 3.0, 2.0, 1.0]),
        ),
        (
            "/ops/3/props/focus_style/set/border_radius",
            serde_json::json!([0.0, 6.0, 0.0, 6.0]),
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
fn a_bare_number_is_every_side_and_keeps_its_bytes() -> TestResult {
    let batch =
        decoded("{op:'create',id:65536,kind:{view:{style:{border_width:1,border_radius:6}}}}")?;
    let Some(Op::Create {
        kind: Kind::View(view),
        ..
    }) = batch.ops.first()
    else {
        return Err("expected view create".into());
    };
    assert_eq!(view.style.border_width, Some(Edges::all(points(1.0))));
    assert_eq!(view.style.border_radius, Some(Corners::all(points(6.0))));
    let encoded = serde_json::to_value(&batch)?;
    assert_eq!(
        encoded.pointer("/ops/0/kind/view/style"),
        Some(&serde_json::json!({ "border_width": 1.0, "border_radius": 6.0 }))
    );
    Ok(())
}

#[test]
fn a_hostile_border_value_is_a_decode_error_naming_its_path() -> TestResult {
    // Each case: the field, its value, and what its error says after the field's path.
    for (field, value, error) in [
        (
            "border_width",
            "[1,2,3]",
            ": expected four tuple entries, got 3",
        ),
        ("border_width", "[1,2,3,4,5]", ":"),
        ("border_width", "[]", ": expected four tuple entries, got 0"),
        ("border_width", "[0,-1,0,0]", "[1]:"),
        ("border_width", "[0,0,NaN,0]", "[2]:"),
        ("border_width", "[0,0,0,1e300]", "[3]:"),
        ("border_width", "[0,0,0,'1']", "[3]: expected number"),
        ("border_width", "-1", ":"),
        ("border_width", "Infinity", ":"),
        ("border_width", "{length:4}", ": expected number"),
        ("border_width", "'1'", ": expected number"),
        ("border_width", "null", ": expected number"),
        (
            "border_radius",
            "[8,8,0]",
            ": expected four tuple entries, got 3",
        ),
        ("border_radius", "[0,0,0,-0.5]", "[3]:"),
        ("border_radius", "[[1],0,0,0]", "[0]: expected number"),
        ("border_style", "'dotted'", ": unknown variant"),
        ("border_style", "'Dashed'", ": unknown variant"),
        ("border_style", "null", ": expected string"),
        ("border_style", "1", ": expected string"),
    ] {
        let expression = format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{{field}:{value}}}}}}}}}]}}"
        );
        let message = format!("ops[0].kind.view.style.{field}{error}");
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
