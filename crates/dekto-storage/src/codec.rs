//! The store file's bytes: a header, then checksummed frames, each one writer turn's
//! changes. [`encode_frame`] writes a frame and [`replay`] reads a whole file back into a
//! map, strictly, stopping at the first frame it cannot prove whole and valid.
//!
//! Layout, all integers little-endian:
//!
//! - header: the 8 bytes `DEKTOKV\n`, then the `u32` [`FORMAT`];
//! - frame: `u32` payload length, `u32` CRC32 (IEEE) of the payload, the payload;
//! - payload: `u8` flags (bit 0: clear every key first; the other bits are 0), `u32` entry
//!   count, then per entry a `u8` kind (0 remove, 1 set), `u32` key length and the key's
//!   UTF-8 bytes, and for a set a `u32` value length and the value's UTF-8 bytes.
//!
//! Keys and values are JavaScript strings. A well-formed UTF-16 string round-trips exactly
//! through UTF-8, so the file stores UTF-8 and the JS side refuses lone surrogates before
//! anything reaches this crate. NUL, the empty string and every other code point are stored
//! as they are.

mod crc;

use std::collections::BTreeMap;
use std::mem;

use thiserror::Error;

use crate::error::StorageError;
use crate::limits::{FORMAT, MAX_FILE_BYTES, MAX_KEY_BYTES, Usage};

const MAGIC: [u8; 8] = *b"DEKTOKV\n";

/// Length of the file header: the magic bytes and the format.
pub const HEADER_BYTES: usize = 12;

/// The header every store file starts with: `DEKTOKV\n` and [`FORMAT`].
pub const HEADER: [u8; HEADER_BYTES] = {
    let [m0, m1, m2, m3, m4, m5, m6, m7] = MAGIC;
    let [f0, f1, f2, f3] = FORMAT.to_le_bytes();
    [m0, m1, m2, m3, m4, m5, m6, m7, f0, f1, f2, f3]
};

/// Length of a frame's own header: the payload length and the payload's CRC32.
const FRAME_HEADER_BYTES: usize = 8;

/// Longest payload [`encode_frame`] writes: the most that fits in a [`MAX_FILE_BYTES`] file
/// after the file and frame headers, so [`replay`] can always read a frame it wrote.
pub const MAX_PAYLOAD_BYTES: usize = MAX_FILE_BYTES - HEADER_BYTES - FRAME_HEADER_BYTES;

const FLAG_CLEAR: u8 = 1;
const KIND_REMOVE: u8 = 0;
const KIND_SET: u8 = 1;

/// The live entries of a store, in code point order of their keys.
pub type Map = BTreeMap<Box<str>, Box<str>>;

/// One change of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change<'a> {
    /// Sets `key` to `value`, replacing any value it had.
    Set {
        /// The key, at most [`MAX_KEY_BYTES`] bytes.
        key: &'a str,
        /// The new value.
        value: &'a str,
    },
    /// Removes `key`; nothing happens if it has no value.
    Remove {
        /// The key, at most [`MAX_KEY_BYTES`] bytes.
        key: &'a str,
    },
}

/// Why [`encode_frame`] wrote nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EncodeError {
    /// A change's key is longer than [`MAX_KEY_BYTES`].
    #[error("a key of {bytes} bytes is longer than {MAX_KEY_BYTES} bytes")]
    KeyTooLarge {
        /// The key's length in UTF-8 bytes.
        bytes: usize,
    },
    /// The payload would be longer than [`MAX_PAYLOAD_BYTES`].
    #[error("a frame payload of more than {MAX_PAYLOAD_BYTES} bytes")]
    FrameTooLarge,
}

/// Appends one frame holding `changes`, in order, to `out`. With `clear`, replaying the
/// frame removes every key before it applies the changes.
///
/// Every frame this writes, [`replay`] decodes back to the same `clear` and changes. A
/// frame applies as a whole: [`replay`] never applies part of one.
///
/// # Errors
///
/// [`EncodeError::KeyTooLarge`] or [`EncodeError::FrameTooLarge`]; `out` is then as it was.
pub fn encode_frame<'a>(
    out: &mut Vec<u8>,
    clear: bool,
    changes: impl IntoIterator<Item = Change<'a>>,
) -> Result<(), EncodeError> {
    let start = out.len();
    let result = write_frame(out, start, clear, changes);
    if result.is_err() {
        out.truncate(start);
    }
    result
}

