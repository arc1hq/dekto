//! Bounded native editing with scalar-safe IME ranges and grapheme moves. Single-line
//! state maps line separators to spaces; multiline state keeps paragraphs separated by
//! LF and reports a conservative changed byte range for incremental layout
//! ([`EditState::take_damage`]).
//!
//! Word commands skip ASCII punctuation separators using `AppKit`'s Latin boundaries.
//! CJK and emoji retain UAX #29 segmentation and grapheme snapping: `AppKit` instead
//! uses dictionary CJK boundaries, skips emoji during moves, and treats emoji word
//! deletion separately from movement. Those native differences remain unsupported.

use std::ops::Range;

mod history;
#[cfg(test)]
mod multiline_tests;
#[cfg(test)]
mod offset_tests;
mod paragraphs;
mod redacted;
#[cfg(test)]
mod word_tests;
mod words;
use history::{History, Origin};

use thiserror::Error;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete};

use crate::MAX_TEXT_BYTES;

/// Maximum editing revision, exactly representable by a JavaScript number.
pub const MAX_EDIT_REVISION: u64 = 9_007_199_254_740_991;

/// An offset measured in UTF-8 bytes; conversions normalize arbitrary input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ByteOffset(pub usize);

/// An offset measured in UTF-16 code units; conversions normalize arbitrary input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Utf16Offset(pub usize);

/// Direction-preserving selection whose stored endpoints are scalar boundaries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Fixed end of an extended selection, in UTF-8 bytes.
    pub anchor: ByteOffset,
    /// Active end of a selection, in UTF-8 bytes.
    pub head: ByteOffset,
}

impl Selection {
    pub(crate) fn caret(offset: usize) -> Self {
        Self {
            anchor: ByteOffset(offset),
            head: ByteOffset(offset),
        }
    }

    fn range(self) -> Range<usize> {
        self.anchor.0.min(self.head.0)..self.anchor.0.max(self.head.0)
    }
}

/// Reports exactly which observable state changed in one transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditEffect {
    /// Text, selection and composition metadata were identical.
    Unchanged,
    /// At least one flag is true; the revision advanced exactly once.
    Changed {
        /// The UTF-8 text changed.
        text: bool,
        /// The anchor or head changed.
        selection: bool,
        /// The optional marked range changed.
        mark: bool,
    },
}

/// Rejected edits leave the complete state unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum EditError {
    /// The resulting text exceeds the per-field native byte budget.
    #[error("text exceeds {MAX_TEXT_BYTES} UTF-8 bytes")]
    TextTooLong,
    /// An edit that inserts text would leave it over the configured UTF-16 limit.
    #[error("text exceeds the field's {limit} UTF-16 code unit limit")]
    MaxLengthExceeded {
        /// Configured inclusive UTF-16 length limit.
        limit: usize,
    },
    /// No further changed state can be represented by a safe-integer revision.
    #[error("editing revision exhausted")]
    RevisionExhausted,
    /// The resulting text would push the tree past its combined retained-text budget.
    #[error("text exceeds the tree's combined text budget")]
    TreeTextBudget,
}

