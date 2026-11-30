#![cfg(test)]
//! The package `tansy build` and `tansy publish` wrote to `fixtures/updates/hello` with the
//! test-only key, verified by this crate: the TypeScript tooling and the Rust verifier agree
//! on the format byte for byte. `packages/tansy-cli/src/update-fixture.test.ts` writes it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use tansy_updates::{
    AppId, ContentError, PackageError, PackageFile, PublicKey, Trust, VerifiedPackage, VerifyError,
};

/// The test-only seed `update.test-helper.ts` signs with; public, so never trusted by a runner.
const TEST_SEED: [u8; 32] = [0x5a; 32];

const APP: &str = "dev.tansy.test";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/updates")
}

/// The runner versions `packages/tansy/package.json` states, which the fixture's manifest
/// names and `rust-constants.test.ts` pins to the runner's own constants.
fn runner_versions() -> (u32, u32) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/tansy/package.json");
    let package: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let version =
        |name: &str| u32::try_from(package["tansyRunner"][name].as_u64().unwrap()).unwrap();
    (version("protocol"), version("hostInterface"))
}

fn public_key_text() -> String {
    fs::read_to_string(fixtures().join("test-key.pub")).unwrap()
}

fn trust() -> Trust {
    let (protocol, host_interface) = runner_versions();
    Trust {
        app: AppId::new(APP).unwrap(),
        key: PublicKey::from_base64(&public_key_text()).unwrap(),
        protocol,
        host_interface,
        modules: BTreeMap::new(),
    }
}

/// A copy of the fixture package in a fresh temp directory, removed on drop.
struct FixtureCopy(PathBuf);

impl FixtureCopy {
    fn new(name: &str) -> Self {
        let directory = Self::fresh(name);
        copy_tree(&fixtures().join("hello"), &directory);
        Self(directory)
    }

    /// An update source holding the fixture as `tansy publish` lays one out: the package
    /// at `1/` and `latest.json` naming it.
    fn source(name: &str) -> Self {
        let directory = Self::fresh(name);
        fs::create_dir(&directory).unwrap();
        copy_tree(&fixtures().join("hello"), &directory.join("1"));
        // `latestText` in packages/tansy-cli/src/update-source.ts, byte for byte.
        fs::write(
            directory.join("latest.json"),
            "{\"format\":1,\"sequence\":1,\"path\":\"1\"}\n",
        )
        .unwrap();
        Self(directory)
    }

    fn fresh(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "tansy-updates-fixture-{}-{name}",
            std::process::id()
        ));
        if directory.exists() {
            fs::remove_dir_all(&directory).unwrap();
        }
        directory
    }

    /// Flips the low bit of the byte at `offset` in the package file `path`.
    fn flip(&self, path: &str, offset: usize) {
        let target = self.0.join(path);
        let mut bytes = fs::read(&target).unwrap();
        bytes[offset] ^= 1;
        fs::write(target, bytes).unwrap();
    }
}