fn write_frame<'a>(
    out: &mut Vec<u8>,
    start: usize,
    clear: bool,
    changes: impl IntoIterator<Item = Change<'a>>,
) -> Result<(), EncodeError> {
    let payload_start = start + FRAME_HEADER_BYTES;
    out.resize(payload_start, 0);
    out.push(if clear { FLAG_CLEAR } else { 0 });
    let count_at = out.len();
    out.extend_from_slice(&[0; 4]);
    let mut count: u32 = 0;
    for change in changes {
        let (kind, key, value) = match change {
            Change::Set { key, value } => (KIND_SET, key, Some(value)),
            Change::Remove { key } => (KIND_REMOVE, key, None),
        };
        if key.len() > MAX_KEY_BYTES {
            return Err(EncodeError::KeyTooLarge { bytes: key.len() });
        }
        out.push(kind);
        write_string(out, payload_start, key)?;
        if let Some(value) = value {
            write_string(out, payload_start, value)?;
        }
        // Each entry takes at least 5 payload bytes and the payload is bounded far below
        // 5 × u32::MAX, so the count cannot overflow before the length check refuses.
        count = count.checked_add(1).ok_or(EncodeError::FrameTooLarge)?;
    }
    put_u32(out, count_at, count);
    let length =
        u32::try_from(out.len() - payload_start).map_err(|_| EncodeError::FrameTooLarge)?;
    let (_, payload) = out.split_at(payload_start);
    let checksum = crc::crc32(payload);
    put_u32(out, start, length);
    put_u32(out, start + 4, checksum);
    Ok(())
}

/// Appends a `u32` length and `text`, refusing a payload that would pass
/// [`MAX_PAYLOAD_BYTES`].
fn write_string(out: &mut Vec<u8>, payload_start: usize, text: &str) -> Result<(), EncodeError> {
    let room = MAX_PAYLOAD_BYTES.checked_sub(out.len() - payload_start + 4);
    if room.is_none_or(|room| text.len() > room) {
        return Err(EncodeError::FrameTooLarge);
    }
    let length = u32::try_from(text.len()).map_err(|_| EncodeError::FrameTooLarge)?;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    Ok(())
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    if let Some(slot) = out.get_mut(at..at + 4) {
        slot.copy_from_slice(&value.to_le_bytes());
    } else {
        unreachable!("the encoder reserved four bytes at every offset it fills");
    }
}

/// What [`replay`] read from a store file.
#[derive(Debug, PartialEq, Eq)]
pub enum Replay {
    /// The header names a format above [`FORMAT`]: a newer Dekto wrote the file. Nothing
    /// after the header was read, so the file must be left as it is.
    Newer {
        /// The format the header names.
        format: u32,
    },
    /// The file is in this crate's format, or not a store file at all.
    Read(Replayed),
}

/// A store file replayed up to its first frame that is not whole and valid.
#[derive(Debug, PartialEq, Eq)]
pub struct Replayed {
    /// The entries after every frame of the valid prefix, applied in file order.
    pub map: Map,
    /// What `map` is charged; always within the store limits.
    pub usage: Usage,
    /// Length of the valid prefix: the header and every whole, valid frame after it, or 0
    /// when the header itself is not whole and valid.
    pub valid_bytes: usize,
    /// What follows the valid prefix.
    pub ending: Ending,
}

/// What follows the valid prefix of a replayed store file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Nothing: the whole file is valid.
    Clean,
    /// A write a crash or power loss interrupted: the first bad frame reaches or passes the
    /// end of the file, or everything from it to the end is zero bytes, or the file is a
    /// prefix of [`HEADER`].
    Unfinished,
    /// Bytes this crate would not have written, or a checksum failure with more bytes after
    /// the frame: a disk fault or another program.
    Damaged(Damage),
}

/// What is wrong with the bytes after a damaged file's valid prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Damage {
    /// The file does not start with the magic bytes, or names format 0.
    #[error("the file does not start with a store header")]
    Header,
    /// A frame's CRC32 does not match its payload.
    #[error("a frame's checksum does not match its payload")]
    Checksum,
    /// A frame's payload has a valid checksum but does not decode.
    #[error("a frame does not decode: {0}")]
    Malformed(#[from] FrameError),
    /// A frame holds a key over [`MAX_KEY_BYTES`] or would take the store past
    /// [`MAX_STORE_BYTES`](crate::MAX_STORE_BYTES) or
    /// [`MAX_ENTRIES`](crate::MAX_ENTRIES). None of the frame was applied.
    #[error("a frame breaks a store limit: {0}")]
    Limit(StorageError),
    /// The file is longer than [`MAX_FILE_BYTES`], which no file this crate writes is.
    /// Frames that end within the limit were replayed.
    #[error("the file is longer than {MAX_FILE_BYTES} bytes")]
    TooLong,
}

/// Why a frame payload with a valid checksum does not decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FrameError {
    /// A field or a stated length passes the end of the payload.
    #[error("a field passes the end of the payload")]
    Short,
    /// The flags byte sets a bit other than bit 0.
    #[error("unknown flags {0:#04x}")]
    UnknownFlags(u8),
    /// An entry's kind is neither 0 (remove) nor 1 (set).
    #[error("unknown entry kind {0}")]
    UnknownKind(u8),
    /// A key or value is not UTF-8.
    #[error("a key or value is not UTF-8")]
    InvalidUtf8,
    /// Bytes follow the last entry the count states.
    #[error("{0} bytes follow the last entry")]
    TrailingBytes(usize),
}

