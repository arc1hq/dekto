use super::{number, object};
use crate::{
    Budget, Finite, MAX_KEY_BYTES, MAX_VALUE_ENTRIES, Map, MapError, NonFiniteNumber, Value,
    ValueKind,
};

#[test]
fn finite_refuses_nan_and_both_infinities() {
    for refused in [f64::NAN, -f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Finite::new(refused), Err(NonFiniteNumber), "{refused}");
        assert_eq!(Finite::try_from(refused), Err(NonFiniteNumber), "{refused}");
    }
}

#[test]
fn finite_accepts_every_finite_number() {
    for accepted in [
        0.0,
        1.5,
        -1.5,
        f64::MAX,
        f64::MIN,
        f64::MIN_POSITIVE,
        5e-324,
    ] {
        assert_eq!(
            Finite::new(accepted).unwrap().get().to_bits(),
            accepted.to_bits()
        );
    }
    assert_eq!(
        Finite::from(i32::MIN).get().to_bits(),
        f64::from(i32::MIN).to_bits()
    );
    assert_eq!(
        Finite::from(u32::MAX).get().to_bits(),
        f64::from(u32::MAX).to_bits()
    );
}

#[test]
fn finite_keeps_the_sign_of_negative_zero_and_equals_zero() {
    let negative_zero = Finite::new(-0.0).unwrap();
    assert!(negative_zero.get().is_sign_negative());
    assert_eq!(negative_zero.get().to_bits(), (-0.0_f64).to_bits());
    assert_eq!(negative_zero, Finite::new(0.0).unwrap());
}

#[test]
fn map_keeps_insertion_order() {
    let mut map = Map::new();
    for key in ["b", "a", "c"] {
        map.insert(key.to_owned(), Value::Null).unwrap();
    }
    assert_eq!(
        map.iter().map(|(key, _)| key).collect::<Vec<_>>(),
        ["b", "a", "c"]
    );
    assert_eq!(map.iter().len(), 3);
    let owned: Vec<String> = map.into_iter().map(|(key, _)| key).collect();
    assert_eq!(owned, ["b", "a", "c"]);
}

#[test]
fn map_refuses_a_duplicate_key_and_keeps_the_first_value() {
    let mut map = Map::new();
    map.insert("a".to_owned(), number(1.0)).unwrap();
    map.insert("b".to_owned(), number(2.0)).unwrap();
    assert_eq!(
        map.insert("a".to_owned(), number(3.0)),
        Err(MapError::DuplicateKey {
            key: "a".to_owned()
        })
    );
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("a"), Some(&number(1.0)));
    assert_eq!(
        map.iter().map(|(key, _)| key).collect::<Vec<_>>(),
        ["a", "b"]
    );
}

#[test]
fn map_key_bytes_at_the_limit_and_one_past() {
    let mut map = Map::new();
    map.insert("k".repeat(MAX_KEY_BYTES), Value::Null).unwrap();
    // Two bytes per character: the limit counts UTF-8 bytes, not characters.
    map.insert("é".repeat(MAX_KEY_BYTES / 2), Value::Null)
        .unwrap();
    assert_eq!(
        map.insert("j".repeat(MAX_KEY_BYTES + 1), Value::Null),
        Err(MapError::KeyTooLong {
            bytes: MAX_KEY_BYTES + 1
        })
    );
    assert_eq!(
        map.insert(format!("{}é", "j".repeat(MAX_KEY_BYTES - 1)), Value::Null),
        Err(MapError::KeyTooLong {
            bytes: MAX_KEY_BYTES + 1
        })
    );
    assert_eq!(map.len(), 2);
}

#[test]
fn map_accepts_the_empty_key() {
    let mut map = Map::new();
    map.insert(String::new(), Value::Bool(true)).unwrap();
    assert_eq!(map.get(""), Some(&Value::Bool(true)));
    assert_eq!(map.get("missing"), None);
}

#[test]
fn map_builds_the_entry_cap_in_members_and_still_finds_duplicates() {
    let mut map = Map::with_capacity(MAX_VALUE_ENTRIES);
    for index in 0..MAX_VALUE_ENTRIES {
        map.insert(format!("k{index}"), Value::Null).unwrap();
    }
    assert_eq!(map.len(), MAX_VALUE_ENTRIES);
    let middle = format!("k{}", MAX_VALUE_ENTRIES / 2);
    assert_eq!(
        map.insert(middle.clone(), Value::Null),
        Err(MapError::DuplicateKey { key: middle })
    );
    assert_eq!(
        map.get(&format!("k{}", MAX_VALUE_ENTRIES - 1)),
        Some(&Value::Null)
    );
    assert_eq!(map.iter().next().map(|(key, _)| key), Some("k0"));
    // The whole object is within a call's budget: one level, the entry cap exactly.
    Value::Object(map).check(&mut Budget::call()).unwrap();
}

#[test]
fn maps_are_equal_only_in_the_same_order() {
    let forward = object(&[("a", Value::Null), ("b", Value::Null)]);
    let backward = object(&[("b", Value::Null), ("a", Value::Null)]);
    assert_eq!(forward, object(&[("a", Value::Null), ("b", Value::Null)]));
    assert_ne!(forward, backward);
}

#[test]
fn map_debug_shows_members_in_order() {
    let map = object(&[("b", Value::Null), ("a", Value::Bool(false))]);
    assert_eq!(
        format!("{map:?}"),
        r#"Object({"b": Null, "a": Bool(false)})"#
    );
}

#[test]
fn value_kinds_read_as_nouns() {
    let cases = [
        (Value::Null, ValueKind::Null, "null"),
        (Value::Bool(true), ValueKind::Bool, "a boolean"),
        (number(1.0), ValueKind::Number, "a number"),
        (Value::String(String::new()), ValueKind::String, "a string"),
        (Value::Bytes(Vec::new()), ValueKind::Bytes, "bytes"),
        (Value::Array(Vec::new()), ValueKind::Array, "an array"),
        (Value::Object(Map::new()), ValueKind::Object, "an object"),
    ];
    for (value, kind, noun) in cases {
        assert_eq!(value.kind(), kind);
        assert_eq!(kind.to_string(), noun);
    }
}
