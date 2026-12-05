//! The fault hook behind `fault!` and `torn!`, and the tests that stop an append, a
//! compaction and a repair at every filesystem change they make.
//!
//! `step` reports each change here just before and just after making it. A test arms
//! faults by the change's index: a crash copies the store directory as it is just before
//! the change (what a crash there would leave on disk) and fails the change; a tear writes
//! only some of a write's bytes. The live store then shows what a plain failure leaves.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};

use dekto_fs::testing::{Target, TreeKinds, copy_tree};

use super::*;
use crate::test_support::{TestDirectory, map_from, names, store_file};

/// Whether `step` is about to make a change or has just made it.
#[derive(Clone, Copy)]
pub(super) enum Phase {
    Before,
    After,
}

/// What an armed change does.
#[derive(Clone)]
pub(super) enum Fault {
    /// Copies `directory` to `snapshot` just before the change, then fails it unmade.
    Crash {
        directory: PathBuf,
        snapshot: PathBuf,
    },
    /// Fails the change unmade.
    Fail,
    /// Makes the change, then reports that it failed.
    FailAfter,
    /// Writes only the first `kept` bytes, then reports that the write failed.
    Tear { kept: usize },
}

#[derive(Default)]
struct Recorder {
    log: Vec<FileOperation>,
    faults: Vec<(usize, Fault)>,
}

impl Recorder {
    fn fault(&self, index: usize) -> Option<Fault> {
        self.faults
            .iter()
            .find(|(at, _)| *at == index)
            .map(|(_, fault)| fault.clone())
    }
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// Called by `step` just before and just after each change.
pub(super) fn reached(operation: FileOperation, phase: Phase) -> Result<(), StoreError> {
    RECORDER.with_borrow_mut(|recorder| {
        if let Phase::Before = phase {
            recorder.log.push(operation);
        }
        let fails = match (phase, recorder.fault(recorder.log.len() - 1)) {
            (
                Phase::Before,
                Some(Fault::Crash {
                    directory,
                    snapshot,
                }),
            ) => {
                copy_tree(&directory, &snapshot, TreeKinds::Any, Target::New).unwrap();
                true
            }
            (Phase::Before, Some(Fault::Fail))
            | (Phase::After, Some(Fault::FailAfter | Fault::Tear { .. })) => true,
            _ => false,
        };
        if fails {
            Err(StoreError::Io {
                operation,
                error: io::Error::other("injected fault"),
            })
        } else {
            Ok(())
        }
    })
}

/// The bytes a write step writes: all of them unless a tear is armed for it.
pub(super) fn torn(_operation: FileOperation, bytes: &[u8]) -> &[u8] {
    RECORDER.with_borrow(|recorder| match recorder.fault(recorder.log.len() - 1) {
        Some(Fault::Tear { kept }) => &bytes[..kept],
        _ => bytes,
    })
}

/// Clears the log and arms `faults` for what this thread does next.
pub(super) fn arm(faults: Vec<(usize, Fault)>) {
    RECORDER.with_borrow_mut(|recorder| {
        recorder.log.clear();
        recorder.faults = faults;
    });
}

/// The changes made since [`arm`].
pub(super) fn recorded() -> Vec<FileOperation> {
    RECORDER.with_borrow(|recorder| recorder.log.clone())
}

/// A crash just before the `at`-th change, copying `directory` to `snapshot`.
fn crash(at: usize, directory: &Path, snapshot: &Path) -> (usize, Fault) {
    let fault = Fault::Crash {
        directory: directory.to_path_buf(),
        snapshot: snapshot.to_path_buf(),
    };
    (at, fault)
}

/// Opens `directory` with the lock and returns what it holds and the repair it made.
pub(super) fn reopen(directory: &Path) -> (Map, Option<Repair>) {
    match Store::open(directory).unwrap() {
        Opened::Locked { map, repair, .. } => (map, repair),
        other => panic!("expected a locked store, got {other:?}"),
    }
}

fn set<'a>(key: &'a str, value: &'a str) -> Change<'a> {
    Change::Set { key, value }
}

const OLD: &[(&str, &str)] = &[("a", "1"), ("b", "2")];

/// A batch that turns [`OLD`] into [`new_map`].
fn new_batch() -> Vec<Change<'static>> {
    vec![set("b", "two"), Change::Remove { key: "a" }, set("c", "3")]
}

fn new_map() -> Map {
    map_from(&[("b", "two"), ("c", "3")])
}

