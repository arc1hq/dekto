//! Names of the font families an app declares in `assets/fonts/<Family>/`, and the
//! declared set of one session.

use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::num::NonZeroU8;

#[cfg(feature = "serde")]
mod wire;

/// Maximum UTF-8 byte length of a declared family name, and of a `font_family` wire string.
pub const MAX_FONT_FAMILY_BYTES: usize = 32;

/// Maximum number of families one session declares.
pub const MAX_FONT_FAMILIES: usize = 32;

/// A family an app declares in `assets/fonts/<Family>/`: an ASCII letter, then up to 31
/// ASCII letters, digits, `-` or `_`. Never `system` or `monospace` in any ASCII case, so
/// a declared family can never stand for a generic one. Compared case-sensitively.
///
/// Stored inline and `Copy`, so a style that names a family copies 33 bytes and never
/// allocates. Ordering, equality and hashing are those of the name's bytes, so a sorted
/// slice of names is in the order a JavaScript string sort gives.
#[derive(Clone, Copy)]
pub struct FamilyName {
    len: NonZeroU8,
    // Bytes past `len` are zero, so no two values hold the same name differently.
    bytes: [u8; MAX_FONT_FAMILY_BYTES],
}

/// Why a string is not a [`FamilyName`]. When several rules fail, the first variant in
/// declaration order is reported. No variant carries the refused string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FamilyNameError {
    /// The name is empty.
    #[error("font family name is empty")]
    Empty,
    /// The name is longer than [`MAX_FONT_FAMILY_BYTES`].
    #[error("font family name is {bytes} UTF-8 bytes, over {MAX_FONT_FAMILY_BYTES}")]
    TooLong {
        /// UTF-8 length of the refused name.
        bytes: usize,
    },
    /// The first byte is not an ASCII letter.
    #[error("font family name must start with an ASCII letter")]
    FirstNotLetter,
    /// A byte after the first is not an ASCII letter, digit, `-` or `_`.
    #[error(
        "font family name has a byte other than an ASCII letter, digit, '-' or '_' at byte {index}"
    )]
    InvalidByte {
        /// Zero-based byte offset of the first refused byte.
        index: usize,
    },
    /// The name is `system` or `monospace` in some ASCII case.
    #[error("font family name is reserved: system and monospace are generic families")]
    Reserved,
}

/// The generic spellings a declared name may not take, in any ASCII case.
const RESERVED: [&str; 2] = ["system", "monospace"];

impl FamilyName {
    /// Checks `name` against the family-name grammar and keeps a copy.
    ///
    /// # Errors
    /// Returns the [`FamilyNameError`] of the first rule `name` breaks: empty, over
    /// [`MAX_FONT_FAMILY_BYTES`] bytes, not starting with an ASCII letter, holding a byte
    /// outside `[A-Za-z0-9_-]`, or reserved.
    pub fn new(name: &str) -> Result<Self, FamilyNameError> {
        let source = name.as_bytes();
        let len = u8::try_from(source.len())
            .ok()
            .filter(|&len| usize::from(len) <= MAX_FONT_FAMILY_BYTES)
            .ok_or(FamilyNameError::TooLong {
                bytes: source.len(),
            })?;
        let len = NonZeroU8::new(len).ok_or(FamilyNameError::Empty)?;
        let mut bytes = [0; MAX_FONT_FAMILY_BYTES];
        for (index, (slot, &byte)) in bytes.iter_mut().zip(source).enumerate() {
            let allowed = if index == 0 {
                byte.is_ascii_alphabetic()
            } else {
                byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
            };
            if !allowed {
                return Err(if index == 0 {
                    FamilyNameError::FirstNotLetter
                } else {
                    FamilyNameError::InvalidByte { index }
                });
            }
            *slot = byte;
        }
        if RESERVED
            .iter()
            .any(|reserved| reserved.eq_ignore_ascii_case(name))
        {
            return Err(FamilyNameError::Reserved);
        }
        Ok(Self { len, bytes })
    }

    /// Returns the name, 1 to [`MAX_FONT_FAMILY_BYTES`] ASCII bytes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match std::str::from_utf8(self.as_bytes()) {
            Ok(name) => name,
            Err(_) => unreachable!("a family name holds only ASCII bytes"),
        }
    }

    fn as_bytes(&self) -> &[u8] {
        let len = usize::from(self.len.get());
        debug_assert!(len <= MAX_FONT_FAMILY_BYTES);
        #[expect(
            clippy::indexing_slicing,
            reason = "`new` keeps `len` within the inline array"
        )]
        &self.bytes[..len]
    }
}

impl PartialEq for FamilyName {
    fn eq(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
    }
}

impl Eq for FamilyName {}

impl Hash for FamilyName {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_bytes().hash(state);
    }
}

impl Ord for FamilyName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_bytes().cmp(other.as_bytes())
    }
}

impl PartialOrd for FamilyName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Debug for FamilyName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("FamilyName")
            .field(&self.as_str())
            .finish()
    }
}

impl fmt::Display for FamilyName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The families one session declares: sorted by bytes, without duplicates, at most
/// [`MAX_FONT_FAMILIES`]. The default is the empty set.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FontFamilies(Box<[FamilyName]>);

/// Why a list of names is not a [`FontFamilies`]. The count is checked before the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FontFamiliesError {
    /// The list holds more than [`MAX_FONT_FAMILIES`] names.
    #[error("{count} font families, over {MAX_FONT_FAMILIES}")]
    TooMany {
        /// Number of names in the refused list.
        count: usize,
    },
    /// A name appears twice; the first repeat is reported.
    #[error("font family {name} is declared twice")]
    Duplicate {
        /// The repeated name.
        name: FamilyName,
    },
    /// A name sorts before the one ahead of it; the first such pair is reported.
    #[error("font family {next} is listed after {previous}, out of byte order")]
    Unsorted {
        /// The earlier name in the list.
        previous: FamilyName,
        /// The later name, which sorts before `previous`.
        next: FamilyName,
    },
}

impl FontFamilies {
    /// Accepts `names` only if they are already sorted by bytes, unique and at most
    /// [`MAX_FONT_FAMILIES`]; it never reorders or drops a name.
    ///
    /// # Errors
    /// Returns `TooMany` over the cap, otherwise `Duplicate` or `Unsorted` for the first
    /// adjacent pair out of strict byte order.
    pub fn new(names: Vec<FamilyName>) -> Result<Self, FontFamiliesError> {
        if names.len() > MAX_FONT_FAMILIES {
            return Err(FontFamiliesError::TooMany { count: names.len() });
        }
        for (&previous, &next) in names.iter().zip(names.iter().skip(1)) {
            match previous.cmp(&next) {
                Ordering::Less => {}
                Ordering::Equal => return Err(FontFamiliesError::Duplicate { name: next }),
                Ordering::Greater => return Err(FontFamiliesError::Unsorted { previous, next }),
            }
        }
        Ok(Self(names.into_boxed_slice()))
    }

    /// Whether the session declares `name`, compared exactly; a binary search.
    #[must_use]
    pub fn contains(&self, name: FamilyName) -> bool {
        self.0.binary_search(&name).is_ok()
    }

    /// The declared names, in byte order.
    #[must_use]
    pub fn as_slice(&self) -> &[FamilyName] {
        &self.0
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod wire_tests;
