//! Reading a response body piece by piece ([`BodyReader`]), and all of one under
//! [`MAX_RESPONSE_BYTES`] ([`read_whole`]).
//!
//! The cap holds twice over: the bytes taken off the wire are counted below the gzip
//! decoder, and the bytes it yields are counted again as they are kept. Neither count
//! trusts `Content-Length`, and the buffer never grows past the cap, so a gzip bomb ends in
//! `TooLarge` having held at most the cap.
//!
//! ureq fixes a read's idle limit when it sends the request, before anyone knows whether
//! the body will be streamed. So for a stream that limit is a tick: [`Wire`] looks at the
//! stream's own limits and reads on (NET-STREAM).

use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dekto_core::http::{HttpError, MAX_RESPONSE_BYTES, ResponseBody};
use flate2::bufread::GzDecoder;
use ureq::http::HeaderMap;
use ureq::http::header::CONTENT_ENCODING;

use crate::Cancel;
use crate::classify::classify_io;
use crate::exchange;
use crate::transport::{Deadline, Phase};

/// Bytes asked of the reader per read, and the gzip decoder's input buffer. A buffer size,
/// not a limit: the cap is [`MAX_RESPONSE_BYTES`].
pub(crate) const CHUNK_BYTES: usize = 64 * 1024;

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

/// Makes the body of one [`BodyReader`] a stream, from any thread and for good.
///
/// A body starts out bounded: it fails `Timeout` once its request's deadline passes or the
/// connection is quiet for the idle limit, and `TooLarge` past [`MAX_RESPONSE_BYTES`] on
/// the wire. A stream has none of the three; it fails `Timeout` once one wait for the body's
/// next bytes on the wire has lasted the [`Config`](crate::Config)'s stream idle limit. They
/// count before inflation, so gzip that inflates to nothing is no silence.
#[derive(Debug, Clone)]
pub struct StreamSwitch {
    streaming: Arc<AtomicBool>,
}

impl StreamSwitch {
    /// Makes the body a stream. A read already waiting on the connection goes on as a
    /// stream's, and a body that has failed stays failed. Idempotent; never blocks.
    pub fn stream(&self) {
        self.streaming.store(true, Ordering::SeqCst);
    }

    pub(crate) fn is_streaming(&self) -> bool {
        self.streaming.load(Ordering::SeqCst)
    }
}

/// What ends the reading of one body besides the body itself.
#[derive(Clone)]
pub(crate) struct Limits<'cancel> {
    cancel: &'cancel Cancel,
    deadline: Deadline,
    stream_idle: Duration,
    switch: StreamSwitch,
}

impl<'cancel> Limits<'cancel> {
    /// The limits of a body that is not a stream yet: `cancel`, `deadline`, and
    /// `stream_idle` once it is one.
    pub(crate) fn new(
        cancel: &'cancel Cancel,
        deadline: Deadline,
        stream_idle: Duration,
    ) -> Limits<'cancel> {
        Self {
            cancel,
            deadline,
            stream_idle,
            switch: StreamSwitch {
                streaming: Arc::default(),
            },
        }
    }

    /// The switch that makes this body a stream.
    pub(crate) fn switch(&self) -> StreamSwitch {
        self.switch.clone()
    }

    /// Whether reading may go on now.
    ///
    /// # Errors
    /// `Stopped` once cancelled; `Timeout` once the deadline passed, unless the body is a
    /// stream.
    fn check(&self) -> Result<(), HttpError> {
        if self.cancel.is_cancelled() {
            return Err(HttpError::Stopped);
        }
        if !self.switch.is_streaming() {
            exchange::remaining(&self.deadline)?;
        }
        Ok(())
    }

    /// Whether a read that began at `started` and found the connection quiet for the idle
    /// limit goes on waiting. Asked when the limit fires, not when the read began, so a
    /// body made a stream during the wait outlives it.
    fn outlasts_quiet(&self, started: Instant) -> bool {
        self.switch.is_streaming() && started.elapsed() < self.stream_idle
    }
}

