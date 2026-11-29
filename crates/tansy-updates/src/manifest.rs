//! Manifest format 1: strict decoding into typed values with errors that name the field.

use std::collections::{HashMap, HashSet};
use std::fmt;

use thiserror::Error;

use crate::json::{self, Json};
use crate::path::{PackagePath, PathError};
use crate::{
    ASSETS_DIR, BUNDLE_PATH, MANIFEST_FORMAT, MAX_ASSET_BYTES, MAX_BUNDLE_BYTES, MAX_FILES,
    MAX_TOTAL_BYTES, codec,
};

/// A manifest field, named the way it is spelled in `manifest.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    /// The top-level object.
    Root,
    /// `format`.
    Format,
    /// `app`.
    App,
    /// `sequence`.
    Sequence,
    /// `protocol`.
    Protocol,
    /// `hostInterface`.
    HostInterface,
    /// `bundle`, or one of its keys.
    Bundle(Option<EntryKey>),
    /// `files`.
    Files,
    /// `files[index]`, or one of its keys.
    File {
        /// Position in the `files` array.
        index: usize,
        /// The key inside the entry, or none for the entry itself.
        key: Option<EntryKey>,
    },
}

/// A key of a `bundle` or `files` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKey {
    /// `path`.
    Path,
    /// `bytes`.
    Bytes,
    /// `sha256`.
    Sha256,
}

impl fmt::Display for Field {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = |key: &Option<EntryKey>| match key {
            None => "",
            Some(EntryKey::Path) => ".path",
            Some(EntryKey::Bytes) => ".bytes",
            Some(EntryKey::Sha256) => ".sha256",
        };
        match self {
            Self::Root => formatter.write_str("the manifest"),
            Self::Format => formatter.write_str("format"),
            Self::App => formatter.write_str("app"),
            Self::Sequence => formatter.write_str("sequence"),
            Self::Protocol => formatter.write_str("protocol"),
            Self::HostInterface => formatter.write_str("hostInterface"),
            Self::Bundle(entry) => write!(formatter, "bundle{}", key(entry)),
            Self::Files => formatter.write_str("files"),
            Self::File { index, key: entry } => write!(formatter, "files[{index}]{}", key(entry)),
        }
    }
}

/// The JSON type a field must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    /// An object.
    Object,
    /// An array.
    Array,
    /// A string.
    String,
    /// A non-negative integer without fraction or exponent, within `u64`.
    UnsignedInteger,
}

impl fmt::Display for Expected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Object => "an object",
            Self::Array => "an array",
            Self::String => "a string",
            Self::UnsignedInteger => "an unsigned integer",
        })
    }
}

