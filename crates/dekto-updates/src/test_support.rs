//! Builds signed packages in temp directories with a fixed test key, so every fixture is
//! reproducible. The seed is public and test-only; no real key exists in the repository.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

pub(crate) use crate::testing::{
    TEST_APP as APP, TEST_SEED, base64, entry, hex, sha256_hex, sign, signature_bytes,
};
use crate::testing::{TestPackage, test_key};
use crate::{AppId, Trust};

/// A second key, for "signed by someone else".
pub(crate) const OTHER_SEED: [u8; 32] = [0xa5; 32];

pub(crate) const PROTOCOL: u32 = 54;

pub(crate) const HOST_INTERFACE: u32 = 6;

/// The embedded bundle's sequence where a test is not about it: nothing is embedded, so
/// every stored sequence (at least 1) is above it.
pub(crate) const NOTHING_EMBEDDED: u64 = 0;

pub(crate) fn signing_key() -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&TEST_SEED)
}

pub(crate) fn trust() -> Trust {
    Trust {
        app: AppId::new(APP).unwrap(),
        key: test_key().unwrap(),
        protocol: PROTOCOL,
        host_interface: HOST_INTERFACE,
        modules: BTreeMap::new(),
    }
}

/// [`trust`] for a runner whose native modules are `modules`, each name with its version.
pub(crate) fn trust_with(modules: &[(&str, u32)]) -> Trust {
    Trust {
        modules: modules
            .iter()
            .map(|(name, version)| ((*name).to_owned(), *version))
            .collect(),
        ..trust()
    }
}

/// A valid format 1 manifest for [`trust`] describing these contents exactly.
pub(crate) fn manifest(bundle: &[u8], assets: &[(&str, &[u8])]) -> Value {
    manifest_with_sequence(bundle, assets, 7)
}

/// [`manifest`] with another sequence.
pub(crate) fn manifest_with_sequence(
    bundle: &[u8],
    assets: &[(&str, &[u8])],
    sequence: u64,
) -> Value {
    TestPackage {
        app: APP,
        sequence,
        protocol: PROTOCOL,
        host_interface: HOST_INTERFACE,
        bundle,
        assets,
        modules: &[],
    }
    .manifest()
}

pub(crate) const BUNDLE: &[u8] = b"globalThis.ok = true;\n";

pub(crate) const LOGO: &[u8] = b"\x89PNG not really";

pub(crate) const ICON: &[u8] = b"\xff\xd8 not really a jpeg";

/// The happy-path asset list: two files, one nested.
pub(crate) fn assets() -> Vec<(&'static str, &'static [u8])> {
    vec![("assets/logo.png", LOGO), ("assets/icons/x.jpg", ICON)]
}

static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

/// A fresh directory under the system temp dir, removed on drop.
pub(crate) struct TestDirectory(PathBuf);

impl TestDirectory {
    pub(crate) fn new() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "dekto-updates-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// Writes `contents` at the package-relative `path`, creating its directories.
    pub(crate) fn write(&self, path: &str, contents: &[u8]) {
        let target = self.0.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, contents).unwrap();
    }

    /// Writes `manifest` and a valid signature of its exact bytes.
    pub(crate) fn write_signed(&self, manifest: &[u8]) {
        self.write("manifest.json", manifest);
        self.write("manifest.sig", sign(manifest).as_bytes());
    }

    pub(crate) fn remove(&self, path: &str) {
        std::fs::remove_file(self.0.join(path)).unwrap();
    }

    #[cfg(unix)]
    pub(crate) fn fifo(&self, path: &str) {
        let status = std::process::Command::new("mkfifo")
            .arg(self.0.join(path))
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[cfg(unix)]
    pub(crate) fn symlink(&self, target: &Path, path: &str) {
        std::os::unix::fs::symlink(target, self.0.join(path)).unwrap();
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

/// A complete signed package: [`BUNDLE`], [`assets`] and their manifest, sequence 7.
pub(crate) fn package() -> TestDirectory {
    package_with_sequence(7)
}

/// [`package`] signed with another sequence.
pub(crate) fn package_with_sequence(sequence: u64) -> TestDirectory {
    let directory = TestDirectory::new();
    directory.write("bundle.js", BUNDLE);
    for (path, contents) in assets() {
        directory.write(path, contents);
    }
    directory.write_signed(
        &serde_json::to_vec(&manifest_with_sequence(BUNDLE, &assets(), sequence)).unwrap(),
    );
    directory
}
