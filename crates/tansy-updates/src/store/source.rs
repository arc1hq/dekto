//! Installing the newest package of an update source, a local directory or an HTTPS URL,
//! through one code path: read its `latest.json`, skip it when the hint is not above the
//! floor, otherwise open the package it names (a local one without following a symlink)
//! and install it.

use std::io;
use std::path::Path;

use thiserror::Error;

use super::{InstallError, Installed, Store};
use crate::files::Files;
use crate::https::{Agent, HttpsFiles, HttpsSource, Transport};
use crate::package::{OpenError, PackageDir};
use crate::path::PackagePath;
use crate::source::{Latest, LatestError};
use crate::state::State;
use crate::trust::Trust;

/// What [`Store::install_latest`] did.
#[derive(Debug)]
pub enum SourceCheck {
    /// The source's newest package was verified, installed and put on trial.
    Installed(Installed),
    /// `latest.json` names nothing above the floor, so no package was opened.
    NothingNewer {
        /// The sequence `latest.json` states.
        latest: u64,
        /// What a package must exceed: the larger of the store's `highest` and the
        /// embedded bundle's sequence.
        floor: u64,
    },
}

/// Why [`Store::install_latest`] installed nothing. The store is unchanged.
#[derive(Debug, Error)]
pub enum SourceError {
    /// The source directory could not be opened as a directory.
    #[error("the update source directory could not be opened: {0}")]
    Directory(io::Error),
    /// `latest.json` could not be read or broke a rule.
    #[error(transparent)]
    Latest(#[from] LatestError),
    /// The directory `latest.json` names is missing, is reached through a symlink, is not
    /// a directory, or could not be opened.
    #[error("the package latest.json names could not be opened: {0}")]
    Package(OpenError),
    /// The store refused to install (corrupt state, a trial in progress, a stale sequence),
    /// the package failed verification, or the store failed.
    #[error(transparent)]
    Install(#[from] InstallError),
}

impl Store {
    /// Installs the newest package of the update source at `source`, a native-configured
    /// directory, when it is newer than everything this store and the embedded bundle have.
    ///
    /// In order: refuse, reading nothing, when the state is corrupt or a launched trial has
    /// no verdict (as [`Self::install`] does); open `source`; read `<source>/latest.json`
    /// without following a symlink; when its sequence does not exceed the floor (the larger
    /// of `highest` and `embedded_sequence`), stop with [`SourceCheck::NothingNewer`]
    /// without opening a package; otherwise open the directory its `path` names below the
    /// source one segment at a time, never following a symlink, and install it as
    /// [`Self::install`] does.
    ///
    /// `latest.json` is not signed: its sequence only saves the work of opening a package.
    /// The sequence installed is the package's signed one, which must itself exceed the
    /// floor, so a hint that lies installs nothing old ([`InstallError::Stale`]).
    ///
    /// # Errors
    /// Returns why nothing was installed; the store is unchanged.
    pub fn install_latest(
        &mut self,
        source: &Path,
        trust: &Trust,
        embedded_sequence: u64,
    ) -> Result<SourceCheck, SourceError> {
        let state = self.installable()?;
        let source = PackageDir::open_path(source).map_err(SourceError::Directory)?;
        self.install_from(state, &source, trust, embedded_sequence)
    }

    /// [`Self::install_latest`] for an HTTPS source: the same steps over the same layout,
    /// one GET per file, under the rules of [`HttpsSource`] and before its one deadline.
    ///
    /// In order: refuse, requesting nothing, when the state is corrupt or a launched trial
    /// has no verdict; fetch `latest.json` within its cap; when its sequence does not
    /// exceed the floor, stop with [`SourceCheck::NothingNewer`]; otherwise fetch the
    /// package's `manifest.json` and `manifest.sig` within their caps and verify the
    /// signature, the trust and the signed sequence against the floor before any listed file
    /// is requested; then fetch each listed file into staging, at most one byte past its
    /// signed size, hashing it as it streams, exactly as a local install copies.
    ///
    /// The HTTP client and its TLS state are built here, on the caller's thread, and dropped
    /// before this returns.
    ///
    /// # Errors
    /// Returns why nothing was installed (a refused or failed request is a
    /// [`crate::FetchError`] inside the error); the store is unchanged.
    pub fn install_latest_https(
        &mut self,
        source: &HttpsSource,
        trust: &Trust,
        embedded_sequence: u64,
    ) -> Result<SourceCheck, SourceError> {
        let state = self.installable()?;
        let agent = Agent::new(source.config());
        self.install_from(
            state,
            &HttpsFiles::root(&agent, source),
            trust,
            embedded_sequence,
        )
    }

    /// [`Self::install_latest_https`] through `transport` instead of the production client.
    #[cfg(test)]
    pub(crate) fn install_latest_through(
        &mut self,
        transport: &impl Transport,
        source: &HttpsSource,
        trust: &Trust,
        embedded_sequence: u64,
    ) -> Result<SourceCheck, SourceError> {
        let state = self.installable()?;
        self.install_from(
            state,
            &HttpsFiles::root(transport, source),
            trust,
            embedded_sequence,
        )
    }

    /// The steps both kinds of source share, from reading `latest.json` on.
    fn install_from(
        &mut self,
        state: State,
        source: &impl SourceRoot,
        trust: &Trust,
        embedded_sequence: u64,
    ) -> Result<SourceCheck, SourceError> {
        let latest = Latest::read_from(source)?;
        let floor = state.highest.max(embedded_sequence);
        if latest.sequence <= floor {
            return Ok(SourceCheck::NothingNewer {
                latest: latest.sequence,
                floor,
            });
        }
        let package = source.package(&latest.path)?;
        Ok(SourceCheck::Installed(self.install_opened(
            state,
            &package,
            trust,
            embedded_sequence,
        )?))
    }
}

/// The root directory of an update source: its `latest.json`, and the package directories
/// below it.
trait SourceRoot: Files {
    /// A package directory of this source.
    type Package: Files;

    /// The package directory at `path` below the root.
    fn package(&self, path: &PackagePath) -> Result<Self::Package, SourceError>;
}

impl SourceRoot for PackageDir {
    type Package = PackageDir;

    fn package(&self, path: &PackagePath) -> Result<PackageDir, SourceError> {
        self.open_subdirectory(path).map_err(SourceError::Package)
    }
}

impl<'check, T: Transport> SourceRoot for HttpsFiles<'check, T> {
    type Package = HttpsFiles<'check, T>;

    fn package(&self, path: &PackagePath) -> Result<Self::Package, SourceError> {
        Ok(self.subdirectory(path))
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod https_tests;
