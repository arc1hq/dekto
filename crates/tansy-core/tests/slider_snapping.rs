//! Cross-language clamp/snap contract, shared with the JavaScript wrapper.
#![cfg(feature = "serde")]

use serde::Deserialize;
use tansy_core::SliderProps;

#[derive(Debug, Deserialize)]
struct SnapCase {
    min: f64,
    max: f64,
    step: f64,
    value: f64,
    expected: f64,
}

#[derive(Deserialize)]
struct SnappingFixture {
    cases: Vec<SnapCase>,
}

#[test]
fn shared_slider_snapping_fixture() -> Result<(), serde_json::Error> {
    let fixture: SnappingFixture = serde_json::from_str(include_str!(
        "../../../fixtures/protocol/slider-snapping.json"
    ))?;
    for case in fixture.cases {
        let slider = SliderProps {
            min: case.min,
            max: case.max,
            step: case.step,
            ..SliderProps::default()
        };
        // Exact equality is the wire echo contract, rather than an approximate match.
        #[allow(clippy::float_cmp)]
        {
            assert_eq!(slider.snap(case.value), case.expected, "{case:?}");
        }
    }
    Ok(())
}