/// A store in a fresh directory holding [`OLD`] in a file of two appended frames.
fn old_store() -> (TestDirectory, Store) {
    let directory = TestDirectory::new();
    let mut store = Store::create(directory.path()).unwrap();
    assert_eq!(
        store.append(false, &[set("a", "1")]).unwrap(),
        Written::Compacted
    );
    assert_eq!(
        store.append(false, &[set("b", "2")]).unwrap(),
        Written::Appended
    );
    (directory, store)
}

#[test]
fn an_append_crashed_at_every_change_reopens_to_the_old_or_the_new_state() {
    let (directory, mut store) = old_store();
    arm(Vec::new());
    assert_eq!(
        store.append(false, &new_batch()).unwrap(),
        Written::Appended
    );
    let steps = recorded();
    assert_eq!(steps, [FileOperation::WriteFrame, FileOperation::SyncFrame]);
    drop(store);
    assert_eq!(reopen(directory.path()), (new_map(), None));

    for (at, &operation) in steps.iter().enumerate() {
        let (directory, mut store) = old_store();
        let crashed = TestDirectory::new();
        let snapshot = crashed.join("crash");
        arm(vec![crash(at, directory.path(), &snapshot)]);
        let error = store.append(false, &new_batch()).unwrap_err();
        assert!(
            matches!(error, StoreError::Io { operation: reported, .. } if reported == operation),
            "{error:?}"
        );
        drop(store);
        // Only bytes the append wrote before the crash survive it.
        let expected = if operation == FileOperation::WriteFrame {
            map_from(OLD)
        } else {
            new_map()
        };
        assert_eq!(
            reopen(&snapshot),
            (expected, None),
            "crash before {operation:?}"
        );
        // The live store saw a plain failure, cut the append back and kept the old state.
        assert_eq!(reopen(directory.path()), (map_from(OLD), None));
    }
}

#[test]
fn an_append_torn_at_every_byte_reopens_to_the_old_state_and_keeps_the_torn_file() {
    let mut frame = Vec::new();
    encode_frame(&mut frame, false, new_batch()).unwrap();
    for kept in 0..frame.len() {
        let (directory, mut store) = old_store();
        let old_file = directory.read(DATA_FILE);
        let crashed = TestDirectory::new();
        let snapshot = crashed.join("crash");
        // A crash just before the cut-back leaves the torn bytes on disk.
        arm(vec![
            (0, Fault::Tear { kept }),
            crash(1, directory.path(), &snapshot),
        ]);
        store.append(false, &new_batch()).unwrap_err();
        assert_eq!(
            recorded(),
            [FileOperation::WriteFrame, FileOperation::Truncate]
        );
        drop(store);
        let torn_file = [old_file.as_slice(), &frame[..kept]].concat();
        assert_eq!(std::fs::read(snapshot.join(DATA_FILE)).unwrap(), torn_file);
        let repair = (kept > 0).then_some(Repair {
            cause: RepairCause::Unfinished,
            keys: 2,
        });
        assert_eq!(reopen(&snapshot), (map_from(OLD), repair), "{kept} bytes");
        if kept > 0 {
            assert_eq!(std::fs::read(snapshot.join(BAD_FILE)).unwrap(), torn_file);
        }
        // The repaired file is clean.
        assert_eq!(reopen(&snapshot), (map_from(OLD), None));
    }
}

#[test]
fn a_zero_filled_tail_is_repaired_as_an_unfinished_write() {
    for zeros in [1, 7, 8, 9, 40] {
        let (directory, store) = old_store();
        drop(store);
        let mut file = directory.read(DATA_FILE);
        file.resize(file.len() + zeros, 0);
        directory.write(DATA_FILE, &file);
        let repair = Repair {
            cause: RepairCause::Unfinished,
            keys: 2,
        };
        assert_eq!(reopen(directory.path()), (map_from(OLD), Some(repair)));
        assert_eq!(directory.read(BAD_FILE), file);
    }
}

