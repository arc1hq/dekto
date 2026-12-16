//! Scroll requests for a View that scrolls one axis (CTL-1): the jump, the native travel
//! of an animated one, and the one place that hears what moved a scroll container.
//!
//! A commit only records its requests. The next layout that places the View carries each
//! out, after the offsets were clamped into that layout, so a batch that adds content and
//! scrolls to its end lands on the new end in the frame that first draws the content. A
//! travel is a pure function of the frame's clock, read once in prepaint, so a second
//! layout of one frame samples the same position. It asks for frames only while it runs.
//!
//! State is kept by node identity, because a list row's derived state comes and goes while
//! its node lives. With nothing waiting or travelling a commit and a layout pay one test of
//! two empty maps, and no work per View.
use super::animation::ease;
use super::nodes::Slot;
use super::scroll::LogicalAxes;
use super::{Renderer, concealed, live, props};
use dekto_core::{
    ChangeSet, NodeId, NodeMap, NodeRef, NodeSet, Scroll, ScrollTarget, TransitionEasing, Tree,
};
use std::time::{Duration, Instant};

/// How long an animated request travels, whatever the distance.
const TRAVEL: Duration = Duration::from_millis(250);

/// What gave a scroll container another offset, when its own layout did not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mover {
    /// The person, through a wheel, a trackpad or a held drag at an edge, or a reveal that
    /// follows focus, the caret or an assistive technology.
    Native,
    /// A scroll request, as a jump or as one step of its travel.
    Request,
}

/// Where a request goes, resolved against the View's extent in every frame that needs it.
#[derive(Clone, Copy, Debug)]
enum Destination {
    /// Logical points from the content's start, finite and not negative.
    Offset(f64),
    End,
}

impl Destination {
    fn of(target: ScrollTarget) -> Self {
        match target {
            ScrollTarget::Offset(offset) => Self::Offset(offset.get()),
            ScrollTarget::End => Self::End,
            ScrollTarget::Index(_) => {
                unreachable!("core refuses an index for a View without rows")
            }
        }
    }

    /// The nearest offset a View can reach whose content extends `max` past its viewport.
    fn within(self, max: f32) -> f32 {
        match self {
            Self::Offset(offset) => crate::style::number(offset).min(max),
            Self::End => max,
        }
    }
}

/// A request no layout has carried out yet.
#[derive(Clone, Copy, Debug)]
struct Waiting {
    destination: Destination,
    animated: bool,
}

/// An animated request under way.
#[derive(Clone, Copy, Debug)]
struct Travel {
    destination: Destination,
    /// The one axis the View scrolled when the travel started, along which `from` lies.
    axis: Scroll,
    from: f32,
    start: Instant,
}

/// Requests newer than the reveal that is still pending. The reveal leaves their Views where
/// the requests put them.
#[derive(Debug)]
struct Outranked {
    /// The reveal's target.
    reveal: NodeId,
    views: NodeSet,
}

/// The scroll requests of one window's Views. A View has at most one entry in each map, and
/// only while it lives and scrolls exactly one axis.
#[derive(Debug, Default)]
pub(super) struct Motions {
    waiting: NodeMap<Waiting>,
    travelling: NodeMap<Travel>,
    outranked: Option<Outranked>,
}

impl Motions {
    /// Whether no request waits or travels: the state of every frame without one.
    pub(super) fn is_idle(&self) -> bool {
        self.waiting.is_empty() && self.travelling.is_empty()
    }

    /// Whether the frame being painted needs a successor.
    pub(super) fn is_travelling(&self) -> bool {
        !self.travelling.is_empty()
    }

    /// Whether an animated request is moving View `id`.
    pub(super) fn travels(&self, id: NodeId) -> bool {
        self.travelling.contains_key(&id)
    }

    /// Forgets `id`, which this window no longer holds.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.is_idle() {
            self.waiting.remove(&id);
            self.travelling.remove(&id);
        }
        if let Some(outranked) = &mut self.outranked {
            outranked.views.remove(&id);
        }
    }

    /// Ends what View `id` was doing where it is, because something else moved it. An
    /// animated request that no frame has started counts as started. A jump that still
    /// waits does not: it was made, and only its frame is missing.
    fn interrupt(&mut self, id: NodeId) {
        if self.is_idle() {
            return;
        }
        self.travelling.remove(&id);
        if self
            .waiting
            .get(&id)
            .is_some_and(|request| request.animated)
        {
            self.waiting.remove(&id);
        }
    }

    /// Whether a request put View `view` where it is after the reveal of `target` was asked
    /// for, so that this reveal must not move it.
    pub(super) fn outranks(&self, target: NodeId, view: NodeId) -> bool {
        self.outranked
            .as_ref()
            .is_some_and(|outranked| outranked.reveal == target && outranked.views.contains(&view))
    }

    /// Ends the precedence of requests over an older reveal once that is not `pending` any
    /// more: the next reveal, also of the same node, is newer than they are.
    pub(super) fn settle_reveal(&mut self, pending: Option<NodeId>) {
        if self
            .outranked
            .as_ref()
            .is_some_and(|outranked| pending != Some(outranked.reveal))
        {
            self.outranked = None;
        }
    }
}

