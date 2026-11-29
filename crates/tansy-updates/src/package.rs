//! Verifying a package directory in place: confined, symlink-free reads of every listed file,
//! either hashing every file ([`VerifiedPackage::verify`]) or, at launch, hashing the bundle
//! read once into memory and checking each asset's presence and size
//! ([`LaunchPackage::open_for_launch`]).

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::manifest::{Entry, Manifest};
use crate::path::PackagePath;
use crate::reader::{ContentError, VerifyingReader};
use crate::trust::{MAX_SIGNATURE_FILE_BYTES, Trust, VerifyError, verify_manifest};
use crate::{ASSETS_DIR, MANIFEST_FILE, MAX_MANIFEST_BYTES, SIGNATURE_FILE};

/// A file of a package, named without echoing untrusted text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageFile {
    /// `manifest.json`.
    Manifest,
    /// `manifest.sig`.
    Signature,
    /// The bundle.
    Bundle,
    /// The manifest's `files[index]`.
    Asset(usize),
}

impl fmt::Display for PackageFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Manifest => formatter.write_str(MANIFEST_FILE),
            Self::Signature => formatter.write_str(SIGNATURE_FILE),
            Self::Bundle => formatter.write_str("the bundle"),
            Self::Asset(index) => write!(formatter, "files[{index}]"),
        }
    }
}

/// Why a package file could not be opened as a regular file inside the package.
#[derive(Debug, Error)]
pub enum OpenError {
    /// The file or one of its directories does not exist.
    #[error("it does not exist")]
    Missing,
    /// The file or one of its directories is a symlink; none is followed.
    #[error("it or a directory on its path is a symlink")]
    Symlink,
    /// A directory on its path is not a directory.
    #[error("a directory on its path is not a directory")]
    NotDirectory,
    /// It is a directory, FIFO, socket or device, which is never read.
    #[error("it is not a regular file")]
    NotRegularFile,
    /// Another filesystem failure.
    #[error("{0}")]
    Io(io::Error),
    /// Descriptor-relative opening is Unix-only today.
    #[error("confined opening is unsupported on this platform")]
    UnsupportedPlatform,
}

/// Why a package directory does not hold a verified package.
#[derive(Debug, Error)]
pub enum PackageError {
    /// The package directory itself could not be opened as a directory.
    #[error("the package directory could not be opened: {0}")]
    Directory(io::Error),
    /// A package file could not be opened.
    #[error("{file}: {error}")]
    Open {
        /// Which file.
        file: PackageFile,
        /// Why.
        error: OpenError,
    },
    /// The manifest or its signature exceeds its size cap.
    #[error("{file} is too large")]
    TooLarge {
        /// [`PackageFile::Manifest`] or [`PackageFile::Signature`].
        file: PackageFile,
    },
    /// Reading the manifest or its signature failed.
    #[error("{file}: {error}")]
    Read {
        /// [`PackageFile::Manifest`] or [`PackageFile::Signature`].
        file: PackageFile,
        /// The read error.
        error: io::Error,
    },
    /// The manifest is not signed by the trusted key, malformed, or not for this runner.
    #[error(transparent)]
    Verify(#[from] VerifyError),
    /// A listed file's contents do not match its entry.
    #[error("{file}: {error}")]
    Content {
        /// Which file.
        file: PackageFile,
        /// The mismatch.
        error: ContentError,
    },
}

/// An open package directory; every file is opened relative to this handle, one path
/// segment at a time, never following a symlink and never reading a non-regular file.
#[derive(Debug)]
pub struct PackageDir {
    path: PathBuf,
    directory: File,
}

impl PackageDir {
    /// Opens the directory at `path`, a native-configured location (a symlink to it is
    /// followed; nothing inside it is).
    ///
    /// # Errors
    /// Returns [`PackageError::Directory`] when `path` is not an openable directory.
    pub fn open(path: &Path) -> Result<Self, PackageError> {
        Self::open_path(path).map_err(PackageError::Directory)
    }

