use super::*;

#[test]
fn shared_fixture_outcomes() {
    for error in
        fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol")).unwrap()
    {
        let path = error.unwrap().path();
        if path.extension().is_none_or(|value| value != "json") {
            continue;
        }
        let fixture: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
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
            let result = tree.apply(decoded_batch);
            if let Some(error) = value.get("error") {
                assert_eq!(json!(result.unwrap_err()), *error, "{path:?}");
                assert_eq!(tree, before);
            } else {
                mirror.update(&tree, &result.unwrap());
                assert_eq!(snapshot(&tree), value["tree"], "{path:?}");
            }
            mirror.assert_matches(&tree);
            invariants(&tree);
        }
    }
}
