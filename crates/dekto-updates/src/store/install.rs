//! Installing a package: verify the source's manifest, copy every listed file through a
//! `VerifyingReader` into a fresh staging directory, move it into `packages/`, then write
//! the state that puts it on trial.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use rustix::fs::{OFlags, RenameFlags, mkdirat, renameat_with};
use rustix::io::Errno;
use thiserror::Error;

use dekto_fs::Directories;

use super::{
    DIRECTORY_MODE, Operation, STAGING_PREFIX, Store, StoreError, create_new_file, failed, step,
};
use crate::files::{self, Bound, Files};
use crate::manifest::Entry;
use crate::package::{self, PackageDir, PackageError, PackageFile, SignedManifest};
use crate::reader::{ContentError, VerifyingReader};
use crate::state::{State, Trial};
use crate::trust::Trust;
use crate::{MANIFEST_FILE, SIGNATURE_FILE};

/// Bytes copied per read while installing a file.
pub(super) const COPY_BUFFER_BYTES: usize = 64 * 1024;

/// Distinguishes this process's staging directories from each other.
static NEXT_STAGING: AtomicU64 = AtomicU64::new(0);

/// Why a package was not installed. The state is unchanged unless the error says otherwise.
#[derive(Debug, Error)]
pub enum InstallError {
    /// The source package failed verification (signature, manifest, trust, a listed file's
    /// presence, size or digest). Nothing it holds is installed.
    #[error("the update package is not valid: {0}")]
    Package(#[from] PackageError),
    /// The package's sequence does not exceed both the store's highest and the embedded
    /// bundle's sequence; nothing was copied.
    #[error(
        "update {sequence} is not newer than both the highest accepted sequence, {highest}, and the embedded bundle's, {embedded}"
    )]
    Stale {
        /// The package's signed sequence.
        sequence: u64,
        /// The state's `highest`.
        highest: u64,
        /// The embedded bundle's sequence.
        embedded: u64,
    },
    /// A package on trial has been launched and has no verdict yet: it may be the one
    /// running, and replacing it would collect its directory underneath it. Nothing was read.
    #[error("update {sequence} is on trial; install after its verdict")]
    TrialInProgress {
        /// The trial's sequence.
        sequence: u64,
    },
    /// The store could not hold the package, or the state could not be written. A
    /// [`Operation::SyncRoot`] failure comes after `state.json` was replaced.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A package that is installed and on trial.
#[derive(Debug)]
pub struct Installed {
    /// The installed package's signed sequence, now the state's `trial` and `highest`.
    pub sequence: u64,
    /// Whether the garbage collection after the state write succeeded; when it did not,
    /// unnamed packages stay until the next [`Store::gc`] or open.
    pub collected: Result<(), StoreError>,
}

impl Store {
    /// Installs the package in `source` and puts it on trial.
    ///
    /// In order: refuse while a launched trial has no verdict, verify the source's signature
    /// and manifest, refuse a sequence that does not exceed both `highest` and
    /// `embedded_sequence` (the bundle shipped in the runner binary, which a stored package
    /// must be newer than to ever run), copy `manifest.json` and `manifest.sig` (the exact bytes that
    /// verified) and every listed file into a new staging directory, checking each file's
    /// size and sha256 as it is copied and flushing each file and directory, move the
    /// staging directory to `packages/<sequence>`, then write the state with
    /// `trial = {sequence, launches: 0}` and `highest = sequence` (`current` and `previous`
    /// unchanged; an earlier untried package is replaced), then collect garbage.
    ///
    /// Only listed files are copied, each at most one byte past its declared size, so a
    /// growing source cannot fill the disk. Any failure before the state is replaced
    /// removes what this install created and leaves the state as it was.
    ///
    /// # Errors
    /// Returns [`InstallError::TrialInProgress`], [`InstallError::Stale`], the source's
    /// verification failure, or a store failure; [`StoreError::StateUnreadable`] when the
    /// state is corrupt.
    pub fn install(
        &mut self,
        source: &Path,
        trust: &Trust,
        embedded_sequence: u64,
    ) -> Result<Installed, InstallError> {
        let state = self.installable()?;
        let source = PackageDir::open(source)?;
        self.install_opened(state, &source, trust, embedded_sequence)
    }

