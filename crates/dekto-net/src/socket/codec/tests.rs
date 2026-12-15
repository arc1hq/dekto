use super::*;

mod peer;
mod properties;

use peer::{close_payload, frame, frame_with_length, read_client};

const HELLO: &[u8] = b"Hello";

/// The first bytes of unfragmented frames.
const WHOLE_TEXT: u8 = 0x81;
const WHOLE_BINARY: u8 = 0x82;
const CLOSE_FRAME: u8 = 0x88;
const PING_FRAME: u8 = 0x89;
const PONG_FRAME: u8 = 0x8A;

/// Everything `bytes` decode to when they arrive at once, at the limit `most`. `None` from
/// the decoder has to mean that it read them all.
fn decode_at(most: usize, bytes: &[u8]) -> (Vec<Event>, Option<Violation>) {
    decode_pieces(&mut Decoder::new(most), [bytes])
}

/// The same for bytes that arrive in `pieces`, with the memory limit checked after each
/// step.
fn decode_pieces<'bytes>(
    decoder: &mut Decoder,
    pieces: impl IntoIterator<Item = &'bytes [u8]>,
) -> (Vec<Event>, Option<Violation>) {
    let mut events = Vec::new();
    for piece in pieces {
        let mut input = piece;
        loop {
            let result = decoder.decode(&mut input);
            assert!(message_memory(decoder) <= decoder.max_message);
            match result {
                Ok(Some(event)) => events.push(event),
                Ok(None) => break,
                Err(violation) => return (events, Some(violation)),
            }
        }
        assert_eq!(input, [], "None means that all of the input was read");
    }
    (events, None)
}

/// The bytes of memory a decoder holds for the message it is joining.
fn message_memory(decoder: &Decoder) -> usize {
    let in_stage = match &decoder.stage {
        Stage::Data { message, .. }
        | Stage::Header(
            Header::Length(Frame::Data { message, .. })
            | Header::LongLength {
                frame: Frame::Data { message, .. },
                ..
            },
        ) => message.capacity(),
        Stage::Header(_) | Stage::Control { .. } | Stage::Closed | Stage::Failed(_) => 0,
    };
    in_stage + decoder.unfinished.as_ref().map_or(0, Joined::capacity)
}

/// What decoding `bytes` breaks, when it breaks at once.
fn violation(bytes: &[u8]) -> Violation {
    let (events, violation) = decode_at(MAX_MESSAGE_BYTES, bytes);
    assert_eq!(events, []);
    violation.unwrap()
}

/// What decoding `bytes` gives, when nothing is wrong with them.
fn events(bytes: &[u8]) -> Vec<Event> {
    let (events, violation) = decode_at(MAX_MESSAGE_BYTES, bytes);
    assert_eq!(violation, None);
    events
}

fn text(text: &str) -> Event {
    Event::Message(SocketMessage::new(MessageData::Text(text.to_owned())).unwrap())
}

fn binary(bytes: &[u8]) -> Event {
    Event::Message(SocketMessage::new(MessageData::Binary(bytes.to_vec())).unwrap())
}

fn ping(payload: &[u8]) -> Event {
    Event::Ping(PingPayload(payload.to_vec()))
}

fn close(code: u16, reason: &str) -> SocketClose {
    SocketClose {
        code: CloseCode::from_server(code).unwrap(),
        reason: CloseReason::new(reason).unwrap(),
    }
}

/// The frames of one message, keyed 1, 2, 3 and so on.
fn encode(data: MessageData) -> Vec<u8> {
    let mut output = Vec::new();
    let mut message = Some(Outgoing::new(SocketMessage::new(data).unwrap()));
    for number in 1_u32.. {
        let Some(outgoing) = message else { break };
        message = outgoing.next_frame(MaskingKey::new(number.to_be_bytes()), &mut output);
    }
    output
}

