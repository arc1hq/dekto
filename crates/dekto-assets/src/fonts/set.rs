//! One session's app fonts: the family folders under `fonts/` in its asset root, each
//! face checked and renamed (FONTS-1), with a warning for everything skipped.
//!
//! A family is a folder `fonts/<Family>/` whose name is a [`FamilyName`] and that holds
//! at least one face file, a name ending in `.ttf` or `.otf` in any ASCII case. Other
//! entries of a family folder, and files directly in `fonts/`, are ignored silently.
//! Folders and files are taken in byte order of their names, so the same tree always
//! gives the same set. Nothing is opened by path: every open is relative to the root's
//! retained handle and never follows a symlink.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;

use dekto_core::{FamilyName, FamilyNameError, FontFamilies, MAX_FONT_FAMILIES};
use thiserror::Error;

use super::{FaceInfo, FaceName, FontError, MAX_FONT_DIRECTORY_ENTRIES, MAX_FONT_FACES};
use crate::AssetRoot;

/// The folder under the asset root that holds the family folders.
const FONTS_FOLDER: &str = "fonts";
/// Bytes of a folder or file name a warning keeps, so a warning stays short; the usual
/// file-name limit of the platforms Dekto runs on.
const MAX_ENTRY_NAME_BYTES: usize = 255;
/// [`super::MAX_FONT_TOTAL_BYTES`] in MiB, for its warning.
const MAX_FONT_TOTAL_MIB: u64 = super::MAX_FONT_TOTAL_BYTES / (1024 * 1024);

/// One face Dekto loaded: it passed [`super::check()`] and its bytes are renamed to its
/// [`FaceName`].
#[derive(Clone, PartialEq, Eq)]
pub struct Face {
    file: String,
    name: FaceName,
    info: FaceInfo,
    bytes: Vec<u8>,
}

impl Face {
    /// The face file's name inside its family folder, as UTF-8.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The face name: the family and PostScript name of [`Self::bytes`].
    #[must_use]
    pub fn name(&self) -> &FaceName {
        &self.name
    }

    /// What the checks read from the original bytes: weight, italic, variable.
    #[must_use]
    pub fn info(&self) -> &FaceInfo {
        &self.info
    }

    /// The renamed face, as [`super::renamed()`] wrote it; under 400 bytes longer than the
    /// file.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl fmt::Debug for Face {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Face")
            .field("file", &self.file)
            .field("name", &self.name)
            .field("info", &self.info)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// A declared family and the faces that loaded for it, in byte order of their file
/// names. No two faces share a weight and italic flag. It may have no face, when every
/// file failed; it stays declared, and its text uses the system font.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    name: FamilyName,
    faces: Vec<Face>,
}

impl Family {
    /// The folder's name, which `fontFamily` names.
    #[must_use]
    pub fn name(&self) -> FamilyName {
        self.name
    }

    /// The loaded faces; at most [`MAX_FONT_FACES`] across the whole set.
    #[must_use]
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }
}

/// The fonts of one session. Building one never fails: every folder or file it skips,
/// and every face it accepts with a caveat, gives one [`FontWarning`].
///
/// Bounds, in the order they apply:
/// - each folder listing examines at most [`MAX_FONT_DIRECTORY_ENTRIES`] entries, the
///   first in byte order;
/// - at most [`MAX_FONT_FAMILIES`] families, the first in byte order;
/// - at most [`MAX_FONT_FACES`] face files across all families, counted when a file is
///   reached, whether or not it then loads;
/// - at most [`super::MAX_FONT_TOTAL_BYTES`] read across all face files, whether or not
///   they then pass the checks; a file that would pass the total is not read.
///
/// Each face file is opened without following a symlink, refused over
/// [`super::MAX_FONT_BYTES`] before it is read, checked, compared with the faces before it
/// in its family (the first face with a weight and italic flag wins), then renamed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontSet {
    families: Vec<Family>,
    declared: FontFamilies,
    warnings: Vec<FontWarning>,
}

impl FontSet {
    /// Scans `fonts/` in `root`. A missing `fonts/` gives the empty set with no warning.
    /// Reads the files on the calling thread: call it on a loading thread.
    #[must_use]
    pub fn from_directory(root: &AssetRoot) -> Self {
        #[cfg(unix)]
        {
            scan::from_directory(root.0.directory())
        }
        #[cfg(not(unix))]
        {
            let _ = root;
            Self::unsupported()
        }
    }