/// Why the frame after the valid prefix was not applied.
#[derive(Clone, Copy)]
enum Stop {
    /// The frame's header or payload passes the end of the file.
    Incomplete,
    /// The payload's CRC32 does not match; `at_end` when the frame ends exactly at the end
    /// of the file.
    Checksum { at_end: bool },
    /// The frame is whole and its checksum matches, but it cannot be applied.
    Invalid(Damage),
}

/// Reads a store file into a map, strictly.
///
/// `file` is untrusted: any bytes give a result, never a panic, and work is linear in
/// `file.len()` (at most [`MAX_FILE_BYTES`] of it is read) plus `log n` per change. Frames
/// apply in file order, each as a whole or not at all; the first frame that is short,
/// fails its checksum, does not decode or would break a store limit ends the replay, and
/// [`Replayed::ending`] says whether it looks like an unfinished write or damage.
#[must_use]
pub fn replay(file: &[u8]) -> Replay {
    let too_long = file.len() > MAX_FILE_BYTES;
    let readable = file.get(..MAX_FILE_BYTES).unwrap_or(file);
    let Some((header, frames)) = readable.split_first_chunk::<HEADER_BYTES>() else {
        let ending = if HEADER.starts_with(readable) {
            Ending::Unfinished
        } else {
            Ending::Damaged(Damage::Header)
        };
        return Replay::Read(Replayed::empty(ending));
    };
    let [m0, m1, m2, m3, m4, m5, m6, m7, f0, f1, f2, f3] = *header;
    let format = u32::from_le_bytes([f0, f1, f2, f3]);
    if [m0, m1, m2, m3, m4, m5, m6, m7] != MAGIC || format == 0 {
        return Replay::Read(Replayed::empty(Ending::Damaged(Damage::Header)));
    }
    if format > FORMAT {
        return Replay::Newer { format };
    }
    let mut replayed = Replayed {
        valid_bytes: HEADER_BYTES,
        ..Replayed::empty(Ending::Clean)
    };
    replayed.ending = replay_frames(&mut replayed, frames);
    if too_long && matches!(replayed.ending, Ending::Clean | Ending::Unfinished) {
        replayed.ending = Ending::Damaged(Damage::TooLong);
    }
    Replay::Read(replayed)
}

impl Replayed {
    fn empty(ending: Ending) -> Self {
        Self {
            map: Map::new(),
            usage: Usage::default(),
            valid_bytes: 0,
            ending,
        }
    }
}

/// Applies whole frames from `frames` until it ends or a frame stops the replay.
fn replay_frames(replayed: &mut Replayed, mut frames: &[u8]) -> Ending {
    let mut changes = Vec::new();
    let mut undo = Vec::new();
    while !frames.is_empty() {
        match apply_frame(replayed, frames, &mut changes, &mut undo) {
            Ok(rest) => {
                replayed.valid_bytes += frames.len() - rest.len();
                frames = rest;
            }
            Err(stop) => return ending(stop, frames),
        }
    }
    Ending::Clean
}

/// How a replay that stopped at the start of `rest` ends.
fn ending(stop: Stop, rest: &[u8]) -> Ending {
    // A file system can extend a file before the appended bytes reach the disk, so a
    // crash can leave the tail zero-filled. Eight zero bytes even pass as a frame with an
    // empty payload, whose CRC32 is 0.
    if rest.iter().all(|&byte| byte == 0) {
        return Ending::Unfinished;
    }
    match stop {
        Stop::Incomplete | Stop::Checksum { at_end: true } => Ending::Unfinished,
        Stop::Checksum { at_end: false } => Ending::Damaged(Damage::Checksum),
        Stop::Invalid(damage) => Ending::Damaged(damage),
    }
}

/// Decodes and applies the frame at the start of `frames`, returning the bytes after it.
fn apply_frame<'a>(
    replayed: &mut Replayed,
    frames: &'a [u8],
    changes: &mut Vec<Change<'a>>,
    undo: &mut Vec<Undo<'a>>,
) -> Result<&'a [u8], Stop> {
    let Some((frame_header, after)) = frames.split_first_chunk::<FRAME_HEADER_BYTES>() else {
        return Err(Stop::Incomplete);
    };
    let [l0, l1, l2, l3, c0, c1, c2, c3] = *frame_header;
    let length =
        usize::try_from(u32::from_le_bytes([l0, l1, l2, l3])).map_err(|_| Stop::Incomplete)?;
    let Some((payload, rest)) = after.split_at_checked(length) else {
        return Err(Stop::Incomplete);
    };
    if crc::crc32(payload) != u32::from_le_bytes([c0, c1, c2, c3]) {
        return Err(Stop::Checksum {
            at_end: rest.is_empty(),
        });
    }
    let clear = decode(payload, changes).map_err(Stop::Invalid)?;
    apply(replayed, clear, changes, undo).map_err(|error| Stop::Invalid(Damage::Limit(error)))?;
    Ok(rest)
}

