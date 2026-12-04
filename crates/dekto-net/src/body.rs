//! Reading a response body under [`MAX_RESPONSE_BYTES`], twice over: the bytes taken off
//! the wire are counted below the gzip decoder, and the bytes it yields are counted again
//! as they are kept. Neither count trusts `Content-Length`, and the buffer never grows
//! past the cap, so a gzip bomb ends in `TooLarge` having held at most the cap.

use std::fmt;
use std::io::{self, BufRead, BufReader, Read};

use dekto_core::http::{HttpError, MAX_RESPONSE_BYTES, ResponseBody};
use flate2::bufread::GzDecoder;
use ureq::http::HeaderMap;
use ureq::http::header::CONTENT_ENCODING;

use crate::Cancel;
use crate::classify::{Phase, classify_io};
use crate::exchange::Deadline;

/// Bytes asked of the reader per read, and the gzip decoder's input buffer. A buffer size,
/// not a limit: the cap is [`MAX_RESPONSE_BYTES`].
const CHUNK_BYTES: usize = 64 * 1024;

/// Whether the response's one `Content-Encoding` is gzip (`gzip` or `x-gzip` in any case).
/// Any other encoding, a list of several or none leaves the body as sent: only gzip is
/// offered, and the header stays visible to JS either way.
pub(crate) fn is_gzip(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(CONTENT_ENCODING).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().is_ok_and(|text| {
            let text = text.trim();
            text.eq_ignore_ascii_case("gzip") || text.eq_ignore_ascii_case("x-gzip")
        }),
        _ => false,
    }
}

/// Reads all of `wire`, inflating it when `gzip` is set. An empty body is empty either way,
/// as browsers treat an empty gzip-labelled body.
///
/// # Errors
/// `TooLarge` past [`MAX_RESPONSE_BYTES`] on the wire or inflated; `Protocol` for a body
/// that breaks off or gzip that is truncated or corrupt; `Timeout` when a read waits past
/// the idle limit or the deadline passes between reads; `Stopped` once `cancel` is set.
pub(crate) fn read(
    wire: impl Read,
    gzip: bool,
    cancel: &Cancel,
    deadline: &Deadline,
) -> Result<ResponseBody, HttpError> {
    let wire = Wire {
        inner: wire,
        bytes: 0,
    };
    if !gzip {
        return read_capped(wire, cancel, deadline);
    }
    let mut buffered = BufReader::with_capacity(CHUNK_BYTES, wire);
    if buffered
        .fill_buf()
        .map_err(|error| failure(&error))?
        .is_empty()
    {
        return ResponseBody::new(Vec::new());
    }
    read_capped(GzDecoder::new(buffered), cancel, deadline)
}

/// Reads `reader` to its end in chunks, keeping at most [`MAX_RESPONSE_BYTES`].
fn read_capped(
    mut reader: impl Read,
    cancel: &Cancel,
    deadline: &Deadline,
) -> Result<ResponseBody, HttpError> {
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    let mut body = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return Err(HttpError::Stopped);
        }
        deadline.remaining()?;
        let count = match reader.read(&mut chunk) {
            Ok(0) => return ResponseBody::new(body),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(failure(&error)),
        };
        let Some(read) = chunk.get(..count) else {
            unreachable!("Read::read returns at most the buffer's length")
        };
        append(&mut body, read)?;
    }
}

/// Appends `read` to `body`, growing it by doubling but never past [`MAX_RESPONSE_BYTES`].
fn append(body: &mut Vec<u8>, read: &[u8]) -> Result<(), HttpError> {
    let total = body.len().saturating_add(read.len());
    ResponseBody::check_len(total)?;
    if total > body.capacity() {
        let grown = body
            .capacity()
            .saturating_mul(2)
            .clamp(total, MAX_RESPONSE_BYTES);
        body.reserve_exact(grown - body.len());
    }
    body.extend_from_slice(read);
    Ok(())
}

/// The class of a read error: the one [`Wire`] put there, or `Protocol` for an error the
/// gzip decoder raised itself (a truncated or corrupt stream).
fn failure(error: &io::Error) -> HttpError {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<Failed>())
        .map_or(HttpError::Protocol, |failed| failed.0)
}

/// The body as it comes off the connection, counted, with each error classified where it
/// happens so the gzip decoder above cannot blur a timeout into a corrupt stream.
struct Wire<R> {
    inner: R,
    bytes: usize,
}

impl<R: Read> Read for Wire<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer).map_err(|error| {
            let class = classify_io(&error, Phase::Body);
            io::Error::new(error.kind(), Failed(class))
        })?;
        self.bytes = self.bytes.saturating_add(count);
        if self.bytes > MAX_RESPONSE_BYTES {
            return Err(io::Error::other(Failed(HttpError::TooLarge)));
        }
        Ok(count)
    }
}

/// A classified failure carried through `io::Error` by [`Wire`].
#[derive(Debug)]
struct Failed(HttpError);

impl fmt::Display for Failed {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for Failed {}

#[cfg(test)]
mod tests;
