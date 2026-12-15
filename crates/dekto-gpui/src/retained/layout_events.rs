//! `layout_change` (CTL-1): tells JS the frame of each element that asks, for `onLayout`.
//!
//! A frame is the element's border box relative to its parent's, rounded to device pixels
//! and given in points. It is judged once per drawn frame, after the last layout in it, and
//! posted only if it differs from the last one JS was told. Nothing waits for JS: a newer
//! frame replaces an undelivered one on the `layout` channel.
//!
//! Each window knows which of its elements ask, by node identity and only while they have
//! derived state, so an inline Text and a row outside the list window are not among them.
//! What JS was told belongs to the session, so it stays true of an element that leaves the
//! list window and comes back, or that moves to another window.
//!
//! A window in which nothing asks pays one test per frame, and so does one in which no
//! geometry changed since all its elements were judged.
use super::layout::{Placement, round_half_toward_zero};
use super::nodes::Slot;
use super::scroll_motion::Shown;
use super::{Renderer, live, props};
use dekto_core::{
    ChangeSet, Event, EventKind, Finite, LayoutChange, MAX_MAGNITUDE, NodeId, NodeMap, NonNegative,
    Tree, ValueError,
};
use std::collections::BTreeSet;
use std::ops::Bound;

/// `layout_change` events one window posts in one frame. The rest follow in the next
/// frames, so that a commit which moves every element of a large window cannot hold up its
/// input.
pub(crate) const MAX_LAYOUT_EVENTS_PER_FRAME: usize = 1_024;

/// What JS was told about the elements of a session that declare `layout_change`.
#[derive(Debug, Default)]
pub(crate) struct ToldFrames {
    pub(crate) frames: NodeMap<LayoutChange>,
    /// Counts the times a frame that had been told was taken back, so that a window at rest
    /// knows to judge its elements again.
    lost: u64,
}

impl ToldFrames {
    /// Takes in a commit's `changes`, those of every window, which `tree` just returned:
    /// the frames of elements that gave the interest up are forgotten, and so are those on
    /// a retired channel, which may never have arrived. Every element that is destroyed
    /// while it asks is among the retired.
    pub(crate) fn commit(&mut self, tree: &Tree, changes: &ChangeSet) {
        if self.frames.is_empty() {
            return;
        }
        for id in &changes.retired_channels {
            if self.frames.remove(id).is_some() {
                self.lost += 1;
            }
        }
        for change in &changes.live {
            if change.press
                && self.frames.contains_key(&change.id)
                && !props(live(tree, change.id)).is_some_and(|props| props.layout_change)
            {
                self.frames.remove(&change.id);
            }
        }
    }
}

/// Everything that can change what an element of one window has to be told, apart from
/// which elements ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    /// Layouts of the tree outside list rows.
    layout: u64,
    /// Layouts of list rows.
    rows: u64,
    scale: u32,
    lost: u64,
}

/// The elements of one window that declare `layout_change` and have derived state. Where
/// none does, a frame and each retired node pay one `is_empty`.
#[derive(Debug, Default)]
pub(super) struct Observers {
    pub(super) nodes: BTreeSet<NodeId>,
    /// What held when every element was last found to be told; `None` while some may not
    /// be.
    settled: Option<Stamp>,
    /// The element judged last in a frame that ended at the cap. The next frame starts
    /// behind it, so elements that move in every frame cannot starve the others.
    cursor: Option<NodeId>,
}

impl Observers {
    /// Records whether `id`, which has derived state, declares the interest.
    pub(super) fn declare(&mut self, id: NodeId, observes: bool) {
        if observes {
            if self.nodes.insert(id) {
                self.settled = None;
            }
        } else {
            self.remove(id);
        }
    }

    /// Forgets `id`, whose derived state goes or which gave the interest up.
    pub(super) fn remove(&mut self, id: NodeId) {
        if !self.nodes.is_empty() {
            self.nodes.remove(&id);
        }
    }

    /// Every element once, in order of identity from behind the cursor round to it.
    fn circle(&self) -> impl Iterator<Item = NodeId> + '_ {
        let (behind, up_to) = match self.cursor {
            Some(cursor) => (Bound::Excluded(cursor), Some(cursor)),
            None => (Bound::Unbounded, None),
        };
        self.nodes
            .range((behind, Bound::Unbounded))
            .chain(
                up_to
                    .into_iter()
                    .flat_map(|cursor| self.nodes.range(..=cursor)),
            )
            .copied()
    }
}

