//! Reads bounded by a caller's limit, whatever a file's metadata or a server says.

use std::io::{self, Read};

use thiserror::Error;

/// Reads `reader` to its end or to one byte past `limit`, whichever comes first, so a
/// caller can tell input over `limit` from input at it. Never returns more than
/// `limit + 1` bytes (saturating at `u64::MAX`) and gives no verdict on the length.
///
/// `capacity` preallocates; it is held to `limit + 1`, so an unchecked size never sizes
/// the allocation. A read error is returned exactly as `reader` raised it, so a caller can
/// still find an error it wrapped inside.
///
/// # Errors
/// Returns the first read error.
pub fn read_capped(reader: impl Read, limit: u64, capacity: usize) -> io::Result<Vec<u8>> {
    let cap = limit.saturating_add(1);
    let mut bytes = Vec::with_capacity(capacity.min(usize::try_from(cap).unwrap_or(usize::MAX)));
    reader.take(cap).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Why [`read_within`] returned no bytes.
#[derive(Debug, Error)]
pub enum ReadWithinError {
    /// The input holds more than the limit.
    #[error("the input exceeds its limit")]
    TooLarge,
    /// Reading failed; the error is the reader's own, unchanged.
    #[error("{0}")]
    Io(io::Error),
}

/// [`read_capped`] with no preallocation, refusing input over `limit`: the bytes returned
/// are at most `limit`.
///
/// # Errors
/// Returns [`ReadWithinError::Io`] with the first read error, or
/// [`ReadWithinError::TooLarge`] once one byte past `limit` was read.
pub fn read_within(reader: impl Read, limit: u64) -> Result<Vec<u8>, ReadWithinError> {
    let bytes = read_capped(reader, limit, 0).map_err(ReadWithinError::Io)?;
    if bytes.len() as u64 > limit {
        return Err(ReadWithinError::TooLarge);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests;
