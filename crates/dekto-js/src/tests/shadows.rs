use super::*;
use dekto_core::{Color, Kind, Op, Shadow, ShadowBlur, ShadowOffset};
use text_emphasis::decoded;

fn shadow(color: [u8; 4], offset_x: f64, offset_y: f64, blur: f64) -> Shadow {
    Shadow {
        color: Color::from(color),
        offset_x: ShadowOffset::new(offset_x).unwrap(),
        offset_y: ShadowOffset::new(offset_y).unwrap(),
        blur: ShadowBlur::new(blur).unwrap(),
    }
}

#[test]
fn shadows_decode_on_every_kind_and_overlay_and_keep_their_bytes() -> TestResult {
    let batch = decoded(
        "{op:'create',id:65536,kind:{view:{style:{shadow:{color:[0,0,0,77],offset_x:0,offset_y:-3,blur:3}},hover_style:{shadow:{color:[0,0,0,0],offset_x:0,offset_y:0,blur:0}}}}},\
         {op:'create',id:65537,kind:{image:{source:{request:1,value:{bundle:'a.png'}},style:{shadow:{color:[255,0,0,255],offset_x:-1024,offset_y:1024,blur:256}}}}},\
         {op:'create',id:65538,kind:{text_input:{style:{shadow:{color:[1,2,3,4],offset_x:0.5,offset_y:0,blur:0}}}}},\
         {op:'patch',id:65536,props:{pressed_style:{set:{shadow:{color:[9,9,9,9],offset_x:2,offset_y:2,blur:8}}}}}",
    )?;
    let Some(Op::Create {
        kind: Kind::View(view),
        ..
    }) = batch.ops.first()
    else {
        return Err("expected view create".into());
    };
    assert_eq!(
        view.style.shadow,
        Some(shadow([0, 0, 0, 77], 0.0, -3.0, 3.0))
    );
    assert_eq!(
        view.hover_style.style().and_then(|style| style.shadow),
        Some(shadow([0, 0, 0, 0], 0.0, 0.0, 0.0)),
        "a transparent shadow is a value an overlay sends to remove its base's"
    );
    let Some(Op::Create {
        kind: Kind::TextInput(input),
        ..
    }) = batch.ops.get(2)
    else {
        return Err("expected text input create".into());
    };
    // JS refuses shadows on a TextInput; native takes the wire value like any style.
    assert_eq!(
        input.props.style.shadow,
        Some(shadow([1, 2, 3, 4], 0.5, 0.0, 0.0))
    );
    let encoded = serde_json::to_value(&batch)?;
    for (pointer, expected) in [
        (
            "/ops/0/kind/view/style/shadow",
            serde_json::json!({"color": [0, 0, 0, 77], "offset_x": 0.0, "offset_y": -3.0, "blur": 3.0}),
        ),
        (
            "/ops/1/kind/image/style/shadow",
            serde_json::json!({"color": [255, 0, 0, 255], "offset_x": -1024.0, "offset_y": 1024.0, "blur": 256.0}),
        ),
        (
            "/ops/3/props/pressed_style/set/shadow",
            serde_json::json!({"color": [9, 9, 9, 9], "offset_x": 2.0, "offset_y": 2.0, "blur": 8.0}),
        ),
    ] {
        assert_eq!(
            encoded.pointer(pointer).ok_or(pointer)?,
            &expected,
            "{pointer}"
        );
        let decoded: Shadow = serde_json::from_value(expected)?;
        assert_eq!(
            serde_json::to_value(decoded)?,
            *encoded.pointer(pointer).ok_or(pointer)?
        );
    }
    Ok(())
}

#[test]
fn a_hostile_shadow_is_a_decode_error_naming_its_path() -> TestResult {
    let valid = "color:[0,0,0,255],offset_x:0,offset_y:0,blur:0";
    // Each case: the shadow's value, and what its error says after `style.shadow`.
    let cases: Vec<(String, &str)> = vec![
        (
            "{color:[0,0,0,255],offset_x:NaN,offset_y:0,blur:0}".into(),
            ".offset_x:",
        ),
        (
            "{color:[0,0,0,255],offset_x:0,offset_y:Infinity,blur:0}".into(),
            ".offset_y:",
        ),
        (
            "{color:[0,0,0,255],offset_x:1024.5,offset_y:0,blur:0}".into(),
            ".offset_x:",
        ),
        (
            "{color:[0,0,0,255],offset_x:0,offset_y:-1025,blur:0}".into(),
            ".offset_y:",
        ),
        (
            "{color:[0,0,0,255],offset_x:1e300,offset_y:0,blur:0}".into(),
            ".offset_x:",
        ),
        (
            "{color:[0,0,0,255],offset_x:0,offset_y:0,blur:-1}".into(),
            ".blur:",
        ),
        (
            "{color:[0,0,0,255],offset_x:0,offset_y:0,blur:256.5}".into(),
            ".blur:",
        ),
        (
            "{color:[0,0,0,255],offset_x:0,offset_y:0,blur:-0.0001}".into(),
            ".blur:",
        ),
        (
            "{color:[0,0,0,255],offset_x:0,offset_y:0,blur:'3'}".into(),
            ".blur: expected number",
        ),
        (
            "{color:[0,0,0,255],offset_x:null,offset_y:0,blur:0}".into(),
            ".offset_x: expected number",
        ),
        (
            "{color:[0,0,0],offset_x:0,offset_y:0,blur:0}".into(),
            ".color: expected four tuple entries, got 3",
        ),
        (
            "{color:'#000',offset_x:0,offset_y:0,blur:0}".into(),
            ".color:",
        ),
        (
            "{color:[0,0,0,256],offset_x:0,offset_y:0,blur:0}".into(),
            ".color[3]:",
        ),
        ("{offset_x:0,offset_y:0,blur:0}".into(), ""),
        ("{color:[0,0,0,255],offset_y:0,blur:0}".into(), ""),
        ("{color:[0,0,0,255],offset_x:0,offset_y:0}".into(), ""),
        (format!("{{{valid},spread:1}}"), ""),
        (format!("{{{valid},inset:true}}"), ""),
        ("[0,0,0,0]".into(), ": expected object"),
        ("3".into(), ": expected object"),
        ("null".into(), ": expected object"),
        ("'0 2px 4px black'".into(), ": expected object"),
    ];
    for (value, error) in &cases {
        let expression = format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{shadow:{value}}}}}}}}}]}}"
        );
        let message = format!("ops[0].kind.view.style.shadow{error}");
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
