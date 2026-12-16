use super::*;
use dekto_core::{Color, ColorValue, Kind, Op, SystemColor, WireEnum};

const PAIR: &str = "[255,244,206,255,74,61,18,255]";

fn pair() -> ColorValue {
    ColorValue::Pair {
        light: Color::from([255, 244, 206, 255]),
        dark: Color::from([74, 61, 18, 255]),
    }
}

/// The style fields that a window resolves (HUE-1).
const FIELDS: [&str; 4] = [
    "background",
    "border_color",
    "color",
    "text_decoration_color",
];

/// Asserts that `written` decodes to `expected` in each of [`FIELDS`], in a base style, an
/// overlay and a patch, and encodes to `wire` again.
fn assert_decodes(written: &str, expected: ColorValue, wire: &serde_json::Value) -> TestResult {
    for field in FIELDS {
        let batch = decoded_ops(&format!(
            "{{op:'create',id:65536,kind:{{text:{{style:{{{field}:{written}}},hover_style:{{{field}:{written}}}}}}}}},\
             {{op:'patch',id:65536,props:{{pressed_style:{{set:{{{field}:{written}}}}}}}}}"
        ))?;
        let Some(Op::Create {
            kind: Kind::Text(text),
            ..
        }) = batch.ops.first()
        else {
            return Err("expected text create".into());
        };
        let style = &text.style;
        let found = match field {
            "background" => style.background,
            "border_color" => style.border_color,
            "color" => style.color,
            _ => style.text_decoration_color,
        };
        assert_eq!(found, Some(expected), "{field}");
        let encoded = serde_json::to_value(&batch)?;
        for place in [
            "/ops/0/kind/text/style",
            "/ops/0/kind/text/hover_style",
            "/ops/1/props/pressed_style/set",
        ] {
            assert_eq!(
                encoded.pointer(&format!("{place}/{field}")),
                Some(wire),
                "{place}/{field}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_pair_decodes_in_each_style_colour_of_a_base_and_an_overlay() -> TestResult {
    let wire = serde_json::json!([255, 244, 206, 255, 74, 61, 18, 255]);
    assert_decodes(PAIR, pair(), &wire)
}

#[test]
fn every_system_colour_decodes_in_each_style_colour_by_its_name() -> TestResult {
    for spelling in SystemColor::SPELLINGS {
        let name = SystemColor::from_wire(spelling).ok_or("a declared name")?;
        assert_decodes(
            &format!("'{spelling}'"),
            ColorValue::System(name),
            &serde_json::json!(spelling),
        )?;
    }
    Ok(())
}

#[test]
fn a_malformed_style_colour_is_a_decode_error_naming_its_path() -> TestResult {
    for field in FIELDS {
        // Each case: the colour's value, and what its error says after the field.
        for (value, error) in [
            ("[]", ": expected four or eight tuple entries, got 0"),
            ("[1,2,3]", ": expected four or eight tuple entries, got 3"),
            (
                "[1,2,3,4,5]",
                ": expected four or eight tuple entries, got 5",
            ),
            (
                "[1,2,3,4,5,6,7]",
                ": expected four or eight tuple entries, got 7",
            ),
            ("[1,2,3,4,5,6,7,8,9]", ": array entries budget exceeded"),
            ("new Array(4294967295)", ": array entries budget exceeded"),
            ("[1,2,3,256]", "[3]: "),
            ("[1,2,3,4,5,6,7,256]", "[7]: "),
            ("[1,2,3,4,-1,6,7,8]", "[4]: "),
            ("[1,2,3,4,5,1.5,7,8]", "[5]: "),
            ("[1,2,3,4,5,6,NaN,8]", "[6]: "),
            ("[1,2,3,4,5,6,7,null]", "[7]: "),
            ("[1,2,3,4,,6,7,8]", "[4]: "),
            (
                "[[1,2,3,4],[5,6,7,8]]",
                ": expected four or eight tuple entries, got 2",
            ),
            ("'lable'", ": unknown variant"),
            ("'secondaryLabel'", ": unknown variant"),
            ("'label '", ": unknown variant"),
            ("''", ": unknown variant"),
            // As long as the decoder reads, and one byte longer.
            ("'a'.repeat(32)", ": unknown variant"),
            ("'a'.repeat(33)", ": string bytes budget exceeded"),
            ("['label']", ": expected four or eight tuple entries, got 1"),
            ("['label',2,3,4]", "[0]: "),
            ("null", ": expected array"),
            ("{light:[1,2,3,4],dark:[5,6,7,8]}", ": expected array"),
        ] {
            assert_create_rejected(
                "text:{",
                &format!("style:{{{field}:{value}}}"),
                &format!("ops[0].kind.text.style.{field}{error}"),
            )?;
        }
    }
    Ok(())
}

/// The colours a control declares outside its style: a kind, its props in a create, its
/// props in a patch, and where the colour is encoded in each.
const CONTROL_COLORS: [(&str, &str, &str, &str, &str); 6] = [
    (
        "view",
        "chevron:{color:COLOR}",
        "chevron:{set:{color:COLOR}}",
        "view/chevron/color",
        "chevron/set/color",
    ),
    (
        "view",
        "chevron:{color:[1,2,3,4],inactive_color:COLOR}",
        "chevron:{set:{color:[1,2,3,4],inactive_color:COLOR}}",
        "view/chevron/inactive_color",
        "chevron/set/inactive_color",
    ),
    (
        "view",
        "split:{direction:'column',thickness:1,divider_color:COLOR}",
        "split:{set:{direction:'column',thickness:1,divider_color:COLOR}}",
        "view/split/divider_color",
        "split/set/divider_color",
    ),
    (
        "slider",
        "track_color:COLOR",
        "track_color:{set:COLOR}",
        "slider/track_color",
        "track_color/set",
    ),
    (
        "slider",
        "fill_color:COLOR",
        "fill_color:{set:COLOR}",
        "slider/fill_color",
        "fill_color/set",
    ),
    (
        "slider",
        "thumb_color:COLOR",
        "thumb_color:{set:COLOR}",
        "slider/thumb_color",
        "thumb_color/set",
    ),
];

#[test]
fn a_control_colour_decodes_a_pair_and_a_name_in_a_create_and_in_a_patch() -> TestResult {
    for (kind, props, patch, created, patched) in CONTROL_COLORS {
        for (written, wire) in [
            ("[1,2,3,4]", serde_json::json!([1, 2, 3, 4])),
            (
                PAIR,
                serde_json::json!([255, 244, 206, 255, 74, 61, 18, 255]),
            ),
            ("'accent'", serde_json::json!("accent")),
        ] {
            let (props, patch) = (
                props.replace("COLOR", written),
                patch.replace("COLOR", written),
            );
            let encoded = serde_json::to_value(decoded_ops(&format!(
                "{{op:'create',id:65536,kind:{{{kind}:{{{props}}}}}}},\
                 {{op:'patch',id:65536,props:{{{patch}}}}}"
            ))?)?;
            for place in [
                format!("/ops/0/kind/{created}"),
                format!("/ops/1/props/{patched}"),
            ] {
                assert_eq!(encoded.pointer(&place), Some(&wire), "{place} of {written}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_shadow_colour_refuses_a_pair_and_a_name() -> TestResult {
    let shadow =
        |color: &str| format!("style:{{shadow:{{color:{color},offset_x:0,offset_y:0,blur:0}}}}");
    let path = "ops[0].kind.view.style.shadow.color: ";
    decoded_ops(&format!(
        "{{op:'create',id:65536,kind:{{view:{{{}}}}}}}",
        shadow("[1,2,3,4]")
    ))?;
    assert_create_rejected(
        "view:{",
        &shadow(PAIR),
        &format!("{path}array entries budget exceeded"),
    )?;
    assert_create_rejected(
        "view:{",
        &shadow("'accent'"),
        &format!("{path}expected array"),
    )
}
