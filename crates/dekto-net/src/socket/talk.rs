//! An open connection, both ways, until it ends: one thread, one turn at a time. A turn does a
//! bounded piece of work (one frame out, one read in) and looks at the link and the time in
//! between, so neither a server that never stops sending nor an app that never stops can keep
//! the thread from an ending. It waits only when there is nothing to do.

use std::ops::Range;
use std::time::Instant;

use dekto_core::http::HttpError;
use dekto_core::socket::{CloseCode, CloseReason, MAX_MESSAGE_BYTES, SocketClose, SocketEnd};

use super::codec::{Control, Decoder, Event, Outgoing, PingPayload, Violation, encode_control};
use super::connection::{Connection, Received};
use super::link::Order;
use super::thread::{Line, Over, READ_BYTES};

pub(super) struct Talk<'line> {
    line: &'line mut Line,
    connection: Connection,
    decoder: Decoder,
    /// The bytes last read, of which `unread` have not been decoded.
    input: Vec<u8>,
    unread: Range<usize>,
    /// The message being sent, between two of its frames.
    message: Option<Outgoing>,
    /// The bytes of a message in the frame that is going out.
    framed: usize,
    /// The answer to the newest ping. An older one that has not gone out is not owed any more
    /// (RFC 6455 §5.5.3), so a flood of pings leaves one.
    pong: Option<PingPayload>,
    closing: Closing,
    /// When the server last took something this end sent, or the app closed the socket.
    moved: Instant,
}

/// How far this end's half of the closing handshake has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closing {
    No,
    /// The app closed the socket; what it sent before goes first.
    Asked,
    /// The close frame is the last thing going out.
    Framed,
    /// It is out.
    Sent,
}

impl<'line> Talk<'line> {
    /// `early` is what came with the server's agreement, the first frames already.
    pub(super) fn new(line: &'line mut Line, connection: Connection, early: Vec<u8>) -> Self {
        let now = line.now();
        Self {
            line,
            connection,
            decoder: Decoder::new(MAX_MESSAGE_BYTES),
            unread: 0..early.len(),
            input: early,
            message: None,
            framed: 0,
            pong: None,
            closing: Closing::No,
            moved: now,
        }
    }

    pub(super) fn run(mut self) {
        loop {
            if let Err(over) = self.turn() {
                return self.part(over);
            }
        }
    }

    fn turn(&mut self) -> Result<(), Over> {
        let now = self.line.now();
        match self.line.link.order() {
            Order::GoOn => {}
            Order::Close => {
                if self.closing == Closing::No {
                    self.closing = Closing::Asked;
                    self.moved = now;
                }
            }
            Order::Leave => {
                return Err(Over {
                    end: None,
                    parting: Some(close_with(CloseCode::GOING_AWAY)),
                });
            }
        }
        let wrote = self.write(now)?;
        let due = self.keep_time(now)?;
        let read = self.read()?;
        if !wrote && !read {
            self.line.wait(Some(&self.connection), due)?;
        }
        Ok(())
    }

    /// Sends what can be sent, and once everything is out adds at most one frame. True when it
    /// added one, so that there may be more to do at once.
    fn write(&mut self, now: Instant) -> Result<bool, Over> {
        // After the close frame only TLS's own answers move, and a server could ask for those
        // for ever.
        if self.connection.flush() && self.closing != Closing::Sent {
            self.moved = now;
        }
        if self.connection.wants_write() || self.connection.is_broken() {
            return Ok(false);
        }
        self.line.link.sent(std::mem::take(&mut self.framed));
        match self.closing {
            Closing::Framed => self.closing = Closing::Sent,
            Closing::Sent => {}
            Closing::No | Closing::Asked => return self.frame(),
        }
        Ok(false)
    }