/// One native editing command for a live input, applied atomically by
/// [`crate::Tree::edit_input`]. UTF-16 ranges and offsets are normalized by the
/// conversion rules above, so no value can split a scalar. `Debug` shows a text's byte
/// length, never its contents (PWD-1).
#[derive(Clone, PartialEq, Eq)]
pub enum EditCommand<'a> {
    /// Typed or committed text, as [`EditState::replace_text_in_range`].
    Replace {
        /// Explicit replacement range; `None` uses the mark, else the selection.
        range: Option<Range<Utf16Offset>>,
        /// Inserted text, line separators normalized to spaces (LF when multiline).
        text: &'a str,
    },
    /// Clipboard insertion, always a separate undo unit.
    Paste {
        /// Plain text normalized and validated like typed text.
        text: &'a str,
    },
    /// Deletes the selection as a separate clipboard undo unit.
    Cut,
    /// Restores the previous native edit and its selection.
    Undo,
    /// Reapplies an undone edit, subject to current limits.
    Redo,
    /// Closes typing grouping without changing observable state.
    CloseHistory,
    /// Cancels preedit and restores its original text and selection.
    CancelComposition,
    /// Input-method composition, as [`EditState::replace_and_mark_text_in_range`].
    ReplaceAndMark {
        /// Explicit replacement range; `None` uses the mark, else the selection.
        range: Option<Range<Utf16Offset>>,
        /// Marked text, line separators normalized to spaces (LF when multiline).
        text: &'a str,
        /// New selection relative to the inserted text; `None` is a caret after it.
        selected: Option<Range<Utf16Offset>>,
    },
    /// Ends composition and keeps the marked text, as [`EditState::unmark_text`].
    Unmark,
    /// Replaces anchor and head (platform text services); retains text and mark.
    Select {
        /// Fixed end, rounded forward out of a surrogate pair and clamped to EOF.
        anchor: Utf16Offset,
        /// Active end, rounded forward out of a surrogate pair and clamped to EOF.
        head: Utf16Offset,
    },
    /// One grapheme left, as [`EditState::move_left`].
    MoveLeft {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// One grapheme right, as [`EditState::move_right`].
    MoveRight {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// To the start of the line, as [`EditState::home`].
    Home {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// To the end of the line, as [`EditState::end`].
    End {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// A geometry-derived move (a row, a page, a visual line edge), from the renderer.
    /// The offset is clamped to EOF and rounded back to the start of the grapheme that
    /// contains it. Like every move it closes the typing group and keeps the mark.
    MoveTo {
        /// Target caret in UTF-8 bytes of the current text; any value is accepted.
        offset: ByteOffset,
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// To the start of the head's paragraph; from a paragraph start, to the start of
    /// the previous paragraph. Single-line text is one paragraph.
    ParagraphStart {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// To the end of the head's paragraph, before its LF; from a paragraph end, to the
    /// end of the next paragraph. Single-line text is one paragraph.
    ParagraphEnd {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// Moves to the preceding word start, skipping whitespace and ASCII separators.
    /// LF counts as whitespace, so the move crosses paragraphs.
    MoveWordLeft {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// Moves to the following word end, skipping whitespace and ASCII separators.
    /// LF counts as whitespace, so the move crosses paragraphs.
    MoveWordRight {
        /// Keep the anchor (Shift).
        extend: bool,
    },
    /// Deletes the selection, else to the preceding word segment start.
    BackspaceWord,
    /// Deletes the selection, else to the following word segment end.
    DeleteWord,
    /// Deletes the selection, else to the start of the text. A multiline renderer sends
    /// visual-line deletion as a ranged [`Self::Replace`] instead.
    BackspaceToStart,
    /// As [`EditState::select_all`].
    SelectAll,
    /// As [`EditState::backspace`].
    Backspace,
    /// As [`EditState::delete`].
    Delete,
}

impl EditCommand<'_> {
    /// Whether the command can change text; a read-only input rejects exactly these.
    /// Unmarking keeps the text, so it is not one.
    #[must_use]
    pub const fn edits_text(&self) -> bool {
        matches!(
            self,
            Self::Replace { .. }
                | Self::Paste { .. }
                | Self::Cut
                | Self::Undo
                | Self::Redo
                | Self::CancelComposition
                | Self::ReplaceAndMark { .. }
                | Self::Backspace
                | Self::Delete
                | Self::BackspaceWord
                | Self::DeleteWord
                | Self::BackspaceToStart
        )
    }

    /// The command as a `secure` input applies it (PWD-1). A word move or delete becomes
    /// the one-grapheme command in its direction, undo grouping included, because where a
    /// word ends would show the spaces of the hidden text. Every other command is itself.
    pub(crate) fn masked(self) -> Self {
        match self {
            Self::MoveWordLeft { extend } => Self::MoveLeft { extend },
            Self::MoveWordRight { extend } => Self::MoveRight { extend },
            Self::BackspaceWord => Self::Backspace,
            Self::DeleteWord => Self::Delete,
            command => command,
        }
    }
}

/// A rejected native edit of a live input; the tree is left unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum InputEditError {
    /// No live node has this identity.
    #[error("node {} does not exist", id.get())]
    UnknownNode {
        /// The requested node.
        id: crate::NodeId,
    },
    /// The node exists but is not a text input.
    #[error("node {} is not a text input", id.get())]
    NotInput {
        /// The requested node.
        id: crate::NodeId,
    },
    /// The input has `editable: false`; only selection commands apply.
    #[error("text input {} is read-only", id.get())]
    ReadOnly {
        /// The requested node.
        id: crate::NodeId,
    },
    /// The edit state refused the command.
    #[error(transparent)]
    Edit(#[from] EditError),
}

/// A rejected native selection change; the state is left unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SelectionError {
    /// No live node has this identity.
    #[error("node {} does not exist", id.get())]
    UnknownNode {
        /// The requested node.
        id: crate::NodeId,
    },
    /// The node exists but is not a text input.
    #[error("node {} is not a text input", id.get())]
    NotInput {
        /// The requested node.
        id: crate::NodeId,
    },
    /// An endpoint lies past the end of the text.
    #[error("selection endpoint {offset} is past the text's {length} bytes")]
    OutOfBounds {
        /// The rejected byte offset.
        offset: usize,
        /// The text's length in bytes.
        length: usize,
    },
    /// An endpoint lies inside a UTF-8 scalar.
    #[error("selection endpoint {offset} is inside a UTF-8 scalar")]
    NotScalarBoundary {
        /// The rejected byte offset.
        offset: usize,
    },
    /// No further changed state can be represented by a safe-integer revision.
    #[error("editing revision exhausted")]
    RevisionExhausted,
}

/// The extended grapheme cluster around `offset`, for snapping a native hit.
/// A grapheme boundary returns the empty range at it. An offset inside a scalar is
/// first rounded back to the scalar's start; an offset past EOF clamps to EOF.
/// Linear in the text length at worst; usually proportional to the cluster.
#[must_use]
pub fn grapheme_range(text: &str, offset: ByteOffset) -> Range<ByteOffset> {
    let offset = text.floor_char_boundary(offset.0);
    let mut cursor = GraphemeCursor::new(offset, text.len(), true);
    if grapheme_query(cursor.is_boundary(text, 0)) {
        return ByteOffset(offset)..ByteOffset(offset);
    }
    let start = grapheme_query(cursor.prev_boundary(text, 0)).unwrap_or(0);
    let mut cursor = GraphemeCursor::new(offset, text.len(), true);
    let end = grapheme_query(cursor.next_boundary(text, 0)).unwrap_or(text.len());
    ByteOffset(start)..ByteOffset(end)
}

/// The word, whitespace run or punctuation segment at `offset`, using UAX #29
/// with `AppKit`'s colon split. Offsets inside scalars round back; past EOF clamps.
/// At a segment boundary the following segment wins; EOF selects the preceding one.
/// Segments at most 4 KiB either side, further bounded by LF.
///
/// When `offset` is a grapheme boundary of `text`, so are both endpoints, and the
/// range contains `offset`: an edge inside a cluster (CR LF split at LF, a colon
/// before a combining mark, a window cut) widens to the cluster's edge when that lies
/// within another 4 KiB, and otherwise narrows towards `offset`. A unit inside one
/// cluster longer than that collapses to `offset`. Cost and temporary storage are
/// independent of text length, apart from the lookback a single boundary test needs
/// in a run of regional indicators.
#[must_use]
pub fn word_at(text: &str, offset: ByteOffset) -> Range<ByteOffset> {
    let offset = text.floor_char_boundary(offset.0);
    let window_start = text.ceil_char_boundary(offset.saturating_sub(WORD_WINDOW));
    let window_end = text.floor_char_boundary(offset.saturating_add(WORD_WINDOW).min(text.len()));
    // These bounds are clamped scalar boundaries, including for arbitrary caller offsets.
    let window = &text[window_start..window_end];
    let local = offset - window_start;
    let start = window
        .get(..local)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |separator| separator + 1);
    let end = window
        .get(local..)
        .and_then(|after| after.find('\n'))
        .map_or(window.len(), |separator| local + separator);
    // LF itself is a selectable punctuation unit, rather than the preceding word.
    let range = if window.as_bytes().get(local) == Some(&b'\n') {
        offset..offset + 1
    } else {
        // LF searches above return ordered scalar boundaries inside this window.
        let segment = &window[start..end];
        let target = local - start;
        let range = words::segments(segment)
            .find(|range| {
                range.contains(&target) || (target == segment.len() && range.end == target)
            })
            .unwrap_or(target..target);
        window_start + start + range.start..window_start + start + range.end
    };
    debug_assert!(range.start <= offset && offset <= range.end);
    ByteOffset(cluster_edge(text, range.start, offset, Direction::Backward))
        ..ByteOffset(cluster_edge(text, range.end, offset, Direction::Forward))
}

/// How far `word_at` segments, and how much further it looks for a cluster edge, on
/// each side of its offset.
const WORD_WINDOW: usize = 4096;

/// Which way an edge of a unit faces: its start widens backward, its end forward.
#[derive(Clone, Copy)]
enum Direction {
    Backward,
    Forward,
}

/// `edge` when it is a grapheme boundary of `text`. Otherwise the nearest boundary
/// outward (in `outward`) within `WORD_WINDOW` bytes, else the nearest boundary from
/// `edge` towards `inner` (inclusive), else `inner`. `edge` and `inner` are scalar
/// boundaries with `inner` on the inward side, so the result never crosses `inner`.
fn cluster_edge(text: &str, edge: usize, inner: usize, outward: Direction) -> usize {
    if is_grapheme_boundary(text, edge) {
        return edge;
    }
    let widened = match outward {
        Direction::Backward => {
            let limit = text.ceil_char_boundary(edge.saturating_sub(WORD_WINDOW));
            first_boundary(text, limit..edge, Direction::Backward)
        }
        Direction::Forward => {
            let limit = text.floor_char_boundary(edge.saturating_add(WORD_WINDOW).min(text.len()));
            first_boundary(text, edge..limit, Direction::Forward)
        }
    };
    widened
        .or_else(|| match outward {
            Direction::Backward => first_boundary(text, edge..inner, Direction::Forward),
            Direction::Forward => first_boundary(text, inner..edge, Direction::Backward),
        })
        .unwrap_or(inner)
}

/// The first grapheme boundary of `text` among the scalar boundaries of `span`
/// (both ends included), walking in `direction`. `span`'s ends are scalar boundaries
/// with `start <= end`. One boundary test per scalar, each constant time except in
/// regional-indicator runs.
fn first_boundary(text: &str, span: Range<usize>, direction: Direction) -> Option<usize> {
    debug_assert!(span.start <= span.end);
    // Callers pass ordered scalar boundaries of `text`.
    let slice = &text[span.clone()];
    let starts = slice.char_indices().map(|(index, _)| span.start + index);
    let boundary = |position: &usize| is_grapheme_boundary(text, *position);
    match direction {
        Direction::Forward => starts.chain(std::iter::once(span.end)).find(boundary),
        Direction::Backward => std::iter::once(span.end).chain(starts.rev()).find(boundary),
    }
}

/// Whether `offset`, a scalar boundary of `text`, is an extended grapheme boundary.
fn is_grapheme_boundary(text: &str, offset: usize) -> bool {
    grapheme_query(GraphemeCursor::new(offset, text.len(), true).is_boundary(text, 0))
}

/// The LF-delimited paragraph at `offset`, including its trailing LF when present.
/// Offsets inside scalars round back and past EOF clamps. EOF after a trailing LF
/// selects the empty final paragraph. Cost is linear in the paragraph's byte length.
#[must_use]
pub fn paragraph_at(text: &str, offset: ByteOffset) -> Range<ByteOffset> {
    let offset = text.floor_char_boundary(offset.0);
    let start = paragraphs::start(text, offset);
    let end = paragraphs::end(text, offset);
    ByteOffset(start)..ByteOffset(end + usize::from(end < text.len()))
}

/// Bytes per block of the block-wise UTF-16 counts below. Each byte encodes at most two
/// UTF-16 units, so a block's count of at most 128 fits a `u8` accumulator, which lets
/// the compiler sum a block in vector registers.
const UTF16_BLOCK: usize = 64;

/// UTF-16 units that a UTF-8 byte contributes when every scalar is counted at its lead
/// byte: one for a lead below U+10000, two for a four-byte lead, none for a continuation.
fn utf16_weight(byte: u8) -> u8 {
    // Continuation bytes are `0b10xx_xxxx`; four-byte leads are `0xF0..=0xF4`.
    u8::from(byte & 0xC0 != 0x80) + u8::from(byte >= 0xF0)
}

/// UTF-16 units of the leads in one block.
fn block_units(block: &[u8; UTF16_BLOCK]) -> usize {
    usize::from(
        block
            .iter()
            .fold(0_u8, |sum, &byte| sum + utf16_weight(byte)),
    )
}

/// UTF-16 units of the scalars whose lead byte lies in `bytes`, a slice of UTF-8 that
/// may end inside a scalar (that scalar then counts in full). Linear, block-wise.
fn utf16_units(bytes: &[u8]) -> usize {
    let (blocks, remainder) = bytes.as_chunks::<UTF16_BLOCK>();
    let mut units = 0;
    for block in blocks {
        units += block_units(block);
    }
    units
        + remainder
            .iter()
            .map(|&byte| usize::from(utf16_weight(byte)))
            .sum::<usize>()
}

/// Where a UTF-16 count reaches `target`: the first scalar boundary of `text` before
/// which at least `target` units lie, else EOF, with the units before it.
struct Utf16Position {
    byte: usize,
    units: usize,
}

/// Skips whole blocks while every boundary in them lies below `target`, then steps
/// byte by byte. A block is skipped only if the units of all leads in it keep the count
/// below `target`, so no boundary inside it can reach `target`; the stop may land inside
/// a scalar whose units are already counted, and its continuation bytes weigh nothing.
fn utf16_position(text: &str, target: usize) -> Utf16Position {
    let bytes = text.as_bytes();
    let mut byte = 0;
    let mut units = 0;
    for block in bytes.as_chunks::<UTF16_BLOCK>().0 {
        let skipped = block_units(block);
        if units + skipped >= target {
            break;
        }
        units += skipped;
        byte += UTF16_BLOCK;
    }
    for &next in bytes.iter().skip(byte) {
        let boundary = next & 0xC0 != 0x80;
        if boundary && units >= target {
            break;
        }
        units += usize::from(utf16_weight(next));
        byte += 1;
    }
    Utf16Position { byte, units }
}

/// Converts an arbitrary UTF-16 offset to a scalar-safe byte offset in linear time.
/// Surrogate interiors round forward to the scalar's end; excess offsets clamp to EOF.
#[must_use]
pub fn utf16_to_utf8(text: &str, offset: Utf16Offset) -> ByteOffset {
    ByteOffset(utf16_position(text, offset.0).byte)
}

/// Converts an arbitrary byte offset to UTF-16 in linear time.
/// Scalar interiors round forward to the scalar's end; excess offsets clamp to EOF.
#[must_use]
pub fn utf8_to_utf16(text: &str, offset: ByteOffset) -> Utf16Offset {
    // A scalar whose lead precedes `offset` counts in full, which rounds forward.
    let (prefix, _) = text.as_bytes().split_at(offset.0.min(text.len()));
    Utf16Offset(utf16_units(prefix))
}

/// Converts both endpoints of a selection-like pair with one scan up to the later one,
/// as two [`utf8_to_utf16`] calls would. Each endpoint must be a scalar boundary.
pub(crate) fn utf8_pair_to_utf16(
    text: &str,
    first: ByteOffset,
    second: ByteOffset,
) -> (Utf16Offset, Utf16Offset) {
    debug_assert!(text.is_char_boundary(first.0) && text.is_char_boundary(second.0));
    let low = first.min(second);
    let high = first.max(second);
    let low_units = utf8_to_utf16(text, low).0;
    let (prefix, _) = text.as_bytes().split_at(high.0.min(text.len()));
    let (_, between) = prefix.split_at(low.0.min(prefix.len()));
    let high_units = low_units + utf16_units(between);
    if first <= second {
        (Utf16Offset(low_units), Utf16Offset(high_units))
    } else {
        (Utf16Offset(high_units), Utf16Offset(low_units))
    }
}

/// Converts a UTF-16 offset that must already be a scalar boundary of `text`, without
/// normalizing: returns `None` for an offset past the end or inside a surrogate pair.
/// Linear in the text before the offset.
#[must_use]
pub fn utf16_boundary_to_utf8(text: &str, offset: Utf16Offset) -> Option<ByteOffset> {
    let position = utf16_position(text, offset.0);
    (position.units == offset.0).then_some(ByteOffset(position.byte))
}

/// Sorts endpoints, then converts each with [`utf16_to_utf8`], including empty ranges.
#[must_use]
pub fn utf16_range_to_utf8(text: &str, range: Range<Utf16Offset>) -> Range<ByteOffset> {
    utf16_to_utf8(text, range.start.min(range.end))..utf16_to_utf8(text, range.start.max(range.end))
}

/// Sorts endpoints, then converts each with [`utf8_to_utf16`], including empty ranges.
#[must_use]
pub fn utf8_range_to_utf16(text: &str, range: Range<ByteOffset>) -> Range<Utf16Offset> {
    utf8_to_utf16(text, range.start.min(range.end))..utf8_to_utf16(text, range.start.max(range.end))
}

/// What [`EditState::replace_state`] overwrote, so a rejected batch can restore it.
/// The old text is moved here only when the text changed, so a selection-only request
/// never copies the buffer. `Debug` shows the text's byte length only (PWD-1).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReplacedState {
    history: History,
    text: Option<String>,
    utf16_len: usize,
    selection: Selection,
    revision: u64,
}

/// Byte lengths of a text's start and end that a change left untouched. They never
/// overlap and both end on scalar boundaries of the text they describe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Affixes {
    prefix: usize,
    suffix: usize,
}

impl Affixes {
    /// Nothing is known to be unchanged.
    const NONE: Self = Self {
        prefix: 0,
        suffix: 0,
    };

    /// The longest common scalar prefix of `before` and `after`, then the longest common
    /// scalar suffix of what remains. Linear in the shorter text.
    // Prefix bytes are scalar boundaries of both texts, computed from these strings.
    fn between(before: &str, after: &str) -> Self {
        let prefix = before
            .chars()
            .zip(after.chars())
            .take_while(|(left, right)| left == right)
            .map(|(character, _)| character.len_utf8())
            .sum::<usize>();
        debug_assert!(before.is_char_boundary(prefix) && after.is_char_boundary(prefix));
        let suffix = before[prefix..]
            .chars()
            .rev()
            .zip(after[prefix..].chars().rev())
            .take_while(|(left, right)| left == right)
            .map(|(character, _)| character.len_utf8())
            .sum::<usize>();
        Self { prefix, suffix }
    }

    /// Exactly [`Self::between`]`(before, after)`, found by widening `self`, affixes the
    /// change is known to have left untouched (a replaced range's outside). Costs the
    /// bytes past `self` that still match, so a typical edit never scans the whole text.
    ///
    /// Why it is equal: a scalar is equal in both texts exactly when its bytes are, so
    /// the scalar prefix is the common byte prefix cut back to the start of the scalar
    /// it ends in. The bytes just past `self.prefix` are compared from there because
    /// everything before it already matches. The suffix of what remains after that
    /// prefix is the texts' common suffix, capped at the shorter remainder (a scalar
    /// boundary of both); it too is found bytewise and cut back to a scalar start.
    #[expect(
        clippy::indexing_slicing,
        reason = "`self` is on scalar boundaries of both texts and every slice stays in its bounds"
    )]
    fn widen(self, before: &str, after: &str) -> Self {
        debug_assert!(self.prefix + self.suffix <= before.len().min(after.len()));
        debug_assert_eq!(
            before.as_bytes()[..self.prefix],
            after.as_bytes()[..self.prefix]
        );
        debug_assert_eq!(
            before.as_bytes()[before.len() - self.suffix..],
            after.as_bytes()[after.len() - self.suffix..]
        );
        let (old, new) = (before.as_bytes(), after.as_bytes());
        let mut prefix = self.prefix
            + old[self.prefix..]
                .iter()
                .zip(&new[self.prefix..])
                .take_while(|(left, right)| left == right)
                .count();
        while !(before.is_char_boundary(prefix) && after.is_char_boundary(prefix)) {
            prefix -= 1;
        }
        let remaining = before.len().min(after.len()) - prefix;
        if self.suffix >= remaining {
            return Self {
                prefix,
                suffix: remaining,
            };
        }
        let mut suffix = self.suffix
            + old[..old.len() - self.suffix]
                .iter()
                .rev()
                .zip(new[..new.len() - self.suffix].iter().rev())
                .take(remaining - self.suffix)
                .take_while(|(left, right)| left == right)
                .count();
        while !(before.is_char_boundary(before.len() - suffix)
            && after.is_char_boundary(after.len() - suffix))
        {
            suffix -= 1;
        }
        Self { prefix, suffix }
    }

    /// What is unchanged across two consecutive changes: the shorter of each side.
    /// A byte outside both changed ranges was never touched; the second change keeps
    /// its own suffix in place, so the earlier suffix length still counts from EOF.
    fn merge(self, later: Self) -> Self {
        Self {
            prefix: self.prefix.min(later.prefix),
            suffix: self.suffix.min(later.suffix),
        }
    }
}

