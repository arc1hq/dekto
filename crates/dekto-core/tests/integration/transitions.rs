//! Transition wire constraints, effective overlays and storage layout.
use dekto_core::{NodeChange, Op, Props, PropsPatch, Style, TransitionDuration, TransitionEasing};

#[test]
fn duration_boundaries_and_defaults() {
    assert_eq!(TransitionDuration::default().get(), 0);
    assert_eq!(TransitionEasing::default(), TransitionEasing::EaseInOut);
    for (value, milliseconds) in [(0.0, 0), (10000.0, 10000)] {
        assert_eq!(TransitionDuration::new(value).unwrap().get(), milliseconds);
    }
    for value in [
        -1.0,
        1.5,
        10001.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(TransitionDuration::new(value).is_err());
    }
    let style: Style = serde_json::from_str("{}").unwrap();
    assert_eq!(style.transition_duration.unwrap_or_default().get(), 0);
    assert_eq!(
        style.transition_easing.unwrap_or_default(),
        TransitionEasing::EaseInOut
    );
    for value in [
        "NaN", "Infinity", "1e999", "null", "true", "\"100\"", "-1", "1.5", "10001",
    ] {
        let error = serde_json::from_str::<Style>(&format!("{{\"transition_duration\":{value}}}"));
        assert!(error.is_err(), "{value}");
    }
}

#[test]
fn overlays_override_only_the_effective_transition_and_do_not_change_target_layout() {
    let base: Style =
        serde_json::from_str(r#"{"transition_duration":150,"transition_easing":"ease_in"}"#)
            .unwrap();
    let duration_only: Style = serde_json::from_str(r#"{"transition_duration":0}"#).unwrap();
    let easing_only: Style = serde_json::from_str(r#"{"transition_easing":"ease_out"}"#).unwrap();
    let mut effective = base.clone();
    effective.overlay(&duration_only);
    assert_eq!(effective.transition_duration.unwrap().get(), 0);
    assert_eq!(effective.transition_easing, base.transition_easing);
    effective.overlay(&easing_only);
    assert_eq!(effective.transition_easing, Some(TransitionEasing::EaseOut));
    assert_eq!(base.transition_duration.unwrap().get(), 150);
    assert_eq!(base.transition_easing, Some(TransitionEasing::EaseIn));
    assert!(base.same_layout(&effective));
    assert!(!duration_only.is_empty());
    assert!(!easing_only.is_empty());
}

#[test]
fn compact_transition_storage_preserves_protocol_sizes() {
    assert_eq!(size_of::<Option<TransitionDuration>>(), 2);
    assert_eq!(size_of::<Option<TransitionEasing>>(), 1);
    // Protocol v22's `position` fits in padding; the four signed inset lengths add 64.
    // Style is out of line, so Props, PropsPatch and Op do not grow with it. Protocol
    // v56's `aspect_ratio`, an optional f64 that round-trips the wire number, adds 16.
    // v57's `row_gap` and `column_gap` add 16 each; `align_content`, one byte, fits in
    // existing padding. v60's margin edges, each points or auto, are tagged f64s: the
    // margin grows from 40 to 64. v61's `font_style` and `text_decoration_line`, a byte
    // each, and `text_decoration_color`, five, need seven bytes: the struct grows by 8.
    // v62's `font_numeric_spacing`, one byte, fits in the eighth. v63's per-side
    // `border_width` and per-corner `border_radius` hold four f64s each: each optional
    // field grows from 16 to 40, and `border_style`, one byte, fits in padding. v64's
    // `shadow`, a colour and three f64s with no niche for its tag, adds 40, as padding
    // does; it stays inline because Style itself is out of line (`StyleStorage`).
    // v67's `font_family` holds a declared family's 32-byte name inline, so styles copy
    // it without allocating: the field grows from 1 byte to 34 and the struct by 32.
    // HUE-1's `ColorValue` holds a light and a dark colour: the four style colours grow
    // from 5 bytes to 9 each, and the struct by 16.
    assert_eq!(size_of::<Option<dekto_core::ColorValue>>(), 9);
    assert_eq!(size_of::<Style>(), 632);
    // Protocol v20's out-of-line layer adds one pointer to Props and PropsPatch.
    assert_eq!(size_of::<Props>(), 64);
    assert_eq!(size_of::<PropsPatch>(), 120);
    assert_eq!(size_of::<Op>(), 128);
    assert_eq!(size_of::<NodeChange>(), 32);
    println!(
        "Style={} Props={} Op={} NodeChange={}",
        size_of::<Style>(),
        size_of::<Props>(),
        size_of::<Op>(),
        size_of::<NodeChange>()
    );
}

#[test]
fn transition_only_patches_never_flag_layout_or_list_measurement_invalidation() {
    use dekto_core::{Batch, NodeId, Tree};
    let mut tree = Tree::new();
    tree.add_root(NodeId::new(0).unwrap()).unwrap();
    let batch: Batch = serde_json::from_value(serde_json::json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[{"op":"create","id":65536,"kind":{"view":{}}},{"op":"append","parent":0,"child":65536}]})).unwrap();
    tree.apply(batch).unwrap();
    for field in ["style", "hover_style", "focus_style", "pressed_style"] {
        let batch: Batch = serde_json::from_value(serde_json::json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[{"op":"patch","id":65536,"props":{field:{"set":{"transition_duration":150,"transition_easing":"ease_out"}}}}]})).unwrap();
        let changes = tree.apply(batch).unwrap();
        assert_eq!(changes.live.len(), 1);
        assert!(changes.live.iter().all(|change| !change.layout_style));
    }
}
