//! RFC 6455 framing, the half a client needs: [`Decoder`] takes a server's frames apart and
//! joins messages from their fragments, and [`Outgoing`] and [`encode_control`] write masked
//! ones. No extension is ever agreed, so every reserved bit is an error.

use dekto_core::http::HttpError;
use dekto_core::socket::{
    CloseCode, CloseReason, MAX_MESSAGE_BYTES, MessageData, SocketClose, SocketMessage,
};

mod joined;
#[cfg(test)]
mod tests;

use joined::Joined;

/// Most message bytes in one frame this client sends. A longer message goes out in
/// fragments, so a pong or a close waits for at most this much of it, and no more than this
/// is ever copied to be masked.
pub(crate) const FRAME_BYTES: usize = 32 * 1024;

/// Most payload bytes in a control frame (§5.5), and the longest length a frame's second
/// byte holds itself (§5.2).
const MAX_CONTROL_BYTES: usize = 125;

/// The first byte's bits (§5.2).
const FIN: u8 = 0x80;
const RESERVED: u8 = 0x70;
const OPCODE: u8 = 0x0F;

/// The second byte's bits (§5.2).
const MASKED: u8 = 0x80;
const LENGTH: u8 = 0x7F;

/// Second-byte lengths that announce a 16-bit and a 64-bit one (§5.2).
const LENGTH_16: u8 = 126;
const LENGTH_64: u8 = 127;

/// Opcodes (§11.8). Every other one is reserved.
const CONTINUATION: u8 = 0x0;
const TEXT: u8 = 0x1;
const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xA;

/// The rule a server's bytes broke. Each ends the connection: this client sends a close
/// frame with [`Violation::close_code`], and the app gets [`Violation::error`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Violation {
    /// A reserved bit is set although no extension was agreed (§5.2).
    ReservedBits,
    /// An opcode with no meaning (§5.2).
    UnknownOpcode,
    /// A masked frame, which only a client sends (§5.1).
    Masked,
    /// A ping, pong or close that is not its own last fragment (§5.5).
    FragmentedControl,
    /// A ping, pong or close of more than 125 bytes (§5.5).
    LongControl,
    /// A length not written in the fewest bytes (§5.2).
    PaddedLength,
    /// A continuation frame with no message to go on with (§5.4).
    StrayContinuation,
    /// A text or binary frame inside another message (§5.4).
    InterruptedMessage,
    /// A close frame with half a code (§5.5.1).
    HalfCloseCode,
    /// A close code that may not be in a frame (§7.4).
    ForbiddenCloseCode,
    /// A text message or a close reason that is not UTF-8 (§8.1).
    NotUtf8,
    /// A message over the limit (§10.4), judged from its length before its bytes arrive.
    TooBig,
}

impl Violation {
    /// The code of the close frame that answers it (§7.4.1).
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 answers with it"))]
    pub(crate) const fn close_code(self) -> CloseCode {
        match self {
            Self::NotUtf8 => CloseCode::INVALID_DATA,
            Self::TooBig => CloseCode::TOO_BIG,
            Self::ReservedBits
            | Self::UnknownOpcode
            | Self::Masked
            | Self::FragmentedControl
            | Self::LongControl
            | Self::PaddedLength
            | Self::StrayContinuation
            | Self::InterruptedMessage
            | Self::HalfCloseCode
            | Self::ForbiddenCloseCode => CloseCode::PROTOCOL_ERROR,
        }
    }

    /// The failure the app sees.
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 ends the socket with it"))]
    pub(crate) const fn error(self) -> HttpError {
        match self {
            Self::TooBig => HttpError::TooLarge,
            Self::ReservedBits
            | Self::UnknownOpcode
            | Self::Masked
            | Self::FragmentedControl
            | Self::LongControl
            | Self::PaddedLength
            | Self::StrayContinuation
            | Self::InterruptedMessage
            | Self::HalfCloseCode
            | Self::ForbiddenCloseCode
            | Self::NotUtf8 => HttpError::Protocol,
        }
    }
}

/// A ping's payload, at most 125 bytes, which its pong has to repeat (§5.5.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PingPayload(Vec<u8>);

/// What a server sent, complete.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// A message, its fragments joined.
    Message(SocketMessage),
    /// A ping, to be answered with a pong.
    Ping(PingPayload),
    /// A pong, asked for or not. Its payload says nothing this client needs.
    Pong,
    /// The server's close frame. Whatever follows it is ignored (§5.5.1).
    Close(Option<SocketClose>),
}

/// The control frames.
#[derive(Debug, Clone, Copy)]
enum ControlKind {
    Close,
    Ping,
    Pong,
}