/// A new text for [`EditState::publish`], with what the change left untouched and the
/// new text's UTF-16 length, both computed from the edit rather than the whole text.
struct TextChange {
    text: String,
    unchanged: Affixes,
    utf16_len: usize,
}

/// Owned mode-normalized text; all mutations are atomic and revisioned.
/// The UTF-16 limit bounds insertions only, like a browser `maxlength`: initial text,
/// accepted controlled-input text and live text under a lowered limit may exceed it and
/// are kept; deletions always apply and any edit that inserts text is refused unless
/// its result fits the limit.
/// IME endpoints may be scalar boundaries inside a grapheme. Native moves snap both
/// selection endpoints to extended grapheme boundaries. Marked ranges are byte ranges.
/// Equality compares editing state only, not the renderer's pending damage. `Debug` shows
/// the byte lengths of the live text and of every text in the undo history, never their
/// contents (PWD-1).
#[derive(Clone)]
pub struct EditState {
    multiline: bool,
    history: History,
    origin: Origin,
    text: String,
    /// Always `text.encode_utf16().count()`, updated by each edit's delta so a UTF-16
    /// limit never recounts the whole text per keystroke.
    utf16_len: usize,
    selection: Selection,
    marked: Option<Range<ByteOffset>>,
    revision: u64,
    max_length_utf16: Option<usize>,
    /// Untouched affixes of `text` since the last [`Self::take_damage`]; `None` when
    /// the text has not changed since then.
    damage: Option<Affixes>,
}

