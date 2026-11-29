use std::path::Path;

use super::*;
use crate::store::crash_tests::{names, record, recorded};
use crate::store::tests::{packages, store_with};
use crate::store::{InstallError, PACKAGES_DIR, STATE_FILE};
use crate::test_support::{
    NOTHING_EMBEDDED, PROTOCOL, TestDirectory, package_with_sequence, trust,
};
use crate::{OpenError, PackageError};

/// A store with `current` current, `previous` previous and no trial.
fn healthy(root: &TestDirectory, previous: u64, current: u64) -> Store {
    let mut store = store_with(root, &[previous, current]);
    store
        .write_state(State {
            current: Some(current),
            previous: Some(previous),
            trial: None,
            highest: current,
        })
        .unwrap();
    store
}

/// The role and sequence the launch runs; `None` for the embedded bundle.
fn running(choice: &LaunchChoice) -> Option<(Role, u64)> {
    match &choice.launch {
        Launch::Trial(package) => Some((Role::Trial, package.sequence())),
        Launch::Current(package) => Some((Role::Current, package.sequence())),
        Launch::Previous(package) => Some((Role::Previous, package.sequence())),
        Launch::Embedded => None,
    }
}

/// The `(role, sequence)` of every [`LaunchEvent::Dropped`], in order.
fn dropped(choice: &LaunchChoice) -> Vec<(Role, u64)> {
    choice
        .events
        .iter()
        .filter_map(|event| match event {
            LaunchEvent::Dropped { role, sequence, .. } => Some((*role, *sequence)),
            _ => None,
        })
        .collect()
}

fn tamper(root: &TestDirectory, sequence: u64) {
    std::fs::write(
        root.path()
            .join(PACKAGES_DIR)
            .join(sequence.to_string())
            .join("bundle.js"),
        b"tampered",
    )
    .unwrap();
}

fn state_on_disk(root: &TestDirectory) -> State {
    State::decode(&std::fs::read(root.path().join(STATE_FILE)).unwrap()).unwrap()
}

fn launched(sequence: u64, launches: u32) -> Trial {
    Trial { sequence, launches }
}

/// One case of the candidate order: which packages are tampered with, what runs, what is
/// dropped and the state written.
struct OrderCase {
    tampered: &'static [u64],
    runs: Option<(Role, u64)>,
    drops: &'static [(Role, u64)],
    next: State,
}

/// Replaces an installed package's directory, given its path and another package's.
type Replacement = fn(&Path, &Path);

#[test]
fn nothing_stored_runs_the_embedded_bundle_and_writes_nothing() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    record(None);
    let choice = store.choose_launch(3, &trust());
    assert_eq!(running(&choice), None);
    assert!(choice.events.is_empty());
    assert!(recorded().is_empty());
    assert!(!root.path().join(STATE_FILE).exists());
}

#[test]
fn an_ordinary_launch_writes_and_removes_nothing() {
    let root = TestDirectory::new();
    drop(healthy(&root, 5, 6));
    let before = std::fs::read(root.path().join(STATE_FILE)).unwrap();
    let mut store = Store::open(root.path()).unwrap();
    // Garbage that appeared after open: a collection would remove it.
    std::fs::create_dir(root.path().join(PACKAGES_DIR).join("junk")).unwrap();
    record(None);
    let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
    assert_eq!(running(&choice), Some((Role::Current, 6)));
    assert!(choice.events.is_empty());
    assert!(recorded().is_empty(), "{:?}", recorded());
    assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), before);
    assert_eq!(packages(&root), ["5", "6", "junk"]);
    // The store still knows its state, so a replay is refused and nothing it names is lost.
    assert_eq!(
        store.state().unwrap(),
        State {
            current: Some(6),
            previous: Some(5),
            trial: None,
            highest: 6,
        }
    );
    let replay = package_with_sequence(6);
    assert!(matches!(
        store.install(replay.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Stale {
            sequence: 6,
            highest: 6,
            ..
        })
    ));
}