    /// The state an install starts from. Refuses, before anything is read, when the state
    /// is corrupt or a launched trial has no verdict yet.
    pub(super) fn installable(&self) -> Result<State, InstallError> {
        let state = self.state().map_err(|_| StoreError::StateUnreadable)?;
        if let Some(trial) = state.trial
            && trial.launches > 0
        {
            return Err(InstallError::TrialInProgress {
                sequence: trial.sequence,
            });
        }
        Ok(state)
    }

    /// [`Self::install`] from `source`, a local package directory already open or a package
    /// of an HTTPS source, and `state`, which [`Self::installable`] returned. Both kinds of
    /// source go through this one path: the signature, trust and floor are checked before
    /// any listed file is opened, and every file is copied through a [`VerifyingReader`].
    pub(super) fn install_opened(
        &mut self,
        state: State,
        source: &impl Files,
        trust: &Trust,
        embedded_sequence: u64,
    ) -> Result<Installed, InstallError> {
        let signed = package::read_signed(source, trust)?;
        let sequence = signed.manifest.sequence();
        if sequence <= state.highest.max(embedded_sequence) {
            return Err(InstallError::Stale {
                sequence,
                highest: state.highest,
                embedded: embedded_sequence,
            });
        }
        let staging_name = staging_name();
        let root = self.root.handle();
        let staged = step(
            Operation::CreateStaging,
            mkdirat(root, staging_name.as_str(), DIRECTORY_MODE).map_err(io::Error::from),
        )
        .map_err(InstallError::from)
        .and_then(|()| stage(root, &staging_name, source, &signed));
        let placed = staged.and_then(|()| {
            match renameat_with(
                root,
                staging_name.as_str(),
                self.packages.handle(),
                sequence.to_string(),
                RenameFlags::NOREPLACE,
            ) {
                Err(Errno::EXIST) => Err(StoreError::AlreadyInstalled { sequence }.into()),
                renamed => step(Operation::RenameStaging, renamed.map_err(io::Error::from))
                    .map_err(InstallError::from),
            }
        });
        if let Err(error) = placed {
            // The install's own error is the one to report. Neither entry is named by the
            // state (every named sequence is at most `highest`), so both are garbage; one
            // left behind by a failed removal goes at the next open or gc.
            let _ = dekto_fs::remove_if_present(root, &staging_name, Directories::WholeTree);
            let _ = dekto_fs::remove_if_present(
                self.packages.handle(),
                &sequence.to_string(),
                Directories::WholeTree,
            );
            return Err(error);
        }
        let next = State {
            trial: Some(Trial {
                sequence,
                launches: 0,
            }),
            highest: sequence,
            ..state
        };
        let committed = step(Operation::SyncPackages, self.packages.handle().sync_all())
            .map_err(|error| super::StateWriteFailure {
                error,
                renamed: false,
            })
            .and_then(|()| self.write_checked_state(next));
        if let Err(failure) = committed {
            if !failure.renamed {
                // The state does not name the package, so removing it keeps the store as
                // it was; if this fails too, the next open or gc removes it.
                let _ = dekto_fs::remove_if_present(
                    self.packages.handle(),
                    &sequence.to_string(),
                    Directories::WholeTree,
                );
            }
            return Err(failure.error.into());
        }
        Ok(Installed {
            sequence,
            collected: self.gc(),
        })
    }
}

/// A staging directory name no other install uses: this process's id, a per-process
/// counter and the time. It is created exclusively, so a clash fails instead of reusing.
fn staging_name() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(
        "{STAGING_PREFIX}{}-{}-{nanos}",
        std::process::id(),
        NEXT_STAGING.fetch_add(1, Ordering::Relaxed)
    )
}

