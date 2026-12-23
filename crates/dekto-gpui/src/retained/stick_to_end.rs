//! `stick_to_end` (CTL-1): a View that scrolls one axis, or a list, stays at its end while
//! its content and its viewport change.
//!
//! One flag per container, `Stick`, says whether it follows its end. Every layout puts one
//! that does at the end it has just measured, so the frame that draws new content already
//! shows it there. Only movements change the flag: the person's and a reveal's by their
//! direction, a scroll request's by where it lands. A layout never does, so content that
//! streams in cannot pull at a person who reads further up. Only a movement towards the end
//! and a request of a list are judged once more: where its rows were taken to be longer than
//! they are, its end is not where it seemed to be then (`land_list`).
//!
//! A list's end moves in more places than a View's: in the commit that edits a windowed
//! list's rows, and with every row a pass measures. The offset of a list that follows is its
//! end after each of them (`Kept`, `place_windowed_offset`), which also has the rows there
//! measured first (`keeps_end`).
//!
//! The flag is kept by node identity, because a list row's derived state comes and goes
//! while its node lives. A container without the prop pays one lookup per layout.
use super::focus::ScrollHold;
use super::list::Showing;
use super::nodes::Slot;
use super::scroll::ScrollState;
use super::scroll_motion::{Motions, request_axis};
use super::{Renderer, props};
use dekto_core::{NodeChange, NodeId, NodeMap, NodeRef, NodeSet, ScrollTarget, Tree};

/// What a container that declares `stick_to_end` does when its end moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stick {
    /// It goes along.
    Following,
    /// It stays where it is.
    Free,
    /// The prop was added to a row that its list did not hold then. The first layout that
    /// places the container decides.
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

/// The lists of one window that declare `stick_to_end`, and the Views that declare it and
/// scroll exactly one axis.
#[derive(Debug, Default)]
pub(super) struct Followers {
    pub(super) views: NodeMap<Stick>,
    /// The free lists of `views` that are to be judged once more (`judge_landed`).
    landed: NodeSet,
}

impl Followers {
    /// Forgets `id`, which this window no longer holds.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.views.is_empty() {
            self.views.remove(&id);
            self.landed.remove(&id);
        }
    }

    /// Whether container `id` declares the prop and follows its end.
    fn follows(&self, id: NodeId) -> bool {
        self.views.get(&id) == Some(&Stick::Following)
    }

    /// Records whether container `id` follows its end from now on. Returns whether it
    /// declares the prop; another one keeps nothing.
    pub(super) fn set(&mut self, id: NodeId, following: bool) -> bool {
        let Some(stick) = self.views.get_mut(&id) else {
            return false;
        };
        *stick = Stick::of(following);
        self.landed.remove(&id);
        true
    }

    /// Puts container `id` at the end of the layout `scroll` was just clamped into, if it
    /// follows that and no request in `motions` is moving it: the frame in which one
    /// arrives has to see that as a movement. Returns whether it moved.
    pub(super) fn pull(&mut self, id: NodeId, scroll: &mut ScrollState, motions: &Motions) -> bool {
        let Some(stick) = self.views.get_mut(&id) else {
            return false;
        };
        if motions.travels(id) {
            return false;
        }
        if *stick == Stick::Unjudged {
            *stick = Stick::of(one_axis(scroll.at_end()));
        }
        *stick == Stick::Following && scroll.place_end()
    }
}

/// The answer of `ScrollState::at_end` for a container that declares or declared something
/// about its end.
pub(super) fn one_axis(at_end: Option<bool>) -> bool {
    at_end.unwrap_or_else(|| {
        unreachable!("a commit that ends a container's one scroll axis drops what was kept")
    })
}

