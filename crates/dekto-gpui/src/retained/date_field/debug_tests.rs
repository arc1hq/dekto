//! Test-only accessors for date field state.

use super::{Buffer, DateRow, PerSegment};
use crate::retained::{
    Renderer,
    debug_tests::{ClippedDateRow, DateCursor, DateRowProbe},
};
use dekto_core::{DateSegment, NodeId, PendingDigits};
use gpui::{Bounds, Pixels};

impl DateRow {
    /// The row's text, origin and runs as (byte range, colour), for tests.
    pub(crate) fn probe(&self) -> DateRowProbe {
        let mut start = 0;
        let runs = self
            .runs()
            .iter()
            .map(|run| {
                let end = start + run.len as usize;
                let range = start..end;
                start = end;
                (range, run.color)
            })
            .collect();
        DateRowProbe {
            glyphs: self
                .glyphs()
                .map(|(_, glyph, origin)| (glyph.index, origin.x))
                .collect(),
            text: self.text.to_string(),
            origin: self.origin,
            line_height: self.line_height,
            runs,
        }
    }

    /// The row's probe with the clip a recording paints it under, for tests.
    pub(crate) fn probe_under(&self, clip: Bounds<Pixels>) -> ClippedDateRow {
        ClippedDateRow {
            row: self.probe(),
            clip,
        }
    }
}

impl Renderer {
    /// Moves date leaf `id`'s segment cursor and pending digit buffer. `pending` belongs
    /// to `segment` (or the pattern's first segment for `None`); an empty buffer paints
    /// the segment blank. Changes no value and no layout. False for a non-date node.
    /// DP-3's paint tests set the cursor directly; DP-4's keys and pointer own it.
    pub(crate) fn set_date_cursor(
        &mut self,
        id: NodeId,
        segment: Option<DateSegment>,
        pending: Option<PendingDigits>,
    ) -> bool {
        let Some(leaf) = self.date_fields.leaves.get_mut(&id) else {
            return false;
        };
        leaf.cursor = segment;
        leaf.pending = pending.map(|digits| Buffer {
            digits,
            revision: 0,
            armed: false,
        });
        true
    }

    /// Date leaf `id`'s segment rectangles from its latest recording, in window points.
    /// Presses hit-test against them.
    pub(crate) fn date_segments(&self, id: NodeId) -> Option<PerSegment<Bounds<Pixels>>> {
        self.date_fields.leaves.get(&id)?.segments
    }

    /// The focused date leaf's cursor and buffer, for tests.
    pub(crate) fn date_cursor(&self, id: NodeId) -> Option<DateCursor> {
        let leaf = self.date_fields.leaves.get(&id)?;
        Some(DateCursor {
            segment: leaf.cursor?,
            pending: leaf.pending.map(|buffer| buffer.digits),
        })
    }

    /// Date-field recordings since this renderer began.
    pub(crate) fn date_records(&self) -> usize {
        self.date_fields.records
    }

    /// Date leaves with renderer state.
    pub(crate) fn date_leaves(&self) -> usize {
        self.date_fields.leaves.len()
    }

    /// The renderer's locale revision: distinct locales adopted.
    pub(crate) fn date_locale_revision(&self) -> u64 {
        self.date_fields.format.revision
    }

    /// Long-date accessibility values formatted since this renderer began.
    pub(crate) fn date_spoken_formats(&self) -> usize {
        self.date_fields.spoken_formats.get()
    }
}
