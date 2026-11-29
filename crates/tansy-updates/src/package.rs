//! Verifying a package directory in place: confined, symlink-free reads of every listed file.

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
        Ok(Self {
            path: path.to_path_buf(),
            directory: open_directory(path).map_err(PackageError::Directory)?,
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
        let manifest =
            self.read_bounded(PackageFile::Manifest, MANIFEST_FILE, MAX_MANIFEST_BYTES)?;
        let signature = self.read_bounded(
            PackageFile::Signature,
            SIGNATURE_FILE,
            MAX_SIGNATURE_FILE_BYTES,
        )?;
        Ok(verify_manifest(&manifest, &signature, trust)?)
    }

    /// Opens a listed file for reading, confined to this directory.
    ///
    /// # Errors
    /// Returns why the path does not lead to a regular file without crossing a symlink.
    pub fn open_file(&self, path: &PackagePath) -> Result<File, OpenError> {
        let file = self.open_confined(path.segments())?;
        let metadata = file.metadata().map_err(OpenError::Io)?;
        if !metadata.is_file() {
            return Err(OpenError::NotRegularFile);
        }
        Ok(file)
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
        use rustix::fs::{AtFlags, FileType, Mode, OFlags, openat, statat};
        use rustix::io::Errno;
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
            let opened =
                openat(&current, segment, flags, Mode::empty()).map_err(|errno| match errno {
                    Errno::NOENT => OpenError::Missing,
                    Errno::LOOP => OpenError::Symlink,
                    // macOS reports a symlink opened with DIRECTORY | NOFOLLOW as not a directory.
                    Errno::NOTDIR => match statat(&current, segment, AtFlags::SYMLINK_NOFOLLOW) {
                        Ok(stat) if FileType::from_raw_mode(stat.st_mode).is_symlink() => {
                            OpenError::Symlink
                        }
                        _ => OpenError::NotDirectory,
                    },
                    other => OpenError::Io(io::Error::from(other)),
                })?;
            current = File::from(opened);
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

/// A package whose signature, manifest, trust and every listed file verified in place.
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
        let directory = PackageDir::open(path)?;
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

#[cfg(test)]
mod tests;
