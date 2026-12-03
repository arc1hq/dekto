//! `fixtures/updates/sources.json`: update sources with the runner's verdict on each, as
//! `updates.source` decodes them. `packages/dekto-cli/src/config.test.ts` holds the CLI's
//! copy of these rules to the same verdicts, so `dekto package` never writes a source the
//! runner refuses and never refuses one it takes.

use serde_json::Value;

use super::*;

fn sources() -> Value {
    serde_json::from_str(include_str!("../../../../fixtures/updates/sources.json")).unwrap()
}

#[test]
fn every_accepted_source_decodes() {
    let sources = sources();
    let accepted = sources["accepted"].as_array().unwrap();
    assert!(!accepted.is_empty());
    for source in accepted {
        let source = source.as_str().unwrap();
        if let Err(error) = decode_source(source.to_owned()) {
            panic!("{source:?}: {error:?}");
        }
    }
}

#[test]
fn every_refused_source_is_refused_for_the_reason_the_fixture_states() {
    let sources = sources();
    let refused = sources["refused"].as_array().unwrap();
    assert!(!refused.is_empty());
    for case in refused {
        let source = case["source"].as_str().unwrap();
        let error = decode_source(source.to_owned()).expect_err(source);
        assert_eq!(
            format!("{error:?}"),
            case["runner"].as_str().unwrap(),
            "{source:?}"
        );
    }
}
