//! The one Rust loader of fixture batches, which `fixtures/**` stores without a protocol
//! version. Tests that read other parts of a fixture need not use it.
//!
//! Three test binaries compile this file, two of them through `#[path]`: tansy-core's
//! integration tests, its unit tests and tansy-js's tests. Their parent modules bring
//! `PROTOCOL_VERSION` into scope.
use super::PROTOCOL_VERSION;
use serde_json::{Map, Value};

/// Parses a fixture file and gives each of its batches (`steps[].batch` and `batches[]`)
/// that states no `version` the current one. A batch with a `version`, a batch that is not
/// an object, and everything else in the file stay as written.
pub fn parse(json: &str) -> Result<Value, serde_json::Error> {
    let mut fixture: Value = serde_json::from_str(json)?;
    for step in entries_mut(&mut fixture, "steps") {
        if let Some(batch) = step.get_mut("batch") {
            inject_version(batch);
        }
    }
    for batch in entries_mut(&mut fixture, "batches") {
        inject_version(batch);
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

fn inject_version(batch: &mut Value) {
    if let Value::Object(members) = batch
        && !members.contains_key("version")
    {
        // First, as the renderer emits it; `Map` may preserve insertion order.
        let mut versioned = Map::new();
        versioned.insert("version".to_owned(), PROTOCOL_VERSION.into());
        versioned.append(members);
        *members = versioned;
    }
}
