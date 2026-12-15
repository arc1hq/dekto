//! One socket's connection, plain or TLS, driven without ever waiting: each call does what can
//! be done now and says what is left.
//!
//! What is held here is bounded. Outgoing bytes are the caller's to bound: it adds a frame only
//! when the last one is gone. Below them rustls holds at most the encrypted form of what it was
//! given (see [`tls`](super::tls)). Incoming, rustls keeps at most one record that is not whole
//! (18,437 bytes, or 64 KiB of a handshake message) and the plaintext of the records it was last
//! given, which came out of that same buffer; nothing more is read before that is taken.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};

use dekto_core::http::HttpError;
use rustls::ClientConnection;

use crate::classify::classify_io;
use crate::transport::Phase;

pub(super) struct Connection {
    tcp: TcpStream,
    tls: Option<Box<ClientConnection>>,
    /// Bytes to send, of which `taken` are with TLS, or with TCP when there is none.
    output: Vec<u8>,
    taken: usize,
    sending: Sending,
}

/// What this end may still send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sending {
    Open,
    /// Nothing more is added; the sending side is shut once everything is out.
    Finishing,
    /// Everything is out, and the server was told that it was.
    Shut,
    /// A write failed. What the server sent before can still be read.
    Broken,
}

/// What one look at the connection gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Received {
    /// This many bytes, at the front of the buffer.
    Bytes(usize),
    /// The server sent something, but nothing for the caller: TLS's own records, or part of
    /// one.
    Other,
    /// There is nothing to read now.
    Nothing,
    /// Nothing will come any more: the server closed the connection, or it broke.
    End,
    /// TLS failed.
    Failed(HttpError),
}

impl Connection {
    /// `tcp`, with TLS on top if `tls` is there, whose handshake is then the first thing to do.
    ///
    /// # Errors
    /// `Connect` when the connection broke already.
    pub(super) fn new(tcp: TcpStream, tls: Option<ClientConnection>) -> Result<Self, HttpError> {
        let broken = |error: io::Error| classify_io(&error, Phase::Exchange);
        tcp.set_nonblocking(true).map_err(broken)?;
        // As ureq does for `fetch`: a short message goes out at once.
        tcp.set_nodelay(true).map_err(broken)?;
        Ok(Self {
            tcp,
            tls: tls.map(Box::new),
            output: Vec::new(),
            taken: 0,
            sending: Sending::Open,
        })
    }

    /// The socket to poll.
    pub(super) fn tcp(&self) -> &TcpStream {
        &self.tcp
    }

    /// Whether TLS has to come further before anything is sent or read. Its last records may
    /// still have to be flushed after that.
    pub(super) fn is_handshaking(&self) -> bool {
        self.tls.as_ref().is_some_and(|tls| tls.is_handshaking())
    }

    /// Where to append the next bytes to send. Whatever is added after [`Connection::finish`]
    /// or a broken write goes nowhere.
    pub(super) fn output(&mut self) -> &mut Vec<u8> {
        &mut self.output
    }

    /// Whether nothing is left to send.
    pub(super) fn is_flushed(&self) -> bool {
        self.taken == self.output.len() && !self.tls.as_ref().is_some_and(|tls| tls.wants_write())
    }

    /// Whether [`Connection::flush`] has something to do once the socket can be written.
    pub(super) fn wants_write(&self) -> bool {
        self.sending != Sending::Broken && !self.is_flushed()
    }

    /// Whether a write failed.
    pub(super) fn is_broken(&self) -> bool {
        self.sending == Sending::Broken
    }

    /// Ends the sending side once everything added so far is out.
    pub(super) fn finish(&mut self) {
        if self.sending == Sending::Open {
            self.sending = Sending::Finishing;
        }
        self.flush();
    }

