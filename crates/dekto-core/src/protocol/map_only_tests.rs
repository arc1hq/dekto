// These tests decode the serde wire format. The feature gate is an inner attribute so the
// `mod` line stays a bare `#[cfg(test)]`, which is what clippy treats as test code.
#![cfg(feature = "serde")]

use serde_json::{Value, json};

fn entries<'a>(fixture: &'a Value, key: &str) -> Result<&'a Vec<Value>, String> {
    fixture
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing fixture {key}"))
}

#[test]
fn struct_shaped_values_require_maps() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = crate::fixture::parse(include_str!(
        "../../../../fixtures/protocol/struct-map-only.json"
    ))?;
    for step in entries(&fixture, "steps")? {
        let batch = step.get("batch").ok_or("missing fixture batch")?;
        // Otherwise a batch could be refused for its version, not for its shape.
        assert!(
            batch.is_array() || batch["version"] == crate::PROTOCOL_VERSION,
            "not at the current version: {batch}"
        );
        assert!(
            serde_json::from_value::<super::Batch>(batch.clone()).is_err(),
            "accepted array for an object: {batch}"
        );
    }
    for entry in entries(&fixture, "events")? {
        let event = entry.get("event").ok_or("missing fixture event")?;
        assert!(
            serde_json::from_value::<super::Event>(event.clone()).is_err(),
            "accepted array for an object: {event}"
        );
    }

    let window = json!({"width": 1000, "height": 700, "scale": 2, "font_scale": 1});
    let environment = json!({"root": 0, "revision": 0, "color_scheme": "dark", "titlebar": {"style":"standard","height":0,"leading":0}, "locale": crate::Locale::en_us(), "window": window});
    let startup = json!({"version": crate::PROTOCOL_VERSION, "roots": [0], "environment": environment, "fonts": []});
    serde_json::from_value::<super::Startup>(startup.clone())?;
    serde_json::from_value::<crate::ClipboardRequest>(json!({"root": 0, "op": "get_string"}))?;
    for startup in [
        json!([crate::PROTOCOL_VERSION, [0], environment, []]),
        json!({"version": crate::PROTOCOL_VERSION, "roots": [0], "environment": [0, 0, "dark", window], "fonts": []}),
        json!({"version": crate::PROTOCOL_VERSION, "roots": [0], "environment": {
            "root": 0, "revision": 0, "color_scheme": "dark", "window": [1000, 700, 2, 1]
        }, "fonts": []}),
    ] {
        assert!(
            serde_json::from_value::<super::Startup>(startup.clone()).is_err(),
            "{startup}"
        );
    }
    assert!(serde_json::from_value::<crate::ClipboardRequest>(json!(["get_string", 0])).is_err());
    Ok(())
}

/// The fixture loaders add the version, so no fixture can hold a batch without one.
#[test]
fn a_batch_without_a_version_does_not_decode() -> Result<(), Box<dyn std::error::Error>> {
    let stated = json!({"version": crate::PROTOCOL_VERSION, "ops": []});
    serde_json::from_value::<super::Batch>(stated)?;
    let error = serde_json::from_value::<super::Batch>(json!({"ops": []})).unwrap_err();
    assert_eq!(error.to_string(), "missing field `version`");
    Ok(())
}

// Decodes each case with core serde; a valid value must also survive a round trip.
fn decodes<T>(value: &Value, accept: impl Fn(&T) -> bool) -> bool
where
    T: serde::de::DeserializeOwned + serde::Serialize + PartialEq + std::fmt::Debug,
{
    let Ok(decoded) = serde_json::from_value::<T>(value.clone()) else {
        return false;
    };
    let reencoded = serde_json::to_value(&decoded).map(serde_json::from_value::<T>);
    assert!(
        matches!(&reencoded, Ok(Ok(again)) if *again == decoded),
        "round trip of {value}"
    );
    accept(&decoded)
}

#[test]
fn message_roots_require_maps() -> Result<(), Box<dyn std::error::Error>> {
    let fixture = crate::fixture::parse(include_str!(
        "../../../../fixtures/protocol/root-map-only.json"
    ))?;
    let roots = [crate::NodeId::new(0)?];
    let mut wrong = Vec::new();
    let mut check = |key: &str, accepts: &dyn Fn(&Value) -> bool| -> Result<(), String> {
        for entry in entries(&fixture, key)? {
            let valid = entry
                .get("valid")
                .and_then(Value::as_bool)
                .ok_or("missing fixture valid")?;
            if accepts(&entry["value"]) != valid {
                wrong.push(format!("{key}: {entry}"));
            }
        }
        Ok(())
    };
    check("acknowledgement_cases", &|value| {
        decodes::<super::Acknowledgement>(value, |_| true)
    })?;
    check("startup_cases", &|value| {
        decodes::<super::Startup>(value, |_| true)
    })?;
    check("environment_cases", &|value| {
        decodes::<crate::EnvironmentSnapshot>(value, |snapshot| snapshot.validate(&roots).is_ok())
    })?;
    check("clipboard_cases", &|value| {
        decodes::<crate::ClipboardRequest>(value, |request| request.validate(&roots).is_ok())
    })?;
    check("linking_cases", &|value| {
        decodes::<crate::LinkRequest>(value, |request| request.validate(&roots).is_ok())
    })?;
    check("reason_cases", &|value| {
        decodes::<crate::Reason>(value, |_| true)
    })?;
    check("apply_error_cases", &|value| {
        decodes::<crate::ApplyError>(value, |_| true)
    })?;
    assert!(
        wrong.is_empty(),
        "wrong decode outcome:\n{}",
        wrong.join("\n")
    );
    Ok(())
}