impl PartialEq for EditState {
    fn eq(&self, other: &Self) -> bool {
        // Destructuring makes a new field a compile error here until it is classified.
        let Self {
            multiline,
            history,
            origin,
            text,
            utf16_len,
            selection,
            marked,
            revision,
            max_length_utf16,
            damage: _,
        } = self;
        *multiline == other.multiline
            && *history == other.history
            && *origin == other.origin
            && *text == other.text
            && *utf16_len == other.utf16_len
            && *selection == other.selection
            && *marked == other.marked
            && *revision == other.revision
            && *max_length_utf16 == other.max_length_utf16
    }
}

impl Eq for EditState {}

impl EditState {
    // Like a browser `maxlength`, a lowered limit never truncates or rejects the live
    // text: the user may have typed past it before JS sees the change, and failing the
    // batch would stop the app. The limit only refuses insertions (see `replace`).
    pub(crate) fn set_max_length(&mut self, limit: Option<usize>) {
        self.max_length_utf16 = limit;
    }

    /// Initializes normalized text with a caret at EOF, no mark and revision zero.
    /// CRLF becomes one space; CR, LF, U+2028 and U+2029 each become one space.
    /// Text longer than `max_length_utf16` is kept whole: the limit refuses only later
    /// insertions.
    ///
    /// # Errors
    /// Returns [`EditError::TextTooLong`] if normalized text exceeds `MAX_TEXT_BYTES`.
    pub fn new(text: &str, max_length_utf16: Option<usize>) -> Result<Self, EditError> {
        Self::new_with_multiline(text, max_length_utf16, false)
    }

    /// Initializes text using LF separators in multiline mode and spaces otherwise. Text
    /// longer than `max_length_utf16` is kept whole, as in [`Self::new`].
    ///
    /// # Errors
    /// Returns [`EditError::TextTooLong`] if normalized text exceeds `MAX_TEXT_BYTES`.
    pub fn new_with_multiline(
        text: &str,
        max_length_utf16: Option<usize>,
        multiline: bool,
    ) -> Result<Self, EditError> {
        // `normalize` refuses input over `MAX_TEXT_BYTES`, and normalizing never grows it.
        let text = normalize(text, multiline)?;
        let utf16_len = text.encode_utf16().count();
        Ok(Self {
            multiline,
            history: History::default(),
            origin: Origin::Typing,
            selection: Selection::caret(text.len()),
            text,
            utf16_len,
            marked: None,
            revision: 0,
            max_length_utf16,
            // A renderer may hold layout for an earlier node with the same identity.
            damage: Some(Affixes::NONE),
        })
    }

