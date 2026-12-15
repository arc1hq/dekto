//! An open connection, both ways, until it ends: one thread, one turn at a time. A turn does a
//! bounded piece of work (one frame out, one read in) and looks at the link and the time in
//! between, so neither a server that never stops sending nor an app that never stops can keep
//! the thread from an ending. It waits only when there is nothing to do.

use std::ops::Range;
use std::time::Instant;

use dekto_core::http::HttpError;
use dekto_core::socket::{
    CLOSE_WAIT, CloseCode, CloseReason, MAX_MESSAGE_BYTES, PING_AFTER, PONG_WAIT, SocketClose,
    SocketEnd,
};

use super::codec::{Control, Decoder, Event, Outgoing, PingPayload, Violation, encode_control};
use super::connection::{Connection, Received};
use super::link::Order;
use super::thread::{Line, On, Over, READ_BYTES};

#[cfg(test)]
mod tests;

pub(super) struct Talk<'line> {
    line: &'line mut Line,
    connection: Connection,
    decoder: Decoder,
    /// The bytes last read, of which `unread` have not been decoded.
    input: Vec<u8>,
    unread: Range<usize>,
    /// The message being sent, between two of its frames.
    message: Option<Outgoing>,
    /// What is going out, or went out last.
    frame: Frame,
    /// The answer to the newest ping. An older one that has not gone out is not owed any more
    /// (RFC 6455 §5.5.3), so a flood of pings leaves one.
    pong: Option<PingPayload>,
    closing: Closing,
    /// When the server last took some of a message or of the close frame, or the app closed the
    /// socket. Pongs do not count, since the server decides how many there are.
    moved: Instant,
    silence: Silence,
    /// Whether the connection did not take everything the last time.
    blocked: bool,
}

/// What a frame of this end's holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    /// There was none yet, or its end has been seen to.
    None,
    Ping,
    Pong,
    /// This many bytes of a message.
    Message(usize),
    Close,
}

/// What was last heard of the server. Any byte counts, and so does room in a connection that had
/// none: the server's system made it by taking what was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Silence {
    /// The connection is not read, because the app is behind, so nothing can be heard and the
    /// server is not to blame.
    Unheard,
    /// Nothing since then.
    Since(Instant),
    /// Nothing for so long that a ping was due `at` that time. It may still have to go out.
    Asked { at: Instant, sent: bool },
}

