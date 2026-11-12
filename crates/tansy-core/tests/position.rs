//! Protocol v22 `position` and `inset`: value constraints, serde, overlay merge and
//! layout classification.
#![cfg(feature = "serde")]
// Invalid test setup should fail at its construction site.
#![allow(clippy::unwrap_used)]
use serde_json::json;
use tansy_core::{
    Batch, Edges, Finite, MAX_MAGNITUDE, NodeId, PROTOCOL_VERSION, Position, SignedLength, Style,
    Tree, ValueError,
};

fn points(value: f64) -> SignedLength {
    SignedLength::Points(Finite::new(value).unwrap())
}

fn percent(value: f64) -> SignedLength {
    SignedLength::Percent(Finite::new(value).unwrap())
}

fn style(value: serde_json::Value) -> Result<Style, serde_json::Error> {
    serde_json::from_value(value)
}

#[test]
fn signed_lengths_accept_negative_values_up_to_the_magnitude_bound() {
    let decoded = style(json!({
        "position": "absolute",
        "inset": ["auto", {"points": -16_777_216.0}, {"percent": 16_777_216.0}, {"percent": -0.5}],
    }))
    .unwrap();
    assert_eq!(decoded.position, Some(Position::Absolute));
    assert_eq!(
        decoded.inset,
        Some(Edges {
            top: SignedLength::Auto,
            right: points(-MAX_MAGNITUDE),
            bottom: percent(MAX_MAGNITUDE),
            left: percent(-0.5),
        })
    );
    assert_eq!(
        serde_json::to_value(&decoded).unwrap(),
        json!({
            "position": "absolute",
            "inset": ["auto", {"points": -16_777_216.0}, {"percent": 16_777_216.0}, {"percent": -0.5}],
        })
    );
    assert_eq!(
        style(json!({"position": "relative"})).unwrap().position,
        Some(Position::Relative)
    );
}

#[test]
fn signed_lengths_reject_non_finite_and_out_of_range_values() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(
            Finite::new(value),
            Err(ValueError::NonFinite { .. })
        ));
    }
    for value in [16_777_217.0, -16_777_217.0] {
        assert!(matches!(
            Finite::new(value),
            Err(ValueError::Magnitude { .. })
        ));
        for unit in ["points", "percent"] {
            let error = style(json!({"inset": [{unit: value}, "auto", "auto", "auto"]}))
                .unwrap_err()
                .to_string();
            assert!(error.contains("inset"), "{error}");
            assert!(error.contains("16777216"), "{error}");
        }
    }
    // serde_json refuses non-finite literals, so overflowing text is the wire's only route.
    assert!(
        serde_json::from_str::<Style>(r#"{"inset":[{"points":1e999},"auto","auto","auto"]}"#)
            .is_err()
    );
}

#[test]
fn wrong_inset_and_position_shapes_fail_decode() {
    for value in [
        json!({"inset": ["auto", "auto", "auto"]}),
        json!({"inset": ["auto", "auto", "auto", "auto", "auto"]}),
        json!({"inset": null}),
        json!({"inset": "auto"}),
        json!({"inset": [null, "auto", "auto", "auto"]}),
        json!({"inset": [0, "auto", "auto", "auto"]}),
        json!({"inset": [{}, "auto", "auto", "auto"]}),
        json!({"inset": [{"points": 1, "percent": 1}, "auto", "auto", "auto"]}),
        json!({"inset": [{"pixels": 1}, "auto", "auto", "auto"]}),
        json!({"inset": ["Auto", "auto", "auto", "auto"]}),
        json!({"position": null}),
        json!({"position": "fixed"}),
        json!({"position": "Absolute"}),
        json!({"position": 1}),
    ] {
        assert!(style(value.clone()).is_err(), "{value}");
    }
}

#[test]
fn position_and_inset_are_layout_fields_that_overlays_replace_whole() {
    let base = style(json!({"inset": [{"points": 1.0}, {"points": 2.0}, "auto", "auto"]})).unwrap();
    let moved =
        style(json!({"inset": [{"points": 1.0}, {"points": 3.0}, "auto", "auto"]})).unwrap();
    let absolute = style(json!({"position": "absolute"})).unwrap();
    assert!(!base.same_layout(&moved));
    assert!(!absolute.same_layout(&Style::default()));
    // Unset differs from set to the default, as for every other field.
    assert!(
        !style(json!({"position": "relative"}))
            .unwrap()
            .same_layout(&Style::default())
    );
    let mut effective = base.clone();
    effective.overlay(&absolute);
    assert_eq!(effective.inset, base.inset);
    assert_eq!(effective.position, Some(Position::Absolute));
    effective.overlay(&moved);
    assert_eq!(effective.inset, moved.inset);
    assert!(!absolute.is_empty());
}

#[test]
fn position_and_inset_patches_flag_layout_style() {
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0).unwrap()).unwrap();
    let batch: Batch = serde_json::from_value(json!({"version": PROTOCOL_VERSION, "ops": [
        {"op": "create", "id": 65536, "kind": {"view": {}}},
        {"op": "append", "parent": 0, "child": 65536},
    ]}))
    .unwrap();
    tree.apply(batch).unwrap();
    for (field, value) in [
        ("style", json!({"position": "absolute"})),
        (
            "style",
            json!({"position": "absolute", "inset": [{"points": -4.0}, "auto", "auto", "auto"]}),
        ),
        (
            "hover_style",
            json!({"inset": [{"percent": 10.0}, "auto", "auto", "auto"]}),
        ),
        ("pressed_style", json!({"position": "relative"})),
    ] {
        let batch: Batch = serde_json::from_value(json!({"version": PROTOCOL_VERSION, "ops": [
            {"op": "patch", "id": 65536, "props": {field: {"set": value}}},
        ]}))
        .unwrap();
        let changes = tree.apply(batch).unwrap();
        assert_eq!(changes.live.len(), 1);
        assert!(
            changes.live.iter().all(|change| change.layout_style),
            "{field}: {value}"
        );
    }
}