/// Decodes a payload into `changes`, returning its clear flag.
fn decode<'a>(payload: &'a [u8], changes: &mut Vec<Change<'a>>) -> Result<bool, Damage> {
    changes.clear();
    let mut reader = Reader { rest: payload };
    let flags = reader.byte()?;
    if flags & !FLAG_CLEAR != 0 {
        return Err(FrameError::UnknownFlags(flags).into());
    }
    // Each entry reads at least five bytes or fails, so a hostile count ends the loop
    // within payload.len() / 5 rounds, and `changes` grows only by entries that decoded.
    for _ in 0..reader.u32()? {
        let kind = reader.byte()?;
        let key = reader.string()?;
        if key.len() > MAX_KEY_BYTES {
            return Err(Damage::Limit(StorageError::KeyTooLarge {
                bytes: key.len(),
            }));
        }
        let key = utf8(key)?;
        changes.push(match kind {
            KIND_SET => Change::Set {
                key,
                value: utf8(reader.string()?)?,
            },
            KIND_REMOVE => Change::Remove { key },
            other => return Err(FrameError::UnknownKind(other).into()),
        });
    }
    if !reader.rest.is_empty() {
        return Err(FrameError::TrailingBytes(reader.rest.len()).into());
    }
    Ok(flags & FLAG_CLEAR != 0)
}

fn utf8(bytes: &[u8]) -> Result<&str, FrameError> {
    str::from_utf8(bytes).map_err(|_| FrameError::InvalidUtf8)
}

/// Reads fields from the front of a payload; every read checks what remains first.
struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, FrameError> {
        let (&byte, rest) = self.rest.split_first().ok_or(FrameError::Short)?;
        self.rest = rest;
        Ok(byte)
    }

    fn u32(&mut self) -> Result<u32, FrameError> {
        let (&bytes, rest) = self
            .rest
            .split_first_chunk::<4>()
            .ok_or(FrameError::Short)?;
        self.rest = rest;
        Ok(u32::from_le_bytes(bytes))
    }

    /// A `u32` length and that many bytes.
    fn string(&mut self) -> Result<&'a [u8], FrameError> {
        let length = usize::try_from(self.u32()?).map_err(|_| FrameError::Short)?;
        let (bytes, rest) = self
            .rest
            .split_at_checked(length)
            .ok_or(FrameError::Short)?;
        self.rest = rest;
        Ok(bytes)
    }
}

/// A key's value before a change of the frame being applied; `None` if it had none.
struct Undo<'a> {
    key: &'a str,
    previous: Option<Box<str>>,
}

/// Applies one decoded frame, or nothing of it if the result would break a store limit.
///
/// The limits are checked on the state after the whole frame: a writer turn's changes are
/// in key order, so a valid frame can pass a limit after one of its sets and fall back
/// below it after a later removal. Undoing a refused frame costs `log n` per change, and
/// a refused clear puts the old map back whole.
fn apply<'a>(
    replayed: &mut Replayed,
    clear: bool,
    changes: &[Change<'a>],
    undo: &mut Vec<Undo<'a>>,
) -> Result<(), StorageError> {
    let before = replayed.usage;
    let cleared = clear.then(|| {
        replayed.usage = Usage::default();
        mem::take(&mut replayed.map)
    });
    undo.clear();
    for &change in changes {
        match change {
            Change::Set { key, value } => {
                let previous = replayed.map.insert(key.into(), value.into());
                if let Some(previous) = &previous {
                    replayed.usage.remove(key, previous);
                }
                replayed.usage.add(key, value);
                undo.push(Undo { key, previous });
            }
            Change::Remove { key } => {
                if let Some(previous) = replayed.map.remove(key) {
                    replayed.usage.remove(key, &previous);
                    undo.push(Undo {
                        key,
                        previous: Some(previous),
                    });
                }
            }
        }
    }
    let checked = replayed.usage.check();
    if checked.is_err() {
        replayed.usage = before;
        if let Some(map) = cleared {
            replayed.map = map;
        } else {
            for Undo { key, previous } in undo.drain(..).rev() {
                match previous {
                    Some(previous) => replayed.map.insert(key.into(), previous),
                    None => replayed.map.remove(key),
                };
            }
        }
    }
    undo.clear();
    checked
}

#[cfg(test)]
mod tests;
