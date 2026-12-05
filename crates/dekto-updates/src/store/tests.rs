use std::path::Path;

use super::crash_tests::{names, record, recorded};
use super::*;
use crate::state::Trial;
use crate::test_support::{BUNDLE, NOTHING_EMBEDDED, TestDirectory, package_with_sequence, trust};
use crate::{ContentError, PackageFile};

pub(super) fn packages(root: &TestDirectory) -> Vec<String> {
    names(&root.path().join(PACKAGES_DIR))
}

pub(super) fn trial(sequence: u64) -> Trial {
    Trial {
        sequence,
        launches: 0,
    }
}

/// Installs each sequence in turn, committing all but the last as `current`, the one
/// before as `previous`.
pub(super) fn store_with(root: &TestDirectory, sequences: &[u64]) -> Store {
    let mut store = Store::open(root.path()).unwrap();
    let mut state = State::EMPTY;
    for (index, sequence) in sequences.iter().enumerate() {
        let source = package_with_sequence(*sequence);
        store
            .install(source.path(), &trust(), NOTHING_EMBEDDED)
            .unwrap();
        if index + 1 < sequences.len() {
            state = State {
                current: Some(*sequence),
                previous: state.current,
                trial: None,
                highest: *sequence,
            };
            store.write_state(state).unwrap();
        }
    }
    store
}

#[test]
fn opening_an_empty_root_creates_the_layout_and_an_empty_state() {
    let parent = TestDirectory::new();
    let root = parent.path().join("updates");
    let store = Store::open(&root).unwrap();
    assert_eq!(store.root(), root);
    assert!(matches!(store.loaded(), LoadedState::Absent));
    assert_eq!(store.state().unwrap(), State::EMPTY);
    assert_eq!(names(&root), [LOCK_FILE, PACKAGES_DIR]);
    assert!(names(&root.join(PACKAGES_DIR)).is_empty());
}

#[test]
fn an_install_copies_exactly_the_listed_files_and_puts_the_package_on_trial() {
    let root = TestDirectory::new();
    let source = package_with_sequence(7);
    source.write("assets/unlisted.png", b"x");
    source.write("notes.txt", b"x");
    let mut store = Store::open(root.path()).unwrap();
    let installed = store
        .install(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap();
    assert_eq!(installed.sequence, 7);
    installed.collected.unwrap();
    let expected = State {
        current: None,
        previous: None,
        trial: Some(trial(7)),
        highest: 7,
    };
    assert_eq!(store.state().unwrap(), expected);
    assert_eq!(
        std::fs::read(root.path().join(STATE_FILE)).unwrap(),
        expected.encode()
    );
    let installed = root.path().join(PACKAGES_DIR).join("7");
    assert_eq!(
        names(&installed),
        ["assets", "bundle.js", "manifest.json", "manifest.sig"]
    );
    assert_eq!(names(&installed.join("assets")), ["icons", "logo.png"]);
    for path in [
        "manifest.json",
        "manifest.sig",
        "bundle.js",
        "assets/logo.png",
        "assets/icons/x.jpg",
    ] {
        assert_eq!(
            std::fs::read(installed.join(path)).unwrap(),
            std::fs::read(source.path().join(path)).unwrap(),
            "{path}"
        );
    }
    let verified = store.package(7, &trust()).unwrap();
    assert_eq!(verified.sequence(), 7);
    assert_eq!(verified.directory().path(), installed);
    drop(store);
    let reopened = Store::open(root.path()).unwrap();
    assert!(matches!(reopened.loaded(), LoadedState::Read(state) if *state == expected));
}

#[test]
fn a_sequence_not_above_highest_is_refused_before_anything_is_copied() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[7]);
    let state = std::fs::read(root.path().join(STATE_FILE)).unwrap();
    for sequence in [7, 6, 0] {
        let source = package_with_sequence(sequence);
        record(None);
        assert!(matches!(
            store.install(source.path(), &trust(), NOTHING_EMBEDDED),
            Err(InstallError::Stale { sequence: found, highest: 7, embedded: NOTHING_EMBEDDED }) if found == sequence
        ));
        assert!(
            recorded().is_empty(),
            "sequence {sequence} changed the store"
        );
    }
    assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), state);
    assert_eq!(packages(&root), ["7"]);
}

