use std::io::{Cursor, Write};

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;

fn forever() -> Deadline {
    Deadline::new(Instant::now(), Duration::from_secs(3600))
}

/// A reader of `wire` that is not a stream yet.
fn reader<'cancel>(
    wire: impl Read + Send + 'static,
    gzip: bool,
    cancel: &'cancel Cancel,
    deadline: &Deadline,
) -> BodyReader<'cancel> {
    let limits = Limits::new(cancel, *deadline, Duration::from_secs(3600));
    BodyReader::new(wire, gzip, None, limits)
}

/// All of `wire`, read as one capped body.
fn read(
    wire: impl Read + Send + 'static,
    gzip: bool,
    cancel: &Cancel,
    deadline: &Deadline,
) -> Result<ResponseBody, HttpError> {
    read_whole(reader(wire, gzip, cancel, deadline))
}

/// What ureq's body reader returns when the connection was quiet for the idle limit.
fn quiet() -> io::Error {
    io::Error::other(ureq::Error::Timeout(ureq::Timeout::PerRead))
}

#[test]
fn the_buffer_never_grows_past_the_cap() {
    // Doubling 10 MiB would reserve 20 MiB; growth stops at the cap instead.
    let mut body = vec![0; 10 << 20];
    assert_eq!(body.capacity(), 10 << 20);
    append(&mut body, &vec![1; CHUNK_BYTES]).unwrap();
    assert_eq!(body.capacity(), MAX_RESPONSE_BYTES);
    assert_eq!(body.len(), (10 << 20) + CHUNK_BYTES);

    let mut full = vec![0; MAX_RESPONSE_BYTES];
    assert_eq!(append(&mut full, &[1]), Err(HttpError::TooLarge));
    assert_eq!(
        full.len(),
        MAX_RESPONSE_BYTES,
        "a refused chunk is not kept"
    );
}

/// Yields `bytes`, then fails with `kind` instead of ending.
struct Failing {
    bytes: Cursor<Vec<u8>>,
    kind: io::ErrorKind,
}

impl Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.bytes.read(buffer)? {
            0 => Err(io::Error::from(self.kind)),
            count => Ok(count),
        }
    }
}

#[test]
fn a_wire_error_under_the_gzip_decoder_keeps_its_class() {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&b"abcdef".repeat(10_000)).unwrap();
    let compressed = encoder.finish().unwrap();
    let half = compressed[..compressed.len() / 2].to_vec();
    for (kind, class) in [
        (io::ErrorKind::TimedOut, HttpError::Timeout),
        (io::ErrorKind::ConnectionReset, HttpError::Protocol),
    ] {
        let wire = Failing {
            bytes: Cursor::new(half.clone()),
            kind,
        };
        assert_eq!(
            read(wire, true, &Cancel::new(), &forever()),
            Err(class),
            "{kind:?}"
        );
    }
}

#[test]
fn a_cancel_stops_the_read_and_a_passed_deadline_times_it_out() {
    let cancel = Cancel::new();
    cancel.cancel();
    assert_eq!(
        read(Cursor::new(b"abc".to_vec()), false, &cancel, &forever()),
        Err(HttpError::Stopped)
    );
    let passed = Deadline::new(Instant::now(), Duration::ZERO);
    assert_eq!(
        read(Cursor::new(b"abc".to_vec()), false, &Cancel::new(), &passed),
        Err(HttpError::Timeout)
    );
}

#[test]
fn bytes_on_the_wire_are_capped_even_when_gzip_yields_nothing() {
    // A gzip stream of empty stored blocks inflates to nothing however long it runs, so
    // only the wire count ends it.
    let header = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let empty_stored_block = [0, 0, 0, 0xff, 0xff];
    let mut stream = header.to_vec();
    while stream.len() <= MAX_RESPONSE_BYTES {
        stream.extend_from_slice(&empty_stored_block);
    }
    assert_eq!(
        read(Cursor::new(stream), true, &Cancel::new(), &forever()),
        Err(HttpError::TooLarge)
    );
}

/// Is quiet `ticks` times, running `on_tick` each time, then yields `bytes` and ends.
struct Quiet<OnTick> {
    ticks: usize,
    on_tick: OnTick,
    bytes: Cursor<Vec<u8>>,
}

impl<OnTick: FnMut()> Read for Quiet<OnTick> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.ticks == 0 {
            return self.bytes.read(buffer);
        }
        self.ticks -= 1;
        (self.on_tick)();
        Err(quiet())
    }
}

