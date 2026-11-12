//! Chunked multiline layout. Row ranges exclude LF; LF belongs to the preceding row.
use std::{collections::VecDeque, ops::Range};

use super::input::CARET_WIDTH;

use gpui::{IndentAdjustment, LineFragment, LineWrapper, Pixels, px};
use thiserror::Error;

const CHUNK_BYTES: usize = 16 * 1024;
const CHUNK_PARAGRAPHS: usize = 256;
const CACHE_CHUNKS: usize = 64;
const WINDOW_BYTES: usize = 64 * 1024;

/// A UTF-8 offset in the whole input, validated by lookup/edit methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ByteOffset(pub usize);

/// A UTF-16 offset in the whole input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "UTF-16 geometry belongs to MTI-7")
)]
pub(super) struct Utf16Offset(pub usize);

/// A zero-based visual row in the whole input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowIndex(pub usize);

/// Chooses which side of a soft boundary owns the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Affinity {
    Upstream,
    Downstream,
}

/// A row's UTF-8 range, excluding its paragraph separator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub start: ByteOffset,
    pub end: ByteOffset,
}

/// Invalid input leaves the index unchanged.
#[derive(Debug, Error, PartialEq, Eq)]
pub(super) enum LineError {
    #[error("input exceeds the native text byte limit")]
    TooLong,
    #[error("invalid UTF-8/UTF-16 offset or damage range")]
    Offset,
    #[error("damage length does not match the new text")]
    Damage,
    #[error("wrap width must be finite and positive")]
    Width,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Totals {
    bytes: usize,
    utf16: usize,
    rows: usize,
}

#[derive(Debug)]
struct Chunk {
    text: String,
    paragraphs: usize,
    totals: Totals,
    prefix: Totals,
}

#[derive(Debug)]
struct Cached {
    chunk: usize,
    rows: Vec<Row>,
}

/// Chunk indices come from checked offsets or traversal of this nonempty storage.
#[derive(Debug, Default)]
struct Chunks {
    parts: Vec<Chunk>,
}

impl std::ops::Deref for Chunks {
    type Target = [Chunk];

    fn deref(&self) -> &Self::Target {
        &self.parts
    }
}

impl<'a> IntoIterator for &'a Chunks {
    type Item = &'a Chunk;
    type IntoIter = std::slice::Iter<'a, Chunk>;

    fn into_iter(self) -> Self::IntoIter {
        self.parts.iter()
    }
}

impl Chunks {
    // Indices originate from checked lookups or bounded traversal of the chunk storage.
    #[allow(clippy::indexing_slicing)]
    fn at(&self, position: usize) -> &Chunk {
        debug_assert!(position < self.parts.len());
        &self.parts[position]
    }

    fn push(&mut self, chunk: Chunk) {
        self.parts.push(chunk);
    }

    fn replace(&mut self, first: usize, last: usize, replacement: Vec<Chunk>) {
        debug_assert!(first <= last && last < self.parts.len() && !replacement.is_empty());
        self.parts.splice(first..=last, replacement);
    }

    fn merge(&mut self, position: usize) -> bool {
        debug_assert!(position + 1 < self.parts.len());
        let left = self.at(position);
        let right = self.at(position + 1);
        if left.text.len() + right.text.len() > CHUNK_BYTES
            || left.paragraphs + right.paragraphs > CHUNK_PARAGRAPHS
        {
            return false;
        }
        let right = self.parts.remove(position + 1);
        // The left position survives removal of its successor.
        #[allow(clippy::indexing_slicing)]
        let left = &mut self.parts[position];
        left.text.push_str(&right.text);
        left.paragraphs += right.paragraphs;
        left.totals = add(left.totals, right.totals);
        true
    }

