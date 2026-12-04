use std::os::unix::fs::{PermissionsExt, symlink};
use std::time::Instant;

use super::crash_tests::{arm, recorded, reopen};
use super::*;
use crate::limits::{
    ENTRY_OVERHEAD_BYTES, MAX_ENTRIES, MAX_FILE_BYTES, MAX_KEY_BYTES, MAX_STORE_BYTES,
};
use crate::test_support::{TestDirectory, map_from, names, store_file};
use crate::{FrameError, HEADER_BYTES};

fn set<'a>(key: &'a str, value: &'a str) -> Change<'a> {
    Change::Set { key, value }
}

/// Every file the store writes stays within this many bytes.
const FILE_BOUND: usize = HEADER_BYTES + 2 * MAX_STORE_BYTES + COMPACT_SLACK_BYTES;

fn locked(directory: &Path) -> Store {
    match Store::open(directory).unwrap() {
        Opened::Locked { store, .. } => store,
        other => panic!("expected a locked store, got {other:?}"),
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_missing_directory_is_absent_and_nothing_is_created() {
    let parent = TestDirectory::new();
    let directory = parent.join("storage");
    assert!(matches!(Store::open(&directory).unwrap(), Opened::Absent));
    assert!(!directory.exists());
}

#[test]
fn create_makes_private_directories_and_the_first_write_makes_data() {
    let parent = TestDirectory::new();
    let directory = parent.join("app/storage");
    let mut store = Store::create(&directory).unwrap();
    assert_eq!(
        (mode(&parent.join("app")), mode(&directory)),
        (0o700, 0o700)
    );
    assert_eq!(store.append(false, &[]).unwrap(), Written::Nothing);
    assert_eq!(names(&directory), ["lock"]);
    assert_eq!(
        store.append(false, &[set("k", "v")]).unwrap(),
        Written::Compacted
    );
    assert_eq!(mode(&directory.join(DATA_FILE)), 0o600);
    // A clear alone is a batch too.
    assert_eq!(store.append(true, &[]).unwrap(), Written::Appended);
    assert_eq!(
        store.append(false, &[set("k2", "v2")]).unwrap(),
        Written::Appended
    );
    drop(store);
    assert_eq!(reopen(&directory), (map_from(&[("k2", "v2")]), None));
}

#[test]
fn a_second_open_gets_a_read_only_snapshot_and_writes_nothing() {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    store.append(false, &[set("a", "1")]).unwrap();
    // The first store's append in progress: half a frame at the end.
    let mut file = directory.read(DATA_FILE);
    let mut frame = Vec::new();
    encode_frame(&mut frame, false, [set("b", "2")]).unwrap();
    file.extend_from_slice(&frame[..frame.len() / 2]);
    directory.write(DATA_FILE, &file);
    directory.write(TEMP_FILE, b"another writer's rewrite");

    match Store::open(directory.path()).unwrap() {
        Opened::Busy { map } => assert_eq!(map, map_from(&[("a", "1")])),
        other => panic!("expected a busy store, got {other:?}"),
    }
    assert!(matches!(
        Store::create(directory.path()),
        Err(StoreError::Busy)
    ));
    assert_eq!(directory.read(DATA_FILE), file);
    assert_eq!(names(directory.path()), ["data", "data.tmp", "lock"]);
    drop(store);
    // Once the lock is free, the next open takes it.
    locked(directory.path());
}

#[test]
fn a_busy_open_of_a_missing_or_unusable_file_is_empty() {
    let directory = TestDirectory::new();
    let _store = Store::create(directory.path()).unwrap();
    assert!(matches!(
        Store::open(directory.path()).unwrap(),
        Opened::Busy { map } if map.is_empty()
    ));
    std::fs::create_dir(directory.join(DATA_FILE)).unwrap();
    assert!(matches!(
        Store::open(directory.path()).unwrap(),
        Opened::Busy { map } if map.is_empty()
    ));
}

#[test]
fn create_refuses_a_directory_that_holds_data_and_changes_nothing() {
    let directory = TestDirectory::new();
    drop(Store::create(directory.path()).unwrap());
    let file = store_file(&[(false, &[set("a", "1")])]);
    directory.write(DATA_FILE, &file);
    assert!(matches!(
        Store::create(directory.path()),
        Err(StoreError::Exists)
    ));
    assert_eq!(directory.read(DATA_FILE), file);
    // A dangling symlink is data this process never read too.
    std::fs::remove_file(directory.join(DATA_FILE)).unwrap();
    symlink(directory.join("nowhere"), directory.join(DATA_FILE)).unwrap();
    assert!(matches!(
        Store::create(directory.path()),
        Err(StoreError::Exists)
    ));
    // The refused create released the lock.
    locked(directory.path());
}

#[test]
fn create_removes_a_leftover_temp_file() {
    let directory = TestDirectory::new();
    directory.write(TEMP_FILE, b"a first write that never landed");
    drop(Store::create(directory.path()).unwrap());
    assert_eq!(names(directory.path()), ["lock"]);
}

#[test]
fn a_newer_format_is_left_untouched_with_or_without_the_lock() {
    let directory = TestDirectory::new();
    let mut file = b"DEKTOKV\n\x02\x00\x00\x00".to_vec();
    file.extend_from_slice(b"frames of a later format");
    directory.write(DATA_FILE, &file);
    directory.write(TEMP_FILE, b"a later rewrite");
    assert!(matches!(
        Store::open(directory.path()).unwrap(),
        Opened::Newer { format: 2 }
    ));
    let holder = files::open_directory(directory.path()).unwrap();
    let lock = files::take_lock(&holder).unwrap().unwrap();
    assert!(matches!(
        Store::open(directory.path()).unwrap(),
        Opened::Newer { format: 2 }
    ));
    drop(lock);
    // No lock is kept: a create gets it (and refuses the data it never read).
    assert!(matches!(
        Store::create(directory.path()),
        Err(StoreError::Exists)
    ));
    assert_eq!(directory.read(DATA_FILE), file);
    assert_eq!(directory.read(TEMP_FILE), b"a later rewrite");
}

#[test]
fn open_removes_a_leftover_temp_entry_without_following_it() {
    let outside = TestDirectory::new();
    outside.write("target", b"not the store's");
    let directory = TestDirectory::new();
    directory.write(TEMP_FILE, b"leftover");
    drop(locked(directory.path()));
    assert_eq!(names(directory.path()), ["lock"]);
    symlink(outside.join("target"), directory.join(TEMP_FILE)).unwrap();
    drop(locked(directory.path()));
    assert_eq!(names(directory.path()), ["lock"]);
    assert_eq!(outside.read("target"), b"not the store's");
    std::fs::create_dir(directory.join(TEMP_FILE)).unwrap();
    drop(locked(directory.path()));
    assert_eq!(names(directory.path()), ["lock"]);
    // A directory with entries is not the store's to empty.
    std::fs::create_dir(directory.join(TEMP_FILE)).unwrap();
    directory.write("data.tmp/inside", b"x");
    assert!(matches!(
        Store::open(directory.path()),
        Err(StoreError::Io {
            operation: FileOperation::RemoveTemp,
            ..
        })
    ));
    assert_eq!(directory.read("data.tmp/inside"), b"x");
}

#[test]
fn an_unusable_lock_file_is_reported() {
    let outside = TestDirectory::new();
    outside.write("target", b"");
    let directory = TestDirectory::new();
    symlink(outside.join("target"), directory.join(files::LOCK_FILE)).unwrap();
    assert!(matches!(
        Store::open(directory.path()),
        Err(StoreError::NotAFile { name: "lock" })
    ));
    assert!(matches!(
        Store::create(directory.path()),
        Err(StoreError::NotAFile { name: "lock" })
    ));
    std::fs::remove_file(directory.join(files::LOCK_FILE)).unwrap();
    std::fs::create_dir(directory.join(files::LOCK_FILE)).unwrap();
    assert!(matches!(
        Store::open(directory.path()),
        Err(StoreError::NotAFile { name: "lock" })
    ));
}

#[test]
fn a_storage_path_that_is_a_file_is_an_error() {
    let parent = TestDirectory::new();
    parent.write("storage", b"");
    let directory = parent.join("storage");
    assert!(matches!(
        Store::open(&directory),
        Err(StoreError::Io {
            operation: FileOperation::OpenDirectory,
            ..
        })
    ));
    assert!(matches!(
        Store::create(&directory),
        Err(StoreError::Io {
            operation: FileOperation::CreateDirectory,
            ..
        })
    ));
}

#[test]
fn a_data_symlink_is_set_aside_unfollowed_and_the_store_starts_empty() {
    let outside = TestDirectory::new();
    let foreign = store_file(&[(false, &[set("a", "1")])]);
    outside.write("store", &foreign);
    let directory = TestDirectory::new();
    symlink(outside.join("store"), directory.join(DATA_FILE)).unwrap();
    let repair = Repair {
        cause: RepairCause::NotAFile,
        keys: 0,
    };
    assert_eq!(reopen(directory.path()), (Map::new(), Some(repair)));
    assert_eq!(outside.read("store"), foreign);
    assert_eq!(
        std::fs::read_link(directory.join(BAD_FILE)).unwrap(),
        outside.join("store")
    );
    assert_eq!(directory.read(DATA_FILE), store_file(&[(true, &[])]));
    assert_eq!(reopen(directory.path()), (Map::new(), None));
}

#[test]
fn a_bad_entry_where_data_bad_goes_is_replaced_or_reported() {
    // An empty directory there is replaced, for a damaged file and for a directory.
    let directory = TestDirectory::new();
    directory.write(DATA_FILE, b"not a store");
    std::fs::create_dir(directory.join(BAD_FILE)).unwrap();
    let (map, repair) = reopen(directory.path());
    assert_eq!(
        (map, repair.map(|repair| repair.cause)),
        (Map::new(), Some(RepairCause::Damaged(Damage::Header)))
    );
    assert_eq!(directory.read(BAD_FILE), b"not a store");

    let directory = TestDirectory::new();
    std::fs::create_dir(directory.join(DATA_FILE)).unwrap();
    directory.write(BAD_FILE, b"an older bad file");
    assert_eq!(
        reopen(directory.path()).1.map(|repair| repair.cause),
        Some(RepairCause::NotAFile)
    );
    assert!(directory.join(BAD_FILE).is_dir());

    // A directory with entries there is reported, and data stays as it was.
    for data_is_a_directory in [false, true] {
        let directory = TestDirectory::new();
        if data_is_a_directory {
            std::fs::create_dir(directory.join(DATA_FILE)).unwrap();
        } else {
            directory.write(DATA_FILE, b"not a store");
        }
        std::fs::create_dir(directory.join(BAD_FILE)).unwrap();
        directory.write("data.bad/inside", b"x");
        assert!(matches!(
            Store::open(directory.path()),
            Err(StoreError::Io {
                operation: FileOperation::RemoveBad,
                ..
            })
        ));
        assert_eq!(names(directory.path()), ["data", "data.bad", "lock"]);
        assert_eq!(directory.join(DATA_FILE).is_dir(), data_is_a_directory);
    }
}

#[test]
fn a_huge_length_field_at_the_end_is_an_unfinished_write() {
    let directory = TestDirectory::new();
    let mut file = store_file(&[(false, &[set("a", "1")])]);
    file.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0x12, 0x34, 0x56, 0x78, 1, 2, 3]);
    directory.write(DATA_FILE, &file);
    let repair = Repair {
        cause: RepairCause::Unfinished,
        keys: 1,
    };
    assert_eq!(
        reopen(directory.path()),
        (map_from(&[("a", "1")]), Some(repair))
    );
    assert_eq!(directory.read(BAD_FILE), file);
}

