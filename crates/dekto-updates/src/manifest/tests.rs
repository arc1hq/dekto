use serde_json::{Value, json};

use super::*;
use crate::test_support::{self, BUNDLE, assets, entry, sha256_hex};

fn decode(value: &Value) -> Result<Manifest, ManifestError> {
    Manifest::decode(&serde_json::to_vec(value).unwrap())
}

fn valid() -> Value {
    test_support::manifest(BUNDLE, &assets())
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Manifest, ManifestError> {
    let mut value = valid();
    edit(&mut value);
    decode(&value)
}

fn file(index: usize, key: EntryKey) -> Field {
    Field::File {
        index,
        key: Some(key),
    }
}

/// `count` asset entries of `bytes` declared bytes each, at distinct paths.
fn sized_assets(count: usize, bytes: u64) -> Vec<Value> {
    (0..count)
        .map(|index| {
            json!({ "path": format!("assets/{index}"), "bytes": bytes, "sha256": sha256_hex(b"") })
        })
        .collect()
}

#[test]
fn decodes_every_field_of_a_valid_manifest() {
    let manifest = decode(&valid()).unwrap();
    assert_eq!(manifest.app(), "dev.dekto.test");
    assert_eq!(manifest.sequence(), 7);
    assert_eq!(manifest.protocol(), 54);
    assert_eq!(manifest.host_interface(), 10);
    assert_eq!(manifest.bundle().path.as_str(), "bundle.js");
    assert_eq!(manifest.bundle().bytes, BUNDLE.len() as u64);
    assert_eq!(
        manifest.bundle().sha256,
        Sha256(codec::sha256_hex(&sha256_hex(BUNDLE)).unwrap())
    );
    let paths: Vec<_> = manifest
        .files()
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, ["assets/logo.png", "assets/icons/x.jpg"]);
}

#[test]
fn rejects_bytes_that_are_not_one_json_document() {
    for bytes in [&b"{"[..], b"", b"{} {}", b"\xff", b"{\"format\":1,}"] {
        assert!(
            matches!(Manifest::decode(bytes), Err(ManifestError::Json(_))),
            "{bytes:?}"
        );
    }
}

#[test]
fn deep_nesting_is_an_error_not_a_stack_overflow() {
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(matches!(
        Manifest::decode(deep.as_bytes()),
        Err(ManifestError::Json(_))
    ));
}

#[test]
fn rejects_a_root_that_is_not_an_object() {
    assert!(matches!(
        decode(&json!([1])),
        Err(ManifestError::WrongType {
            field: Field::Root,
            expected: Expected::Object
        })
    ));
}

#[test]
fn rejects_duplicate_keys_at_every_level() {
    let text = serde_json::to_string(&valid()).unwrap();
    let root = text.replacen("\"app\":", "\"app\":\"other\",\"app\":", 1);
    assert_ne!(root, text);
    assert!(matches!(
        Manifest::decode(root.as_bytes()),
        Err(ManifestError::DuplicateKey {
            object: Field::Root
        })
    ));
    let bundle = text.replacen("\"bytes\"", "\"bytes\":1,\"bytes\"", 1);
    assert!(matches!(
        Manifest::decode(bundle.as_bytes()),
        Err(ManifestError::DuplicateKey {
            object: Field::Bundle(None)
        })
    ));
    let at = text.find("\"files\"").unwrap();
    let files = format!(
        "{}{}",
        &text[..at],
        text[at..].replacen("\"path\"", "\"path\":\"assets/z\",\"path\"", 1)
    );
    assert!(matches!(
        Manifest::decode(files.as_bytes()),
        Err(ManifestError::DuplicateKey {
            object: Field::File {
                index: 0,
                key: None
            }
        })
    ));
}

#[test]
fn rejects_unknown_keys_at_every_level() {
    assert!(matches!(
        with(|value| value["extra"] = json!(true)),
        Err(ManifestError::UnknownKey {
            object: Field::Root
        })
    ));
    // What launch.json alone states: an update cannot make an app a menu-bar-only one.
    assert!(matches!(
        with(|value| value["menuBarApp"] = json!(true)),
        Err(ManifestError::UnknownKey {
            object: Field::Root
        })
    ));
    assert!(matches!(
        with(|value| value["bundle"]["mode"] = json!(0o644)),
        Err(ManifestError::UnknownKey {
            object: Field::Bundle(None)
        })
    ));
    assert!(matches!(
        with(|value| value["files"][1]["x"] = json!(null)),
        Err(ManifestError::UnknownKey {
            object: Field::File {
                index: 1,
                key: None
            }
        })
    ));
}

