use serde_json::{Value, json};

use super::*;

fn valid() -> Value {
    json!({
        "format": 1,
        "current": 5,
        "previous": 4,
        "trial": { "sequence": 6, "launches": 1 },
        "highest": 9,
    })
}

fn decode(value: &Value) -> Result<State, StateError> {
    State::decode(&serde_json::to_vec(value).unwrap())
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<State, StateError> {
    let mut value = valid();
    edit(&mut value);
    decode(&value)
}

#[test]
fn decodes_every_field_of_a_valid_state() {
    assert_eq!(
        decode(&valid()).unwrap(),
        State {
            current: Some(5),
            previous: Some(4),
            trial: Some(Trial {
                sequence: 6,
                launches: 1
            }),
            highest: 9,
        }
    );
    let empty = json!({
        "format": 1, "current": null, "previous": null, "trial": null, "highest": 0,
    });
    assert_eq!(decode(&empty).unwrap(), State::EMPTY);
}

#[test]
fn encoding_round_trips_and_stays_within_the_cap() {
    let largest = State {
        current: Some(u64::MAX - 2),
        previous: Some(u64::MAX - 1),
        trial: Some(Trial {
            sequence: u64::MAX,
            launches: u32::MAX,
        }),
        highest: u64::MAX,
    };
    for state in [State::EMPTY, decode(&valid()).unwrap(), largest] {
        let bytes = state.encode();
        assert!(bytes.len() as u64 <= MAX_STATE_BYTES);
        assert_eq!(State::decode(&bytes).unwrap(), state);
    }
    assert_eq!(
        State::EMPTY.encode(),
        b"{\"format\":1,\"current\":null,\"previous\":null,\"trial\":null,\"highest\":0}\n"
    );
}

#[test]
fn rejects_bytes_that_are_not_one_json_object() {
    for bytes in [&b""[..], b"{", b"{} {}", b"\xff"] {
        assert!(matches!(State::decode(bytes), Err(StateError::Json(_))));
    }
    assert!(matches!(
        State::decode(b"[]"),
        Err(StateError::WrongType {
            field: StateField::Root,
            expected: Expected::Object
        })
    ));
}

#[test]
fn rejects_an_oversized_state_before_parsing_it() {
    let cap = usize::try_from(MAX_STATE_BYTES).unwrap();
    let mut bytes = serde_json::to_vec(&valid()).unwrap();
    bytes.resize(cap, b' ');
    assert!(State::decode(&bytes).is_ok());
    bytes.push(b' ');
    assert!(matches!(State::decode(&bytes), Err(StateError::TooLarge)));
}

#[test]
fn rejects_another_format_before_looking_at_other_keys() {
    let result = with(|value| {
        value["format"] = json!(2);
        value["future"] = json!(true);
    });
    assert!(matches!(
        result,
        Err(StateError::UnsupportedFormat { found: 2 })
    ));
    assert!(matches!(
        with(|value| value["format"] = json!("1")),
        Err(StateError::WrongType {
            field: StateField::Format,
            ..
        })
    ));
}

#[test]
fn rejects_unknown_and_duplicate_keys() {
    assert!(matches!(
        with(|value| value["extra"] = json!(null)),
        Err(StateError::UnknownKey {
            object: StateField::Root
        })
    ));
    assert!(matches!(
        with(|value| value["trial"]["extra"] = json!(0)),
        Err(StateError::UnknownKey {
            object: StateField::Trial
        })
    ));
    let duplicate_root =
        br#"{"format":1,"current":5,"current":5,"previous":4,"trial":null,"highest":9}"#;
    assert!(matches!(
        State::decode(duplicate_root),
        Err(StateError::DuplicateKey {
            object: StateField::Root
        })
    ));
    let duplicate_trial = br#"{"format":1,"current":5,"previous":4,"trial":{"sequence":6,"sequence":6,"launches":0},"highest":9}"#;
    assert!(matches!(
        State::decode(duplicate_trial),
        Err(StateError::DuplicateKey {
            object: StateField::Trial
        })
    ));
}

#[test]
fn rejects_each_missing_field() {
    for (key, field) in [
        ("format", StateField::Format),
        ("current", StateField::Current),
        ("previous", StateField::Previous),
        ("trial", StateField::Trial),
        ("highest", StateField::Highest),
    ] {
        let result = with(|value| {
            value.as_object_mut().unwrap().remove(key);
        });
        assert!(
            matches!(result, Err(StateError::Missing { field: found }) if found == field),
            "{key}: {result:?}"
        );
    }
    for (key, field) in [
        ("sequence", StateField::TrialSequence),
        ("launches", StateField::TrialLaunches),
    ] {
        let result = with(|value| {
            value["trial"].as_object_mut().unwrap().remove(key);
        });
        assert!(
            matches!(result, Err(StateError::Missing { field: found }) if found == field),
            "{key}: {result:?}"
        );
    }
}

#[test]
fn rejects_each_field_of_the_wrong_type() {
    type Edit = fn(&mut Value);
    let cases: [(Edit, StateField, Expected); 9] = [
        (
            |value| value["current"] = json!("5"),
            StateField::Current,
            Expected::UnsignedIntegerOrNull,
        ),
        (
            |value| value["current"] = json!(-1),
            StateField::Current,
            Expected::UnsignedIntegerOrNull,
        ),
        (
            |value| value["previous"] = json!(4.5),
            StateField::Previous,
            Expected::UnsignedIntegerOrNull,
        ),
        (
            |value| value["trial"] = json!(6),
            StateField::Trial,
            Expected::ObjectOrNull,
        ),
        (
            |value| value["trial"]["sequence"] = json!(null),
            StateField::TrialSequence,
            Expected::UnsignedInteger,
        ),
        (
            |value| value["trial"]["launches"] = json!(true),
            StateField::TrialLaunches,
            Expected::UnsignedInteger,
        ),
        (
            |value| value["highest"] = json!(null),
            StateField::Highest,
            Expected::UnsignedInteger,
        ),
        (
            |value| value["highest"] = json!(1e3),
            StateField::Highest,
            Expected::UnsignedInteger,
        ),
        (
            |value| value["format"] = json!(null),
            StateField::Format,
            Expected::UnsignedInteger,
        ),
    ];
    for (edit, field, expected) in cases {
        let result = with(edit);
        assert!(
            matches!(
                result,
                Err(StateError::WrongType { field: found, expected: kind })
                    if found == field && kind == expected
            ),
            "{field}: {result:?}"
        );
    }
}

#[test]
fn launches_must_fit_a_u32() {
    assert!(with(|value| value["trial"]["launches"] = json!(u32::MAX)).is_ok());
    assert!(matches!(
        with(|value| value["trial"]["launches"] = json!(u64::from(u32::MAX) + 1)),
        Err(StateError::OutOfRange {
            field: StateField::TrialLaunches
        })
    ));
}

#[test]
fn every_named_sequence_is_at_most_highest_and_named_once() {
    for (key, field) in [
        ("current", StateField::Current),
        ("previous", StateField::Previous),
    ] {
        let result = with(|value| value[key] = json!(10));
        assert!(
            matches!(result, Err(StateError::AboveHighest { field: found }) if found == field),
            "{key}: {result:?}"
        );
    }
    assert!(matches!(
        with(|value| value["trial"]["sequence"] = json!(10)),
        Err(StateError::AboveHighest {
            field: StateField::TrialSequence
        })
    ));
    assert!(with(|value| value["current"] = json!(9)).is_ok());
    assert!(matches!(
        with(|value| value["previous"] = json!(5)),
        Err(StateError::Repeated {
            field: StateField::Previous
        })
    ));
    assert!(matches!(
        with(|value| value["trial"]["sequence"] = json!(4)),
        Err(StateError::Repeated {
            field: StateField::TrialSequence
        })
    ));
}

#[test]
fn names_lists_current_previous_and_trial() {
    let state = decode(&valid()).unwrap();
    assert_eq!(state.named().collect::<Vec<_>>(), [5, 4, 6]);
    assert!(state.names(6));
    assert!(!state.names(9), "highest is a floor, not a package");
    assert_eq!(State::EMPTY.named().count(), 0);
}
