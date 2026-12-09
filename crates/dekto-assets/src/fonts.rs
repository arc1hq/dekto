//! App font faces: Dekto's own checks before any platform text system sees the bytes, and
//! an in-memory rename so a face is known only by a name derived from its content (FONTS-1).
//!
//! Accepted: one TrueType-outline (`00 01 00 00`) or CFF (`OTTO`) face per file, static or
//! variable (a variable face is drawn at its default instance). Refused: collections, WOFF,
//! legacy Apple formats, and faces with colour, bitmap or SVG glyph tables.
//!
//! These checks narrow what reaches CoreText; they do not make CoreText safe on a hostile
//! face (FONTS-1 states that residual risk). Call on a loading thread: [`check()`] and
//! [`renamed()`] are linear in the face's size, and [`face_name()`] hashes every byte.

mod check;
mod name_table;
mod set;

pub use set::{
    EntryName, Face, FacePath, Family, Folder, FolderProblem, FontSet, FontWarning, ReadProblem,
};

use std::fmt;

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Maximum size of one face file; equals [`crate::MAX_ENCODED_BYTES`] and so the update
/// package asset cap.
pub const MAX_FONT_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum UTF-8 size of a face's own family or PostScript name as read, so warnings that
/// quote it stay short.
pub const MAX_FONT_NAME_BYTES: usize = 256;
/// Maximum number of face files one session loads, across all its families.
pub const MAX_FONT_FACES: usize = 64;
/// Maximum total size of the face files one session reads.
pub const MAX_FONT_TOTAL_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum entries a font scan examines in one folder, `fonts/` or a family folder: the
/// first that many in byte order. Equals `dekto_updates::MAX_FILES`, the most files an
/// update package lists.
pub const MAX_FONT_DIRECTORY_ENTRIES: usize = 4096;

/// Every face name starts with this prefix, which no system or fallback font uses.
const FACE_NAME_PREFIX: &str = "DektoFace-";
/// Lowercase hex digits of SHA-256 in a face name: 80 bits.
const FACE_NAME_HEX_DIGITS: usize = 20;

/// What Dekto read from a face that passed [`check()`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceInfo {
    family: String,
    postscript_name: String,
    weight: u16,
    italic: bool,
    variable: bool,
}

impl FaceInfo {
    /// The face's own family name (name ID 16, else 1): non-empty, at most
    /// [`MAX_FONT_NAME_BYTES`], with no control characters. For warnings only; it never names
    /// the face to a text system.
    #[must_use]
    pub fn family(&self) -> &str {
        &self.family
    }

    /// The face's own PostScript name (name ID 6), bounded like [`Self::family`]. For warnings
    /// only.
    #[must_use]
    pub fn postscript_name(&self) -> &str {
        &self.postscript_name
    }

    /// OS/2 `usWeightClass`, from 1 to 1000. A variable face reports its default instance's.
    #[must_use]
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// True when OS/2 `fsSelection` marks the face ITALIC, or OBLIQUE in OS/2 version 4 and
    /// later, or `head.macStyle` marks it italic.
    #[must_use]
    pub fn is_italic(&self) -> bool {
        self.italic
    }

    /// True when the face has an `fvar` table; only its default instance is drawn.
    #[must_use]
    pub fn is_variable(&self) -> bool {
        self.variable
    }
}

/// A face's name for a text system: `DektoFace-` and the first 20 lowercase hex digits of
/// SHA-256 over the face's original bytes. Always 30 ASCII bytes; equal bytes give equal
/// names. Only [`face_name()`] makes one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceName(String);

impl FaceName {
    /// The name, `DektoFace-` followed by 20 lowercase hex digits.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FaceName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A table a face must have, and have in a form the parser accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredTable {
    /// The character to glyph map.
    Cmap,
    /// The naming table.
    Name,
    /// The OS/2 and Windows metrics table, which holds the weight and italic flags.
    Os2,
}

impl fmt::Display for RequiredTable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Cmap => "cmap",
            Self::Name => "name",
            Self::Os2 => "OS/2",
        })
    }
}

/// Which of a face's own names a [`FontError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// Name ID 16, else 1.
    Family,
    /// Name ID 6.
    PostScript,
}

impl fmt::Display for NameKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Family => "family",
            Self::PostScript => "PostScript",
        })
    }
}