fn encode_one(control: &Control, key: [u8; 4]) -> Vec<u8> {
    let mut output = Vec::new();
    encode_control(control, MaskingKey::new(key), &mut output);
    output
}

/// The example frames of RFC 6455 §5.7 a server sends, byte for byte.
#[test]
fn rfc_5_7_a_servers_example_frames_decode() {
    assert_eq!(events(b"\x81\x05\x48\x65\x6c\x6c\x6f"), [text("Hello")]);
    assert_eq!(
        events(b"\x01\x03\x48\x65\x6c\x80\x02\x6c\x6f"),
        [text("Hello")]
    );
    assert_eq!(events(b"\x89\x05\x48\x65\x6c\x6c\x6f"), [ping(HELLO)]);
    assert_eq!(events(b"\x8a\x05\x48\x65\x6c\x6c\x6f"), [Event::Pong]);
    let medium = [7; 256];
    assert_eq!(
        events(&[b"\x82\x7E\x01\x00", medium.as_slice()].concat()),
        [binary(&medium)]
    );
    let long = vec![7; 65_536];
    assert_eq!(
        events(&[b"\x82\x7F\x00\x00\x00\x00\x00\x01\x00\x00", long.as_slice()].concat()),
        [binary(&long)]
    );
}

/// The example frames of RFC 6455 §5.7 a client sends: `Hello` as a masked text and as the
/// pong that answers the ping above, both with the RFC's key.
#[test]
fn rfc_5_7_a_clients_example_frames_are_what_we_send() {
    let key = [0x37, 0xfa, 0x21, 0x3d];
    let mut output = Vec::new();
    let message = SocketMessage::new(MessageData::Text("Hello".to_owned())).unwrap();
    assert!(
        Outgoing::new(message)
            .next_frame(MaskingKey::new(key), &mut output)
            .is_none()
    );
    assert_eq!(output, b"\x81\x85\x37\xfa\x21\x3d\x7f\x9f\x4d\x51\x58");
    let pong = Control::Pong(PingPayload(HELLO.to_vec()));
    assert_eq!(
        encode_one(&pong, key),
        b"\x8a\x85\x37\xfa\x21\x3d\x7f\x9f\x4d\x51\x58"
    );
}

/// §5.2, and WPT extended-payload-length: both sides of each length form.
#[test]
fn rfc_5_2_messages_decode_at_the_edges_of_each_length_form() {
    for length in [0, 1, 125, 126, 127, 65_535, 65_536] {
        let payload = vec![b'a'; length];
        assert_eq!(
            events(&frame(WHOLE_TEXT, &payload)),
            [text(&"a".repeat(length))],
            "{length}"
        );
    }
}

#[test]
fn rfc_5_1_a_masked_frame_is_refused_from_its_second_byte() {
    assert_eq!(
        violation(b"\x81\x85\x37\xfa\x21\x3d\x7f\x9f\x4d\x51\x58"),
        Violation::Masked
    );
    assert_eq!(violation(&[WHOLE_TEXT, 0x80]), Violation::Masked);
}

/// The first byte alone decides these, so they do not wait for a second.
#[test]
fn rfc_5_2_reserved_bits_and_opcodes_are_refused_from_the_first_byte() {
    for bit in [0x40, 0x20, 0x10] {
        for opcode in [TEXT, BINARY, CLOSE, PING, PONG] {
            assert_eq!(violation(&[FIN | bit | opcode]), Violation::ReservedBits);
        }
    }
    for opcode in (0x3..=0x7).chain(0xB..=0xF) {
        for fin in [FIN, 0] {
            assert_eq!(violation(&[fin | opcode]), Violation::UnknownOpcode);
        }
    }
}

#[test]
fn rfc_5_2_a_length_in_more_bytes_than_it_needs_is_refused() {
    for (extra, length) in [(2, 0), (2, 125), (8, 125), (8, 65_535)] {
        assert_eq!(
            violation(&frame_with_length(WHOLE_BINARY, extra, length, &[])),
            Violation::PaddedLength,
            "{length} in {extra} bytes"
        );
    }
}