#[test]
fn a_tampered_source_aborts_the_install_and_leaves_the_store_as_it_was() {
    let mut longer = BUNDLE.to_vec();
    longer.push(b' ');
    let mut altered = BUNDLE.to_vec();
    altered[0] ^= 1;
    let cases = [
        (altered, ContentError::Digest),
        (longer, ContentError::Longer),
        (BUNDLE[..BUNDLE.len() - 1].to_vec(), ContentError::Shorter),
    ];
    for (bundle, expected) in cases {
        let root = TestDirectory::new();
        let mut store = store_with(&root, &[7]);
        let state = std::fs::read(root.path().join(STATE_FILE)).unwrap();
        let source = package_with_sequence(8);
        source.write("bundle.js", &bundle);
        let result = store.install(source.path(), &trust(), NOTHING_EMBEDDED);
        let Err(InstallError::Package(PackageError::Content {
            file: PackageFile::Bundle,
            error,
        })) = result
        else {
            panic!("expected a content error, got {result:?}");
        };
        assert_eq!(
            std::mem::discriminant(&error),
            std::mem::discriminant(&expected)
        );
        assert_eq!(names(root.path()), [LOCK_FILE, PACKAGES_DIR, STATE_FILE]);
        assert_eq!(packages(&root), ["7"]);
        assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), state);
        assert_eq!(store.state().unwrap().highest, 7);
    }
}

#[test]
fn a_source_that_fails_verification_installs_nothing() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = package_with_sequence(7);
    source.remove("assets/logo.png");
    assert!(matches!(
        store.install(source.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Package(PackageError::Open {
            file: PackageFile::Asset(0),
            error: OpenError::Missing
        }))
    ));
    source.write("manifest.sig", b"not a signature");
    record(None);
    assert!(matches!(
        store.install(source.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Package(PackageError::Verify(_)))
    ));
    assert!(recorded().is_empty());
    assert_eq!(names(root.path()), [LOCK_FILE, PACKAGES_DIR]);
    assert!(packages(&root).is_empty());
    assert!(matches!(store.loaded(), LoadedState::Absent));
}

#[test]
fn a_newer_install_replaces_an_untried_package_which_is_collected() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[6]);
    let state = store.state().unwrap();
    assert_eq!(state.trial, Some(trial(6)));
    let source = package_with_sequence(8);
    store
        .install(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap()
        .collected
        .unwrap();
    assert_eq!(
        store.state().unwrap(),
        State {
            current: None,
            previous: None,
            trial: Some(trial(8)),
            highest: 8,
        }
    );
    assert_eq!(packages(&root), ["8"]);
}

#[test]
fn gc_keeps_what_the_state_names_and_removes_everything_else() {
    let root = TestDirectory::new();
    let store = store_with(&root, &[5, 6, 7]);
    assert_eq!(
        store.state().unwrap(),
        State {
            current: Some(6),
            previous: Some(5),
            trial: Some(trial(7)),
            highest: 7,
        }
    );
    let outside = TestDirectory::new();
    outside.write("keep.txt", b"keep");
    let packages_dir = root.path().join(PACKAGES_DIR);
    for junk in ["4", "007", "+7", "deep/a/b/c"] {
        std::fs::create_dir_all(packages_dir.join(junk)).unwrap();
    }
    std::fs::write(packages_dir.join("deep/a/b/c/file"), b"x").unwrap();
    std::fs::write(packages_dir.join("notes.txt"), b"x").unwrap();
    std::os::unix::fs::symlink(outside.path(), packages_dir.join("9")).unwrap();
    std::os::unix::fs::symlink(outside.path(), packages_dir.join("deep/a/link")).unwrap();
    std::fs::create_dir_all(root.path().join("staging-left/assets")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("staging-left/assets/out"))
        .unwrap();
    store.gc().unwrap();
    assert_eq!(packages(&root), ["5", "6", "7"]);
    assert_eq!(names(root.path()), [LOCK_FILE, PACKAGES_DIR, STATE_FILE]);
    assert_eq!(names(outside.path()), ["keep.txt"]);
    for sequence in [5, 6, 7] {
        store.package(sequence, &trust()).unwrap();
    }
}