    /// [`Self::open`], with the plain I/O error for callers that report it their own way.
    pub(crate) fn open_path(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            directory: open_directory(path)?,
        })
    }

    /// The path the directory was opened at.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads `manifest.json` and `manifest.sig` within their caps and verifies them.
    ///
    /// # Errors
    /// Returns an open, size or read error, or the [`verify_manifest`] failure.
    pub fn read_manifest(&self, trust: &Trust) -> Result<Manifest, PackageError> {
        Ok(self.read_signed(trust)?.manifest)
    }

    /// [`Self::read_manifest`], keeping the exact bytes that verified, so a copy writes
    /// what was checked rather than re-reading files that may have changed since.
    pub(crate) fn read_signed(&self, trust: &Trust) -> Result<SignedManifest, PackageError> {
        let manifest_bytes =
            self.read_bounded(PackageFile::Manifest, MANIFEST_FILE, MAX_MANIFEST_BYTES)?;
        let signature_bytes = self.read_bounded(
            PackageFile::Signature,
            SIGNATURE_FILE,
            MAX_SIGNATURE_FILE_BYTES,
        )?;
        let manifest = verify_manifest(&manifest_bytes, &signature_bytes, trust)?;
        Ok(SignedManifest {
            manifest,
            manifest_bytes,
            signature_bytes,
        })
    }

    /// The open directory handle, for descriptor-relative writes beside it.
    #[cfg(unix)]
    pub(crate) fn handle(&self) -> &File {
        &self.directory
    }

    /// Opens the directory `name` directly inside this one, never following a symlink.
    #[cfg(unix)]
    pub(crate) fn open_directory(&self, name: &str) -> Result<Self, OpenError> {
        use rustix::fs::OFlags;
        let flags = OFlags::RDONLY
            | OFlags::CLOEXEC
            | OFlags::NOFOLLOW
            | OFlags::NONBLOCK
            | OFlags::DIRECTORY;
        Ok(Self {
            path: self.path.join(name),
            directory: File::from(open_segment(&self.directory, name, flags)?),
        })
    }

    /// Opens the directory at `path` below this one, one segment at a time, never following
    /// a symlink on the way.
    #[cfg(unix)]
    pub(crate) fn open_subdirectory(&self, path: &PackagePath) -> Result<Self, OpenError> {
        let start = Self {
            path: self.path.clone(),
            directory: self.directory.try_clone().map_err(OpenError::Io)?,
        };
        path.segments().try_fold(start, |directory, segment| {
            directory.open_directory(segment)
        })
    }

    /// Opens a listed file for reading, confined to this directory.
    ///
    /// # Errors
    /// Returns why the path does not lead to a regular file without crossing a symlink.
    pub fn open_file(&self, path: &PackagePath) -> Result<File, OpenError> {
        regular(self.open_confined(path.segments())?)
    }

    /// Opens the regular file `name` directly inside this directory, never following a
    /// symlink and never blocking on a FIFO.
    pub(crate) fn open_entry(&self, name: &str) -> Result<File, OpenError> {
        regular(self.open_confined(std::iter::once(name))?)
    }

    /// Streams one listed file through a [`VerifyingReader`] without keeping its bytes.
    fn verify_file(&self, file: PackageFile, entry: &Entry) -> Result<(), PackageError> {
        let opened = self
            .open_file(&entry.path)
            .map_err(|error| PackageError::Open { file, error })?;
        VerifyingReader::new(opened, entry)
            .finish()
            .map_err(|error| PackageError::Content { file, error })
    }

    /// Reads one listed file through a [`VerifyingReader`] and returns exactly the bytes
    /// that matched its entry, so nothing re-reads the file after the check.
    fn read_verified(&self, file: PackageFile, entry: &Entry) -> Result<Vec<u8>, PackageError> {
        let content = |error| PackageError::Content { file, error };
        let opened = self
            .open_file(&entry.path)
            .map_err(|error| PackageError::Open { file, error })?;
        let mut reader = VerifyingReader::new(opened, entry);
        // The manifest caps every declared size, so this is bounded; a size that does not
        // fit only loses the preallocation.
        let mut bytes = Vec::with_capacity(usize::try_from(entry.bytes).unwrap_or(0));
        reader
            .read_to_end(&mut bytes)
            .map_err(|error| content(ContentError::Io(error)))?;
        reader.finish().map_err(content)?;
        Ok(bytes)
    }

    /// Opens one listed file as [`Self::open_file`] does and compares its size with the
    /// entry's, without reading or hashing it.
    fn check_size(&self, file: PackageFile, entry: &Entry) -> Result<(), PackageError> {
        let opened = self
            .open_confined(entry.path.segments())
            .map_err(|error| PackageError::Open { file, error })?;
        let metadata = opened.metadata().map_err(|error| PackageError::Open {
            file,
            error: OpenError::Io(error),
        })?;
        if !metadata.is_file() {
            return Err(PackageError::Open {
                file,
                error: OpenError::NotRegularFile,
            });
        }
        match metadata.len().cmp(&entry.bytes) {
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Less => Err(PackageError::Content {
                file,
                error: ContentError::Shorter,
            }),
            std::cmp::Ordering::Greater => Err(PackageError::Content {
                file,
                error: ContentError::Longer,
            }),
        }
    }

    fn read_bounded(
        &self,
        file: PackageFile,
        name: &str,
        limit: u64,
    ) -> Result<Vec<u8>, PackageError> {
        let opened = self
            .open_confined(std::iter::once(name))
            .map_err(|error| PackageError::Open { file, error })?;
        let metadata = opened
            .metadata()
            .map_err(|error| PackageError::Read { file, error })?;
        if !metadata.is_file() {
            return Err(PackageError::Open {
                file,
                error: OpenError::NotRegularFile,
            });
        }
        if metadata.len() > limit {
            return Err(PackageError::TooLarge { file });
        }
        let mut bytes = Vec::new();
        opened
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| PackageError::Read { file, error })?;
        if bytes.len() as u64 > limit {
            return Err(PackageError::TooLarge { file });
        }
        Ok(bytes)
    }

    #[cfg(unix)]
    fn open_confined<'a>(
        &self,
        segments: impl Iterator<Item = &'a str>,
    ) -> Result<File, OpenError> {
        use rustix::fs::OFlags;
        let mut current = self.directory.try_clone().map_err(OpenError::Io)?;
        let mut segments = segments.peekable();
        while let Some(segment) = segments.next() {
            // NONBLOCK keeps a FIFO from blocking the open; it is then refused as not regular.
            let mut flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
            if segments.peek().is_some() {
                flags |= OFlags::DIRECTORY;
            }
            // Mirrors tansy-assets' confined open: each segment resolves from the handle of
            // the one before, so no symlink anywhere on the path redirects the read.
            current = File::from(open_segment(&current, segment, flags)?);
        }
        Ok(current)
    }

    #[cfg(not(unix))]
    fn open_confined<'a>(
        &self,
        _segments: impl Iterator<Item = &'a str>,
    ) -> Result<File, OpenError> {
        Err(OpenError::UnsupportedPlatform)
    }
}

