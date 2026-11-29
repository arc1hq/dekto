use super::*;

#[test]
fn reverse_dns_names_are_app_ids() {
    for text in [
        "com.example.notes",
        "a.b",
        "dev.tansy.test",
        "x1.y-2.z",
        "0.9",
        &format!("{}.b", "a".repeat(MAX_APP_LABEL_LENGTH)),
    ] {
        assert_eq!(AppId::new(text).unwrap().as_str(), text);
    }
    // 4 labels of 63 and 3 dots: exactly the length limit.
    let longest = [
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(61),
    ]
    .join(".");
    assert_eq!(longest.len(), MAX_APP_ID_LENGTH);
    assert!(AppId::new(&longest).is_ok());
}

#[test]
fn every_rule_refuses_with_its_error() {
    let too_long = [
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(62),
    ]
    .join(".");
    assert_eq!(too_long.len(), MAX_APP_ID_LENGTH + 1);
    for (text, error) in [
        (too_long.as_str(), AppIdError::Length),
        ("", AppIdError::Labels),
        ("notes", AppIdError::Labels),
        ("com..notes", AppIdError::Label),
        (".com.notes", AppIdError::Label),
        ("com.notes.", AppIdError::Label),
        ("com.Example", AppIdError::Label),
        ("com.-notes", AppIdError::Label),
        ("com.notes-", AppIdError::Label),
        ("com.no_tes", AppIdError::Label),
        ("com.no tes", AppIdError::Label),
        ("com.nötes", AppIdError::Label),
        (
            &format!("{}.b", "a".repeat(MAX_APP_LABEL_LENGTH + 1)),
            AppIdError::Label,
        ),
    ] {
        assert_eq!(AppId::new(text), Err(error), "{text:?}");
    }
}
