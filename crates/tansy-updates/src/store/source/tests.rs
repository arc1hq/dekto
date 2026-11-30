use std::path::{Path, PathBuf};

use super::*;
use crate::state::{State, Trial};
use crate::store::crash_tests::{names, record, recorded};
use crate::store::tests::store_with;
use crate::store::{PACKAGES_DIR, STATE_FILE, StoreError};
use crate::test_support::{
    APP, BUNDLE, HOST_INTERFACE, NOTHING_EMBEDDED, OTHER_SEED, PROTOCOL, TestDirectory, assets,
    base64, signature_bytes, trust,
};
use crate::testing::TestPackage;
use crate::{ContentError, LATEST_FILE, PackageError, PackageFile, PathError, VerifyError};

/// An update source in a temp directory, laid out as `tansy publish` writes one.
pub(super) struct Source(pub(super) TestDirectory);

impl Source {
    pub(super) fn new() -> Self {
        Self(TestDirectory::new())
    }

    pub(super) fn path(&self) -> &Path {
        self.0.path()
    }

    /// Writes a package signed for `protocol` with `sequence` at the source-relative `path`.
    pub(super) fn package_for(&self, path: &str, sequence: u64, protocol: u32) -> PathBuf {
        let directory = self.path().join(path);
        TestPackage {
            app: APP,
            sequence,
            protocol,
            host_interface: HOST_INTERFACE,
            bundle: BUNDLE,
            assets: &assets(),
            modules: &[],
        }
        .write(&directory)
        .unwrap();
        directory
    }

    pub(super) fn package(&self, path: &str, sequence: u64) -> PathBuf {
        self.package_for(path, sequence, PROTOCOL)
    }

    /// Writes `latest.json` exactly as `tansy publish` does.
    pub(super) fn latest(&self, sequence: u64, path: &str) {
        self.0.write(
            LATEST_FILE,
            format!("{{\"format\":1,\"sequence\":{sequence},\"path\":\"{path}\"}}\n").as_bytes(),
        );
    }

    /// A package of `sequence` at `<sequence>/`, named by `latest.json`.
    pub(super) fn publish(&self, sequence: u64) -> PathBuf {
        self.latest(sequence, &sequence.to_string());
        self.package(&sequence.to_string(), sequence)
    }
}

/// Everything in a store root that an install could change.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    root: Vec<String>,
    packages: Vec<String>,
    state: Option<Vec<u8>>,
}

pub(super) fn snapshot(root: &TestDirectory) -> Snapshot {
    Snapshot {
        root: names(root.path()),
        packages: names(&root.path().join(PACKAGES_DIR)),
        state: std::fs::read(root.path().join(STATE_FILE)).ok(),
    }
}

/// Checks `source` into `store`, and asserts that the store root is as it was.
fn refused(store: &mut Store, root: &TestDirectory, source: &Path) -> SourceError {
    let before = snapshot(root);
    let error = store
        .install_latest(source, &trust(), NOTHING_EMBEDDED)
        .unwrap_err();
    assert_eq!(snapshot(root), before, "{error:?}");
    error
}

/// [`refused`], for a refusal before the install creates anything: the store made no
/// filesystem change at all.
fn refused_untouched(store: &mut Store, root: &TestDirectory, source: &Path) -> SourceError {
    record(None);
    let error = refused(store, root, source);
    assert_eq!(recorded(), [], "{error:?}");
    error
}

#[test]
fn the_newest_package_is_installed_on_trial() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = Source::new();
    source.package("6", 6);
    source.publish(7);
    let SourceCheck::Installed(installed) = store
        .install_latest(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap()
    else {
        panic!("package 7 is newer than an empty store")
    };
    assert_eq!(installed.sequence, 7);
    installed.collected.unwrap();
    assert_eq!(
        store.state().unwrap(),
        State {
            current: None,
            previous: None,
            trial: Some(Trial {
                sequence: 7,
                launches: 0
            }),
            highest: 7,
        }
    );
    assert_eq!(names(&root.path().join(PACKAGES_DIR)), ["7"]);
    store.package(7, &trust()).unwrap();
}