/// A frame whose first byte has been read. A data frame holds the message it adds to, so
/// there is no data frame without one.
enum Frame {
    Data { message: Joined, last: bool },
    Control(ControlKind),
}

/// Where in a frame's header the decoder stands.
enum Header {
    /// Before the first byte.
    Start,
    /// After it.
    Length(Frame),
    /// Inside an extended length, the most significant byte first.
    LongLength {
        frame: Frame,
        /// The bytes of it still to come.
        missing: u8,
        read: u64,
        /// The smallest length that needs this many bytes.
        least: u64,
    },
}

/// Where in the byte stream the decoder stands.
enum Stage {
    /// Before or inside a frame's header.
    Header(Header),
    /// Inside a data frame's payload, with this much of it still to come.
    Data {
        message: Joined,
        last: bool,
        left: usize,
    },
    /// Inside a control frame's payload, with this much of it still to come.
    Control {
        kind: ControlKind,
        payload: Vec<u8>,
        left: usize,
    },
    /// After the close frame.
    Closed,
    /// After a violation.
    Failed(Violation),
}

/// Takes a server's bytes apart into [`Event`]s, however they were split on the way.
///
/// It holds the message being joined, at most the limit it was made with, and at most one
/// control frame's payload beside it. Both grow only as their bytes arrive.
pub(crate) struct Decoder {
    max_message: usize,
    stage: Stage,
    /// A message with fragments still to come, while no data frame is being read.
    unfinished: Option<Joined>,
}

