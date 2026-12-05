use std::io::{Cursor, Write};
use std::time::{Duration, Instant};

use flate2::Compression;
use flate2::write::GzEncoder;

use super::*;

fn forever() -> Deadline {
    Deadline::new(Instant::now(), Duration::from_secs(3600))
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
