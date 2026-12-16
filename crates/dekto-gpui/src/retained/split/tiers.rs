//! Which panes of a split take up the difference between its room and their own sizes.
//!
//! The answer is worked out from the own sizes alone, never from the last layout, so the
//! sizes in a given room do not depend on the rooms the split had before. The lowest
//! holding tier takes the difference; once all its panes are at their limits the next one
//! takes what is left. When room comes back the tiers return in the reverse order.
//! Taffy shares a tier's part out among its panes.

/// Tier of a pane without a size of its own: it takes what the others leave.
pub(super) const UNSIZED: u16 = 0;

/// Added to the holding priority of a pane that a command or a drag sized, so
/// its siblings take the difference first. Above every priority.
pub(super) const PINNED: u16 = 1000;

/// Points by which a tier may miss its limit and still count as reaching it.
const TOLERANCE: f64 = 0.01;

/// How a pane takes part in its split's layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::retained) enum Share {
    /// Keeps its own size: a lower tier takes the difference.
    #[default]
    Rigid,
    /// Takes its part of what the spent tiers leave.
    Flexible,
    /// At its limit, with the rest of its tier.
    Spent,
}

impl Share {
    /// The share of a pane of `tier` while `current` takes the difference.
    pub(super) fn of(tier: u16, current: u16) -> Self {
        match tier.cmp(&current) {
            std::cmp::Ordering::Less => Self::Spent,
            std::cmp::Ordering::Equal => Self::Flexible,
            std::cmp::Ordering::Greater => Self::Rigid,
        }
    }

    /// The weight of the pane's flex factors. A spent pane's is so large that Taffy brings
    /// it to its limit before the flexible ones share the rest, in the same compute.
    pub(in crate::retained) fn weight(self) -> f32 {
        match self {
            Self::Rigid => 0.0,
            Self::Flexible => 1.0,
            Self::Spent => 1_048_576.0,
        }
    }
}

/// How far the panes of one tier can go together, in points.
#[derive(Clone, Copy, Debug)]
struct Tier {
    priority: u16,
    shrink: f64,
    grow: f64,
}

/// A split's in-flow panes by tier. Reused between rebases, so it allocates only as a
/// split gains panes.
#[derive(Debug, Default)]
pub(super) struct Tiers {
    /// In ascending order, one entry per tier once `finish` ran.
    tiers: Vec<Tier>,
    /// The panes' own sizes together.
    own: f64,
}

impl Tiers {
    pub(super) fn clear(&mut self) {
        self.tiers.clear();
        self.own = 0.0;
    }

    /// Adds a pane of `tier` whose own size, `own`, is within `min..=max`.
    pub(super) fn add(&mut self, tier: u16, own: f64, min: f64, max: f64) {
        self.own += own;
        self.tiers.push(Tier {
            priority: tier,
            shrink: own - min,
            grow: max - own,
        });
    }

    /// Orders the tiers once every pane is added. O(panes × log panes).
    pub(super) fn finish(&mut self) {
        self.tiers.sort_unstable_by_key(|entry| entry.priority);
        self.tiers.dedup_by(|next, kept| {
            let same = next.priority == kept.priority;
            if same {
                kept.shrink += next.shrink;
                kept.grow += next.grow;
            }
            same
        });
    }

    /// The tier that takes the difference when the panes share `room` points, which may be
    /// negative: the lowest that can, else the highest. The lowest without a room or a
    /// difference, and `UNSIZED` without panes. O(tiers).
    pub(super) fn current(&self, room: Option<f64>) -> u16 {
        let difference = room.map_or(0.0, |room| room - self.own);
        let mut left = difference.abs();
        let mut current = UNSIZED;
        for entry in &self.tiers {
            current = entry.priority;
            left -= if difference > 0.0 {
                entry.grow
            } else {
                entry.shrink
            };
            if left <= TOLERANCE {
                break;
            }
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::{Share, Tiers};

    const OPEN: f64 = f64::INFINITY;

    fn tiers(panes: &[(u16, f64, f64, f64)]) -> Tiers {
        let mut tiers = Tiers::default();
        for &(tier, own, min, max) in panes {
            tiers.add(tier, own, min, max);
        }
        tiers.finish();
        tiers
    }

    #[test]
    fn the_lowest_tier_that_can_takes_the_difference_either_way() {
        // Own sizes together 900. Tier 249 can give 250, tier 250 300 and tier 260 10.
        let split = tiers(&[
            (250, 300.0, 100.0, 500.0),
            (260, 20.0, 10.0, OPEN),
            (250, 180.0, 80.0, 200.0),
            (249, 400.0, 150.0, 450.0),
        ]);
        for (room, tier) in [
            (900.0, 249),
            (650.0, 249),
            (649.0, 250),
            (350.0, 250),
            (349.0, 260),
            // Nothing is left to give, and no room at all.
            (100.0, 260),
            (-50.0, 260),
            (950.0, 249),
            (951.0, 250),
            (1170.0, 250),
            (1171.0, 260),
            (9000.0, 260),
        ] {
            assert_eq!(split.current(Some(room)), tier, "{room}");
        }
        assert_eq!(split.current(None), 249);
        assert_eq!(tiers(&[]).current(Some(10.0)), 0);
    }

    #[test]
    fn only_tiers_below_the_current_one_are_spent() {
        assert_eq!(Share::of(249, 250), Share::Spent);
        assert_eq!(Share::of(250, 250), Share::Flexible);
        assert_eq!(Share::of(260, 250), Share::Rigid);
    }
}