#[test]
fn rfc_5_5_a_control_frame_is_whole_and_short() {
    for opcode in [CLOSE, PING, PONG] {
        assert_eq!(violation(&[opcode]), Violation::FragmentedControl);
        // The second byte decides, not the length after it.
        assert_eq!(violation(&[FIN | opcode, 126]), Violation::LongControl);
        assert_eq!(violation(&[FIN | opcode, 127]), Violation::LongControl);
    }
    assert_eq!(events(&frame(PING_FRAME, &[9; 125])), [ping(&[9; 125])]);
    assert_eq!(events(&frame(PING_FRAME, &[])), [ping(&[])]);
}

/// §5.4: control frames may come between a message's fragments, another message may not.
#[test]
fn rfc_5_4_fragments_join_around_control_frames() {
    let stream = [
        frame(TEXT, b"one "),
        frame(PING_FRAME, b"p"),
        frame(CONTINUATION, &[]),
        frame(PONG_FRAME, &[]),
        frame(CONTINUATION, b"two"),
        frame(FIN | CONTINUATION, &[]),
        frame(WHOLE_BINARY, &[0xFF]),
    ]
    .concat();
    assert_eq!(
        events(&stream),
        [ping(b"p"), Event::Pong, text("one two"), binary(&[0xFF])]
    );
}

#[test]
fn rfc_5_4_a_fragment_out_of_place_is_refused() {
    assert_eq!(violation(&[CONTINUATION]), Violation::StrayContinuation);
    assert_eq!(
        violation(&[FIN | CONTINUATION]),
        Violation::StrayContinuation
    );
    for opcode in [TEXT, BINARY] {
        for fin in [FIN, 0] {
            let stream = [frame(TEXT, b"one"), vec![fin | opcode]].concat();
            assert_eq!(violation(&stream), Violation::InterruptedMessage);
        }
    }
    // A finished message leaves nothing to go on with.
    let stream = [frame(WHOLE_TEXT, b"one"), vec![CONTINUATION]].concat();
    assert_eq!(
        decode_at(MAX_MESSAGE_BYTES, &stream),
        (vec![text("one")], Some(Violation::StrayContinuation))
    );
}

/// §8.1, §5.6: the check runs across fragments, so a character may be cut anywhere, and a
/// wrong byte fails before the rest of its frame arrives.
#[test]
fn rfc_8_1_text_is_checked_as_it_arrives() {
    let word = "aé€😀z";
    for cut in 0..=word.len() {
        let (start, end) = word.as_bytes().split_at(cut);
        let stream = [frame(TEXT, start), frame(FIN | CONTINUATION, end)].concat();
        assert_eq!(events(&stream), [text(word)], "cut at {cut}");
    }
    // One byte to a frame.
    let mut stream = frame(TEXT, &[]);
    for byte in word.as_bytes() {
        stream.extend(frame(CONTINUATION, &[*byte]));
    }
    stream.extend(frame(FIN | CONTINUATION, &[]));
    assert_eq!(events(&stream), [text(word)]);

    for wrong in [
        // A lone continuation byte, an overlong form, a surrogate, past U+10FFFF, a byte
        // UTF-8 never has, and a character broken by the next one.
        &b"\x80"[..],
        b"\xC0\xAF",
        b"\xE0\x80",
        b"\xED\xA0",
        b"\xF4\x90",
        b"\xFF",
        b"\xE2\x82a",
    ] {
        let mut unfinished = frame_with_length(WHOLE_TEXT, 0, 100, b"ok");
        unfinished.extend_from_slice(wrong);
        assert_eq!(violation(&unfinished), Violation::NotUtf8, "{wrong:x?}");
        for cut in 1..wrong.len() {
            let (start, end) = wrong.split_at(cut);
            let stream = [frame(TEXT, start), frame(CONTINUATION, end)].concat();
            assert_eq!(
                violation(&stream),
                Violation::NotUtf8,
                "{wrong:x?} at {cut}"
            );
        }
    }
    // The message ends inside a character.
    assert_eq!(
        violation(&frame(WHOLE_TEXT, b"\xF0\x9F\x98")),
        Violation::NotUtf8
    );
    // Binary is never checked.
    assert_eq!(events(&frame(WHOLE_BINARY, b"\xFF")), [binary(b"\xFF")]);
}