    // `from` is the first replaced chunk; preceding prefixes already match their parts.
    #[allow(clippy::indexing_slicing)]
    fn prefixes(&mut self, from: usize) -> Totals {
        debug_assert!(!self.parts.is_empty() && from < self.parts.len());
        let mut prefix = if from == 0 {
            Totals::default()
        } else {
            let previous = self.at(from - 1);
            add(previous.prefix, previous.totals)
        };
        for chunk in &mut self.parts[from..] {
            chunk.prefix = prefix;
            prefix = add(prefix, chunk.totals);
        }
        debug_assert!({
            let mut expected = Totals::default();
            self.parts.iter().all(|chunk| {
                let matches = chunk.prefix == expected;
                expected = add(expected, chunk.totals);
                matches
            }) && expected == prefix
        });
        prefix
    }
}

/// Rows and text are borrowed only while their checked UTF-8 ranges remain valid.
struct Text<'a>(&'a str);

impl<'a> Text<'a> {
    // Damage validation and wrapper boundaries establish ordered scalar-aligned ranges.
    #[allow(clippy::indexing_slicing)]
    fn range(&self, range: impl std::slice::SliceIndex<str, Output = str> + Clone) -> &'a str {
        debug_assert!(self.0.get(range.clone()).is_some());
        &self.0[range]
    }
}

/// A view of ordered row ranges produced by the wrapper, never external row indices.
struct Rows<'a>(&'a [Row]);

impl<'a> Rows<'a> {
    // Row positions follow checked global lookups or bounded partition-point searches.
    #[allow(clippy::indexing_slicing)]
    fn at(&self, position: usize) -> Row {
        debug_assert!(position < self.0.len());
        self.0[position]
    }

    // Both endpoints come from partition points in this same ordered row storage.
    #[allow(clippy::indexing_slicing)]
    fn range(&self, range: Range<usize>) -> &'a [Row] {
        debug_assert!(range.start <= range.end && range.end <= self.0.len());
        &self.0[range]
    }
}

/// The front entry exists after a cache hit is promoted or a miss is inserted.
#[derive(Debug, Default)]
struct RowCache {
    entries: VecDeque<Cached>,
}

impl RowCache {
    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }

    fn replace(&mut self, first: usize, last: usize, added: usize) {
        let removed = last - first + 1;
        self.entries.retain_mut(|entry| {
            if entry.chunk < first {
                true
            } else if entry.chunk > last {
                entry.chunk = entry.chunk - removed + added;
                true
            } else {
                false
            }
        });
    }

    fn merge(&mut self, position: usize) {
        self.entries.retain_mut(|entry| {
            if entry.chunk == position || entry.chunk == position + 1 {
                false
            } else {
                if entry.chunk > position + 1 {
                    entry.chunk -= 1;
                }
                true
            }
        });
    }

    fn remember(&mut self, chunk: usize, rows: Vec<Row>) {
        if let Some(position) = self.entries.iter().position(|entry| entry.chunk == chunk) {
            self.entries.remove(position);
        }
        self.entries.push_front(Cached { chunk, rows });
        self.entries.truncate(CACHE_CHUNKS);
    }

    fn materialize(
        &mut self,
        chunk: usize,
        chunks: &Chunks,
        width: Pixels,
        work: &mut Work,
        wrapper: &mut LineWrapper,
    ) -> &[Row] {
        if let Some(position) = self.entries.iter().position(|entry| entry.chunk == chunk) {
            let entry = self
                .entries
                .remove(position)
                .unwrap_or_else(|| unreachable!("cache position exists"));
            self.entries.push_front(entry);
        } else {
            let rows = wrap_chunk(chunks.at(chunk), width, work, wrapper);
            self.remember(chunk, rows);
        }
        debug_assert!(!self.entries.is_empty());
        // Both paths populate the front entry before returning its row storage.
        #[allow(clippy::indexing_slicing)]
        {
            &self.entries[0].rows
        }
    }
}

/// Deterministic work counters; cache rematerialization counts as wrapping too.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Work {
    pub chunks_built: usize,
    pub paragraphs_wrapped: usize,
    pub rows_wrapped: usize,
    pub window_bytes: usize,
    pub bytes_copied: usize,
}

