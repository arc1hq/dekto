//! Delta history: bounded records plus one bounded composition baseline.
use std::{collections::VecDeque, fmt, ops::Range, sync::Arc};

use super::{
    Affixes, EditEffect, EditError, EditState, MAX_TEXT_BYTES, Selection, TextChange, check_length,
};

/// Includes a reserved one-field composition baseline in addition to delta payloads.
pub(super) const MAX_HISTORY_BYTES: usize = 2 * MAX_TEXT_BYTES;
pub(super) const MAX_HISTORY_ENTRIES: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Origin {
    #[default]
    Typing,
    Backward,
    Forward,
    Separate,
    Replay,
}

/// `Debug` shows the byte lengths of what was removed and inserted only (PWD-1).
#[derive(Clone, PartialEq, Eq)]
struct Entry {
    start: usize,
    removed: String,
    inserted: String,
    before: Selection,
    after: Selection,
    origin: Origin,
}

impl fmt::Debug for Entry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            start,
            removed,
            inserted,
            before,
            after,
            origin,
        } = self;
        formatter
            .debug_struct("Entry")
            .field("start", start)
            .field("removed_bytes", &removed.len())
            .field("inserted_bytes", &inserted.len())
            .field("before", before)
            .field("after", after)
            .field("origin", origin)
            .finish()
    }
}

struct ReplacementRanges {
    removed: Range<usize>,
    inserted: Range<usize>,
}

impl Entry {
    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }

    /// The entry for `before` becoming `after`, where `known` are affixes the change is
    /// known to have left untouched ([`Affixes::NONE`] when nothing is known).
    // Prefix/suffix are scalar boundaries computed from these exact strings.
    fn between(
        before: &str,
        after: &str,
        known: Affixes,
        selection: Selection,
        resulting: Selection,
        origin: Origin,
    ) -> Self {
        // Prefer the native caret transaction to a textual diff: repeated characters
        // otherwise move the apparent insertion to EOF and break adjacent typing.
        let caret = selection.head.0;
        let native_range = match origin {
            Origin::Typing if after.len() >= before.len() => Some(ReplacementRanges {
                removed: caret..caret,
                inserted: caret..resulting.head.0,
            }),
            Origin::Backward if before.len() >= after.len() => Some(ReplacementRanges {
                removed: resulting.head.0..caret,
                inserted: resulting.head.0..resulting.head.0,
            }),
            Origin::Forward if before.len() >= after.len() => Some(ReplacementRanges {
                removed: caret..caret + before.len() - after.len(),
                inserted: caret..caret,
            }),
            _ => None,
        };
        if selection.anchor == selection.head
            && let Some(ReplacementRanges { removed, inserted }) = native_range
            && before.get(..removed.start) == after.get(..inserted.start)
            && before.get(removed.end..) == after.get(inserted.end..)
            && let (Some(old), Some(new)) = (before.get(removed.clone()), after.get(inserted))
        {
            return Self {
                start: removed.start,
                removed: old.to_owned(),
                inserted: new.to_owned(),
                before: selection,
                after: resulting,
                origin,
            };
        }
        let Affixes { prefix, suffix } = known.widen(before, after);
        Self {
            start: prefix,
            removed: before[prefix..before.len() - suffix].to_owned(),
            inserted: after[prefix..after.len() - suffix].to_owned(),
            before: selection,
            after: resulting,
            origin,
        }
    }
}

/// `Debug` shows the text's byte length only (PWD-1).
#[derive(Clone, PartialEq, Eq)]
struct Baseline {
    text: String,
    selection: Selection,
}

impl fmt::Debug for Baseline {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { text, selection } = self;
        formatter
            .debug_struct("Baseline")
            .field("text_bytes", &text.len())
            .field("selection", selection)
            .finish()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct History {
    undo: VecDeque<Arc<Entry>>,
    redo: VecDeque<Arc<Entry>>,
    baseline: Option<Arc<Baseline>>,
    open: bool,
}

impl History {
    pub(super) fn close(&mut self) {
        self.open = false;
    }