/// §5.5.1, §7.1.5, and WPT stream/tentative/remote-close.
#[test]
fn rfc_5_5_1_a_close_frame_says_nothing_or_a_code_and_a_reason() {
    assert_eq!(events(&frame(CLOSE_FRAME, &[])), [Event::Close(None)]);
    for (code, reason) in [(1000, ""), (4000, "robot"), (4000, "ロボット")] {
        let payload = close_payload(code, reason.as_bytes());
        assert_eq!(
            events(&frame(CLOSE_FRAME, &payload)),
            [Event::Close(Some(close(code, reason)))]
        );
    }
    let longest = "r".repeat(123);
    assert_eq!(
        events(&frame(
            CLOSE_FRAME,
            &close_payload(1001, longest.as_bytes())
        )),
        [Event::Close(Some(close(1001, &longest)))]
    );
}

#[test]
fn rfc_7_4_a_broken_close_frame_is_refused() {
    assert_eq!(
        violation(&frame(CLOSE_FRAME, &[3])),
        Violation::HalfCloseCode
    );
    for code in [0, 999, 1004, 1005, 1006, 1015, 1016, 2999, 5000, u16::MAX] {
        assert_eq!(
            violation(&frame(CLOSE_FRAME, &close_payload(code, b""))),
            Violation::ForbiddenCloseCode,
            "{code}"
        );
    }
    // Cut off at the end counts too: nothing can complete it.
    for reason in [&b"\xFF"[..], b"ok\xE2\x82"] {
        assert_eq!(
            violation(&frame(CLOSE_FRAME, &close_payload(1000, reason))),
            Violation::NotUtf8
        );
    }
}

/// §5.5.1, and WPT closing-handshake/004: what follows a close frame is not looked at.
#[test]
fn rfc_5_5_1_nothing_after_a_close_frame_counts() {
    let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
    let stream = [
        frame(TEXT, b"half"),
        frame(CLOSE_FRAME, &close_payload(1001, b"PASS")),
        frame(WHOLE_TEXT, b"late"),
        vec![0xFF; 40],
    ]
    .concat();
    let close = Event::Close(Some(close(1001, "PASS")));
    assert_eq!(
        decode_pieces(&mut decoder, [&stream[..]]),
        (vec![close], None)
    );
    assert_eq!(message_memory(&decoder), 0, "the half message is dropped");
    assert_eq!(
        decode_pieces(&mut decoder, [&[0xFF; 9][..]]),
        (vec![], None)
    );
}

#[test]
fn a_violation_is_final_and_drops_what_was_joined() {
    let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
    let stream = [frame(BINARY, &[1; 64]), vec![0xFF]].concat();
    let failed = (vec![], Some(Violation::ReservedBits));
    assert_eq!(decode_pieces(&mut decoder, [&stream[..]]), failed);
    assert_eq!(message_memory(&decoder), 0);
    let fine = frame(WHOLE_TEXT, HELLO);
    assert_eq!(decode_pieces(&mut decoder, [&fine[..]]), failed);
}

/// A caller whose app is behind stops between messages and keeps the rest of its input.
#[test]
fn one_call_stops_after_one_event() {
    let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
    let second = frame(WHOLE_TEXT, b"two");
    let stream = [frame(WHOLE_TEXT, b"one"), second.clone()].concat();
    let mut input = &stream[..];
    assert_eq!(decoder.decode(&mut input), Ok(Some(text("one"))));
    assert_eq!(input, second);
    assert_eq!(decoder.decode(&mut input), Ok(Some(text("two"))));
    assert_eq!(decoder.decode(&mut input), Ok(None));
}