    /// Takes the text's damage: a byte range of the current text outside which every
    /// byte is unchanged since the previous take. Returns `None` when the text has not
    /// changed since then; a fresh state reports its whole text.
    ///
    /// Guarantees, for the returned `start..end`:
    /// - `start <= end <= text().len()`, and both are scalar boundaries of `text()`.
    /// - `text()[..start]` equals the first `start` bytes of the text at the previous
    ///   take, and `text()[end..]` equals that text's last `len - end` bytes.
    /// - The range is conservative: it may cover unchanged bytes (rollback widens it
    ///   to the whole text), and an empty range marks a pure deletion at `start`.
    /// - Every text change merges in: typing, IME, paste, cut, deletion, undo, redo,
    ///   composition cancel and accepted controlled requests. Selection and mark
    ///   changes alone are not damage; they advance [`Self::revision`].
    ///
    /// Constant time; the next call returns `None` until the text changes again.
    pub fn take_damage(&mut self) -> Option<Range<usize>> {
        let unchanged = self.damage.take()?;
        debug_assert!(unchanged.prefix + unchanged.suffix <= self.text.len());
        Some(unchanged.prefix..self.text.len() - unchanged.suffix)
    }

    fn record_damage(&mut self, unchanged: Affixes) {
        self.damage = Some(
            self.damage
                .map_or(unchanged, |damage| damage.merge(unchanged)),
        );
    }

    /// The cached UTF-16 length, for tests that compare it with a full count.
    #[cfg(test)]
    pub(crate) fn utf16_len(&self) -> usize {
        self.utf16_len
    }

    /// Returns the current normalized text without copying it.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Borrows the selected text in document order, empty for a collapsed caret.
    #[must_use]
    pub fn selected_text(&self) -> &str {
        let range = self.selection.range();
        debug_assert!(range.end <= self.text.len());
        debug_assert!(self.text.is_char_boundary(range.start));
        debug_assert!(self.text.is_char_boundary(range.end));
        // Private state stores only in-bounds scalar selection endpoints.
        &self.text[range]
    }

    /// Returns direction-preserving, scalar-safe byte endpoints.
    #[must_use]
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Returns the composition byte range, always ordered and within the text.
    #[must_use]
    pub fn marked_range(&self) -> Option<Range<ByteOffset>> {
        self.marked.clone()
    }

