//! The face checks, in FONTS-1's order. The table directory walk is Dekto's own: ttf-parser
//! skips an optional table whose record points outside the file, but CoreText would still
//! read the directory, so every record is checked here first.

use std::collections::HashSet;

use ttf_parser::name::{Name, Names};
use ttf_parser::{Face, PlatformId, Style, name_id};

use super::{FaceInfo, FontError, MAX_FONT_BYTES, MAX_FONT_NAME_BYTES, NameKind, RequiredTable};

/// Bytes before the first table record: sfnt version, table count, and three search fields.
const DIRECTORY_HEADER_BYTES: usize = 12;
/// Bytes per table record: tag, checksum, offset, length.
const TABLE_RECORD_BYTES: usize = 16;
/// The tables the rename touches.
pub(super) const HEAD: [u8; 4] = *b"head";
pub(super) const NAME: [u8; 4] = *b"name";
/// `head` is 54 bytes in every version; `checkSumAdjustment` is at 8 and `macStyle` at 44.
pub(super) const HEAD_BYTES: u32 = 54;
const MAC_STYLE_OFFSET: usize = 44;
const MAC_STYLE_ITALIC: u16 = 1 << 1;

/// Colour, bitmap and SVG glyph tables: they put CoreText's image decoders and colour paint
/// graphs on app bytes, and v1 is text fonts only.
const BANNED_TABLES: [&str; 11] = [
    "SVG ", "sbix", "CBDT", "CBLC", "EBDT", "EBLC", "EBSC", "bdat", "bloc", "COLR", "CPAL",
];

/// Windows platform encodings that hold big-endian UTF-16: Unicode BMP and full repertoire.
const WINDOWS_UNICODE_ENCODINGS: [u16; 2] = [1, 10];
const WINDOWS_ENGLISH_US: u16 = 0x0409;
const MAC_ROMAN_ENCODING: u16 = 0;
const MAC_ENGLISH: u16 = 0;

/// One table record whose table lies wholly inside the file, after the directory.
#[derive(Debug, Clone, Copy)]
pub(super) struct TableRecord {
    pub(super) tag: [u8; 4],
    /// Byte offset of this record in the file.
    pub(super) position: usize,
    pub(super) offset: u32,
    pub(super) length: u32,
}

/// A face's table directory with every record checked against the file's bytes: the
/// directory fits, each table starts after it and ends inside the file, and no tag repeats.
pub(super) struct TableDirectory {
    records: Vec<TableRecord>,
}

impl TableDirectory {
    /// Checks size, magic and every table record.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, FontError> {
        if bytes.len() as u64 > MAX_FONT_BYTES {
            return Err(FontError::TooLarge);
        }
        match bytes.first_chunk::<4>() {
            Some([0x00, 0x01, 0x00, 0x00] | b"OTTO") => {}
            Some(b"wOFF" | b"wOF2") => return Err(FontError::Woff),
            Some(b"ttcf") => return Err(FontError::Collection),
            _ => return Err(FontError::NotSingleFont),
        }
        let count = read_u16(bytes, 4).ok_or(FontError::TableDirectory)?;
        let directory_end = DIRECTORY_HEADER_BYTES + usize::from(count) * TABLE_RECORD_BYTES;
        if directory_end > bytes.len() {
            return Err(FontError::TableDirectory);
        }
        let mut records = Vec::with_capacity(usize::from(count));
        let mut tags = HashSet::with_capacity(usize::from(count));
        for index in 0..usize::from(count) {
            let position = DIRECTORY_HEADER_BYTES + index * TABLE_RECORD_BYTES;
            let record = read_record(bytes, position).ok_or(FontError::TableDirectory)?;
            let start = usize::try_from(record.offset).map_err(|_| FontError::TableDirectory)?;
            let length = usize::try_from(record.length).map_err(|_| FontError::TableDirectory)?;
            let inside = start
                .checked_add(length)
                .is_some_and(|end| end <= bytes.len());
            if start < directory_end || !inside || !tags.insert(record.tag) {
                return Err(FontError::TableDirectory);
            }
            records.push(record);
        }
        Ok(Self { records })
    }

    pub(super) fn find(&self, tag: [u8; 4]) -> Option<TableRecord> {
        self.records
            .iter()
            .copied()
            .find(|record| record.tag == tag)
    }

    fn banned(&self) -> Option<&'static str> {
        BANNED_TABLES.into_iter().find(|banned| {
            self.records
                .iter()
                .any(|record| record.tag == banned.as_bytes())
        })
    }
}

