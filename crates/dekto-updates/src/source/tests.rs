use serde_json::{Value, json};

use super::*;

fn decode(value: &Value) -> Result<Latest, LatestError> {
    Latest::decode(&serde_json::to_vec(value).unwrap())
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Latest, LatestError> {
    let mut value = json!({ "format": 1, "sequence": 12, "path": "12" });
    edit(&mut value);
    decode(&value)
}

fn path(text: &str) -> PackagePath {
    PackagePath::parse(text.to_owned()).unwrap()
}

#[test]
fn decodes_what_dekto_publish_writes_and_nested_paths() {
    // `latestText` in packages/dekto-cli/src/update-source.ts, byte for byte.
    assert_eq!(
        Latest::decode(b"{\"format\":1,\"sequence\":12,\"path\":\"12\"}\n").unwrap(),
        Latest {
            sequence: 12,
            path: path("12"),
        }
    );
    assert_eq!(
        with(|value| value["path"] = json!("releases/v12")).unwrap(),
        Latest {
            sequence: 12,
            path: path("releases/v12"),
        }
    );
    let edges = [1, MAX_LATEST_SEQUENCE];
    for sequence in edges {
        assert_eq!(
            with(|value| value["sequence"] = json!(sequence))
                .unwrap()
                .sequence,
            sequence
        );
    }
}

#[test]
fn the_format_is_checked_before_any_other_key() {
    let newer = json!({ "format": 2, "sequence": 12, "path": "12", "signature": "x" });
    assert!(matches!(
        decode(&newer),
        Err(LatestError::UnsupportedFormat { found: 2 })
    ));
    assert!(matches!(
        with(|value| value["format"] = json!("1")),
        Err(LatestError::WrongType {
            field: LatestField::Format,
            expected: Expected::UnsignedInteger,
        })
    ));
    assert!(matches!(
        decode(&json!({ "sequence": 12, "path": "12" })),
        Err(LatestError::Missing {
            field: LatestField::Format
        })
    ));
}

#[test]
fn every_key_is_required_once_and_no_other_is_allowed() {
    assert!(matches!(
        with(|value| value["extra"] = json!(true)),
        Err(LatestError::UnknownKey {
            object: LatestField::Root
        })
    ));
    for (key, field) in [
        ("sequence", LatestField::Sequence),
        ("path", LatestField::Path),
    ] {
        let missing = with(|value| {
            value.as_object_mut().unwrap().remove(key);
        });
        assert!(
            matches!(missing, Err(LatestError::Missing { field: found }) if found == field),
            "{key}: {missing:?}"
        );
    }
    // serde_json::Value would keep only the last; the tree keeps both.
    for duplicate in [
        &br#"{"format":1,"sequence":3,"sequence":12,"path":"12"}"#[..],
        br#"{"format":1,"sequence":12,"path":"12","path":"3"}"#,
        br#"{"format":1,"format":1,"sequence":12,"path":"12"}"#,
    ] {
        assert!(matches!(
            Latest::decode(duplicate),
            Err(LatestError::DuplicateKey {
                object: LatestField::Root
            })
        ));
    }
}

#[test]
fn each_value_must_have_its_type() {
    for root in [&b"[]"[..], b"12", b"\"12\"", b"null"] {
        assert!(matches!(
            Latest::decode(root),
            Err(LatestError::WrongType {
                field: LatestField::Root,
                expected: Expected::Object,
            })
        ));
    }
    for sequence in [json!("12"), json!(-1), json!(1.5), json!(1e3), json!(null)] {
        let decoded = with(|value| value["sequence"] = sequence.clone());
        assert!(
            matches!(
                decoded,
                Err(LatestError::WrongType {
                    field: LatestField::Sequence,
                    expected: Expected::UnsignedInteger,
                })
            ),
            "{sequence}: {decoded:?}"
        );
    }
    // A spelling serde_json reads as a float is not an integer, even when whole.
    assert!(matches!(
        Latest::decode(br#"{"format":1,"sequence":12.0,"path":"12"}"#),
        Err(LatestError::WrongType {
            field: LatestField::Sequence,
            ..
        })
    ));
    for path in [json!(12), json!(["12"]), json!(null)] {
        assert!(matches!(
            with(|value| value["path"] = path.clone()),
            Err(LatestError::WrongType {
                field: LatestField::Path,
                expected: Expected::String,
            })
        ));
    }
}

#[test]
fn the_sequence_is_one_dekto_publish_can_write() {
    for sequence in [0, MAX_LATEST_SEQUENCE + 1, u64::MAX] {
        assert!(matches!(
            with(|value| value["sequence"] = json!(sequence)),
            Err(LatestError::SequenceOutOfRange)
        ));
    }
}

#[test]
fn the_path_obeys_the_package_path_rule() {
    for (text, error) in [
        ("", PathError::Empty),
        ("/12", PathError::Absolute),
        ("a\\12", PathError::Backslash),
        ("a//12", PathError::EmptySegment),
        ("12/", PathError::EmptySegment),
        ("..", PathError::DotSegment),
        ("a/../12", PathError::DotSegment),
        ("1 2", PathError::InvalidCharacter),
        ("é", PathError::InvalidCharacter),
    ] {
        let decoded = with(|value| value["path"] = json!(text));
        assert!(
            matches!(decoded, Err(LatestError::Path(found)) if found == error),
            "{text:?}: {decoded:?}"
        );
    }
}

#[test]
fn the_file_is_one_bounded_json_document() {
    let exact = {
        let mut bytes = b"{\"format\":1,\"sequence\":12,\"path\":\"12\"}".to_vec();
        bytes.resize(usize::try_from(MAX_LATEST_BYTES).unwrap(), b' ');
        bytes
    };
    assert_eq!(Latest::decode(&exact).unwrap().sequence, 12);
    let mut over = exact;
    over.push(b'\n');
    assert!(matches!(Latest::decode(&over), Err(LatestError::TooLarge)));
    for broken in [
        &b""[..],
        b"{\"format\":1,\"sequence\":12,\"path\":\"12\"} {}",
        b"{\"format\":1,\"sequence\":12,\"path\":\"\xff\"}",
        b"{\"format\":1,",
    ] {
        assert!(matches!(Latest::decode(broken), Err(LatestError::Json(_))));
    }
}

#[test]
fn errors_name_the_field_and_never_echo_the_file() {
    let error = with(|value| value["path"] = json!("secret path")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "latest.json: path: the path has a character outside [A-Za-z0-9._@+-]"
    );
    let error = with(|value| value["sequence"] = json!("secret")).unwrap_err();
    assert_eq!(
        error.to_string(),
        "latest.json: sequence must be an unsigned integer"
    );
}
