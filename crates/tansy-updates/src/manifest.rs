//! Manifest formats 1 and 2: strict decoding into typed values with errors that name the
//! field. Format 2 is format 1 plus the native modules the package needs.

use std::collections::{HashMap, HashSet};
use std::fmt;

use tansy_module::{MAX_MODULES, NameError, validate_name};
use thiserror::Error;

use crate::json::{self, Json, KeyProblem, keys};
use crate::path::{PackagePath, PathError};
use crate::{
    ASSETS_DIR, BUNDLE_PATH, MANIFEST_FORMAT, MAX_ASSET_BYTES, MAX_BUNDLE_BYTES, MAX_FILES,
    MAX_TOTAL_BYTES, MODULES_MANIFEST_FORMAT, codec,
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
    /// `modules`, format 2's object of required native modules.
    Modules,
    /// One member of `modules`, named by its position because its name is untrusted text.
    Module {
        /// Position among the members of `modules`, in document order, from 0.
        index: usize,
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
            Self::Modules => formatter.write_str("modules"),
            Self::Module { index } => write!(formatter, "modules member {index}"),
        }
    }
}

/// The JSON type a manifest or state field must have.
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
    /// [`Self::UnsignedInteger`] or `null`.
    UnsignedIntegerOrNull,
    /// An object or `null`.
    ObjectOrNull,
}

impl fmt::Display for Expected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Object => "an object",
            Self::Array => "an array",
            Self::String => "a string",
            Self::UnsignedInteger => "an unsigned integer",
            Self::UnsignedIntegerOrNull => "an unsigned integer or null",
            Self::ObjectOrNull => "an object or null",
        })
    }
}

/// Why a manifest's bytes are not a valid manifest. Untrusted text is never echoed.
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
    /// An object has a key its format does not define (`modules` in format 1).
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
    /// `format` is neither [`MANIFEST_FORMAT`] nor [`MODULES_MANIFEST_FORMAT`].
    #[error("manifest format {found} is not supported")]
    UnsupportedFormat {
        /// The format the manifest states.
        found: u64,
    },
    /// A number does not fit its field (`protocol`, `hostInterface` and a module's version
    /// are `u32`).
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
    /// A format 2 manifest's `modules` is empty; a package that needs no module is format 1.
    #[error("modules is empty")]
    NoModules,
    /// `modules` has more than [`MAX_MODULES`] members, more than one runner registers.
    #[error("modules has more than {MAX_MODULES} members")]
    TooManyModules,
    /// A member of `modules` is not named by the module name rule.
    #[error("{field} is not a module name: {error}")]
    ModuleName {
        /// The member.
        field: Field,
        /// The rule its name breaks.
        error: NameError,
    },
    /// A member of `modules` needs version 0, which is no minimum: versions start at 1.
    #[error("{field} must be at least 1")]
    ModuleVersionZero {
        /// The member.
        field: Field,
    },
}

impl From<KeyProblem<Field>> for ManifestError {
    fn from(problem: KeyProblem<Field>) -> Self {
        match problem {
            KeyProblem::Duplicate { object } => Self::DuplicateKey { object },
            KeyProblem::Unknown { object } => Self::UnknownKey { object },
            KeyProblem::Missing { field } => Self::Missing { field },
        }
    }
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

/// A native module a package needs: a module of this name, at this version or newer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    /// The module's name, which follows [`tansy_module::validate_name`].
    pub name: String,
    /// The oldest version of the module that serves the package; at least 1.
    pub minimum: u32,
}

/// A manifest whose signature verified against a [`crate::Trust`] whose app, protocol,
/// host interface and native modules it matches. Only [`crate::verify_manifest`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub(crate) app: String,
    pub(crate) sequence: u64,
    pub(crate) protocol: u32,
    pub(crate) host_interface: u32,
    pub(crate) bundle: Entry,
    pub(crate) files: Vec<Entry>,
    pub(crate) modules: Vec<Requirement>,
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

    /// The native modules the package needs, sorted by name, each named once: empty for
    /// format 1, at most [`MAX_MODULES`] for format 2. The trusted runner has every one of
    /// them at its minimum version or newer.
    #[must_use]
    pub fn modules(&self) -> &[Requirement] {
        &self.modules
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
            modules,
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
                "modules",
            ],
            Field::Root,
        )?;
        // Format first, so a newer format with new keys reports itself rather than a key.
        let format = unsigned(&format.take(Field::Format)?, Field::Format)?;
        let needs_modules = match format {
            MANIFEST_FORMAT => {
                // Listed above for format 2 only: in format 1 it is an unknown key.
                modules.refuse()?;
                false
            }
            MODULES_MANIFEST_FORMAT => true,
            found => return Err(ManifestError::UnsupportedFormat { found }),
        };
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
        let modules = if needs_modules {
            requirements(modules.value(Field::Modules)?)?
        } else {
            Vec::new()
        };
        Ok(Self {
            app,
            sequence,
            protocol,
            host_interface,
            bundle,
            files,
            modules,
        })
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

/// Decodes format 2's `modules`: from 1 to [`MAX_MODULES`] members, each named by the module
/// name rule and once, each a version from 1 to `u32::MAX`. Every name is checked, and a
/// repeated one refused, before any version, as other objects refuse a duplicate key before
/// reading a value. Sorted by name, so the trust check reports the same module first however
/// the manifest orders them.
fn requirements(value: Json) -> Result<Vec<Requirement>, ManifestError> {
    let members = object(value, Field::Modules)?;
    if members.is_empty() {
        return Err(ManifestError::NoModules);
    }
    if members.len() > MAX_MODULES {
        return Err(ManifestError::TooManyModules);
    }
    let mut names = HashSet::with_capacity(members.len());
    for (index, (name, _)) in members.iter().enumerate() {
        let field = Field::Module { index };
        validate_name(name).map_err(|error| ManifestError::ModuleName { field, error })?;
        if !names.insert(name.as_str()) {
            return Err(ManifestError::DuplicateKey {
                object: Field::Modules,
            });
        }
    }
    let mut requirements = members
        .into_iter()
        .enumerate()
        .map(|(index, (name, value))| {
            let field = Field::Module { index };
            match version(&value, field)? {
                0 => Err(ManifestError::ModuleVersionZero { field }),
                minimum => Ok(Requirement { name, minimum }),
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    requirements.sort_unstable_by(|left, right| left.name.cmp(&right.name));
    Ok(requirements)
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

#[cfg(test)]
mod modules_tests;
