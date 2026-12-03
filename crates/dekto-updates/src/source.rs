//! An update source's `latest.json`: where the newest package is, and a hint of its
//! sequence. Strict, bounded decoding with errors that name the field and never echo the
//! file's text.
//!
//! The file is not signed. Its sequence only lets a reader skip a source with nothing new
//! without opening a package; what a store installs is decided by the signed sequence in
//! the package's manifest.

use std::fmt;
use std::io;

use thiserror::Error;

use crate::files::{self, FileError, Files};
use crate::https::FetchError;
use crate::json::{self, Json, KeyProblem, keys};
use crate::manifest::Expected;
use crate::package::{OpenError, PackageDir};
use crate::path::{PackagePath, PathError};
use crate::{LATEST_FILE, MAX_LATEST_BYTES, MAX_LATEST_SEQUENCE, SOURCE_FORMAT};

/// What an update source's `latest.json` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latest {
    /// The newest package's sequence as the source states it: a hint, not signed.
    pub sequence: u64,
    /// The newest package's directory, relative to the source.
    pub path: PackagePath,
}

/// A `latest.json` field, named the way it is spelled there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LatestField {
    /// The top-level object.
    Root,
    /// `format`.
    Format,
    /// `sequence`.
    Sequence,
    /// `path`.
    Path,
}

impl fmt::Display for LatestField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Root => "the object",
            Self::Format => "format",
            Self::Sequence => "sequence",
            Self::Path => "path",
        })
    }
}

/// Why `latest.json` could not be read as a format 1 file. File text is never echoed.
#[derive(Debug, Error)]
pub enum LatestError {
    /// `latest.json` is missing, a symlink, a directory or another non-regular file, or
    /// failed to open.
    #[error("{LATEST_FILE} could not be opened: {0}")]
    Open(OpenError),
    /// `latest.json` exceeds [`MAX_LATEST_BYTES`].
    #[error("{LATEST_FILE} exceeds {MAX_LATEST_BYTES} bytes")]
    TooLarge,
    /// Reading `latest.json` failed.
    #[error("{LATEST_FILE} could not be read: {0}")]
    Read(io::Error),
    /// The HTTPS source refused or failed the request for `latest.json`.
    #[error("{LATEST_FILE} could not be fetched: {0}")]
    Fetch(FetchError),
    /// The bytes are not one UTF-8 JSON document.
    #[error("{LATEST_FILE} is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The object names the same key twice.
    #[error("{LATEST_FILE}: {object} has a duplicate key")]
    DuplicateKey {
        /// The object with the duplicate.
        object: LatestField,
    },
    /// The object has a key format 1 does not define.
    #[error("{LATEST_FILE}: {object} has an unknown key")]
    UnknownKey {
        /// The object with the unknown key.
        object: LatestField,
    },
    /// A required key is absent.
    #[error("{LATEST_FILE}: {field} is missing")]
    Missing {
        /// The absent field.
        field: LatestField,
    },
    /// A field has the wrong JSON type.
    #[error("{LATEST_FILE}: {field} must be {expected}")]
    WrongType {
        /// The mistyped field.
        field: LatestField,
        /// The type it must have.
        expected: Expected,
    },
    /// `format` is not [`SOURCE_FORMAT`].
    #[error("{LATEST_FILE} format {found} is not supported")]
    UnsupportedFormat {
        /// The format the file states.
        found: u64,
    },
    /// `sequence` is 0 or above [`MAX_LATEST_SEQUENCE`].
    #[error("{LATEST_FILE}: sequence must be from 1 to {MAX_LATEST_SEQUENCE}")]
    SequenceOutOfRange,
    /// `path` breaks the package path rule.
    #[error("{LATEST_FILE}: path: {0}")]
    Path(PathError),
}

impl From<KeyProblem<LatestField>> for LatestError {
    fn from(problem: KeyProblem<LatestField>) -> Self {
        match problem {
            KeyProblem::Duplicate { object } => Self::DuplicateKey { object },
            KeyProblem::Unknown { object } => Self::UnknownKey { object },
            KeyProblem::Missing { field } => Self::Missing { field },
        }
    }
}

impl Latest {
    /// Decodes `latest.json` bytes, enforcing every format rule.
    ///
    /// # Errors
    /// Returns the first rule the bytes break.
    pub fn decode(bytes: &[u8]) -> Result<Self, LatestError> {
        if bytes.len() as u64 > MAX_LATEST_BYTES {
            return Err(LatestError::TooLarge);
        }
        let Json::Object(root) = json::parse(bytes)? else {
            return Err(LatestError::WrongType {
                field: LatestField::Root,
                expected: Expected::Object,
            });
        };
        let [format, sequence, path] =
            keys(root, ["format", "sequence", "path"], LatestField::Root)?;
        // Format first, so a newer format with new keys reports itself rather than a key.
        let format = unsigned(&format.take(LatestField::Format)?, LatestField::Format)?;
        if format != SOURCE_FORMAT {
            return Err(LatestError::UnsupportedFormat { found: format });
        }
        let sequence = unsigned(
            &sequence.value(LatestField::Sequence)?,
            LatestField::Sequence,
        )?;
        if !(1..=MAX_LATEST_SEQUENCE).contains(&sequence) {
            return Err(LatestError::SequenceOutOfRange);
        }
        let Json::String(path) = path.value(LatestField::Path)? else {
            return Err(LatestError::WrongType {
                field: LatestField::Path,
                expected: Expected::String,
            });
        };
        let path = PackagePath::parse(path).map_err(LatestError::Path)?;
        Ok(Self { sequence, path })
    }

    /// Reads `latest.json` from the open source directory within [`MAX_LATEST_BYTES`],
    /// without following a symlink or blocking on a FIFO, and decodes it.
    ///
    /// # Errors
    /// Returns why the file could not be opened, read or decoded.
    pub fn read(source: &PackageDir) -> Result<Self, LatestError> {
        Self::read_from(source)
    }

    /// Reads `latest.json` from the root of a source, local or HTTPS, at most one byte past
    /// [`MAX_LATEST_BYTES`], and decodes it.
    pub(crate) fn read_from(source: &impl Files) -> Result<Self, LatestError> {
        let bytes =
            files::read_capped(source, LATEST_FILE, MAX_LATEST_BYTES).map_err(
                |error| match error {
                    FileError::Open(error) => LatestError::Open(error),
                    FileError::TooLarge => LatestError::TooLarge,
                    FileError::Read(error) => LatestError::Read(error),
                    FileError::Fetch(error) => LatestError::Fetch(error),
                },
            )?;
        Self::decode(&bytes)
    }
}

fn unsigned(value: &Json, field: LatestField) -> Result<u64, LatestError> {
    match value {
        Json::Unsigned(number) => Ok(*number),
        _ => Err(LatestError::WrongType {
            field,
            expected: Expected::UnsignedInteger,
        }),
    }
}

#[cfg(test)]
mod tests;