#[test]
fn a_frame_that_does_not_decode_is_damage() {
    let directory = TestDirectory::new();
    let mut file = store_file(&[(false, &[set("a", "1")])]);
    // An empty payload passes its checksum (the CRC32 of no bytes is 0) but has no flags
    // byte; the frame after it shows it is no zero-filled tail.
    file.extend_from_slice(&[0; 8]);
    encode_frame(&mut file, false, [set("b", "2")]).unwrap();
    directory.write(DATA_FILE, &file);
    let repair = Repair {
        cause: RepairCause::Damaged(Damage::Malformed(FrameError::Short)),
        keys: 1,
    };
    assert_eq!(
        reopen(directory.path()),
        (map_from(&[("a", "1")]), Some(repair))
    );
    assert_eq!(directory.read(BAD_FILE), file);
}

#[test]
fn a_file_over_the_limit_is_damage_and_keeps_the_frames_within_it() {
    let directory = TestDirectory::new();
    let mut file = store_file(&[(false, &[set("a", "1")])]);
    file.resize(MAX_FILE_BYTES + 1, 0xff);
    directory.write(DATA_FILE, &file);
    let repair = Repair {
        cause: RepairCause::Damaged(Damage::TooLong),
        keys: 1,
    };
    assert_eq!(
        reopen(directory.path()),
        (map_from(&[("a", "1")]), Some(repair))
    );
    assert_eq!(directory.read(BAD_FILE).len(), MAX_FILE_BYTES + 1);
    assert!(directory.read(DATA_FILE).len() < 64);
}

