//! The update store: verified copies of installed packages, the state that says which of
//! them to run, crash-safe installs and garbage collection, all under an exclusive lock.
//!
//! The root's path comes from native launch settings and is trusted; what is inside it is
//! not (other local processes, crashes and disk faults can leave anything there). So every
//! entry is opened relative to a directory handle without following a symlink, removal
//! never leaves the root, and the state is decoded as strictly as a manifest.
//! `docs/ota.md` ("The store") describes the layout and what survives a crash at each step.

// One hook, in `step`: tests stop an install after any completed filesystem change and
// look at the disk exactly as a crash at that point would leave it.
#[cfg(test)]
macro_rules! crash_point {
    ($operation:expr) => {
        crate::store::crash_tests::reached($operation)?
    };
}

#[cfg(not(test))]
macro_rules! crash_point {
    ($($ignored:tt)*) => {};
}

mod apply;
mod install;
mod launch;
mod remove;
mod source;
mod trial;

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

use rustix::fs::{AtFlags, FileType, FlockOperation, Mode, OFlags, flock, mkdirat, statat};
use rustix::io::Errno;
use thiserror::Error;

pub use apply::ApplyError;
pub use install::{InstallError, Installed};
pub use launch::{DropReason, Launch, LaunchChoice, LaunchEvent, MAX_TRIAL_LAUNCHES, Role};
pub use source::{SourceCheck, SourceError};
pub use trial::{Concluded, TrialError};

use crate::package::{LaunchPackage, OpenError, PackageDir, PackageError, VerifiedPackage};
use crate::state::{MAX_STATE_BYTES, State, StateError};
use crate::trust::Trust;

/// The directory that holds one directory per installed package, named by its sequence.
const PACKAGES_DIR: &str = "packages";

/// The state file.
const STATE_FILE: &str = "state.json";

/// Where a new state is written before it is renamed over [`STATE_FILE`].
const STATE_TEMP_FILE: &str = "state.json.tmp";

/// The file whose advisory lock the open store holds.
const LOCK_FILE: &str = "lock";

/// The name prefix of an in-progress install's directory.
const STAGING_PREFIX: &str = "staging-";

/// Permission bits for directories the store creates (before the umask).
const DIRECTORY_MODE: Mode = Mode::from_raw_mode(0o755);

/// Permission bits for files the store creates (before the umask).
const FILE_MODE: Mode = Mode::from_raw_mode(0o644);

/// A filesystem operation the store performs, named in its errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Creating the store's root directory.
    CreateRoot,
    /// Opening or taking the lock file's lock.
    Lock,
    /// Creating `packages/`.
    CreatePackages,
    /// Listing a directory's entries.
    List,
    /// Removing a leftover or unnamed entry.
    Remove,
    /// Checking that a named package is a directory.
    CheckPackage,
    /// Creating an install's staging directory.
    CreateStaging,
    /// Creating a directory inside the staging directory.
    CreateDirectory,
    /// Opening a directory inside the staging directory.
    OpenDirectory,
    /// Creating a file inside the staging directory.
    CreateFile,
    /// Writing a file's bytes.
    WriteFile,
    /// Flushing a file to the drive.
    SyncFile,
    /// Flushing a directory inside the staging directory.
    SyncDirectory,
    /// Flushing the staging directory and everything written before it to storage.
    SyncStaging,
    /// Renaming the staging directory to `packages/<sequence>`.
    RenameStaging,
    /// Flushing `packages/` after the rename.
    SyncPackages,
    /// Creating and writing the state temp file.
    WriteState,
    /// Flushing the state temp file to storage.
    SyncState,
    /// Renaming the state temp file over `state.json`.
    RenameState,
    /// Flushing the root directory after the state rename.
    SyncRoot,
}

impl fmt::Display for Operation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::CreateRoot => "creating the store directory",
            Self::Lock => "locking the store",
            Self::CreatePackages => "creating packages/",
            Self::List => "listing a store directory",
            Self::Remove => "removing a store entry",
            Self::CheckPackage => "checking an installed package",
            Self::CreateStaging => "creating a staging directory",
            Self::CreateDirectory => "creating a package directory",
            Self::OpenDirectory => "opening a package directory",
            Self::CreateFile => "creating a package file",
            Self::WriteFile => "writing a package file",
            Self::SyncFile => "flushing a package file",
            Self::SyncDirectory => "flushing a package directory",
            Self::SyncStaging => "flushing the staging directory",
            Self::RenameStaging => "moving the staged package into packages/",
            Self::SyncPackages => "flushing packages/",
            Self::WriteState => "writing the state temp file",
            Self::SyncState => "flushing the state temp file",
            Self::RenameState => "replacing state.json",
            Self::SyncRoot => "flushing the store directory",
        })
    }
}