/// Why a manifest's bytes are not a valid format 1 manifest. Untrusted text is never echoed.
#[derive(Debug, Error)]
pub enum ManifestError {
    /// The bytes are not one UTF-8 JSON document.
    #[error("the manifest is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// An object names the same key twice.
    #[error("{object} has a duplicate key")]
    DuplicateKey {
        /// The object with the duplicate.
        object: Field,
    },
    /// An object has a key format 1 does not define.
    #[error("{object} has an unknown key")]
    UnknownKey {
        /// The object with the unknown key.
        object: Field,
    },
    /// A required key is absent.
    #[error("{field} is missing")]
    Missing {
        /// The absent field.
        field: Field,
    },
    /// A field has the wrong JSON type.
    #[error("{field} must be {expected}")]
    WrongType {
        /// The mistyped field.
        field: Field,
        /// The type it must have.
        expected: Expected,
    },
    /// `format` is not [`MANIFEST_FORMAT`].
    #[error("manifest format {found} is not supported")]
    UnsupportedFormat {
        /// The format the manifest states.
        found: u64,
    },
    /// A number does not fit its field (`protocol` and `hostInterface` are `u32`).
    #[error("{field} is out of range")]
    OutOfRange {
        /// The field.
        field: Field,
    },
    /// A `sha256` is not 64 lowercase hex digits.
    #[error("{field} is not 64 lowercase hex digits")]
    InvalidSha256 {
        /// The field.
        field: Field,
    },
    /// A `path` breaks the package path rule.
    #[error("{field}: {error}")]
    Path {
        /// The field.
        field: Field,
        /// The rule it breaks.
        error: PathError,
    },
    /// `bundle.path` is not [`BUNDLE_PATH`].
    #[error("bundle.path must be {BUNDLE_PATH}")]
    BundlePath,
    /// A `files` entry names the bundle (compared case-insensitively).
    #[error("{field} names the bundle")]
    BundleInFiles {
        /// The field.
        field: Field,
    },
    /// A `files` entry is not inside [`ASSETS_DIR`].
    #[error("{field} is not under {ASSETS_DIR}/")]
    NotUnderAssets {
        /// The field.
        field: Field,
    },
    /// Two `files` entries name one file on a case-insensitive filesystem.
    #[error("{field} repeats files[{earlier}].path")]
    DuplicatePath {
        /// The later entry's path field.
        field: Field,
        /// Index of the earlier entry.
        earlier: usize,
    },
    /// One entry's path is a directory of another entry's path.
    #[error("{field} is both a file and a directory")]
    PathConflict {
        /// The entry whose path another entry uses as a directory.
        field: Field,
    },
    /// `files` lists more than [`MAX_FILES`] entries.
    #[error("files lists more than {MAX_FILES} entries")]
    TooManyFiles,
    /// One entry's `bytes` exceeds its cap.
    #[error("{field} exceeds {limit} bytes")]
    FileTooLarge {
        /// The field.
        field: Field,
        /// [`MAX_BUNDLE_BYTES`] or [`MAX_ASSET_BYTES`].
        limit: u64,
    },
    /// The declared sizes add up to more than [`MAX_TOTAL_BYTES`].
    #[error("the package exceeds {MAX_TOTAL_BYTES} bytes in total")]
    TotalTooLarge,
}

/// A sha256 digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Sha256(pub [u8; 32]);

/// One file the manifest lists: where it is, its exact size and its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Package-relative path: [`BUNDLE_PATH`] for the bundle, under [`ASSETS_DIR`] otherwise.
    pub path: PackagePath,
    /// Exact size, within the file's cap.
    pub bytes: u64,
    /// Digest of exactly `bytes` bytes.
    pub sha256: Sha256,
}

/// A manifest whose signature verified against a [`crate::Trust`] whose app, protocol and
/// host interface it matches. Only [`crate::verify_manifest`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub(crate) app: String,
    pub(crate) sequence: u64,
    pub(crate) protocol: u32,
    pub(crate) host_interface: u32,
    pub(crate) bundle: Entry,
    pub(crate) files: Vec<Entry>,
}

impl Manifest {
    /// The app id the package is bound to, equal to the trusted one.
    #[must_use]
    pub fn app(&self) -> &str {
        &self.app
    }

    /// The publisher's sequence number. Not checked here: the store owns the floor.
    #[must_use]
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The protocol version, equal to the trusted one.
    #[must_use]
    pub fn protocol(&self) -> u32 {
        self.protocol
    }

    /// The host interface version, equal to the trusted one.
    #[must_use]
    pub fn host_interface(&self) -> u32 {
        self.host_interface
    }

    /// The bundle entry; its path is [`BUNDLE_PATH`].
    #[must_use]
    pub fn bundle(&self) -> &Entry {
        &self.bundle
    }

    /// Every other file, in manifest order: unique case-insensitively, under [`ASSETS_DIR`],
    /// at most [`MAX_FILES`], and with the bundle at most [`MAX_TOTAL_BYTES`] in total.
    #[must_use]
    pub fn files(&self) -> &[Entry] {
        &self.files
    }

