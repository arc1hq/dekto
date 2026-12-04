use crate::limits::{
    COMPACT_SLACK_BYTES, ENTRY_OVERHEAD_BYTES, MAX_CALL_BYTES, MAX_ENTRIES, MAX_FILE_BYTES,
    MAX_KEY_BYTES, MAX_PENDING_BYTES, MAX_STORE_BYTES, Usage,
};
use crate::{FORMAT, HEADER, HEADER_BYTES, MAX_PAYLOAD_BYTES, StorageError};

#[test]
fn limits_keep_their_relations() {
    // The writer drops pending changes for a full rewrite past twice the store.
    assert_eq!(MAX_PENDING_BYTES, 2 * MAX_STORE_BYTES);
    // Every file the writer can leave (header, up to twice the live bytes and the slack
    // before it compacts) is readable, so a valid file is never classed as damage.
    const { assert!(HEADER_BYTES + 2 * MAX_STORE_BYTES + COMPACT_SLACK_BYTES < MAX_FILE_BYTES) };
    // A read of every key and value of a full store fits in one call.
    const { assert!(MAX_CALL_BYTES >= MAX_STORE_BYTES) };
    // Every entry costs at least its frame bytes (kind and two lengths), so a compacted
    // file of a full store is no larger than the store's charge plus its headers.
    const { assert!(ENTRY_OVERHEAD_BYTES >= 9) };
    const { assert!(MAX_KEY_BYTES < MAX_STORE_BYTES) };
    assert_eq!(MAX_PAYLOAD_BYTES, MAX_FILE_BYTES - HEADER_BYTES - 8);
}

#[test]
fn the_header_is_the_magic_and_the_format() {
    assert_eq!(FORMAT, 1);
    assert_eq!(&HEADER, b"DEKTOKV\n\x01\x00\x00\x00");
}

#[test]
fn error_codes_are_stable() {
    assert_eq!(
        StorageError::KeyTooLarge { bytes: 1025 }.code(),
        "too_large"
    );
    assert_eq!(StorageError::CallTooLarge { bytes: 1 }.code(), "too_large");
    assert_eq!(StorageError::StoreFull { bytes: 1 }.code(), "storage_full");
    assert_eq!(
        StorageError::TooManyKeys { entries: 1 }.code(),
        "storage_full"
    );
    assert_eq!(
        StorageError::KeyTooLarge { bytes: 1025 }.to_string(),
        "a key of 1025 bytes is longer than 1024 bytes"
    );
    assert_eq!(
        StorageError::TooManyKeys { entries: 65_537 }.to_string(),
        "the store would hold 65537 keys, more than 65536"
    );
}

#[test]
fn usage_charges_key_value_and_overhead() {
    assert_eq!(Usage::charge("ab", "cde"), 5 + ENTRY_OVERHEAD_BYTES);
    assert_eq!(Usage::charge("", ""), ENTRY_OVERHEAD_BYTES);
    let mut usage = Usage::default();
    usage.add("ab", "cde");
    usage.add("", "");
    assert_eq!(
        (usage.bytes(), usage.entries()),
        (5 + 2 * ENTRY_OVERHEAD_BYTES, 2)
    );
    usage.remove("ab", "cde");
    assert_eq!((usage.bytes(), usage.entries()), (ENTRY_OVERHEAD_BYTES, 1));
}

#[test]
fn usage_checks_the_store_limits_at_their_edges() {
    let mut usage = Usage::default();
    let value = "v".repeat(MAX_STORE_BYTES - ENTRY_OVERHEAD_BYTES - 1);
    usage.add("k", &value);
    assert_eq!(usage.bytes(), MAX_STORE_BYTES);
    assert_eq!(usage.check(), Ok(()));
    usage.remove("k", &value);
    usage.add("k", &format!("{value}v"));
    assert_eq!(
        usage.check(),
        Err(StorageError::StoreFull {
            bytes: MAX_STORE_BYTES + 1
        })
    );

    let mut usage = Usage::default();
    for _ in 0..MAX_ENTRIES {
        usage.add("", "");
    }
    assert_eq!(usage.check(), Ok(()));
    usage.add("", "");
    assert_eq!(
        usage.check(),
        Err(StorageError::TooManyKeys {
            entries: MAX_ENTRIES + 1
        })
    );
}