    /// Loads the face files `paths` names, never reading a directory: the form for an
    /// update package, whose signed manifest lists its files. Each path is relative to
    /// `root`, such as `fonts/Inter/Inter-Regular.ttf`; a path of any other shape is
    /// ignored, and repeats count once. A listed file that is missing gives a warning.
    /// Given the same files, the families and faces equal [`Self::from_directory`]'s; the
    /// warnings can differ, as a family folder that holds no file is never listed.
    #[must_use]
    pub fn from_listed<'path>(
        root: &AssetRoot,
        paths: impl IntoIterator<Item = &'path str>,
    ) -> Self {
        #[cfg(unix)]
        {
            scan::from_listed(root.0.directory(), paths)
        }
        #[cfg(not(unix))]
        {
            let _ = (root, paths);
            Self::unsupported()
        }
    }

    #[cfg(not(unix))]
    fn unsupported() -> Self {
        Self {
            warnings: vec![FontWarning::UnsupportedPlatform],
            ..Self::default()
        }
    }

    /// The declared families with their faces, in byte order of their names.
    #[must_use]
    pub fn families(&self) -> &[Family] {
        &self.families
    }

    /// The declared family names: those of [`Self::families`], in the same order.
    #[must_use]
    pub fn declared(&self) -> &FontFamilies {
        &self.declared
    }

    /// What was skipped or accepted with a caveat, in the order the scan met it; the
    /// counts of folders over the family limit and files over the face limit come last.
    #[must_use]
    pub fn warnings(&self) -> &[FontWarning] {
        &self.warnings
    }
}

/// A folder or file name as a warning shows it: at most 255 bytes of it, with every byte
/// outside printable ASCII escaped (`\n`, `\xff`), so an untrusted name cannot break a
/// warning line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryName {
    bytes: Box<[u8]>,
    truncated: bool,
}

impl EntryName {
    pub(super) fn new(raw: &[u8]) -> Self {
        let kept = raw.get(..MAX_ENTRY_NAME_BYTES).unwrap_or(raw);
        Self {
            bytes: kept.into(),
            truncated: kept.len() < raw.len(),
        }
    }
}

impl fmt::Display for EntryName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.bytes.escape_ascii())?;
        if self.truncated {
            formatter.write_str("...")?;
        }
        Ok(())
    }
}

/// A face file in a family folder, shown as `<Family>/<file>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacePath {
    /// The family folder.
    pub family: FamilyName,
    /// The file's name.
    pub file: EntryName,
}

impl fmt::Display for FacePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.family, self.file)
    }
}

/// A folder whose listing a [`FontWarning::TooManyEntries`] cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Folder {
    /// `fonts/` itself.
    Fonts,
    /// A family folder.
    Family(FamilyName),
}

impl fmt::Display for Folder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fonts => formatter.write_str("the fonts folder"),
            Self::Family(family) => write!(formatter, "{family}"),
        }
    }
}

/// Why a folder was not listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FolderProblem {
    /// It does not exist.
    #[error("does not exist")]
    Missing,
    /// It is a symlink, which a scan never follows.
    #[error("is a symlink, which is not followed")]
    Symlink,
    /// It is not a folder.
    #[error("is not a folder")]
    NotFolder,
    /// Opening or listing it failed otherwise.
    #[error("could not be read ({0})")]
    Io(io::ErrorKind),
}

/// Why a face file was not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ReadProblem {
    /// Its name is not UTF-8, which no update package can hold either.
    #[error("file name is not UTF-8")]
    NameNotUtf8,
    /// It does not exist (a listed file that is missing).
    #[error("file does not exist")]
    Missing,
    /// It is a symlink, which a scan never follows.
    #[error("file is a symlink, which is not followed")]
    Symlink,
    /// It is a FIFO, socket, device or other entry that is not a regular file.
    #[error("not a regular file")]
    NotRegularFile,
    /// Opening or reading it failed otherwise.
    #[error("file could not be read ({0})")]
    Io(io::ErrorKind),
}