// These types are reached on the decode path only as map content of an internally
// tagged op or event, but each also decodes on its own and must refuse sequences.
#[test]
fn wire_backed_values_require_maps() {
    fn case<T: serde::de::DeserializeOwned>(
        name: &str,
        object: &Value,
        positional: &Value,
        wrong: &mut Vec<String>,
    ) {
        if serde_json::from_value::<T>(object.clone()).is_err() {
            wrong.push(format!("{name} rejected {object}"));
        }
        for array in [positional.clone(), json!([])] {
            if serde_json::from_value::<T>(array.clone()).is_ok() {
                wrong.push(format!("{name} accepted {array}"));
            }
        }
    }
    let mut wrong = Vec::new();
    case::<super::TextChange>(
        "TextChange",
        &json!({"text": "", "revision": 0, "selection": {"anchor": 0, "head": 0}, "composing": null, "sync": false}),
        &json!(["", 0, {"anchor": 0, "head": 0}, null, false]),
        &mut wrong,
    );
    case::<crate::ValueChange>(
        "ValueChange",
        &json!({"value": 0.5, "revision": 3, "sync": false}),
        &json!([0.5, 3, false]),
        &mut wrong,
    );
    case::<crate::ListRange>(
        "ListRange",
        &json!({"revision": 0, "start": 0, "end": 1, "focus": null, "drag": 16_777_215}),
        &json!([0, 0, 1, null, 16_777_215]),
        &mut wrong,
    );
    case::<super::InputStateRequest>(
        "InputStateRequest",
        &json!({"id": 65536, "expected_revision": 0, "text": "abc"}),
        &json!([65536, 0, "abc"]),
        &mut wrong,
    );
    case::<super::SliderValueRequest>(
        "SliderValueRequest",
        &json!({"id": 65536, "expected_revision": 0, "value": 0.5}),
        &json!([65536, 0, 0.5]),
        &mut wrong,
    );
    case::<crate::ListRowsRequest>(
        "ListRowsRequest",
        &json!({"id": 65536, "revision": 0, "count": 1, "mounted": [{"start": 0, "count": 1}]}),
        &json!([65536, 0, 1, [{"start": 0, "count": 1}]]),
        &mut wrong,
    );
    case::<crate::ListRowMetadata>(
        "ListRowMetadata",
        &json!({"index": 0, "kind": "header", "sticky": true}),
        &json!([0, "header", true]),
        &mut wrong,
    );
    assert!(
        wrong.is_empty(),
        "wrong decode outcome:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn map_only_values_keep_their_set_reset_and_keep_forms() -> Result<(), Box<dyn std::error::Error>> {
    let source = json!({"request": 1, "value": {"bundle": "a.png"}});
    for (wire, expected) in [
        (json!({}), super::Patch::Keep),
        (json!({"source": "keep"}), super::Patch::Keep),
        (json!({"source": "reset"}), super::Patch::Reset),
        (
            json!({"source": {"set": source}}),
            super::Patch::Set(serde_json::from_value(source.clone())?),
        ),
    ] {
        let patch: super::PropsPatch = serde_json::from_value(wire.clone())?;
        let image = patch.image.as_deref().map(|image| image.source.clone());
        assert_eq!(image.unwrap_or_default(), expected, "{wire}");
        assert_eq!(
            serde_json::from_value::<super::PropsPatch>(serde_json::to_value(&patch)?)?,
            patch
        );
    }
    let batch = json!({"version": crate::PROTOCOL_VERSION, "ops": [
        {"op": "create", "id": 65536, "kind": {"text": {"style": {}}}},
        {"op": "patch", "id": 65536, "props": {"style": {"set": {}}}},
        {"op": "create", "id": 65537, "kind": {"image": {"source": source}}},
        {"op": "menu_bar", "root": 0, "menu": null},
    ]});
    let decoded: super::Batch = serde_json::from_value(batch)?;
    assert_eq!(
        serde_json::from_value::<super::Batch>(serde_json::to_value(&decoded)?)?,
        decoded
    );
    Ok(())
}
