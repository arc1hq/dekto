use super::*;
use crate::store::tests::{packages, store_with};
use crate::store::{Launch, PACKAGES_DIR, STATE_FILE};
use crate::test_support::{NOTHING_EMBEDDED, TestDirectory, trust};

/// A store that launched current 6 (previous 5) and then installed 7, on trial with no
/// launch counted, as a check of the update source does while the app runs.
fn installed_while_running(root: &TestDirectory) -> Store {
    drop(store_with(root, &[5, 6]));
    let mut store = Store::open(root.path()).unwrap();
    let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
    assert!(matches!(choice.launch, Launch::Trial(_)), "{choice:?}");
    store.commit_trial(6).unwrap();
    let source = crate::test_support::package_with_sequence(7);
    store
        .install(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap();
    store
}

fn state_on_disk(root: &TestDirectory) -> State {
    State::decode(&std::fs::read(root.path().join(STATE_FILE)).unwrap()).unwrap()
}

#[test]
fn an_applied_trial_is_counted_on_storage_and_then_opened_for_launch() {
    let root = TestDirectory::new();
    let mut store = installed_while_running(&root);
    let package = store.apply_trial(7, NOTHING_EMBEDDED, &trust()).unwrap();
    assert_eq!(package.sequence(), 7);
    let counted = Some(Trial {
        sequence: 7,
        launches: 1,
    });
    assert_eq!(state_on_disk(&root).trial, counted);
    assert_eq!(store.state().unwrap().trial, counted);
    // Judged as a launched trial is.
    let concluded = store.commit_trial(7).unwrap();
    assert_eq!(
        (concluded.state.current, concluded.state.previous),
        (Some(7), Some(6))
    );
}

#[test]
fn an_applied_trial_rejected_while_it_runs_is_kept_until_the_store_closes() {
    let root = TestDirectory::new();
    let mut store = installed_while_running(&root);
    store.apply_trial(7, NOTHING_EMBEDDED, &trust()).unwrap();
    store.reject_trial(7).unwrap().collected.unwrap();
    assert_eq!(state_on_disk(&root).trial, None);
    assert_eq!(packages(&root), ["5", "6", "7"]);
    drop(store);
    drop(Store::open(root.path()).unwrap());
    assert_eq!(packages(&root), ["5", "6"]);
}

#[test]
fn a_trial_that_fails_its_launch_check_stays_counted_and_does_not_run() {
    let root = TestDirectory::new();
    let mut store = installed_while_running(&root);
    std::fs::write(
        root.path().join(PACKAGES_DIR).join("7").join("bundle.js"),
        b"tampered",
    )
    .unwrap();
    let error = store
        .apply_trial(7, NOTHING_EMBEDDED, &trust())
        .unwrap_err();
    assert!(matches!(error, ApplyError::Invalid(_)), "{error:?}");
    // Counted before the check, as a launch that died would be.
    assert_eq!(
        state_on_disk(&root).trial,
        Some(Trial {
            sequence: 7,
            launches: 1,
        })
    );
    // Not the running package: a rejection collects it at once.
    store.reject_trial(7).unwrap().collected.unwrap();
    assert_eq!(packages(&root), ["5", "6"]);
}

#[test]
fn a_trial_that_may_not_be_tried_now_is_refused_and_nothing_is_written() {
    let root = TestDirectory::new();
    let mut store = installed_while_running(&root);
    let before = std::fs::read(root.path().join(STATE_FILE)).unwrap();
    let not_on_trial = store.apply_trial(8, NOTHING_EMBEDDED, &trust());
    assert!(
        matches!(
            not_on_trial,
            Err(ApplyError::NotOnTrial {
                sequence: 8,
                trial: Some(7)
            })
        ),
        "{not_on_trial:?}"
    );
    let below = store.apply_trial(7, 7, &trust());
    assert!(
        matches!(
            below,
            Err(ApplyError::NotAboveEmbedded {
                sequence: 7,
                embedded: 7
            })
        ),
        "{below:?}"
    );
    assert_eq!(std::fs::read(root.path().join(STATE_FILE)).unwrap(), before);
    store
        .write_state(State {
            trial: Some(Trial {
                sequence: 7,
                launches: MAX_TRIAL_LAUNCHES,
            }),
            ..store.state().unwrap()
        })
        .unwrap();
    let exhausted = std::fs::read(root.path().join(STATE_FILE)).unwrap();
    let refused = store.apply_trial(7, NOTHING_EMBEDDED, &trust());
    assert!(
        matches!(
            refused,
            Err(ApplyError::Exhausted {
                sequence: 7,
                launches: MAX_TRIAL_LAUNCHES
            })
        ),
        "{refused:?}"
    );
    assert_eq!(
        std::fs::read(root.path().join(STATE_FILE)).unwrap(),
        exhausted
    );
}

#[test]
fn a_corrupt_state_is_refused() {
    let root = TestDirectory::new();
    drop(installed_while_running(&root));
    std::fs::write(root.path().join(STATE_FILE), b"not json").unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let refused = store.apply_trial(7, NOTHING_EMBEDDED, &trust());
    assert!(
        matches!(refused, Err(ApplyError::Store(StoreError::StateUnreadable))),
        "{refused:?}"
    );
}
