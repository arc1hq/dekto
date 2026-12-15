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

#[test]
fn a_colour_that_no_window_resolves_refuses_a_pair_and_a_name() -> TestResult {
    for (kind, props, path) in [
        (
            "view",
            "style:{shadow:{color:COLOR,offset_x:0,offset_y:0,blur:0}}",
            "view.style.shadow.color: ",
        ),
        ("view", "chevron:{color:COLOR}", "view.chevron.color: "),
        (
            "view",
            "split:{direction:'column',thickness:1,divider_color:COLOR}",
            "view.split.divider_color: ",
        ),
        ("slider", "track_color:COLOR", "slider.track_color: "),
        ("slider", "fill_color:COLOR", "slider.fill_color: "),
        ("slider", "thumb_color:COLOR", "slider.thumb_color: "),
    ] {
        let plain = props.replace("COLOR", "[1,2,3,4]");
        decoded_ops(&format!(
            "{{op:'create',id:65536,kind:{{{kind}:{{{plain}}}}}}}"
        ))?;
        assert_create_rejected(
            &format!("{kind}:{{"),
            &props.replace("COLOR", PAIR),
            &format!("ops[0].kind.{path}array entries budget exceeded"),
        )?;
        assert_create_rejected(
            &format!("{kind}:{{"),
            &props.replace("COLOR", "'accent'"),
            &format!("ops[0].kind.{path}expected array"),
        )?;
    }
    Ok(())
}
