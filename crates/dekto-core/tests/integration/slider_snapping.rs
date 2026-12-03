//! Cross-language clamp/snap contract, shared with the JavaScript wrapper.

use dekto_core::SliderProps;
use serde::Deserialize;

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
        "../../../../fixtures/protocol/slider-snapping.json"
    ))?;
    for case in fixture.cases {
        let slider = SliderProps {
            min: case.min,
            max: case.max,
            step: case.step,
            ..SliderProps::default()
        };
        #[expect(
            clippy::float_cmp,
            reason = "exact equality is the wire echo contract, not an approximate match"
        )]
        {
            assert_eq!(slider.snap(case.value), case.expected, "{case:?}");
        }
    }
    Ok(())
}