    /// Adds the next frame, if there is one: a pong first, then the messages, and the close
    /// frame last.
    fn frame(&mut self) -> Result<bool, Over> {
        if let Some(payload) = self.pong.take() {
            self.control(&Control::Pong(payload))?;
        } else if let Some(message) = self.message.take().or_else(|| self.next_message()) {
            let key = self.line.masking_key()?;
            let before = message.left();
            self.message = message.next_frame(key, self.connection.output());
            self.framed = before - self.message.as_ref().map_or(0, Outgoing::left);
        } else if self.closing == Closing::Asked {
            let close = self.line.link.take_close();
            self.control(&Control::Close(close))?;
            self.closing = Closing::Framed;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn next_message(&self) -> Option<Outgoing> {
        self.line.link.next_message().map(Outgoing::new)
    }

    fn control(&mut self, control: &Control) -> Result<(), HttpError> {
        let key = self.line.masking_key()?;
        encode_control(control, key, self.connection.output());
        Ok(())
    }

    /// Ends a closing handshake that has lasted too long, and says when to look again.
    fn keep_time(&self, now: Instant) -> Result<Option<Instant>, HttpError> {
        if self.closing == Closing::No {
            return Ok(None);
        }
        in_time(now, self.moved.checked_add(self.line.setup.close_wait))
    }

    /// Decodes what was read, or reads the connection once. True when there was something, so
    /// that there may be more at once.
    fn read(&mut self) -> Result<bool, Over> {
        let mut read = false;
        while !self.unread.is_empty() {
            read = true;
            let Some(mut input) = self.input.get(self.unread.clone()) else {
                unreachable!("what is unread is inside what was read")
            };
            let event = self.decoder.decode(&mut input);
            self.unread.start = self.unread.end - input.len();
            match event {
                Ok(None) => {}
                Ok(Some(event)) => self.take(event)?,
                Err(violation) => return Err(broke(violation)),
            }
        }
        if read {
            return Ok(true);
        }
        self.input.resize(READ_BYTES, 0);
        match self.connection.read(&mut self.input) {
            Received::Bytes(count) => {
                self.unread = 0..count;
                Ok(true)
            }
            Received::Other => Ok(true),
            Received::Nothing => Ok(false),
            // Without a close frame, however tidily the server closed the connection.
            Received::End => Err(HttpError::Connect.into()),
            Received::Failed(error) => Err(error.into()),
        }
    }

    fn take(&mut self, event: Event) -> Result<(), Over> {
        match event {
            // After `close()` the app gets no message.
            Event::Message(message) => {
                if self.closing == Closing::No {
                    self.line.deliver(message);
                }
            }
            Event::Ping(payload) => self.pong = Some(payload),
            Event::Pong => {}
            Event::Close(close) => {
                return Err(Over {
                    parting: Some(Control::Close(close.clone())),
                    end: Some(SocketEnd::Closed(close)),
                });
            }
        }
        Ok(())
    }

    /// Says goodbye, as far as that can be done at once, and tells the app. If a close frame
    /// matters to the server, the thread stays a little to see it out.
    fn part(mut self, over: Over) {
        let Over { end, parting } = over;
        let told = parting.is_some();
        // One close frame is all there is (RFC 6455 §5.5.1). Without randomness there is none.
        if let Some(parting) = parting
            && matches!(self.closing, Closing::No | Closing::Asked)
        {
            let _ = self.control(&parting);
        }
        self.connection.finish();
        let stays = told && end.is_some();
        self.line.end(end);
        if stays {
            self.linger();
        }
    }

    /// Waits for the server to close the connection, for as long as a close may take. Closing
    /// it here first, with bytes of the server's still unread, would reset it, and the server
    /// could lose the close frame it was sent.
    fn linger(&mut self) {
        let until = self.line.now().checked_add(self.line.setup.close_wait);
        self.input.resize(READ_BYTES, 0);
        while !self.line.link.has_left() && in_time(self.line.now(), until).is_ok() {
            self.connection.flush();
            match self.connection.discard(&mut self.input) {
                Received::Nothing => {
                    if self.line.wait(Some(&self.connection), until).is_err() {
                        return;
                    }
                }
                Received::Bytes(_) | Received::Other => {}
                Received::End | Received::Failed(_) => return,
            }
        }
    }
}

/// `until`, while `now` is before it.
///
/// # Errors
/// `Timeout` from then on.
fn in_time(now: Instant, until: Option<Instant>) -> Result<Option<Instant>, HttpError> {
    match until {
        Some(until) if now >= until => Err(HttpError::Timeout),
        _ => Ok(until),
    }
}

/// The end of a socket whose server broke the protocol.
fn broke(violation: Violation) -> Over {
    Over {
        end: Some(SocketEnd::Failed(violation.error())),
        parting: Some(close_with(violation.close_code())),
    }
}

fn close_with(code: CloseCode) -> Control {
    Control::Close(Some(SocketClose {
        code,
        reason: CloseReason::default(),
    }))
}
