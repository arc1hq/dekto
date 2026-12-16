//! The rows a request adds where those of the last one were too short.
use super::widened;
use dekto_core::ListRange;

#[test]
fn a_widened_request_grows_where_the_last_one_fell_short() {
    const COUNT: u32 = 1_000;
    let last = ListRange::new(1, 500, 520, None).unwrap();
    let widened = |core, wanted| widened(core, &wanted, last, COUNT);
    // After it, before it, and at both of its ends.
    assert_eq!(widened(498..524, 500..522), 498..538);
    assert_eq!(widened(496..522, 498..520), 482..522);
    assert_eq!(widened(496..524, 498..522), 490..530);
    // What the list needs by itself is more.
    assert_eq!(widened(490..535, 495..530), 490..535);
}

#[test]
fn a_widened_request_stays_within_the_list_and_what_it_can_name() {
    let last = |start, end| ListRange::new(1, start, end, None).unwrap();
    assert_eq!(widened(0..60, &(0..55), last(0, 50), 70), 0..70);
    assert_eq!(widened(10..60, &(15..60), last(20, 60), 60), 0..60);
    let most = widened(0..420, &(0..410), last(0, 400), 3_000);
    assert_eq!(most, 0..dekto_core::MAX_REQUEST_ROWS);
}