#[test]
fn a_newer_format_reports_its_format_before_its_new_keys() {
    let result = with(|value| {
        value["format"] = json!(3);
        value["signedAt"] = json!("2026-11-29");
    });
    assert!(matches!(
        result,
        Err(ManifestError::UnsupportedFormat { found: 3 })
    ));
    assert!(matches!(
        with(|value| value["format"] = json!(0)),
        Err(ManifestError::UnsupportedFormat { found: 0 })
    ));
}

#[test]
fn rejects_each_missing_field() {
    let root = [
        ("format", Field::Format),
        ("app", Field::App),
        ("sequence", Field::Sequence),
        ("protocol", Field::Protocol),
        ("hostInterface", Field::HostInterface),
        ("bundle", Field::Bundle(None)),
        ("files", Field::Files),
    ];
    for (key, field) in root {
        let result = with(|value| {
            value.as_object_mut().unwrap().remove(key);
        });
        assert!(
            matches!(result, Err(ManifestError::Missing { field: missing }) if missing == field),
            "{key}: {result:?}"
        );
    }
    for (key, entry_key) in [
        ("path", EntryKey::Path),
        ("bytes", EntryKey::Bytes),
        ("sha256", EntryKey::Sha256),
    ] {
        let result = with(|value| {
            value["bundle"].as_object_mut().unwrap().remove(key);
        });
        assert!(
            matches!(result, Err(ManifestError::Missing { field: Field::Bundle(Some(missing)) }) if missing == entry_key),
            "bundle.{key}: {result:?}"
        );
        let result = with(|value| {
            value["files"][1].as_object_mut().unwrap().remove(key);
        });
        assert!(
            matches!(result, Err(ManifestError::Missing { field }) if field == file(1, entry_key)),
            "files[1].{key}: {result:?}"
        );
    }
}

#[test]
fn rejects_each_field_of_the_wrong_type() {
    let cases: [(&str, Value, Field, Expected); 9] = [
        (
            "format",
            json!("1"),
            Field::Format,
            Expected::UnsignedInteger,
        ),
        ("app", json!(1), Field::App, Expected::String),
        (
            "sequence",
            json!(-1),
            Field::Sequence,
            Expected::UnsignedInteger,
        ),
        (
            "sequence",
            json!(7.0),
            Field::Sequence,
            Expected::UnsignedInteger,
        ),
        (
            "sequence",
            json!(1e3),
            Field::Sequence,
            Expected::UnsignedInteger,
        ),
        (
            "protocol",
            json!(null),
            Field::Protocol,
            Expected::UnsignedInteger,
        ),
        (
            "hostInterface",
            json!(true),
            Field::HostInterface,
            Expected::UnsignedInteger,
        ),
        (
            "bundle",
            json!("bundle.js"),
            Field::Bundle(None),
            Expected::Object,
        ),
        ("files", json!({}), Field::Files, Expected::Array),
    ];
    for (key, replacement, field, expected) in cases {
        let result = with(|value| value[key] = replacement.clone());
        assert!(
            matches!(result, Err(ManifestError::WrongType { field: wrong, expected: what }) if wrong == field && what == expected),
            "{key} = {replacement}: {result:?}"
        );
    }
    let entries: [(&str, Value, EntryKey, Expected); 3] = [
        (
            "path",
            json!(["bundle.js"]),
            EntryKey::Path,
            Expected::String,
        ),
        (
            "bytes",
            json!("22"),
            EntryKey::Bytes,
            Expected::UnsignedInteger,
        ),
        ("sha256", json!(0), EntryKey::Sha256, Expected::String),
    ];
    for (key, replacement, entry_key, expected) in entries {
        let result = with(|value| value["files"][0][key] = replacement.clone());
        assert!(
            matches!(result, Err(ManifestError::WrongType { field, expected: what }) if field == file(0, entry_key) && what == expected),
            "files[0].{key}: {result:?}"
        );
    }
    assert!(matches!(
        with(|value| value["files"][1] = json!("assets/a.png")),
        Err(ManifestError::WrongType {
            field: Field::File {
                index: 1,
                key: None
            },
            expected: Expected::Object
        })
    ));
}