/// A response body still on its connection, read on the calling thread as its bytes
/// arrive and inflated when the server sent gzip. It is bounded until its
/// [`StreamSwitch`] makes it a stream. Dropping it before its end closes the connection.
pub struct BodyReader<'cancel> {
    source: Source<'cancel>,
    limits: Limits<'cancel>,
    announced: Option<u64>,
    gzip: bool,
    /// The wire's count after the last read; the wire itself goes at the end.
    wire: usize,
}

impl std::fmt::Debug for BodyReader<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BodyReader")
            .field("announced", &self.announced)
            .field("streaming", &self.limits.switch.is_streaming())
            .finish_non_exhaustive()
    }
}

/// Where a body's next bytes come from.
enum Source<'cancel> {
    /// Gzip of which nothing was read: whether there is any is not known yet.
    Compressed(BufReader<Wire<'cancel>>),
    Open(Decoder<'cancel>),
    Ended,
    /// Kept because the gzip decoder reports a clean end when it is read after an error.
    Failed(HttpError),
}

/// What turns the wire's bytes into the body's.
enum Decoder<'cancel> {
    Identity(Wire<'cancel>),
    Gzip(Box<GzDecoder<BufReader<Wire<'cancel>>>>),
}

impl Decoder<'_> {
    /// The bytes taken off the wire so far.
    fn wire(&self) -> usize {
        match self {
            Self::Identity(wire) => wire.bytes,
            Self::Gzip(gzip) => gzip.get_ref().get_ref().bytes,
        }
    }
}

impl<'cancel> BodyReader<'cancel> {
    /// A reader of `wire`, inflating it when `gzip` is set, whose server announced
    /// `announced` bytes. Reads nothing yet.
    pub(crate) fn new(
        wire: impl Read + Send + 'static,
        gzip: bool,
        announced: Option<u64>,
        limits: Limits<'cancel>,
    ) -> Self {
        let wire = Wire {
            inner: Box::new(wire),
            bytes: 0,
            limits: limits.clone(),
        };
        Self {
            source: if gzip {
                Source::Compressed(BufReader::with_capacity(CHUNK_BYTES, wire))
            } else {
                Source::Open(Decoder::Identity(wire))
            },
            limits,
            announced,
            gzip,
            wire: 0,
        }
    }

    /// The body's `Content-Length`, the bytes announced on the wire before inflation.
    /// `None` when the server announced none or it does not apply (chunked, HEAD, 204, 304,
    /// a length of 0). Nothing here trusts it or is bounded by it.
    #[must_use]
    pub fn announced(&self) -> Option<u64> {
        self.announced
    }

    /// Whether it is inflated here.
    pub(crate) fn is_gzip(&self) -> bool {
        self.gzip
    }

    /// The bytes of the body taken off the connection by the reads so far, before inflation.
    /// With gzip that runs ahead of what they returned.
    pub(crate) fn wire(&self) -> usize {
        self.wire
    }

    /// The switch that makes this body a stream.
    #[must_use]
    pub fn switch(&self) -> StreamSwitch {
        self.limits.switch()
    }

    /// Waits for the body's next bytes and writes them to the front of `buffer`, returning
    /// how many: as soon as there is any, without waiting to fill the buffer. 0 means the
    /// body has ended, and again on every later call; or that `buffer` is empty. An empty
    /// gzip-labelled body is empty, as browsers treat it.
    ///
    /// # Errors
    /// `Broken` for a connection that ends before the body does; `Protocol` for a malformed
    /// body, such as a broken chunk or gzip that is truncated or corrupt; `Stopped` once the
    /// request is cancelled; `Timeout` and `TooLarge` as [`StreamSwitch`] says. The
    /// connection is then closed, and every later call returns the same error. A cancel does
    /// not interrupt a read that waits on the network (see [`Cancel`]).
    ///
    /// The time limits are looked at between ureq's returns, and it returns only with bytes
    /// of the body or after the idle limit without any byte at all. Bytes that yield none
    /// (chunk trailers, part of a TLS record) can keep one call waiting past them.
    pub fn read(&mut self, buffer: &mut [u8]) -> Result<usize, HttpError> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let result = self.advance(buffer);
        if let Err(error) = result {
            self.source = Source::Failed(error);
        }
        result
    }

    /// One read. Leaves the source `Ended` unless it returns bytes, which drops the
    /// connection at the body's end or first error.
    fn advance(&mut self, buffer: &mut [u8]) -> Result<usize, HttpError> {
        let mut decoder = match std::mem::replace(&mut self.source, Source::Ended) {
            Source::Ended => return Ok(0),
            Source::Failed(error) => return Err(error),
            Source::Open(decoder) => decoder,
            Source::Compressed(mut buffered) => {
                if buffered
                    .fill_buf()
                    .map_err(|error| failure(&error))?
                    .is_empty()
                {
                    return Ok(0);
                }
                Decoder::Gzip(Box::new(GzDecoder::new(buffered)))
            }
        };
        // Wire checks before each wait, but a decoder can yield many pieces of one wire read.
        self.limits.check()?;
        let count = match &mut decoder {
            Decoder::Identity(wire) => wire.read(buffer),
            Decoder::Gzip(gzip) => gzip.read(buffer),
        }
        .map_err(|error| failure(&error))?;
        self.wire = decoder.wire();
        if count > 0 {
            self.source = Source::Open(decoder);
        }
        Ok(count)
    }
}