#[test]
fn opening_removes_leftovers_and_unnamed_packages() {
    let root = TestDirectory::new();
    drop(store_with(&root, &[6, 7]));
    let outside = TestDirectory::new();
    outside.write("keep.txt", b"keep");
    std::fs::create_dir_all(root.path().join("staging-1-2-3/assets")).unwrap();
    std::fs::write(root.path().join("staging-1-2-3/bundle.js"), b"x").unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("staging-link")).unwrap();
    std::fs::write(root.path().join(STATE_TEMP_FILE), b"{").unwrap();
    std::fs::create_dir(root.path().join(PACKAGES_DIR).join("8")).unwrap();
    let store = Store::open(root.path()).unwrap();
    assert_eq!(names(root.path()), [LOCK_FILE, PACKAGES_DIR, STATE_FILE]);
    assert_eq!(packages(&root), ["6", "7"]);
    assert_eq!(names(outside.path()), ["keep.txt"]);
    assert_eq!(store.state().unwrap().trial, Some(trial(7)));
}

#[test]
fn a_second_store_on_one_root_is_busy_and_removes_nothing() {
    let root = TestDirectory::new();
    let first = Store::open(root.path()).unwrap();
    let in_progress = root.path().join("staging-in-progress");
    std::fs::create_dir(&in_progress).unwrap();
    assert!(matches!(Store::open(root.path()), Err(StoreError::Busy)));
    assert!(in_progress.exists());
    drop(first);
    let second = Store::open(root.path()).unwrap();
    assert!(!in_progress.exists());
    drop(second);
}

/// A child process spawned while a store is open shares its lock's open file until the
/// child's exec closes it; a copy of the descriptor in this process stands in for one.
#[test]
fn a_dropped_lock_is_released_while_a_copy_of_its_descriptor_lives() {
    let root = TestDirectory::new();
    let lock = take_lock(&PackageDir::open(root.path()).unwrap()).unwrap();
    let shared = lock.duplicate_descriptor().unwrap();
    drop(lock);
    drop(Store::open(root.path()).expect("released when the lock drops"));
    drop(shared);
}

