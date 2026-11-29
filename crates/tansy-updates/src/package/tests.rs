#![cfg(unix)]

use super::*;
use crate::ManifestError;
use crate::test_support::{
    BUNDLE, LOGO, TEST_SEED, TestDirectory, assets, base64, manifest, package, signature_bytes,
    trust,
};

fn verify(directory: &TestDirectory) -> Result<VerifiedPackage, PackageError> {
    VerifiedPackage::verify(directory.path(), &trust())
}

fn open_error(result: Result<VerifiedPackage, PackageError>) -> (PackageFile, OpenError) {
    match result {
        Err(PackageError::Open { file, error }) => (file, error),
        other => panic!("expected an open error, got {other:?}"),
    }
}

fn content_error(result: Result<VerifiedPackage, PackageError>) -> (PackageFile, ContentError) {
    match result {
        Err(PackageError::Content { file, error }) => (file, error),
        other => panic!("expected a content error, got {other:?}"),
    }
}

#[test]
fn a_complete_package_verifies_in_place() {
    let directory = package();
    let verified = verify(&directory).unwrap();
    assert_eq!(verified.sequence(), 7);
    assert_eq!(verified.manifest().files().len(), 2);
    assert_eq!(verified.bundle_path(), directory.path().join("bundle.js"));
    assert_eq!(verified.assets_dir(), directory.path().join("assets"));
    assert_eq!(verified.directory().path(), directory.path());
    assert_eq!(
        std::fs::read(verified.bundle_path()).unwrap(),
        BUNDLE.to_vec()
    );
}

#[test]
fn a_verified_package_reopens_its_files_through_the_directory() {
    let directory = package();
    let verified = verify(&directory).unwrap();
    let entry = &verified.manifest().files()[0];
    let mut reader =
        VerifyingReader::new(verified.directory().open_file(&entry.path).unwrap(), entry);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, LOGO);
    reader.finish().unwrap();
}

#[test]
fn files_the_manifest_does_not_list_are_ignored() {
    let directory = package();
    directory.write("assets/unlisted.png", b"x");
    directory.write("notes.txt", b"x");
    assert!(verify(&directory).is_ok());
}

#[test]
fn a_package_without_assets_verifies() {
    let directory = TestDirectory::new();
    directory.write("bundle.js", BUNDLE);
    directory.write_signed(&serde_json::to_vec(&manifest(BUNDLE, &[])).unwrap());
    let verified = verify(&directory).unwrap();
    assert!(verified.manifest().files().is_empty());
}

#[test]
fn the_signature_is_checked_before_any_listed_file_is_opened() {
    let directory = package();
    directory.remove("bundle.js");
    let manifest = std::fs::read(directory.path().join("manifest.json")).unwrap();
    let mut signature = signature_bytes(&TEST_SEED, &manifest);
    signature[0] ^= 1;
    directory.write("manifest.sig", base64(&signature).as_bytes());
    assert!(matches!(
        verify(&directory),
        Err(PackageError::Verify(VerifyError::Signature))
    ));
}

#[test]
fn a_malformed_signed_manifest_is_reported() {
    let directory = package();
    directory.write_signed(b"[]");
    assert!(matches!(
        verify(&directory),
        Err(PackageError::Verify(VerifyError::Manifest(
            ManifestError::WrongType { .. }
        )))
    ));
}

#[test]
fn a_missing_manifest_or_signature_is_reported() {
    let directory = package();
    directory.remove("manifest.sig");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Signature, OpenError::Missing)
    ));
    directory.remove("manifest.json");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Manifest, OpenError::Missing)
    ));
}

#[test]
fn an_oversized_manifest_or_signature_is_refused() {
    let directory = package();
    let cap = usize::try_from(MAX_MANIFEST_BYTES).unwrap();
    let mut manifest = serde_json::to_vec(&manifest(BUNDLE, &assets())).unwrap();
    manifest.resize(cap, b' ');
    directory.write_signed(&manifest);
    assert!(verify(&directory).is_ok());
    manifest.push(b' ');
    directory.write_signed(&manifest);
    assert!(matches!(
        verify(&directory),
        Err(PackageError::TooLarge {
            file: PackageFile::Manifest
        })
    ));
    let directory = package();
    let signature = std::fs::read(directory.path().join("manifest.sig")).unwrap();
    assert_eq!(signature.len() as u64, MAX_SIGNATURE_FILE_BYTES);
    directory.write("manifest.sig", &[signature, b"\n".to_vec()].concat());
    assert!(matches!(
        verify(&directory),
        Err(PackageError::TooLarge {
            file: PackageFile::Signature
        })
    ));
}