    /// Sends what the connection takes now, and says whether it took anything. A write that
    /// fails is kept to itself: the server's last words may still be there to read, and they
    /// say more than the failure does.
    pub(super) fn flush(&mut self) -> bool {
        let mut moved = false;
        while self.wants_write() {
            match self.write_some() {
                Ok(count) if count > 0 => moved = true,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return moved,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Ok(_) | Err(_) => {
                    self.sending = Sending::Broken;
                    return moved;
                }
            }
        }
        if self.is_flushed() {
            self.output.clear();
            self.taken = 0;
            if self.sending == Sending::Finishing {
                self.shut();
            }
        }
        moved
    }

    /// One write to the socket.
    fn write_some(&mut self) -> io::Result<usize> {
        let (_, rest) = self.output.split_at(self.taken);
        let Some(tls) = &mut self.tls else {
            let count = self.tcp.write(rest)?;
            self.taken += count;
            return Ok(count);
        };
        if !tls.wants_write() {
            // It can take less than it is given. What it took, it sends before it is given more.
            self.taken += tls.writer().write(rest)?;
        }
        tls.write_tls(&mut self.tcp)
    }

    /// Everything is out: tells the server that nothing follows.
    fn shut(&mut self) {
        self.sending = Sending::Shut;
        if let Some(tls) = &mut self.tls {
            tls.send_close_notify();
            // A few bytes after an empty buffer. If the socket does not take them now, the end
            // of the stream, which comes next, says the same.
            while tls.wants_write() && tls.write_tls(&mut self.tcp).is_ok_and(|count| count > 0) {}
        }
        // An error means that the connection is gone already.
        let _ = self.tcp.shutdown(Shutdown::Write);
    }

    /// Looks for bytes from the server, with at most one read of the socket. `buffer` must not
    /// be empty.
    pub(super) fn read(&mut self, buffer: &mut [u8]) -> Received {
        let Some(tls) = &mut self.tls else {
            return read_tcp(&mut self.tcp, buffer);
        };
        match plaintext(tls, buffer) {
            Received::Nothing => {}
            received => return received,
        }
        match self.read_records() {
            Received::Other => {}
            received => return received,
        }
        let Some(tls) = &mut self.tls else {
            unreachable!("a connection keeps its TLS")
        };
        match plaintext(tls, buffer) {
            Received::Nothing => Received::Other,
            received => received,
        }
    }

    /// Reads the socket once, for TLS alone: its handshake, and the first half of
    /// [`Connection::read`]. Any plaintext stays with rustls.
    pub(super) fn read_records(&mut self) -> Received {
        let Some(tls) = &mut self.tls else {
            unreachable!("only a connection with TLS has records")
        };
        match tls.read_tls(&mut self.tcp) {
            Ok(0) => return Received::End,
            Ok(_) => {}
            Err(error) => return unread(&error),
        }
        if let Err(error) = tls.process_new_packets() {
            // rustls has queued the alert that says why. It goes if it can go now.
            self.flush();
            return Received::Failed(classify_io(&io::Error::other(error), Phase::Exchange));
        }
        Received::Other
    }

    /// Reads and forgets what the server still sends after the socket's end.
    pub(super) fn discard(&mut self, buffer: &mut [u8]) -> Received {
        read_tcp(&mut self.tcp, buffer)
    }
}

/// The plaintext rustls holds.
fn plaintext(tls: &mut ClientConnection, buffer: &mut [u8]) -> Received {
    match tls.reader().read(buffer) {
        // The server said that nothing follows.
        Ok(0) => Received::End,
        Ok(count) => Received::Bytes(count),
        Err(error) => unread(&error),
    }
}

fn read_tcp(tcp: &mut TcpStream, buffer: &mut [u8]) -> Received {
    match tcp.read(buffer) {
        Ok(0) => Received::End,
        Ok(count) => Received::Bytes(count),
        Err(error) => unread(&error),
    }
}

/// What a read that gave no bytes means.
fn unread(error: &io::Error) -> Received {
    match error.kind() {
        // An interrupted one is tried again when the socket is polled, which returns at once.
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => Received::Nothing,
        _ => Received::End,
    }
}
