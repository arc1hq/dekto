use super::*;
use crate::support::fixture;
use dekto_core::SliderReply;

#[test]
fn shared_fixture_outcomes() {
    for error in
        fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol")).unwrap()
    {
        let path = error.unwrap().path();
        if path.extension().is_none_or(|value| value != "json") {
            continue;
        }
        let fixture = fixture::parse(&fs::read_to_string(&path).unwrap()).unwrap();
        let mut tree = Tree::new();
        if let Some(value) = fixture.get("startup") {
            let value: Startup = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(value.version, PROTOCOL_VERSION);
            let _: Acknowledgement =
                serde_json::from_value(fixture["acknowledgement"].clone()).unwrap();
        }
        if let Some(events) = fixture.get("events") {
            for entry in events.as_array().unwrap() {
                let decoded = serde_json::from_value::<Event>(entry["event"].clone());
                assert_eq!(
                    decoded.is_err(),
                    entry.get("decode_error") == Some(&json!(true)),
                    "{path:?}: {entry}"
                );
                if let Ok(event) = decoded {
                    assert_eq!(json!(event), entry["event"], "{path:?}: round trip");
                }
            }
        }
        for root in fixture["roots"].as_array().unwrap() {
            tree.add_root(id(root.as_u64().unwrap())).unwrap();
        }
        let mut mirror = Mirror::new(&tree);
        for value in fixture["steps"].as_array().unwrap() {
            let decoded = serde_json::from_value::<Batch>(value["batch"].clone());
            if value.get("decode_error") == Some(&json!(true)) {
                assert!(decoded.is_err(), "{path:?}: {value}");
                continue;
            }
            let decoded_batch = decoded.unwrap();
            assert_eq!(
                serde_json::from_value::<Batch>(json!(&decoded_batch)).unwrap(),
                decoded_batch
            );
            let before = tree.clone();
            let submitted_scrolls = decoded_batch
                .ops
                .iter()
                .filter_map(|op| match op {
                    Op::ScrollList(request) => Some(*request),
                    _ => None,
                })
                .collect::<Vec<_>>();
            let result = tree.apply(decoded_batch);
            if let Some(error) = value.get("error") {
                assert_eq!(json!(result.unwrap_err()), *error, "{path:?}");
                assert_eq!(tree, before);
            } else {
                let changes = result.unwrap();
                assert_eq!(
                    changes.list_scrolls, submitted_scrolls,
                    "{path:?}: scroll delivery"
                );
                // A step that names no requests has none, so one that asks must say so.
                assert_eq!(
                    json!(changes.focuses),
                    *value.get("focuses").unwrap_or(&json!([])),
                    "{path:?}: focus delivery"
                );
                mirror.update(&tree, &changes);
                assert_eq!(snapshot(&tree), value["tree"], "{path:?}");
                if let Some(expected) = value.get("slider_events") {
                    assert_eq!(json!(changes.slider_events), *expected, "{path:?}");
                }
                if let Some(expected) = value.get("sliders") {
                    for entry in expected.as_array().unwrap() {
                        let state = tree
                            .slider_state(id(entry["id"].as_u64().unwrap()))
                            .unwrap();
                        assert_eq!(json!(state.value()), entry["value"], "{path:?}");
                        assert_eq!(json!(state.revision()), entry["revision"], "{path:?}");
                    }
                }
                if let Some(expected) = value.get("slider_replies") {
                    let mut replies = changes.live.iter().filter_map(|change| change.slider_reply.map(|reply| json!({"id":change.id,"reply":match reply { SliderReply::Ack => "ack", SliderReply::Resync => "resync" }}))).collect::<Vec<_>>();
                    replies.sort_by_key(|reply| reply["id"].as_u64());
                    assert_eq!(json!(replies), *expected, "{path:?}");
                }
                if let Some(expected) = value.get("inputs") {
                    assert_eq!(input_states(&tree, expected), *expected, "{path:?}");
                }
                if let Some(expected) = value.get("replies") {
                    assert_eq!(replies(&changes), *expected, "{path:?}");
                }
            }
            mirror.assert_matches(&tree);
            invariants(&tree);
        }
    }
}

/// The loaders fill in the current version only where a fixture leaves it out, and only
/// at the places they name; elsewhere a stated version is the point of the case.
#[test]
fn fixture_loader_fills_in_the_current_version_at_its_places_only() {
    let read = |name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/protocol")
            .join(name);
        fixture::parse(&fs::read_to_string(path).unwrap()).unwrap()
    };
    let map = read("root-map-only.json");
    assert_eq!(
        map["acknowledgement_cases"][0]["value"],
        json!({"version": PROTOCOL_VERSION})
    );
    assert_eq!(
        map["startup_cases"][0]["value"]["version"],
        json!(PROTOCOL_VERSION)
    );
    assert_eq!(
        map["reason_cases"][0]["value"],
        json!({"code": "version", "actual": 1, "expected": 34})
    );
    let host = read("host-api.json");
    let versions: Vec<_> = host["startup_cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| case["value"]["version"].as_u64().unwrap())
        .collect();
    let current = u64::from(PROTOCOL_VERSION);
    let mut expected = vec![
        current, 30, 30, current, current, current, current, current, 30,
    ];
    // The font family cases.
    expected.extend([current; 18]);
    assert_eq!(versions, expected);
    let table = read("table.json");
    let refused: Vec<_> = table["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["batch"]["version"] == json!(38))
        .map(|step| step["error"].clone())
        .collect();
    assert_eq!(
        refused,
        [json!({
            "level": "batch",
            "reason": {"code": "version", "actual": 38, "expected": PROTOCOL_VERSION},
        })]
    );
}

/// The live edit state of each input the fixture names, in the fixture's order and in
/// the `change_text` payload shape (UTF-16 selection and composing range).
fn input_states(tree: &Tree, expected: &Value) -> Value {
    let utf16 = |text: &str, offset: dekto_core::editing::ByteOffset| {
        dekto_core::editing::utf8_to_utf16(text, offset).0
    };
    json!(
        expected
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let node = id(entry["id"].as_u64().unwrap());
                let state = tree.edit_state(node).unwrap();
                let text = state.text();
                json!({
                    "id": node,
                    "text": text,
                    "revision": state.revision(),
                    "selection": {
                        "anchor": utf16(text, state.selection().anchor),
                        "head": utf16(text, state.selection().head),
                    },
                    "composing": state.marked_range().map(|range| json!({
                        "start": utf16(text, range.start),
                        "end": utf16(text, range.end),
                    })),
                })
            })
            .collect::<Vec<_>>()
    )
}

/// `set_input_state` replies of one commit as `[{id, reply}]` in ascending ID order.
fn replies(changes: &ChangeSet) -> Value {
    let mut replies: Vec<_> = changes
        .live
        .iter()
        .filter_map(|change| change.input_reply.map(|reply| (change.id, reply)))
        .collect();
    replies.sort_by_key(|(node, _)| *node);
    json!(
        replies
            .into_iter()
            .map(|(node, reply)| json!({
                "id": node,
                "reply": match reply {
                    InputReply::Ack => "ack",
                    InputReply::Resync => "resync",
                },
            }))
            .collect::<Vec<_>>()
    )
}