#[test]
fn a_compaction_crashed_at_every_change_reopens_to_the_old_or_the_new_state() {
    let (directory, mut store) = old_store();
    arm(Vec::new());
    store.compact(new_map()).unwrap();
    let steps = recorded();
    assert_eq!(
        steps,
        [
            FileOperation::RemoveTemp,
            FileOperation::CreateTemp,
            FileOperation::WriteTemp,
            FileOperation::SyncTemp,
            FileOperation::RenameTemp,
            FileOperation::SyncDirectory,
        ]
    );
    drop(store);
    assert_eq!(reopen(directory.path()), (new_map(), None));

    for (at, &operation) in steps.iter().enumerate() {
        let (directory, mut store) = old_store();
        let crashed = TestDirectory::new();
        let snapshot = crashed.join("crash");
        arm(vec![crash(at, directory.path(), &snapshot)]);
        store.compact(new_map()).unwrap_err();
        drop(store);
        let renamed = operation == FileOperation::SyncDirectory;
        let expected = if renamed { new_map() } else { map_from(OLD) };
        assert_eq!(
            reopen(&snapshot),
            (expected, None),
            "crash before {operation:?}"
        );
        // The open removed any data.tmp the crash left.
        assert_eq!(names(&snapshot), ["data", "lock"]);
    }
}

#[test]
fn an_append_past_the_bound_compacts_with_the_same_changes() {
    let (directory, mut store) = old_store();
    // The frame alone passes the bound for a store of one small entry.
    let value = "v".repeat(COMPACT_SLACK_BYTES + 4096);
    arm(Vec::new());
    assert_eq!(
        store
            .append(false, &[set("a", &value), Change::Remove { key: "a" }])
            .unwrap(),
        Written::Compacted
    );
    assert_eq!(
        recorded()[..2],
        [FileOperation::RemoveTemp, FileOperation::CreateTemp]
    );
    drop(store);
    assert_eq!(reopen(directory.path()), (map_from(&[("b", "2")]), None));
}

#[test]
fn a_failed_compaction_keeps_the_old_file_and_state() {
    for at in 0..5 {
        let (directory, mut store) = old_store();
        arm(vec![(at, Fault::Fail)]);
        store.compact(new_map()).unwrap_err();
        // The store still writes against the old state, into the old file.
        arm(Vec::new());
        assert_eq!(
            store.append(false, &[set("d", "4")]).unwrap(),
            Written::Appended
        );
        drop(store);
        assert_eq!(
            reopen(directory.path()),
            (map_from(&[("a", "1"), ("b", "2"), ("d", "4")]), None)
        );
        assert_eq!(names(directory.path()), ["data", "lock"]);
    }
}

/// A batch that passes the compaction bound of a small store and leaves it unchanged.
fn large_no_op(value: &str) -> [Change<'_>; 2] {
    [set("large", value), Change::Remove { key: "large" }]
}

#[test]
fn a_failure_after_the_rename_keeps_the_new_file_and_state() {
    let value = "v".repeat(COMPACT_SLACK_BYTES + 4096);
    for by_append in [false, true] {
        for fault in [Fault::Fail, Fault::FailAfter] {
            let (directory, mut store) = old_store();
            arm(vec![(5, fault)]);
            let error = if by_append {
                let mut batch = new_batch();
                batch.extend(large_no_op(&value));
                store.append(false, &batch).unwrap_err()
            } else {
                store.compact(new_map()).unwrap_err()
            };
            assert!(matches!(
                error,
                StoreError::Io {
                    operation: FileOperation::SyncDirectory,
                    ..
                }
            ));
            // Later writes go to the new file, against the new state, and so does the
            // next compaction, which writes the store's whole view.
            arm(Vec::new());
            assert_eq!(
                store.append(false, &[set("d", "4")]).unwrap(),
                Written::Appended
            );
            assert_eq!(
                store.append(false, &large_no_op(&value)).unwrap(),
                Written::Compacted
            );
            drop(store);
            assert_eq!(
                reopen(directory.path()),
                (map_from(&[("b", "two"), ("c", "3"), ("d", "4")]), None)
            );
        }
    }
}

#[test]
fn an_append_that_fails_after_its_bytes_are_written_is_cut_back() {
    let (directory, mut store) = old_store();
    let old_file = directory.read(DATA_FILE);
    arm(vec![(1, Fault::FailAfter)]);
    let error = store.append(false, &new_batch()).unwrap_err();
    assert!(matches!(
        error,
        StoreError::Io {
            operation: FileOperation::SyncFrame,
            ..
        }
    ));
    assert_eq!(directory.read(DATA_FILE), old_file);
    // Writing the same changes again is the retry.
    arm(Vec::new());
    assert_eq!(
        store.append(false, &new_batch()).unwrap(),
        Written::Appended
    );
    drop(store);
    assert_eq!(reopen(directory.path()), (new_map(), None));
}