/// Which nodes show, as far as one pass over the requests has looked.
#[derive(Default)]
pub(super) struct Shown {
    known: NodeMap<bool>,
    /// Nodes visited to find that out.
    visits: usize,
}

/// The one axis a request moves `node` along; `None` unless it is a View that has no list
/// and scrolls exactly one axis.
pub(super) fn request_axis(node: NodeRef<'_>) -> Option<Scroll> {
    props(node)
        .filter(|props| props.list.is_none())
        .map(|props| props.scroll)
        .filter(|axis| matches!(axis, Scroll::Vertical | Scroll::Horizontal))
}

impl Renderer {
    /// Records the requests `changes` makes of Views, and drops those an earlier commit made
    /// of a View this one takes the scroll axis from. The lists' requests are
    /// `prepare_list_scrolls`'s. Call it after the commit has settled focus: the reveal
    /// pending then is older than the requests, whichever op came first.
    pub(super) fn record_scroll_requests(&mut self, tree: &Tree, changes: &ChangeSet) {
        let motions = &mut self.animation.motions;
        if !motions.is_idle() {
            for change in &changes.live {
                if !(change.scroll || change.list) {
                    continue;
                }
                let axis = request_axis(live(tree, change.id));
                if axis.is_none() {
                    motions.waiting.remove(&change.id);
                }
                if motions
                    .travelling
                    .get(&change.id)
                    .is_some_and(|travel| Some(travel.axis) != axis)
                {
                    motions.travelling.remove(&change.id);
                }
            }
        }
        motions.settle_reveal(self.focus.reveal);
        for request in &changes.list_scrolls {
            if request_axis(live(tree, request.id)).is_none() {
                continue;
            }
            motions.waiting.insert(
                request.id,
                Waiting {
                    destination: Destination::of(request.target),
                    animated: request.animated,
                },
            );
            if let Some(reveal) = self.focus.reveal {
                motions
                    .outranked
                    .get_or_insert_with(|| Outranked {
                        reveal,
                        views: NodeSet::default(),
                    })
                    .views
                    .insert(request.id);
            }
        }
    }

    /// Clamps every offset into the layout just made, then carries out the scroll requests
    /// of the Views it placed.
    pub(super) fn settle_scrollers(
        &mut self,
        tree: &Tree,
        scale: f32,
        text: &gpui::WindowTextSystem,
    ) {
        self.clamp_scrollers(scale, text);
        if !self.animation.motions.is_idle() {
            self.carry_out_scroll_requests(tree);
        }
    }

    /// Moves every travelling View to where this frame's clock puts it, then starts the
    /// waiting requests whose Views this layout placed. The rest keep waiting, as a hidden
    /// list's do. Running it again in one frame changes nothing. O(requests), plus the
    /// ancestors of their Views, each visited once.
    #[cold]
    #[inline(never)]
    fn carry_out_scroll_requests(&mut self, tree: &Tree) {
        let Some(now) = self.animation.frame_time() else {
            unreachable!("prepaint reads the clock while a scroll request waits or travels");
        };
        let snap = self.animation.reduces_motion();
        let mut shown = Shown::default();
        // First, so that a request replacing a travel starts from where that is now. A bundle
        // that asks again in every frame would otherwise restart from one place forever.
        let mut travelling = std::mem::take(&mut self.animation.motions.travelling);
        let requests = travelling.len() + self.animation.motions.waiting.len();
        travelling.retain(|&id, travel| {
            let Some(slot) = self.nodes.slot(id) else {
                return false;
            };
            if !self.shown_below(tree, id, &mut shown) {
                return false;
            }
            let destination = travel.destination.within(self.main_scroll(slot).max);
            let elapsed = now.saturating_duration_since(travel.start);
            let arrived = snap || elapsed >= TRAVEL;
            self.place_requested(
                slot,
                if arrived {
                    destination
                } else {
                    let progress = elapsed.as_secs_f32() / TRAVEL.as_secs_f32();
                    let weight = ease(TransitionEasing::EaseOut, progress);
                    travel.from + (destination - travel.from) * weight
                },
            );
            if arrived {
                self.landed(slot);
            }
            !arrived
        });
        self.animation.motions.travelling = travelling;

        let placed: Vec<(NodeId, Slot)> = self
            .animation
            .motions
            .waiting
            .keys()
            .filter_map(|&id| {
                // A list holds no slot for a row that is out of its window or that it could
                // not lay out in this frame.
                let slot = self.nodes.slot(id)?;
                self.shown_below(tree, id, &mut shown).then_some((id, slot))
            })
            .collect();
        self.counters.scroll_requests += (requests + shown.visits) as u64;
        for (id, slot) in placed {
            let motions = &mut self.animation.motions;
            motions.travelling.remove(&id);
            let Some(request) = motions.waiting.remove(&id) else {
                unreachable!("the placed requests were read from the waiting ones");
            };
            let main = self.main_scroll(slot);
            let destination = request.destination.within(main.max);
            let there = (destination - main.offset).abs() <= 0.0;
            if there {
                self.landed(slot);
            } else if request.animated && !snap {
                // It decides again where it lands. One that never does leaves a View that
                // was asked for its end following that, and any other where it is.
                let to_end = matches!(request.destination, Destination::End);
                self.animation.followers.set(id, to_end);
                self.animation.motions.travelling.insert(
                    id,
                    Travel {
                        destination: request.destination,
                        axis: main.axis,
                        from: main.offset,
                        start: now,
                    },
                );
            } else {
                self.place_requested(slot, destination);
                self.landed(slot);
            }
        }
    }