/// Passes `file` through only if it is a regular file.
fn regular(file: File) -> Result<File, OpenError> {
    if !file.metadata().map_err(OpenError::Io)?.is_file() {
        return Err(OpenError::NotRegularFile);
    }
    Ok(file)
}

/// Opens one path segment relative to `directory` with `flags` (which include `NOFOLLOW`),
/// naming a symlink as such on every platform.
#[cfg(unix)]
fn open_segment(
    directory: &File,
    segment: &str,
    flags: rustix::fs::OFlags,
) -> Result<rustix::fd::OwnedFd, OpenError> {
    use rustix::fs::{AtFlags, FileType, Mode, openat, statat};
    use rustix::io::Errno;
    openat(directory, segment, flags, Mode::empty()).map_err(|errno| match errno {
        Errno::NOENT => OpenError::Missing,
        Errno::LOOP => OpenError::Symlink,
        // macOS reports a symlink opened with DIRECTORY | NOFOLLOW as not a directory.
        Errno::NOTDIR => match statat(directory, segment, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode).is_symlink() => OpenError::Symlink,
            _ => OpenError::NotDirectory,
        },
        other => OpenError::Io(io::Error::from(other)),
    })
}

/// Opens a directory without blocking on a FIFO or other special file at `path`.
#[cfg(unix)]
fn open_directory(path: &Path) -> io::Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NONBLOCK;
    Ok(File::from(open(path, flags, Mode::empty())?))
}

#[cfg(not(unix))]
fn open_directory(_path: &Path) -> io::Result<File> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

/// A verified manifest with the exact bytes of `manifest.json` and `manifest.sig` it came from.
pub(crate) struct SignedManifest {
    pub(crate) manifest: Manifest,
    pub(crate) manifest_bytes: Vec<u8>,
    pub(crate) signature_bytes: Vec<u8>,
}

/// A package whose signature, manifest, trust and every listed file verified in place: the
/// full check, run at install and on request. A launch checks less
/// ([`LaunchPackage::open_for_launch`]).
#[derive(Debug)]
pub struct VerifiedPackage {
    directory: PackageDir,
    manifest: Manifest,
}

impl VerifiedPackage {
    /// Verifies the package at `path` in place: signature, manifest, trust, then every listed
    /// file's size and sha256. Files the manifest does not list are ignored.
    ///
    /// # Errors
    /// Returns the first failure.
    pub fn verify(path: &Path, trust: &Trust) -> Result<Self, PackageError> {
        Self::verify_opened(PackageDir::open(path)?, trust)
    }

