use super::{number, object, text};
use crate::{Arguments, Map, ModuleError, Value};

fn every_kind() -> Arguments {
    Arguments::new(vec![
        Value::String("secret".to_owned()),
        number(2.5),
        Value::Bool(true),
        Value::Bytes(vec![1, 2]),
        Value::Array(vec![Value::Null]),
        object(&[("k", Value::Null)]),
        Value::Null,
    ])
}

#[test]
fn accessors_return_their_type() {
    let arguments = every_kind();
    assert_eq!(arguments.len(), 7);
    assert!(!arguments.is_empty());
    assert_eq!(arguments.string(0).unwrap(), "secret");
    assert_eq!(arguments.number(1).unwrap().to_bits(), 2.5_f64.to_bits());
    assert!(arguments.bool(2).unwrap());
    assert_eq!(arguments.bytes(3).unwrap(), [1, 2]);
    assert_eq!(arguments.array(4).unwrap(), [Value::Null]);
    assert_eq!(arguments.object(5).unwrap().get("k"), Some(&Value::Null));
    assert_eq!(arguments.get(6), Some(&Value::Null));
    assert_eq!(arguments.get(7), None);
    assert_eq!(arguments.into_values().len(), 7);
}

#[test]
fn a_wrong_type_names_the_index_and_both_types_but_not_the_value() {
    let arguments = every_kind();
    let cases: [(ModuleError, &str); 7] = [
        (
            arguments.number(0).unwrap_err(),
            "argument 0: expected a number, found a string",
        ),
        (
            arguments.string(1).unwrap_err(),
            "argument 1: expected a string, found a number",
        ),
        (
            arguments.bytes(2).unwrap_err(),
            "argument 2: expected bytes, found a boolean",
        ),
        (
            arguments.array(3).unwrap_err(),
            "argument 3: expected an array, found bytes",
        ),
        (
            arguments.object(4).unwrap_err(),
            "argument 4: expected an object, found an array",
        ),
        (
            arguments.bool(5).unwrap_err(),
            "argument 5: expected a boolean, found an object",
        ),
        (
            arguments.string(6).unwrap_err(),
            "argument 6: expected a string, found null",
        ),
    ];
    for (error, message) in cases {
        assert_eq!(error.code(), "invalid_argument");
        assert_eq!(error.message(), message);
        assert!(!error.message().contains("secret"));
    }
}

#[test]
fn an_index_past_the_end_names_the_index_and_the_count() {
    let none = Arguments::default();
    assert!(none.is_empty());
    let error = none.string(0).unwrap_err();
    assert_eq!(error.code(), "invalid_argument");
    assert_eq!(
        error.message(),
        "argument 0: expected a string, but the call has 0 arguments"
    );
    let one = Arguments::new(vec![text(1)]);
    assert_eq!(
        one.object(1).unwrap_err().message(),
        "argument 1: expected an object, but the call has 1 argument"
    );
    let two = Arguments::new(vec![text(1), Value::Object(Map::new())]);
    assert_eq!(
        two.number(usize::MAX).unwrap_err().message(),
        format!(
            "argument {}: expected a number, but the call has 2 arguments",
            usize::MAX
        )
    );
}