/// Owns chunk text, exact cumulative totals and at most 64 chunks of row detail.
/// Recreate on font/size/content-width changes; edits retain the current wrap policy.
#[derive(Debug)]
pub(super) struct InputLines {
    chunks: Chunks,
    cache: RowCache,
    totals: Totals,
    width: Pixels,
    work: Work,
}

impl InputLines {
    /// Builds exact totals using GPUI character widths. `content_width` includes caret space.
    pub fn new(
        text: &str,
        content_width: Pixels,
        wrapper: &mut LineWrapper,
    ) -> Result<Self, LineError> {
        if text.len() > tansy_core::MAX_TEXT_BYTES {
            return Err(LineError::TooLong);
        }
        let width = content_width - px(CARET_WIDTH);
        if !f32::from(width).is_finite() || width <= px(0.) {
            return Err(LineError::Width);
        }
        let mut index = Self {
            chunks: Chunks::default(),
            cache: RowCache::default(),
            totals: Totals::default(),
            width,
            work: Work::default(),
        };
        let chunks = Self::partition(text, true);
        for mut chunk in chunks {
            let rows = wrap_chunk(&chunk, index.width, &mut index.work, wrapper);
            chunk.totals.rows = rows.len();
            let position = index.chunks.len();
            index.chunks.push(chunk);
            index.remember(position, rows);
        }
        index.prefixes(0);
        Ok(index)
    }

    /// Reassembles text only for a cold width/font rebuild, never for a native edit.
    pub fn text(&self) -> String {
        let mut text = String::with_capacity(self.totals.bytes);
        for chunk in &self.chunks {
            text.push_str(&chunk.text);
        }
        text
    }

    /// Byte length of the retained text.
    pub fn bytes(&self) -> usize {
        self.totals.bytes
    }

