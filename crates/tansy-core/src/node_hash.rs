//! Keyed hashing for maps and sets keyed by node identity.
//!
//! Bundles choose node IDs, so these tables stay keyed: SipHash-1-3, the function behind
//! `std`'s `RandomState`, with fresh random keys per table. The function is written out
//! for the single `u64` a `NodeId` hashes. `std`'s `SipHash` takes a byte slice and is fast
//! only when LLVM inlines it into each lookup, which depends on unrelated code sharing
//! its instantiation: protocol v30's menu validation made every node lookup call it out
//! of line, making a 5,000-row list mount's tree apply about 25% slower. Straight-line
//! code stays cheap whether or not it is inlined.
//!
//! Public so that renderers keep their own node-keyed tables on the same footing:
//! std's `SipHash` instantiations are shared crate-wide, so the same inlining flip
//! reaches any crate's hot lookups.
use crate::NodeId;
use std::hash::{BuildHasher, Hasher, RandomState};

/// Map keyed by node identity, hashed with per-map random keys.
///
/// Build one with `NodeMap::default()` or `NodeMap::with_capacity_and_hasher`; every
/// map draws its own keys, so colliding ids cannot be chosen ahead of time.
pub type NodeMap<V> = std::collections::HashMap<NodeId, V, NodeIdState>;

/// Set of node identities, hashed with per-set random keys.
///
/// Build one with `NodeSet::default()`; keys follow the same rules as [`NodeMap`].
pub type NodeSet = std::collections::HashSet<NodeId, NodeIdState>;

/// Hasher factory for node-keyed tables: keyed SipHash-1-3, as std's `RandomState`.
///
/// Guarantees: every `default()` draws fresh random keys from std's `RandomState`, so
/// two tables practically never share keys and a bundle that chooses
/// node ids cannot predict which ids collide. `Debug` never prints the keys. A
/// `NodeId` hashes as one keyed word through straight-line code, whose cost does not
/// depend on whether LLVM inlines it. Clones share their keys, as std's do.
#[derive(Clone, Copy)]
pub struct NodeIdState {
    keys: Keys,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Keys {
    first: u64,
    second: u64,
}

impl Default for NodeIdState {
    fn default() -> Self {
        // SipHash output under std's secret per-state keys is unpredictable key material.
        let random = RandomState::new();
        Self {
            keys: Keys {
                first: random.hash_one(0_u64),
                second: random.hash_one(1_u64),
            },
        }
    }
}

impl std::fmt::Debug for NodeIdState {
    // Keys are secret: printing them would let a bundle author plan collisions.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NodeIdState")
            .finish_non_exhaustive()
    }
}

impl BuildHasher for NodeIdState {
    type Hasher = NodeIdHasher;

    #[inline]
    fn build_hasher(&self) -> NodeIdHasher {
        NodeIdHasher {
            keys: self.keys,
            hash: 0,
        }
    }
}

/// Keyed hash of the words written so far, built by [`NodeIdState`].
///
/// Each `write_u64` absorbs one word under the table's keys; other writes absorb each
/// byte as a word, so every input stays keyed.
pub struct NodeIdHasher {
    keys: Keys,
    hash: u64,
}

impl Hasher for NodeIdHasher {
    /// A `NodeId` writes exactly one word, whose hash is `sip13(keys, word)`.
    #[inline]
    fn write_u64(&mut self, word: u64) {
        self.hash = sip::<1, 3>(self.keys, self.hash ^ word);
    }

    // `NodeId` hashes through `write_u64` only. Absorbing each byte as a word keeps any
    // other writer keyed without a second code path to maintain.
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.write_u64(u64::from(*byte));
        }
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

/// `SipHash` with `COMPRESSION` and `FINALIZATION` rounds of the 8-byte little-endian
/// encoding of `word`, as `std`'s `SipHash` computes it for that message.
#[inline]
fn sip<const COMPRESSION: usize, const FINALIZATION: usize>(keys: Keys, word: u64) -> u64 {
    let mut state = SipState::new(keys);
    state.absorb::<COMPRESSION>(word);
    // An 8-byte message fills one block, so the final block holds only its length.
    state.absorb::<COMPRESSION>(8 << 56);
    state.v2 ^= 0xff;
    for _ in 0..FINALIZATION {
        state.round();
    }
    state.v0 ^ state.v1 ^ state.v2 ^ state.v3
}

// Field names follow the SipHash paper.
struct SipState {
    v0: u64,
    v1: u64,
    v2: u64,
    v3: u64,
}