#[test]
fn a_corrupt_state_is_reported_and_blocks_install_and_gc_until_a_state_is_written() {
    let root = TestDirectory::new();
    drop(store_with(&root, &[7]));
    std::fs::write(root.path().join(STATE_FILE), b"{\"format\":1}").unwrap();
    std::fs::create_dir(root.path().join(PACKAGES_DIR).join("3")).unwrap();
    let mut store = Store::open(root.path()).unwrap();
    assert!(matches!(
        store.loaded(),
        LoadedState::Corrupt(StateError::Missing { .. })
    ));
    assert!(store.state().is_err());
    assert_eq!(
        packages(&root),
        ["3", "7"],
        "a corrupt state collects nothing"
    );
    let source = package_with_sequence(8);
    assert!(matches!(
        store.install(source.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Store(StoreError::StateUnreadable))
    ));
    assert!(matches!(store.gc(), Err(StoreError::StateUnreadable)));
    assert_eq!(packages(&root), ["3", "7"]);
    store.write_state(State::EMPTY).unwrap();
    store
        .install(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap()
        .collected
        .unwrap();
    assert_eq!(packages(&root), ["8"]);
}

#[test]
fn an_unreadable_state_file_is_corrupt_not_absent() {
    let root = TestDirectory::new();
    drop(Store::open(root.path()).unwrap());
    let outside = TestDirectory::new();
    outside.write("state.json", &State::EMPTY.encode());
    std::os::unix::fs::symlink(
        outside.path().join("state.json"),
        root.path().join(STATE_FILE),
    )
    .unwrap();
    let store = Store::open(root.path()).unwrap();
    assert!(matches!(
        store.loaded(),
        LoadedState::Corrupt(StateError::Open(OpenError::Symlink))
    ));
    drop(store);
    std::fs::remove_file(root.path().join(STATE_FILE)).unwrap();
    std::fs::create_dir(root.path().join(STATE_FILE)).unwrap();
    let store = Store::open(root.path()).unwrap();
    assert!(matches!(
        store.loaded(),
        LoadedState::Corrupt(StateError::Open(OpenError::NotRegularFile))
    ));
    drop(store);
    std::fs::remove_dir(root.path().join(STATE_FILE)).unwrap();
    let cap = usize::try_from(MAX_STATE_BYTES).unwrap();
    let mut oversized = State::EMPTY.encode();
    oversized.resize(cap + 1, b' ');
    std::fs::write(root.path().join(STATE_FILE), &oversized).unwrap();
    let store = Store::open(root.path()).unwrap();
    assert!(matches!(
        store.loaded(),
        LoadedState::Corrupt(StateError::TooLarge)
    ));
}

#[test]
fn a_state_naming_a_missing_or_symlinked_package_is_never_written() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[7]);
    let before = std::fs::read(root.path().join(STATE_FILE)).unwrap();
    let elsewhere = package_with_sequence(5);
    std::os::unix::fs::symlink(elsewhere.path(), root.path().join(PACKAGES_DIR).join("5")).unwrap();
    for (state, missing) in [
        (
            State {
                current: Some(7),
                previous: Some(6),
                trial: None,
                highest: 7,
            },
            6,
        ),
        (
            State {
                current: Some(7),
                previous: Some(5),
                trial: None,
                highest: 7,
            },
            5,
        ),
    ] {
        assert!(matches!(
            store.write_state(state),
            Err(StoreError::MissingPackage { sequence }) if sequence == missing
        ));
    }
    assert!(matches!(
        store.write_state(State {
            current: Some(9),
            previous: None,
            trial: None,
            highest: 7,
        }),
        Err(StoreError::Inconsistent(StateError::AboveHighest { .. }))
    ));
    assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), before);
    assert_eq!(store.state().unwrap().trial, Some(trial(7)));
}

#[test]
fn package_refuses_a_symlinked_missing_or_misnamed_directory() {
    let root = TestDirectory::new();
    let store = store_with(&root, &[7]);
    let elsewhere = package_with_sequence(9);
    let packages_dir = root.path().join(PACKAGES_DIR);
    std::os::unix::fs::symlink(elsewhere.path(), packages_dir.join("9")).unwrap();
    assert!(matches!(
        store.package(9, &trust()),
        Err(InstalledError::Open {
            sequence: 9,
            error: OpenError::Symlink
        })
    ));
    assert!(matches!(
        store.package(8, &trust()),
        Err(InstalledError::Open {
            sequence: 8,
            error: OpenError::Missing
        })
    ));
    std::fs::rename(packages_dir.join("7"), packages_dir.join("10")).unwrap();
    assert!(matches!(
        store.package(10, &trust()),
        Err(InstalledError::Sequence {
            sequence: 10,
            found: 7
        })
    ));
    std::fs::write(packages_dir.join("10/bundle.js"), b"changed").unwrap();
    assert!(matches!(
        store.package(10, &trust()),
        Err(InstalledError::Package { sequence: 10, .. })
    ));
}

