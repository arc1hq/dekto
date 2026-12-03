//! A package that needs native modules: the runner checks it with its own registry's
//! versions wherever it checks a package, so the stock runner refuses it with the module
//! error and a runner that registers the module runs it.
use super::{
    stage::Watch,
    update_source::{latest, store_contents},
    updates::{EMBEDDED, Launcher, mounting, update},
};
use crate::{Error, Outcome};
use dekto_updates::{
    PackageError, Store, VerifyError,
    testing::{TEST_APP, TestPackage},
};

/// A package of `sequence` that logs `name` and needs the module `echo` at version 2.
fn needing_echo_2(sequence: u64, bundle: &str) -> TestPackage<'_> {
    TestPackage {
        app: TEST_APP,
        sequence,
        protocol: dekto_core::PROTOCOL_VERSION,
        host_interface: dekto_js::HOST_INTERFACE_VERSION,
        bundle: bundle.as_bytes(),
        assets: &[],
        modules: &[("echo", 2)],
    }
}

const REFUSED: &str = "the update needs native module echo version 2 or newer";

#[test]
fn an_embedded_package_needing_a_module_starts_only_on_a_runner_that_has_it() {
    let bundle = mounting("embedded");
    let launcher = Launcher::new();
    launcher.write_package("embedded", &needing_echo_2(EMBEDDED, &bundle));
    let watch = Watch::new();
    // The stock runner registers nothing: the module error, not an unsupported format.
    let error = launcher.launch_to(watch.recorder.clone()).err().unwrap();
    assert!(
        matches!(
            &error,
            Error::Embedded(PackageError::Verify(VerifyError::Module {
                name,
                needed: 2,
                present: None,
            })) if name == "echo"
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains(REFUSED), "{error}");
    let older = launcher.registering(&[("echo", 1)]);
    let error = older.launch_to(watch.recorder.clone()).err().unwrap();
    assert!(
        matches!(
            &error,
            Error::Embedded(PackageError::Verify(VerifyError::Module {
                present: Some(1),
                ..
            }))
        ),
        "{error:?}"
    );
    let registering = older.registering(&[("echo", 2)]);
    let mut single = registering.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
}

#[test]
fn a_stored_package_needing_a_module_the_runner_lacks_is_dropped_for_the_embedded_one() {
    let bundle = mounting("package 5");
    let launcher = Launcher::new();
    let source = launcher.write_package("source-5", &needing_echo_2(5, &bundle));
    let has_echo = dekto_updates::Trust {
        modules: [("echo".to_owned(), 2)].into(),
        ..Launcher::trust()
    };
    Store::open(&launcher.store())
        .unwrap()
        .install(&source, &has_echo, EMBEDDED)
        .unwrap();
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    watch.wait(&mut single.native, "log: embedded");
    assert_eq!(single.close(), Outcome::Success);
    let dropped = update(&format!(
        "trial package 5 dropped: packages/5: {REFUSED}, the runner has no such module"
    ));
    assert!(watch.texts().contains(&dropped), "{:?}", watch.texts());
}

#[test]
fn a_package_needing_a_module_the_runner_lacks_is_not_installed_from_the_source() {
    let bundle = mounting("package 5");
    let launcher = Launcher::new().checking();
    launcher.commit(4);
    launcher.write_package("source/5", &needing_echo_2(5, &bundle));
    latest(&launcher.source(), 5, "5");
    let before = store_contents(&launcher);
    let watch = Watch::new();
    let mut single = launcher.open(&watch);
    let refused = update(&format!(
        "nothing installed from the update source: the update package is not valid: {REFUSED}, \
         the runner has no such module"
    ));
    watch.wait(&mut single.native, &refused);
    assert_eq!(single.close(), Outcome::Success);
    assert_eq!(store_contents(&launcher), before);
}
