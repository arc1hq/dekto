//! What a package must match, and the signature check that comes before reading anything.

use std::collections::BTreeMap;

use ed25519_dalek::{Signature, VerifyingKey};
use thiserror::Error;

use crate::app::AppId;
use crate::manifest::{Manifest, ManifestError};
use crate::{MAX_MANIFEST_BYTES, codec};

/// Length of the base64 text of a 64-byte signature.
const SIGNATURE_TEXT_BYTES: usize = 88;

/// Largest accepted `manifest.sig`: the signature text and one trailing newline.
pub(crate) const MAX_SIGNATURE_FILE_BYTES: u64 = SIGNATURE_TEXT_BYTES as u64 + 1;

/// Why a public key is not usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum KeyError {
    /// The text is not the canonical padded standard base64 of 32 bytes.
    #[error("the update key is not the base64 of 32 bytes")]
    Encoding,
    /// The bytes are not a point on the curve.
    #[error("the update key is not an Ed25519 public key")]
    NotAPoint,
    /// A small-order key, for which signatures can verify for many messages.
    #[error("the update key is a weak Ed25519 key")]
    Weak,
}

/// An Ed25519 public key that is a valid, not small-order point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
    /// Accepts the 32-byte compressed key.
    ///
    /// # Errors
    /// Returns [`KeyError::NotAPoint`] or [`KeyError::Weak`].
    pub fn from_bytes(bytes: &[u8; 32]) -> Result<Self, KeyError> {
        let key = VerifyingKey::from_bytes(bytes).map_err(|_| KeyError::NotAPoint)?;
        if key.is_weak() {
            return Err(KeyError::Weak);
        }
        Ok(Self(key))
    }

    /// Accepts the key as canonical padded standard base64 (44 characters), the form the
    /// native launch settings carry.
    ///
    /// # Errors
    /// Returns [`KeyError::Encoding`] for any other text, or a [`Self::from_bytes`] error.
    pub fn from_base64(text: &str) -> Result<Self, KeyError> {
        Self::from_bytes(&codec::base64_exact::<32>(text.as_bytes()).ok_or(KeyError::Encoding)?)
    }

    /// The 32-byte compressed key.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }
}

/// What a package must match, supplied by native launch settings and the runner's own
/// native modules, never by a bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    /// The app id the manifest's `app` must equal exactly; an [`AppId`], so a trust never
    /// names an id `tansy build` would refuse.
    pub app: AppId,
    /// The key the manifest signature must verify under.
    pub key: PublicKey,
    /// The runner's protocol version; the manifest's `protocol` must equal it.
    pub protocol: u32,
    /// The runner's host interface version; the manifest's `hostInterface` must equal it.
    pub host_interface: u32,
    /// The runner's native modules, each name with its version (a runner without modules,
    /// such as the stock one, has none). Every module a format 2 manifest needs must be
    /// here at its minimum version or newer; modules no manifest names are fine.
    pub modules: BTreeMap<String, u32>,
}

/// Why manifest bytes and their signature are not a trusted manifest.
#[derive(Debug, Error)]
pub enum VerifyError {
    /// The manifest exceeds [`MAX_MANIFEST_BYTES`].
    #[error("manifest.json exceeds {MAX_MANIFEST_BYTES} bytes")]
    ManifestTooLarge,
    /// `manifest.sig` is not one line of base64 for 64 bytes, optionally newline-terminated.
    #[error("manifest.sig is not the base64 of a 64-byte signature on one line")]
    SignatureEncoding,
    /// The signature does not verify under the trusted key.
    #[error("the manifest signature does not verify")]
    Signature,
    /// The signed manifest is not a valid manifest.
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// The manifest is for another app.
    #[error("the update is for another app")]
    App,
    /// The manifest is for another protocol version.
    #[error("the update needs protocol {found}, the runner speaks {expected}")]
    Protocol {
        /// The manifest's `protocol`.
        found: u32,
        /// [`Trust::protocol`].
        expected: u32,
    },
    /// The manifest is for another host interface version.
    #[error("the update needs host interface {found}, the runner has {expected}")]
    HostInterface {
        /// The manifest's `hostInterface`.
        found: u32,
        /// [`Trust::host_interface`].
        expected: u32,
    },
    /// The manifest needs a native module the runner lacks or has at an older version.
    #[error(
        "the update needs native module {name} version {needed} or newer, {}",
        present_text(*present)
    )]
    Module {
        /// The module's name, which the manifest's decoding checked by the name rule.
        name: String,
        /// The minimum version the manifest needs.
        needed: u32,
        /// The runner's version of the module, or `None` when it has no such module.
        present: Option<u32>,
    },
}

/// What [`VerifyError::Module`] says the runner has.
fn present_text(present: Option<u32>) -> String {
    match present {
        None => "the runner has no such module".to_owned(),
        Some(version) => format!("the runner has version {version}"),
    }
}

/// Verifies the signature over the exact manifest bytes, then decodes the manifest, then
/// checks it against `trust`: the app, protocol and host interface, then each native module
/// it needs. Nothing in the manifest is read before the signature verifies.
///
/// The signature check is ed25519-dalek's `VerifyingKey::verify_strict`: it rejects a
/// non-canonical `S`, a small-order or non-canonically encoded `R`, and a small-order key.
/// The sequence floor is the caller's.
///
/// # Errors
/// Returns the first failure, in the order above.
pub fn verify_manifest(
    manifest: &[u8],
    signature: &[u8],
    trust: &Trust,
) -> Result<Manifest, VerifyError> {
    if manifest.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(VerifyError::ManifestTooLarge);
    }
    let text = signature.strip_suffix(b"\n").unwrap_or(signature);
    let signature = codec::base64_exact::<64>(text).ok_or(VerifyError::SignatureEncoding)?;
    trust
        .key
        .0
        .verify_strict(manifest, &Signature::from_bytes(&signature))
        .map_err(|_| VerifyError::Signature)?;
    let manifest = Manifest::decode(manifest)?;
    if manifest.app != trust.app.as_str() {
        return Err(VerifyError::App);
    }
    if manifest.protocol != trust.protocol {
        return Err(VerifyError::Protocol {
            found: manifest.protocol,
            expected: trust.protocol,
        });
    }
    if manifest.host_interface != trust.host_interface {
        return Err(VerifyError::HostInterface {
            found: manifest.host_interface,
            expected: trust.host_interface,
        });
    }
    // Names are sorted, so of several unmet requirements the first by name is reported.
    for requirement in manifest.modules() {
        let present = trust.modules.get(&requirement.name).copied();
        if present.is_none_or(|version| version < requirement.minimum) {
            return Err(VerifyError::Module {
                name: requirement.name.clone(),
                needed: requirement.minimum,
                present,
            });
        }
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod modules_tests;