/// Something a [`FontSet`] skipped or accepted with a caveat. Its message names the
/// folder or file and the reason, never the file's contents; names are shown as
/// [`EntryName`] escapes them.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FontWarning {
    /// `fonts/` exists but could not be listed, so no font loaded.
    #[error("the fonts folder {problem}")]
    FontsFolder {
        /// Why.
        problem: FolderProblem,
    },
    /// A folder held more than [`MAX_FONT_DIRECTORY_ENTRIES`] entries; those after the
    /// first that many in byte order were not examined.
    #[error(
        "{folder} has more than {MAX_FONT_DIRECTORY_ENTRIES} entries; the last {skipped} in byte order were not examined"
    )]
    TooManyEntries {
        /// The folder.
        folder: Folder,
        /// Entries not examined.
        skipped: usize,
    },
    /// A folder in `fonts/` whose name is not UTF-8.
    #[error("{folder}: folder name is not UTF-8, so it is not a font family")]
    FamilyNotUtf8 {
        /// The folder's name.
        folder: EntryName,
    },
    /// A folder in `fonts/` whose name is not a family name, or is reserved.
    #[error("{folder}: {error}, so it is not a font family")]
    BadFamilyName {
        /// The folder's name.
        folder: EntryName,
        /// The rule it breaks.
        error: FamilyNameError,
    },
    /// A family folder that could not be listed; the family is not declared.
    #[error("{family}: the folder {problem}")]
    FamilyFolder {
        /// The family.
        family: FamilyName,
        /// Why.
        problem: FolderProblem,
    },
    /// A folder with a family name but no `.ttf` or `.otf` file; it is not declared.
    #[error("{family}: no .ttf or .otf file, so the folder is not a font family")]
    NoFaceFiles {
        /// The folder's name.
        family: FamilyName,
    },
    /// Family folders after the first [`MAX_FONT_FAMILIES`] in byte order; none of them
    /// is declared or listed.
    #[error(
        "{skipped} more family folders were not loaded; a session loads at most {MAX_FONT_FAMILIES} families"
    )]
    TooManyFamilies {
        /// Folders not loaded.
        skipped: usize,
    },
    /// Face files after the first [`MAX_FONT_FACES`] in family, then file, byte order;
    /// none of them was opened.
    #[error(
        "{skipped} more face files were not loaded; a session loads at most {MAX_FONT_FACES} faces"
    )]
    TooManyFaces {
        /// Files not opened.
        skipped: usize,
    },
    /// A face file that would take the bytes read past [`super::MAX_FONT_TOTAL_BYTES`];
    /// it was not read, and later, smaller files may still load.
    #[error("{file}: not loaded; a session reads at most {MAX_FONT_TOTAL_MIB} MiB of fonts")]
    TooManyBytes {
        /// The file.
        file: FacePath,
    },
    /// A face file that could not be read.
    #[error("{file}: {problem}")]
    Unreadable {
        /// The file.
        file: FacePath,
        /// Why.
        problem: ReadProblem,
    },
    /// A face file the checks refused.
    #[error("{file}: {error}")]
    Refused {
        /// The file.
        file: FacePath,
        /// The check that failed.
        error: FontError,
    },
    /// A face with the weight and italic flag of an earlier face of its family.
    #[error("{file}: same weight and style as {kept}, which is used instead")]
    Duplicate {
        /// The skipped file.
        file: FacePath,
        /// The earlier file that keeps the slot.
        kept: EntryName,
    },
    /// A variable face, loaded; only its default instance is drawn.
    #[error("{file}: variable font; only its default instance is drawn")]
    Variable {
        /// The file.
        file: FacePath,
    },
    /// A declared family where no face loaded; its text uses the system font.
    #[error("{family}: no face loaded, so its text uses the system font")]
    NoUsableFace {
        /// The family.
        family: FamilyName,
    },
    /// Font scans need confined opens, which exist only on Unix; no font loaded.
    #[error("app fonts are not supported on this platform")]
    UnsupportedPlatform,
}

/// Whether `name` names a face file: a non-empty stem and `.ttf` or `.otf` in any ASCII
/// case.
pub(super) fn is_face_file(name: &[u8]) -> bool {
    name.split_last_chunk::<4>()
        .is_some_and(|(stem, extension)| {
            !stem.is_empty()
                && (extension.eq_ignore_ascii_case(b".ttf")
                    || extension.eq_ignore_ascii_case(b".otf"))
        })
}

/// The family a folder name declares, or the warning that says why it declares none.
pub(super) fn family_of(folder: &[u8]) -> Result<FamilyName, FontWarning> {
    let name = std::str::from_utf8(folder).map_err(|_| FontWarning::FamilyNotUtf8 {
        folder: EntryName::new(folder),
    })?;
    FamilyName::new(name).map_err(|error| FontWarning::BadFamilyName {
        folder: EntryName::new(folder),
        error,
    })
}