/// A length of the layout in points: rounded to whole device pixels, and at most
/// `MAX_MAGNITUDE` either way, because nothing larger can be reported.
#[expect(
    clippy::manual_clamp,
    reason = "`clamp` keeps a NaN, which no event can carry"
)]
fn points(device: f32, scale: f32) -> f64 {
    let points = f64::from(round_half_toward_zero(device)) / f64::from(scale);
    // Adding zero turns a negative zero into zero.
    points.max(-MAX_MAGNITUDE).min(MAX_MAGNITUDE) + 0.0
}

fn frame(placement: Placement, scale: f32) -> LayoutChange {
    let fields = || -> Result<LayoutChange, ValueError> {
        Ok(LayoutChange {
            x: Finite::new(points(placement.x, scale))?,
            y: Finite::new(points(placement.y, scale))?,
            width: NonNegative::new(points(placement.width, scale).max(0.0))?,
            height: NonNegative::new(points(placement.height, scale).max(0.0))?,
        })
    };
    fields().unwrap_or_else(|error| unreachable!("bounded lengths can be reported: {error}"))
}

impl Renderer {
    /// Queues a `layout_change` event for each element that shows and whose frame JS lacks,
    /// up to `MAX_LAYOUT_EVENTS_PER_FRAME`, and records it in `told`. Call it once per
    /// drawn frame, when its last layout is done and its animations have ended the frame.
    /// Returns whether another frame has to follow: some elements are left, or a layout
    /// transition holds all of them until its last frame. O(elements that ask) in a frame
    /// whose geometry changed, plus the ancestors of those it posts for.
    pub(super) fn post_layout_changes(&mut self, tree: &Tree, told: &mut ToldFrames) -> bool {
        if self.layout_observers.nodes.is_empty() {
            return false;
        }
        let Some(scale) = self.scale else {
            unreachable!("a drawn frame has laid out at a scale");
        };
        let stamp = Stamp {
            layout: self.layout.generation(),
            rows: self.layout.row_generation(),
            scale: scale.to_bits(),
            lost: told.lost,
        };
        if self.layout_observers.settled == Some(stamp) {
            // Nothing else asks for the frame that lays out where a dropped motion led.
            return self.animation.dropped_margin();
        }
        self.layout_observers.settled = None;
        if self.animation.moves_layout() {
            return true;
        }
        let mut shown = Shown::default();
        let mut news: Vec<(NodeId, LayoutChange)> = Vec::new();
        let mut left = false;
        for id in self.layout_observers.circle() {
            self.counters.layout_events += 1;
            let Some(slot) = self.nodes.slot(id) else {
                unreachable!("an element without derived state asks for nothing");
            };
            let frame = self.layout_frame(slot, scale);
            // The geometry of an element that does not show is an old layout's.
            if told.frames.get(&id) == Some(&frame) || !self.shown_below(tree, id, &mut shown) {
                continue;
            }
            if news.len() == MAX_LAYOUT_EVENTS_PER_FRAME {
                left = true;
                break;
            }
            news.push((id, frame));
        }
        let observers = &mut self.layout_observers;
        if left {
            observers.cursor = news.last().map(|&(id, _)| id);
        } else {
            observers.cursor = None;
            observers.settled = Some(stamp);
        }
        for (id, frame) in news {
            told.frames.insert(id, frame);
            self.focus.post(Event {
                node: id,
                kind: EventKind::LayoutChange(frame),
            });
        }
        left
    }

    /// The frame of the laid-out element in `slot`, as JS is told it. A row of a list has no
    /// place in it that scrolling leaves alone, so it reports its size at zero.
    fn layout_frame(&self, slot: Slot, scale: f32) -> LayoutChange {
        let row_root = self.is_row_root(slot);
        let mut placement = self.layout.placed(self.nodes.get(slot).layout, row_root);
        if row_root {
            (placement.x, placement.y) = (0.0, 0.0);
        }
        frame(placement, scale)
    }
}