#[test]
fn candidates_run_in_trial_current_previous_embedded_order() {
    let cases = [
        OrderCase {
            tampered: &[],
            runs: Some((Role::Trial, 7)),
            drops: &[],
            next: State {
                current: Some(6),
                previous: Some(5),
                trial: Some(launched(7, 1)),
                highest: 7,
            },
        },
        OrderCase {
            tampered: &[7],
            runs: Some((Role::Current, 6)),
            drops: &[(Role::Trial, 7)],
            next: State {
                current: Some(6),
                previous: Some(5),
                trial: None,
                highest: 7,
            },
        },
        OrderCase {
            tampered: &[7, 6],
            runs: Some((Role::Previous, 5)),
            drops: &[(Role::Trial, 7), (Role::Current, 6)],
            // The surviving fallback becomes current, so the next commit keeps it.
            next: State {
                current: Some(5),
                previous: None,
                trial: None,
                highest: 7,
            },
        },
        OrderCase {
            tampered: &[7, 6, 5],
            runs: None,
            drops: &[(Role::Trial, 7), (Role::Current, 6), (Role::Previous, 5)],
            next: State {
                highest: 7,
                ..State::EMPTY
            },
        },
        // Fallbacks behind a chosen trial are checked for presence only, not verified.
        OrderCase {
            tampered: &[6],
            runs: Some((Role::Trial, 7)),
            drops: &[],
            next: State {
                current: Some(6),
                previous: Some(5),
                trial: Some(launched(7, 1)),
                highest: 7,
            },
        },
    ];
    for OrderCase {
        tampered,
        runs: expected,
        drops: expected_drops,
        next,
    } in cases
    {
        let root = TestDirectory::new();
        drop(store_with(&root, &[5, 6, 7]));
        for sequence in tampered {
            tamper(&root, *sequence);
        }
        let mut store = Store::open(root.path()).unwrap();
        let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
        let context = format!("tampered {tampered:?}");
        assert_eq!(running(&choice), expected, "{context}");
        assert_eq!(dropped(&choice), expected_drops, "{context}");
        assert_eq!(choice.events.len(), expected_drops.len(), "{context}");
        for event in &choice.events {
            assert!(
                matches!(
                    event,
                    LaunchEvent::Dropped {
                        reason: DropReason::Invalid(InstalledError::Package { .. }),
                        ..
                    }
                ),
                "{context}: {event:?}"
            );
        }
        assert_eq!(store.state().unwrap(), next, "{context}");
        assert_eq!(state_on_disk(&root), next, "{context}");
        let mut kept: Vec<String> = next.named().map(|sequence| sequence.to_string()).collect();
        kept.sort();
        assert_eq!(packages(&root), kept, "{context}");
    }
}

#[test]
fn a_runner_with_another_protocol_runs_its_embedded_bundle() {
    let root = TestDirectory::new();
    drop(store_with(&root, &[5, 6, 7]));
    let newer_runner = Trust {
        protocol: PROTOCOL + 1,
        ..trust()
    };
    let mut store = Store::open(root.path()).unwrap();
    let choice = store.choose_launch(NOTHING_EMBEDDED, &newer_runner);
    assert_eq!(running(&choice), None);
    assert_eq!(
        dropped(&choice),
        [(Role::Trial, 7), (Role::Current, 6), (Role::Previous, 5)]
    );
    for event in &choice.events {
        assert!(
            matches!(
                event,
                LaunchEvent::Dropped {
                    reason: DropReason::Invalid(InstalledError::Package {
                        error: PackageError::Verify(_),
                        ..
                    }),
                    ..
                }
            ),
            "{event:?}"
        );
    }
    assert_eq!(
        state_on_disk(&root),
        State {
            highest: 7,
            ..State::EMPTY
        }
    );
    assert!(packages(&root).is_empty());
}

#[test]
fn a_package_not_above_the_embedded_sequence_never_runs() {
    let root = TestDirectory::new();
    drop(store_with(&root, &[5, 6, 7]));
    let mut store = Store::open(root.path()).unwrap();
    let choice = store.choose_launch(6, &trust());
    assert_eq!(running(&choice), Some((Role::Trial, 7)));
    assert_eq!(dropped(&choice), [(Role::Current, 6), (Role::Previous, 5)]);
    assert!(choice.events.iter().all(|event| matches!(
        event,
        LaunchEvent::Dropped {
            reason: DropReason::NotAboveEmbedded { embedded: 6 },
            ..
        }
    )));
    assert_eq!(
        state_on_disk(&root),
        State {
            current: None,
            previous: None,
            trial: Some(launched(7, 1)),
            highest: 7,
        }
    );
    assert_eq!(packages(&root), ["7"]);

    let root = TestDirectory::new();
    drop(store_with(&root, &[5, 6, 7]));
    let mut store = Store::open(root.path()).unwrap();
    let choice = store.choose_launch(7, &trust());
    assert_eq!(running(&choice), None);
    assert_eq!(
        dropped(&choice),
        [(Role::Trial, 7), (Role::Current, 6), (Role::Previous, 5)]
    );
    assert!(packages(&root).is_empty());
}

