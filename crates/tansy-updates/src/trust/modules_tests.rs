//! The trust check of a format 2 manifest's native modules.

use serde_json::json;

use super::*;
use crate::test_support::{self, BUNDLE, assets, sign, trust, trust_with};

/// A signed format 2 manifest needing `modules`, verified against a runner with `runner`.
fn verify_needing(
    modules: &serde_json::Value,
    runner: &[(&str, u32)],
) -> Result<Manifest, VerifyError> {
    let mut value = test_support::manifest(BUNDLE, &assets());
    value["format"] = json!(2);
    value["modules"] = modules.clone();
    let bytes = serde_json::to_vec(&value).unwrap();
    verify_manifest(&bytes, sign(&bytes).as_bytes(), &trust_with(runner))
}

fn refusal(error: VerifyError) -> (String, u32, Option<u32>) {
    match error {
        VerifyError::Module {
            name,
            needed,
            present,
        } => (name, needed, present),
        other => panic!("not a module refusal: {other:?}"),
    }
}

#[test]
fn a_module_at_its_minimum_or_newer_serves_the_package() {
    let needs = json!({ "echo": 2 });
    for version in [2, 3, u32::MAX] {
        let manifest = verify_needing(&needs, &[("echo", version)]).unwrap();
        assert_eq!(manifest.modules().len(), 1, "{version}");
    }
}

#[test]
fn a_module_older_than_needed_is_refused_with_both_versions() {
    let error = verify_needing(&json!({ "echo": 2 }), &[("echo", 1)]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the update needs native module echo version 2 or newer, the runner has version 1"
    );
    assert_eq!(refusal(error), ("echo".to_owned(), 2, Some(1)));
    // A registered module at version 0 serves no package: every minimum is at least 1.
    let error = verify_needing(&json!({ "echo": 1 }), &[("echo", 0)]).unwrap_err();
    assert_eq!(refusal(error), ("echo".to_owned(), 1, Some(0)));
}

#[test]
fn a_missing_module_is_refused() {
    let error = verify_needing(&json!({ "echo": 1 }), &[]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the update needs native module echo version 1 or newer, the runner has no such module"
    );
    assert_eq!(refusal(error), ("echo".to_owned(), 1, None));
    // Names compare byte for byte.
    let error = verify_needing(&json!({ "echo": 1 }), &[("Echo", 1)]).unwrap_err();
    assert_eq!(refusal(error), ("echo".to_owned(), 1, None));
}

#[test]
fn every_requirement_is_checked_and_the_first_unmet_by_name_is_reported() {
    let needs = json!({ "zip": 1, "files": 2, "echo": 1 });
    let all = [("echo", 1), ("files", 2), ("zip", 1)];
    assert!(verify_needing(&needs, &all).is_ok());
    // Each requirement alone can refuse the package.
    for skipped in 0..all.len() {
        let runner: Vec<(&str, u32)> = all
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != skipped)
            .map(|(_, module)| *module)
            .collect();
        let (name, _, present) = refusal(verify_needing(&needs, &runner).unwrap_err());
        assert_eq!(
            (name.as_str(), present),
            (all[skipped].0, None),
            "{skipped}"
        );
    }
    let (name, ..) = refusal(verify_needing(&needs, &[("files", 1)]).unwrap_err());
    assert_eq!(name, "echo");
}

#[test]
fn modules_the_package_does_not_need_are_fine() {
    let runner = [("audio", 9), ("echo", 1), ("zip", 1)];
    assert!(verify_needing(&json!({ "echo": 1 }), &runner).is_ok());
    // A format 1 package needs nothing, whatever the runner has or lacks.
    let bytes = serde_json::to_vec(&test_support::manifest(BUNDLE, &assets())).unwrap();
    let with_modules = trust_with(&[("echo", 1)]);
    assert!(verify_manifest(&bytes, sign(&bytes).as_bytes(), &with_modules).is_ok());
}

#[test]
fn the_modules_are_checked_after_app_protocol_and_host_interface() {
    let mut value = test_support::manifest(BUNDLE, &assets());
    value["format"] = json!(2);
    value["modules"] = json!({ "echo": 1 });
    value["hostInterface"] = json!(0);
    let bytes = serde_json::to_vec(&value).unwrap();
    assert!(matches!(
        verify_manifest(&bytes, sign(&bytes).as_bytes(), &trust()),
        Err(VerifyError::HostInterface { found: 0, .. })
    ));
}