#[test]
fn a_package_path_may_have_several_segments() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[4]);
    let source = Source::new();
    source.package("releases/v5", 5);
    source.latest(5, "releases/v5");
    let check = store
        .install_latest(source.path(), &trust(), NOTHING_EMBEDDED)
        .unwrap();
    assert!(
        matches!(check, SourceCheck::Installed(Installed { sequence: 5, .. })),
        "{check:?}"
    );
}

#[test]
fn a_hint_not_above_the_floor_opens_no_package() {
    // `path` names no directory: opening it would fail, so success proves it was not opened.
    for (installed, embedded, hint, floor) in [
        (&[5_u64][..], NOTHING_EMBEDDED, 5, 5),
        (&[5], NOTHING_EMBEDDED, 3, 5),
        (&[], 9, 9, 9),
        (&[5], 9, 7, 9),
    ] {
        let root = TestDirectory::new();
        let mut store = store_with(&root, installed);
        let source = Source::new();
        source.latest(hint, "missing");
        let before = snapshot(&root);
        record(None);
        let check = store
            .install_latest(source.path(), &trust(), embedded)
            .unwrap();
        assert!(
            matches!(check, SourceCheck::NothingNewer { latest, floor: found } if latest == hint && found == floor),
            "{check:?}"
        );
        assert_eq!(recorded(), []);
        assert_eq!(snapshot(&root), before);
    }
}

#[test]
fn a_hint_that_lies_installs_nothing_old() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[5]);
    let source = Source::new();
    source.package("9", 3);
    source.latest(9, "9");
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(
            error,
            SourceError::Install(InstallError::Stale {
                sequence: 3,
                highest: 5,
                embedded: NOTHING_EMBEDDED,
            })
        ),
        "{error:?}"
    );
}

#[test]
fn a_package_that_does_not_verify_changes_nothing() {
    type Spoil = fn(&Source) -> PathBuf;
    let cases: [(&str, Spoil); 3] = [
        ("tampered", |source| {
            let package = source.publish(7);
            std::fs::write(package.join("bundle.js"), b"tampered").unwrap();
            package
        }),
        ("another key", |source| {
            let package = source.publish(7);
            let manifest = std::fs::read(package.join("manifest.json")).unwrap();
            let signature = format!("{}\n", base64(&signature_bytes(&OTHER_SEED, &manifest)));
            std::fs::write(package.join("manifest.sig"), signature).unwrap();
            package
        }),
        ("another protocol", |source| {
            source.latest(7, "7");
            source.package_for("7", 7, PROTOCOL + 1)
        }),
    ];
    for (name, spoil) in cases {
        let root = TestDirectory::new();
        let mut store = store_with(&root, &[4]);
        let source = Source::new();
        spoil(&source);
        let error = refused(&mut store, &root, source.path());
        let SourceError::Install(InstallError::Package(error)) = error else {
            panic!("{name}: {error:?}")
        };
        match name {
            "tampered" => assert!(
                matches!(
                    error,
                    PackageError::Content {
                        file: PackageFile::Bundle,
                        error: ContentError::Shorter | ContentError::Digest,
                    }
                ),
                "{error:?}"
            ),
            "another key" => assert!(
                matches!(error, PackageError::Verify(VerifyError::Signature)),
                "{error:?}"
            ),
            _ => assert!(
                matches!(
                    error,
                    PackageError::Verify(VerifyError::Protocol {
                        found,
                        expected: PROTOCOL,
                    }) if found == PROTOCOL + 1
                ),
                "{error:?}"
            ),
        }
    }
}