    /// A request has put View `slot` where it asked: the View follows its end from now on
    /// if that is there.
    fn landed(&mut self, slot: Slot) {
        self.settle_following(slot, self.at_end(slot));
    }

    /// The scroll state of a View that scrolls exactly one axis.
    pub(super) fn main_scroll(&self, slot: Slot) -> super::scroll::MainScroll {
        self.nodes
            .get(slot)
            .scroll
            .as_deref()
            .and_then(super::scroll::ScrollState::main)
            .unwrap_or_else(|| {
                unreachable!(
                    "a commit that ends a View's one scroll axis drops what was kept for it"
                )
            })
    }

    /// Puts the View at `offset` along its one axis for a request.
    fn place_requested(&mut self, slot: Slot, offset: f32) {
        let Some(scroll) = self.nodes.get_mut(slot).scroll.as_deref_mut() else {
            unreachable!("a View with a request scrolls");
        };
        let before = scroll.logical_offset();
        scroll.place_main(offset);
        // A commit of requests alone names no live node, so nothing else republishes.
        self.a11y_dirty |= self.scrolled(slot, before, Mover::Request);
    }

    /// Something other than its own layout may have moved scroll container `slot` away from
    /// the offset `before`. Every such movement comes through here with what caused it, but a
    /// request's of a list (`place_list_scroll`); the direction is `before` against the offset
    /// now. A movement shows the indicator, and ends a request's travel unless it is a step of
    /// one. One that native made also decides whether the container follows its end
    /// (`stick_to_end`): however small a step towards the start, it does not. Returns whether
    /// there was any movement.
    pub(super) fn scrolled(&mut self, slot: Slot, before: LogicalAxes, mover: Mover) -> bool {
        let state = self.nodes.get(slot);
        let Some(scroll) = state.scroll.as_deref() else {
            unreachable!("only a scroll container moves");
        };
        let offset = scroll.logical_offset();
        if offset == before {
            return false;
        }
        let (id, at_end) = (state.id, scroll.at_end());
        self.animation.indicator_scrolled(id);
        if mover == Mover::Native {
            self.animation.motions.interrupt(id);
            if let Some(at_end) = at_end {
                // Only the one axis the container scrolls can have moved.
                let towards_end = offset.x > before.x || offset.y > before.y;
                if towards_end && self.is_list(slot) {
                    self.land_list(slot, at_end);
                } else {
                    self.settle_following(slot, towards_end && at_end);
                }
            }
        }
        true
    }

    /// Whether `id` shows, as `Renderer::shown` has it. Each ancestor's answer stays in
    /// `pass`, so that many Views below one long chain cost the chain once.
    pub(super) fn shown_below(&self, tree: &Tree, id: NodeId, pass: &mut Shown) -> bool {
        let root = self.nodes.get(self.root).id;
        let mut path = Vec::new();
        let mut cursor = Some(live(tree, id));
        let shown = loop {
            let Some(node) = cursor else {
                break false;
            };
            if let Some(&known) = pass.known.get(&node.id()) {
                break known;
            }
            pass.visits += 1;
            path.push(node.id());
            if concealed(node) {
                break false;
            }
            if node.id() == root {
                break true;
            }
            cursor = node.parent();
        };
        pass.known.extend(path.into_iter().map(|id| (id, shown)));
        shown
    }
}
