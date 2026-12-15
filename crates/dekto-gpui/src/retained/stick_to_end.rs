//! `stick_to_end` (CTL-1): a View that scrolls one axis stays at its end while its content
//! and its viewport change.
//!
//! One flag per View, `Stick`, says whether it follows its end. Every layout puts a View
//! that does at the end it has just measured, so the frame that draws new content already
//! shows it there. Only movements change the flag: the person's and a reveal's by their
//! direction, a scroll request's by where it lands. A layout never does, so content that
//! streams in cannot pull at a person who reads further up.
//!
//! The flag is kept by node identity, because a list row's derived state comes and goes
//! while its node lives. A View without the prop pays one lookup per layout.
use super::nodes::Slot;
use super::scroll::ScrollState;
use super::scroll_motion::{Motions, request_axis};
use super::{Renderer, props};
use dekto_core::{NodeChange, NodeId, NodeMap, NodeRef};

/// What a View that declares `stick_to_end` does when its end moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stick {
    /// It goes along.
    Following,
    /// It stays where it is.
    Free,
    /// The prop was added to a row that its list did not hold then. The first layout that
    /// places the View decides.
    Unjudged,
}

impl Stick {
    fn of(following: bool) -> Self {
        if following {
            Self::Following
        } else {
            Self::Free
        }
    }
}

/// The Views of one window that declare `stick_to_end` and scroll exactly one axis.
#[derive(Debug, Default)]
pub(super) struct Followers {
    pub(super) views: NodeMap<Stick>,
}

impl Followers {
    /// Forgets `id`, which this window no longer holds.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.views.is_empty() {
            self.views.remove(&id);
        }
    }

    /// Records whether View `id` follows its end from now on. Returns whether it declares
    /// the prop; another View keeps nothing.
    pub(super) fn set(&mut self, id: NodeId, following: bool) -> bool {
        let Some(stick) = self.views.get_mut(&id) else {
            return false;
        };
        *stick = Stick::of(following);
        true
    }

    /// Puts View `id` at the end of the layout `scroll` was just clamped into, if it
    /// follows that and no request in `motions` is moving it: the frame in which one
    /// arrives has to see that as a movement. Returns whether it moved.
    pub(super) fn pull(&mut self, id: NodeId, scroll: &mut ScrollState, motions: &Motions) -> bool {
        let Some(stick) = self.views.get_mut(&id) else {
            return false;
        };
        if motions.travels(id) {
            return false;
        }
        let Some(main) = scroll.main() else {
            unreachable!("a commit that ends a View's one scroll axis forgets it");
        };
        if *stick == Stick::Unjudged {
            *stick = Stick::of(main.at_end());
        }
        let moves = *stick == Stick::Following && main.offset < main.max;
        if moves {
            scroll.place_main(main.max);
        }
        moves
    }
}

/// How a window came to read a node's declarations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// The commit created the node.
    Created,
    /// Another window held the node until the commit.
    Adopted,
    /// The window held the node already.
    Changed,
}

impl Renderer {
    /// Reads what the Views of a commit declare about their end, and gives up the answers
    /// that went with the channels it `retired`. Call it once their derived state is final.
    /// One test per change of a node that says nothing about its end.
    pub(super) fn declare_ends(
        &mut self,
        live_changes: &[(&NodeChange, NodeRef<'_>)],
        retired: &[NodeId],
    ) {
        for &(change, node) in live_changes {
            if change.created {
                self.declare_end(node, Origin::Created);
            } else if change.scroll || change.list {
                self.declare_end(node, Origin::Changed);
            }
        }
        self.animation.at_ends.retire(retired);
    }

    /// Reads what `node` declares about its end. A new View follows its end. One that gets
    /// `stick_to_end` later does if it is there now, where the last layout left it.
    pub(super) fn declare_end(&mut self, node: NodeRef<'_>, origin: Origin) {
        let Some(props) = props(node) else {
            return;
        };
        let id = node.id();
        self.animation
            .at_ends
            .declare(id, props.at_end_change, origin);
        if !props.stick_to_end || request_axis(node).is_none() {
            self.animation.followers.remove(id);
            return;
        }
        let stick = if origin != Origin::Changed {
            Stick::Following
        } else if self.animation.followers.views.contains_key(&id) {
            return;
        } else {
            self.nodes.slot(id).map_or(Stick::Unjudged, |slot| {
                Stick::of(self.main_scroll(slot).at_end())
            })
        };
        self.animation.followers.views.insert(id, stick);
    }

    /// Records whether View `slot`, which has just moved or been asked to, follows its end
    /// from now on. One that does is exactly there at once, and not only from the next
    /// layout on.
    pub(super) fn settle_following(&mut self, slot: Slot, following: bool) {
        let state = self.nodes.get_mut(slot);
        if !self.animation.followers.set(state.id, following) || !following {
            return;
        }
        let Some(scroll) = state.scroll.as_deref_mut() else {
            unreachable!("a View that follows its end scrolls");
        };
        self.a11y_dirty |= self
            .animation
            .followers
            .pull(state.id, scroll, &self.animation.motions);
    }
}
