//! The one Rust loader of fixtures, which `fixtures/**` stores without the current
//! protocol version. Tests that read other parts of a fixture need not use it.
//!
//! Three test binaries compile this file, two of them through `#[path]`: dekto-core's
//! integration tests, its unit tests and dekto-js's tests. Their parent modules bring
//! `PROTOCOL_VERSION` into scope.
use super::PROTOCOL_VERSION;
use serde_json::{Map, Value};

/// Parses a fixture file and fills in the current protocol version where the file leaves
/// it out:
///
/// - `version` in each batch (`steps[].batch` and `batches[]`), in the Startup and
///   Acknowledgement messages (`startup`, `acknowledgement`) and in the values of
///   `startup_cases[]` and `acknowledgement_cases[]`, where that value is an object
///   without a `version`;
/// - `expected` in a step's `version` apply error (`steps[].error.reason` whose `code` is
///   `"version"`), where the reason has none.
///
/// A stated value, a value that is not an object, and everything else in the file stay
/// as written.
pub fn parse(json: &str) -> Result<Value, serde_json::Error> {
    let mut fixture: Value = serde_json::from_str(json)?;
    for step in entries_mut(&mut fixture, "steps") {
        if let Some(batch) = step.get_mut("batch") {
            inject_version(batch);
        }
        if let Some(reason) = step.pointer_mut("/error/reason") {
            inject_expected(reason);
        }
    }
    for batch in entries_mut(&mut fixture, "batches") {
        inject_version(batch);
    }
    for key in ["startup", "acknowledgement"] {
        if let Some(message) = fixture.get_mut(key) {
            inject_version(message);
        }
    }
    for key in ["startup_cases", "acknowledgement_cases"] {
        for case in entries_mut(&mut fixture, key) {
            if let Some(message) = case.get_mut("value") {
                inject_version(message);
            }
        }
    }
    Ok(fixture)
}

/// The entries of the fixture's array `key`; none when the file has no such array.
fn entries_mut<'a>(fixture: &'a mut Value, key: &str) -> impl Iterator<Item = &'a mut Value> {
    fixture
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
}

fn inject_version(message: &mut Value) {
    if let Value::Object(members) = message
        && !members.contains_key("version")
    {
        // First, as the renderer emits it; `Map` may preserve insertion order.
        let mut versioned = Map::new();
        versioned.insert("version".to_owned(), PROTOCOL_VERSION.into());
        versioned.append(members);
        *members = versioned;
    }
}

fn inject_expected(reason: &mut Value) {
    if let Value::Object(members) = reason
        && members.get("code").and_then(Value::as_str) == Some("version")
        && !members.contains_key("expected")
    {
        members.insert("expected".to_owned(), PROTOCOL_VERSION.into());
    }
}
