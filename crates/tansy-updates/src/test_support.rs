//! Builds signed packages in temp directories with a fixed test key, so every fixture is
//! reproducible. The seed is public and test-only; no real key exists in the repository.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{PublicKey, Trust};

/// The deterministic Ed25519 seed every test signs with.
pub(crate) const TEST_SEED: [u8; 32] = [0x5a; 32];

/// A second key, for "signed by someone else".
pub(crate) const OTHER_SEED: [u8; 32] = [0xa5; 32];

pub(crate) const APP: &str = "dev.tansy.test";

pub(crate) const PROTOCOL: u32 = 54;

pub(crate) const HOST_INTERFACE: u32 = 3;

/// The embedded bundle's sequence where a test is not about it: nothing is embedded, so
/// every stored sequence (at least 1) is above it.
pub(crate) const NOTHING_EMBEDDED: u64 = 0;

pub(crate) fn signing_key() -> SigningKey {
    SigningKey::from_bytes(&TEST_SEED)
}

pub(crate) fn trust() -> Trust {
    Trust {
        app: APP.to_owned(),
        key: PublicKey::from_bytes(&signing_key().verifying_key().to_bytes()).unwrap(),
        protocol: PROTOCOL,
        host_interface: HOST_INTERFACE,
    }
}

/// The detached signature of `bytes`, raw.
pub(crate) fn signature_bytes(seed: &[u8; 32], bytes: &[u8]) -> [u8; 64] {
    SigningKey::from_bytes(seed).sign(bytes).to_bytes()
}

/// `manifest.sig` text for `bytes`: one base64 line and a newline.
pub(crate) fn sign(bytes: &[u8]) -> String {
    format!("{}\n", base64(&signature_bytes(&TEST_SEED, bytes)))
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for group in bytes.chunks(3) {
        let first = group[0];
        let second = group.get(1).copied().unwrap_or(0);
        let third = group.get(2).copied().unwrap_or(0);
        encoded.push(char::from(ALPHABET[usize::from(first >> 2)]));
        encoded.push(char::from(
            ALPHABET[usize::from(((first & 3) << 4) | (second >> 4))],
        ));
        encoded.push(if group.len() > 1 {
            char::from(ALPHABET[usize::from(((second & 15) << 2) | (third >> 6))])
        } else {
            '='
        });
        encoded.push(if group.len() > 2 {
            char::from(ALPHABET[usize::from(third & 63)])
        } else {
            '='
        });
    }
    encoded
}

/// Lowercase hex, two digits per byte.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").unwrap();
        text
    })
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// A `{path, bytes, sha256}` entry describing `contents` exactly.
pub(crate) fn entry(path: &str, contents: &[u8]) -> Value {
    json!({ "path": path, "bytes": contents.len(), "sha256": sha256_hex(contents) })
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
    json!({
        "format": 1,
        "app": APP,
        "sequence": sequence,
        "protocol": PROTOCOL,
        "hostInterface": HOST_INTERFACE,
        "bundle": entry("bundle.js", bundle),
        "files": assets.iter().map(|(path, contents)| entry(path, contents)).collect::<Vec<_>>(),
    })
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
            "tansy-updates-{}-{}",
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
