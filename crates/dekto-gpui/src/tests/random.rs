//! A deterministic splitmix64 stream for the randomised tests, so every run replays the
//! same inputs. It names no GPUI item, so the GPUI-free list modules' tests use it too.

/// A splitmix64 stream seeded with its field.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    /// The next value of the stream.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    /// Uniform in `[0, bound)`; `bound` is positive.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the remainder is below `bound`, a u32"
    )]
    pub(crate) fn below(&mut self, bound: u32) -> u32 {
        (self.next() % u64::from(bound)) as u32
    }

    /// Uniform in `[0, bound]`.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the remainder is at most `bound`, a u32"
    )]
    pub(crate) fn through(&mut self, bound: u32) -> u32 {
        (self.next() % (u64::from(bound) + 1)) as u32
    }
}
