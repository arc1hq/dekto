//! One reader that hashes the bytes it yields, so checking a file in place and copying it
//! while checking it share the same code.

use std::io::{self, Read, Take};

use sha2::{Digest, Sha256 as Hasher};
use thiserror::Error;

use crate::manifest::{Entry, Sha256};

/// Why a file's contents do not match its manifest entry.
#[derive(Debug, Error)]
pub enum ContentError {
    /// Reading failed.
    #[error("reading failed: {0}")]
    Io(#[from] io::Error),
    /// The file ended before the declared size.
    #[error("the file is shorter than the manifest says")]
    Shorter,
    /// The file has bytes past the declared size (it may be growing).
    #[error("the file is longer than the manifest says")]
    Longer,
    /// The bytes do not hash to the declared digest.
    #[error("the file's sha256 does not match the manifest")]
    Digest,
}

/// Wraps a reader, yields at most one byte past the declared size, and hashes what it yields.
///
/// Whatever the inner reader does (grow, lie about its length, never end), this reads at
/// most `entry.bytes + 1` bytes, so a caller copying through it writes at most that many.
/// Only [`Self::finish`] says whether the bytes matched; until then treat them as unverified.
#[derive(Debug)]
pub struct VerifyingReader<R> {
    inner: Take<R>,
    hasher: Hasher,
    read: u64,
    expected_bytes: u64,
    expected: Sha256,
}

impl<R: Read> VerifyingReader<R> {
    /// Checks `inner` against `entry`'s size and digest.
    pub fn new(inner: R, entry: &Entry) -> Self {
        Self {
            inner: inner.take(entry.bytes.saturating_add(1)),
            hasher: Hasher::new(),
            read: 0,
            expected_bytes: entry.bytes,
            expected: entry.sha256,
        }
    }

    /// Reads what the caller left unread (at most one byte past the declared size), then
    /// compares the byte count and the digest.
    ///
    /// # Errors
    /// Returns [`ContentError::Longer`], [`ContentError::Shorter`], [`ContentError::Digest`]
    /// or a read error.
    pub fn finish(mut self) -> Result<(), ContentError> {
        io::copy(&mut self, &mut io::sink())?;
        if self.read > self.expected_bytes {
            return Err(ContentError::Longer);
        }
        if self.read < self.expected_bytes {
            return Err(ContentError::Shorter);
        }
        if Sha256(self.hasher.finalize().into()) != self.expected {
            return Err(ContentError::Digest);
        }
        Ok(())
    }
}

impl<R: Read> Read for VerifyingReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        // A reader that claims more bytes than the buffer holds is broken input, not a
        // reason to panic.
        let bytes = buffer
            .get(..count)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
        self.hasher.update(bytes);
        self.read += count as u64;
        Ok(count)
    }
}

#[cfg(test)]
mod tests;