/// Why the store could not be opened or changed.
#[derive(Debug, Error)]
pub enum StoreError {
    /// Another open store (in this or another process) holds the lock on this root.
    #[error("another instance holds the update store's lock")]
    Busy,
    /// The root directory could not be opened.
    #[error("the update store directory could not be opened: {0}")]
    Root(PackageError),
    /// The lock file is a symlink or not a regular file, or could not be opened.
    #[error("the update store's lock file: {0}")]
    LockFile(OpenError),
    /// `packages/` is a symlink or not a directory, or could not be opened.
    #[error("the update store's packages/: {0}")]
    Packages(OpenError),
    /// A filesystem operation failed.
    #[error("{operation} failed: {error}")]
    Io {
        /// What the store was doing.
        operation: Operation,
        /// The error.
        error: io::Error,
    },
    /// The state on disk is corrupt or unreadable ([`Store::loaded`] says why), so the store
    /// does not know what to keep. Write a state with [`Store::write_state`] first.
    #[error("state.json is corrupt or unreadable; write a new state first")]
    StateUnreadable,
    /// The state to write breaks a state rule.
    #[error("the state to write is inconsistent: {0}")]
    Inconsistent(StateError),
    /// The state to write names a sequence with no package directory in `packages/`.
    #[error("the state names package {sequence}, which is not installed")]
    MissingPackage {
        /// The sequence.
        sequence: u64,
    },
    /// `packages/<sequence>` already exists, so the staged package was not moved there.
    #[error("packages/{sequence} already exists")]
    AlreadyInstalled {
        /// The sequence.
        sequence: u64,
    },
}

/// Why an installed package could not be opened for launch.
#[derive(Debug, Error)]
pub enum InstalledError {
    /// `packages/<sequence>` is missing, a symlink, not a directory, or failed to open.
    #[error("packages/{sequence}: {error}")]
    Open {
        /// The sequence asked for.
        sequence: u64,
        /// Why.
        error: OpenError,
    },
    /// The package no longer verifies in place (or, for a launch, no longer passes the
    /// launch check).
    #[error("packages/{sequence}: {error}")]
    Package {
        /// The sequence asked for.
        sequence: u64,
        /// The first failure.
        error: PackageError,
    },
    /// The package's signed sequence is not the one its directory is named after.
    #[error("packages/{sequence} holds the signed sequence {found}")]
    Sequence {
        /// The sequence asked for.
        sequence: u64,
        /// The manifest's sequence.
        found: u64,
    },
}

/// What [`Store::open`] found in `state.json`.
#[derive(Debug)]
pub enum LoadedState {
    /// There is no `state.json`: nothing was ever installed, so the state is empty.
    Absent,
    /// `state.json` decoded (or was written by this store since).
    Read(State),
    /// `state.json` exists but is corrupt or unreadable. The caller decides what to do;
    /// the store neither installs nor collects until a new state is written.
    Corrupt(StateError),
}

/// An open update store. At most one exists per root at a time, across processes: the
/// exclusive advisory lock on `<root>/lock` is taken when it opens and released when it
/// drops, so two app instances never change one store at once. The drop releases it even
/// while another process shares its descriptor, as a child does until its exec closes it.
///
/// The package [`Store::choose_launch`] chose to run, or [`Store::apply_trial`] tried
/// after it, is never collected while this store is open, even after a verdict leaves the
/// state without it: the running app may still read its assets. The next store to open collects it if its state does not name it.
#[derive(Debug)]
pub struct Store {
    root: PackageDir,
    packages: PackageDir,
    /// Held, never read: dropping it releases the lock.
    _lock: Lock,
    loaded: LoadedState,
    /// The sequence the last [`Store::choose_launch`] chose to run, or the trial
    /// [`Store::apply_trial`] tried since, kept by every collection; `None` before a
    /// launch is chosen and when the embedded bundle runs.
    running: Option<u64>,
}