/// Reads all of a body that is not a stream, keeping at most [`MAX_RESPONSE_BYTES`].
///
/// # Errors
/// `TooLarge` past [`MAX_RESPONSE_BYTES`] announced, before anything is read, on the wire
/// or inflated; otherwise as [`BodyReader::read`].
pub(crate) fn read_whole(mut reader: BodyReader<'_>) -> Result<ResponseBody, HttpError> {
    if let Some(bytes) = reader.announced() {
        ResponseBody::check_len(usize::try_from(bytes).map_err(|_| HttpError::TooLarge)?)?;
    }
    let mut chunk = vec![0_u8; CHUNK_BYTES];
    let mut body = Vec::new();
    loop {
        let count = reader.read(&mut chunk)?;
        if count == 0 {
            return ResponseBody::new(body);
        }
        let Some(read) = chunk.get(..count) else {
            unreachable!("BodyReader::read returns at most the buffer's length")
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
        .and_then(|inner| inner.downcast_ref::<HttpError>())
        .map_or(HttpError::Protocol, |class| *class)
}

/// Whether a body read failed only because the connection was quiet for the idle limit. ureq
/// keeps the connection and its parser as they were, so the read can be made again; that is
/// not something ureq promises, and `tests/streaming.rs` pins it. Its other timeouts stay
/// passed once they pass.
fn is_quiet(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<ureq::Error>())
        .is_some_and(|error| matches!(error, ureq::Error::Timeout(ureq::Timeout::PerRead)))
}

/// The body as it comes off the connection, counted, with each error classified where it
/// happens so the gzip decoder above cannot blur a timeout into a corrupt stream. The class
/// rides inside the `io::Error` as the error itself, as dekto-updates carries its
/// `FetchError`, and [`failure`] takes it back out. A quiet stream is waited out here, so
/// the decoder never sees that either.
struct Wire<'cancel> {
    inner: Box<dyn Read + Send>,
    bytes: usize,
    limits: Limits<'cancel>,
}

impl Read for Wire<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let started = Instant::now();
        let count = loop {
            self.limits.check().map_err(io::Error::other)?;
            match self.inner.read(buffer) {
                Ok(count) => break count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if is_quiet(&error) && self.limits.outlasts_quiet(started) => {}
                Err(error) => return Err(io::Error::other(classify_io(&error, Phase::Body))),
            }
        };
        self.bytes = self.bytes.saturating_add(count);
        if self.bytes > MAX_RESPONSE_BYTES && !self.limits.switch.is_streaming() {
            return Err(io::Error::other(HttpError::TooLarge));
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests;