/// A face file's name as UTF-8, which opening it needs, or the warning that skips it.
pub(super) fn face_file_name(family: FamilyName, file: &[u8]) -> Result<&str, FontWarning> {
    std::str::from_utf8(file).map_err(|_| FontWarning::Unreadable {
        file: FacePath {
            family,
            file: EntryName::new(file),
        },
        problem: ReadProblem::NameNotUtf8,
    })
}

/// The confined walk itself. `dekto_fs`'s confined opens exist only on Unix.
#[cfg(unix)]
mod scan {
    use std::ffi::OsStr;
    use std::fs::File;
    use std::os::unix::ffi::OsStrExt;

    use dekto_fs::{Access, ConfinedError, OpenRegularError, ReadWithinError};

    use super::super::{MAX_FONT_BYTES, MAX_FONT_TOTAL_BYTES, check, face_name, renamed};
    use super::{
        BTreeMap, BTreeSet, EntryName, FONTS_FOLDER, Face, FacePath, Family, FamilyName, Folder,
        FolderProblem, FontError, FontFamilies, FontSet, FontWarning, MAX_FONT_DIRECTORY_ENTRIES,
        MAX_FONT_FACES, MAX_FONT_FAMILIES, ReadProblem, face_file_name, family_of, io,
        is_face_file,
    };

    /// A folder entry: its name's bytes, and whether it is a folder (never a symlink to
    /// one).
    struct Entry {
        name: Vec<u8>,
        folder: bool,
    }

    /// Where the face files of a family come from.
    enum Source<'paths> {
        /// Listing each family folder.
        Directory,
        /// The listed paths, grouped by family folder and sorted.
        Listed(&'paths BTreeMap<&'paths str, BTreeSet<&'paths str>>),
    }

    pub(super) fn from_directory(root: &File) -> FontSet {
        let mut loader = Loader::default();
        let fonts = match dekto_fs::open_directory_at(root, FONTS_FOLDER) {
            Ok(fonts) => fonts,
            Err(ConfinedError::Missing(_)) => return loader.finish(),
            Err(error) => {
                loader.warn(FontWarning::FontsFolder {
                    problem: folder_problem(error),
                });
                return loader.finish();
            }
        };
        match list(&fonts) {
            Ok(entries) => loader.families(&fonts, entries, &Source::Directory),
            Err(problem) => loader.warn(FontWarning::FontsFolder { problem }),
        }
        loader.finish()
    }