/// Fills the staging directory: the verified manifest and signature, then every listed
/// file, then flushes every directory, the staging directory last and to storage.
fn stage(
    root: &File,
    staging_name: &str,
    source: &impl Files,
    signed: &SignedManifest,
) -> Result<(), InstallError> {
    let staging = open_directory(root, staging_name)?;
    write_file(&staging, MANIFEST_FILE, &signed.manifest_bytes)?;
    write_file(&staging, SIGNATURE_FILE, &signed.signature_bytes)?;
    let mut directories = BTreeSet::new();
    let manifest = &signed.manifest;
    copy_file(
        &staging,
        source,
        PackageFile::Bundle,
        manifest.bundle(),
        &mut directories,
    )?;
    for (index, entry) in manifest.files().iter().enumerate() {
        copy_file(
            &staging,
            source,
            PackageFile::Asset(index),
            entry,
            &mut directories,
        )?;
    }
    for directory in &directories {
        let opened = open_path(&staging, directory.split('/'))?;
        step(
            Operation::SyncDirectory,
            rustix::fs::fsync(&opened).map_err(io::Error::from),
        )?;
    }
    // A full flush: on macOS this also empties the drive's cache, so every file flushed
    // above is on storage before the rename can make the package visible.
    step(Operation::SyncStaging, staging.sync_all())?;
    Ok(())
}

/// Creates `name` in the staging directory with `bytes` and flushes it to the drive.
fn write_file(staging: &File, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
    let mut file = step(Operation::CreateFile, create_new_file(staging, name))?;
    step(Operation::WriteFile, file.write_all(bytes))?;
    step(
        Operation::SyncFile,
        rustix::fs::fsync(&file).map_err(io::Error::from),
    )
}

/// Copies one listed file from the source into staging through a [`VerifyingReader`],
/// creating the directories its path needs, then flushes it to the drive.
fn copy_file(
    staging: &File,
    source: &impl Files,
    file: PackageFile,
    entry: &Entry,
    directories: &mut BTreeSet<String>,
) -> Result<(), InstallError> {
    let opened = source
        .open(entry.path.as_str(), Bound::Exactly(entry.bytes))
        .map_err(|error| error.package(file))?;
    let (parent, name) = match entry.path.as_str().rsplit_once('/') {
        Some((parent, name)) => (create_directories(staging, parent, directories)?, name),
        None => (open_directory(staging, ".")?, entry.path.as_str()),
    };
    let mut target = step(Operation::CreateFile, create_new_file(&parent, name))?;
    let mut reader = VerifyingReader::new(opened, entry);
    let content = |error| files::content_failure(file, error);
    let mut buffer = vec![0; COPY_BUFFER_BYTES];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(content(ContentError::Io(error)).into()),
        };
        // The reader never reports more bytes than the buffer holds (it errors instead).
        let chunk = buffer
            .get(..count)
            .ok_or_else(|| content(ContentError::Io(io::ErrorKind::InvalidData.into())))?;
        step(Operation::WriteFile, target.write_all(chunk))?;
    }
    reader.finish().map_err(content)?;
    step(
        Operation::SyncFile,
        rustix::fs::fsync(&target).map_err(io::Error::from),
    )?;
    Ok(())
}

/// Creates each directory of `parent` (a `/`-separated path inside staging) that no earlier
/// file created, and returns the innermost one opened.
fn create_directories(
    staging: &File,
    parent: &str,
    created: &mut BTreeSet<String>,
) -> Result<File, StoreError> {
    let mut current = open_directory(staging, ".")?;
    let mut prefix = String::new();
    for segment in parent.split('/') {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(segment);
        if created.insert(prefix.clone()) {
            step(
                Operation::CreateDirectory,
                mkdirat(&current, segment, DIRECTORY_MODE).map_err(io::Error::from),
            )?;
        }
        current = open_directory(&current, segment)?;
    }
    Ok(current)
}

/// Opens the directory at `segments` below `staging`, one segment at a time.
fn open_path<'a>(
    staging: &File,
    segments: impl Iterator<Item = &'a str>,
) -> Result<File, StoreError> {
    let mut current = open_directory(staging, ".")?;
    for segment in segments {
        current = open_directory(&current, segment)?;
    }
    Ok(current)
}

/// Opens the directory `name` in `directory` without following a symlink.
fn open_directory(directory: &File, name: &str) -> Result<File, StoreError> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    rustix::fs::openat(directory, name, flags, rustix::fs::Mode::empty())
        .map(File::from)
        .map_err(|errno| failed(Operation::OpenDirectory)(errno.into()))
}
