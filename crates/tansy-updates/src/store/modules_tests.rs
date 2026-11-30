//! A format 2 package whose native modules the runner lacks: an install refuses it and
//! changes nothing, a launch drops it and falls back, and applying it now refuses it.

use super::crash_tests::names;
use super::tests::{packages, store_with};
use super::*;
use crate::test_support::{
    APP, BUNDLE, HOST_INTERFACE, NOTHING_EMBEDDED, PROTOCOL, TestDirectory, assets, trust_with,
};
use crate::testing::TestPackage;
use crate::{PackageError, VerifyError};

/// A signed package of `sequence` that needs the module `echo` at version 2 or newer.
fn needing_echo_2(sequence: u64) -> TestDirectory {
    let directory = TestDirectory::new();
    TestPackage {
        app: APP,
        sequence,
        protocol: PROTOCOL,
        host_interface: HOST_INTERFACE,
        bundle: BUNDLE,
        assets: &assets(),
        modules: &[("echo", 2)],
    }
    .write(directory.path())
    .unwrap();
    directory
}

fn is_module_refusal(error: &PackageError, expected_present: Option<u32>) -> bool {
    matches!(
        error,
        PackageError::Verify(VerifyError::Module { name, needed: 2, present })
            if name == "echo" && *present == expected_present
    )
}

#[test]
fn an_install_needing_a_missing_or_older_module_is_refused_and_changes_nothing() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = needing_echo_2(7);
    for (runner, present) in [
        (trust_with(&[]), None),
        (trust_with(&[("echo", 1)]), Some(1)),
    ] {
        let result = store.install(source.path(), &runner, NOTHING_EMBEDDED);
        assert!(
            matches!(&result, Err(InstallError::Package(error)) if is_module_refusal(error, present)),
            "{result:?}"
        );
        assert_eq!(names(root.path()), [LOCK_FILE, PACKAGES_DIR]);
        assert!(packages(&root).is_empty());
        assert!(matches!(store.loaded(), LoadedState::Absent));
    }
    let installed = store
        .install(source.path(), &trust_with(&[("echo", 2)]), NOTHING_EMBEDDED)
        .unwrap();
    assert_eq!(installed.sequence, 7);
    assert_eq!(packages(&root), ["7"]);
}

#[test]
fn a_launch_drops_a_stored_package_whose_module_the_runner_lacks_and_falls_back() {
    let root = TestDirectory::new();
    // 5 previous, 6 current, both format 1; then 7, which needs echo 2, on trial.
    drop(store_with(&root, &[5, 6]));
    let mut store = Store::open(root.path()).unwrap();
    store
        .write_state(State {
            current: Some(6),
            previous: Some(5),
            trial: None,
            highest: 6,
        })
        .unwrap();
    store
        .install(
            needing_echo_2(7).path(),
            &trust_with(&[("echo", 2)]),
            NOTHING_EMBEDDED,
        )
        .unwrap();
    drop(store);
    // A runner whose echo is older than the package needs, as after a downgrade.
    let mut store = Store::open(root.path()).unwrap();
    let choice = store.choose_launch(NOTHING_EMBEDDED, &trust_with(&[("echo", 1)]));
    let Launch::Current(running) = &choice.launch else {
        panic!("{choice:?}")
    };
    assert_eq!(running.sequence(), 6);
    let [
        LaunchEvent::Dropped {
            role: Role::Trial,
            sequence: 7,
            reason: DropReason::Invalid(InstalledError::Package { sequence: 7, error }),
        },
        ..,
    ] = choice.events.as_slice()
    else {
        panic!("{choice:?}")
    };
    assert!(is_module_refusal(error, Some(1)), "{error:?}");
    // The same store and package run on a runner that has the module.
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let runner = trust_with(&[("echo", 3)]);
    store
        .install(needing_echo_2(7).path(), &runner, NOTHING_EMBEDDED)
        .unwrap();
    let choice = store.choose_launch(NOTHING_EMBEDDED, &runner);
    assert!(matches!(&choice.launch, Launch::Trial(package) if package.sequence() == 7));
}

#[test]
fn applying_a_pending_package_whose_module_the_runner_lacks_is_refused() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    store
        .install(
            needing_echo_2(7).path(),
            &trust_with(&[("echo", 2)]),
            NOTHING_EMBEDDED,
        )
        .unwrap();
    let result = store.apply_trial(7, NOTHING_EMBEDDED, &trust_with(&[]));
    assert!(
        matches!(
            &result,
            Err(ApplyError::Invalid(InstalledError::Package { sequence: 7, error }))
                if is_module_refusal(error, None)
        ),
        "{result:?}"
    );
}