#[test]
fn a_missing_or_symlinked_package_is_dropped() {
    let elsewhere = package_with_sequence(6);
    let replacements: [(&str, Replacement); 2] = [
        ("missing", |package, _| {
            std::fs::remove_dir_all(package).unwrap();
        }),
        ("symlinked", |package, elsewhere| {
            std::fs::remove_dir_all(package).unwrap();
            std::os::unix::fs::symlink(elsewhere, package).unwrap();
        }),
    ];
    for (name, replace) in replacements {
        // As the launched package.
        let root = TestDirectory::new();
        drop(healthy(&root, 5, 6));
        replace(&root.path().join(PACKAGES_DIR).join("6"), elsewhere.path());
        let mut store = Store::open(root.path()).unwrap();
        let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
        assert_eq!(running(&choice), Some((Role::Previous, 5)), "{name}");
        let expected_error = |error: &OpenError| match name {
            "missing" => matches!(error, OpenError::Missing),
            _ => matches!(error, OpenError::Symlink),
        };
        assert!(
            matches!(
                &choice.events[..],
                [LaunchEvent::Dropped {
                    role: Role::Current,
                    sequence: 6,
                    reason: DropReason::Invalid(InstalledError::Open { sequence: 6, error }),
                }] if expected_error(error)
            ),
            "{name}: {:?}",
            choice.events
        );
        assert_eq!(
            state_on_disk(&root),
            State {
                current: Some(5),
                previous: None,
                trial: None,
                highest: 6,
            },
            "{name}"
        );
        assert_eq!(packages(&root), ["5"], "{name}");

        // As a fallback behind a trial: the trial still runs, counted, since a state
        // naming a package that is not there cannot be written.
        let root = TestDirectory::new();
        drop(store_with(&root, &[5, 6, 7]));
        replace(&root.path().join(PACKAGES_DIR).join("6"), elsewhere.path());
        let mut store = Store::open(root.path()).unwrap();
        let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
        assert_eq!(running(&choice), Some((Role::Trial, 7)), "{name}");
        assert_eq!(dropped(&choice), [(Role::Current, 6)], "{name}");
        assert_eq!(
            state_on_disk(&root),
            State {
                current: Some(5),
                previous: None,
                trial: Some(launched(7, 1)),
                highest: 7,
            },
            "{name}"
        );
    }
}

#[test]
fn trial_launches_are_counted_on_storage_until_the_trial_is_rejected() {
    let root = TestDirectory::new();
    drop(store_with(&root, &[6, 7]));
    for launches in 1..=MAX_TRIAL_LAUNCHES {
        // Each launch is a new process that died without a verdict.
        let mut store = Store::open(root.path()).unwrap();
        let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
        assert_eq!(running(&choice), Some((Role::Trial, 7)));
        assert!(choice.events.is_empty());
        assert_eq!(state_on_disk(&root).trial, Some(launched(7, launches)));
    }
    let mut store = Store::open(root.path()).unwrap();
    let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
    assert_eq!(running(&choice), Some((Role::Current, 6)));
    assert!(matches!(
        &choice.events[..],
        [LaunchEvent::TrialRejected {
            sequence: 7,
            launches: MAX_TRIAL_LAUNCHES
        }]
    ));
    let rejected = State {
        current: Some(6),
        previous: None,
        trial: None,
        highest: 7,
    };
    assert_eq!(state_on_disk(&root), rejected);
    assert_eq!(packages(&root), ["6"]);
    let replay = package_with_sequence(7);
    assert!(matches!(
        store.install(replay.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Stale { sequence: 7, .. })
    ));
}

#[test]
fn the_trial_limit_is_two_launches() {
    assert_eq!(MAX_TRIAL_LAUNCHES, 2);
}

#[test]
fn a_corrupt_state_is_replaced_without_lowering_highest() {
    for (embedded, highest) in [(3, 9), (20, 20)] {
        let root = TestDirectory::new();
        drop(store_with(&root, &[5, 6, 7]));
        let packages_dir = root.path().join(PACKAGES_DIR);
        // Evidence: a sequence-named directory counts, other names and kinds do not.
        std::fs::create_dir(packages_dir.join("9")).unwrap();
        std::fs::create_dir(packages_dir.join("0012")).unwrap();
        std::fs::create_dir(packages_dir.join("+13")).unwrap();
        std::fs::write(packages_dir.join("14"), b"x").unwrap();
        std::os::unix::fs::symlink(root.path(), packages_dir.join("15")).unwrap();
        std::fs::write(root.path().join(STATE_FILE), b"{\"format\":1}").unwrap();
        let mut store = Store::open(root.path()).unwrap();
        let choice = store.choose_launch(embedded, &trust());
        assert_eq!(running(&choice), None);
        assert!(
            matches!(
                &choice.events[..],
                [LaunchEvent::Recovered {
                    error: StateError::Missing { .. },
                    highest: found,
                }] if *found == highest
            ),
            "{:?}",
            choice.events
        );
        let fresh = State {
            highest,
            ..State::EMPTY
        };
        assert_eq!(state_on_disk(&root), fresh);
        assert!(matches!(store.loaded(), LoadedState::Read(state) if *state == fresh));
        assert!(names(&packages_dir).is_empty());
        let replay = package_with_sequence(8);
        assert!(matches!(
            store.install(replay.path(), &trust(), embedded),
            Err(InstallError::Stale { sequence: 8, .. })
        ));
        let newer = package_with_sequence(highest + 1);
        store.install(newer.path(), &trust(), embedded).unwrap();
    }
}
