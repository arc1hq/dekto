//! The one seam between the install path and where a package's bytes come from: a local
//! directory ([`PackageDir`]) or an HTTPS source (`crate::https`). `latest.json`, the
//! manifest, its signature and every listed file are read through [`Files`], so both
//! sources share the same bounded reads and the same verified copy.

use std::error::Error;
use std::fs::File;
use std::io::{self, Read};

use crate::https::FetchError;
use crate::package::{self, OpenError, PackageDir, PackageError, PackageFile};
use crate::reader::ContentError;

/// What the reader of a file knows about its size before opening it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bound {
    /// A capped file (`latest.json`, the manifest, its signature): at most this many bytes.
    AtMost(u64),
    /// A listed file: exactly its signed size.
    Exactly(u64),
}

/// Why a file of a source could not be opened for reading.
#[derive(Debug)]
pub(crate) enum FileError {
    /// The file is not a regular file reachable without a symlink.
    Open(OpenError),
    /// The file is known, before any byte is read, to exceed its [`Bound::AtMost`] cap.
    TooLarge,
    /// Its metadata could not be read.
    Read(io::Error),
    /// The HTTPS source refused or failed the request.
    Fetch(FetchError),
}

impl FileError {
    /// The [`PackageError`] for this failure on `file` of a package.
    pub(crate) fn package(self, file: PackageFile) -> PackageError {
        match self {
            Self::Open(error) => PackageError::Open { file, error },
            Self::TooLarge => PackageError::TooLarge { file },
            Self::Read(error) => PackageError::Read { file, error },
            Self::Fetch(error) => PackageError::Fetch { file, error },
        }
    }
}

/// Files below one directory of a source, each named by a path that obeys the package path
/// rule (`crate::path`). Every read through this is untrusted: callers bound what they read
/// (`take(cap + 1)` or a `VerifyingReader`), so an implementation only refuses early what
/// it already knows is wrong.
pub(crate) trait Files {
    /// The open file's bytes.
    type Reader: Read;

    /// Opens the file at `path` below this directory, refusing it before any byte is read
    /// when its size is already known to break `bound`.
    fn open(&self, path: &str, bound: Bound) -> Result<Self::Reader, FileError>;
}

impl Files for PackageDir {
    type Reader = File;

    fn open(&self, path: &str, bound: Bound) -> Result<File, FileError> {
        let opened = self
            .open_confined(path.split('/'))
            .map_err(FileError::Open)?;
        let Bound::AtMost(limit) = bound else {
            // A listed file's size is checked as it streams through a `VerifyingReader`.
            return package::regular(opened).map_err(FileError::Open);
        };
        let metadata = opened.metadata().map_err(FileError::Read)?;
        if !metadata.is_file() {
            return Err(FileError::Open(OpenError::NotRegularFile));
        }
        if metadata.len() > limit {
            return Err(FileError::TooLarge);
        }
        Ok(opened)
    }
}

/// Reads at most one byte past `limit` from `files` at `path`, and refuses more than
/// `limit`, whatever the file's metadata or the server's `Content-Length` said.
pub(crate) fn read_capped(
    files: &impl Files,
    path: &str,
    limit: u64,
) -> Result<Vec<u8>, FileError> {
    let opened = files.open(path, Bound::AtMost(limit))?;
    let mut bytes = Vec::new();
    opened
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(read_failure)?;
    if bytes.len() as u64 > limit {
        return Err(FileError::TooLarge);
    }
    Ok(bytes)
}

/// Classifies a read error: one an HTTPS body reader raised for a timeout or a broken
/// connection carries its [`FetchError`], which is reported as such; any other is a plain
/// read failure.
pub(crate) fn read_failure(error: io::Error) -> FileError {
    match fetch_error(error) {
        Ok(error) => FileError::Fetch(error),
        Err(error) => FileError::Read(error),
    }
}

/// The [`PackageError`] for `file`'s content failure: [`PackageError::Fetch`] when an HTTPS
/// body reader raised the read error, else [`PackageError::Content`].
pub(crate) fn content_failure(file: PackageFile, error: ContentError) -> PackageError {
    let error = match error {
        ContentError::Io(error) => match fetch_error(error) {
            Ok(error) => return PackageError::Fetch { file, error },
            Err(error) => ContentError::Io(error),
        },
        other => other,
    };
    PackageError::Content { file, error }
}

/// The [`FetchError`] inside `error`, or `error` unchanged when it holds none.
fn fetch_error(error: io::Error) -> Result<FetchError, io::Error> {
    if !error
        .get_ref()
        .is_some_and(<dyn Error + Send + Sync>::is::<FetchError>)
    {
        return Err(error);
    }
    let kind = error.kind();
    match error
        .into_inner()
        .map(<dyn Error + Send + Sync>::downcast::<FetchError>)
    {
        Some(Ok(fetch)) => Ok(*fetch),
        // Unreachable after the check above; rebuilt as a read error rather than assumed.
        Some(Err(inner)) => Err(io::Error::new(kind, inner)),
        None => Err(io::Error::from(kind)),
    }
}