#[test]
fn a_symlinked_packages_directory_or_lock_file_is_refused() {
    let root = TestDirectory::new();
    let outside = TestDirectory::new();
    std::os::unix::fs::symlink(outside.path(), root.path().join(PACKAGES_DIR)).unwrap();
    assert!(matches!(
        Store::open(root.path()),
        Err(StoreError::Packages(OpenError::Symlink))
    ));
    let root = TestDirectory::new();
    let lock_target = outside.path().join("lock");
    std::fs::write(&lock_target, b"").unwrap();
    std::os::unix::fs::symlink(&lock_target, root.path().join(LOCK_FILE)).unwrap();
    assert!(matches!(
        Store::open(root.path()),
        Err(StoreError::LockFile(OpenError::Symlink))
    ));
}

#[test]
fn a_package_directory_left_after_open_is_replaced_by_a_retried_install() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    std::fs::create_dir(root.path().join(PACKAGES_DIR).join("8")).unwrap();
    let source = package_with_sequence(8);
    assert!(matches!(
        store.install(source.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Store(StoreError::AlreadyInstalled {
            sequence: 8
        }))
    ));
    assert!(packages(&root).is_empty());
    assert!(matches!(store.loaded(), LoadedState::Absent));
    store
        .install(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap();
    store.package(8, &trust()).unwrap();
}

#[test]
fn writing_a_state_replaces_any_corrupt_state_file() {
    let outside = TestDirectory::new();
    outside.write("state.json", b"outside");
    let corruptions: [fn(&Path, &Path); 3] = [
        |state, outside| std::os::unix::fs::symlink(outside.join("state.json"), state).unwrap(),
        |state, _| {
            std::fs::create_dir_all(state.join("nested")).unwrap();
            std::fs::write(state.join("nested/file"), b"x").unwrap();
        },
        |state, _| std::fs::write(state, b"{\"format\":1}").unwrap(),
    ];
    for corrupt in corruptions {
        let root = TestDirectory::new();
        drop(Store::open(root.path()).unwrap());
        corrupt(&root.path().join(STATE_FILE), outside.path());
        let mut store = Store::open(root.path()).unwrap();
        assert!(matches!(store.loaded(), LoadedState::Corrupt(_)));
        store.write_state(State::EMPTY).unwrap();
        drop(store);
        let reopened = Store::open(root.path()).unwrap();
        assert!(matches!(reopened.loaded(), LoadedState::Read(state) if *state == State::EMPTY));
        assert_eq!(names(root.path()), [LOCK_FILE, PACKAGES_DIR, STATE_FILE]);
        assert_eq!(
            std::fs::read(outside.path().join("state.json")).unwrap(),
            b"outside"
        );
    }
}

#[test]
fn an_install_while_a_launched_trial_has_no_verdict_is_refused_before_reading() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[6, 7]);
    store.choose_launch(NOTHING_EMBEDDED, &trust());
    let source = package_with_sequence(8);
    record(None);
    assert!(matches!(
        store.install(source.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::TrialInProgress { sequence: 7 })
    ));
    assert!(recorded().is_empty());
    assert_eq!(packages(&root), ["6", "7"]);
    store.inconclusive_trial(7).unwrap();
    assert_eq!(store.state().unwrap().trial, Some(trial(7)));
    store
        .install(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap();
}

#[test]
fn an_install_not_above_the_embedded_sequence_is_refused_before_anything_is_copied() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    for (sequence, embedded) in [(5, 5), (5, 9)] {
        let source = package_with_sequence(sequence);
        record(None);
        assert!(matches!(
            store.install(source.path(), &trust(), embedded),
            Err(InstallError::Stale { sequence: found, highest: 0, embedded: floor })
                if found == sequence && floor == embedded
        ));
        assert!(recorded().is_empty());
    }
    assert!(!root.path().join(STATE_FILE).exists());
    let source = package_with_sequence(5);
    store.install(source.path(), &trust(), 4).unwrap();
}