/// §10.4. The header alone decides, whatever it announces, so no byte of such a message is
/// ever held. 2^63 has the top bit set, which §5.2 forbids; it is refused as too big.
#[test]
fn rfc_10_4_a_message_over_the_limit_is_refused_at_its_header() {
    for length in [MAX_MESSAGE_BYTES as u64 + 1, 1 << 32, 1 << 63, u64::MAX] {
        for opcode in [WHOLE_BINARY, TEXT] {
            assert_eq!(
                violation(&frame_with_length(opcode, 8, length, &[])),
                Violation::TooBig,
                "{length}"
            );
        }
    }
    // The limit is the message's, so fragments that fit one by one are refused too.
    let stream = [
        frame(BINARY, &[0; 6]),
        frame(PING_FRAME, &[0; 100]),
        frame(CONTINUATION, &[0; 4]),
        frame_with_length(FIN | CONTINUATION, 0, 1, &[]),
    ]
    .concat();
    let refused = (vec![ping(&[0; 100])], Some(Violation::TooBig));
    assert_eq!(decode_at(10, &stream), refused);
    let fits = (vec![ping(&[0; 100])], None);
    assert_eq!(decode_at(11, &stream), fits);
    assert_eq!(decode_at(10, &stream[..stream.len() - 2]), fits);
    // A text's cut character counts as well.
    let stream = [frame(TEXT, b"\xE2\x82"), frame(CONTINUATION, b"\xAC")].concat();
    assert_eq!(decode_at(2, &stream), (vec![], Some(Violation::TooBig)));
    assert_eq!(decode_at(3, &stream), (vec![], None));
}

#[test]
fn the_decoders_limit_never_passes_the_one_of_a_message() {
    assert_eq!(Decoder::new(usize::MAX).max_message, MAX_MESSAGE_BYTES);
}

#[test]
fn a_message_of_exactly_the_limit_is_received_in_no_more_memory_than_that() {
    let header = frame_with_length(WHOLE_TEXT, 8, MAX_MESSAGE_BYTES as u64, &[]);
    let read = vec![b'a'; 60_000];
    let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
    let nothing = (vec![], None);
    assert_eq!(decode_pieces(&mut decoder, [&header[..]]), nothing);
    assert_eq!(
        message_memory(&decoder),
        0,
        "an announced length allocates nothing"
    );
    assert_eq!(decode_pieces(&mut decoder, [&b"abc"[..]]), nothing);
    assert_eq!(message_memory(&decoder), 3);
    let mut left = MAX_MESSAGE_BYTES - 3;
    while left > read.len() {
        assert_eq!(decode_pieces(&mut decoder, [&read[..]]), nothing);
        left -= read.len();
    }
    let (events, violation) = decode_pieces(&mut decoder, [&read[..left]]);
    assert_eq!(violation, None);
    let [Event::Message(message)] = &events[..] else {
        panic!("one message: {events:?}");
    };
    assert_eq!(message.data().as_bytes().len(), MAX_MESSAGE_BYTES);
}

/// A flood of empty fragments costs its sender bytes and this end nothing.
#[test]
fn empty_fragments_hold_no_memory() {
    let mut decoder = Decoder::new(MAX_MESSAGE_BYTES);
    let flood = [frame(BINARY, &[]), frame(CONTINUATION, &[]).repeat(10_000)].concat();
    assert_eq!(decode_pieces(&mut decoder, [&flood[..]]), (vec![], None));
    assert_eq!(message_memory(&decoder), 0);
}

