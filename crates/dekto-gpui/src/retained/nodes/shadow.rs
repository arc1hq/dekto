//! Drop shadows of the node arena, kept beside it so `Decoration`, which the paint loop
//! copies for every node, only flags them; and the largest offset among them, by which
//! culled paint grows every clip (see `paint.rs`'s module documentation).
use super::Slot;
use gpui::BoxShadow;
use std::collections::{BTreeMap, HashMap};

/// Every node's shadow, and how many shadows reach each distance past their node's box.
/// Each stored shadow's reach is counted exactly once, so the largest counted reach is
/// the largest of any stored shadow.
#[derive(Default)]
pub(super) struct Shadows {
    by_slot: HashMap<Slot, BoxShadow>,
    /// Shadow counts by reach, keyed by the reach's bits: non-negative finite `f32`s
    /// order as their bits do. No count is zero.
    reaches: BTreeMap<u32, usize>,
}

impl Shadows {
    /// Replaces `slot`'s shadow, `None` removing it, and keeps the counts in step.
    pub(super) fn set(&mut self, slot: Slot, shadow: Option<BoxShadow>) {
        let previous = match shadow {
            Some(shadow) => {
                *self.reaches.entry(reach(&shadow)).or_default() += 1;
                self.by_slot.insert(slot, shadow)
            }
            None => self.by_slot.remove(&slot),
        };
        if let Some(previous) = previous {
            let key = reach(&previous);
            match self.reaches.get_mut(&key) {
                Some(count) if *count > 1 => *count -= 1,
                Some(_) => {
                    self.reaches.remove(&key);
                }
                None => unreachable!("every stored shadow's reach is counted"),
            }
        }
    }

    /// `slot`'s shadow, if it has one.
    pub(super) fn get(&self, slot: Slot) -> Option<&BoxShadow> {
        self.by_slot.get(&slot)
    }

    /// The farthest any shadow's moved box lies from its node's box on either axis, in
    /// logical points; zero without shadows. GPUI draws a shadow only where its moved box
    /// meets the content mask (`Scene::insert_primitive`), whatever its blur, so this is
    /// how far past a clip a node can sit and still draw a shadow inside it.
    pub(super) fn reach(&self) -> f32 {
        self.reaches
            .last_key_value()
            .map_or(0.0, |(bits, _)| f32::from_bits(*bits))
    }
}

/// The larger offset magnitude of `shadow`, as the bits of a non-negative finite `f32`.
fn reach(shadow: &BoxShadow) -> u32 {
    let reach = f32::from(shadow.offset.x)
        .abs()
        .max(f32::from(shadow.offset.y).abs());
    debug_assert!(reach.is_finite() && reach >= 0.0, "offsets are bounded");
    // `abs` clears the sign of -0.0, so equal reaches share one key.
    reach.to_bits()
}