#[test]
fn an_append_that_cannot_be_cut_back_is_followed_by_a_compaction() {
    let (directory, mut store) = old_store();
    let old_length = directory.read(DATA_FILE).len();
    let large = "x".repeat(1000);
    // Most of a large frame lands and the cut-back fails, so stray bytes follow the end.
    arm(vec![(0, Fault::Tear { kept: 900 }), (1, Fault::Fail)]);
    store.append(false, &[set("big", &large)]).unwrap_err();
    assert_eq!(directory.read(DATA_FILE).len(), old_length + 900);
    // A smaller frame written where the file ends would leave the rest of the stray bytes
    // after it, a damaged tail; the store rewrites the file instead.
    arm(Vec::new());
    assert_eq!(
        store.append(false, &[set("d", "4")]).unwrap(),
        Written::Compacted
    );
    assert_eq!(
        store.append(false, &[set("e", "5")]).unwrap(),
        Written::Appended
    );
    drop(store);
    let expected = map_from(&[("a", "1"), ("b", "2"), ("d", "4"), ("e", "5")]);
    assert_eq!(reopen(directory.path()), (expected, None));
}

/// A store directory whose file holds two good frames, then one with a bad checksum and a
/// good one after it.
fn damaged() -> TestDirectory {
    let directory = TestDirectory::new();
    let good = store_file(&[(false, &[set("a", "1")]), (false, &[set("b", "2")])]);
    let mut file = store_file(&[
        (false, &[set("a", "1")]),
        (false, &[set("b", "2")]),
        (false, &[set("c", "3")]),
        (false, &[set("d", "4")]),
    ]);
    // The first payload byte of the third frame: its flags.
    file[good.len() + 8] ^= 0x80;
    directory.write(DATA_FILE, &file);
    directory
}

#[test]
fn a_repair_crashed_at_every_change_reopens_to_the_readable_prefix() {
    let expected = map_from(OLD);
    let repair = Repair {
        cause: RepairCause::Damaged(Damage::Checksum),
        keys: 2,
    };
    let directory = damaged();
    let file = directory.read(DATA_FILE);
    arm(Vec::new());
    assert_eq!(reopen(directory.path()), (expected.clone(), Some(repair)));
    let steps = recorded();
    assert_eq!(
        steps,
        [
            FileOperation::RemoveTemp,
            FileOperation::RemoveTemp,
            FileOperation::CreateTemp,
            FileOperation::WriteTemp,
            FileOperation::SyncTemp,
            FileOperation::RemoveBad,
            FileOperation::SetAside,
            FileOperation::RenameTemp,
            FileOperation::SyncDirectory,
        ]
    );
    assert_eq!(directory.read(BAD_FILE), file);

    for (at, &operation) in steps.iter().enumerate() {
        let directory = damaged();
        let crashed = TestDirectory::new();
        let snapshot = crashed.join("crash");
        arm(vec![crash(at, directory.path(), &snapshot)]);
        Store::open(directory.path()).unwrap_err();
        // Until the rename, data is the damaged file and the next open repairs it again.
        let renamed = operation == FileOperation::SyncDirectory;
        let again = (!renamed).then_some(repair);
        assert_eq!(
            reopen(&snapshot),
            (expected.clone(), again),
            "crash before {operation:?}"
        );
        assert_eq!(std::fs::read(snapshot.join(BAD_FILE)).unwrap(), file);
    }
}

#[test]
fn a_repair_of_a_directory_crashed_at_every_change_reopens_empty() {
    let make = || {
        let directory = TestDirectory::new();
        std::fs::create_dir(directory.join(DATA_FILE)).unwrap();
        directory.write("data/inside", b"kept");
        directory
    };
    let directory = make();
    arm(Vec::new());
    let repair = Repair {
        cause: RepairCause::NotAFile,
        keys: 0,
    };
    assert_eq!(reopen(directory.path()), (Map::new(), Some(repair)));
    let steps = recorded();
    let set_aside = steps
        .iter()
        .position(|&step| step == FileOperation::SetAside)
        .unwrap();
    assert_eq!(directory.read("data.bad/inside"), b"kept");

    for (at, &operation) in steps.iter().enumerate() {
        let directory = make();
        let crashed = TestDirectory::new();
        let snapshot = crashed.join("crash");
        arm(vec![crash(at, directory.path(), &snapshot)]);
        Store::open(directory.path()).unwrap_err();
        // Before the move the directory is repaired again; after it there is no data until
        // the rename, which is an empty store, as after.
        let again = (at <= set_aside).then_some(repair);
        assert_eq!(
            reopen(&snapshot),
            (Map::new(), again),
            "crash before {operation:?}"
        );
    }
}