#[test]
fn numbers_are_bounded_by_their_field() {
    assert_eq!(
        with(|value| value["sequence"] = json!(u64::MAX))
            .unwrap()
            .sequence(),
        u64::MAX
    );
    let beyond_u64 = serde_json::to_string(&valid()).unwrap().replacen(
        "\"sequence\":7",
        "\"sequence\":18446744073709551616",
        1,
    );
    assert!(matches!(
        Manifest::decode(beyond_u64.as_bytes()),
        Err(ManifestError::WrongType {
            field: Field::Sequence,
            ..
        })
    ));
    let at_max = with(|value| {
        value["protocol"] = json!(u32::MAX);
        value["hostInterface"] = json!(u32::MAX);
    })
    .unwrap();
    assert_eq!(
        (at_max.protocol(), at_max.host_interface()),
        (u32::MAX, u32::MAX)
    );
    for (key, field) in [
        ("protocol", Field::Protocol),
        ("hostInterface", Field::HostInterface),
    ] {
        let result = with(|value| value[key] = json!(u64::from(u32::MAX) + 1));
        assert!(
            matches!(result, Err(ManifestError::OutOfRange { field: wrong }) if wrong == field),
            "{key}: {result:?}"
        );
    }
}

#[test]
fn rejects_a_sha256_that_is_not_64_lowercase_hex_digits() {
    let digest = sha256_hex(BUNDLE);
    for bad in [
        digest.to_ascii_uppercase(),
        digest[..63].to_owned(),
        format!("{digest}00"),
        digest.replacen(|digit: char| digit.is_ascii_digit(), "x", 1),
    ] {
        let result = with(|value| value["bundle"]["sha256"] = json!(bad));
        assert!(
            matches!(
                result,
                Err(ManifestError::InvalidSha256 {
                    field: Field::Bundle(Some(EntryKey::Sha256))
                })
            ),
            "{bad}: {result:?}"
        );
    }
    let result = with(|value| value["files"][1]["sha256"] = json!(""));
    assert!(matches!(
        result,
        Err(ManifestError::InvalidSha256 { field }) if field == file(1, EntryKey::Sha256)
    ));
}

#[test]
fn every_path_obeys_the_path_rule() {
    let result = with(|value| value["bundle"]["path"] = json!("./bundle.js"));
    assert!(matches!(
        result,
        Err(ManifestError::Path {
            field: Field::Bundle(Some(EntryKey::Path)),
            error: PathError::DotSegment
        })
    ));
    for (bad, error) in [
        ("assets/../../etc/passwd", PathError::DotSegment),
        ("/assets/a.png", PathError::Absolute),
        ("assets\\a.png", PathError::Backslash),
        ("assets//a.png", PathError::EmptySegment),
    ] {
        let result = with(|value| value["files"][1]["path"] = json!(bad));
        assert!(
            matches!(result, Err(ManifestError::Path { field, error: wrong }) if field == file(1, EntryKey::Path) && wrong == error),
            "{bad}: {result:?}"
        );
    }
}

#[test]
fn the_bundle_is_exactly_bundle_js() {
    for bad in ["main.js", "Bundle.js", "assets/bundle.js"] {
        let result = with(|value| value["bundle"]["path"] = json!(bad));
        assert!(
            matches!(result, Err(ManifestError::BundlePath)),
            "{bad}: {result:?}"
        );
    }
}

#[test]
fn files_never_name_the_bundle() {
    for bad in ["bundle.js", "BUNDLE.JS"] {
        let result = with(|value| value["files"][0] = entry(bad, BUNDLE));
        assert!(
            matches!(result, Err(ManifestError::BundleInFiles { field }) if field == file(0, EntryKey::Path)),
            "{bad}: {result:?}"
        );
    }
}

#[test]
fn files_live_under_assets() {
    for bad in [
        "logo.png",
        "assets",
        "Assets/logo.png",
        "assetsx/logo.png",
        "lib/assets/a",
    ] {
        let result = with(|value| value["files"][1]["path"] = json!(bad));
        assert!(
            matches!(result, Err(ManifestError::NotUnderAssets { field }) if field == file(1, EntryKey::Path)),
            "{bad}: {result:?}"
        );
    }
}

#[test]
fn rejects_a_file_listed_twice() {
    let result = with(|value| value["files"][1] = entry("assets/logo.png", b"other"));
    assert!(matches!(
        result,
        Err(ManifestError::DuplicatePath { field, earlier: 0 }) if field == file(1, EntryKey::Path)
    ));
}

