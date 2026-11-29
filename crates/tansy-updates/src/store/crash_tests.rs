//! The crash hook behind `crash_point!`, and the tests that stop an install after every
//! filesystem change it makes.
//!
//! `step` reports each completed change here. A test can ask for the n-th change to be a
//! crash: the store's root is copied as it is at that moment (what a crash would leave on
//! disk) and the change then reports an error, so the live store also shows what a plain
//! failure at that point leaves.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};

use super::*;
use crate::state::Trial;
use crate::test_support::{TestDirectory, package_with_sequence, trust};

#[derive(Default)]
struct Recorder {
    log: Vec<Operation>,
    crash: Option<Crash>,
}

struct Crash {
    at: usize,
    root: PathBuf,
    snapshot: PathBuf,
}

thread_local! {
    static RECORDER: RefCell<Recorder> = RefCell::new(Recorder::default());
}

/// Called by `step` after each change succeeds.
pub(super) fn reached(operation: Operation) -> Result<(), StoreError> {
    RECORDER.with_borrow_mut(|recorder| {
        let index = recorder.log.len();
        recorder.log.push(operation);
        if recorder
            .crash
            .as_ref()
            .is_some_and(|crash| crash.at == index)
        {
            let crash = recorder.crash.take().unwrap();
            copy_tree(&crash.root, &crash.snapshot);
            return Err(StoreError::Io {
                operation,
                error: io::Error::other("injected crash"),
            });
        }
        Ok(())
    })
}

/// Clears the log and arms a crash (or none) for what this thread does next.
pub(super) fn record(crash: Option<(usize, &Path, &Path)>) {
    RECORDER.with_borrow_mut(|recorder| {
        recorder.log.clear();
        recorder.crash = crash.map(|(at, root, snapshot)| Crash {
            at,
            root: root.to_path_buf(),
            snapshot: snapshot.to_path_buf(),
        });
    });
}