#[test]
fn a_symlinked_or_special_manifest_is_refused_without_blocking() {
    let directory = package();
    let elsewhere = TestDirectory::new();
    elsewhere.write(
        "manifest.json",
        &std::fs::read(directory.path().join("manifest.json")).unwrap(),
    );
    directory.remove("manifest.json");
    directory.symlink(&elsewhere.path().join("manifest.json"), "manifest.json");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Manifest, OpenError::Symlink)
    ));
    directory.remove("manifest.json");
    directory.fifo("manifest.json");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Manifest, OpenError::NotRegularFile)
    ));
    directory.remove("manifest.sig");
    std::fs::create_dir(directory.path().join("manifest.sig")).unwrap();
    directory.remove("manifest.json");
    directory.write("manifest.json", b"{}");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Signature, OpenError::NotRegularFile)
    ));
}

#[test]
fn a_missing_listed_file_is_reported() {
    let directory = package();
    directory.remove("assets/icons/x.jpg");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Asset(1), OpenError::Missing)
    ));
    directory.remove("bundle.js");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Bundle, OpenError::Missing)
    ));
}

#[test]
fn a_listed_file_with_other_contents_fails() {
    let directory = package();
    directory.write(
        "assets/logo.png",
        &LOGO.iter().map(|byte| byte ^ 1).collect::<Vec<_>>(),
    );
    assert!(matches!(
        content_error(verify(&directory)),
        (PackageFile::Asset(0), ContentError::Digest)
    ));
}

#[test]
fn a_shorter_or_longer_listed_file_fails() {
    let directory = package();
    directory.write("bundle.js", &BUNDLE[1..]);
    assert!(matches!(
        content_error(verify(&directory)),
        (PackageFile::Bundle, ContentError::Shorter)
    ));
    directory.write("bundle.js", &[BUNDLE, b";"].concat());
    assert!(matches!(
        content_error(verify(&directory)),
        (PackageFile::Bundle, ContentError::Longer)
    ));
}

#[test]
fn a_symlinked_listed_file_is_refused() {
    let directory = package();
    let elsewhere = TestDirectory::new();
    elsewhere.write("logo.png", LOGO);
    directory.remove("assets/logo.png");
    directory.symlink(&elsewhere.path().join("logo.png"), "assets/logo.png");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Asset(0), OpenError::Symlink)
    ));
}

#[test]
fn a_symlink_inside_the_package_is_refused_too() {
    let directory = package();
    directory.write("assets/copy.png", LOGO);
    directory.remove("assets/logo.png");
    directory.symlink(Path::new("copy.png"), "assets/logo.png");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Asset(0), OpenError::Symlink)
    ));
}

#[test]
fn a_symlinked_directory_on_the_path_is_refused() {
    let directory = package();
    let elsewhere = TestDirectory::new();
    for (path, contents) in assets() {
        elsewhere.write(path, contents);
    }
    std::fs::remove_dir_all(directory.path().join("assets")).unwrap();
    directory.symlink(&elsewhere.path().join("assets"), "assets");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Asset(0), OpenError::Symlink)
    ));
}

#[test]
fn a_listed_directory_or_fifo_is_refused_without_blocking() {
    let directory = package();
    directory.remove("bundle.js");
    std::fs::create_dir(directory.path().join("bundle.js")).unwrap();
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Bundle, OpenError::NotRegularFile)
    ));
    std::fs::remove_dir(directory.path().join("bundle.js")).unwrap();
    directory.fifo("bundle.js");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Bundle, OpenError::NotRegularFile)
    ));
}

#[test]
fn a_file_where_a_directory_belongs_is_refused() {
    let directory = package();
    std::fs::remove_dir_all(directory.path().join("assets/icons")).unwrap();
    directory.write("assets/icons", b"not a directory");
    assert!(matches!(
        open_error(verify(&directory)),
        (PackageFile::Asset(1), OpenError::NotDirectory)
    ));
}

#[test]
fn the_package_directory_must_be_a_directory() {
    let directory = TestDirectory::new();
    assert!(matches!(
        VerifiedPackage::verify(&directory.path().join("absent"), &trust()),
        Err(PackageError::Directory(_))
    ));
    directory.write("file", b"x");
    assert!(matches!(
        VerifiedPackage::verify(&directory.path().join("file"), &trust()),
        Err(PackageError::Directory(_))
    ));
    directory.fifo("fifo");
    assert!(matches!(
        VerifiedPackage::verify(&directory.path().join("fifo"), &trust()),
        Err(PackageError::Directory(_))
    ));
}