    pub(super) fn from_listed<'path>(
        root: &File,
        paths: impl IntoIterator<Item = &'path str>,
    ) -> FontSet {
        let mut tree: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for path in paths {
            let mut segments = path.split('/');
            if let (Some(FONTS_FOLDER), Some(family), Some(file), None) = (
                segments.next(),
                segments.next(),
                segments.next(),
                segments.next(),
            ) {
                tree.entry(family).or_default().insert(file);
            }
        }
        let mut loader = Loader::default();
        if tree.is_empty() {
            return loader.finish();
        }
        match dekto_fs::open_directory_at(root, FONTS_FOLDER) {
            Ok(fonts) => {
                let entries = tree
                    .keys()
                    .map(|family| Entry {
                        name: family.as_bytes().to_vec(),
                        folder: true,
                    })
                    .collect();
                loader.families(&fonts, entries, &Source::Listed(&tree));
            }
            Err(error) => loader.warn(FontWarning::FontsFolder {
                problem: folder_problem(error),
            }),
        }
        loader.finish()
    }

    /// Every entry of `folder`, unsorted.
    fn list(folder: &File) -> Result<Vec<Entry>, FolderProblem> {
        // `dekto_fs::list` reads the whole listing before the entry cap applies; only the
        // names are held, and sorting all of them is what makes the cap deterministic.
        let entries = dekto_fs::list(folder).map_err(|error| FolderProblem::Io(error.kind()))?;
        Ok(entries
            .into_iter()
            .map(|entry| Entry {
                folder: entry.is_directory(),
                name: entry.name.into_bytes(),
            })
            .collect())
    }

    fn folder_problem(error: ConfinedError) -> FolderProblem {
        match error {
            ConfinedError::Missing(_) => FolderProblem::Missing,
            ConfinedError::Symlink(_) => FolderProblem::Symlink,
            ConfinedError::NotDirectory(_) => FolderProblem::NotFolder,
            ConfinedError::NotAName => FolderProblem::Io(io::ErrorKind::InvalidInput),
            ConfinedError::Duplicate(error) | ConfinedError::Other(error) => {
                FolderProblem::Io(error.kind())
            }
        }
    }

    fn read_problem(error: OpenRegularError) -> ReadProblem {
        match error {
            OpenRegularError::Missing(_) => ReadProblem::Missing,
            OpenRegularError::Symlink(_) => ReadProblem::Symlink,
            OpenRegularError::Directory(_) | OpenRegularError::NotRegularFile => {
                ReadProblem::NotRegularFile
            }
            OpenRegularError::Other(error) | OpenRegularError::Metadata(error) => {
                ReadProblem::Io(error.kind())
            }
        }
    }

    /// The set being built, and the session-wide counts its limits apply to.
    #[derive(Default)]
    struct Loader {
        families: Vec<Family>,
        warnings: Vec<FontWarning>,
        /// Face files reached, at most [`MAX_FONT_FACES`].
        faces_reached: usize,
        /// Bytes read from face files, at most [`MAX_FONT_TOTAL_BYTES`].
        bytes_read: u64,
        faces_over: usize,
        families_over: usize,
    }

    impl Loader {
        fn warn(&mut self, warning: FontWarning) {
            self.warnings.push(warning);
        }

        /// Sorts `entries` by name and keeps the first [`MAX_FONT_DIRECTORY_ENTRIES`].
        fn capped(&mut self, mut entries: Vec<Entry>, folder: Folder) -> Vec<Entry> {
            entries.sort_unstable_by(|left, right| left.name.cmp(&right.name));
            // A folder that changes while it is read could list a name twice; one entry per
            // name keeps the families strictly ordered, which `finish` relies on.
            entries.dedup_by(|later, earlier| later.name == earlier.name);
            if entries.len() > MAX_FONT_DIRECTORY_ENTRIES {
                self.warn(FontWarning::TooManyEntries {
                    folder,
                    skipped: entries.len() - MAX_FONT_DIRECTORY_ENTRIES,
                });
                entries.truncate(MAX_FONT_DIRECTORY_ENTRIES);
            }
            entries
        }

        /// Declares and loads the families among `entries`, the entries of `fonts`.
        fn families(&mut self, fonts: &File, entries: Vec<Entry>, source: &Source<'_>) {
            for entry in self.capped(entries, Folder::Fonts) {
                if !entry.folder {
                    // A plain file here is ignored, but a symlink with a family's name is
                    // most likely a family folder linked in, so say why it is skipped.
                    if let Ok(family) = family_of(&entry.name)
                        && let Err(ConfinedError::Symlink(_)) =
                            dekto_fs::open_directory_at(fonts, OsStr::from_bytes(&entry.name))
                    {
                        self.warn(FontWarning::FamilyFolder {
                            family,
                            problem: FolderProblem::Symlink,
                        });
                    }
                    continue;
                }
                let family = match family_of(&entry.name) {
                    Ok(family) => family,
                    Err(warning) => {
                        self.warn(warning);
                        continue;
                    }
                };
                if self.families.len() == MAX_FONT_FAMILIES {
                    self.families_over += 1;
                    continue;
                }
                let opened = dekto_fs::open_directory_at(fonts, family.as_str())
                    .map_err(folder_problem)
                    .and_then(|folder| {
                        let files = match source {
                            Source::Directory => list(&folder)?,
                            Source::Listed(tree) => tree
                                .get(family.as_str())
                                .into_iter()
                                .flatten()
                                .map(|file| Entry {
                                    name: file.as_bytes().to_vec(),
                                    folder: false,
                                })
                                .collect(),
                        };
                        Ok((folder, files))
                    });
                match opened {
                    Ok((folder, files)) => self.family(family, &folder, files),
                    Err(problem) => self.warn(FontWarning::FamilyFolder { family, problem }),
                }
            }
        }

        /// Declares `family` if `files` holds a face file, and loads its faces.
        fn family(&mut self, family: FamilyName, folder: &File, files: Vec<Entry>) {
            let candidates: Vec<Vec<u8>> = self
                .capped(files, Folder::Family(family))
                .into_iter()
                .filter(|file| !file.folder && is_face_file(&file.name))
                .map(|file| file.name)
                .collect();
            if candidates.is_empty() {
                self.warn(FontWarning::NoFaceFiles { family });
                return;
            }
            let mut faces = Vec::new();
            for file in &candidates {
                if let Some(face) = self.face(family, folder, file, &faces) {
                    faces.push(face);
                }
            }
            if faces.is_empty() {
                self.warn(FontWarning::NoUsableFace { family });
            }
            self.families.push(Family {
                name: family,
                faces,
            });
        }

        /// Loads one face file, or warns why not. `earlier` are the faces of its family
        /// already loaded.
        fn face(
            &mut self,
            family: FamilyName,
            folder: &File,
            file: &[u8],
            earlier: &[Face],
        ) -> Option<Face> {
            if self.faces_reached == MAX_FONT_FACES {
                self.faces_over += 1;
                return None;
            }
            self.faces_reached += 1;
            let name = match face_file_name(family, file) {
                Ok(name) => name,
                Err(warning) => return self.skip(warning),
            };
            let path = FacePath {
                family,
                file: EntryName::new(file),
            };
            let bytes = match self.read(folder, name) {
                Ok(bytes) => bytes,
                Err(skip) => return self.skip(skip.warning(path)),
            };
            let info = match check(&bytes) {
                Ok(info) => info,
                Err(error) => return self.skip(FontWarning::Refused { file: path, error }),
            };
            if let Some(kept) = earlier.iter().find(|face| {
                face.info.weight() == info.weight() && face.info.is_italic() == info.is_italic()
            }) {
                return self.skip(FontWarning::Duplicate {
                    file: path,
                    kept: EntryName::new(kept.file.as_bytes()),
                });
            }
            let face_name = face_name(&bytes);
            let bytes = match renamed(&bytes, &face_name) {
                Ok(bytes) => bytes,
                Err(error) => return self.skip(FontWarning::Refused { file: path, error }),
            };
            if info.is_variable() {
                self.warn(FontWarning::Variable { file: path });
            }
            Some(Face {
                file: name.to_owned(),
                name: face_name,
                info,
                bytes,
            })
        }

        fn skip(&mut self, warning: FontWarning) -> Option<Face> {
            self.warn(warning);
            None
        }

        /// Reads the face file `name` within both the face and the session byte limit,
        /// and counts what it read.
        fn read(&mut self, folder: &File, name: &str) -> Result<Vec<u8>, Skip> {
            let regular = dekto_fs::open_regular_at(folder, name, Access::Read)
                .map_err(|error| Skip::Unreadable(read_problem(error)))?;
            if regular.len > MAX_FONT_BYTES {
                return Err(Skip::TooLarge);
            }
            let remaining = MAX_FONT_TOTAL_BYTES.saturating_sub(self.bytes_read);
            if regular.len > remaining {
                return Err(Skip::OverTotal);
            }
            // The file can grow after its size was read, so the read is bounded too.
            let bytes = dekto_fs::read_within(regular.file, MAX_FONT_BYTES.min(remaining))
                .map_err(|error| match error {
                    ReadWithinError::TooLarge if remaining < MAX_FONT_BYTES => Skip::OverTotal,
                    ReadWithinError::TooLarge => Skip::TooLarge,
                    ReadWithinError::Io(error) => Skip::Unreadable(ReadProblem::Io(error.kind())),
                })?;
            self.bytes_read += bytes.len() as u64;
            debug_assert!(self.bytes_read <= MAX_FONT_TOTAL_BYTES);
            Ok(bytes)
        }

        fn finish(mut self) -> FontSet {
            if self.families_over > 0 {
                self.warn(FontWarning::TooManyFamilies {
                    skipped: self.families_over,
                });
            }
            if self.faces_over > 0 {
                self.warn(FontWarning::TooManyFaces {
                    skipped: self.faces_over,
                });
            }
            let names = self.families.iter().map(Family::name).collect();
            let Ok(declared) = FontFamilies::new(names) else {
                unreachable!(
                    "families are taken from unique folder names in byte order and stop at MAX_FONT_FAMILIES"
                )
            };
            FontSet {
                families: self.families,
                declared,
                warnings: self.warnings,
            }
        }
    }

    /// Why [`Loader::read`] read no face.
    enum Skip {
        Unreadable(ReadProblem),
        TooLarge,
        OverTotal,
    }

    impl Skip {
        fn warning(self, file: FacePath) -> FontWarning {
            match self {
                Self::Unreadable(problem) => FontWarning::Unreadable { file, problem },
                Self::TooLarge => FontWarning::Refused {
                    file,
                    error: FontError::TooLarge,
                },
                Self::OverTotal => FontWarning::TooManyBytes { file },
            }
        }
    }
}
