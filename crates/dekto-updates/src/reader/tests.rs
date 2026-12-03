use std::io::{Cursor, Read};

use sha2::Digest;

use super::*;
use crate::path::PackagePath;

fn entry_for(contents: &[u8]) -> Entry {
    Entry {
        path: PackagePath::parse("assets/a".to_owned()).unwrap(),
        bytes: contents.len() as u64,
        sha256: Sha256(Hasher::digest(contents).into()),
    }
}

/// Counts the bytes the wrapped reader hands out.
struct Counting<R> {
    inner: R,
    count: u64,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.count += count as u64;
        Ok(count)
    }
}

#[test]
fn exact_contents_verify_and_pass_through_unchanged() {
    let contents = b"some asset bytes".repeat(1000);
    let mut reader = VerifyingReader::new(Cursor::new(contents.clone()), &entry_for(&contents));
    let mut copied = Vec::new();
    reader.read_to_end(&mut copied).unwrap();
    assert_eq!(copied, contents);
    reader.finish().unwrap();
}

#[test]
fn finish_reads_what_the_caller_left() {
    let contents = b"0123456789";
    let mut reader = VerifyingReader::new(&contents[..], &entry_for(contents));
    let mut first = [0; 3];
    reader.read_exact(&mut first).unwrap();
    reader.finish().unwrap();
}

#[test]
fn empty_contents_verify() {
    VerifyingReader::new(&b""[..], &entry_for(b""))
        .finish()
        .unwrap();
}

#[test]
fn a_shorter_file_fails() {
    let entry = entry_for(b"0123456789");
    assert!(matches!(
        VerifyingReader::new(&b"012345678"[..], &entry).finish(),
        Err(ContentError::Shorter)
    ));
}

#[test]
fn a_longer_file_fails() {
    let entry = entry_for(b"0123456789");
    assert!(matches!(
        VerifyingReader::new(&b"0123456789!"[..], &entry).finish(),
        Err(ContentError::Longer)
    ));
}

#[test]
fn a_file_of_the_right_size_with_other_bytes_fails() {
    let entry = entry_for(b"0123456789");
    assert!(matches!(
        VerifyingReader::new(&b"0123456780"[..], &entry).finish(),
        Err(ContentError::Digest)
    ));
}

#[test]
fn an_endless_file_reads_one_byte_past_its_size_and_fails() {
    let contents = [0; 4096];
    let mut endless = Counting {
        inner: io::repeat(0),
        count: 0,
    };
    let result = VerifyingReader::new(&mut endless, &entry_for(&contents)).finish();
    assert!(matches!(result, Err(ContentError::Longer)));
    assert_eq!(endless.count, 4097);
}

#[test]
fn a_copy_through_the_reader_writes_at_most_one_byte_past_the_size() {
    let entry = entry_for(b"abc");
    let mut reader = VerifyingReader::new(io::repeat(b'a'), &entry);
    let mut copied = Vec::new();
    io::copy(&mut reader, &mut copied).unwrap();
    assert_eq!(copied, b"aaaa");
    assert!(matches!(reader.finish(), Err(ContentError::Longer)));
}

#[test]
fn read_errors_are_reported() {
    struct Failing;
    impl Read for Failing {
        fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("disk gone"))
        }
    }
    assert!(matches!(
        VerifyingReader::new(Failing, &entry_for(b"x")).finish(),
        Err(ContentError::Io(_))
    ));
}
