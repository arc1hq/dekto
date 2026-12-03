use super::*;
use dekto_core::{Kind, MAX_ASPECT_RATIO, MIN_ASPECT_RATIO, Op};

#[test]
fn aspect_ratios_decode_in_styles_and_overlays_without_loss() -> TestResult {
    for ratio in [MIN_ASPECT_RATIO, 16.0 / 9.0, 1.0, MAX_ASPECT_RATIO] {
        let style = format!("{{aspect_ratio:{ratio:e}}}");
        let outputs = evaluate(&format!(
            "__dekto.acknowledge({{version:__dekto.startup.version}});__dekto.commit({{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{style},pressed_style:{style}}}}}}},{{op:'create',id:65537,kind:{{text:{{style:{style}}}}}}}]}});"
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
        let bits =
            |value: Option<dekto_core::AspectRatio>| value.map(|ratio| ratio.get().to_bits());
        assert_eq!(bits(props.style.aspect_ratio), Some(ratio.to_bits()));
        let pressed = props.pressed_style.style().ok_or("missing pressed style")?;
        assert_eq!(bits(pressed.aspect_ratio), Some(ratio.to_bits()));
        let Some(Op::Create {
            kind: Kind::Text(text),
            ..
        }) = decoded.ops.get(1)
        else {
            return Err("expected text create".into());
        };
        assert_eq!(bits(text.style.aspect_ratio), Some(ratio.to_bits()));
        let encoded = serde_json::to_value(decoded)?;
        for pointer in [
            "/ops/0/kind/view/style/aspect_ratio",
            "/ops/0/kind/view/pressed_style/aspect_ratio",
            "/ops/1/kind/text/style/aspect_ratio",
        ] {
            assert_eq!(
                encoded.pointer(pointer).ok_or(pointer)?.as_f64(),
                Some(ratio),
                "{pointer}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_aspect_ratio_that_is_not_a_bounded_positive_number_is_a_decode_error_naming_its_path()
-> TestResult {
    let create = |value: &str| {
        format!(
            "{{version:__dekto.startup.version,ops:[{{op:'create',id:65536,kind:{{view:{{style:{{aspect_ratio:{value}}}}}}}}}]}}"
        )
    };
    let field = "ops[0].kind.view.style.aspect_ratio:";
    for (expression, message) in [
        (create("0"), format!("{field} 0 must be in")),
        (create("-0"), format!("{field} -0 must be in")),
        (create("-1.5"), format!("{field} -1.5 must be in")),
        (create("2**-25"), format!("{field} 0.000000029802322387695313 must be in")),
        (create("2**24+2"), format!("{field} magnitude of 16777218 exceeds")),
        (create("NaN"), format!("{field} NaN must be finite")),
        (create("Infinity"), format!("{field} inf must be finite")),
        (create("null"), format!("{field} expected number")),
        (create("'16 / 9'"), format!("{field} expected number")),
        (
            "{version:__dekto.startup.version,ops:[{op:'patch',id:65536,props:{focus_style:{set:{aspect_ratio:0}}}}]}".to_owned(),
            "ops[0].props.focus_style.set.aspect_ratio: 0 must be in".to_owned(),
        ),
    ] {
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