impl Store {
    /// Opens (creating if missing) the store at `root`, a native-configured location.
    ///
    /// In order: creates `root`, takes the lock without waiting, removes leftover staging
    /// directories and state temp file, creates `packages/`, reads `state.json`, and, when
    /// the state is readable, removes every `packages/` entry it does not name. Nothing is
    /// removed when the lock is held elsewhere.
    ///
    /// # Errors
    /// Returns [`StoreError::Busy`] when another open store holds the lock, or the first
    /// filesystem failure. A corrupt state is not an error here; see [`Self::loaded`].
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        std::fs::create_dir_all(root).map_err(failed(Operation::CreateRoot))?;
        let root = PackageDir::open(root).map_err(StoreError::Root)?;
        let lock = take_lock(&root)?;
        remove_leftovers(&root)?;
        match mkdirat(root.handle(), PACKAGES_DIR, DIRECTORY_MODE) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(errno) => return Err(failed(Operation::CreatePackages)(errno.into())),
        }
        let packages = root
            .open_directory(PACKAGES_DIR)
            .map_err(StoreError::Packages)?;
        let loaded = read_state(&root);
        let store = Self {
            root,
            packages,
            _lock: lock,
            loaded,
            running: None,
        };
        if let Ok(state) = store.state() {
            store.collect_packages(&state)?;
        }
        Ok(store)
    }

    /// The store's root directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// What `state.json` held when the store opened, or the state this store last wrote.
    #[must_use]
    pub fn loaded(&self) -> &LoadedState {
        &self.loaded
    }

    /// The current state: [`State::EMPTY`] when there is no `state.json`.
    ///
    /// # Errors
    /// Returns the decode or read error when `state.json` is corrupt or unreadable.
    pub fn state(&self) -> Result<State, &StateError> {
        match &self.loaded {
            LoadedState::Absent => Ok(State::EMPTY),
            LoadedState::Read(state) => Ok(*state),
            LoadedState::Corrupt(error) => Err(error),
        }
    }

    /// Replaces `state.json` atomically: writes a temp file in the root, flushes it to
    /// storage, renames it over `state.json` and flushes the root. A crash at any point
    /// leaves either the old file or the new one.
    ///
    /// Every sequence `state` names must already be a directory in `packages/`, so the
    /// state never names a package that is not there when it is written.
    ///
    /// # Errors
    /// Returns [`StoreError::Inconsistent`], [`StoreError::MissingPackage`] (nothing is
    /// written), or a filesystem failure. A failure while flushing the root comes after
    /// the rename: the new state is in place (and [`Self::state`] returns it) but may not
    /// survive a power loss.
    pub fn write_state(&mut self, state: State) -> Result<(), StoreError> {
        self.write_checked_state(state)
            .map_err(|failure| failure.error)
    }

    /// Removes every `packages/` entry the state does not name (including entries that are
    /// not a sequence's canonical decimal name, such as `007`, files and symlinks) and every
    /// leftover staging directory. An entry the state names is never touched, and neither
    /// is the package this store's launch runs.
    ///
    /// # Errors
    /// Returns [`StoreError::StateUnreadable`] when the state is corrupt (nothing is
    /// removed), or the first filesystem failure.
    pub fn gc(&self) -> Result<(), StoreError> {
        let state = self.state().map_err(|_| StoreError::StateUnreadable)?;
        remove_leftovers(&self.root)?;
        self.collect_packages(&state)
    }

    /// Opens `packages/<sequence>` without following a symlink and verifies it in place
    /// (signature, manifest, trust and every listed file), and checks that its signed
    /// sequence is `sequence`. The store does not check that the state names it.
    ///
    /// # Errors
    /// Returns why the directory is not a verified package of that sequence.
    pub fn package(&self, sequence: u64, trust: &Trust) -> Result<VerifiedPackage, InstalledError> {
        let package = VerifiedPackage::verify_opened(self.open_installed(sequence)?, trust)
            .map_err(|error| InstalledError::Package { sequence, error })?;
        signed_as(sequence, package.sequence())?;
        Ok(package)
    }

    /// [`Self::package`] with the launch check ([`LaunchPackage::open_for_launch`]) instead
    /// of the full one: the bundle is hashed and kept in memory, each asset's presence and
    /// size are checked, and asset bytes are not hashed.
    ///
    /// # Errors
    /// Returns why the directory is not a package of that sequence that passes the check.
    pub fn package_for_launch(
        &self,
        sequence: u64,
        trust: &Trust,
    ) -> Result<LaunchPackage, InstalledError> {
        let package = LaunchPackage::open_opened(self.open_installed(sequence)?, trust)
            .map_err(|error| InstalledError::Package { sequence, error })?;
        signed_as(sequence, package.sequence())?;
        Ok(package)
    }

    /// Opens `packages/<sequence>` without following a symlink.
    fn open_installed(&self, sequence: u64) -> Result<PackageDir, InstalledError> {
        self.packages
            .open_directory(&sequence.to_string())
            .map_err(|error| InstalledError::Open { sequence, error })
    }

    /// [`Self::write_state`], saying whether the rename happened before a failure.
    fn write_checked_state(&mut self, state: State) -> Result<(), StateWriteFailure> {
        let before_rename = |error| StateWriteFailure {
            error,
            renamed: false,
        };
        state
            .check()
            .map_err(|error| before_rename(StoreError::Inconsistent(error)))?;
        for sequence in state.named() {
            self.check_installed(sequence).map_err(before_rename)?;
        }
        let root = self.root.handle();
        let written = write_state_temp(root, &state);
        if written.is_err() {
            // The original error is the one to report; a temp file left behind is removed
            // when the store next opens.
            let _ = remove::remove_if_present(root, STATE_TEMP_FILE);
        }
        written.map_err(before_rename)?;
        // A rename cannot replace a directory, so a corrupt state that is one would block
        // every write; it holds no state, so it goes. (A symlink is replaced, not followed.)
        if statat(root, STATE_FILE, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Directory)
        {
            step(
                Operation::Remove,
                remove::remove_if_present(root, STATE_FILE),
            )
            .map_err(before_rename)?;
        }
        if let Err(errno) = rustix::fs::renameat(root, STATE_TEMP_FILE, root, STATE_FILE) {
            return Err(before_rename(failed(Operation::RenameState)(errno.into())));
        }
        // From here on `state.json` is the new state, whatever fails next.
        self.loaded = LoadedState::Read(state);
        let after_rename = |error| StateWriteFailure {
            error,
            renamed: true,
        };
        step(Operation::RenameState, Ok(())).map_err(after_rename)?;
        step(Operation::SyncRoot, root.sync_all()).map_err(after_rename)
    }

    /// Fails unless `packages/<sequence>` is a directory (not a symlink to one).
    fn check_installed(&self, sequence: u64) -> Result<(), StoreError> {
        match statat(
            self.packages.handle(),
            sequence.to_string(),
            AtFlags::SYMLINK_NOFOLLOW,
        ) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::Directory => Ok(()),
            Ok(_) | Err(Errno::NOENT) => Err(StoreError::MissingPackage { sequence }),
            Err(errno) => Err(failed(Operation::CheckPackage)(errno.into())),
        }
    }

    /// Removes every `packages/` entry whose name is not a sequence `state` names or the
    /// sequence this store's launch runs.
    fn collect_packages(&self, state: &State) -> Result<(), StoreError> {
        let kept: Vec<String> = state
            .named()
            .chain(self.running)
            .map(|sequence| sequence.to_string())
            .collect();
        let directory = self.packages.handle();
        for entry in remove::list(directory).map_err(failed(Operation::List))? {
            if kept
                .iter()
                .any(|name| name.as_bytes() == entry.name.to_bytes())
            {
                continue;
            }
            step(Operation::Remove, remove::remove_entry(directory, &entry))?;
        }
        Ok(())
    }
}