impl SipState {
    #[inline]
    fn new(keys: Keys) -> Self {
        Self {
            v0: keys.first ^ 0x736f_6d65_7073_6575,
            v1: keys.second ^ 0x646f_7261_6e64_6f6d,
            v2: keys.first ^ 0x6c79_6765_6e65_7261,
            v3: keys.second ^ 0x7465_6462_7974_6573,
        }
    }

    #[inline]
    fn absorb<const ROUNDS: usize>(&mut self, block: u64) {
        self.v3 ^= block;
        for _ in 0..ROUNDS {
            self.round();
        }
        self.v0 ^= block;
    }

    #[inline]
    fn round(&mut self) {
        self.v0 = self.v0.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(13) ^ self.v0;
        self.v0 = self.v0.rotate_left(32);
        self.v2 = self.v2.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(16) ^ self.v2;
        self.v0 = self.v0.wrapping_add(self.v3);
        self.v3 = self.v3.rotate_left(21) ^ self.v0;
        self.v2 = self.v2.wrapping_add(self.v1);
        self.v1 = self.v1.rotate_left(17) ^ self.v2;
        self.v2 = self.v2.rotate_left(32);
    }
}

#[cfg(test)]
mod tests {
    use super::{Keys, NodeIdState, NodeMap, sip};
    use crate::NodeId;
    use std::hash::{BuildHasher, Hasher};

    const KEYS: [Keys; 3] = [
        Keys {
            first: 0,
            second: 0,
        },
        Keys {
            first: 0x0706_0504_0302_0100,
            second: 0x0f0e_0d0c_0b0a_0908,
        },
        Keys {
            first: u64::MAX,
            second: 0x9e37_79b9_7f4a_7c15,
        },
    ];

    const WORDS: [u64; 4] = [0, 1, 0x0706_0504_0302_0100, u64::MAX];

    // std exposes only SipHash-2-4 with chosen keys. Matching it checks the key
    // schedule, round function, block order and length block that SipHash-1-3 shares.
    #[test]
    #[allow(deprecated, reason = "the only std SipHash that accepts explicit keys")]
    fn matches_std_siphash_2_4() {
        for keys in KEYS {
            for word in WORDS {
                let mut reference = std::hash::SipHasher::new_with_keys(keys.first, keys.second);
                reference.write(&word.to_le_bytes());
                assert_eq!(sip::<2, 4>(keys, word), reference.finish());
            }
        }
    }

    #[test]
    fn node_id_hashes_one_keyed_word() -> Result<(), crate::ValueError> {
        for keys in KEYS {
            let state = NodeIdState { keys };
            for raw in [0, 1, 65_536, crate::MAX_ID] {
                assert_eq!(state.hash_one(NodeId::new(raw)?), sip::<1, 3>(keys, raw));
            }
        }
        Ok(())
    }

    #[test]
    fn bytes_are_absorbed_as_words() {
        let state = NodeIdState { keys: KEYS[1] };
        let mut bytes = state.build_hasher();
        bytes.write(&[3, 200]);
        let mut words = state.build_hasher();
        words.write_u64(3);
        words.write_u64(200);
        assert_eq!(bytes.finish(), words.finish());
        assert_ne!(bytes.finish(), state.hash_one(3_u64));
    }

    #[test]
    fn tables_draw_distinct_secret_keys() {
        let first = NodeIdState::default();
        let second = NodeIdState::default();
        assert!(first.keys != second.keys);
        assert_eq!(format!("{first:?}"), "NodeIdState { .. }");
    }

    // Through the crate-root exports other crates use: each table gets its own keys,
    // so one id hashes differently in two tables, and no table's `Debug` shows them.
    #[test]
    fn exported_tables_are_keyed_per_table() -> Result<(), crate::ValueError> {
        let id = NodeId::new(42)?;
        let first: crate::NodeMap<u8> = crate::NodeMap::default();
        let second: crate::NodeSet = crate::NodeSet::default();
        assert_ne!(first.hasher().hash_one(id), second.hasher().hash_one(id));
        assert_eq!(first.hasher().hash_one(id), first.hasher().hash_one(id));
        let shown = format!("{:?} {:?}", first.hasher(), second.hasher());
        assert_eq!(shown, "NodeIdState { .. } NodeIdState { .. }");
        Ok(())
    }

    #[test]
    fn maps_find_every_identity() -> Result<(), crate::ValueError> {
        let mut map = NodeMap::default();
        for raw in 0..10_000 {
            map.insert(NodeId::new(raw * 65_537)?, raw);
        }
        for raw in 0..10_000 {
            assert_eq!(map.get(&NodeId::new(raw * 65_537)?), Some(&raw));
        }
        Ok(())
    }
}