    /// Returns the monotonic revision, bounded by [`MAX_EDIT_REVISION`].
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Replaces explicit UTF-16 range, else mark, else ordered selection.
    /// Normalizes line separators, clears the mark and places the caret after insertion.
    /// Ranges use [`utf16_range_to_utf8`]; limit/exhaustion errors change nothing.
    /// An empty implicit replacement during composition cancels to its baseline.
    /// Empty text is never refused by the UTF-16 limit.
    ///
    /// # Errors
    /// Returns a length error if the result exceeds the byte limit, or a non-empty
    /// insertion leaves it over the UTF-16 limit, or
    /// [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn replace_text_in_range(
        &mut self,
        range: Option<Range<Utf16Offset>>,
        text: &str,
    ) -> Result<EditEffect, EditError> {
        self.replace(range, text, None, false, MAX_TEXT_BYTES)
    }

    /// Uses the same precedence and atomic normalization as `replace_text_in_range`.
    /// Marks nonempty inserted text; empty implicit preedit cancels to its baseline. Selection is
    /// relative to the *normalized* insertion, sorted/clamped/rounded by the conversion
    /// rule. `None` places a caret after insertion. Errors leave all state unchanged.
    ///
    /// # Errors
    /// Returns a length error by the same rules as `replace_text_in_range`, or
    /// [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<Utf16Offset>>,
        text: &str,
        new_selected_range_relative: Option<Range<Utf16Offset>>,
    ) -> Result<EditEffect, EditError> {
        self.replace(
            range,
            text,
            new_selected_range_relative,
            true,
            MAX_TEXT_BYTES,
        )
    }

    /// Clears composition metadata without changing text or selection.
    /// An absent mark is a no-op, even at the revision limit.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn unmark_text(&mut self) -> Result<EditEffect, EditError> {
        self.publish(None, self.selection, None)
    }

    /// Moves left by one grapheme; without extension a nonempty selection collapses
    /// to its left edge (rounded backward). Extension retains the anchor, rounded
    /// backward if IME left it inside a grapheme. Composition metadata is retained.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn move_left(&mut self, extend: bool) -> Result<EditEffect, EditError> {
        let target = if !extend && self.selection.anchor != self.selection.head {
            self.floor_boundary(self.selection.range().start)
        } else {
            self.previous_boundary(self.selection.head.0)
        };
        self.move_to(target, extend)
    }

    /// Moves right by one grapheme; without extension a nonempty selection collapses
    /// to its right edge (rounded forward). Extension uses the same anchor rule as left.
    /// Composition metadata is retained.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn move_right(&mut self, extend: bool) -> Result<EditEffect, EditError> {
        let target = if !extend && self.selection.anchor != self.selection.head {
            self.ceil_boundary(self.selection.range().end)
        } else {
            self.next_boundary(self.selection.head.0)
        };
        self.move_to(target, extend)
    }

    /// Moves to byte zero, retaining the grapheme-snapped anchor only when extending.
    /// Text and composition metadata are retained; errors leave state unchanged.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn home(&mut self, extend: bool) -> Result<EditEffect, EditError> {
        self.move_to(0, extend)
    }

    /// Moves to EOF, retaining the grapheme-snapped anchor only when extending.
    /// Text and composition metadata are retained; errors leave state unchanged.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn end(&mut self, extend: bool) -> Result<EditEffect, EditError> {
        self.move_to(self.text.len(), extend)
    }

    /// Native pointer selection: replaces anchor and head, retaining text and mark.
    /// Endpoints must be scalar boundaries within the text; the caller snaps pointer
    /// hits to graphemes. Advances the revision only when the selection changes.
    pub(crate) fn set_selection(
        &mut self,
        selection: Selection,
    ) -> Result<EditEffect, SelectionError> {
        for endpoint in [selection.anchor, selection.head] {
            if endpoint.0 > self.text.len() {
                return Err(SelectionError::OutOfBounds {
                    offset: endpoint.0,
                    length: self.text.len(),
                });
            }
            if !self.text.is_char_boundary(endpoint.0) {
                return Err(SelectionError::NotScalarBoundary { offset: endpoint.0 });
            }
        }
        self.publish(None, selection, self.marked.clone())
            .map_err(|error| match error {
                EditError::RevisionExhausted => SelectionError::RevisionExhausted,
                EditError::TextTooLong
                | EditError::MaxLengthExceeded { .. }
                | EditError::TreeTextBudget => {
                    unreachable!("a selection change never edits text")
                }
            })
    }

    /// Replaces the whole state for an accepted controlled-input request: `text` when
    /// given (the caller validated its bytes and line separators, and it differs from
    /// the current text; it may exceed the UTF-16 limit, which bounds only what the user
    /// adds), then `selection`, which must lie on scalar boundaries of the
    /// resulting text. Requires no mark: composition defers such requests. Advances the
    /// revision exactly once and returns what was replaced. An error changes nothing.
    pub(crate) fn replace_state(
        &mut self,
        text: Option<String>,
        selection: Selection,
    ) -> Result<ReplacedState, EditError> {
        debug_assert!(self.marked.is_none());
        debug_assert!(text.as_ref().is_none_or(|text| {
            *text != self.text
                && text.len() <= MAX_TEXT_BYTES
                && !text.contains(['\r', '\u{2028}', '\u{2029}'])
                && (self.multiline || !text.contains('\n'))
        }));
        let resulting = text.as_deref().unwrap_or(&self.text);
        debug_assert!(resulting.is_char_boundary(selection.anchor.0));
        debug_assert!(resulting.is_char_boundary(selection.head.0));
        debug_assert!(text.is_some() || selection != self.selection);
        if self.revision >= MAX_EDIT_REVISION {
            return Err(EditError::RevisionExhausted);
        }
        let history = if text.is_some() {
            std::mem::take(&mut self.history)
        } else {
            let previous = self.history.clone();
            self.history.close();
            previous
        };
        let utf16_len = self.utf16_len;
        // A controlled request is a rare path that already costs O(text) to validate,
        // so the exact prefix/suffix diff is affordable here.
        let text = text.map(|text| {
            self.record_damage(Affixes::between(&self.text, &text));
            self.utf16_len = text.encode_utf16().count();
            std::mem::replace(&mut self.text, text)
        });
        let replaced = ReplacedState {
            history,
            text,
            utf16_len,
            selection: std::mem::replace(&mut self.selection, selection),
            revision: self.revision,
        };
        self.revision += 1;
        Ok(replaced)
    }

    /// Undoes [`Self::replace_state`] during batch rollback, restoring text, selection
    /// and revision exactly. The mark was absent before and after the replacement.
    /// A restored text widens the damage to the whole text: the renderer may have
    /// seen either side, and over-invalidation is always safe.
    pub(crate) fn restore_state(&mut self, replaced: ReplacedState) {
        debug_assert!(self.marked.is_none());
        self.history = replaced.history;
        if let Some(text) = replaced.text {
            self.text = text;
            self.utf16_len = replaced.utf16_len;
            self.damage = Some(Affixes::NONE);
        }
        self.selection = replaced.selection;
        self.revision = replaced.revision;
    }

    /// Jumps to `revision`, to exercise exhaustion without 2^53 edits.
    #[cfg(test)]
    pub(crate) fn set_revision_for_test(&mut self, revision: u64) {
        self.revision = revision;
    }

    /// Applies one native command; the resulting text may hold at most `max_bytes`
    /// UTF-8 bytes: the caller's share of a wider budget, at least the current length
    /// (so deletion always fits) and at most `MAX_TEXT_BYTES`. An error changes nothing.
    pub(crate) fn apply(
        &mut self,
        command: EditCommand<'_>,
        max_bytes: usize,
    ) -> Result<EditEffect, EditError> {
        debug_assert!((self.text.len()..=MAX_TEXT_BYTES).contains(&max_bytes));
        if matches!(command, EditCommand::Undo | EditCommand::Redo) {
            return self.replay(matches!(command, EditCommand::Redo), max_bytes);
        }
        if matches!(command, EditCommand::CloseHistory) {
            self.history.close();
            return Ok(EditEffect::Unchanged);
        }
        if matches!(command, EditCommand::CancelComposition) {
            return self.cancel_composition(max_bytes);
        }
        let previous_origin = self.origin;
        self.origin = match &command {
            EditCommand::Replace { range: None, text } if !text.is_empty() => Origin::Typing,
            EditCommand::Backspace => Origin::Backward,
            EditCommand::Delete => Origin::Forward,
            _ => Origin::Separate,
        };
        let result = match command {
            EditCommand::Undo
            | EditCommand::Redo
            | EditCommand::CloseHistory
            | EditCommand::CancelComposition => unreachable!("handled above"),
            EditCommand::Paste { text } => self.replace(None, text, None, false, max_bytes),
            EditCommand::Cut => self.delete_range(self.selection.range()),
            EditCommand::Replace { range, text } => {
                self.replace(range, text, None, false, max_bytes)
            }
            EditCommand::ReplaceAndMark {
                range,
                text,
                selected,
            } => self.replace(range, text, selected, true, max_bytes),
            EditCommand::Unmark => self.unmark_text(),
            EditCommand::Select { anchor, head } => {
                let selection = Selection {
                    anchor: utf16_to_utf8(&self.text, anchor),
                    head: utf16_to_utf8(&self.text, head),
                };
                self.publish(None, selection, self.marked.clone())
            }
            EditCommand::MoveLeft { extend } => self.move_left(extend),
            EditCommand::MoveRight { extend } => self.move_right(extend),
            EditCommand::Home { extend } => self.home(extend),
            EditCommand::End { extend } => self.end(extend),
            EditCommand::SelectAll => self.select_all(),
            EditCommand::MoveTo { offset, extend } => {
                let offset = self.text.floor_char_boundary(offset.0);
                self.move_to(self.floor_boundary(offset), extend)
            }
            EditCommand::ParagraphStart { extend } => {
                let head = self.selection.head.0;
                let start = paragraphs::start(&self.text, head);
                // From a paragraph start, the previous paragraph starts before its LF.
                let target = if start == head && head > 0 {
                    paragraphs::start(&self.text, head - 1)
                } else {
                    start
                };
                self.move_to(target, extend)
            }
            EditCommand::ParagraphEnd { extend } => {
                let head = self.selection.head.0;
                let end = paragraphs::end(&self.text, head);
                // From a paragraph end, the next paragraph begins after this LF.
                let target = if end == head && head < self.text.len() {
                    paragraphs::end(&self.text, head + 1)
                } else {
                    end
                };
                self.move_to(target, extend)
            }
            EditCommand::MoveWordLeft { extend } => self.move_to(self.word_left(false), extend),
            EditCommand::MoveWordRight { extend } => self.move_to(self.word_right(false), extend),
            EditCommand::BackspaceWord => self.delete_to(self.word_left(true), false),
            EditCommand::DeleteWord => self.delete_to(self.word_right(true), true),
            EditCommand::BackspaceToStart => self.delete_to(0, false),
            // Deletion only shrinks the text, so no byte budget can refuse it.
            EditCommand::Backspace => self.backspace(),
            EditCommand::Delete => self.delete(),
        };
        if matches!(result, Ok(EditEffect::Unchanged)) && self.origin != Origin::Typing {
            self.history.close();
        }
        self.origin = previous_origin;
        result
    }

    /// Selects the entire text with anchor zero and head EOF, retaining the mark.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn select_all(&mut self) -> Result<EditEffect, EditError> {
        self.publish(
            None,
            Selection {
                anchor: ByteOffset(0),
                head: ByteOffset(self.text.len()),
            },
            self.marked.clone(),
        )
    }

    /// Deletes the selection, or the grapheme containing/preceding a collapsed caret.
    /// Uses explicit replacement precedence, clears the mark and never partially edits.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn backspace(&mut self) -> Result<EditEffect, EditError> {
        let range = self.selection.range();
        let range = if range.is_empty() {
            self.previous_boundary(range.start)..self.ceil_boundary(range.end)
        } else {
            range
        };
        self.delete_range(range)
    }

    /// Deletes the selection, or the grapheme containing/following a collapsed caret.
    /// Uses explicit replacement precedence, clears the mark and never partially edits.
    ///
    /// # Errors
    /// Returns [`EditError::RevisionExhausted`] if a change cannot advance the revision.
    pub fn delete(&mut self) -> Result<EditEffect, EditError> {
        let range = self.selection.range();
        let range = if range.is_empty() {
            self.floor_boundary(range.start)..self.next_boundary(range.end)
        } else {
            range
        };
        self.delete_range(range)
    }

    fn word_left(&self, deleting: bool) -> usize {
        // AppKit backward word deletion treats a decimal point before a digit as
        // its own unit, even though movement traverses the entire numeric word.
        if deleting && words::decimal_point_before(&self.text, self.selection.head.0) {
            return self.previous_boundary(self.selection.head.0);
        }
        let target = words::start_before(&self.text, self.selection.head.0, deleting).unwrap_or(0);
        let target = if deleting && words::decimal_point_before(&self.text, target) {
            self.previous_boundary(target)
        } else {
            target
        };
        self.floor_boundary(target)
    }

    fn word_right(&self, deleting: bool) -> usize {
        let target = words::end_after(&self.text, self.selection.head.0, deleting)
            .unwrap_or(self.text.len());
        self.ceil_boundary(target)
    }

    fn delete_to(&mut self, target: usize, forward: bool) -> Result<EditEffect, EditError> {
        let selection = self.selection.range();
        let range = if selection.is_empty() {
            if forward {
                self.floor_boundary(selection.start)..target
            } else {
                target..self.ceil_boundary(selection.end)
            }
        } else {
            selection
        };
        self.delete_range(range)
    }

    fn delete_range(&mut self, range: Range<usize>) -> Result<EditEffect, EditError> {
        self.replace_text_in_range(
            Some(utf8_range_to_utf16(
                &self.text,
                ByteOffset(range.start)..ByteOffset(range.end),
            )),
            "",
        )
    }

    fn move_to(&mut self, target: usize, extend: bool) -> Result<EditEffect, EditError> {
        let selection = Selection {
            anchor: ByteOffset(if extend {
                self.floor_boundary(self.selection.anchor.0)
            } else {
                target
            }),
            head: ByteOffset(target),
        };
        self.publish(None, selection, self.marked.clone())
    }

    /// Last grapheme boundary strictly before `offset`, or zero.
    fn previous_boundary(&self, offset: usize) -> usize {
        grapheme_query(
            GraphemeCursor::new(offset, self.text.len(), true).prev_boundary(&self.text, 0),
        )
        .unwrap_or(0)
    }

    /// First grapheme boundary strictly after `offset`, or EOF.
    fn next_boundary(&self, offset: usize) -> usize {
        grapheme_query(
            GraphemeCursor::new(offset, self.text.len(), true).next_boundary(&self.text, 0),
        )
        .unwrap_or(self.text.len())
    }

    /// `offset` when it is a grapheme boundary, else the boundary before it.
    fn floor_boundary(&self, offset: usize) -> usize {
        if self.is_boundary(offset) {
            offset
        } else {
            self.previous_boundary(offset)
        }
    }

    /// `offset` when it is a grapheme boundary, else the boundary after it.
    fn ceil_boundary(&self, offset: usize) -> usize {
        if self.is_boundary(offset) {
            offset
        } else {
            self.next_boundary(offset)
        }
    }

    fn is_boundary(&self, offset: usize) -> bool {
        grapheme_query(
            GraphemeCursor::new(offset, self.text.len(), true).is_boundary(&self.text, 0),
        )
    }

    fn replace(
        &mut self,
        range: Option<Range<Utf16Offset>>,
        text: &str,
        relative: Option<Range<Utf16Offset>>,
        mark: bool,
        max_bytes: usize,
    ) -> Result<EditEffect, EditError> {
        if text.is_empty() && range.is_none() && self.marked.is_some() {
            return self.cancel_composition(max_bytes);
        }
        let range = range
            .map(|range| utf16_range_to_utf8(&self.text, range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| {
                let range = self.selection.range();
                ByteOffset(range.start)..ByteOffset(range.end)
            });
        // Private state and normalized explicit ranges guarantee safe replacement bounds.
        debug_assert!(range.start <= range.end);
        debug_assert!(self.text.is_char_boundary(range.start.0));
        debug_assert!(self.text.is_char_boundary(range.end.0));
        let insertion = normalize(text, self.multiline)?;
        let resulting_length = self.text.len() - (range.end.0 - range.start.0) + insertion.len();
        if resulting_length > MAX_TEXT_BYTES {
            return Err(EditError::TextTooLong);
        }
        if resulting_length > max_bytes {
            return Err(EditError::TreeTextBudget);
        }
        // The endpoints are scalar boundaries within the text (asserted above).
        let removed_utf16 = self.text[range.start.0..range.end.0].encode_utf16().count();
        let utf16_len = self.utf16_len - removed_utf16 + insertion.encode_utf16().count();
        // Live text may exceed a limit lowered after it was typed. An edit that inserts
        // nothing only shortens the text, so it is always admitted: the user can always
        // delete their way back under the limit.
        if !insertion.is_empty() {
            check_length(resulting_length, utf16_len, self.max_length_utf16)?;
        }
        let mut candidate = self.text.clone();
        candidate.replace_range(range.start.0..range.end.0, &insertion);
        let unchanged = Affixes {
            prefix: range.start.0,
            suffix: self.text.len() - range.end.0,
        };
        let selection = relative.map_or_else(
            || Selection::caret(range.start.0 + insertion.len()),
            |relative| {
                let selected = utf16_range_to_utf8(&insertion, relative);
                Selection {
                    anchor: ByteOffset(range.start.0 + selected.start.0),
                    head: ByteOffset(range.start.0 + selected.end.0),
                }
            },
        );
        let marked = (mark && !insertion.is_empty())
            .then(|| range.start..ByteOffset(range.start.0 + insertion.len()));
        self.publish(
            Some(TextChange {
                text: candidate,
                unchanged,
                utf16_len,
            }),
            selection,
            marked,
        )
    }

    /// Commits a candidate state; `None` text means the text is unchanged, so moves
    /// neither copy nor compare the (up to 1 MiB) buffer.
    fn publish(
        &mut self,
        change: Option<TextChange>,
        selection: Selection,
        marked: Option<Range<ByteOffset>>,
    ) -> Result<EditEffect, EditError> {
        let change = change.filter(|change| change.text != self.text);
        debug_assert!(change.as_ref().is_none_or(|change| change.unchanged.prefix
            + change.unchanged.suffix
            <= change.text.len()));
        let text = change.as_ref().map(|change| change.text.as_str());
        let resulting = text.unwrap_or(&self.text);
        debug_assert!(resulting.is_char_boundary(selection.anchor.0));
        debug_assert!(resulting.is_char_boundary(selection.head.0));
        debug_assert!(marked.as_ref().is_none_or(|range| range.start <= range.end
            && resulting.is_char_boundary(range.start.0)
            && resulting.is_char_boundary(range.end.0)));
        let effect = EditEffect::Changed {
            text: text.is_some(),
            selection: self.selection != selection,
            mark: self.marked != marked,
        };
        if effect
            == (EditEffect::Changed {
                text: false,
                selection: false,
                mark: false,
            })
        {
            return Ok(EditEffect::Unchanged);
        }
        if self.revision >= MAX_EDIT_REVISION {
            return Err(EditError::RevisionExhausted);
        }
        self.history.record(
            &self.text,
            resulting,
            change
                .as_ref()
                .map_or(Affixes::NONE, |change| change.unchanged),
            self.selection,
            selection,
            self.marked.is_some(),
            marked.is_some(),
            self.origin,
        );
        if let Some(change) = change {
            self.text = change.text;
            self.utf16_len = change.utf16_len;
            self.record_damage(change.unchanged);
        }
        self.selection = selection;
        self.marked = marked;
        self.revision += 1;
        Ok(effect)
    }
}

