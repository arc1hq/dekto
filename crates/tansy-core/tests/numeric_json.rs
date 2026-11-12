//! Raw-JSON decoding of numeric accessibility values must round decimals exactly as
//! ECMAScript `JSON.parse` does, so the serde path accepts and retains what the live
//! `QuickJS` decoder (which reads already-parsed JS numbers) accepts and retains.
#![cfg(feature = "serde")]
// Tests intentionally panic when decoding unexpectedly fails.
#![allow(clippy::unwrap_used, clippy::panic)]

use tansy_core::Accessibility;

const MAX_SAFE: f64 = 9_007_199_254_740_991.0;

fn now(declaration: &str) -> f64 {
    let decoded = serde_json::from_str::<Accessibility>(declaration)
        .unwrap_or_else(|error| panic!("{declaration} rejected: {error}"));
    decoded
        .value
        .as_ref()
        .and_then(|value| value.now())
        .unwrap()
}

#[test]
fn decimal_rounding_to_the_safe_boundary_is_accepted() {
    // JSON.parse rounds 9007199254740991.2 down to Number.MAX_SAFE_INTEGER.
    let declaration = r#"{"value":{"now":9007199254740991.2,"min":0,"max":9007199254740991.2}}"#;
    let decoded = serde_json::from_str::<Accessibility>(declaration).unwrap();
    let value = decoded.value.as_ref().unwrap();
    assert_eq!(value.now(), Some(MAX_SAFE));
    assert_eq!(value.max(), Some(MAX_SAFE));
}

#[test]
fn decimal_near_the_safe_boundary_retains_the_correctly_rounded_value() {
    // JSON.parse gives 9007199254740991; an approximate parser yields 9007199254740990.
    let declaration = r#"{"value":{"now":9007199254740991.1,"min":0,"max":9007199254740991}}"#;
    assert_eq!(now(declaration).to_bits(), MAX_SAFE.to_bits());
}

#[test]
fn decimals_decode_to_the_correctly_rounded_double() {
    // `str::parse::<f64>` rounds correctly, as ECMAScript's Number parsing requires.
    for literal in [
        "0.1",
        "0.30000000000000004441",
        "1.00000000000000011102230246251565404236316680908203125",
        "123456789012345.678901",
        "4503599627370496.5",
        "-9007199254740990.9999",
        "2.2250738585072011e-308",
        "5e-324",
    ] {
        let declaration = format!(
            r#"{{"value":{{"now":{literal},"min":-9007199254740991,"max":9007199254740991}}}}"#
        );
        assert_eq!(
            now(&declaration).to_bits(),
            literal.parse::<f64>().unwrap().to_bits(),
            "{literal}"
        );
    }
}
