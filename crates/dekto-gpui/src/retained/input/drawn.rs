//! What a single-line input's shaped line holds in place of its text, and the offsets of
//! that line against the text's: none for a plain input, a table for a `secure` one, whose
//! line is bullets (PWD-1).
//!
//! Geometry (caret, selection, hit testing, scroll) reads [`LineOffset`]s only, so a
//! secure input measures exactly as a plain input holding the same bullets. Text offsets
//! are translated here, where they enter or leave the line.
use super::Shaped;
use crate::style;
use dekto_core::editing::{self, ByteOffset, Utf16Offset};
use gpui::{Font, SharedString, WindowTextSystem, px};
use std::ops::Range;

/// What a secure input draws for each grapheme cluster of its text: the character
/// `NSSecureTextField` draws in the same font (hue-5b). `AppKit` takes the first of the
/// constants below, in their order, that the font itself has a glyph for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bullet(char);

impl Bullet {
    /// Apple's private character for the system font's password bullet, in its upright
    /// faces: twice as wide as their U+2022.
    const SYSTEM: Self = Self('\u{f79a}');
    /// Z NOTATION SPOT, which the system font's italic faces have instead.
    const SPOT: Self = Self('\u{2981}');
    const BULLET: Self = Self('\u{2022}');
    /// For a font without any bullet. One that lacks this too borrows another font's.
    const ASTERISK: Self = Self('*');

    /// The bullet of `font`'s own face, at every size. Another font that the system would
    /// borrow the glyph from does not count. `AppKit` looks for [`Self::SYSTEM`] in every
    /// font; here only the system font is asked for it, since in an icon font that private
    /// character may be any picture.
    ///
    /// Off macOS it is always U+2022. No control there sets the rule above, and the question
    /// has no safe answer: GPUI's Windows text system reports glyph 0, the box for a missing
    /// character, as a glyph the font has.
    pub(super) fn of(font: &Font, text: &WindowTextSystem) -> Self {
        if !cfg!(target_os = "macos") {
            return Self::BULLET;
        }
        let face = text.resolve_font(font);
        let has = |bullet: Self| text.advance(face, px(1.0), bullet.0).is_ok();
        if style::is_system_ui(font) && has(Self::SYSTEM) {
            return Self::SYSTEM;
        }
        [Self::SPOT, Self::BULLET]
            .into_iter()
            .find(|bullet| has(*bullet))
            .unwrap_or(Self::ASTERISK)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn character(self) -> char {
        self.0
    }

    /// The bytes one bullet takes in the line.
    fn len(self) -> usize {
        self.0.len_utf8()
    }
}

/// A byte offset into the line an input draws. It equals the byte offset into the text
/// unless the line is bullets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LineOffset(pub(super) usize);

/// What a shaped line holds.
pub(super) enum Drawn {
    /// The placeholder, because the text is empty.
    Placeholder,
    /// The text itself.
    Text,
    /// One bullet per grapheme cluster of a secure input's text, which the line does not
    /// hold.
    Bullets(Bullets),
}

/// A boundary between grapheme clusters, in the two units text offsets come in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edge {
    byte: ByteOffset,
    utf16: Utf16Offset,
}

/// Where each bullet's cluster lies in the text it hides. It holds offsets only, never
/// the text.
pub(super) struct Bullets {
    bullet: Bullet,
    /// The edge before each cluster, then the text's end: never empty, the first is zero,
    /// and both units increase strictly.
    edges: Box<[Edge]>,
}

impl Bullets {
    /// The table for `text`, drawn as `bullet`s. Linear in the text.
    pub(super) fn of(text: &str, bullet: Bullet) -> Self {
        Self {
            bullet,
            edges: edges(text).collect(),
        }
    }

    /// The line to draw: one bullet per cluster.
    pub(super) fn line(&self) -> SharedString {
        SharedString::from(String::from(self.bullet.0).repeat(self.last()))
    }

    /// Whether `text` has its clusters at the same offsets, so this table and its line
    /// are still right for it. Constant time when the length differs, else linear,
    /// without allocating.
    pub(super) fn fits(&self, text: &str) -> bool {
        self.end().byte.0 == text.len() && edges(text).eq(self.edges.iter().copied())
    }

    /// The index of the last edge, which is the number of bullets.
    fn last(&self) -> usize {
        self.edges.len() - 1
    }

    fn end(&self) -> Edge {
        self.edge(self.last())
    }

    fn edge(&self, index: usize) -> Edge {
        *self
            .edges
            .get(index)
            .unwrap_or_else(|| unreachable!("a line of bullets has one edge per bullet, plus one"))
    }

    /// The text edge at `offset`, which lies on a bullet boundary of the line.
    fn edge_at(&self, offset: LineOffset) -> Edge {
        debug_assert!(offset.0.is_multiple_of(self.bullet.len()), "{offset:?}");
        self.edge(offset.0 / self.bullet.len())
    }