/// Fails unless a package opened as `packages/<sequence>` is signed with that sequence, so a
/// renamed directory cannot run an older package under a newer name.
fn signed_as(sequence: u64, found: u64) -> Result<(), InstalledError> {
    if found == sequence {
        Ok(())
    } else {
        Err(InstalledError::Sequence { sequence, found })
    }
}

/// A failed state write, and whether `state.json` was already replaced.
struct StateWriteFailure {
    error: StoreError,
    renamed: bool,
}

/// Creates the state temp file with the encoded state and flushes it to storage.
fn write_state_temp(root: &File, state: &State) -> Result<(), StoreError> {
    step(
        Operation::Remove,
        remove::remove_if_present(root, STATE_TEMP_FILE),
    )?;
    let mut temp = step(
        Operation::WriteState,
        create_new_file(root, STATE_TEMP_FILE),
    )?;
    step(Operation::WriteState, temp.write_all(&state.encode()))?;
    step(Operation::SyncState, temp.sync_all())
}

/// The store's lock: an exclusive `flock` on the open lock file, released when this drops.
#[derive(Debug)]
struct Lock(File);

impl Drop for Lock {
    /// Unlocks before the file closes. A close alone releases a `flock` only once every
    /// descriptor of the open file has closed, and a child process spawned on another
    /// thread holds a copy until its exec closes it, so a store opened right after this
    /// drop would find the lock still held. An explicit unlock releases it through any copy.
    fn drop(&mut self) {
        // Were the unlock to fail, the close that follows still releases the lock once the
        // last copy closes, as it would without the unlock.
        let _ = flock(&self.0, FlockOperation::Unlock);
    }
}

