//! `at_end_change` (CTL-1): tells JS when a View leaves the end of its one scroll axis and
//! when it is back there, for a "Jump to latest" button.
//!
//! The answer is judged once per drawn frame, after everything that moves a View in it, and
//! posted only if it differs from the last one. JS takes a new View to be at its end, so a
//! first answer that says the same is not posted. Nothing waits for JS: a newer answer
//! replaces an undelivered one on the `at_end` channel.
//!
//! Each window knows which of its Views ask. What JS was told belongs to the session, so it
//! stays true of a View that moves to another window.
use super::scroll::ScrollState;
use super::scroll_motion::Shown;
use super::{Renderer, live, props};
use dekto_core::{ChangeSet, Event, EventKind, NodeId, NodeMap, Tree};

/// The last answer JS was given about one View.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    AtEnd(bool),
    /// It may have been dropped before JS read it, so either answer is news.
    Lost,
}

/// What JS was told about the Views of a session that declare `at_end_change`. One that is
/// not here has had no answer, and JS takes it to be at its end.
#[derive(Debug, Default)]
pub(crate) struct ToldEnds {
    pub(crate) views: NodeMap<Told>,
}

impl ToldEnds {
    /// Takes in a commit's `changes`, those of every window, which `tree` just returned:
    /// the answers of Views that are destroyed or gave the interest up are forgotten, and
    /// those on a retired channel may never have arrived.
    pub(crate) fn commit(&mut self, tree: &Tree, changes: &ChangeSet) {
        if self.views.is_empty() {
            return;
        }
        for id in &changes.destroyed {
            self.views.remove(id);
        }
        for id in &changes.retired_channels {
            if let Some(told) = self.views.get_mut(id) {
                *told = Told::Lost;
            }
        }
        for change in &changes.live {
            if change.scroll
                && self.views.contains_key(&change.id)
                && !props(live(tree, change.id)).is_some_and(|props| props.at_end_change)
            {
                self.views.remove(&change.id);
            }
        }
    }

    fn lacks(&self, id: NodeId, at_end: bool) -> bool {
        match self.views.get(&id) {
            None => !at_end,
            Some(Told::AtEnd(told)) => *told != at_end,
            Some(Told::Lost) => true,
        }
    }
}

impl Renderer {
    /// Queues an `at_end_change` event for each View that shows and whose answer JS lacks,
    /// and records it in `told`. Call it once per drawn frame, when its last layout is
    /// done. O(scroll containers) while any View declares the interest, plus the ancestors
    /// of those it posts for.
    pub(super) fn post_at_end_changes(&mut self, tree: &Tree, told: &mut ToldEnds) {
        if self.animation.end_watchers.is_empty() {
            return;
        }
        let mut shown = Shown::default();
        let mut news: Vec<(NodeId, bool)> = self
            .scrollers
            .iter()
            .filter_map(|&slot| {
                let state = self.nodes.get(slot);
                if !self.animation.end_watchers.contains(&state.id) {
                    return None;
                }
                let at_end = state
                    .scroll
                    .as_deref()
                    .and_then(ScrollState::main)?
                    .at_end();
                // The extent of a View that does not show is an old layout's.
                (told.lacks(state.id, at_end) && self.shown_below(tree, state.id, &mut shown))
                    .then_some((state.id, at_end))
            })
            .collect();
        // The containers have no order of their own.
        news.sort_unstable_by_key(|&(id, _)| id);
        for (id, at_end) in news {
            told.views.insert(id, Told::AtEnd(at_end));
            self.focus.post(Event {
                node: id,
                kind: EventKind::AtEndChange { at_end },
            });
        }
    }
}
