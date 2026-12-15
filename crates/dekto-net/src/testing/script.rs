//! A reply sent piece by piece, each piece when the test says so ([`Script`], [`Cue`]),
//! and what ends one when its server is dropped ([`Scripts`]).

use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// A reply whose head is sent at once and whose pieces are each held back until the test
/// releases them with [`Cue::send_next`]. After the last piece the connection closes, unless
/// the script [stalls](Self::then_stall).
/// Clones share their [`Cue`], so a script answers one request only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    head: Vec<u8>,
    pieces: Vec<Vec<u8>>,
    cut: Cut,
    /// Whether the connection stays open after the last piece.
    pub(super) stalls: bool,
    cue: Cue,
}

/// How much of a piece goes out on one cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cut {
    Whole,
    /// This many bytes, then the rest.
    After(usize),
    EachByte,
}

impl Cut {
    /// `wire` in the parts that each wait for a cue.
    fn parts(self, wire: &[u8]) -> Vec<&[u8]> {
        match self {
            Self::Whole => vec![wire],
            Self::After(bytes) => {
                let (first, rest) = wire.split_at(bytes.min(wire.len()));
                vec![first, rest]
            }
            Self::EachByte => wire.chunks(1).collect(),
        }
    }
}

impl Script {
    /// Sends `head` (the status line, the headers, the blank line and any body bytes after
    /// it), then each of `pieces`, exactly as given.
    #[must_use]
    pub fn new(head: &[u8], pieces: Vec<Vec<u8>>) -> Self {
        Self {
            head: head.to_vec(),
            pieces,
            cut: Cut::Whole,
            stalls: false,
            cue: Cue(Arc::default()),
        }
    }

    /// Sends each piece in two, each half on its own cue: the first `bytes` bytes that reach
    /// the socket, then the rest. Over TLS those are the piece's encrypted records, so the
    /// client is left holding part of one.
    #[must_use]
    pub fn cut_after(self, bytes: usize) -> Self {
        Self {
            cut: Cut::After(bytes),
            ..self
        }
    }

    /// Sends each piece a byte at a time, each on its own cue. Over TLS the client gets none
    /// of a piece before the last byte of its record.
    #[must_use]
    pub fn byte_by_byte(self) -> Self {
        Self {
            cut: Cut::EachByte,
            ..self
        }
    }

    /// Keeps the connection open after the last piece, until the client closes it or the
    /// server is dropped. Plain HTTP only.
    #[must_use]
    pub fn then_stall(self) -> Self {
        Self {
            stalls: true,
            ..self
        }
    }

    /// What releases this script's pieces.
    #[must_use]
    pub fn cue(&self) -> Cue {
        self.cue.clone()
    }

    /// Sends the script to `socket`, each write passed through `seal` first, which gives the
    /// bytes that go on the wire for it. Returns once every piece is sent or the script was
    /// ended; `send_next` returns false from then on.
    fn play(
        &self,
        socket: &mut impl Write,
        mut seal: impl FnMut(&[u8]) -> io::Result<Vec<u8>>,
    ) -> io::Result<()> {
        let _ended = EndOnDrop(&self.cue);
        socket.write_all(&seal(&self.head)?)?;
        for piece in &self.pieces {
            for part in self.cut.parts(&seal(piece)?) {
                if !self.cue.wait() {
                    return Ok(());
                }
                socket.write_all(part)?;
                self.cue.sent();
            }
        }
        Ok(())
    }
}

/// Releases the pieces of one [`Script`], from any thread.
#[derive(Debug, Clone)]
pub struct Cue(Arc<Signals>);

/// Two cues are equal when they release the same script.
impl PartialEq for Cue {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Cue {}

#[derive(Debug, Default)]
struct Signals {
    progress: Mutex<Progress>,
    changed: Condvar,
}

/// How far a script has come; `released` is never behind `sent`.
#[derive(Debug, Default)]
struct Progress {
    released: usize,
    sent: usize,
    ended: bool,
}

impl Cue {
    /// Releases the next piece (or a part of one, see [`Script::cut_after`] and
    /// [`Script::byte_by_byte`]) and waits until the server has written it, so a client that
    /// reads from now on finds it there. Waits for the script to start first, without bound if
    /// no request ever gets it. False when the script has ended instead: every piece is sent,
    /// the client is gone or the server was dropped.
    ///
    /// A piece larger than the socket's buffers is written only as the client reads it, so
    /// release one of those from another thread than the client's.
    #[must_use]
    pub fn send_next(&self) -> bool {
        let mut progress = self.0.lock();
        progress.released += 1;
        let target = progress.released;
        self.0.changed.notify_all();
        while progress.sent < target && !progress.ended {
            progress = self.0.wait(progress);
        }
        progress.sent >= target
    }

    /// The server's wait for the next release; false once the script was ended.
    fn wait(&self) -> bool {
        let mut progress = self.0.lock();
        while progress.released == progress.sent && !progress.ended {
            progress = self.0.wait(progress);
        }
        !progress.ended
    }

    fn sent(&self) {
        self.0.lock().sent += 1;
        self.0.changed.notify_all();
    }

    fn end(&self) {
        self.0.lock().ended = true;
        self.0.changed.notify_all();
    }
}

impl Signals {
    /// Every critical section is one counter or flag update, so a panic elsewhere cannot
    /// leave the progress half written.
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, progress: MutexGuard<'a, Progress>) -> MutexGuard<'a, Progress> {
        self.changed
            .wait(progress)
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ends a script however its server stops playing it, so no `send_next` waits for ever.
struct EndOnDrop<'a>(&'a Cue);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// The script a server is playing, if any. A script waiting for its cue is in no socket
/// I/O, so shutting the connection down does not reach it; [`Scripts::stop`] does.
#[derive(Debug, Clone, Default)]
pub(super) struct Scripts(Arc<Mutex<Playing>>);

#[derive(Debug, Default)]
struct Playing {
    cue: Option<Cue>,
    stopped: bool,
}

impl Scripts {
    /// Plays `script` (see [`Script::play`]), unless the server has stopped.
    ///
    /// # Errors
    /// Returns the socket's or `seal`'s error.
    pub(super) fn play(
        &self,
        script: &Script,
        socket: &mut impl Write,
        seal: impl FnMut(&[u8]) -> io::Result<Vec<u8>>,
    ) -> io::Result<()> {
        {
            let mut playing = self.lock();
            if playing.stopped {
                script.cue.end();
                return Ok(());
            }
            playing.cue = Some(script.cue());
        }
        script.play(socket, seal)
    }

    /// Ends the script being played and every later one before it starts.
    pub(super) fn stop(&self) {
        let mut playing = self.lock();
        playing.stopped = true;
        if let Some(cue) = playing.cue.take() {
            cue.end();
        }
    }

    fn lock(&self) -> MutexGuard<'_, Playing> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