    /// Decodes manifest bytes, enforcing every format rule but not the signature or trust.
    pub(crate) fn decode(bytes: &[u8]) -> Result<Self, ManifestError> {
        let root = object(json::parse(bytes)?, Field::Root)?;
        let [
            format,
            app,
            sequence,
            protocol,
            host_interface,
            bundle,
            files,
        ] = keys(
            root,
            [
                "format",
                "app",
                "sequence",
                "protocol",
                "hostInterface",
                "bundle",
                "files",
            ],
            Field::Root,
        )?;
        // Format first, so a newer format with new keys reports itself rather than a key.
        let format = unsigned(&format.take(Field::Format)?, Field::Format)?;
        if format != MANIFEST_FORMAT {
            return Err(ManifestError::UnsupportedFormat { found: format });
        }
        app.check_known()?;
        let app = string(app.value(Field::App)?, Field::App)?;
        let sequence = unsigned(&sequence.value(Field::Sequence)?, Field::Sequence)?;
        let protocol = version(&protocol.value(Field::Protocol)?, Field::Protocol)?;
        let host_interface = version(
            &host_interface.value(Field::HostInterface)?,
            Field::HostInterface,
        )?;
        let bundle = entry(bundle.value(Field::Bundle(None))?, Field::Bundle)?;
        if bundle.path.as_str() != BUNDLE_PATH {
            return Err(ManifestError::BundlePath);
        }
        if bundle.bytes > MAX_BUNDLE_BYTES {
            return Err(ManifestError::FileTooLarge {
                field: Field::Bundle(Some(EntryKey::Bytes)),
                limit: MAX_BUNDLE_BYTES,
            });
        }
        let Json::Array(items) = files.value(Field::Files)? else {
            return Err(ManifestError::WrongType {
                field: Field::Files,
                expected: Expected::Array,
            });
        };
        if items.len() > MAX_FILES {
            return Err(ManifestError::TooManyFiles);
        }
        let files = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| asset(item, index))
            .collect::<Result<Vec<_>, _>>()?;
        check_unique(&files)?;
        let total = files
            .iter()
            .try_fold(bundle.bytes, |total, file| total.checked_add(file.bytes));
        if total.is_none_or(|total| total > MAX_TOTAL_BYTES) {
            return Err(ManifestError::TotalTooLarge);
        }
        Ok(Self {
            app,
            sequence,
            protocol,
            host_interface,
            bundle,
            files,
        })
    }
}

/// One expected key's value, if present, and whether its object had an unknown key.
struct Slot {
    value: Option<Json>,
    field: Field,
    object_has_unknown: bool,
}

impl Slot {
    /// The value, once the object is known to have no unknown key.
    fn value(self, field: Field) -> Result<Json, ManifestError> {
        self.check_known()?;
        self.take(field)
    }

    /// The value, whatever else the object holds.
    fn take(self, field: Field) -> Result<Json, ManifestError> {
        self.value.ok_or(ManifestError::Missing { field })
    }

    fn check_known(&self) -> Result<(), ManifestError> {
        if self.object_has_unknown {
            return Err(ManifestError::UnknownKey { object: self.field });
        }
        Ok(())
    }
}

fn object(value: Json, field: Field) -> Result<Vec<(String, Json)>, ManifestError> {
    match value {
        Json::Object(entries) => Ok(entries),
        _ => Err(ManifestError::WrongType {
            field,
            expected: Expected::Object,
        }),
    }
}

/// Splits an object's entries into one slot per expected key; a duplicate key rejects at
/// once, an unknown key rejects when a slot's value is first taken.
fn keys<const N: usize>(
    entries: Vec<(String, Json)>,
    names: [&str; N],
    object: Field,
) -> Result<[Slot; N], ManifestError> {
    let mut values: [Option<Json>; N] = std::array::from_fn(|_| None);
    let mut unknown = false;
    for (key, value) in entries {
        match names
            .iter()
            .zip(values.iter_mut())
            .find_map(|(name, slot)| (*name == key).then_some(slot))
        {
            Some(slot @ None) => *slot = Some(value),
            Some(Some(_)) => return Err(ManifestError::DuplicateKey { object }),
            None => unknown = true,
        }
    }
    Ok(values.map(|value| Slot {
        value,
        field: object,
        object_has_unknown: unknown,
    }))
}