pub(super) fn check(bytes: &[u8]) -> Result<FaceInfo, FontError> {
    let directory = TableDirectory::parse(bytes)?;
    if let Some(table) = directory.banned() {
        return Err(FontError::ColorOrBitmapGlyphs { table });
    }
    // `maxp` parses only with a nonzero glyph count, so a face that parses has glyphs.
    let face = Face::parse(bytes, 0).map_err(|_| FontError::Malformed)?;
    let tables = face.tables();
    if tables.cmap.is_none() {
        return Err(FontError::MissingTable {
            table: RequiredTable::Cmap,
        });
    }
    let name_table = tables.name.ok_or(FontError::MissingTable {
        table: RequiredTable::Name,
    })?;
    let os2 = tables.os2.ok_or(FontError::MissingTable {
        table: RequiredTable::Os2,
    })?;

    let FaceNames {
        family,
        postscript_name,
    } = read_names(name_table.names)?;

    let has_m = face
        .glyph_index('m')
        .is_some_and(|glyph| glyph.0 != 0 && glyph.0 < face.number_of_glyphs());
    if !has_m {
        return Err(FontError::NoGlyphForM);
    }

    let weight = os2.weight().to_number();
    if !(1..=1000).contains(&weight) {
        return Err(FontError::WeightClass);
    }
    let italic = os2.style() != Style::Normal || mac_style_italic(bytes, &directory);
    Ok(FaceInfo {
        family,
        postscript_name,
        weight,
        italic,
        variable: directory.find(*b"fvar").is_some(),
    })
}

/// `head.macStyle` bit 1. ttf-parser has parsed `head` by now, which needs all 54 bytes.
fn mac_style_italic(bytes: &[u8], directory: &TableDirectory) -> bool {
    let style = directory.find(HEAD).and_then(|head| {
        let start = usize::try_from(head.offset).ok()?;
        read_u16(bytes, start.checked_add(MAC_STYLE_OFFSET)?)
    });
    match style {
        Some(style) => style & MAC_STYLE_ITALIC != 0,
        None => unreachable!("ttf-parser parsed a head table, which is 54 bytes, in bounds"),
    }
}

/// The family name (ID 16 when the face has a usable record for it, else ID 1) and the
/// PostScript name (ID 6).
fn read_names(names: Names<'_>) -> Result<FaceNames, FontError> {
    let family = chosen_record(names, name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| chosen_record(names, name_id::FAMILY));
    Ok(FaceNames {
        family: decode_name(family, NameKind::Family)?,
        postscript_name: decode_name(
            chosen_record(names, name_id::POST_SCRIPT_NAME),
            NameKind::PostScript,
        )?,
    })
}

struct FaceNames {
    family: String,
    postscript_name: String,
}

/// The record to read for one name ID: Windows Unicode in US English, then Windows Unicode
/// in any language, then Mac Roman in English. Other platforms and encodings are ignored.
fn chosen_record(names: Names<'_>, id: u16) -> Option<Name<'_>> {
    let candidates = || names.into_iter().filter(|name| name.name_id == id);
    let is_windows_unicode = |name: &Name<'_>| {
        name.platform_id == PlatformId::Windows
            && WINDOWS_UNICODE_ENCODINGS.contains(&name.encoding_id)
    };
    candidates()
        .find(|name| is_windows_unicode(name) && name.language_id == WINDOWS_ENGLISH_US)
        .or_else(|| candidates().find(is_windows_unicode))
        .or_else(|| {
            candidates().find(|name| {
                name.platform_id == PlatformId::Macintosh
                    && name.encoding_id == MAC_ROMAN_ENCODING
                    && name.language_id == MAC_ENGLISH
            })
        })
}