#[test]
fn errors_name_the_file_without_echoing_untrusted_text() {
    assert_eq!(PackageFile::Manifest.to_string(), "manifest.json");
    assert_eq!(PackageFile::Signature.to_string(), "manifest.sig");
    assert_eq!(PackageFile::Bundle.to_string(), "the bundle");
    assert_eq!(PackageFile::Asset(4).to_string(), "files[4]");
}

fn open_for_launch(directory: &TestDirectory) -> Result<LaunchPackage, PackageError> {
    LaunchPackage::open_for_launch(directory.path(), &trust())
}

#[test]
fn a_launch_check_keeps_the_bundle_bytes_that_verified() {
    let directory = package();
    let checked = open_for_launch(&directory).unwrap();
    // Rewritten after the check: what the launch runs is still what verified.
    directory.write("bundle.js", b"globalThis.ok = false;\n");
    assert_eq!(checked.sequence(), 7);
    assert_eq!(checked.manifest().files().len(), 2);
    assert_eq!(checked.directory().path(), directory.path());
    assert_eq!(checked.bundle_path(), directory.path().join("bundle.js"));
    assert_eq!(checked.assets_dir(), directory.path().join("assets"));
    assert_eq!(checked.bundle(), BUNDLE);
    assert_eq!(checked.into_bundle(), BUNDLE);
}

#[test]
fn a_launch_package_debug_prints_the_bundle_length_not_its_bytes() {
    let checked = open_for_launch(&package()).unwrap();
    let printed = format!("{checked:?}");
    assert!(
        printed.contains(&format!("bundle_bytes: {}", BUNDLE.len())),
        "{printed}"
    );
    let first_bytes = format!("{}, {}", BUNDLE[0], BUNDLE[1]);
    assert!(!printed.contains(&first_bytes), "{printed}");
}

#[test]
fn a_launch_check_hashes_the_bundle_and_not_the_assets() {
    let directory = package();
    let flipped = |bytes: &[u8]| bytes.iter().map(|byte| byte ^ 1).collect::<Vec<_>>();
    directory.write("assets/logo.png", &flipped(LOGO));
    open_for_launch(&directory).unwrap();
    assert!(matches!(
        content_error(verify(&directory)),
        (PackageFile::Asset(0), ContentError::Digest)
    ));
    directory.write("bundle.js", &flipped(BUNDLE));
    assert!(matches!(
        open_for_launch(&directory),
        Err(PackageError::Content {
            file: PackageFile::Bundle,
            error: ContentError::Digest,
        })
    ));
}

#[test]
fn a_launch_check_refuses_an_asset_of_another_size_or_shape() {
    let launch_error = |directory: &TestDirectory| match open_for_launch(directory) {
        Err(error) => error,
        Ok(package) => panic!("expected a launch check failure, got {package:?}"),
    };
    let directory = package();
    directory.write("assets/logo.png", &LOGO[1..]);
    assert!(matches!(
        launch_error(&directory),
        PackageError::Content {
            file: PackageFile::Asset(0),
            error: ContentError::Shorter,
        }
    ));
    directory.write("assets/logo.png", &[LOGO, b"x"].concat());
    assert!(matches!(
        launch_error(&directory),
        PackageError::Content {
            file: PackageFile::Asset(0),
            error: ContentError::Longer,
        }
    ));
    directory.remove("assets/logo.png");
    assert!(matches!(
        launch_error(&directory),
        PackageError::Open {
            file: PackageFile::Asset(0),
            error: OpenError::Missing,
        }
    ));
    directory.write("assets/copy.png", LOGO);
    directory.symlink(Path::new("copy.png"), "assets/logo.png");
    assert!(matches!(
        launch_error(&directory),
        PackageError::Open {
            file: PackageFile::Asset(0),
            error: OpenError::Symlink,
        }
    ));
    directory.remove("assets/logo.png");
    directory.fifo("assets/logo.png");
    assert!(matches!(
        launch_error(&directory),
        PackageError::Open {
            file: PackageFile::Asset(0),
            error: OpenError::NotRegularFile,
        }
    ));
    directory.remove("assets/logo.png");
    std::fs::create_dir(directory.path().join("assets/logo.png")).unwrap();
    assert!(matches!(
        launch_error(&directory),
        PackageError::Open {
            file: PackageFile::Asset(0),
            error: OpenError::NotRegularFile,
        }
    ));
}
