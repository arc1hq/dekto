// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use super::*;
use serde_json::json;

#[test]
fn defaults_and_arrows_only_fields_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let props: StepperProps = serde_json::from_value(json!({}))?;
    assert_eq!(props, StepperProps::default());
    let encoded = serde_json::to_value(&props)?;
    assert_eq!(encoded.get("min"), Some(&json!(0.0)));
    assert_eq!(encoded.get("max"), Some(&json!(59.0)));
    assert_eq!(encoded.get("step"), Some(&json!(1.0)));
    assert_eq!(encoded.get("wraps"), Some(&json!(true)));
    assert_eq!(encoded.get("autorepeat"), Some(&json!(true)));
    assert_eq!(encoded.get("focusable"), Some(&json!(true)));
    assert_eq!(encoded.get("disabled"), Some(&json!(false)));
    assert_eq!(encoded.get("value_change"), Some(&json!(false)));
    assert!(encoded.get("press").is_none());
    assert!(encoded.get("value").is_none());
    assert!(encoded.get("default_value").is_none());
    assert_eq!(serde_json::from_value::<StepperProps>(encoded)?, props);
    Ok(())
}

#[test]
fn step_is_strictly_positive_and_bounds_are_independent_at_decode() {
    for step in [0.0, -0.0, -1.0, 9_007_199_254_740_992.0] {
        assert!(serde_json::from_value::<StepperProps>(json!({"step":step})).is_err());
    }
    for step in [f64::from_bits(1), 0.1, 9_007_199_254_740_991.0] {
        assert!(serde_json::from_value::<StepperProps>(json!({"step":step})).is_ok());
    }
    for bounds in [json!({"min":2,"max":1}), json!({"min":1,"max":1})] {
        assert!(serde_json::from_value::<StepperProps>(bounds).is_ok());
    }
    for field in ["min", "max", "step", "value", "default_value"] {
        let source = format!("{{\"{field}\":1e400}}");
        assert!(serde_json::from_str::<StepperProps>(&source).is_err());
    }
}

#[test]
fn typed_stepper_reasons_round_trip_exactly() -> Result<(), Box<dyn std::error::Error>> {
    let id = crate::NodeId::new(65_536)?;
    for reason in [
        crate::Reason::StepperRange { id },
        crate::Reason::StepperMode { id },
        crate::Reason::StepperRevision { id },
    ] {
        let value = serde_json::to_value(&reason)?;
        assert_eq!(
            serde_json::from_value::<crate::Reason>(value.clone())?,
            reason
        );
        let mut extra = value;
        extra
            .as_object_mut()
            .ok_or("reason object")?
            .insert("extra".to_owned(), json!(true));
        assert!(serde_json::from_value::<crate::Reason>(extra).is_err());
    }
    Ok(())
}