    /// Records `before` becoming `after`; `unchanged` bounds what the change left
    /// untouched (ignored when the texts are equal).
    #[expect(
        clippy::too_many_arguments,
        reason = "both ends of one validated transaction are needed"
    )]
    pub(super) fn record(
        &mut self,
        before: &str,
        after: &str,
        unchanged: Affixes,
        selection: Selection,
        resulting: Selection,
        was_marked: bool,
        marked: bool,
        origin: Origin,
    ) {
        if origin == Origin::Replay {
            return;
        }
        if marked && !was_marked {
            self.close();
            self.baseline = Some(Arc::new(Baseline {
                text: before.to_owned(),
                selection,
            }));
        }
        if before != after {
            self.redo.clear();
        }
        if marked {
            return;
        }
        if let Some(baseline) = self.baseline.take() {
            if baseline.text != after {
                self.push(Entry::between(
                    &baseline.text,
                    after,
                    Affixes::NONE,
                    baseline.selection,
                    resulting,
                    Origin::Separate,
                ));
            }
            self.close();
        } else if before != after {
            let origin = if selection.anchor == selection.head {
                origin
            } else {
                Origin::Separate
            };
            self.push(Entry::between(
                before, after, unchanged, selection, resulting, origin,
            ));
        } else if selection != resulting || was_marked || origin == Origin::Separate {
            self.close();
        }
    }

    fn push(&mut self, mut entry: Entry) {
        // Each typed line is its own undo unit. Only the new piece is checked, so a long
        // typing group is never rescanned; an earlier LF already closed the group.
        let ends_line = entry.origin == Origin::Typing && entry.inserted.contains('\n');
        if self.open
            && let Some(previous) = self.undo.back()
            && previous.origin == entry.origin
            && previous.after == entry.before
        {
            let mut merged = (**previous).clone();
            let compatible = match entry.origin {
                Origin::Typing
                    if previous.removed.is_empty()
                        && entry.removed.is_empty()
                        && previous.start + previous.inserted.len() == entry.start =>
                {
                    merged.inserted.push_str(&entry.inserted);
                    true
                }
                Origin::Backward
                    if previous.inserted.is_empty()
                        && entry.inserted.is_empty()
                        && entry.start + entry.removed.len() == previous.start =>
                {
                    entry.removed.push_str(&previous.removed);
                    merged.removed.clone_from(&entry.removed);
                    merged.start = entry.start;
                    true
                }
                Origin::Forward
                    if previous.inserted.is_empty()
                        && entry.inserted.is_empty()
                        && previous.start == entry.start =>
                {
                    merged.removed.push_str(&entry.removed);
                    true
                }
                _ => false,
            };
            if compatible {
                merged.after = entry.after;
                entry = merged;
                self.undo.pop_back();
            }
        }
        self.open = entry.origin != Origin::Separate && !ends_line;
        self.undo.push_back(Arc::new(entry));
        debug_assert!(
            self.redo.is_empty(),
            "new edits clear redo before recording"
        );
        while self.undo.len() > MAX_HISTORY_ENTRIES
            || self.undo.iter().map(|entry| entry.bytes()).sum::<usize>()
                > MAX_HISTORY_BYTES - MAX_TEXT_BYTES
        {
            self.undo.pop_front();
        }
        if self.undo.is_empty() {
            self.close();
        }
    }
}

impl EditState {
    pub(super) fn replay(&mut self, redo: bool, max_bytes: usize) -> Result<EditEffect, EditError> {
        // AppKit has first refusal. A forwarded undo cancels the current preedit.
        if self.marked.is_some() {
            return self.cancel_composition(max_bytes);
        }
        let stack = if redo {
            &self.history.redo
        } else {
            &self.history.undo
        };
        let Some(entry) = stack.back().cloned() else {
            return Ok(EditEffect::Unchanged);
        };
        let removed = if redo {
            &entry.removed
        } else {
            &entry.inserted
        };
        let inserted = if redo {
            &entry.inserted
        } else {
            &entry.removed
        };
        let selection = if redo { entry.after } else { entry.before };
        // Only this private history constructs entries; the live text is their exact
        // after/before side until replay, a new edit or a JS barrier changes the stack.
        debug_assert_eq!(
            self.text.get(entry.start..entry.start + removed.len()),
            Some(removed.as_str())
        );
        let resulting_length = self.text.len() - removed.len() + inserted.len();
        if resulting_length > MAX_TEXT_BYTES {
            return Err(EditError::TextTooLong);
        }
        if resulting_length > max_bytes {
            return Err(EditError::TreeTextBudget);
        }
        let utf16_len =
            self.utf16_len - removed.encode_utf16().count() + inserted.encode_utf16().count();
        if !inserted.is_empty() {
            check_length(resulting_length, utf16_len, self.max_length_utf16)?;
        }
        let mut candidate = self.text.clone();
        candidate.replace_range(entry.start..entry.start + removed.len(), inserted);
        let change = TextChange {
            text: candidate,
            unchanged: Affixes {
                prefix: entry.start,
                suffix: self.text.len() - entry.start - removed.len(),
            },
            utf16_len,
        };
        let origin = self.origin;
        self.origin = Origin::Replay;
        let result = self.publish(Some(change), selection, None);
        self.origin = origin;
        let effect = result?;
        if redo {
            self.history.redo.pop_back();
            self.history.undo.push_back(entry);
        } else {
            self.history.undo.pop_back();
            self.history.redo.push_back(entry);
        }
        self.history.close();
        Ok(effect)
    }

    pub(super) fn cancel_composition(&mut self, max_bytes: usize) -> Result<EditEffect, EditError> {
        let Some(baseline) = self.history.baseline.clone() else {
            return Ok(EditEffect::Unchanged);
        };
        if baseline.text.len() > max_bytes {
            return Err(EditError::TreeTextBudget);
        }
        // Cancellation restores the already admitted baseline, even after a lowered limit.
        // It is rare and already copies the baseline, so an exact diff and a full UTF-16
        // count cost no more than that copy.
        let change = TextChange {
            text: baseline.text.clone(),
            unchanged: Affixes::between(&self.text, &baseline.text),
            utf16_len: baseline.text.encode_utf16().count(),
        };
        let origin = self.origin;
        self.origin = Origin::Replay;
        let result = self.publish(Some(change), baseline.selection, None);
        self.origin = origin;
        let effect = result?;
        self.history.baseline = None;
        self.history.close();
        Ok(effect)
    }
}