/// The changes recorded since [`record`].
pub(super) fn recorded() -> Vec<Operation> {
    RECORDER.with_borrow(|recorder| recorder.log.clone())
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            assert!(kind.is_file(), "the store holds only files and directories");
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The sorted entry names of `directory`.
pub(super) fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A store with package 6 current and package 7 on trial, plus the source of package 8.
struct Scenario {
    root: TestDirectory,
    sources: Vec<TestDirectory>,
    old: State,
    new: State,
}

impl Scenario {
    fn new() -> Self {
        let root = TestDirectory::new();
        let sources: Vec<_> = [6, 7, 8].into_iter().map(package_with_sequence).collect();
        let mut store = Store::open(root.path()).unwrap();
        store.install(sources[0].path(), &trust()).unwrap();
        store
            .write_state(State {
                current: Some(6),
                previous: None,
                trial: None,
                highest: 6,
            })
            .unwrap();
        store.install(sources[1].path(), &trust()).unwrap();
        let old = store.state().unwrap();
        assert_eq!(
            old,
            State {
                current: Some(6),
                previous: None,
                trial: Some(Trial {
                    sequence: 7,
                    launches: 0
                }),
                highest: 7,
            }
        );
        let new = State {
            trial: Some(Trial {
                sequence: 8,
                launches: 0,
            }),
            highest: 8,
            ..old
        };
        Self {
            root,
            sources,
            old,
            new,
        }
    }

    fn source(&self) -> &Path {
        self.sources[2].path()
    }
}

/// The changes one install of package 8 makes into the [`Scenario`] store.
fn reference_log() -> Vec<Operation> {
    let scenario = Scenario::new();
    let mut store = Store::open(scenario.root.path()).unwrap();
    record(None);
    let installed = store.install(scenario.source(), &trust()).unwrap();
    installed.collected.unwrap();
    recorded()
}

#[test]
fn an_install_makes_its_changes_in_crash_safe_order() {
    use Operation::{
        CreateDirectory, CreateFile, CreateStaging, Remove, RenameStaging, RenameState,
        SyncDirectory, SyncFile, SyncPackages, SyncRoot, SyncStaging, SyncState, WriteFile,
        WriteState,
    };
    let file = [CreateFile, WriteFile, SyncFile];
    let expected: Vec<Operation> = [
        vec![CreateStaging],
        // manifest.json, manifest.sig, bundle.js
        file.to_vec(),
        file.to_vec(),
        file.to_vec(),
        // assets/logo.png
        vec![CreateDirectory],
        file.to_vec(),
        // assets/icons/x.jpg
        vec![CreateDirectory],
        file.to_vec(),
        vec![
            SyncDirectory,
            SyncDirectory,
            SyncStaging,
            RenameStaging,
            SyncPackages,
        ],
        // The state: the leftover temp check, the temp file, then the rename.
        vec![
            Remove,
            WriteState,
            WriteState,
            SyncState,
            RenameState,
            SyncRoot,
        ],
        // Garbage collection removes package 7.
        vec![Remove],
    ]
    .concat();
    assert_eq!(reference_log(), expected);
}

#[test]
fn a_crash_after_any_install_step_leaves_the_old_state_or_the_new_one() {
    let log = reference_log();
    let renamed_at = log
        .iter()
        .position(|operation| *operation == Operation::RenameState)
        .unwrap();
    let gc_from = log
        .iter()
        .position(|operation| *operation == Operation::SyncRoot)
        .unwrap()
        + 1;
    for (at, operation) in log.iter().enumerate() {
        let scenario = Scenario::new();
        let snapshot = TestDirectory::new();
        let crash_copy = snapshot.path().join("store");
        let mut store = Store::open(scenario.root.path()).unwrap();
        record(Some((at, scenario.root.path(), &crash_copy)));
        let result = store.install(scenario.source(), &trust());
        let context = format!("crash after change {at} ({operation:?})");
        let state_written = at >= renamed_at;

        // What a plain failure at this point leaves in the live store.
        match &result {
            Ok(installed) => {
                assert!(at >= gc_from, "{context}");
                assert!(installed.collected.is_err(), "{context}");
            }
            Err(InstallError::Store(StoreError::Io { .. })) => assert!(at < gc_from, "{context}"),
            Err(other) => panic!("{context}: {other:?}"),
        }
        let expected = if state_written {
            scenario.new
        } else {
            scenario.old
        };
        assert_eq!(store.state().unwrap(), expected, "{context}");
        assert!(
            !names(scenario.root.path())
                .iter()
                .any(|name| name.starts_with(STAGING_PREFIX) || name == STATE_TEMP_FILE),
            "{context}"
        );
        if !state_written {
            assert_eq!(
                names(&scenario.root.path().join(PACKAGES_DIR)),
                ["6", "7"],
                "{context}"
            );
        }
        drop(store);

        // What a crash at this point leaves, after the next open.
        let mut reopened = Store::open(&crash_copy).unwrap();
        let state = reopened.state().unwrap();
        assert_eq!(state, expected, "{context}");
        for sequence in state.named() {
            let verified = reopened.package(sequence, &trust());
            assert!(
                verified.is_ok(),
                "{context}: package {sequence}: {verified:?}"
            );
        }
        let mut kept: Vec<String> = state.named().map(|sequence| sequence.to_string()).collect();
        kept.sort();
        assert_eq!(names(&crash_copy.join(PACKAGES_DIR)), kept, "{context}");
        assert!(
            !names(&crash_copy)
                .iter()
                .any(|name| name.starts_with(STAGING_PREFIX) || name == STATE_TEMP_FILE),
            "{context}"
        );
        let retried = reopened.install(scenario.source(), &trust());
        if state_written {
            assert!(
                matches!(
                    retried,
                    Err(InstallError::Stale {
                        sequence: 8,
                        highest: 8
                    })
                ),
                "{context}: {retried:?}"
            );
        } else {
            assert!(retried.is_ok(), "{context}: retry: {retried:?}");
            assert_eq!(reopened.state().unwrap(), scenario.new, "{context}");
            reopened.package(8, &trust()).unwrap();
        }
    }
}

#[test]
fn a_crash_while_writing_a_state_leaves_the_old_state_or_the_new_one() {
    let scenario = Scenario::new();
    let committed = State {
        current: Some(7),
        previous: Some(6),
        trial: None,
        highest: 7,
    };
    let log = {
        let copy = TestDirectory::new();
        copy_tree(scenario.root.path(), copy.path());
        let mut store = Store::open(copy.path()).unwrap();
        record(None);
        store.write_state(committed).unwrap();
        recorded()
    };
    let renamed_at = log
        .iter()
        .position(|operation| *operation == Operation::RenameState)
        .unwrap();
    for (at, operation) in log.iter().enumerate() {
        let root = TestDirectory::new();
        copy_tree(scenario.root.path(), root.path());
        let snapshot = TestDirectory::new();
        let crash_copy = snapshot.path().join("store");
        let mut store = Store::open(root.path()).unwrap();
        record(Some((at, root.path(), &crash_copy)));
        assert!(store.write_state(committed).is_err());
        drop(store);
        let reopened = Store::open(&crash_copy).unwrap();
        let expected = if at >= renamed_at {
            committed
        } else {
            scenario.old
        };
        assert_eq!(
            reopened.state().unwrap(),
            expected,
            "crash after change {at} ({operation:?})"
        );
        assert!(!crash_copy.join(STATE_TEMP_FILE).exists());
    }
}

#[test]
fn a_growing_source_file_is_copied_at_most_one_byte_past_its_size() {
    let scenario = Scenario::new();
    let declared = std::fs::metadata(scenario.source().join("bundle.js"))
        .unwrap()
        .len();
    let grown = vec![b'x'; 4 * install::COPY_BUFFER_BYTES];
    let mut contents = std::fs::read(scenario.source().join("bundle.js")).unwrap();
    contents.extend_from_slice(&grown);
    std::fs::write(scenario.source().join("bundle.js"), &contents).unwrap();
    let log = {
        let copy = TestDirectory::new();
        copy_tree(scenario.root.path(), copy.path());
        let mut store = Store::open(copy.path()).unwrap();
        record(None);
        assert!(matches!(
            store.install(scenario.source(), &trust()),
            Err(InstallError::Package(PackageError::Content {
                file: crate::PackageFile::Bundle,
                error: crate::ContentError::Longer
            }))
        ));
        recorded()
    };
    let last_write = log
        .iter()
        .rposition(|operation| *operation == Operation::WriteFile)
        .unwrap();
    let mut store = Store::open(scenario.root.path()).unwrap();
    let snapshot = TestDirectory::new();
    let crash_copy = snapshot.path().join("store");
    record(Some((last_write, scenario.root.path(), &crash_copy)));
    assert!(store.install(scenario.source(), &trust()).is_err());
    let staging = names(&crash_copy)
        .into_iter()
        .find(|name| name.starts_with(STAGING_PREFIX))
        .unwrap();
    let staged = std::fs::metadata(crash_copy.join(staging).join("bundle.js"))
        .unwrap()
        .len();
    assert_eq!(staged, declared + 1);
}