/// The chosen record must exist, decode, be non-empty, hold no control character (names
/// reach warning lines) and fit [`MAX_FONT_NAME_BYTES`].
fn decode_name(record: Option<Name<'_>>, kind: NameKind) -> Result<String, FontError> {
    let text = record
        .and_then(|record| {
            if record.platform_id == PlatformId::Windows {
                decode_utf16_be(record.name)
            } else {
                Some(decode_mac_roman(record.name))
            }
        })
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        .ok_or(FontError::MissingName { name: kind })?;
    if text.len() > MAX_FONT_NAME_BYTES {
        return Err(FontError::NameTooLong { name: kind });
    }
    Ok(text)
}

/// Strict big-endian UTF-16: an odd length or an unpaired surrogate is not a name.
fn decode_utf16_be(raw: &[u8]) -> Option<String> {
    let (units, rest) = raw.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(units.iter().map(|unit| u16::from_be_bytes(*unit)))
        .collect::<Result<String, _>>()
        .ok()
}

/// Mac OS Roman maps every byte, so this never fails.
fn decode_mac_roman(raw: &[u8]) -> String {
    raw.iter()
        .map(|&byte| {
            if byte.is_ascii() {
                char::from(byte)
            } else {
                mac_roman_high(byte)
            }
        })
        .collect()
}

/// Mac OS Roman bytes 0x80 to 0xFF (0xDB is the euro sign, as since Mac OS 8.5).
const MAC_ROMAN_HIGH: [char; 128] = [
    'Ä', 'Å', 'Ç', 'É', 'Ñ', 'Ö', 'Ü', 'á', 'à', 'â', 'ä', 'ã', 'å', 'ç', 'é', 'è', //
    'ê', 'ë', 'í', 'ì', 'î', 'ï', 'ñ', 'ó', 'ò', 'ô', 'ö', 'õ', 'ú', 'ù', 'û', 'ü', //
    '†', '°', '¢', '£', '§', '•', '¶', 'ß', '®', '©', '™', '´', '¨', '≠', 'Æ', 'Ø', //
    '∞', '±', '≤', '≥', '¥', 'µ', '∂', '∑', '∏', 'π', '∫', 'ª', 'º', 'Ω', 'æ', 'ø', //
    '¿', '¡', '¬', '√', 'ƒ', '≈', '∆', '«', '»', '…', '\u{a0}', 'À', 'Ã', 'Õ', 'Œ', 'œ', //
    '–', '—', '“', '”', '‘', '’', '÷', '◊', 'ÿ', 'Ÿ', '⁄', '€', '‹', '›', 'ﬁ', 'ﬂ', //
    '‡', '·', '‚', '„', '‰', 'Â', 'Ê', 'Á', 'Ë', 'È', 'Í', 'Î', 'Ï', 'Ì', 'Ó', 'Ô', //
    '\u{f8ff}', 'Ò', 'Ú', 'Û', 'Ù', 'ı', 'ˆ', '˜', '¯', '˘', '˙', '˚', '¸', '˝', '˛', 'ˇ', //
];

#[expect(
    clippy::indexing_slicing,
    reason = "byte & 0x7F is below 128, the table's length"
)]
fn mac_roman_high(byte: u8) -> char {
    MAC_ROMAN_HIGH[usize::from(byte & 0x7f)]
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let end = at.checked_add(2)?;
    let raw = bytes.get(at..end)?.first_chunk::<2>()?;
    Some(u16::from_be_bytes(*raw))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let raw = bytes.get(at..end)?.first_chunk::<4>()?;
    Some(u32::from_be_bytes(*raw))
}

fn read_record(bytes: &[u8], position: usize) -> Option<TableRecord> {
    let tag = read_u32(bytes, position)?.to_be_bytes();
    Some(TableRecord {
        tag,
        position,
        offset: read_u32(bytes, position.checked_add(8)?)?,
        length: read_u32(bytes, position.checked_add(12)?)?,
    })
}