impl Decoder {
    /// A decoder for the bytes after the upgrade's head, accepting messages of at most
    /// `max_message` bytes or [`MAX_MESSAGE_BYTES`], whichever is less.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "ws-2 reads a socket through it")
    )]
    pub(crate) fn new(max_message: usize) -> Self {
        Self {
            max_message: max_message.min(MAX_MESSAGE_BYTES),
            stage: Stage::Header(Header::Start),
            unfinished: None,
        }
    }

    /// Reads from the front of `input` up to the end of the next event and leaves the rest,
    /// so a caller whose app is behind can stop between any two messages. `None` means all
    /// of `input` was read and the next event needs more.
    ///
    /// After [`Event::Close`] every later byte is read and ignored.
    ///
    /// # Errors
    /// The first [`Violation`], as soon as the bytes show it: what an earlier byte decides
    /// does not wait for a later one. What was joined so far is dropped, and every later call
    /// returns the same violation.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "ws-2 reads a socket through it")
    )]
    pub(crate) fn decode(&mut self, input: &mut &[u8]) -> Result<Option<Event>, Violation> {
        loop {
            match std::mem::replace(&mut self.stage, Stage::Header(Header::Start)) {
                Stage::Failed(violation) => return self.fail(violation),
                Stage::Closed => {
                    *input = &[];
                    self.stage = Stage::Closed;
                    return Ok(None);
                }
                Stage::Data {
                    mut message,
                    last,
                    left,
                } => {
                    let piece = take(input, left);
                    if let Err(violation) = message.push(piece, self.max_message) {
                        return self.fail(violation);
                    }
                    let left = left - piece.len();
                    if left > 0 {
                        self.stage = Stage::Data {
                            message,
                            last,
                            left,
                        };
                        return Ok(None);
                    }
                    if last {
                        return match message.finish() {
                            Ok(message) => Ok(Some(Event::Message(message))),
                            Err(violation) => self.fail(violation),
                        };
                    }
                    self.unfinished = Some(message);
                }
                Stage::Control {
                    kind,
                    mut payload,
                    left,
                } => {
                    let piece = take(input, left);
                    payload.extend_from_slice(piece);
                    let left = left - piece.len();
                    if left > 0 {
                        self.stage = Stage::Control {
                            kind,
                            payload,
                            left,
                        };
                        return Ok(None);
                    }
                    return self.control(kind, payload);
                }
                Stage::Header(header) => {
                    let Some((&byte, rest)) = input.split_first() else {
                        self.stage = Stage::Header(header);
                        return Ok(None);
                    };
                    *input = rest;
                    match self.header(header, byte) {
                        Ok(stage) => self.stage = stage,
                        Err(violation) => return self.fail(violation),
                    }
                }
            }
        }
    }

    /// Ends the decoding for good.
    fn fail(&mut self, violation: Violation) -> Result<Option<Event>, Violation> {
        self.unfinished = None;
        self.stage = Stage::Failed(violation);
        Err(violation)
    }

    /// The stage after one more byte of a frame's header.
    fn header(&mut self, header: Header, byte: u8) -> Result<Stage, Violation> {
        match header {
            Header::Start => {
                let frame = self.first_byte(byte)?;
                Ok(Stage::Header(Header::Length(frame)))
            }
            Header::Length(frame) => {
                if byte & MASKED != 0 {
                    return Err(Violation::Masked);
                }
                let (missing, least) = match byte & LENGTH {
                    LENGTH_16 => (2, u64::from(LENGTH_16)),
                    LENGTH_64 => (8, u64::from(u16::MAX) + 1),
                    length => return self.payload(frame, u64::from(length)),
                };
                if matches!(frame, Frame::Control(_)) {
                    return Err(Violation::LongControl);
                }
                Ok(Stage::Header(Header::LongLength {
                    frame,
                    missing,
                    read: 0,
                    least,
                }))
            }
            Header::LongLength {
                frame,
                missing,
                read,
                least,
            } => {
                let read = read << 8 | u64::from(byte);
                if missing > 1 {
                    return Ok(Stage::Header(Header::LongLength {
                        frame,
                        missing: missing - 1,
                        read,
                        least,
                    }));
                }
                if read < least {
                    return Err(Violation::PaddedLength);
                }
                self.payload(frame, read)
            }
        }
    }

    /// What a frame's first byte opens (§5.2, §5.4, §5.5).
    fn first_byte(&mut self, byte: u8) -> Result<Frame, Violation> {
        if byte & RESERVED != 0 {
            return Err(Violation::ReservedBits);
        }
        let last = byte & FIN != 0;
        let control = |kind| {
            if last {
                Ok(Frame::Control(kind))
            } else {
                Err(Violation::FragmentedControl)
            }
        };
        let message = match byte & OPCODE {
            CONTINUATION => self.unfinished.take().ok_or(Violation::StrayContinuation)?,
            TEXT | BINARY if self.unfinished.is_some() => {
                return Err(Violation::InterruptedMessage);
            }
            TEXT => Joined::text(),
            BINARY => Joined::binary(),
            CLOSE => return control(ControlKind::Close),
            PING => return control(ControlKind::Ping),
            PONG => return control(ControlKind::Pong),
            _ => return Err(Violation::UnknownOpcode),
        };
        Ok(Frame::Data { message, last })
    }

    /// A frame's payload of `length` bytes, refused here when it takes its message over the
    /// limit. That covers a length with its top bit set too, which §5.2 forbids: it is too
    /// big whatever else it is.
    fn payload(&self, frame: Frame, length: u64) -> Result<Stage, Violation> {
        match frame {
            Frame::Data { message, last } => {
                let room = self.max_message - message.len();
                match usize::try_from(length) {
                    Ok(left) if left <= room => Ok(Stage::Data {
                        message,
                        last,
                        left,
                    }),
                    _ => Err(Violation::TooBig),
                }
            }
            Frame::Control(kind) => match usize::try_from(length) {
                Ok(left) if left <= MAX_CONTROL_BYTES => Ok(Stage::Control {
                    kind,
                    payload: Vec::new(),
                    left,
                }),
                _ => Err(Violation::LongControl),
            },
        }
    }

    /// The event of a complete control frame.
    fn control(&mut self, kind: ControlKind, payload: Vec<u8>) -> Result<Option<Event>, Violation> {
        match kind {
            ControlKind::Ping => Ok(Some(Event::Ping(PingPayload(payload)))),
            ControlKind::Pong => Ok(Some(Event::Pong)),
            ControlKind::Close => match read_close(&payload) {
                Ok(close) => {
                    self.unfinished = None;
                    self.stage = Stage::Closed;
                    Ok(Some(Event::Close(close)))
                }
                Err(violation) => self.fail(violation),
            },
        }
    }
}

/// The front of `input`, at most `most` bytes, which it no longer holds.
fn take<'input>(input: &mut &'input [u8], most: usize) -> &'input [u8] {
    let (piece, rest) = input.split_at(most.min(input.len()));
    *input = rest;
    piece
}

/// What a close frame's payload says (§5.5.1): nothing, or a code and a reason.
fn read_close(payload: &[u8]) -> Result<Option<SocketClose>, Violation> {
    match payload {
        [] => Ok(None),
        [_] => Err(Violation::HalfCloseCode),
        [high, low, reason @ ..] => {
            let code = CloseCode::from_server(u16::from_be_bytes([*high, *low]))
                .map_err(|_| Violation::ForbiddenCloseCode)?;
            let reason = std::str::from_utf8(reason).map_err(|_| Violation::NotUtf8)?;
            // Only a payload over a control frame's limit holds a longer reason.
            let reason = CloseReason::new(reason).map_err(|_| Violation::LongControl)?;
            Ok(Some(SocketClose { code, reason }))
        }
    }
}

