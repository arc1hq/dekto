//! Format 2: the `modules` object of the native modules a package needs.

use serde_json::{Value, json};

use super::*;
use crate::test_support::{self, BUNDLE, assets};

fn decode(value: &Value) -> Result<Manifest, ManifestError> {
    Manifest::decode(&serde_json::to_vec(value).unwrap())
}

/// A valid format 2 manifest needing `modules`, as written in this text.
fn needing(modules: &str) -> Vec<u8> {
    let mut text = serde_json::to_string(&test_support::manifest(BUNDLE, &assets())).unwrap();
    text = text.replacen("\"format\":1", "\"format\":2", 1);
    let end = text.rfind('}').unwrap();
    text.insert_str(end, &format!(",\"modules\":{modules}"));
    text.into_bytes()
}

fn decode_needing(modules: &str) -> Result<Manifest, ManifestError> {
    Manifest::decode(&needing(modules))
}

fn requirements(manifest: &Manifest) -> Vec<(&str, u32)> {
    manifest
        .modules()
        .iter()
        .map(|requirement| (requirement.name.as_str(), requirement.minimum))
        .collect()
}

fn member(index: usize) -> Field {
    Field::Module { index }
}

#[test]
fn format_2_states_its_modules_sorted_by_name() {
    let manifest = decode_needing(r#"{"zip":3,"echo":1,"Files":4294967295}"#).unwrap();
    assert_eq!(
        requirements(&manifest),
        [("Files", u32::MAX), ("echo", 1), ("zip", 3)]
    );
    // Everything else decodes as in format 1.
    assert_eq!(manifest.sequence(), 7);
    assert_eq!(manifest.files().len(), 2);
}

#[test]
fn format_1_needs_no_module_and_may_not_name_one() {
    let manifest = decode(&test_support::manifest(BUNDLE, &assets())).unwrap();
    assert!(manifest.modules().is_empty());
    let mut with_modules = test_support::manifest(BUNDLE, &assets());
    with_modules["modules"] = json!({ "echo": 1 });
    assert!(matches!(
        decode(&with_modules),
        Err(ManifestError::UnknownKey {
            object: Field::Root
        })
    ));
}

#[test]
fn format_2_must_name_its_modules() {
    let mut value = test_support::manifest(BUNDLE, &assets());
    value["format"] = json!(2);
    assert!(matches!(
        decode(&value),
        Err(ManifestError::Missing {
            field: Field::Modules
        })
    ));
    value["modules"] = json!({ "echo": 1 });
    value["extra"] = json!(true);
    assert!(matches!(
        decode(&value),
        Err(ManifestError::UnknownKey {
            object: Field::Root
        })
    ));
}

#[test]
fn modules_is_a_non_empty_object() {
    assert!(matches!(
        decode_needing("{}"),
        Err(ManifestError::NoModules)
    ));
    for wrong in ["[]", "null", "\"echo\"", "1"] {
        assert!(
            matches!(
                decode_needing(wrong),
                Err(ManifestError::WrongType {
                    field: Field::Modules,
                    expected: Expected::Object,
                })
            ),
            "{wrong}"
        );
    }
}

#[test]
fn modules_holds_at_most_max_modules_members() {
    let members = |count: usize| {
        let members: Vec<String> = (0..count).map(|index| format!("\"m{index}\":1")).collect();
        format!("{{{}}}", members.join(","))
    };
    assert_eq!(
        decode_needing(&members(MAX_MODULES))
            .unwrap()
            .modules()
            .len(),
        MAX_MODULES
    );
    assert!(matches!(
        decode_needing(&members(MAX_MODULES + 1)),
        Err(ManifestError::TooManyModules)
    ));
}

#[test]
fn every_module_name_obeys_the_module_name_rule() {
    let long = "a".repeat(tansy_module::MAX_NAME_BYTES);
    assert!(decode_needing(&format!(r#"{{"{long}":1}}"#)).is_ok());
    let cases = [
        (String::new(), NameError::Empty),
        (
            format!("{long}a"),
            NameError::TooLong {
                bytes: tansy_module::MAX_NAME_BYTES + 1,
            },
        ),
        ("1a".to_owned(), NameError::BadStart),
        ("_a".to_owned(), NameError::BadStart),
        ("a-b".to_owned(), NameError::BadCharacter { index: 1 }),
        ("a\\u0000".to_owned(), NameError::BadCharacter { index: 1 }),
        ("a\u{e9}".to_owned(), NameError::BadCharacter { index: 1 }),
    ];
    for (name, expected) in cases {
        // The bad name comes second, so its position is what the error names.
        let result = decode_needing(&format!(r#"{{"ok":1,"{name}":1}}"#));
        assert!(
            matches!(
                &result,
                Err(ManifestError::ModuleName { field, error })
                    if *field == member(1) && *error == expected
            ),
            "{name:?}: {result:?}"
        );
    }
}

#[test]
fn a_module_named_twice_is_a_duplicate_key_found_before_any_version() {
    assert!(matches!(
        decode_needing(r#"{"echo":1,"echo":2}"#),
        Err(ManifestError::DuplicateKey {
            object: Field::Modules
        })
    ));
    assert!(matches!(
        decode_needing(r#"{"echo":"x","files":1,"echo":1}"#),
        Err(ManifestError::DuplicateKey {
            object: Field::Modules
        })
    ));
    // Names compare byte for byte, as the registry compares them.
    assert_eq!(
        requirements(&decode_needing(r#"{"echo":1,"Echo":2}"#).unwrap()),
        [("Echo", 2), ("echo", 1)]
    );
}

#[test]
fn a_module_version_is_a_u32_from_1() {
    let error = |modules: &str| decode_needing(modules).unwrap_err();
    assert!(matches!(
        error(r#"{"echo":1,"files":0}"#),
        ManifestError::ModuleVersionZero { field } if field == member(1)
    ));
    assert!(matches!(
        error(r#"{"echo":4294967296}"#),
        ManifestError::OutOfRange { field } if field == member(0)
    ));
    for wrong in ["-1", "1.5", "1e0", "\"1\"", "null", "true", "{}", "[]"] {
        assert!(
            matches!(
                error(&format!(r#"{{"echo":{wrong}}}"#)),
                ManifestError::WrongType {
                    field,
                    expected: Expected::UnsignedInteger,
                } if field == member(0)
            ),
            "{wrong}"
        );
    }
}

#[test]
fn errors_name_a_member_by_position_never_by_its_text() {
    assert_eq!(Field::Modules.to_string(), "modules");
    assert_eq!(member(3).to_string(), "modules member 3");
    let error = decode_needing(r#"{"secret-name":1}"#).unwrap_err();
    let text = error.to_string();
    assert!(
        text.starts_with("modules member 0 is not a module name"),
        "{text}"
    );
    assert!(!text.contains("secret"), "{text}");
}

#[test]
fn a_newer_format_with_modules_still_reports_its_format() {
    let mut value = test_support::manifest(BUNDLE, &assets());
    value["format"] = json!(3);
    value["modules"] = json!({ "echo": 1 });
    assert!(matches!(
        decode(&value),
        Err(ManifestError::UnsupportedFormat { found: 3 })
    ));
}
