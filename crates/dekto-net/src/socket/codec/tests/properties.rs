//! Random byte streams, against [`super::peer`], which was written apart from the codec.

use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::peer::{close_payload, expected, frame, frame_with_length, read_client};
use super::*;

/// The limit most streams are decoded at, small enough that they pass it.
const SMALL: usize = 40;

/// What a correct server sends.
#[derive(Debug, Clone)]
enum Sent {
    /// A message cut into this many more frames at these places, with a ping after each.
    Message {
        data: MessageData,
        cuts: Vec<prop::sample::Index>,
    },
    Ping(Vec<u8>),
    Pong(Vec<u8>),
}

fn data() -> impl Strategy<Value = MessageData> {
    prop_oneof![
        any::<String>().prop_map(MessageData::Text),
        "[a-é€-₿😀-😏]{0,200}".prop_map(MessageData::Text),
        prop::collection::vec(any::<u8>(), 0..300).prop_map(MessageData::Binary),
    ]
}

fn sent() -> impl Strategy<Value = Sent> {
    let payload = || prop::collection::vec(any::<u8>(), 0..=125);
    prop_oneof![
        4 => (data(), prop::collection::vec(any::<prop::sample::Index>(), 0..5))
            .prop_map(|(data, cuts)| Sent::Message { data, cuts }),
        1 => payload().prop_map(Sent::Ping),
        1 => payload().prop_map(Sent::Pong),
    ]
}

/// The bytes of what was sent, and the events they mean.
fn written(all: &[Sent]) -> (Vec<u8>, Vec<Event>) {
    let mut bytes = Vec::new();
    let mut events = Vec::new();
    for sent in all {
        match sent {
            Sent::Ping(payload) => {
                bytes.extend(frame(PING_FRAME, payload));
                events.push(ping(payload));
            }
            Sent::Pong(payload) => {
                bytes.extend(frame(PONG_FRAME, payload));
                events.push(Event::Pong);
            }
            Sent::Message { data, cuts } => {
                let content = data.as_bytes();
                let mut cuts: Vec<usize> = cuts
                    .iter()
                    .map(|cut| cut.index(content.len() + 1))
                    .collect();
                cuts.sort_unstable();
                let mut opcode = match data {
                    MessageData::Text(_) => 1,
                    MessageData::Binary(_) => 2,
                };
                let mut start = 0;
                for cut in cuts {
                    bytes.extend(frame(opcode, &content[start..cut]));
                    bytes.extend(frame(PING_FRAME, b"between"));
                    events.push(ping(b"between"));
                    opcode = 0;
                    start = cut;
                }
                bytes.extend(frame(0x80 | opcode, &content[start..]));
                events.push(Event::Message(SocketMessage::new(data.clone()).unwrap()));
            }
        }
    }
    (bytes, events)
}

/// Frames that are mostly right: each part is likely what a server sends and sometimes not.
fn suspect_frame() -> impl Strategy<Value = Vec<u8>> {
    let first_byte = prop_oneof![
        12 => prop::sample::select(vec![0x00_u8, 0x80, 0x01, 0x81, 0x02, 0x82, 0x89, 0x8A]),
        1 => Just(0x88),
        1 => any::<u8>(),
    ];
    let payload = prop_oneof![
        6 => "[a-c€😀]{0,6}".prop_map(String::into_bytes),
        1 => prop::collection::vec(any::<u8>(), 0..8),
        1 => (900_u16..5100, "[a-c€]{0,3}")
            .prop_map(|(code, reason)| close_payload(code, reason.as_bytes())),
        1 => Just(vec![b'x'; 130]),
    ];
    let wrong_length = prop_oneof![
        20 => Just(None),
        1 => (prop::sample::select(vec![0_usize, 2, 8]), 0_u64..300).prop_map(Some),
        1 => any::<u64>().prop_map(|length| Some((8, length))),
    ];
    (first_byte, payload, wrong_length).prop_map(|(first_byte, payload, wrong)| match wrong {
        Some((extra, length)) => frame_with_length(first_byte, extra, length, &payload),
        None => frame(first_byte, &payload),
    })
}

/// Makes a data frame open a message when none is and go on with one when one is, so that
/// long runs of fragments happen too. `open` says which, before and after.
fn in_sequence(mut frame: Vec<u8>, open: &mut bool) -> Vec<u8> {
    let opcode = match (frame[0] % 16, *open) {
        (0, false) => 1,
        (0..=2, true) => 0,
        (opcode, _) => opcode,
    };
    frame[0] = frame[0] / 16 * 16 + opcode;
    if opcode <= 2 {
        *open = frame[0] < 128;
    }
    frame
}

