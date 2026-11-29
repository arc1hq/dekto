//! `install_latest` over HTTPS through an in-memory server, so every response rule and the
//! order of requests are checked without a network. The real client and TLS are in
//! `https/tls_tests.rs`.

use std::time::Duration;

use super::tests::{Source, snapshot};
use super::*;
use crate::https::tests::{BASE, FakeServer, Reply};
use crate::https::{FetchError, HttpsConfig, Timeout};
use crate::state::{State, Trial};
use crate::store::crash_tests::{record, recorded};
use crate::store::tests::store_with;
use crate::store::{Launch, StoreError};
use crate::test_support::{
    BUNDLE, NOTHING_EMBEDDED, OTHER_SEED, TestDirectory, base64, signature_bytes, trust,
};
use crate::trust::MAX_SIGNATURE_FILE_BYTES;
use crate::{
    ContentError, MAX_LATEST_BYTES, MAX_MANIFEST_BYTES, PackageError, PackageFile, VerifyError,
};

/// The files a full install of package 7 at `7/` requests, in order.
const PACKAGE_7: [&str; 6] = [
    "latest.json",
    "7/manifest.json",
    "7/manifest.sig",
    "7/bundle.js",
    "7/assets/logo.png",
    "7/assets/icons/x.jpg",
];

fn https() -> HttpsSource {
    HttpsSource::new(BASE, HttpsConfig::default()).unwrap()
}

fn check(store: &mut Store, server: &FakeServer) -> Result<SourceCheck, SourceError> {
    store.install_latest_through(server, &https(), &trust(), NOTHING_EMBEDDED)
}

/// Checks `server` into `store`, and asserts that the store root is as it was: no package,
/// no state change and no staging directory left behind.
fn refused(store: &mut Store, root: &TestDirectory, server: &FakeServer) -> SourceError {
    let before = snapshot(root);
    let error = check(store, server).unwrap_err();
    assert_eq!(snapshot(root), before, "{error:?}");
    error
}

/// [`refused`], for a refusal before the install creates anything.
fn refused_untouched(store: &mut Store, root: &TestDirectory, server: &FakeServer) -> SourceError {
    record(None);
    let error = refused(store, root, server);
    assert_eq!(recorded(), [], "{error:?}");
    error
}

/// The [`PackageError`] inside an install refusal.
fn package_error(error: SourceError) -> PackageError {
    match error {
        SourceError::Install(InstallError::Package(error)) => error,
        other => panic!("not a package refusal: {other:?}"),
    }
}

#[test]
fn an_https_source_installs_its_newest_package_on_trial() {
    let root = TestDirectory::new();
    let mut store = Store::open(root.path()).unwrap();
    let source = Source::new();
    source.package("6", 6);
    source.publish(7);
    let server = FakeServer::new(source.path().to_path_buf());
    let SourceCheck::Installed(installed) = check(&mut store, &server).unwrap() else {
        panic!("package 7 is newer than an empty store")
    };
    assert_eq!(installed.sequence, 7);
    installed.collected.unwrap();
    assert_eq!(server.requests(), PACKAGE_7);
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
    // The store's existing rules take it from here: the next launch tries it.
    let choice = store.choose_launch(NOTHING_EMBEDDED, &trust());
    let Launch::Trial(package) = choice.launch else {
        panic!("{:?}", choice.launch)
    };
    assert_eq!(package.sequence(), 7);
    assert_eq!(package.bundle(), BUNDLE);
}

#[test]
fn a_package_path_is_requested_as_joined() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[4]);
    let source = Source::new();
    source.package("releases/v5+b@x", 5);
    source.latest(5, "releases/v5+b@x");
    let server = FakeServer::new(source.path().to_path_buf());
    let check = check(&mut store, &server).unwrap();
    assert!(
        matches!(check, SourceCheck::Installed(Installed { sequence: 5, .. })),
        "{check:?}"
    );
    assert_eq!(
        server.requests().get(1).map(String::as_str),
        Some("releases/v5%2Bb@x/manifest.json")
    );
}