    /// Exact paragraph count, including a trailing empty paragraph.
    pub fn paragraphs(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.paragraphs).sum()
    }

    /// Number of visual rows, including the empty row after a trailing LF.
    pub fn rows(&self) -> usize {
        self.totals.rows
    }

    /// Returns counters and starts a fresh measurement interval.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used by tests; platform geometry integration follows in MTI-7"
        )
    )]
    pub fn take_work(&mut self) -> Work {
        std::mem::take(&mut self.work)
    }

    fn partition(text: &str, final_chunk: bool) -> Vec<Chunk> {
        let mut chunks = Vec::new();
        let mut current = String::new();
        let mut paragraph_count = 0;
        for paragraph in paragraphs(text, final_chunk) {
            if paragraph_count > 0
                && (paragraph_count == CHUNK_PARAGRAPHS
                    || current.len() + paragraph.len() > CHUNK_BYTES)
            {
                chunks.push(Self::chunk(std::mem::take(&mut current), paragraph_count));
                paragraph_count = 0;
            }
            current.push_str(paragraph);
            paragraph_count += 1;
        }
        if paragraph_count > 0 {
            chunks.push(Self::chunk(current, paragraph_count));
        }
        chunks
    }

    fn chunk(text: String, paragraphs: usize) -> Chunk {
        let totals = Totals {
            bytes: text.len(),
            utf16: text.encode_utf16().count(),
            rows: 0,
        };
        Chunk {
            text,
            paragraphs,
            totals,
            prefix: Totals::default(),
        }
    }

    fn prefixes(&mut self, from: usize) {
        self.totals = self.chunks.prefixes(from);
    }

    fn remember(&mut self, chunk: usize, rows: Vec<Row>) {
        self.cache.remember(chunk, rows);
    }

    fn materialize(&mut self, chunk: usize, wrapper: &mut LineWrapper) -> &[Row] {
        self.cache
            .materialize(chunk, &self.chunks, self.width, &mut self.work, wrapper)
    }

    /// Applies damage in OLD coordinates to the supplied new whole text. The caller
    /// guarantees unchanged prefix/suffix; invalid lengths/boundaries are rejected atomically.
    /// Core's conservative merged damage may cover several paragraphs or the whole input.
    pub fn edit(
        &mut self,
        text: &str,
        changed: Range<ByteOffset>,
        inserted: usize,
        wrapper: &mut LineWrapper,
    ) -> Result<(), LineError> {
        if text.len() > tansy_core::MAX_TEXT_BYTES {
            return Err(LineError::TooLong);
        }
        let range = changed.start.0..changed.end.0;
        if range.start > range.end || range.end > self.totals.bytes {
            return Err(LineError::Offset);
        }
        if (self.totals.bytes - range.len()).checked_add(inserted) != Some(text.len()) {
            return Err(LineError::Damage);
        }
        let first = self.byte_chunk(range.start);
        let last = self.byte_chunk(range.end);
        let first_chunk = self.chunks.at(first);
        let last_chunk = self.chunks.at(last);
        let base = first_chunk.prefix.bytes;
        let old_end = last_chunk.prefix.bytes + last_chunk.totals.bytes;
        let new_end = old_end - range.len() + inserted;
        if !text.is_char_boundary(range.start)
            || !text.is_char_boundary(range.start + inserted)
            || !first_chunk.text.is_char_boundary(range.start - base)
            || !last_chunk
                .text
                .is_char_boundary(range.end - last_chunk.prefix.bytes)
        {
            return Err(LineError::Offset);
        }
        let (old_text, old_rows) = self.copy_chunks(first..=last, wrapper);
        let new_text = text.get(base..new_end).ok_or(LineError::Offset)?;
        let old_paragraph_start = Text(&old_text)
            .range(..range.start - base)
            .rfind('\n')
            .map_or(0, |position| position + 1);
        let old_paragraph_end = Text(&old_text)
            .range(range.end - base..)
            .find('\n')
            .map_or(old_text.len(), |position| range.end - base + position);
        let final_chunk = last + 1 == self.chunks.len();
        let mut rows = Vec::new();
        let mut offset = 0;
        for paragraph in paragraphs(new_text, final_chunk) {
            let body = paragraph.strip_suffix('\n').unwrap_or(paragraph);
            let end = offset + paragraph.len();
            let old_offset = if end <= range.start - base {
                Some(offset)
            } else if offset >= range.start - base + inserted {
                Some(offset + range.len() - inserted)
            } else {
                None
            };
            let old_offset = old_offset.filter(|&old_offset| {
                (old_offset == 0 || old_text.as_bytes().get(old_offset - 1) == Some(&b'\n'))
                    && old_text.get(old_offset..old_offset + body.len()) == Some(body)
                    && (old_offset + body.len() == old_text.len()
                        || old_text.as_bytes().get(old_offset + body.len()) == Some(&b'\n'))
            });
            if let Some(old_offset) = old_offset {
                let begin = old_rows.partition_point(|row| row.start.0 < old_offset);
                let finish = old_rows.partition_point(|row| row.start.0 <= old_offset + body.len());
                rows.extend(Rows(&old_rows).range(begin..finish).iter().map(|row| Row {
                    start: ByteOffset(row.start.0 - old_offset + offset),
                    end: ByteOffset(row.end.0 - old_offset + offset),
                }));
            } else {
                let local_rows = if offset == old_paragraph_start
                    && end - usize::from(paragraph.ends_with('\n'))
                        == old_paragraph_end - range.len() + inserted
                    && !Text(&old_text)
                        .range(range.start - base..range.end - base)
                        .contains('\n')
                {
                    let begin = old_rows.partition_point(|row| row.start.0 < old_paragraph_start);
                    let finish = old_rows.partition_point(|row| row.start.0 <= old_paragraph_end);
                    let previous: Vec<_> = Rows(&old_rows)
                        .range(begin..finish)
                        .iter()
                        .map(|row| Row {
                            start: ByteOffset(row.start.0 - offset),
                            end: ByteOffset(row.end.0 - offset),
                        })
                        .collect();
                    self.rewrap(
                        body,
                        Text(&old_text).range(old_paragraph_start..old_paragraph_end),
                        &previous,
                        range.start - base - offset..range.end - base - offset,
                        inserted,
                        wrapper,
                    )
                } else {
                    wrap(body, self.width, &mut self.work, wrapper)
                };
                rows.extend(local_rows.into_iter().map(|row| shift(row, offset)));
            }
            offset = end;
        }
        self.install(new_text, final_chunk, first, last, &rows);
        Ok(())
    }

    fn copy_chunks(
        &mut self,
        chunks: std::ops::RangeInclusive<usize>,
        wrapper: &mut LineWrapper,
    ) -> (String, Vec<Row>) {
        let mut text = String::new();
        let mut rows = Vec::new();
        for chunk in chunks {
            let offset = text.len();
            rows.extend(
                self.materialize(chunk, wrapper)
                    .iter()
                    .copied()
                    .map(|row| shift(row, offset)),
            );
            self.work.bytes_copied += self.chunks.at(chunk).text.len();
            text.push_str(&self.chunks.at(chunk).text);
        }
        (text, rows)
    }

    fn install(
        &mut self,
        new_text: &str,
        final_chunk: bool,
        first: usize,
        last: usize,
        rows: &[Row],
    ) {
        self.work.bytes_copied += new_text.len();
        let mut replacement = Self::partition(new_text, final_chunk);
        let mut offset = 0;
        let mut cached = Vec::new();
        let mut row_offset = 0;
        let replacement_count = replacement.len();
        for (position, chunk) in replacement.iter_mut().enumerate() {
            let row_end = if position + 1 == replacement_count {
                rows.len()
            } else {
                rows.partition_point(|row| row.start.0 < offset + chunk.text.len())
            };
            let detail: Vec<_> = Rows(rows)
                .range(row_offset..row_end)
                .iter()
                .map(|row| Row {
                    start: ByteOffset(row.start.0 - offset),
                    end: ByteOffset(row.end.0 - offset),
                })
                .collect();
            chunk.totals.rows = detail.len();
            cached.push(detail);
            row_offset = row_end;
            offset += chunk.text.len();
        }
        let added = replacement.len();
        self.cache.replace(first, last, added);
        self.work.chunks_built += added;
        self.chunks.replace(first, last, replacement);
        for (relative, detail) in cached.into_iter().enumerate() {
            self.remember(first + relative, detail);
        }
        // Keep edit-created fragments from accumulating across keystrokes. Only
        // replacement boundaries can newly admit a merge; untouched pairs were packed.
        self.coalesce(first.saturating_sub(1), first + added);
        self.prefixes(first.saturating_sub(1));
    }

    fn coalesce(&mut self, mut position: usize, mut through: usize) {
        while position + 1 < self.chunks.len() && position <= through {
            if !self.chunks.merge(position) {
                position += 1;
                continue;
            }
            self.cache.merge(position);
            through = through.saturating_sub(1);
        }
    }

    fn rewrap(
        &mut self,
        text: &str,
        old_text: &str,
        previous: &[Row],
        damage: Range<usize>,
        inserted: usize,
        wrapper: &mut LineWrapper,
    ) -> Vec<Row> {
        self.work.paragraphs_wrapped += 1;
        let first_row = previous
            .partition_point(|row| row.start.0 <= damage.start)
            .saturating_sub(1);
        let restart = Rows(previous).at(first_row.saturating_sub(1)).start.0;
        let mut rows: Vec<_> = previous
            .iter()
            .take_while(|row| row.start.0 < restart)
            .copied()
            .collect();
        let mut start = restart;
        // GPUI's candidate acceptance depends on having seen non-space text. Seed
        // that state with a zero-width fragment when restarting after such text.
        let mut seeded = Text(old_text)
            .range(..restart)
            .chars()
            .any(|character| character != ' ');
        let old_first_nonspace = old_text.find(|character| character != ' ');
        let new_first_nonspace = text.find(|character| character != ' ');
        let mut window_start = restart;
        let mut window_end = (restart + WINDOW_BYTES).min(text.len());
        loop {
            // End windows at an unchanged old grapheme/row boundary. This prevents
            // truncating a combining cluster or inventing a candidate at a cut.
            if window_end < text.len() {
                let old_target = window_end.saturating_sub(inserted) + damage.len();
                window_end = previous
                    .iter()
                    .find(|row| row.start.0 >= old_target && row.start.0 >= damage.end)
                    .map_or(text.len(), |row| row.start.0 - damage.len() + inserted);
            }
            let fragments = if seeded {
                vec![
                    LineFragment::element(px(0.), 0),
                    LineFragment::text(Text(text).range(window_start..window_end)),
                ]
            } else {
                vec![LineFragment::text(
                    Text(text).range(window_start..window_end),
                )]
            };
            self.work.window_bytes += window_end - window_start;
            let mut converged = None;
            for boundary in wrapper.wrap_line(&fragments, self.width, IndentAdjustment::NoIndent) {
                let boundary = window_start + boundary.ix;
                if boundary <= start {
                    continue;
                }
                self.work.rows_wrapped += 1;
                rows.push(Row {
                    start: ByteOffset(start),
                    end: ByteOffset(boundary),
                });
                start = boundary;
                if boundary > damage.start + inserted {
                    let old_boundary = boundary - inserted + damage.len();
                    if old_first_nonspace.is_some_and(|position| position < old_boundary)
                        == new_first_nonspace.is_some_and(|position| position < boundary)
                        && previous
                            .binary_search_by_key(&old_boundary, |row| row.start.0)
                            .is_ok()
                    {
                        converged = Some(old_boundary);
                        break;
                    }
                }
            }
            if let Some(old_boundary) = converged {
                rows.extend(
                    previous
                        .iter()
                        .filter(|row| row.start.0 >= old_boundary)
                        .map(|row| Row {
                            start: ByteOffset(row.start.0 - damage.len() + inserted),
                            end: ByteOffset(row.end.0 - damage.len() + inserted),
                        }),
                );
                return rows;
            }
            if window_end == text.len() {
                rows.push(Row {
                    start: ByteOffset(start),
                    end: ByteOffset(text.len()),
                });
                self.work.rows_wrapped += 1;
                return rows;
            }
            // Restart from the latest established row rather than recopying an ever
            // growing prefix. The next iteration uses that row's whitespace context.
            seeded |= Text(text)
                .range(window_start..start)
                .chars()
                .any(|character| character != ' ');
            window_start = start;
            window_end = (window_end + WINDOW_BYTES).min(text.len());
        }
    }

    fn byte_chunk(&self, byte: usize) -> usize {
        self.chunks
            .partition_point(|chunk| chunk.prefix.bytes <= byte)
            .saturating_sub(1)
    }

    /// Finds an exact row range for shaping/hit testing; out-of-range rows are rejected.
    pub fn row(&mut self, row: RowIndex, wrapper: &mut LineWrapper) -> Result<Row, LineError> {
        if row.0 >= self.totals.rows {
            return Err(LineError::Offset);
        }
        let chunk = self
            .chunks
            .partition_point(|chunk| chunk.prefix.rows <= row.0)
            .saturating_sub(1);
        let prefix = self.chunks.at(chunk).prefix;
        let detail = self.materialize(chunk, wrapper);
        Ok(shift(Rows(detail).at(row.0 - prefix.rows), prefix.bytes))
    }

    /// Resolves UTF-8 offsets with explicit affinity at soft boundaries.
    pub fn row_for_byte(
        &mut self,
        byte: ByteOffset,
        affinity: Affinity,
        wrapper: &mut LineWrapper,
    ) -> Result<RowIndex, LineError> {
        if byte.0 > self.totals.bytes {
            return Err(LineError::Offset);
        }
        let chunk = self.byte_chunk(byte.0);
        let local = byte.0 - self.chunks.at(chunk).prefix.bytes;
        if !self.chunks.at(chunk).text.is_char_boundary(local) {
            return Err(LineError::Offset);
        }
        let prefix = self.chunks.at(chunk).prefix.rows;
        let rows = self.materialize(chunk, wrapper);
        let mut row = rows
            .partition_point(|row| row.start.0 <= local)
            .saturating_sub(1);
        if affinity == Affinity::Upstream && row > 0 && Rows(rows).at(row - 1).end.0 == local {
            row -= 1;
        }
        Ok(RowIndex(prefix + row))
    }

    /// Converts a scalar boundary to UTF-16; never splits a surrogate pair.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used by tests; platform geometry integration follows in MTI-7"
        )
    )]
    pub fn utf16_for_byte(&self, byte: ByteOffset) -> Result<Utf16Offset, LineError> {
        if byte.0 > self.totals.bytes {
            return Err(LineError::Offset);
        }
        let chunk = self.chunks.at(self.byte_chunk(byte.0));
        let prefix = chunk
            .text
            .get(..byte.0 - chunk.prefix.bytes)
            .ok_or(LineError::Offset)?;
        Ok(Utf16Offset(
            chunk.prefix.utf16 + prefix.encode_utf16().count(),
        ))
    }

    /// Converts UTF-16 scalar boundaries to bytes, rejecting half-surrogate offsets.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "used by tests; platform geometry integration follows in MTI-7"
        )
    )]
    pub fn byte_for_utf16(&self, units: Utf16Offset) -> Result<ByteOffset, LineError> {
        if units.0 > self.totals.utf16 {
            return Err(LineError::Offset);
        }
        let chunk = self.chunks.at(self
            .chunks
            .partition_point(|chunk| chunk.prefix.utf16 <= units.0)
            .saturating_sub(1));
        let mut count = chunk.prefix.utf16;
        for (byte, character) in chunk.text.char_indices() {
            if count == units.0 {
                return Ok(ByteOffset(chunk.prefix.bytes + byte));
            }
            count += character.len_utf16();
            if count > units.0 {
                return Err(LineError::Offset);
            }
        }
        Ok(ByteOffset(chunk.prefix.bytes + chunk.text.len()))
    }
}