fn quiet_then_abc<OnTick: FnMut()>(ticks: usize, on_tick: OnTick) -> Quiet<OnTick> {
    Quiet {
        ticks,
        on_tick,
        bytes: Cursor::new(b"abc".to_vec()),
    }
}

#[test]
fn a_stream_reads_on_after_each_quiet_spell_and_past_the_deadline() {
    let cancel = Cancel::new();
    let passed = Deadline::new(Instant::now(), Duration::ZERO);
    let mut body = reader(quiet_then_abc(1000, || {}), false, &cancel, &passed);
    body.switch().stream();
    let mut buffer = [0; 8];
    assert_eq!(body.read(&mut buffer), Ok(3));
    assert_eq!(&buffer[..3], b"abc");
    assert_eq!(body.read(&mut buffer), Ok(0));
}

#[test]
fn a_body_that_is_no_stream_times_out_at_the_first_quiet_spell() {
    let cancel = Cancel::new();
    let mut body = reader(quiet_then_abc(1, || {}), false, &cancel, &forever());
    assert_eq!(body.read(&mut [0; 8]), Err(HttpError::Timeout));
    // The bytes are there now, but the body stays failed, a stream or not.
    body.switch().stream();
    assert_eq!(body.read(&mut [0; 8]), Err(HttpError::Timeout));
}

#[test]
fn a_stream_fails_once_its_own_idle_limit_passes() {
    let cancel = Cancel::new();
    let limits = Limits::new(&cancel, forever(), Duration::ZERO);
    let mut body = BodyReader::new(quiet_then_abc(1, || {}), false, None, limits);
    body.switch().stream();
    assert_eq!(body.read(&mut [0; 8]), Err(HttpError::Timeout));
}

#[test]
fn only_the_idle_limit_is_waited_out() {
    // Passed once, these stay passed, so reading on would spin until the stream's own limit.
    for timeout in [ureq::Timeout::Global, ureq::Timeout::RecvBody] {
        let cancel = Cancel::new();
        let mut body = reader(FailsOnce(Some(timeout)), false, &cancel, &forever());
        body.switch().stream();
        assert_eq!(body.read(&mut [0; 8]), Err(HttpError::Timeout), "{timeout}");
    }
}

/// Fails its first read with a ureq timeout and panics on another.
struct FailsOnce(Option<ureq::Timeout>);

impl Read for FailsOnce {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        let timeout = self
            .0
            .take()
            .expect("read again after a timeout that stays passed");
        Err(io::Error::other(ureq::Error::Timeout(timeout)))
    }
}

#[test]
fn a_cancel_ends_a_stream_at_its_next_quiet_spell() {
    let cancel = Arc::new(Cancel::new());
    let wire = quiet_then_abc(1, {
        let cancel = Arc::clone(&cancel);
        move || cancel.cancel()
    });
    let mut body = reader(wire, false, &cancel, &forever());
    body.switch().stream();
    assert_eq!(body.read(&mut [0; 8]), Err(HttpError::Stopped));
}

#[test]
fn a_stream_has_no_size_cap() {
    let cancel = Cancel::new();
    let bytes = u64::try_from(MAX_RESPONSE_BYTES).unwrap() + 1;
    for (streaming, expected) in [(true, Ok(bytes)), (false, Err(HttpError::TooLarge))] {
        let mut body = reader(io::repeat(7).take(bytes), false, &cancel, &forever());
        if streaming {
            body.switch().stream();
        }
        let mut buffer = vec![0; CHUNK_BYTES];
        let mut total = 0;
        let end = loop {
            match body.read(&mut buffer) {
                Ok(0) => break Ok(total),
                Ok(count) => total += u64::try_from(count).unwrap(),
                Err(error) => break Err(error),
            }
        };
        assert_eq!(end, expected, "streaming: {streaming}");
    }
}

#[test]
fn a_failed_gzip_body_stays_failed() {
    // The decoder itself reports a clean end when it is read again after an error.
    let cancel = Cancel::new();
    let wire = Cursor::new(b"not gzip".to_vec());
    let mut body = reader(wire, true, &cancel, &forever());
    for _ in 0..2 {
        assert_eq!(body.read(&mut [0; 8]), Err(HttpError::Protocol));
    }
}

#[test]
fn an_empty_buffer_reads_nothing_and_ends_nothing() {
    let cancel = Cancel::new();
    let mut body = reader(Cursor::new(b"abc".to_vec()), false, &cancel, &forever());
    assert_eq!(body.read(&mut []), Ok(0));
    assert_eq!(body.read(&mut [0; 8]), Ok(3));
}
