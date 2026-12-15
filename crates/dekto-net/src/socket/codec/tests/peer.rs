//! The server's side of the protocol, written again from RFC 6455 §5 without the codec: a
//! frame writer, a reader of masked frames, and a decoder that looks at all the bytes at
//! once. It shares only the result types, so a misreading of the RFC would have to be made
//! twice to go unnoticed.

use dekto_core::socket::{CloseCode, CloseReason, MessageData, SocketClose, SocketMessage};

use super::super::{Event, PingPayload, Violation};

/// One frame as a server sends it, its length in the form `extra` says: 0, 2 or 8 bytes
/// after the second one.
pub(super) fn frame_with_length(
    first_byte: u8,
    extra: usize,
    length: u64,
    payload: &[u8],
) -> Vec<u8> {
    let wide = length.to_be_bytes();
    let mut bytes = vec![
        first_byte,
        match extra {
            0 => wide[7],
            2 => 126,
            8 => 127,
            _ => panic!("no such length form"),
        },
    ];
    bytes.extend_from_slice(&wide[8 - extra..]);
    bytes.extend_from_slice(payload);
    bytes
}

/// One frame as a server sends it.
pub(super) fn frame(first_byte: u8, payload: &[u8]) -> Vec<u8> {
    let extra = match payload.len() {
        0..=125 => 0,
        126..=65_535 => 2,
        _ => 8,
    };
    frame_with_length(first_byte, extra, payload.len() as u64, payload)
}

/// A close frame's payload.
pub(super) fn close_payload(code: u16, reason: &[u8]) -> Vec<u8> {
    [&code.to_be_bytes(), reason].concat()
}

/// One frame of a client, unmasked.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ClientFrame {
    pub(super) first_byte: u8,
    pub(super) key: [u8; 4],
    pub(super) payload: Vec<u8>,
}

/// Reads a client's frames, each of which has to be masked and whole.
pub(super) fn read_client(bytes: &[u8]) -> Vec<ClientFrame> {
    let mut frames = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let first_byte = bytes[at];
        assert!(bytes[at + 1] >= 128, "a client's frame has to be masked");
        let mut length = usize::from(bytes[at + 1] - 128);
        at += 2;
        let extra = match length {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        if extra > 0 {
            length = bytes[at..at + extra]
                .iter()
                .fold(0, |value, byte| value * 256 + usize::from(*byte));
            at += extra;
        }
        let key: [u8; 4] = bytes[at..at + 4].try_into().unwrap();
        at += 4;
        let payload = (0..length)
            .map(|index| bytes[at + index] ^ key[index % 4])
            .collect();
        at += length;
        frames.push(ClientFrame {
            first_byte,
            key,
            payload,
        });
    }
    frames
}

/// What a decoder with the limit `most` has to make of `bytes`, which may stop anywhere:
/// every event, and the violation that ends them if there is one.
pub(super) fn expected(bytes: &[u8], most: usize) -> (Vec<Event>, Option<Violation>) {
    let mut events = Vec::new();
    let violation = read_all(bytes, most, &mut events).err();
    (events, violation)
}

/// Reads until the bytes run out, which is not an error.
fn read_all(bytes: &[u8], most: usize, events: &mut Vec<Event>) -> Result<(), Violation> {
    let mut at = 0;
    // The opcode and bytes of the message that fragments are being added to.
    let mut open: Option<(u8, Vec<u8>)> = None;
    while let Some(&first) = bytes.get(at) {
        if first & 0b0111_0000 != 0 {
            return Err(Violation::ReservedBits);
        }
        let last = first >= 128;
        let opcode = first % 16;
        match opcode {
            0 if open.is_none() => return Err(Violation::StrayContinuation),
            1 | 2 if open.is_some() => return Err(Violation::InterruptedMessage),
            8..=10 if !last => return Err(Violation::FragmentedControl),
            3..=7 | 11.. => return Err(Violation::UnknownOpcode),
            _ => {}
        }
        let Some(&second) = bytes.get(at + 1) else {
            return Ok(());
        };
        if second >= 128 {
            return Err(Violation::Masked);
        }
        if opcode >= 8 && second > 125 {
            return Err(Violation::LongControl);
        }
        at += 2;
        let extra = match second {
            126 => 2,
            127 => 8,
            _ => 0,
        };
        let mut length = u128::from(second);
        if extra > 0 {
            let Some(written) = bytes.get(at..at + extra) else {
                return Ok(());
            };
            length = written
                .iter()
                .fold(0, |value, byte| value * 256 + u128::from(*byte));
            if length <= if extra == 2 { 125 } else { 65_535 } {
                return Err(Violation::PaddedLength);
            }
            at += extra;
        }
        let joined = open.as_ref().map_or(0, |(_, joined)| joined.len());
        if opcode < 8 && joined as u128 + length > most as u128 {
            return Err(Violation::TooBig);
        }
        let length = usize::try_from(length).unwrap();
        let payload = &bytes[at..bytes.len().min(at + length)];
        let whole = payload.len() == length;
        at += payload.len();
        if opcode < 8 {
            let (kind, mut message) = open.take().unwrap_or((opcode, Vec::new()));
            message.extend_from_slice(payload);
            let done = last && whole;
            if kind == 1
                && let Err(error) = std::str::from_utf8(&message)
                && (done || error.error_len().is_some())
            {
                return Err(Violation::NotUtf8);
            }
            if done {
                let data = if kind == 1 {
                    MessageData::Text(String::from_utf8(message).unwrap())
                } else {
                    MessageData::Binary(message)
                };
                events.push(Event::Message(SocketMessage::new(data).unwrap()));
            } else {
                open = Some((kind, message));
            }
        }
        if !whole {
            return Ok(());
        }
        match opcode {
            8 => {
                events.push(Event::Close(read_close(payload)?));
                return Ok(());
            }
            9 => events.push(Event::Ping(PingPayload(payload.to_vec()))),
            10 => events.push(Event::Pong),
            _ => {}
        }
    }
    Ok(())
}

fn read_close(payload: &[u8]) -> Result<Option<SocketClose>, Violation> {
    if payload.is_empty() {
        return Ok(None);
    }
    if payload.len() == 1 {
        return Err(Violation::HalfCloseCode);
    }
    let code = u16::from(payload[0]) * 256 + u16::from(payload[1]);
    if code < 1000
        || [1004, 1005, 1006].contains(&code)
        || (1015..3000).contains(&code)
        || code > 4999
    {
        return Err(Violation::ForbiddenCloseCode);
    }
    let reason = std::str::from_utf8(&payload[2..]).map_err(|_| Violation::NotUtf8)?;
    Ok(Some(SocketClose {
        code: CloseCode::from_server(code).unwrap(),
        reason: CloseReason::new(reason).unwrap(),
    }))
}
