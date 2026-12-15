//! One message as its bytes arrive.

use dekto_core::socket::{MessageData, SocketMessage};

use super::Violation;

/// A message joined from its frames so far. A text is checked as UTF-8 as it arrives, across
/// frames and reads alike (§5.6, §8.1), so a broken one fails at its first wrong byte and
/// the whole is never checked a second time.
pub(super) enum Joined {
    Text {
        text: String,
        /// The start of a character whose other bytes have not arrived.
        cut: CutCharacter,
    },
    Binary(Vec<u8>),
}

impl Joined {
    /// An empty text message, which has allocated nothing.
    pub(super) fn text() -> Self {
        Self::Text {
            text: String::new(),
            cut: CutCharacter::default(),
        }
    }

    /// An empty binary message, which has allocated nothing.
    pub(super) fn binary() -> Self {
        Self::Binary(Vec::new())
    }

    /// The bytes joined so far.
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Text { text, cut } => text.len() + cut.len,
            Self::Binary(bytes) => bytes.len(),
        }
    }

    /// Adds bytes that take the message to at most `most`. Its memory grows with them, by
    /// doubling but never past `most`.
    pub(super) fn push(&mut self, piece: &[u8], most: usize) -> Result<(), Violation> {
        let total = self.len() + piece.len();
        debug_assert!(total <= most, "the decoder judged the frame's length");
        match self {
            Self::Text { text, cut } => {
                text.reserve_exact(growth(text.len(), text.capacity(), total, most));
                push_text(text, cut, piece)
            }
            Self::Binary(bytes) => {
                bytes.reserve_exact(growth(bytes.len(), bytes.capacity(), total, most));
                bytes.extend_from_slice(piece);
                Ok(())
            }
        }
    }

    /// The whole message.
    pub(super) fn finish(self) -> Result<SocketMessage, Violation> {
        let data = match self {
            Self::Text { cut, .. } if cut.len > 0 => return Err(Violation::NotUtf8),
            Self::Text { text, .. } => MessageData::Text(text),
            Self::Binary(bytes) => MessageData::Binary(bytes),
        };
        SocketMessage::new(data).map_err(|_| Violation::TooBig)
    }

    /// The bytes of memory held.
    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        match self {
            Self::Text { text, .. } => text.capacity(),
            Self::Binary(bytes) => bytes.capacity(),
        }
    }
}

/// What to ask `reserve_exact` for so that a buffer with `length` bytes used can hold
/// `total`: nothing while it can already.
fn growth(length: usize, capacity: usize, total: usize, most: usize) -> usize {
    if total <= capacity {
        return 0;
    }
    capacity.saturating_mul(2).min(most).max(total) - length
}

/// The first bytes of a character, in `bytes[..len]`: none, or one to three that more bytes
/// can still complete.
#[derive(Default)]
pub(super) struct CutCharacter {
    bytes: [u8; 4],
    len: usize,
}

/// Appends `piece` to `text`, which ends before the character `cut` started.
fn push_text(text: &mut String, cut: &mut CutCharacter, piece: &[u8]) -> Result<(), Violation> {
    let mut piece = piece;
    while cut.len > 0 {
        let Some((&byte, rest)) = piece.split_first() else {
            return Ok(());
        };
        piece = rest;
        let Some(next) = cut.bytes.get_mut(cut.len) else {
            unreachable!("no character is longer than four bytes, so four never stay cut")
        };
        *next = byte;
        let (start, _) = cut.bytes.split_at(cut.len + 1);
        match std::str::from_utf8(start) {
            Ok(character) => {
                text.push_str(character);
                cut.len = 0;
            }
            Err(error) if error.error_len().is_none() => cut.len += 1,
            Err(_) => return Err(Violation::NotUtf8),
        }
    }
    let mut chunks = piece.utf8_chunks();
    let Some(chunk) = chunks.next() else {
        return Ok(());
    };
    text.push_str(chunk.valid());
    let broken = chunk.invalid();
    // A character the piece only cut short is its last bytes, and more can complete it.
    let completable = std::str::from_utf8(broken).is_err_and(|error| error.error_len().is_none());
    if broken.is_empty() {
        Ok(())
    } else if completable && chunks.next().is_none() {
        for (slot, byte) in cut.bytes.iter_mut().zip(broken) {
            *slot = *byte;
        }
        cut.len = broken.len();
        Ok(())
    } else {
        Err(Violation::NotUtf8)
    }
}