/// How far this end's half of the closing handshake has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closing {
    No,
    /// The app closed the socket; what it sent before goes first.
    Asked,
    /// The close frame is out.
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
            frame: Frame::None,
            pong: None,
            closing: Closing::No,
            moved: now,
            silence: Silence::Since(now),
            blocked: false,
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
            Order::Overflow => return Err(HttpError::TooLarge.into()),
            Order::Leave => {
                return Err(Over {
                    end: None,
                    parting: Some(close_with(CloseCode::GOING_AWAY)),
                });
            }
        }
        let wrote = self.write(now)?;
        let read = self.read(now)?;
        // After the look at the connection, so that no server is blamed for silence while what it
        // said waits there.
        let due = self.keep_time(now)?;
        if !wrote && !read {
            let on = if self.line.link.is_behind() {
                On::Sending(&self.connection)
            } else {
                On::Both(&self.connection)
            };
            self.line.wait(on, due)?;
        }
        Ok(())
    }

    /// Sends what can be sent, and once everything is out adds at most one frame. True when it
    /// added one, so that there may be more to do at once.
    fn write(&mut self, now: Instant) -> Result<bool, Over> {
        if self.connection.flush() {
            // Not for TLS's own answers either, which a server can ask for as it can for pongs.
            if matches!(self.frame, Frame::Message(_) | Frame::Close) {
                self.moved = now;
            }
            if self.blocked {
                self.silence = Silence::Since(now);
            }
        }
        self.blocked = self.connection.wants_write();
        if self.blocked || self.connection.is_broken() {
            return Ok(false);
        }
        let gone = std::mem::replace(&mut self.frame, Frame::None);
        match gone {
            Frame::Message(bytes) => self.line.link.sent(bytes),
            Frame::Close => self.closing = Closing::Sent,
            Frame::None | Frame::Ping | Frame::Pong => {}
        }
        if self.closing == Closing::Sent {
            return Ok(false);
        }
        self.frame = self.next_frame(gone == Frame::Pong)?;
        Ok(self.frame != Frame::None)
    }

    /// Adds the next frame, if there is one, and says what it is: a pong first, then a ping, the
    /// messages, and the close frame last. `after_pong`, a pong lets one of the others go first,
    /// so however many pings come, they hold nothing up for long.
    fn next_frame(&mut self, after_pong: bool) -> Result<Frame, Over> {
        if !after_pong && let Some(payload) = self.pong.take() {
            self.control(&Control::Pong(payload))?;
            return Ok(Frame::Pong);
        }
        if let Silence::Asked { sent, .. } = &mut self.silence
            && !std::mem::replace(sent, true)
        {
            self.control(&Control::Ping)?;
            return Ok(Frame::Ping);
        }
        if let Some(message) = self.message.take().or_else(|| self.next_message()) {
            let key = self.line.masking_key()?;
            let before = message.left();
            self.message = message.next_frame(key, self.connection.output());
            let left = self.message.as_ref().map_or(0, Outgoing::left);
            return Ok(Frame::Message(before - left));
        }
        if self.closing == Closing::Asked {
            let close = self.line.link.take_close();
            self.control(&Control::Close(close))?;
            return Ok(Frame::Close);
        }
        if self.pong.is_some() {
            return self.next_frame(false);
        }
        Ok(Frame::None)
    }

    fn next_message(&self) -> Option<Outgoing> {
        self.line.link.next_message().map(Outgoing::new)
    }

    fn control(&mut self, control: &Control) -> Result<(), HttpError> {
        let key = self.line.masking_key()?;
        encode_control(control, key, self.connection.output());
        Ok(())
    }

    /// Ends a closing handshake or a silence that has lasted too long, and says when to look
    /// again.
    fn keep_time(&mut self, now: Instant) -> Result<Option<Instant>, HttpError> {
        if self.closing != Closing::No {
            return in_time(now, self.moved.checked_add(CLOSE_WAIT));
        }
        if self.line.link.is_behind() {
            self.silence = Silence::Unheard;
            return Ok(None);
        }
        let heard = match self.silence {
            Silence::Unheard => now,
            Silence::Since(heard) => heard,
            Silence::Asked { at, .. } => return in_time(now, at.checked_add(PONG_WAIT)),
        };
        let until = heard.checked_add(PING_AFTER);
        if in_time(now, until).is_ok() {
            self.silence = Silence::Since(heard);
            return Ok(until);
        }
        self.silence = Silence::Asked {
            at: now,
            sent: false,
        };
        // The ping is the next thing to do.
        Ok(Some(now))
    }

    /// Decodes what was read, or reads the connection once, but nothing while the app is behind.
    /// True when there was something, so that there may be more at once.
    fn read(&mut self, now: Instant) -> Result<bool, Over> {
        let mut read = false;
        while !self.unread.is_empty() {
            if self.line.link.is_behind() {
                return Ok(read);
            }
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
        if read || self.line.link.is_behind() {
            return Ok(read);
        }
        self.input.resize(READ_BYTES, 0);
        match self.connection.read(&mut self.input) {
            Received::Bytes(count) => {
                self.unread = 0..count;
                self.silence = Silence::Since(now);
                Ok(true)
            }
            Received::Other => {
                self.silence = Silence::Since(now);
                Ok(true)
            }
            Received::Nothing => Ok(false),
            // Without a close frame, however tidily the server closed the connection.
            Received::End => Err(HttpError::Connect.into()),
            Received::Failed(error) => Err(error.into()),
        }
    }

    fn take(&mut self, event: Event) -> Result<(), Over> {
        match event {
            Event::Message(message) => self.line.deliver(message),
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
            && self.frame != Frame::Close
            && self.closing != Closing::Sent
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
        let until = self.line.now().checked_add(CLOSE_WAIT);
        self.input.resize(READ_BYTES, 0);
        while !self.line.link.has_left() && in_time(self.line.now(), until).is_ok() {
            self.connection.flush();
            match self.connection.discard(&mut self.input) {
                Received::Nothing => {
                    if self.line.wait(On::Both(&self.connection), until).is_err() {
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