#[test]
fn rejects_paths_equal_on_a_case_insensitive_filesystem() {
    let result = with(|value| value["files"][1] = entry("assets/LOGO.png", b"other"));
    assert!(matches!(
        result,
        Err(ManifestError::DuplicatePath { field, earlier: 0 }) if field == file(1, EntryKey::Path)
    ));
}

#[test]
fn rejects_a_path_that_is_also_a_directory_in_either_order() {
    for (first, second, conflicted) in [
        ("assets/a", "assets/a/b.png", 0),
        ("assets/A/b.png", "assets/a", 1),
    ] {
        let result = with(|value| {
            value["files"] = json!([entry(first, b"1"), entry(second, b"2")]);
        });
        assert!(
            matches!(result, Err(ManifestError::PathConflict { field }) if field == file(conflicted, EntryKey::Path)),
            "{first} + {second}: {result:?}"
        );
    }
}

#[test]
fn file_count_is_capped() {
    let at_cap = with(|value| value["files"] = json!(sized_assets(MAX_FILES, 0))).unwrap();
    assert_eq!(at_cap.files().len(), MAX_FILES);
    assert!(matches!(
        with(|value| value["files"] = json!(sized_assets(MAX_FILES + 1, 0))),
        Err(ManifestError::TooManyFiles)
    ));
}

/// A package at the file cap, with paths as long as a real app's image names, still fits
/// in the manifest cap, so `MAX_FILES` and not `MAX_MANIFEST_BYTES` is what binds.
#[test]
fn a_manifest_at_the_file_cap_fits_in_the_manifest_cap() {
    let mut value = valid();
    value["files"] = json!(
        (0..MAX_FILES)
            .map(|index| json!({
                "path": format!("assets/images/onboarding/illustration-{index:05}@2x.png"),
                "bytes": 1_000,
                "sha256": sha256_hex(b""),
            }))
            .collect::<Vec<_>>()
    );
    let bytes = serde_json::to_vec(&value).unwrap();
    assert!(
        bytes.len() as u64 <= crate::MAX_MANIFEST_BYTES,
        "{} bytes",
        bytes.len()
    );
    assert_eq!(decode(&value).unwrap().files().len(), MAX_FILES);
}

#[test]
fn the_bundle_size_is_capped() {
    assert!(with(|value| value["bundle"]["bytes"] = json!(MAX_BUNDLE_BYTES)).is_ok());
    assert!(matches!(
        with(|value| value["bundle"]["bytes"] = json!(MAX_BUNDLE_BYTES + 1)),
        Err(ManifestError::FileTooLarge {
            field: Field::Bundle(Some(EntryKey::Bytes)),
            limit: MAX_BUNDLE_BYTES
        })
    ));
}

#[test]
fn each_asset_size_is_capped() {
    assert!(with(|value| value["files"][1]["bytes"] = json!(MAX_ASSET_BYTES)).is_ok());
    let result = with(|value| value["files"][1]["bytes"] = json!(MAX_ASSET_BYTES + 1));
    assert!(matches!(
        result,
        Err(ManifestError::FileTooLarge { field, limit: MAX_ASSET_BYTES }) if field == file(1, EntryKey::Bytes)
    ));
}

/// The total is checked from declared sizes, so no test writes 256 MiB.
#[test]
fn the_total_size_is_capped_from_declared_sizes() {
    let per_asset = MAX_TOTAL_BYTES / MAX_ASSET_BYTES;
    let count = usize::try_from(per_asset).unwrap();
    let at_cap = with(|value| {
        value["bundle"]["bytes"] = json!(0);
        value["files"] = json!(sized_assets(count, MAX_ASSET_BYTES));
    })
    .unwrap();
    assert_eq!(
        at_cap.files().iter().map(|file| file.bytes).sum::<u64>(),
        MAX_TOTAL_BYTES
    );
    assert!(matches!(
        with(|value| {
            value["bundle"]["bytes"] = json!(1);
            value["files"] = json!(sized_assets(count, MAX_ASSET_BYTES));
        }),
        Err(ManifestError::TotalTooLarge)
    ));
}

#[test]
fn fields_display_as_spelled_in_the_manifest() {
    assert_eq!(Field::HostInterface.to_string(), "hostInterface");
    assert_eq!(
        Field::Bundle(Some(EntryKey::Bytes)).to_string(),
        "bundle.bytes"
    );
    assert_eq!(file(3, EntryKey::Sha256).to_string(), "files[3].sha256");
    assert_eq!(
        Field::File {
            index: 2,
            key: None
        }
        .to_string(),
        "files[2]"
    );
}
