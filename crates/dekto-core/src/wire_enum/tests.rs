use super::WireEnum;
use crate::{AccessibilityRole, AlertLevel, Direction, MenuBarError, MenuRole, Resource};
use std::fmt::Debug;

/// The `WireEnum` guarantees for `T`: every spelling names a variant that spells itself
/// back, and near misses (case, surrounding space, a prefix, the empty string) name none.
fn round_trips<T: WireEnum + PartialEq + Debug>() {
    assert!(!T::SPELLINGS.is_empty());
    for &spelling in T::SPELLINGS {
        let variant = T::from_wire(spelling).unwrap();
        assert_eq!(variant.as_wire(), spelling);
        assert_eq!(T::from_wire(&spelling.to_uppercase()), None, "{spelling}");
        assert_eq!(T::from_wire(&format!(" {spelling}")), None, "{spelling}");
        assert_eq!(T::from_wire(&format!("{spelling}\0")), None, "{spelling}");
        let shorter = &spelling[..spelling.len() - 1];
        if !T::SPELLINGS.contains(&shorter) {
            assert_eq!(T::from_wire(shorter), None, "{spelling}");
        }
    }
    assert_eq!(T::from_wire(""), None);
}

#[test]
fn spellings_and_variants_are_inverse() {
    // One enum per spelling form: snake case, camel case, run-together lowercase, and
    // the two whose Display writes the spelling.
    round_trips::<Direction>();
    round_trips::<MenuRole>();
    round_trips::<AccessibilityRole>();
    round_trips::<Resource>();
    round_trips::<MenuBarError>();
    round_trips::<AlertLevel>();
}

#[test]
fn spellings_follow_declaration_order() {
    assert_eq!(Direction::SPELLINGS, ["row", "column"]);
    assert_eq!(Direction::Column.as_wire(), "column");
    assert_eq!(
        MenuRole::from_wire("hideOthers"),
        Some(MenuRole::HideOthers)
    );
    assert_eq!(AccessibilityRole::CheckBox.as_wire(), "checkbox");
}

#[test]
fn display_writes_the_spelling() {
    for &spelling in Resource::SPELLINGS {
        assert_eq!(Resource::from_wire(spelling).unwrap().to_string(), spelling);
    }
    for &spelling in MenuBarError::SPELLINGS {
        assert_eq!(
            MenuBarError::from_wire(spelling).unwrap().to_string(),
            spelling
        );
    }
}

/// serde's derive reads the same table: each variant serializes as its spelling, each
/// spelling deserializes to its variant, and serde's unknown-variant error lists the
/// spellings in declaration order.
#[cfg(feature = "serde")]
fn serde_uses_the_table<T>()
where
    T: WireEnum + PartialEq + Debug + serde::Serialize + serde::de::DeserializeOwned,
{
    for &spelling in T::SPELLINGS {
        let variant = T::from_wire(spelling).unwrap();
        assert_eq!(serde_json::to_value(variant).unwrap(), spelling);
        assert_eq!(
            serde_json::from_value::<T>(spelling.into()).unwrap(),
            variant
        );
    }
    let expected = T::SPELLINGS
        .iter()
        .map(|spelling| format!("`{spelling}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let error = serde_json::from_value::<T>("?".into())
        .unwrap_err()
        .to_string();
    let listed = if T::SPELLINGS.len() == 2 {
        expected.replacen(", ", " or ", 1)
    } else {
        format!("one of {expected}")
    };
    assert_eq!(error, format!("unknown variant `?`, expected {listed}"));
}

#[cfg(feature = "serde")]
#[test]
fn serde_derive_reads_the_spellings() {
    serde_uses_the_table::<Direction>();
    serde_uses_the_table::<MenuRole>();
    serde_uses_the_table::<AccessibilityRole>();
    serde_uses_the_table::<Resource>();
    serde_uses_the_table::<MenuBarError>();
    serde_uses_the_table::<AlertLevel>();
}