impl Renderer {
    /// Reads what a commit changed about the ends of containers that were there before it;
    /// the created ones are read in the first pass over its changes (`refresh_animations`),
    /// and whether a list follows its end before its rows are edited (`declare_list_end`).
    /// Call it once derived state is final. One test per change of a node that says nothing
    /// about its end.
    pub(super) fn declare_ends(&mut self, live_changes: &[(&NodeChange, NodeRef<'_>)]) {
        for &(change, node) in live_changes {
            if !change.created && (change.scroll || change.list) {
                self.declare_end(node, false);
            }
        }
    }

    /// Reads what list `node` declares about its end, if its declaration is `new` or changed.
    /// Call it before the commit edits its rows, which moves its offset and its end: one
    /// that gets `stick_to_end` is judged by what the last frame showed. A list that was a
    /// View until now, or the reverse, starts afresh, as its scroll state does.
    pub(super) fn declare_list_end(&mut self, node: NodeRef<'_>, switched_kind: bool) {
        if switched_kind {
            self.animation.followers.remove(node.id());
        }
        self.declare_end(node, switched_kind);
    }

    /// Reads what `node` declares about its end. A container that is `new` to this window
    /// follows its end. One that gets `stick_to_end` later does if it is there now, where
    /// the last layout left it.
    pub(super) fn declare_end(&mut self, node: NodeRef<'_>, new: bool) {
        let Some(props) = props(node) else {
            return;
        };
        let id = node.id();
        if props.at_end_change {
            self.animation.end_watchers.insert(id);
        } else if !self.animation.end_watchers.is_empty() {
            self.animation.end_watchers.remove(&id);
        }
        let sticks = props.list.as_deref().map_or_else(
            || props.stick_to_end && request_axis(node).is_some(),
            |list| list.stick_to_end,
        );
        if !sticks {
            self.animation.followers.remove(id);
            return;
        }
        let stick = if new {
            Stick::Following
        } else if self.animation.followers.views.contains_key(&id) {
            return;
        } else {
            self.nodes
                .slot(id)
                .map_or(Stick::Unjudged, |slot| Stick::of(self.at_end(slot)))
        };
        self.animation.followers.views.insert(id, stick);
    }

    /// Whether container `slot`, which scrolls one axis, is at its end.
    pub(super) fn at_end(&self, slot: Slot) -> bool {
        let scroll = self.nodes.get(slot).scroll.as_deref();
        one_axis(scroll.and_then(ScrollState::at_end))
    }

    /// Whether a layout of list `id` keeps its end in view while rows are measured: a
    /// settling `scrollToEnd` asks for that, as does an offset out of its reach, or the list
    /// follows its end and no settling offset may still take it away from there.
    pub(super) fn keeps_end(&self, id: NodeId) -> bool {
        match self.focus.scroll_holds.get(&id) {
            Some(ScrollHold::End | ScrollHold::Refill(ScrollTarget::End)) => true,
            Some(&ScrollHold::Offset(asked)) => self.outruns_list(id, asked),
            // It stays at the edge it keeps while it shows nothing.
            Some(&ScrollHold::Refill(ScrollTarget::Offset(asked)))
                if self.showing(id) != Showing::Nothing =>
            {
                self.outruns_list(id, asked)
            }
            Some(ScrollHold::Index(_) | ScrollHold::Refill(_)) | None => {
                self.animation.followers.follows(id)
            }
        }
    }

    /// Records whether container `slot`, which has just moved or been asked to, follows its
    /// end from now on. One that does is exactly there at once, and not only from the next
    /// layout on.
    pub(super) fn settle_following(&mut self, slot: Slot, following: bool) {
        let state = self.nodes.get_mut(slot);
        if !self.animation.followers.set(state.id, following) || !following {
            return;
        }
        let Some(scroll) = state.scroll.as_deref_mut() else {
            unreachable!("a container that follows its end scrolls");
        };
        self.a11y_dirty |= self
            .animation
            .followers
            .pull(state.id, scroll, &self.animation.motions);
    }

    /// List `slot` has just been moved towards its end, or been asked to go somewhere, and is
    /// `at_end` by what its rows are taken to be. Where that is too long, it only seems to
    /// have stopped short, so that one that is not there is judged again when its rows are
    /// what they are going to be. A list that has its rows from the start is not.
    pub(super) fn land_list(&mut self, slot: Slot, at_end: bool) {
        self.settle_following(slot, at_end);
        let id = self.nodes.get(slot).id;
        let followers = &mut self.animation.followers;
        if !at_end && !self.lists.estimated.is_empty() && followers.views.contains_key(&id) {
            followers.landed.insert(id);
        }
    }

    /// Judges the lists that `land_list` left open and whose rows have settled: one that
    /// shows its end follows it, as if it had been there when it landed. Call it when no
    /// list waits for a measurement. Returns those that this moved, by less than the
    /// tolerance of `at_end`.
    pub(super) fn judge_landed(&mut self, tree: &Tree) -> Vec<Slot> {
        if self.animation.followers.landed.is_empty() {
            return Vec::new();
        }
        let mut landed: Vec<_> = self.animation.followers.landed.iter().copied().collect();
        // Their layouts share one budget of row work, in an order of its own.
        landed.sort_unstable();
        landed.retain(|&id| self.shown(tree, id));
        let mut moved = Vec::new();
        for id in landed {
            let Some(slot) = self
                .nodes
                .slot(id)
                .filter(|&slot| self.rows_settled(tree, slot))
            else {
                continue;
            };
            let before = self.list_offset(id);
            self.settle_following(slot, self.at_end(slot));
            if self.list_offset(id) != before {
                moved.push(slot);
            }
        }
        moved
    }

    /// Puts list `id` at the end its scroll state was just clamped into, if it follows that.
    /// Its rows are layout roots of their own, so that the window's layout did not change
    /// does not mean that nothing has to republish.
    pub(super) fn pull_list(&mut self, id: NodeId) {
        let scroll = if let Some(slot) = self.nodes.slot(id) {
            self.nodes.get_mut(slot).scroll.as_deref_mut()
        } else {
            self.dormant_scroll.get_mut(&id).map(Box::as_mut)
        };
        if let Some(scroll) = scroll {
            let followers = &mut self.animation.followers;
            let unjudged = followers.views.get(&id) == Some(&Stick::Unjudged);
            self.a11y_dirty |= followers.pull(id, scroll, &self.animation.motions);
            // Where it stood when it got the prop is judged by rows that may be estimates.
            if unjudged && !followers.follows(id) && !self.lists.estimated.is_empty() {
                followers.landed.insert(id);
            }
        }
    }
}