    /// The bullet boundary at the first edge whose `unit` reaches `offset`: an offset
    /// inside a cluster rounds forward, as one inside a surrogate pair does, and an offset
    /// past the end clamps to it.
    fn boundary<U: Ord>(&self, offset: &U, unit: impl Fn(&Edge) -> U) -> LineOffset {
        let index = self.edges.partition_point(|edge| unit(edge) < *offset);
        LineOffset(index.min(self.last()) * self.bullet.len())
    }

    /// The bullets `range` touches: both ends of a non-empty range widen to their
    /// cluster's edges, so a mark that joins the cluster before it still shows.
    fn range<U: Ord>(&self, range: &Range<U>, unit: impl Fn(&Edge) -> U) -> Range<LineOffset> {
        let end = self.boundary(&range.end, &unit);
        if range.start >= range.end {
            return end..end;
        }
        // The first edge is zero, so at least one edge is at or before any start.
        let after = self.edges.partition_point(|edge| unit(edge) <= range.start);
        LineOffset((after - 1) * self.bullet.len())..end
    }
}

/// The edges of `text`'s extended grapheme clusters, in order. Each step segments only
/// what follows the edge it starts from, which gives the same clusters and keeps a run of
/// regional indicators linear: segmenting from inside the whole text counts the run back
/// to its start at every flag.
fn edges(text: &str) -> impl Iterator<Item = Edge> + '_ {
    let start = Edge {
        byte: ByteOffset(0),
        utf16: Utf16Offset(0),
    };
    let mut rest = text;
    std::iter::successors(Some(start), move |edge| {
        let first = rest.chars().next()?;
        let end = editing::grapheme_range(rest, ByteOffset(first.len_utf8())).end;
        let (cluster, after) = rest.split_at(end.0);
        rest = after;
        Some(Edge {
            byte: ByteOffset(edge.byte.0 + cluster.len()),
            utf16: Utf16Offset(edge.utf16.0 + cluster.encode_utf16().count()),
        })
    })
}

/// Translation between the offsets of the text this shaping was made from and those of
/// its line. A placeholder stands for empty text, so every offset there is zero.
impl Shaped {
    pub(super) fn is_placeholder(&self) -> bool {
        matches!(self.drawn, Drawn::Placeholder)
    }

    /// The UTF-16 length of the text.
    pub(super) fn utf16_len(&self) -> usize {
        match &self.drawn {
            Drawn::Placeholder => 0,
            Drawn::Text => self.line.text.encode_utf16().count(),
            Drawn::Bullets(bullets) => bullets.end().utf16.0,
        }
    }

    /// Where a caret before text byte `offset` stands on the line.
    pub(super) fn line_offset(&self, offset: ByteOffset) -> LineOffset {
        match &self.drawn {
            Drawn::Placeholder => LineOffset(0),
            Drawn::Text => LineOffset(offset.0),
            Drawn::Bullets(bullets) => bullets.boundary(&offset, |edge| edge.byte),
        }
    }

    /// The part of the line that shows the text bytes `range`, which is ordered.
    pub(super) fn line_range(&self, range: Range<ByteOffset>) -> Range<LineOffset> {
        match &self.drawn {
            Drawn::Placeholder => LineOffset(0)..LineOffset(0),
            Drawn::Text => LineOffset(range.start.0)..LineOffset(range.end.0),
            Drawn::Bullets(bullets) => bullets.range(&range, |edge| edge.byte),
        }
    }

    /// The part of the line that shows UTF-16 `range` of the text, its ends in either
    /// order.
    pub(super) fn line_range_of_utf16(&self, range: Range<Utf16Offset>) -> Range<LineOffset> {
        match &self.drawn {
            Drawn::Placeholder => LineOffset(0)..LineOffset(0),
            Drawn::Text => {
                let bytes = editing::utf16_range_to_utf8(&self.line.text, range);
                LineOffset(bytes.start.0)..LineOffset(bytes.end.0)
            }
            Drawn::Bullets(bullets) => {
                let ordered = range.start.min(range.end)..range.start.max(range.end);
                bullets.range(&ordered, |edge| edge.utf16)
            }
        }
    }

    /// The text byte at `offset`, a grapheme boundary of the line.
    pub(super) fn byte_at(&self, offset: LineOffset) -> ByteOffset {
        match &self.drawn {
            Drawn::Placeholder => ByteOffset(0),
            Drawn::Text => ByteOffset(offset.0),
            Drawn::Bullets(bullets) => bullets.edge_at(offset).byte,
        }
    }

    /// [`Shaped::byte_at`] in UTF-16.
    pub(super) fn utf16_at(&self, offset: LineOffset) -> Utf16Offset {
        match &self.drawn {
            Drawn::Placeholder => Utf16Offset(0),
            Drawn::Text => editing::utf8_to_utf16(&self.line.text, ByteOffset(offset.0)),
            Drawn::Bullets(bullets) => bullets.edge_at(offset).utf16,
        }
    }
}