/// The key one frame is masked with (§5.3). It has to be unpredictable, so it comes from the
/// operating system's randomness, and it is not `Clone` because each frame needs a new one.
pub(crate) struct MaskingKey([u8; 4]);

impl MaskingKey {
    /// A key of four bytes nobody can predict.
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 draws the keys"))]
    pub(crate) fn new(random: [u8; 4]) -> Self {
        Self(random)
    }

    /// The key's bytes, for the one frame it is used on.
    fn spend(self) -> [u8; 4] {
        self.0
    }
}

/// A message on its way out, cut into frames of at most [`FRAME_BYTES`].
#[derive(Debug)]
pub(crate) struct Outgoing {
    message: SocketMessage,
    /// The bytes already in frames; 0 only before the first.
    framed: usize,
}

impl Outgoing {
    /// A message of which nothing has been framed.
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 sends through it"))]
    pub(crate) fn new(message: SocketMessage) -> Self {
        Self { message, framed: 0 }
    }

    /// Appends the message's next frame to `output` and returns the message when it has
    /// more. Control frames may go between any two of its frames, another message may not
    /// (§5.4). An empty message is one empty frame, and a text may be cut inside a character
    /// (§5.6).
    #[cfg_attr(not(test), expect(dead_code, reason = "ws-2 sends through it"))]
    pub(crate) fn next_frame(self, key: MaskingKey, output: &mut Vec<u8>) -> Option<Self> {
        let Self { message, framed } = self;
        let (_, rest) = message.data().as_bytes().split_at(framed);
        let (piece, later) = rest.split_at(rest.len().min(FRAME_BYTES));
        let opcode = match message.data() {
            _ if framed > 0 => CONTINUATION,
            MessageData::Text(_) => TEXT,
            MessageData::Binary(_) => BINARY,
        };
        let last = later.is_empty();
        let framed = framed + piece.len();
        write_frame(if last { FIN | opcode } else { opcode }, piece, key, output);
        (!last).then_some(Self { message, framed })
    }
}

/// A control frame to send.
#[cfg_attr(not(test), expect(dead_code, reason = "ws-2 sends them"))]
#[derive(Debug)]
pub(crate) enum Control {
    /// Asks the server for a pong. It carries nothing.
    Ping,
    /// Answers a ping with its payload.
    Pong(PingPayload),
    /// This end's half of the closing handshake; no frame may follow it (§5.5.1).
    Close(Option<SocketClose>),
}

/// Appends a control frame to `output`.
#[cfg_attr(not(test), expect(dead_code, reason = "ws-2 sends through it"))]
pub(crate) fn encode_control(control: &Control, key: MaskingKey, output: &mut Vec<u8>) {
    match control {
        Control::Ping => write_frame(FIN | PING, &[], key, output),
        Control::Pong(payload) => write_frame(FIN | PONG, &payload.0, key, output),
        Control::Close(None) => write_frame(FIN | CLOSE, &[], key, output),
        Control::Close(Some(SocketClose { code, reason })) => {
            let mut payload = code.get().to_be_bytes().to_vec();
            payload.extend_from_slice(reason.as_str().as_bytes());
            write_frame(FIN | CLOSE, &payload, key, output);
        }
    }
}

/// Appends one masked frame (§5.2, §5.3) of at most [`FRAME_BYTES`] of payload.
fn write_frame(first_byte: u8, payload: &[u8], key: MaskingKey, output: &mut Vec<u8>) {
    const { assert!(MAX_CONTROL_BYTES < FRAME_BYTES && FRAME_BYTES <= u16::MAX as usize) };
    let Ok(length) = u16::try_from(payload.len()) else {
        unreachable!("callers pass at most FRAME_BYTES, which a 16-bit length holds")
    };
    let key = key.spend();
    output.push(first_byte);
    match u8::try_from(length) {
        Ok(length) if length < LENGTH_16 => output.push(MASKED | length),
        _ => {
            output.push(MASKED | LENGTH_16);
            output.extend_from_slice(&length.to_be_bytes());
        }
    }
    output.extend_from_slice(&key);
    let payload_start = output.len();
    output.extend_from_slice(payload);
    let (_, masked) = output.split_at_mut(payload_start);
    let (groups, rest) = masked.as_chunks_mut::<4>();
    for group in groups {
        *group = (u32::from_ne_bytes(*group) ^ u32::from_ne_bytes(key)).to_ne_bytes();
    }
    for (byte, key) in rest.iter_mut().zip(key) {
        *byte ^= key;
    }
}
