//! Signed update packages: the manifest format, its limits and path rules, Ed25519
//! signature checking and sha256 verification of every listed file.
//!
//! Everything read from a package is untrusted (AGENTS.md invariant 6): every failure is
//! a typed error, never a panic or a hang, and nothing in the manifest is acted on before
//! its signature verifies. Which app, key and versions a package must match comes only
//! from [`Trust`], which the native launch settings and the runner's native modules build;
//! a bundle cannot supply it.
//! [`VerifiedPackage`] hashes every file; a launch makes the cheaper [`LaunchPackage`]
//! check, which hashes the bundle it keeps in memory and only sizes the assets.
//!
//! [`Store`] keeps verified copies of installed packages and the state that says which one
//! to run, with crash-safe installs, garbage collection and a lock against a second app
//! instance (macOS and Linux, which have the no-replace rename it needs). It chooses what a
//! launch runs ([`Store::choose_launch`]) and records a trial's verdict, which
//! [`TrialMonitor`] decides from the session's signals and caller-supplied times. It
//! installs the newest package of an update source, a local directory
//! ([`Store::install_latest`]) or an HTTPS URL ([`Store::install_latest_https`]), which
//! names it in an unsigned [`Latest`] file.
//!
//! No UI and no JS engine. The only network code is the HTTPS source's, which runs only when
//! a caller asks for a check and is bounded by [`HttpsConfig`]'s timeouts and deadline;
//! filesystem work has no deadline, so call all of this on a background thread.
//! `docs/ota.md` describes the package format, verification order, the store, launching and
//! rollback, and update sources.

mod app;
mod codec;
mod files;
mod https;
mod json;
mod manifest;
mod monitor;
mod package;
mod path;
mod reader;
mod source;
mod state;
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
mod store;
mod trust;

pub use app::{AppId, AppIdError, MAX_APP_ID_LENGTH, MAX_APP_LABEL_LENGTH};
pub use https::{
    CHECK_DEADLINE, CONNECT_TIMEOUT, FetchError, HttpsConfig, HttpsSource, READ_TIMEOUT, Timeout,
    TransportError, USER_AGENT, UrlError,
};
pub use manifest::{Entry, Expected, Field, Manifest, ManifestError, Requirement, Sha256};
pub use monitor::{RejectReason, SETTLE, STARTUP_DEADLINE, TrialMonitor, Verdict};
pub use package::{
    LaunchPackage, OpenError, PackageDir, PackageError, PackageFile, VerifiedPackage,
};
pub use path::{PackagePath, PathError, validate_relative_path};
pub use reader::{ContentError, VerifyingReader};
pub use source::{Latest, LatestError, LatestField};
pub use state::{MAX_STATE_BYTES, STATE_FORMAT, State, StateError, StateField, Trial};
#[cfg(any(target_vendor = "apple", target_os = "linux"))]
pub use store::{
    ApplyError, Concluded, DropReason, InstallError, Installed, InstalledError, Launch,
    LaunchChoice, LaunchEvent, LoadedState, MAX_TRIAL_LAUNCHES, Operation, Role, SourceCheck,
    SourceError, Store, StoreError, TrialError,
};
pub use trust::{KeyError, PublicKey, Trust, VerifyError, verify_manifest};

/// The manifest format of a package that needs no native module. This crate reads it and
/// [`MODULES_MANIFEST_FORMAT`]; any other value rejects.
pub const MANIFEST_FORMAT: u64 = 1;

/// The manifest format of a package that needs native modules: [`MANIFEST_FORMAT`] plus a
/// `modules` object of each module's name and minimum version, which the trusted runner
/// must have ([`Trust::modules`]).
pub const MODULES_MANIFEST_FORMAT: u64 = 2;

/// Largest `manifest.json` accepted, checked while reading even when metadata is stale.
pub const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;

/// Largest `manifest.sig` accepted, checked while reading: the 88 characters of a 64-byte
/// signature in padded standard base64 and one trailing newline.
pub const MAX_SIGNATURE_FILE_BYTES: u64 = 88 + 1;

/// Most entries the manifest's `files` array may list (the bundle is not counted).
///
/// [`MAX_MANIFEST_BYTES`] leaves room for this many entries of ordinary path length, so the
/// file count, not the manifest size, is what bounds a package with many small assets.
pub const MAX_FILES: usize = 4096;

/// Largest bundle accepted; equals `tansy_runner::MAX_BUNDLE_BYTES`, so a verified bundle
/// is never one the runner refuses to read.
pub const MAX_BUNDLE_BYTES: u64 = 32 * 1024 * 1024;

/// Largest asset accepted; equals `tansy_assets::MAX_ENCODED_BYTES`, so a verified image is
/// never one the image loader refuses for its size.
pub const MAX_ASSET_BYTES: u64 = 8 * 1024 * 1024;

/// Largest sum of the bundle's and every asset's declared bytes, checked from the manifest
/// before any file is opened.
pub const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;

/// The signed manifest's file name inside a package directory.
pub const MANIFEST_FILE: &str = "manifest.json";

/// The manifest signature's file name inside a package directory.
pub const SIGNATURE_FILE: &str = "manifest.sig";

/// The bundle's only accepted path inside a package directory.
pub const BUNDLE_PATH: &str = "bundle.js";

/// The directory every listed file other than the bundle lives under.
pub const ASSETS_DIR: &str = "assets";

/// The only `latest.json` format this crate reads; any other value rejects.
pub const SOURCE_FORMAT: u64 = 1;

/// The file of an update source that names its newest package.
pub const LATEST_FILE: &str = "latest.json";

/// Largest `latest.json` accepted, checked while reading. `tansy publish` writes about 50
/// bytes; the rest leaves room for a nested package path.
pub const MAX_LATEST_BYTES: u64 = 1024;

/// Largest sequence `latest.json` may state: the largest integer JavaScript holds exactly,
/// which is the most `tansy publish` writes.
pub const MAX_LATEST_SEQUENCE: u64 = 9_007_199_254_740_991;

#[cfg(test)]
mod test_support;

/// Signed test packages under a fixed, public key, for this crate's tests and the runner's.
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(test)]
mod tests;