/// Why a face was refused. The message names the check that failed, never the file's bytes
/// or its internal names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FontError {
    /// The face is over [`MAX_FONT_BYTES`].
    #[error("font exceeds the byte limit")]
    TooLarge,
    /// WOFF and WOFF2 need decompression Dekto does not do.
    #[error("WOFF fonts are not supported; convert the font to .ttf or .otf")]
    Woff,
    /// A `.ttc` or `.otc` collection holds several faces.
    #[error("font collections are not supported; use one .ttf or .otf file per face")]
    Collection,
    /// The first four bytes are not `00 01 00 00` or `OTTO`.
    #[error("not a single TrueType or OpenType font")]
    NotSingleFont,
    /// The table directory is truncated, or a table lies outside the file or over the
    /// directory, or two tables share a tag.
    #[error("font table directory is malformed")]
    TableDirectory,
    /// The parser refused the face: `head`, `hhea` or `maxp` is missing or malformed, or
    /// `maxp` counts no glyphs.
    #[error("font is malformed")]
    Malformed,
    /// A required table is missing or did not parse.
    #[error("font has no usable {table} table")]
    MissingTable {
        /// The table.
        table: RequiredTable,
    },
    /// The face has a colour, bitmap or SVG glyph table.
    #[error(
        "font has colour, bitmap or SVG glyphs (its {table} table); only text fonts are supported"
    )]
    ColorOrBitmapGlyphs {
        /// The table's tag, from Dekto's own list.
        table: &'static str,
    },
    /// The name is missing, empty, not Windows Unicode or Mac Roman, not decodable, or holds
    /// a control character.
    #[error("font has no readable {name} name")]
    MissingName {
        /// Which name.
        name: NameKind,
    },
    /// The name is over [`MAX_FONT_NAME_BYTES`] once decoded.
    #[error("font's {name} name exceeds the name limit")]
    NameTooLong {
        /// Which name.
        name: NameKind,
    },
    /// No glyph for `m`; GPUI would otherwise drop the face silently.
    #[error("font has no glyph for 'm'")]
    NoGlyphForM,
    /// OS/2 `usWeightClass` is outside 1 to 1000.
    #[error("font weight class is not between 1 and 1000")]
    WeightClass,
}

/// Checks one face file, in order: size, magic, table directory, banned tables, the parser,
/// required tables, names, a glyph for `m`, weight. Nothing here retains the bytes.
///
/// # Errors
/// Returns the first check that fails.
pub fn check(bytes: &[u8]) -> Result<FaceInfo, FontError> {
    check::check(bytes)
}

/// The face name for these bytes. Hashes every byte (about 1.8 ms per MiB).
#[must_use]
pub fn face_name(bytes: &[u8]) -> FaceName {
    let digest = Sha256::digest(bytes);
    let mut name = String::with_capacity(FACE_NAME_PREFIX.len() + FACE_NAME_HEX_DIGITS);
    name.push_str(FACE_NAME_PREFIX);
    for byte in digest.iter().take(FACE_NAME_HEX_DIGITS / 2) {
        name.push(hex_digit(byte >> 4));
        name.push(hex_digit(byte & 0x0f));
    }
    FaceName(name)
}

/// A lowercase hex digit for a nibble (0 to 15).
fn hex_digit(nibble: u8) -> char {
    debug_assert!(nibble < 16);
    char::from(if nibble < 10 {
        b'0' + nibble
    } else {
        b'a' + nibble - 10
    })
}

/// A copy of the face whose `name` table says only `name`: name IDs 1, 4, 6 and 16 are the
/// face name, 2 and 17 are `Regular`, all as Windows Unicode BMP, US English records. Every
/// other table is byte-identical; the old `name` bytes stay as unreferenced padding, and
/// `head.checkSumAdjustment` is recomputed. The copy is under 400 bytes longer than `bytes`,
/// so it may exceed [`MAX_FONT_BYTES`], which limits the file the app ships.
///
/// # Errors
/// Returns the size, magic or table directory error [`check()`] would, or a missing `name` or
/// malformed `head` table. Bytes that pass [`check()`] never fail.
pub fn renamed(bytes: &[u8], name: &FaceName) -> Result<Vec<u8>, FontError> {
    name_table::renamed(bytes, name)
}

#[cfg(test)]
mod set_tests;
#[cfg(test)]
mod test_font;
#[cfg(test)]
mod tests;