#[test]
fn no_symlink_in_the_source_is_followed() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = Source::new();
    let real = source.package("real", 7);
    // The package directory itself.
    source.0.symlink(&real, "7");
    source.latest(7, "7");
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(error, SourceError::Package(OpenError::Symlink)),
        "{error:?}"
    );
    // A directory on the way to it.
    source.package("elsewhere/7", 7);
    source
        .0
        .symlink(&source.path().join("elsewhere"), "releases");
    source.latest(7, "releases/7");
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(error, SourceError::Package(OpenError::Symlink)),
        "{error:?}"
    );
    // latest.json.
    let target = Source::new();
    target.latest(7, "real");
    source.0.remove(LATEST_FILE);
    source
        .0
        .symlink(&target.path().join(LATEST_FILE), LATEST_FILE);
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(
            error,
            SourceError::Latest(LatestError::Open(OpenError::Symlink))
        ),
        "{error:?}"
    );
}

#[test]
fn a_source_without_its_files_is_reported() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = Source::new();
    let error = refused_untouched(&mut store, &root, &source.path().join("missing"));
    assert!(
        matches!(&error, SourceError::Directory(error) if error.kind() == io::ErrorKind::NotFound),
        "{error:?}"
    );
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(
            error,
            SourceError::Latest(LatestError::Open(OpenError::Missing))
        ),
        "{error:?}"
    );
    source.latest(7, "7");
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(error, SourceError::Package(OpenError::Missing)),
        "{error:?}"
    );
    source.0.write("7", b"a file, not a package");
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(error, SourceError::Package(OpenError::NotDirectory)),
        "{error:?}"
    );
}

#[test]
fn latest_json_is_a_bounded_regular_file_that_decodes() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = Source::new();
    std::fs::create_dir(source.path().join(LATEST_FILE)).unwrap();
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(
            error,
            SourceError::Latest(LatestError::Open(OpenError::NotRegularFile))
        ),
        "{error:?}"
    );
    std::fs::remove_dir(source.path().join(LATEST_FILE)).unwrap();
    // Refused without blocking on a writer that never comes.
    source.0.fifo(LATEST_FILE);
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(
            error,
            SourceError::Latest(LatestError::Open(OpenError::NotRegularFile))
        ),
        "{error:?}"
    );
    source.0.remove(LATEST_FILE);
    let mut large = b"{\"format\":1,\"sequence\":7,\"path\":\"7\"}".to_vec();
    large.resize(usize::try_from(crate::MAX_LATEST_BYTES).unwrap() + 1, b' ');
    source.0.write(LATEST_FILE, &large);
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(error, SourceError::Latest(LatestError::TooLarge)),
        "{error:?}"
    );
    source.0.write(
        LATEST_FILE,
        b"{\"format\":1,\"sequence\":7,\"path\":\"../7\"}",
    );
    let error = refused_untouched(&mut store, &root, source.path());
    assert!(
        matches!(
            error,
            SourceError::Latest(LatestError::Path(PathError::DotSegment))
        ),
        "{error:?}"
    );
}

#[test]
fn nothing_is_read_during_a_trial_or_with_a_corrupt_state() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[5]);
    store
        .write_state(State {
            current: None,
            previous: None,
            trial: Some(Trial {
                sequence: 5,
                launches: 1,
            }),
            highest: 5,
        })
        .unwrap();
    // The source does not exist: reading anything would be another error.
    let missing = root.path().join("no-source");
    let error = refused_untouched(&mut store, &root, &missing);
    assert!(
        matches!(
            error,
            SourceError::Install(InstallError::TrialInProgress { sequence: 5 })
        ),
        "{error:?}"
    );
    drop(store);
    std::fs::write(root.path().join(STATE_FILE), b"not json").unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let error = refused_untouched(&mut store, &root, &missing);
    assert!(
        matches!(
            error,
            SourceError::Install(InstallError::Store(StoreError::StateUnreadable))
        ),
        "{error:?}"
    );
}