/// §7.4.1: 1007 for text that is not UTF-8, 1009 for a message too big, 1002 for the rest.
#[test]
fn rfc_7_4_1_each_violation_has_its_close_code_and_error() {
    for (violation, code, error) in [
        (Violation::NotUtf8, 1007, HttpError::Protocol),
        (Violation::TooBig, 1009, HttpError::TooLarge),
        (Violation::ReservedBits, 1002, HttpError::Protocol),
        (Violation::UnknownOpcode, 1002, HttpError::Protocol),
        (Violation::Masked, 1002, HttpError::Protocol),
        (Violation::FragmentedControl, 1002, HttpError::Protocol),
        (Violation::LongControl, 1002, HttpError::Protocol),
        (Violation::PaddedLength, 1002, HttpError::Protocol),
        (Violation::StrayContinuation, 1002, HttpError::Protocol),
        (Violation::InterruptedMessage, 1002, HttpError::Protocol),
        (Violation::HalfCloseCode, 1002, HttpError::Protocol),
        (Violation::ForbiddenCloseCode, 1002, HttpError::Protocol),
    ] {
        assert_eq!(
            (violation.close_code().get(), violation.error()),
            (code, error),
            "{violation:?}"
        );
    }
}

/// §5.4, §5.3: a long message goes out in fragments with a key each, and a short one or an
/// empty one is a single frame (WPT Send-0byte-data, Send-65K-data).
#[test]
fn rfc_5_4_a_message_is_sent_in_frames_of_limited_size() {
    assert_eq!(FRAME_BYTES, 32 * 1024);
    for (length, frames) in [
        (0, vec![(WHOLE_BINARY, 0)]),
        (125, vec![(WHOLE_BINARY, 125)]),
        (126, vec![(WHOLE_BINARY, 126)]),
        (FRAME_BYTES, vec![(WHOLE_BINARY, FRAME_BYTES)]),
        (
            FRAME_BYTES + 1,
            vec![(BINARY, FRAME_BYTES), (FIN | CONTINUATION, 1)],
        ),
        (
            3 * FRAME_BYTES,
            vec![
                (BINARY, FRAME_BYTES),
                (CONTINUATION, FRAME_BYTES),
                (FIN | CONTINUATION, FRAME_BYTES),
            ],
        ),
    ] {
        let sent = read_client(&encode(MessageData::Binary(vec![5; length])));
        let shape: Vec<(u8, usize)> = sent
            .iter()
            .map(|frame| (frame.first_byte, frame.payload.len()))
            .collect();
        assert_eq!(shape, frames, "{length}");
        for (frame, number) in sent.iter().zip(1_u32..) {
            assert_eq!(frame.key, number.to_be_bytes());
        }
    }
    let sent = read_client(&encode(MessageData::Text(String::new())));
    assert_eq!(sent[0].first_byte, WHOLE_TEXT);
}

#[test]
fn rfc_5_5_control_frames_are_sent_whole() {
    let payload_of = |control: &Control| {
        let mut frames = read_client(&encode_one(control, [1, 2, 3, 4]));
        assert_eq!(frames.len(), 1);
        let frame = frames.remove(0);
        (frame.first_byte, frame.payload)
    };
    assert_eq!(payload_of(&Control::Ping), (PING_FRAME, vec![]));
    let longest = Control::Pong(PingPayload(vec![7; 125]));
    assert_eq!(payload_of(&longest), (PONG_FRAME, vec![7; 125]));
    assert_eq!(payload_of(&Control::Close(None)), (CLOSE_FRAME, vec![]));
    let reason = "r".repeat(123);
    assert_eq!(
        payload_of(&Control::Close(Some(close(1000, &reason)))),
        (CLOSE_FRAME, close_payload(1000, reason.as_bytes()))
    );
}

#[test]
fn debug_shows_no_content() {
    let message = SocketMessage::new(MessageData::Text("secret".to_owned())).unwrap();
    let shown = format!("{:?}", Outgoing::new(message.clone()));
    assert!(!shown.contains("secret"), "{shown}");
    let shown = format!("{:?}", Event::Message(message));
    assert!(!shown.contains("secret"), "{shown}");
}