impl Drop for FixtureCopy {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn the_published_fixture_verifies() {
    let package = VerifiedPackage::verify(&fixtures().join("hello"), &trust()).unwrap();
    let manifest = package.manifest();
    assert_eq!(package.sequence(), 1);
    assert_eq!(manifest.app(), APP);
    assert_eq!(
        (manifest.protocol(), manifest.host_interface()),
        runner_versions()
    );
    assert_eq!(manifest.bundle().path.as_str(), "bundle.js");
    let files: Vec<&str> = manifest
        .files()
        .iter()
        .map(|entry| entry.path.as_str())
        .collect();
    assert_eq!(files, ["assets/pixel.png"]);
}

#[test]
fn the_fixture_key_is_the_test_seed_in_the_runner_key_form() {
    let derived = SigningKey::from_bytes(&TEST_SEED)
        .verifying_key()
        .to_bytes();
    assert_eq!(
        PublicKey::from_base64(&public_key_text())
            .unwrap()
            .to_bytes(),
        derived
    );
}

#[test]
fn a_tampered_asset_fails_its_digest() {
    let copy = FixtureCopy::new("asset");
    copy.flip("assets/pixel.png", 20);
    assert!(matches!(
        VerifiedPackage::verify(&copy.0, &trust()),
        Err(PackageError::Content {
            file: PackageFile::Asset(0),
            error: ContentError::Digest,
        })
    ));
}

#[test]
fn a_tampered_bundle_fails_its_digest() {
    let copy = FixtureCopy::new("bundle");
    copy.flip("bundle.js", 0);
    assert!(matches!(
        VerifiedPackage::verify(&copy.0, &trust()),
        Err(PackageError::Content {
            file: PackageFile::Bundle,
            error: ContentError::Digest,
        })
    ));
}

#[test]
fn a_tampered_manifest_fails_its_signature() {
    let copy = FixtureCopy::new("manifest");
    let manifest = fs::read_to_string(copy.0.join("manifest.json")).unwrap();
    let offset = manifest.find("\"sequence\": 1").unwrap() + "\"sequence\": ".len();
    // Sequence 1 becomes 0: still a valid manifest, so only the signature can refuse it.
    copy.flip("manifest.json", offset);
    assert!(matches!(
        VerifiedPackage::verify(&copy.0, &trust()),
        Err(PackageError::Verify(VerifyError::Signature))
    ));
}

#[test]
fn another_key_or_app_refuses_the_fixture() {
    let other = Trust {
        key: PublicKey::from_bytes(
            &SigningKey::from_bytes(&[0xa5; 32])
                .verifying_key()
                .to_bytes(),
        )
        .unwrap(),
        ..trust()
    };
    assert!(matches!(
        VerifiedPackage::verify(&fixtures().join("hello"), &other),
        Err(PackageError::Verify(VerifyError::Signature))
    ));
    let elsewhere = Trust {
        app: AppId::new("dev.tansy.other").unwrap(),
        ..trust()
    };
    assert!(matches!(
        VerifiedPackage::verify(&fixtures().join("hello"), &elsewhere),
        Err(PackageError::Verify(VerifyError::App))
    ));
}

#[cfg(any(target_vendor = "apple", target_os = "linux"))]
#[test]
fn the_fixture_installs_from_an_update_source() {
    use tansy_updates::{SourceCheck, Store};
    let source = FixtureCopy::source("source");
    // Removed on drop; the store creates it.
    let store = FixtureCopy(FixtureCopy::fresh("store"));
    let mut opened = Store::open(&store.0).unwrap();
    // Nothing embedded: the fixture's sequence 1 is above it.
    let check = opened.install_latest(&source.0, &trust(), 0).unwrap();
    let SourceCheck::Installed(installed) = check else {
        panic!("{check:?}")
    };
    assert_eq!(installed.sequence, 1);
    installed.collected.unwrap();
    let trial = opened.state().unwrap().trial.unwrap();
    assert_eq!((trial.sequence, trial.launches), (1, 0));
    assert_eq!(opened.package(1, &trust()).unwrap().sequence(), 1);
}

/// [`trust`] for a runner whose native modules are `modules`.
fn trust_with(modules: &[(&str, u32)]) -> Trust {
    Trust {
        modules: modules
            .iter()
            .map(|(name, version)| ((*name).to_owned(), *version))
            .collect(),
        ..trust()
    }
}

#[test]
fn the_published_modules_fixture_verifies_on_a_runner_with_echo_1_or_newer() {
    let fixture = fixtures().join("hello-modules");
    for runner in [
        trust_with(&[("echo", 1)]),
        trust_with(&[("echo", 7), ("files", 1)]),
    ] {
        let package = VerifiedPackage::verify(&fixture, &runner).unwrap();
        let modules: Vec<(&str, u32)> = package
            .manifest()
            .modules()
            .iter()
            .map(|requirement| (requirement.name.as_str(), requirement.minimum))
            .collect();
        assert_eq!(modules, [("echo", 1)]);
        assert_eq!(package.sequence(), 1);
    }
    // Every format 1 package needs nothing.
    let plain = VerifiedPackage::verify(&fixtures().join("hello"), &trust()).unwrap();
    assert!(plain.manifest().modules().is_empty());
}

#[test]
fn the_modules_fixture_is_refused_by_a_runner_without_echo_or_with_an_older_one() {
    let fixture = fixtures().join("hello-modules");
    for (runner, expected) in [
        (trust(), None),
        (trust_with(&[("files", 1)]), None),
        (trust_with(&[("echo", 0)]), Some(0)),
    ] {
        let result = VerifiedPackage::verify(&fixture, &runner);
        assert!(
            matches!(
                &result,
                Err(PackageError::Verify(VerifyError::Module { name, needed: 1, present }))
                    if name == "echo" && *present == expected
            ),
            "{result:?}"
        );
    }
}