/// A stream of them, most in an order that makes sense, cut inside a frame or with a byte
/// changed now and then.
fn suspect_stream() -> impl Strategy<Value = Vec<u8>> {
    let frames = prop::collection::vec((suspect_frame(), prop::bool::weighted(0.95)), 1..16);
    let change = prop::option::weighted(0.2, (any::<prop::sample::Index>(), any::<u8>()));
    let end = prop::option::weighted(0.3, any::<prop::sample::Index>());
    (frames, change, end).prop_map(|(frames, change, end)| {
        let mut open = false;
        let mut bytes = Vec::new();
        for (frame, sensible) in frames {
            bytes.extend(if sensible {
                in_sequence(frame, &mut open)
            } else {
                frame
            });
        }
        if let Some((place, byte)) = change {
            let place = place.index(bytes.len());
            bytes[place] = byte;
        }
        if let Some(end) = end {
            bytes.truncate(end.index(bytes.len()));
        }
        bytes
    })
}

/// `bytes` in pieces of the given sizes, repeated until they run out.
fn pieces<'bytes>(mut bytes: &'bytes [u8], sizes: &[usize]) -> Vec<&'bytes [u8]> {
    let mut pieces = Vec::new();
    for size in sizes.iter().cycle() {
        if bytes.is_empty() {
            break;
        }
        let (piece, rest) = bytes.split_at(bytes.len().min(*size));
        pieces.push(piece);
        bytes = rest;
    }
    pieces
}

fn sizes() -> impl Strategy<Value = Vec<usize>> {
    prop_oneof![
        Just(vec![1]),
        prop::collection::vec(1_usize..12, 1..6),
        prop::collection::vec(1_usize..400, 1..4),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 2000,
        rng_seed: RngSeed::Fixed(0x7773_3131),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Whatever a correct server sends arrives, however it is cut into frames and reads.
    #[test]
    fn any_split_of_a_valid_stream_gives_the_same_events(
        all in prop::collection::vec(sent(), 0..8),
        sizes in sizes(),
    ) {
        let (bytes, events) = written(&all);
        let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
        prop_assert_eq!(decode_pieces(&mut decoder, pieces(&bytes, &sizes)), (events, None));
    }

    /// Streams near the rules' edges give what the decoder written apart says, violation and
    /// all. `decode_pieces` holds every step to the memory limit.
    #[test]
    fn a_suspect_stream_gives_the_events_and_the_violation_it_should(
        bytes in suspect_stream(),
        sizes in sizes(),
    ) {
        let mut decoder = Decoder::new(SMALL);
        prop_assert_eq!(
            decode_pieces(&mut decoder, pieces(&bytes, &sizes)),
            expected(&bytes, SMALL)
        );
    }

    /// So do bytes that are no frames at all.
    #[test]
    fn any_bytes_give_the_events_and_the_violation_they_should(
        bytes in prop::collection::vec(any::<u8>(), 0..200),
        sizes in sizes(),
    ) {
        let mut decoder = Decoder::new(SMALL);
        prop_assert_eq!(
            decode_pieces(&mut decoder, pieces(&bytes, &sizes)),
            expected(&bytes, SMALL)
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 64,
        rng_seed: RngSeed::Fixed(0x7773_3132),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// What we send is the message, read by the reader written apart, and our own decoder
    /// gives it back once those frames are sent the other way.
    #[test]
    fn a_message_we_send_decodes_back(
        start in data(),
        repeats in 1_usize..400,
        sizes in prop::collection::vec(1_usize..50_000, 1..4),
    ) {
        let data = match start {
            MessageData::Text(text) => MessageData::Text(text.repeat(repeats)),
            MessageData::Binary(bytes) => MessageData::Binary(bytes.repeat(repeats)),
        };
        let frames = read_client(&encode(data.clone()));
        let payload: Vec<u8> = frames.iter().flat_map(|frame| frame.payload.clone()).collect();
        prop_assert!(payload == data.as_bytes());
        prop_assert!(frames.iter().all(|frame| frame.payload.len() <= FRAME_BYTES));

        let returned: Vec<u8> = frames
            .iter()
            .flat_map(|sent| frame(sent.first_byte, &sent.payload))
            .collect();
        let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
        let (events, violation) = decode_pieces(&mut decoder, pieces(&returned, &sizes));
        prop_assert_eq!(violation, None);
        prop_assert!(events == [Event::Message(SocketMessage::new(data).unwrap())]);
    }
}
