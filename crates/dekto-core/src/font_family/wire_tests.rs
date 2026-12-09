// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use super::*;
use serde_json::json;

fn names(texts: &[&str]) -> Vec<FamilyName> {
    texts
        .iter()
        .map(|text| FamilyName::new(text).unwrap())
        .collect()
}

#[test]
fn a_family_name_round_trips_as_one_string() {
    let name: FamilyName = serde_json::from_value(json!("Inter_Display-2")).unwrap();
    assert_eq!(name.as_str(), "Inter_Display-2");
    assert_eq!(
        serde_json::to_value(name).unwrap(),
        json!("Inter_Display-2")
    );
}

#[test]
fn a_family_name_refuses_what_the_grammar_refuses() {
    for (value, reason) in [
        (json!(""), FamilyNameError::Empty.to_string()),
        (
            json!("A".repeat(MAX_FONT_FAMILY_BYTES + 1)),
            FamilyNameError::TooLong { bytes: 33 }.to_string(),
        ),
        (json!("1Inter"), FamilyNameError::FirstNotLetter.to_string()),
        (
            json!("Inter Display"),
            FamilyNameError::InvalidByte { index: 5 }.to_string(),
        ),
        (json!("System"), FamilyNameError::Reserved.to_string()),
        (json!("MONOSPACE"), FamilyNameError::Reserved.to_string()),
    ] {
        let error = serde_json::from_value::<FamilyName>(value.clone()).unwrap_err();
        assert_eq!(error.to_string(), reason, "{value}");
    }
    for value in [
        json!(null),
        json!(1),
        json!(["Inter"]),
        json!({"name": "Inter"}),
    ] {
        assert!(
            serde_json::from_value::<FamilyName>(value.clone()).is_err(),
            "{value}"
        );
    }
}

#[test]
fn the_longest_family_name_decodes() {
    let longest = "A".repeat(MAX_FONT_FAMILY_BYTES);
    let name: FamilyName = serde_json::from_value(json!(longest)).unwrap();
    assert_eq!(name.as_str(), longest);
}

#[test]
fn a_declared_set_round_trips_in_byte_order() {
    for texts in [&[][..], &["Inter"], &["B", "a"], &["Inter", "Lora", "lora"]] {
        let families: FontFamilies = serde_json::from_value(json!(texts)).unwrap();
        assert_eq!(families.as_slice(), names(texts).as_slice());
        assert_eq!(serde_json::to_value(&families).unwrap(), json!(texts));
    }
}

#[test]
fn a_declared_set_refuses_disorder_repeats_and_excess() {
    let excess: Vec<String> = (0..=MAX_FONT_FAMILIES)
        .map(|index| format!("Family{index:02}"))
        .collect();
    for (value, reason) in [
        (
            json!(["a", "B"]),
            FontFamiliesError::Unsorted {
                previous: names(&["a"])[0],
                next: names(&["B"])[0],
            }
            .to_string(),
        ),
        (
            json!(["Inter", "Inter"]),
            FontFamiliesError::Duplicate {
                name: names(&["Inter"])[0],
            }
            .to_string(),
        ),
        (
            json!(excess),
            FontFamiliesError::TooMany {
                count: MAX_FONT_FAMILIES + 1,
            }
            .to_string(),
        ),
        (
            json!(["Inter", "system"]),
            FamilyNameError::Reserved.to_string(),
        ),
    ] {
        let error = serde_json::from_value::<FontFamilies>(value.clone()).unwrap_err();
        assert_eq!(error.to_string(), reason, "{value}");
    }
    for value in [json!(null), json!("Inter"), json!({"0": "Inter"})] {
        assert!(
            serde_json::from_value::<FontFamilies>(value.clone()).is_err(),
            "{value}"
        );
    }
}