#[test]
fn a_hint_not_above_the_floor_requests_nothing_else() {
    for (installed, embedded, hint, floor) in
        [(&[5_u64][..], NOTHING_EMBEDDED, 5, 5), (&[], 9, 7, 9)]
    {
        let root = TestDirectory::new();
        let mut store = store_with(&root, installed);
        let source = Source::new();
        source.latest(hint, "missing");
        let server = FakeServer::new(source.path().to_path_buf());
        let before = snapshot(&root);
        let check = store
            .install_latest_through(&server, &https(), &trust(), embedded)
            .unwrap();
        assert!(
            matches!(check, SourceCheck::NothingNewer { latest, floor: found } if latest == hint && found == floor),
            "{check:?}"
        );
        assert_eq!(server.requests(), ["latest.json"]);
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
    let server = FakeServer::new(source.path().to_path_buf());
    let error = refused_untouched(&mut store, &root, &server);
    assert!(
        matches!(
            error,
            SourceError::Install(InstallError::Stale {
                sequence: 3,
                highest: 5,
                ..
            })
        ),
        "{error:?}"
    );
    assert_eq!(
        server.requests(),
        ["latest.json", "9/manifest.json", "9/manifest.sig"]
    );
}

#[test]
fn a_bad_signature_requests_no_listed_file() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[4]);
    let source = Source::new();
    let package = source.publish(7);
    let manifest = std::fs::read(package.join("manifest.json")).unwrap();
    let signature = format!("{}\n", base64(&signature_bytes(&OTHER_SEED, &manifest)));
    std::fs::write(package.join("manifest.sig"), signature).unwrap();
    let server = FakeServer::new(source.path().to_path_buf());
    let error = package_error(refused_untouched(&mut store, &root, &server));
    assert!(
        matches!(error, PackageError::Verify(VerifyError::Signature)),
        "{error:?}"
    );
    assert_eq!(server.requests(), PACKAGE_7[..3]);
}

#[test]
fn a_tampered_file_is_refused_and_nothing_stays() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[4]);
    let source = Source::new();
    source.publish(7);
    let server = FakeServer::new(source.path().to_path_buf());
    let mut tampered = BUNDLE.to_vec();
    tampered[0] ^= 1;
    server.reply("7/bundle.js", Reply::ok(&tampered));
    // `refused` compares the whole store root: the staging directory is gone too.
    let error = package_error(refused(&mut store, &root, &server));
    assert!(
        matches!(
            error,
            PackageError::Content {
                file: PackageFile::Bundle,
                error: ContentError::Digest,
            }
        ),
        "{error:?}"
    );
    assert_eq!(server.requests(), PACKAGE_7[..4]);
}

/// The bytes of every file a full install requests before `path`, as the fake serves them.
fn bytes_before(source: &Source, path: &str) -> u64 {
    PACKAGE_7
        .iter()
        .take_while(|requested| **requested != path)
        .map(|earlier| {
            std::fs::metadata(source.path().join(earlier))
                .unwrap()
                .len()
        })
        .sum()
}

#[test]
fn a_listed_file_is_read_at_most_one_byte_past_its_signed_size() {
    let signed = BUNDLE.len() as u64;
    for (body, read) in [
        ([BUNDLE, &[b'x'; 4096]].concat(), signed + 1),
        (BUNDLE[..BUNDLE.len() - 1].to_vec(), signed - 1),
    ] {
        let root = TestDirectory::new();
        let mut store = store_with(&root, &[4]);
        let source = Source::new();
        source.publish(7);
        let server = FakeServer::new(source.path().to_path_buf());
        server.reply("7/bundle.js", Reply::without_length(&body));
        let error = package_error(refused(&mut store, &root, &server));
        let longer = read > signed;
        assert!(
            matches!(
                error,
                PackageError::Content {
                    file: PackageFile::Bundle,
                    error: ContentError::Longer,
                } if longer
            ) || matches!(
                error,
                PackageError::Content {
                    file: PackageFile::Bundle,
                    error: ContentError::Shorter,
                } if !longer
            ),
            "{error:?}"
        );
        assert_eq!(server.served() - bytes_before(&source, "7/bundle.js"), read);
    }
}

#[test]
fn a_content_length_that_is_not_the_signed_size_is_refused_unread() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[4]);
    let source = Source::new();
    source.publish(7);
    let server = FakeServer::new(source.path().to_path_buf());
    let mut longer = BUNDLE.to_vec();
    longer.push(b'\n');
    server.reply("7/bundle.js", Reply::ok(&longer));
    let error = package_error(refused(&mut store, &root, &server));
    let signed = BUNDLE.len() as u64;
    assert!(
        matches!(
            error,
            PackageError::Fetch {
                file: PackageFile::Bundle,
                error: FetchError::LengthMismatch { declared, signed: found },
            } if declared == signed + 1 && found == signed
        ),
        "{error:?}"
    );
    assert_eq!(
        server.served(),
        bytes_before(&source, "7/bundle.js"),
        "no byte of the bundle is read"
    );
}