/// Opens or creates the lock file without following a symlink and locks it without waiting.
fn take_lock(root: &PackageDir) -> Result<Lock, StoreError> {
    let flags =
        OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let lock = rustix::fs::openat(root.handle(), LOCK_FILE, flags, FILE_MODE)
        .map(File::from)
        .map_err(|errno| match errno {
            Errno::LOOP => StoreError::LockFile(OpenError::Symlink),
            Errno::ISDIR => StoreError::LockFile(OpenError::NotRegularFile),
            other => StoreError::LockFile(OpenError::Io(other.into())),
        })?;
    let metadata = lock
        .metadata()
        .map_err(|error| StoreError::LockFile(OpenError::Io(error)))?;
    if !metadata.is_file() {
        return Err(StoreError::LockFile(OpenError::NotRegularFile));
    }
    // flock, not fcntl: its lock belongs to this open file, so a second store in the same
    // process conflicts too, and `Lock`'s drop releases it through any copy of the descriptor.
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Lock(lock)),
        Err(Errno::WOULDBLOCK) => Err(StoreError::Busy),
        Err(errno) => Err(failed(Operation::Lock)(errno.into())),
    }
}

/// Removes leftover staging directories and the state temp file from the root.
fn remove_leftovers(root: &PackageDir) -> Result<(), StoreError> {
    let directory = root.handle();
    for entry in remove::list(directory).map_err(failed(Operation::List))? {
        let name = entry.name.to_bytes();
        if name.starts_with(STAGING_PREFIX.as_bytes()) || name == STATE_TEMP_FILE.as_bytes() {
            step(Operation::Remove, remove::remove_entry(directory, &entry))?;
        }
    }
    Ok(())
}

/// Reads `state.json` within [`MAX_STATE_BYTES`] without following a symlink.
fn read_state(root: &PackageDir) -> LoadedState {
    let file = match root.open_entry(STATE_FILE) {
        Ok(file) => file,
        Err(OpenError::Missing) => return LoadedState::Absent,
        Err(error) => return LoadedState::Corrupt(StateError::Open(error)),
    };
    let mut bytes = Vec::new();
    match file.take(MAX_STATE_BYTES + 1).read_to_end(&mut bytes) {
        Ok(_) => match State::decode(&bytes) {
            Ok(state) => LoadedState::Read(state),
            Err(error) => LoadedState::Corrupt(error),
        },
        Err(error) => LoadedState::Corrupt(StateError::Read(error)),
    }
}

/// Creates `name` in `directory`; refuses any existing entry, a symlink included.
fn create_new_file(directory: &File, name: &str) -> io::Result<File> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(File::from(rustix::fs::openat(
        directory, name, flags, FILE_MODE,
    )?))
}

/// The error mapper for a failed `operation`.
fn failed(operation: Operation) -> impl Fn(io::Error) -> StoreError {
    move |error| StoreError::Io { operation, error }
}

/// The result of one filesystem change. Every change the store makes passes through here,
/// which is where tests stop it as a crash would.
fn step<T>(operation: Operation, result: io::Result<T>) -> Result<T, StoreError> {
    let value = result.map_err(failed(operation))?;
    crash_point!(operation);
    Ok(value)
}

#[cfg(test)]
mod crash_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod modules_tests;