fn unsigned(value: &Json, field: Field) -> Result<u64, ManifestError> {
    match value {
        Json::Unsigned(number) => Ok(*number),
        _ => Err(ManifestError::WrongType {
            field,
            expected: Expected::UnsignedInteger,
        }),
    }
}

fn version(value: &Json, field: Field) -> Result<u32, ManifestError> {
    u32::try_from(unsigned(value, field)?).map_err(|_| ManifestError::OutOfRange { field })
}

fn string(value: Json, field: Field) -> Result<String, ManifestError> {
    match value {
        Json::String(text) => Ok(text),
        _ => Err(ManifestError::WrongType {
            field,
            expected: Expected::String,
        }),
    }
}

/// Decodes a `{path, bytes, sha256}` object; `at` names the entry or one of its keys.
fn entry(value: Json, at: impl Fn(Option<EntryKey>) -> Field) -> Result<Entry, ManifestError> {
    let entries = object(value, at(None))?;
    let [path, bytes, sha256] = keys(entries, ["path", "bytes", "sha256"], at(None))?;
    let path_field = at(Some(EntryKey::Path));
    let path =
        PackagePath::parse(string(path.value(path_field)?, path_field)?).map_err(|error| {
            ManifestError::Path {
                field: path_field,
                error,
            }
        })?;
    let bytes_field = at(Some(EntryKey::Bytes));
    let bytes = unsigned(&bytes.value(bytes_field)?, bytes_field)?;
    let sha256_field = at(Some(EntryKey::Sha256));
    let sha256 = codec::sha256_hex(&string(sha256.value(sha256_field)?, sha256_field)?)
        .map(Sha256)
        .ok_or(ManifestError::InvalidSha256 {
            field: sha256_field,
        })?;
    Ok(Entry {
        path,
        bytes,
        sha256,
    })
}

fn asset(value: Json, index: usize) -> Result<Entry, ManifestError> {
    let at = |key| Field::File { index, key };
    let file = entry(value, at)?;
    let path_field = at(Some(EntryKey::Path));
    if file.path.as_str().eq_ignore_ascii_case(BUNDLE_PATH) {
        return Err(ManifestError::BundleInFiles { field: path_field });
    }
    let under_assets = {
        let mut segments = file.path.segments();
        segments.next() == Some(ASSETS_DIR) && segments.next().is_some()
    };
    if !under_assets {
        return Err(ManifestError::NotUnderAssets { field: path_field });
    }
    if file.bytes > MAX_ASSET_BYTES {
        return Err(ManifestError::FileTooLarge {
            field: at(Some(EntryKey::Bytes)),
            limit: MAX_ASSET_BYTES,
        });
    }
    Ok(file)
}

/// Rejects two entries that one case-insensitive filesystem would store as one file, and an
/// entry whose path another entry uses as a directory. Linear in the manifest's size.
fn check_unique(files: &[Entry]) -> Result<(), ManifestError> {
    let path_field = |index| Field::File {
        index,
        key: Some(EntryKey::Path),
    };
    let folded: Vec<String> = files.iter().map(|file| file.path.folded()).collect();
    let mut seen = HashMap::with_capacity(folded.len());
    for (index, path) in folded.iter().enumerate() {
        if let Some(earlier) = seen.insert(path.as_str(), index) {
            return Err(ManifestError::DuplicatePath {
                field: path_field(index),
                earlier,
            });
        }
    }
    let mut directories = HashSet::new();
    for path in &folded {
        let mut rest = path.as_str();
        while let Some((directory, _)) = rest.rsplit_once('/') {
            directories.insert(directory);
            rest = directory;
        }
    }
    for (index, path) in folded.iter().enumerate() {
        if directories.contains(path.as_str()) {
            return Err(ManifestError::PathConflict {
                field: path_field(index),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
