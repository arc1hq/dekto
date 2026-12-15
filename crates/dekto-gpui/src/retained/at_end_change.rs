//! `at_end_change` (CTL-1): tells JS when a View leaves the end of its one scroll axis and
//! when it is back there, for a "Jump to latest" button.
//!
//! The answer is judged once per drawn frame, after everything that moves a View in it, and
//! posted only if it differs from the last one. JS takes a new View to be at its end, so a
//! first answer that says the same is not posted. Nothing waits for JS: a newer answer
//! replaces an undelivered one on the `at_end` channel.
use super::Renderer;
use super::scroll::ScrollState;
use super::scroll_motion::Shown;
use super::stick_to_end::Origin;
use dekto_core::{Event, EventKind, NodeId, NodeMap, Tree};

/// What JS was told about one View.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Told {
    /// Nothing yet, so JS takes it to be at its end.
    Nothing,
    AtEnd(bool),
    /// An answer that may have been dropped before JS read it, so either one is news.
    Lost,
}

impl Told {
    fn lacks(self, at_end: bool) -> bool {
        match self {
            Self::Nothing => !at_end,
            Self::AtEnd(told) => told != at_end,
            Self::Lost => true,
        }
    }
}

/// The Views of one window that declare `at_end_change`. One that does not scroll exactly
/// one axis is kept too: what JS was told still stands when it scrolls again.
#[derive(Debug, Default)]
pub(super) struct AtEnds {
    pub(super) views: NodeMap<Told>,
}

impl AtEnds {
    /// Records whether View `id` `declares` the interest.
    pub(super) fn declare(&mut self, id: NodeId, declares: bool, origin: Origin) {
        if !declares {
            self.remove(id);
            return;
        }
        match origin {
            Origin::Created => drop(self.views.insert(id, Told::Nothing)),
            // Only the window that held it knows what JS was told.
            Origin::Adopted => drop(self.views.insert(id, Told::Lost)),
            Origin::Changed => {
                self.views.entry(id).or_insert(Told::Nothing);
            }
        }
    }

    /// Forgets `id`, which is destroyed, in another window or not interested any more.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.views.is_empty() {
            self.views.remove(&id);
        }
    }

    /// The pending latest values of `nodes` are void, so an answer that one of them was
    /// given may never arrive. `nodes` may name destroyed nodes and other windows' nodes.
    pub(super) fn retire(&mut self, nodes: &[NodeId]) {
        if self.views.is_empty() {
            return;
        }
        for id in nodes {
            if let Some(told) = self.views.get_mut(id)
                && *told != Told::Nothing
            {
                *told = Told::Lost;
            }
        }
    }
}

impl Renderer {
    /// Queues an `at_end_change` event for each View that shows and whose answer JS lacks.
    /// Call it once per drawn frame, when its last layout is done. O(scroll containers)
    /// while any View declares the interest, plus the ancestors of those it posts for.
    pub(crate) fn post_at_end_changes(&mut self, tree: &Tree) {
        if self.animation.at_ends.views.is_empty() {
            return;
        }
        let mut shown = Shown::default();
        let mut news: Vec<(NodeId, bool)> = self
            .scrollers
            .iter()
            .filter_map(|&slot| {
                let state = self.nodes.get(slot);
                let told = self.animation.at_ends.views.get(&state.id)?;
                let at_end = state
                    .scroll
                    .as_deref()
                    .and_then(ScrollState::main)?
                    .at_end();
                // The extent of a View that does not show is an old layout's.
                (told.lacks(at_end) && self.shown_below(tree, state.id, &mut shown))
                    .then_some((state.id, at_end))
            })
            .collect();
        // The containers have no order of their own.
        news.sort_unstable_by_key(|&(id, _)| id);
        for (id, at_end) in news {
            self.animation.at_ends.views.insert(id, Told::AtEnd(at_end));
            self.focus.post(Event {
                node: id,
                kind: EventKind::AtEndChange { at_end },
            });
        }
    }
}
