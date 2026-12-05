use std::fmt;

use super::*;

#[test]
fn at_most_one_byte_past_the_limit_is_read() {
    let input = [7_u8; 10];
    assert_eq!(read_capped(&input[..], 4, 0).unwrap(), [7; 5]);
    assert_eq!(read_capped(&input[..], 10, 0).unwrap(), [7; 10]);
    assert_eq!(read_capped(&input[..], 20, 0).unwrap(), [7; 10]);
    assert_eq!(read_capped(&input[..], u64::MAX, 0).unwrap(), [7; 10]);
}

#[test]
fn the_capacity_is_held_to_the_limit() {
    // Unheld, a capacity no allocator can serve would abort the test.
    let bytes = read_capped(&[1_u8, 2][..], 3, usize::MAX).unwrap();
    assert_eq!(bytes, [1, 2]);
    assert!(bytes.capacity() <= 4096);
}

#[test]
fn input_over_the_limit_is_refused() {
    assert!(matches!(
        read_within(&[0_u8; 5][..], 4),
        Err(ReadWithinError::TooLarge)
    ));
    assert_eq!(read_within(&[0_u8; 4][..], 4).unwrap(), [0; 4]);
    assert_eq!(read_within(&[][..], 0).unwrap(), Vec::<u8>::new());
}

#[derive(Debug)]
struct Marker;

impl fmt::Display for Marker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("marker")
    }
}

impl std::error::Error for Marker {}

struct Failing;

impl Read for Failing {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::TimedOut, Marker))
    }
}

#[test]
fn a_read_error_comes_back_unwrapped() {
    let error = read_capped(Failing, 4, 0).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(error.get_ref().unwrap().is::<Marker>());
    let Err(ReadWithinError::Io(error)) = read_within(Failing, 4) else {
        panic!("a read error must be passed on");
    };
    assert!(error.get_ref().unwrap().is::<Marker>());
}