fn wrap_chunk(
    chunk: &Chunk,
    width: Pixels,
    work: &mut Work,
    wrapper: &mut LineWrapper,
) -> Vec<Row> {
    work.chunks_built += 1;
    let mut rows = Vec::new();
    let mut offset = 0;
    for paragraph in paragraphs(&chunk.text, true).take(chunk.paragraphs) {
        let text = paragraph.strip_suffix('\n').unwrap_or(paragraph);
        rows.extend(
            wrap(text, width, work, wrapper)
                .into_iter()
                .map(|row| shift(row, offset)),
        );
        offset += paragraph.len();
    }
    rows
}

fn wrap(text: &str, width: Pixels, work: &mut Work, wrapper: &mut LineWrapper) -> Vec<Row> {
    work.paragraphs_wrapped += 1;
    let mut start = 0;
    let mut rows = Vec::new();
    for boundary in wrapper.wrap_line(
        &[LineFragment::text(text)],
        width,
        IndentAdjustment::NoIndent,
    ) {
        rows.push(Row {
            start: ByteOffset(start),
            end: ByteOffset(boundary.ix),
        });
        start = boundary.ix;
    }
    rows.push(Row {
        start: ByteOffset(start),
        end: ByteOffset(text.len()),
    });
    work.rows_wrapped += rows.len();
    work.window_bytes += text.len();
    rows
}

fn add(left: Totals, right: Totals) -> Totals {
    Totals {
        bytes: left.bytes + right.bytes,
        utf16: left.utf16 + right.utf16,
        rows: left.rows + right.rows,
    }
}

fn shift(row: Row, offset: usize) -> Row {
    Row {
        start: ByteOffset(row.start.0 + offset),
        end: ByteOffset(row.end.0 + offset),
    }
}

fn paragraphs(text: &str, final_chunk: bool) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
        .chain((final_chunk && (text.is_empty() || text.ends_with('\n'))).then_some(""))
}

#[cfg(test)]
mod tests;