    /// [`Self::verify`] for a directory already opened, so the caller decides how it was
    /// reached (the store opens its packages without following a symlink).
    pub(crate) fn verify_opened(
        directory: PackageDir,
        trust: &Trust,
    ) -> Result<Self, PackageError> {
        let manifest = directory.read_manifest(trust)?;
        directory.verify_file(PackageFile::Bundle, manifest.bundle())?;
        for (index, entry) in manifest.files().iter().enumerate() {
            directory.verify_file(PackageFile::Asset(index), entry)?;
        }
        Ok(Self {
            directory,
            manifest,
        })
    }

    /// The verified manifest.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The signed sequence number.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.manifest.sequence()
    }

    /// The open package directory, for re-reading a file through [`PackageDir::open_file`].
    #[must_use]
    pub fn directory(&self) -> &PackageDir {
        &self.directory
    }

    /// The bundle's path. A path-based reader re-resolves it; verified bytes are guaranteed
    /// only for reads through [`Self::directory`].
    #[must_use]
    pub fn bundle_path(&self) -> PathBuf {
        self.directory
            .path
            .join(self.manifest.bundle().path.as_str())
    }

    /// The assets directory's path (absent on disk when the manifest lists no files).
    #[must_use]
    pub fn assets_dir(&self) -> PathBuf {
        self.directory.path.join(ASSETS_DIR)
    }
}

/// A package checked for launch, which is cheaper than [`VerifiedPackage::verify`] and
/// guarantees less: the signature, manifest and trust verified; the bundle read once,
/// through a [`VerifyingReader`], into memory, and its size and sha256 matched (so
/// [`Self::bundle`] is exactly the signed bytes, whatever happens on disk afterwards); and
/// every listed asset opened inside the package without following a symlink, a regular
/// file whose size is the manifest's. Asset bytes are not hashed.
///
/// Every byte of a package is hashed when it is installed. Hashing assets again at each
/// launch would protect only against a change at rest, and a process that can change the
/// store as the same user can as well change `state.json` or the runner. A corrupt bundle
/// would run the wrong code, so it is hashed; a corrupt image fails to decode.
pub struct LaunchPackage {
    directory: PackageDir,
    manifest: Manifest,
    bundle: Vec<u8>,
}

// The bundle can be 32 MiB: a debug print of a launch shows its length, not its bytes.
impl fmt::Debug for LaunchPackage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LaunchPackage")
            .field("directory", &self.directory)
            .field("manifest", &self.manifest)
            .field("bundle_bytes", &self.bundle.len())
            .finish()
    }
}

impl LaunchPackage {
    /// Checks the package at `path` for launch, as the type describes, and keeps the
    /// bundle's verified bytes. Files the manifest does not list are ignored.
    ///
    /// # Errors
    /// Returns the first failure: an open, size or read error, the [`verify_manifest`]
    /// failure, the bundle's [`ContentError`], or an asset that is missing, a symlink, not a
    /// regular file, or [`ContentError::Shorter`] or [`ContentError::Longer`] than its entry.
    pub fn open_for_launch(path: &Path, trust: &Trust) -> Result<Self, PackageError> {
        Self::open_opened(PackageDir::open(path)?, trust)
    }

    /// [`Self::open_for_launch`] for a directory already opened, so the caller decides how
    /// it was reached (the store opens its packages without following a symlink).
    pub(crate) fn open_opened(directory: PackageDir, trust: &Trust) -> Result<Self, PackageError> {
        let manifest = directory.read_manifest(trust)?;
        let bundle = directory.read_verified(PackageFile::Bundle, manifest.bundle())?;
        for (index, entry) in manifest.files().iter().enumerate() {
            directory.check_size(PackageFile::Asset(index), entry)?;
        }
        Ok(Self {
            directory,
            manifest,
            bundle,
        })
    }

    /// The verified manifest.
    #[must_use]
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The signed sequence number.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.manifest.sequence()
    }

    /// The open package directory.
    #[must_use]
    pub fn directory(&self) -> &PackageDir {
        &self.directory
    }

    /// The bundle's bytes, exactly those that matched its size and sha256.
    #[must_use]
    pub fn bundle(&self) -> &[u8] {
        &self.bundle
    }

    /// The bundle's verified bytes, without a copy.
    #[must_use]
    pub fn into_bundle(self) -> Vec<u8> {
        self.bundle
    }

    /// The bundle's path, to name the script by. Its bytes are [`Self::bundle`]; reading
    /// the path again would return whatever is there now.
    #[must_use]
    pub fn bundle_path(&self) -> PathBuf {
        self.directory
            .path
            .join(self.manifest.bundle().path.as_str())
    }

    /// The assets directory's path (absent on disk when the manifest lists no files).
    #[must_use]
    pub fn assets_dir(&self) -> PathBuf {
        self.directory.path.join(ASSETS_DIR)
    }
}

#[cfg(test)]
mod tests;
