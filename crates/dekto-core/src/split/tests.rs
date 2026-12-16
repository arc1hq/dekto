use super::*;

#[cfg(feature = "serde")]
#[test]
fn empty_declarations_decode_to_defaults_and_serialize_every_field()
-> Result<(), Box<dyn std::error::Error>> {
    let split: Split = serde_json::from_str("{}")?;
    assert_eq!(split, Split::default());
    assert_eq!(
        serde_json::to_value(split)?,
        serde_json::json!({"direction":"row","thickness":1.0,"divider_color":[0,0,0,38,255,255,255,38],"split_change":false,"drag":"adjacent","divider_inset":0.0})
    );
    let pane: SplitPane = serde_json::from_str("{}")?;
    assert_eq!(pane, SplitPane::default());
    assert_eq!(
        serde_json::to_value(pane)?,
        serde_json::json!({"min":0.0,"priority":250,"collapsible":false,"default_collapsed":false})
    );
    Ok(())
}

#[cfg(feature = "serde")]
#[test]
fn drag_and_inset_decode_strictly() -> Result<(), Box<dyn std::error::Error>> {
    let split: Split = serde_json::from_str(r#"{"drag":"last","divider_inset":6}"#)?;
    assert_eq!(split.drag, DividerDrag::Last);
    assert_eq!(split.divider_inset, NonNegative::new(6.0)?);
    let adjacent: Split = serde_json::from_str(r#"{"drag":"adjacent"}"#)?;
    assert_eq!(adjacent, Split::default());
    assert_eq!(
        serde_json::to_value(split)?.get("drag"),
        Some(&serde_json::json!("last"))
    );
    let below_zero = ValueError::BelowMinimum {
        value: -1.0,
        minimum: 0.0,
    }
    .to_string();
    let too_large = ValueError::Magnitude {
        value: 16_777_217.0,
        bound: crate::MAX_MAGNITUDE,
    }
    .to_string();
    // serde_json's text decoder refuses a number or null where an enum goes before
    // the enum sees it, as "expected value".
    for (wire, expected) in [
        (r#"{"drag":"Last"}"#, "unknown variant `Last`"),
        (r#"{"drag":"neighbour"}"#, "unknown variant `neighbour`"),
        (r#"{"drag":1}"#, "expected value"),
        (r#"{"drag":null}"#, "expected value"),
        (r#"{"divider_inset":-1}"#, below_zero.as_str()),
        (r#"{"divider_inset":16777217}"#, too_large.as_str()),
        (
            r#"{"divider_inset":"6"}"#,
            r#"invalid type: string "6", expected f64"#,
        ),
        (
            r#"{"divider_inset":null}"#,
            "invalid type: null, expected f64",
        ),
        (r#"{"inset":6}"#, "unknown field `inset`"),
    ] {
        let error = serde_json::from_str::<Split>(wire).unwrap_err().to_string();
        assert!(error.starts_with(expected), "{wire}: {error}");
    }
    Ok(())
}

#[test]
fn scalar_bounds_are_inclusive() {
    for value in [64.0, 0.0] {
        assert_eq!(
            SplitThickness::new(value).map(SplitThickness::get),
            Ok(value)
        );
    }
    // NaN is out of range too; Debug text compares it equal to itself.
    for value in [64.0001, -0.5, f64::NAN] {
        let error = SplitThickness::new(value).unwrap_err();
        let expected = ValueError::OutOfRange {
            value,
            minimum: 0.0,
            maximum: MAX_SPLIT_THICKNESS,
        };
        assert_eq!(format!("{error:?}"), format!("{expected:?}"));
    }
    for value in [1, 999] {
        assert_eq!(SplitPriority::new(value).map(SplitPriority::get), Ok(value));
    }
    for value in [0, 1000] {
        assert_eq!(
            SplitPriority::new(value),
            Err(ValueError::OutOfRange {
                value: f64::from(value),
                minimum: f64::from(MIN_SPLIT_PRIORITY),
                maximum: f64::from(MAX_SPLIT_PRIORITY),
            })
        );
    }
}

#[test]
fn range_valid_requires_max_at_least_min() -> Result<(), ValueError> {
    let pane = |min, max: Option<f64>| -> Result<SplitPane, ValueError> {
        Ok(SplitPane {
            min: NonNegative::new(min)?,
            max: max.map(NonNegative::new).transpose()?,
            ..SplitPane::default()
        })
    };
    assert!(pane(10.0, None)?.range_valid());
    assert!(pane(10.0, Some(10.0))?.range_valid());
    assert!(!pane(10.0, Some(9.5))?.range_valid());
    Ok(())
}

#[test]
fn requests_need_a_field() -> Result<(), ValueError> {
    let id = NodeId::new(crate::FIRST_NODE_ID)?;
    assert_eq!(
        SplitPaneRequest::new(id, None, None),
        Err(ValueError::EmptySplitPaneRequest)
    );
    let collapse = SplitPaneRequest::new(id, None, Some(false))?;
    assert_eq!((collapse.size(), collapse.collapsed()), (None, Some(false)));
    let resize = SplitPaneRequest::new(id, Some(NonNegative::ZERO), None)?;
    assert_eq!(
        (resize.size(), resize.collapsed()),
        (Some(NonNegative::ZERO), None)
    );
    Ok(())
}

#[test]
fn change_counts_and_payload_are_bounded() -> Result<(), ValueError> {
    let pane = SplitPaneSnapshot {
        node: NodeId::new(crate::FIRST_NODE_ID)?,
        size: NonNegative::ZERO,
        collapsed: false,
    };
    assert_eq!(
        SplitChange::new(Box::default(), false),
        Err(ValueError::SplitPanes { count: 0 })
    );
    let full = SplitChange::new(vec![pane; MAX_SPLIT_PANES].into(), true)?;
    assert_eq!(full.payload_bytes(), MAX_SPLIT_PANES * 24);
    assert_eq!(
        SplitChange::new(vec![pane; MAX_SPLIT_PANES + 1].into(), true),
        Err(ValueError::SplitPanes {
            count: MAX_SPLIT_PANES + 1
        })
    );
    Ok(())
}

#[cfg(feature = "serde")]
#[test]
fn oversized_pane_arrays_fail_while_decoding() {
    let pane = serde_json::json!({"node":65537,"size":1.0,"collapsed":false});
    let change = |count| serde_json::json!({"panes": vec![pane.clone(); count], "active": false});
    let full = serde_json::from_value::<SplitChange>(change(MAX_SPLIT_PANES)).unwrap();
    assert_eq!(full.payload_bytes(), MAX_SPLIT_PANES * 24);
    let decode_error = |count| {
        serde_json::from_value::<SplitChange>(change(count))
            .unwrap_err()
            .to_string()
    };
    assert_eq!(decode_error(MAX_SPLIT_PANES + 1), "split pane cap");
    assert_eq!(
        decode_error(0),
        ValueError::SplitPanes { count: 0 }.to_string()
    );
}
