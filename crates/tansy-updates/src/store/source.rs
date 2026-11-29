//! Installing the newest package of a local update source: read its `latest.json`, skip
//! it when the hint is not above the floor, otherwise open the package it names inside the
//! source without following a symlink and install it.

use std::io;
use std::path::Path;

use thiserror::Error;

use super::{InstallError, Installed, Store};
use crate::package::{OpenError, PackageDir};
use crate::source::{Latest, LatestError};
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
        let latest = Latest::read(&source)?;
        let floor = state.highest.max(embedded_sequence);
        if latest.sequence <= floor {
            return Ok(SourceCheck::NothingNewer {
                latest: latest.sequence,
                floor,
            });
        }
        let package = source
            .open_subdirectory(&latest.path)
            .map_err(SourceError::Package)?;
        Ok(SourceCheck::Installed(self.install_opened(
            state,
            &package,
            trust,
            embedded_sequence,
        )?))
    }
}

#[cfg(test)]
mod tests;