#[test]
fn each_capped_file_is_read_at_most_one_byte_past_its_cap() {
    for (path, cap) in [
        ("latest.json", MAX_LATEST_BYTES),
        ("7/manifest.json", MAX_MANIFEST_BYTES),
        ("7/manifest.sig", MAX_SIGNATURE_FILE_BYTES),
    ] {
        for declared in [false, true] {
            let root = TestDirectory::new();
            let mut store = store_with(&root, &[4]);
            let source = Source::new();
            source.publish(7);
            let server = FakeServer::new(source.path().to_path_buf());
            let body = vec![b' '; usize::try_from(cap).unwrap() + 4096];
            let reply = if declared {
                // A Content-Length over the cap: refused before the body.
                Reply {
                    content_length: vec![(cap + 1).to_string().into_bytes()],
                    ..Reply::without_length(&body)
                }
            } else {
                // No Content-Length: the body is read one byte past the cap, no further.
                Reply::without_length(&body)
            };
            server.reply(path, reply);
            let error = refused_untouched(&mut store, &root, &server);
            let refused = match error {
                SourceError::Latest(LatestError::TooLarge) => "latest.json",
                SourceError::Install(InstallError::Package(PackageError::TooLarge {
                    file: PackageFile::Manifest,
                })) => "7/manifest.json",
                SourceError::Install(InstallError::Package(PackageError::TooLarge {
                    file: PackageFile::Signature,
                })) => "7/manifest.sig",
                other => panic!("{path}: {other:?}"),
            };
            assert_eq!(refused, path);
            assert_eq!(
                server.served() - bytes_before(&source, path),
                if declared { 0 } else { cap + 1 },
                "{path}, Content-Length {declared}"
            );
        }
    }
}

#[test]
fn a_refused_response_is_reported_for_its_file() {
    type Expected = fn(&SourceError) -> bool;
    let cases: [(&str, Reply, Expected); 4] = [
        ("latest.json", Reply::status(404), |error| {
            matches!(
                error,
                SourceError::Latest(LatestError::Fetch(FetchError::Status { status: 404 }))
            )
        }),
        ("latest.json", Reply::status(302), |error| {
            matches!(
                error,
                SourceError::Latest(LatestError::Fetch(FetchError::Redirect { status: 302 }))
            )
        }),
        (
            "7/manifest.json",
            Reply {
                content_encoding: vec![b"gzip".to_vec()],
                ..Reply::ok(b"{}")
            },
            |error| {
                matches!(
                    error,
                    SourceError::Install(InstallError::Package(PackageError::Fetch {
                        file: PackageFile::Manifest,
                        error: FetchError::ContentEncoding,
                    }))
                )
            },
        ),
        ("7/assets/logo.png", Reply::status(500), |error| {
            matches!(
                error,
                SourceError::Install(InstallError::Package(PackageError::Fetch {
                    file: PackageFile::Asset(0),
                    error: FetchError::Status { status: 500 },
                }))
            )
        }),
    ];
    for (path, reply, expected) in cases {
        let root = TestDirectory::new();
        let mut store = store_with(&root, &[4]);
        let source = Source::new();
        source.publish(7);
        let server = FakeServer::new(source.path().to_path_buf());
        server.reply(path, reply);
        let error = refused(&mut store, &root, &server);
        assert!(expected(&error), "{path}: {error:?}");
        let position = PACKAGE_7.iter().position(|file| *file == path).unwrap();
        assert_eq!(server.requests(), PACKAGE_7[..=position], "{path}");
    }
}

#[test]
fn the_deadline_ends_an_install_partway() {
    let root = TestDirectory::new();
    let mut store = store_with(&root, &[4]);
    let source = Source::new();
    source.publish(7);
    // Four requests fit in the deadline; the fifth would start after it.
    let server = FakeServer::with_step(source.path().to_path_buf(), Duration::from_secs(10));
    let https = HttpsSource::new(
        BASE,
        HttpsConfig::default().with_deadline(Duration::from_secs(40)),
    )
    .unwrap();
    let before = snapshot(&root);
    let error = store
        .install_latest_through(&server, &https, &trust(), NOTHING_EMBEDDED)
        .unwrap_err();
    assert_eq!(snapshot(&root), before);
    assert!(matches!(
        package_error(error),
        PackageError::Fetch {
            file: PackageFile::Asset(0),
            error: FetchError::Timeout(Timeout::Deadline),
        }
    ),);
    assert_eq!(server.requests(), PACKAGE_7[..4]);
}

#[test]
fn nothing_is_requested_during_a_trial_or_with_a_corrupt_state() {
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
    let source = Source::new();
    source.publish(7);
    let server = FakeServer::new(source.path().to_path_buf());
    let error = refused_untouched(&mut store, &root, &server);
    assert!(
        matches!(
            error,
            SourceError::Install(InstallError::TrialInProgress { sequence: 5 })
        ),
        "{error:?}"
    );
    drop(store);
    std::fs::write(root.path().join(crate::store::STATE_FILE), b"not json").unwrap();
    let mut store = Store::open(root.path()).unwrap();
    let error = refused_untouched(&mut store, &root, &server);
    assert!(
        matches!(
            error,
            SourceError::Install(InstallError::Store(StoreError::StateUnreadable))
        ),
        "{error:?}"
    );
    assert_eq!(server.requests(), Vec::<String>::new());
}
