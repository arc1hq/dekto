//! Signed packages for tests, written with a fixed, public test key, and this crate's HTTPS
//! client trusting dekto-net's loopback HTTPS test server ([`tls`](crate::testing::tls)):
//! this crate's own tests and, through the `test-support` feature, the runner's. Nothing
//! here panics, so it is held to the production lint rules; failures are returned.
//!
//! The seed is public and test-only: a runner given its key trusts anything anyone signs.

use std::io;
use std::path::Path;

use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::{
    ASSETS_DIR, BUNDLE_PATH, MANIFEST_FILE, MANIFEST_FORMAT, MODULES_MANIFEST_FORMAT, PublicKey,
    SIGNATURE_FILE,
};

pub mod tls;

/// The deterministic Ed25519 seed test packages are signed with.
pub const TEST_SEED: [u8; 32] = [0x5a; 32];

/// The app id test packages are for.
pub const TEST_APP: &str = "dev.dekto.test";

/// The key that verifies packages signed with [`TEST_SEED`].
///
/// # Errors
/// Never in practice: the seed's key is a valid, not small-order point, which this crate's
/// tests pin.
pub fn test_key() -> Result<PublicKey, crate::KeyError> {
    PublicKey::from_bytes(
        &SigningKey::from_bytes(&TEST_SEED)
            .verifying_key()
            .to_bytes(),
    )
}

/// The detached signature of `bytes` under `seed`, raw.
#[must_use]
pub fn signature_bytes(seed: &[u8; 32], bytes: &[u8]) -> [u8; 64] {
    SigningKey::from_bytes(seed).sign(bytes).to_bytes()
}

/// `manifest.sig` text for `bytes` under [`TEST_SEED`]: one base64 line and a newline.
#[must_use]
pub fn sign(bytes: &[u8]) -> String {
    format!("{}\n", base64(&signature_bytes(&TEST_SEED, bytes)))
}

/// Canonical padded standard base64.
#[must_use]
pub fn base64(bytes: &[u8]) -> String {
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let mut padded = [0_u8; 3];
        for (slot, byte) in padded.iter_mut().zip(group) {
            *slot = *byte;
        }
        let [first, second, third] = padded;
        encoded.push(symbol(first >> 2));
        encoded.push(symbol(((first & 3) << 4) | (second >> 4)));
        encoded.push(if group.len() > 1 {
            symbol(((second & 15) << 2) | (third >> 6))
        } else {
            '='
        });
        encoded.push(if group.len() > 2 { symbol(third) } else { '=' });
    }
    encoded
}

/// The base64 symbol of the low six bits of `value`.
fn symbol(value: u8) -> char {
    char::from(match value & 63 {
        sextet @ 0..=25 => b'A' + sextet,
        sextet @ 26..=51 => b'a' + (sextet - 26),
        sextet @ 52..=61 => b'0' + (sextet - 52),
        62 => b'+',
        _ => b'/',
    })
}

/// Lowercase hex, two digits per byte.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 15])
        .map(|nibble| {
            char::from(if nibble < 10 {
                b'0' + nibble
            } else {
                b'a' + nibble - 10
            })
        })
        .collect()
}

/// The lowercase hex sha256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// A `{path, bytes, sha256}` manifest entry describing `contents` exactly.
#[must_use]
pub fn entry(path: &str, contents: &[u8]) -> Value {
    json!({ "path": path, "bytes": contents.len(), "sha256": sha256_hex(contents) })
}

/// What a test package holds and is signed for.
#[derive(Debug, Clone, Copy)]
pub struct TestPackage<'contents> {
    /// The manifest's `app`.
    pub app: &'contents str,
    /// The manifest's `sequence`.
    pub sequence: u64,
    /// The manifest's `protocol`.
    pub protocol: u32,
    /// The manifest's `hostInterface`.
    pub host_interface: u32,
    /// `bundle.js`.
    pub bundle: &'contents [u8],
    /// Each listed file, its path under `assets/`.
    pub assets: &'contents [(&'contents str, &'contents [u8])],
    /// The native modules the package needs, each name with its minimum version: none
    /// writes format 1, any writes format 2 with them as `modules`.
    pub modules: &'contents [(&'contents str, u32)],
}

impl TestPackage<'_> {
    /// The manifest describing these contents exactly: format 1, or format 2 when the
    /// package needs modules.
    #[must_use]
    pub fn manifest(&self) -> Value {
        let mut manifest = Map::new();
        let format = if self.modules.is_empty() {
            MANIFEST_FORMAT
        } else {
            MODULES_MANIFEST_FORMAT
        };
        manifest.insert("format".to_owned(), json!(format));
        manifest.insert("app".to_owned(), json!(self.app));
        manifest.insert("sequence".to_owned(), json!(self.sequence));
        manifest.insert("protocol".to_owned(), json!(self.protocol));
        manifest.insert("hostInterface".to_owned(), json!(self.host_interface));
        manifest.insert("bundle".to_owned(), entry(BUNDLE_PATH, self.bundle));
        let files: Vec<Value> = self
            .assets
            .iter()
            .map(|(path, contents)| entry(path, contents))
            .collect();
        manifest.insert("files".to_owned(), Value::Array(files));
        if !self.modules.is_empty() {
            let modules: Map<String, Value> = self
                .modules
                .iter()
                .map(|(name, minimum)| ((*name).to_owned(), json!(minimum)))
                .collect();
            manifest.insert("modules".to_owned(), Value::Object(modules));
        }
        Value::Object(manifest)
    }

    /// Writes the package into `directory`, creating it and the directories its files
    /// need, with `manifest.sig` signed by [`TEST_SEED`].
    ///
    /// # Errors
    /// Returns the first filesystem failure, or a path that is not under `assets/`.
    pub fn write(&self, directory: &Path) -> io::Result<()> {
        std::fs::create_dir_all(directory)?;
        std::fs::write(directory.join(BUNDLE_PATH), self.bundle)?;
        for (path, contents) in self.assets {
            if !path.starts_with(&format!("{ASSETS_DIR}/")) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a test asset's path is under assets/",
                ));
            }
            let target = directory.join(path);
            std::fs::create_dir_all(target.parent().unwrap_or(directory))?;
            std::fs::write(target, contents)?;
        }
        let manifest = serde_json::to_vec(&self.manifest())?;
        std::fs::write(directory.join(MANIFEST_FILE), &manifest)?;
        std::fs::write(directory.join(SIGNATURE_FILE), sign(&manifest))
    }
}
