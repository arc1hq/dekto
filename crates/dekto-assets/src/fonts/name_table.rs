//! The in-memory rename (FONTS-1): append a new `name` table, point the directory's `name`
//! record at it, and recompute `head.checkSumAdjustment`. The layout is the one the cf-d
//! probe measured CoreText reading unchanged weight, italic and variation axes from.

use super::check::{HEAD, HEAD_BYTES, NAME, TableDirectory};
use super::{FaceName, FontError, RequiredTable};

/// Name IDs in the new table, ascending as the format requires, with their values.
const RECORDS: [(u16, NameValue); 6] = [
    (1, NameValue::Face),
    (2, NameValue::Regular),
    (4, NameValue::Face),
    (6, NameValue::Face),
    (16, NameValue::Face),
    (17, NameValue::Regular),
];

#[derive(Clone, Copy)]
enum NameValue {
    Face,
    Regular,
}

const WINDOWS_PLATFORM: u16 = 3;
const UNICODE_BMP_ENCODING: u16 = 1;
const ENGLISH_US: u16 = 0x0409;
/// Format 0 header: format, count, string storage offset.
const NAME_HEADER_BYTES: usize = 6;
const NAME_RECORD_BYTES: usize = 12;
/// The OpenType whole-font checksum target.
const CHECKSUM_MAGIC: u32 = 0xB1B0_AFBA;
const CHECKSUM_ADJUSTMENT_OFFSET: usize = 8;

pub(super) fn renamed(bytes: &[u8], name: &FaceName) -> Result<Vec<u8>, FontError> {
    let directory = TableDirectory::parse(bytes)?;
    let name_record = directory.find(NAME).ok_or(FontError::MissingTable {
        table: RequiredTable::Name,
    })?;
    let head = directory
        .find(HEAD)
        .filter(|head| head.length >= HEAD_BYTES)
        .ok_or(FontError::Malformed)?;
    let adjustment_at = usize::try_from(head.offset).map_err(|_| FontError::Malformed)?
        + CHECKSUM_ADJUSTMENT_OFFSET;

    let table = name_table(name);
    let mut output = Vec::with_capacity(bytes.len() + 3 + table.len() + 3);
    output.extend_from_slice(bytes);
    pad_to_four(&mut output);
    let table_offset = u32::try_from(output.len()).map_err(|_| FontError::TooLarge)?;
    let table_length = u32::try_from(table.len()).map_err(|_| FontError::TooLarge)?;
    output.extend_from_slice(&table);
    pad_to_four(&mut output);

    put_u32(&mut output, name_record.position + 4, checksum(&table));
    put_u32(&mut output, name_record.position + 8, table_offset);
    put_u32(&mut output, name_record.position + 12, table_length);
    put_u32(&mut output, adjustment_at, 0);
    let adjustment = CHECKSUM_MAGIC.wrapping_sub(checksum(&output));
    put_u32(&mut output, adjustment_at, adjustment);
    debug_assert!(TableDirectory::parse(&output).is_ok());
    Ok(output)
}

/// Writes at a position [`TableDirectory::parse`] checked against the input bytes, which are
/// the output's prefix: a table record, or `checkSumAdjustment` inside a `head` of at least
/// 54 bytes.
fn put_u32(output: &mut [u8], at: usize, value: u32) {
    match at.checked_add(4).and_then(|end| output.get_mut(at..end)) {
        Some(slot) => slot.copy_from_slice(&value.to_be_bytes()),
        None => unreachable!("a checked table record or head field lies inside the input"),
    }
}

/// A format 0 `name` table holding only the face name and `Regular`, in big-endian UTF-16.
fn name_table(name: &FaceName) -> Vec<u8> {
    let face: Vec<u8> = utf16_be(name.as_str());
    let regular: Vec<u8> = utf16_be("Regular");
    let storage = NAME_HEADER_BYTES + RECORDS.len() * NAME_RECORD_BYTES;
    let mut header = Vec::with_capacity(storage);
    let mut strings = Vec::new();
    push_u16(&mut header, 0);
    push_u16(&mut header, short(RECORDS.len()));
    push_u16(&mut header, short(storage));
    for (id, value) in RECORDS {
        let text = match value {
            NameValue::Face => &face,
            NameValue::Regular => &regular,
        };
        for field in [
            WINDOWS_PLATFORM,
            UNICODE_BMP_ENCODING,
            ENGLISH_US,
            id,
            short(text.len()),
            short(strings.len()),
        ] {
            push_u16(&mut header, field);
        }
        strings.extend_from_slice(text);
    }
    header.extend_from_slice(&strings);
    header
}

/// The face name is 30 ASCII bytes and the table a few hundred, so every length fits.
#[expect(
    clippy::cast_possible_truncation,
    reason = "name table lengths are under 400 bytes: six records of at most 60 bytes"
)]
fn short(length: usize) -> u16 {
    debug_assert!(u16::try_from(length).is_ok());
    length as u16
}

fn utf16_be(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

fn push_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_be_bytes());
}

fn pad_to_four(output: &mut Vec<u8>) {
    output.resize(output.len().next_multiple_of(4), 0);
}

/// The OpenType table checksum: the wrapping sum of big-endian u32 words, zero-padded.
pub(super) fn checksum(bytes: &[u8]) -> u32 {
    let (words, rest) = bytes.as_chunks::<4>();
    let mut tail = [0; 4];
    for (slot, byte) in tail.iter_mut().zip(rest) {
        *slot = *byte;
    }
    words
        .iter()
        .chain(std::iter::once(&tail))
        .fold(0u32, |sum, word| {
            sum.wrapping_add(u32::from_be_bytes(*word))
        })
}
