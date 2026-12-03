use super::*;
use crate::store::crash_tests::{record, recorded};
use crate::store::tests::{packages, store_with};
use crate::store::{InstallError, STATE_FILE};
use crate::test_support::{NOTHING_EMBEDDED, TestDirectory, package_with_sequence, trust};

/// A store with 5 previous, 6 current and 7 on trial with `launches` counted.
fn launched(root: &TestDirectory, launches: u32) -> Store {
    let mut store = store_with(root, &[5, 6, 7]);
    store
        .write_state(State {
            trial: Some(Trial {
                sequence: 7,
                launches,
            }),
            ..store.state().unwrap()
        })
        .unwrap();
    store
}

fn state_bytes(root: &TestDirectory) -> Vec<u8> {
    std::fs::read(root.path().join(STATE_FILE)).unwrap()
}

#[test]
fn a_commit_makes_the_trial_current_keeps_the_old_current_and_collects_the_rest() {
    let root = TestDirectory::new();
    let mut store = launched(&root, 1);
    let concluded = store.commit_trial(7).unwrap();
    concluded.collected.unwrap();
    let expected = State {
        current: Some(7),
        previous: Some(6),
        trial: None,
        highest: 7,
    };
    assert_eq!(concluded.state, expected);
    assert_eq!(store.state().unwrap(), expected);
    assert_eq!(state_bytes(&root), expected.encode());
    assert_eq!(packages(&root), ["6", "7"]);
    store.package(6, &trust()).unwrap();
    store.package(7, &trust()).unwrap();
}

#[test]
fn a_commit_with_no_current_leaves_no_previous() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[7]);
    store
        .write_state(State {
            trial: Some(Trial {
                sequence: 7,
                launches: 1,
            }),
            ..store.state().unwrap()
        })
        .unwrap();
    let concluded = store.commit_trial(7).unwrap();
    assert_eq!(
        concluded.state,
        State {
            current: Some(7),
            previous: None,
            trial: None,
            highest: 7,
        }
    );
}

#[test]
fn a_rejection_ends_the_trial_collects_it_and_it_is_never_installed_again() {
    let root = TestDirectory::new();
    let mut store = launched(&root, 2);
    let concluded = store.reject_trial(7).unwrap();
    concluded.collected.unwrap();
    let expected = State {
        current: Some(6),
        previous: Some(5),
        trial: None,
        highest: 7,
    };
    assert_eq!(store.state().unwrap(), expected);
    assert_eq!(state_bytes(&root), expected.encode());
    assert_eq!(packages(&root), ["5", "6"]);
    let source = package_with_sequence(7);
    assert!(matches!(
        store.install(source.path(), &trust(), NOTHING_EMBEDDED),
        Err(InstallError::Stale {
            sequence: 7,
            highest: 7,
            ..
        })
    ));
}

#[test]
fn an_inconclusive_launch_is_not_counted_and_the_trial_stays() {
    let root = TestDirectory::new();
    let mut store = launched(&root, 2);
    let concluded = store.inconclusive_trial(7).unwrap();
    concluded.collected.unwrap();
    let once = State {
        current: Some(6),
        previous: Some(5),
        trial: Some(Trial {
            sequence: 7,
            launches: 1,
        }),
        highest: 7,
    };
    assert_eq!(store.state().unwrap(), once);
    assert_eq!(state_bytes(&root), once.encode());
    assert_eq!(packages(&root), ["5", "6", "7"]);
    assert_eq!(
        store.inconclusive_trial(7).unwrap().state.trial,
        Some(Trial {
            sequence: 7,
            launches: 0
        })
    );
}

#[test]
fn a_verdict_for_another_sequence_or_an_unlaunched_trial_writes_nothing() {
    type Transition = fn(&mut Store, u64) -> Result<Concluded, TrialError>;
    let transitions: [(&str, Transition); 3] = [
        ("commit", Store::commit_trial),
        ("reject", Store::reject_trial),
        ("inconclusive", Store::inconclusive_trial),
    ];
    for (name, transition) in transitions {
        let root = TestDirectory::new();
        let mut store = launched(&root, 1);
        let before = state_bytes(&root);
        record(None);
        for sequence in [6, 5, 8] {
            assert!(
                matches!(
                    transition(&mut store, sequence),
                    Err(TrialError::NotOnTrial { sequence: found, trial: Some(7) })
                        if found == sequence
                ),
                "{name} {sequence}"
            );
        }
        assert!(recorded().is_empty(), "{name}");

        let unlaunched_root = TestDirectory::new();
        let mut unlaunched = launched(&unlaunched_root, 0);
        record(None);
        assert!(
            matches!(
                transition(&mut unlaunched, 7),
                Err(TrialError::NotLaunched { sequence: 7 })
            ),
            "{name}"
        );
        assert!(recorded().is_empty(), "{name}");

        store.commit_trial(7).unwrap();
        let committed = state_bytes(&root);
        record(None);
        assert!(
            matches!(
                transition(&mut store, 7),
                Err(TrialError::NotOnTrial {
                    sequence: 7,
                    trial: None
                })
            ),
            "{name}"
        );
        assert!(recorded().is_empty(), "{name}");
        assert_ne!(committed, before);
        assert_eq!(state_bytes(&root), committed, "{name}");
    }
}

#[test]
fn a_verdict_on_a_corrupt_state_writes_nothing() {
    let root = TestDirectory::new();
    drop(launched(&root, 1));
    std::fs::write(root.path().join(STATE_FILE), b"{").unwrap();
    let mut store = Store::open(root.path()).unwrap();
    record(None);
    assert!(matches!(
        store.commit_trial(7),
        Err(TrialError::Store(StoreError::StateUnreadable))
    ));
    assert!(recorded().is_empty());
    assert_eq!(state_bytes(&root), b"{");
    assert_eq!(packages(&root), ["5", "6", "7"]);
}