#[test]
fn an_empty_data_file_is_an_unfinished_write() {
    let directory = TestDirectory::new();
    directory.write(DATA_FILE, b"");
    let repair = Repair {
        cause: RepairCause::Unfinished,
        keys: 0,
    };
    assert_eq!(reopen(directory.path()), (Map::new(), Some(repair)));
}

#[test]
fn every_truncation_reopens_to_the_longest_whole_frame_prefix() {
    let batches: [(bool, &[Change<'_>]); 3] = [
        (false, &[set("a", "1"), set("b", "2")]),
        (true, &[set("c", "3")]),
        (false, &[Change::Remove { key: "c" }, set("d", "")]),
    ];
    let states = [
        Map::new(),
        map_from(&[("a", "1"), ("b", "2")]),
        map_from(&[("c", "3")]),
        map_from(&[("d", "")]),
    ];
    let ends: Vec<usize> = (0..=batches.len())
        .map(|count| store_file(&batches[..count]).len())
        .collect();
    let file = store_file(&batches);
    for cut in 0..=file.len() {
        let directory = TestDirectory::new();
        let prefix = &file[..cut];
        directory.write(DATA_FILE, prefix);
        let whole = ends.iter().rposition(|&end| end <= cut);
        let expected = whole.map_or_else(Map::new, |frames| states[frames].clone());
        let repair = (!ends.contains(&cut)).then_some(Repair {
            cause: RepairCause::Unfinished,
            keys: expected.len(),
        });
        assert_eq!(reopen(directory.path()), (expected, repair), "cut at {cut}");
        if repair.is_some() {
            assert_eq!(directory.read(BAD_FILE), prefix);
        }
    }
}

#[test]
fn a_batch_past_a_limit_writes_nothing() {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    store.append(false, &[set("a", "1")]).unwrap();
    let file = directory.read(DATA_FILE);

    let longest = "k".repeat(MAX_KEY_BYTES);
    let longer = "k".repeat(MAX_KEY_BYTES + 1);
    assert!(matches!(
        store.append(false, &[set(&longer, "")]),
        Err(StoreError::Encode(EncodeError::KeyTooLarge { bytes: 1025 }))
    ));
    // "a" is charged 66 bytes; the new entry takes the store exactly to its limit, and one
    // byte more is refused.
    let filler = "v".repeat(MAX_STORE_BYTES - 66 - ENTRY_OVERHEAD_BYTES - 1);
    let over = format!("{filler}v");
    assert!(matches!(
        store.append(false, &[set("b", &over)]),
        Err(StoreError::Limit(StorageError::StoreFull { bytes })) if bytes == MAX_STORE_BYTES + 1
    ));
    let keys: Vec<String> = (0..MAX_ENTRIES).map(|index| index.to_string()).collect();
    let changes: Vec<Change<'_>> = keys.iter().map(|key| set(key, "")).collect();
    assert!(matches!(
        store.append(false, &changes),
        Err(StoreError::Limit(StorageError::TooManyKeys { entries })) if entries == MAX_ENTRIES + 1
    ));
    assert_eq!(directory.read(DATA_FILE), file);

    assert_eq!(
        store.append(false, &[set(&longest, "")]).unwrap(),
        Written::Appended
    );
    store
        .append(false, &[Change::Remove { key: &longest }])
        .unwrap();
    store.append(false, &[set("b", &filler)]).unwrap();
    drop(store);
    assert_eq!(
        reopen(directory.path()),
        (map_from(&[("a", "1"), ("b", &filler)]), None)
    );
}

#[test]
fn compact_refuses_a_map_past_a_limit_and_keeps_the_file() {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    store.append(false, &[set("a", "1")]).unwrap();
    let file = directory.read(DATA_FILE);
    let longer = "k".repeat(MAX_KEY_BYTES + 1);
    assert!(matches!(
        store.compact(map_from(&[(&longer, "")])),
        Err(StoreError::Limit(StorageError::KeyTooLarge { bytes: 1025 }))
    ));
    let over = "v".repeat(MAX_STORE_BYTES);
    assert!(matches!(
        store.compact(map_from(&[("b", &over)])),
        Err(StoreError::Limit(StorageError::StoreFull { .. }))
    ));
    assert_eq!(directory.read(DATA_FILE), file);
    assert_eq!(names(directory.path()), ["data", "lock"]);
}

#[test]
fn should_compact_at_its_edge() {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    assert!(store.should_compact(0, MAX_STORE_BYTES));
    store.append(false, &[set("a", "1")]).unwrap();
    let length = directory.read(DATA_FILE).len();
    let live = 1000;
    let room = HEADER_BYTES + 2 * live + COMPACT_SLACK_BYTES - length;
    assert!(!store.should_compact(room, live));
    assert!(store.should_compact(room + 1, live));
    // Lengths past any real file saturate rather than overflow.
    assert!(store.should_compact(usize::MAX, 0));
    assert!(!store.should_compact(0, usize::MAX));
}

#[test]
fn no_sequence_of_writes_passes_the_file_bound() {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    // Each value alone fills the store to its limit, so every frame is as large as a
    // batch within the limits gets.
    let values: Vec<String> = (b'a'..=b'e')
        .map(|letter| {
            char::from(letter)
                .to_string()
                .repeat(MAX_STORE_BYTES - ENTRY_OVERHEAD_BYTES - 1)
        })
        .collect();
    let mut written = Vec::new();
    for value in &values {
        written.push(store.append(true, &[set("k", value)]).unwrap());
        assert!(directory.read(DATA_FILE).len() <= FILE_BOUND);
    }
    // The second frame fits under the bound; the third, on a file just under it, makes
    // the store compact.
    assert_eq!(
        written,
        [
            Written::Compacted,
            Written::Appended,
            Written::Compacted,
            Written::Appended,
            Written::Compacted,
        ]
    );
    drop(store);
    let last = values.last().unwrap();
    assert_eq!(reopen(directory.path()), (map_from(&[("k", last)]), None));
}

#[test]
fn sync_flushes_the_file_when_there_is_one() {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    arm(Vec::new());
    store.sync().unwrap();
    assert_eq!(recorded(), []);
    store.append(false, &[set("a", "1")]).unwrap();
    arm(Vec::new());
    store.sync().unwrap();
    assert_eq!(recorded(), [FileOperation::SyncData]);
}

#[test]
fn repair_lines_name_the_cause_and_what_was_kept() {
    let line = |cause| Repair { cause, keys: 3 }.to_string();
    assert_eq!(
        line(RepairCause::Unfinished),
        "an unfinished write was dropped (3 keys kept); the file as found is data.bad"
    );
    assert_eq!(
        line(RepairCause::Damaged(Damage::Checksum)),
        "the file was damaged (a frame's checksum does not match its payload); kept what was readable (3 keys); the file as found is data.bad"
    );
    assert_eq!(
        line(RepairCause::NotAFile),
        "data was not a regular file; started empty; what was found is data.bad"
    );
    assert_eq!(
        StoreError::Io {
            operation: FileOperation::RenameTemp,
            error: std::io::Error::other("no"),
        }
        .to_string(),
        "replacing data failed: no"
    );
}

/// What opening a 5 MiB store costs (DESIGN §3.6). Run once in release:
/// `cargo test --release -p dekto-storage --lib -- --ignored --nocapture opening_a_5_mib_store`.
#[test]
#[ignore = "release-only observational measurement of opening a 5 MiB store"]
fn opening_a_5_mib_store() {
    let value = "v".repeat(1000);
    let keys: Vec<String> = (0..5 * 1024 * 1024 / (1000 + ENTRY_OVERHEAD_BYTES + 6))
        .map(|index| format!("key{index:06}"))
        .collect();
    let map: Map = keys
        .iter()
        .map(|key| (key.as_str().into(), value.as_str().into()))
        .collect();
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    store.compact(map.clone()).unwrap();
    drop(store);
    let compacted = directory.read(DATA_FILE).len();
    let start = Instant::now();
    let opened = locked(directory.path());
    let elapsed = start.elapsed();
    println!(
        "open of a compacted store: {} keys, {compacted} bytes, {elapsed:?}",
        keys.len()
    );
    // The same live data at the most file an append leaves before it compacts: every
    // value written twice.
    let mut store = opened;
    for key in &keys {
        store.append(false, &[set(key, &value)]).unwrap();
    }
    drop(store);
    let doubled = directory.read(DATA_FILE).len();
    let start = Instant::now();
    let (reopened, repair) = reopen(directory.path());
    let elapsed = start.elapsed();
    println!(
        "open of a {doubled}-byte file of {} frames: {elapsed:?}",
        keys.len() + 1
    );
    assert_eq!((reopened, repair), (map, None));
}