/// The whole text is always the chunk at offset zero, so the cursor never needs more
/// context.
fn grapheme_query<T>(answer: Result<T, GraphemeIncomplete>) -> T {
    answer.unwrap_or_else(|incomplete| {
        unreachable!("a whole-text chunk at offset zero is complete: {incomplete:?}")
    })
}

/// Checks a text's byte length and its UTF-16 length, both already known.
fn check_length(bytes: usize, utf16_len: usize, limit: Option<usize>) -> Result<(), EditError> {
    if bytes > MAX_TEXT_BYTES {
        return Err(EditError::TextTooLong);
    }
    if let Some(limit) = limit
        && utf16_len > limit
    {
        return Err(EditError::MaxLengthExceeded { limit });
    }
    Ok(())
}

fn normalize(text: &str, multiline: bool) -> Result<String, EditError> {
    // Refuse oversized native input before allocating a normalized insertion.
    if text.len() > MAX_TEXT_BYTES {
        return Err(EditError::TextTooLong);
    }
    let separator = if multiline { '\n' } else { ' ' };
    let mut normalized = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let character = match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                separator
            }
            '\n' | '\u{2028}' | '\u{2029}' => separator,
            character => character,
        };
        if normalized.len() + character.len_utf8() > MAX_TEXT_BYTES {
            return Err(EditError::TextTooLong);
        }
        normalized.push(character);
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod selection_unit_tests {
    use super::{ByteOffset, grapheme_range, paragraph_at, word_at};

    /// The word at `offset` (a grapheme boundary), checked to have cluster-edge
    /// endpoints around `offset`.
    fn word_on_cluster_edges(text: &str, offset: usize) -> std::ops::Range<usize> {
        let range = word_at(text, ByteOffset(offset));
        for endpoint in [range.start, range.end] {
            assert!(
                grapheme_range(text, endpoint).is_empty() && text.is_char_boundary(endpoint.0),
                "{range:?} splits a cluster at {endpoint:?}"
            );
        }
        assert!(range.start.0 <= offset && offset <= range.end.0);
        range.start.0..range.end.0
    }

    #[test]
    fn words_widen_to_crlf_and_combining_clusters() {
        assert_eq!(word_on_cluster_edges("a\r\nb", 1), 1..3);
        assert_eq!(word_on_cluster_edges("a\r\nb", 3), 3..4);
        assert_eq!(
            word_at("a\r\nb", ByteOffset(2)),
            ByteOffset(1)..ByteOffset(3)
        );
        assert_eq!(word_on_cluster_edges("a:\u{301}b", 1), 1..4);
        assert_eq!(word_on_cluster_edges("a:\u{301}b", 0), 0..1);
        assert_eq!(word_on_cluster_edges("a:\u{301}b", 4), 4..5);
        for offset in [0, 1, 3, 5, 8] {
            word_on_cluster_edges("x\r\n\r\n:\u{301}", offset);
        }
    }

    #[test]
    fn window_cuts_widen_within_bound_and_narrow_past_it() {
        // The cut lands 106 bytes before the cluster ends: widened to its end.
        let near = format!("{}b{}", "a".repeat(4000), "\u{301}".repeat(100));
        assert_eq!(word_on_cluster_edges(&near, 0), 0..near.len());
        // The cluster runs on far past the extra bound: narrowed to its start.
        let far = format!("{}b{}", "a".repeat(4000), "\u{301}".repeat(6000));
        assert_eq!(word_on_cluster_edges(&far, 0), 0..4000);
        // One cluster longer than both bounds collapses onto the offset.
        let long = format!("a{}", "\u{301}".repeat(5000));
        assert_eq!(word_on_cluster_edges(&long, 0), 0..0);
        assert_eq!(
            word_on_cluster_edges(&long, long.len()),
            long.len()..long.len()
        );
        // A cut start widens backward the same way: EOF of a 6001-byte cluster.
        let tail = format!("b{}", "\u{301}".repeat(3000));
        assert_eq!(word_on_cluster_edges(&tail, tail.len()), 0..tail.len());
        // Leading marks at a window cut segment apart from the letters after them.
        let split = format!("b{}{}", "\u{301}".repeat(3000), "a".repeat(1000));
        assert_eq!(
            word_on_cluster_edges(&split, split.len()),
            6001..split.len()
        );
    }

    #[test]
    fn words_keep_spaces_punctuation_and_split_colons() {
        let text = "hello  world:ok. 中文 👩‍💻 e\u{301}";
        for (offset, expected) in [
            (1, "hello"),
            (5, "  "),
            (8, "world"),
            (12, ":"),
            (13, "ok"),
            (15, "."),
            (17, "中"),
            (20, "文"),
            (24, "👩‍💻"),
            (37, "e\u{301}"),
        ] {
            let range = word_at(text, ByteOffset(offset));
            assert_eq!(&text[range.start.0..range.end.0], expected, "at {offset}");
        }
        assert_eq!(
            word_at("", ByteOffset(usize::MAX)),
            ByteOffset(0)..ByteOffset(0)
        );
        assert_eq!(
            word_at("hi", ByteOffset(usize::MAX)),
            ByteOffset(0)..ByteOffset(2)
        );
        assert_eq!(
            word_at("hi\nbye", ByteOffset(2)),
            ByteOffset(2)..ByteOffset(3)
        );
    }

    #[test]
    fn word_window_cuts_a_nine_kib_word_without_scanning_the_rest() {
        let text = "x".repeat(9 * 1024);
        super::words::SEGMENTED_BYTES.with(|bytes| bytes.set(0));
        assert_eq!(
            word_at(&text, ByteOffset(4608)),
            ByteOffset(512)..ByteOffset(8704)
        );
        super::words::SEGMENTED_BYTES.with(|bytes| assert_eq!(bytes.get(), 8192));
        let text = "中".repeat(4096);
        let range = word_at(&text, ByteOffset(6001));
        assert!(text.is_char_boundary(range.start.0) && text.is_char_boundary(range.end.0));
    }

    #[test]
    fn paragraphs_include_only_their_own_trailing_lf() {
        for (text, offset, expected) in [
            ("one\ntwo", 1, 0..4),
            ("one\ntwo", 3, 0..4),
            ("one\ntwo", 4, 4..7),
            ("one\n", 4, 4..4),
            ("", 99, 0..0),
            ("\n\n", 0, 0..1),
            ("中", usize::MAX, 0..3),
        ] {
            assert_eq!(
                paragraph_at(text, ByteOffset(offset)),
                ByteOffset(expected.start)..ByteOffset(expected.end)
            );
        }
    }
}
