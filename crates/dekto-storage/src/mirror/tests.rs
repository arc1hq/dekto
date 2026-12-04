use proptest::prelude::*;
use proptest::test_runner::RngSeed;

use super::{Batch, Changes, Entry, MemoryReason, Mirror};
use crate::codec::{Map, Replay, encode_frame, replay};
use crate::limits::{
    ENTRY_OVERHEAD_BYTES, MAX_CALL_BYTES, MAX_ENTRIES, MAX_KEY_BYTES, MAX_PENDING_BYTES,
    MAX_STORE_BYTES, Usage,
};
use crate::{HEADER, StorageError};

pub(crate) fn entries<'a>(pairs: &[(&'a str, &'a str)]) -> Vec<Entry<'a>> {
    pairs
        .iter()
        .map(|&(key, value)| Entry { key, value })
        .collect()
}

fn changes_of(pairs: &[(&str, Option<&str>)]) -> Changes {
    pairs
        .iter()
        .map(|&(key, value)| (key.into(), value.map(Into::into)))
        .collect()
}

/// What `map` should be charged against the store limits: its bytes and its entries.
fn charged(map: &Map) -> (usize, usize) {
    let bytes = map
        .iter()
        .map(|(key, value)| Usage::charge(key, value))
        .sum();
    (bytes, map.len())
}

fn counted(usage: Usage) -> (usize, usize) {
    (usage.bytes(), usage.entries())
}

/// What the writer does with a batch: append it as one frame to `file`, or start the file
/// over from the batch when it is a rewrite. `file` starts as [`HEADER`].
pub(crate) fn write_batch(file: &mut Vec<u8>, batch: &Batch) {
    if let Batch::Rewrite(_) = batch {
        file.truncate(HEADER.len());
    }
    if !batch.is_empty() {
        encode_frame(file, batch.clears(), batch.changes()).unwrap();
    }
}

/// The map a store file written by [`write_batch`] replays to.
pub(crate) fn replayed(file: &[u8]) -> Map {
    let Replay::Read(replayed) = replay(file) else {
        panic!("this crate's format");
    };
    assert_eq!(replayed.ending, crate::Ending::Clean);
    replayed.map
}

fn pending(mirror: &Mirror) -> &super::Pending {
    match &mirror.mode {
        super::Mode::Persistent(pending) => pending,
        super::Mode::Memory(_) => panic!("a persistent mirror"),
    }
}

/// The mirror's state: what it serves, what that is charged, and nothing out of step.
fn assert_consistent(mirror: &Mirror) {
    assert_eq!(counted(mirror.usage), charged(&mirror.map));
}

#[test]
fn every_call_sees_every_earlier_change() {
    let mut mirror = Mirror::persistent(Map::new());
    assert_eq!(mirror.get(&["a"]), Ok(vec![None]));
    mirror.set(&entries(&[("a", "1"), ("b", "2")])).unwrap();
    assert_eq!(
        mirror.get(&["b", "a", "c", "a"]),
        Ok(vec![
            Some("2".into()),
            Some("1".into()),
            None,
            Some("1".into())
        ])
    );
    mirror.set(&entries(&[("a", "3")])).unwrap();
    mirror.remove(&["b", "never-set"]).unwrap();
    assert_eq!(mirror.get(&["a", "b"]), Ok(vec![Some("3".into()), None]));
    assert_eq!(mirror.keys(), vec![Box::from("a")]);
    assert_eq!(mirror.clear(), Map::from([("a".into(), "3".into())]));
    assert_eq!(mirror.get(&["a"]), Ok(vec![None]));
    assert_eq!(mirror.keys(), Vec::<Box<str>>::new());
    assert_consistent(&mirror);
}

#[test]
fn a_key_named_twice_keeps_its_last_value_and_is_charged_for_that_alone() {
    let mut mirror = Mirror::persistent(Map::new());
    // The first value alone would pass the store limit; only the last one is stored.
    let huge = "v".repeat(MAX_STORE_BYTES - 40);
    mirror
        .set(&entries(&[("k", &huge), ("other", "o"), ("k", "small")]))
        .unwrap();
    assert_eq!(
        mirror.map,
        Map::from([("k".into(), "small".into()), ("other".into(), "o".into())])
    );
    assert_consistent(&mirror);
    assert_eq!(
        mirror.take(),
        Batch::Changes {
            clear: false,
            changes: changes_of(&[("k", Some("small")), ("other", Some("o"))]),
        }
    );
}

#[test]
fn a_set_that_would_break_a_limit_applies_and_records_nothing() {
    let mut mirror = Mirror::persistent(Map::from([("kept".into(), "1".into())]));
    let before = mirror.map.clone();
    let too_big = "v".repeat(MAX_STORE_BYTES - 100);
    // The first pair alone fits; the call as a whole does not.
    assert_eq!(
        mirror.set(&entries(&[("a", "fits"), ("kept", "2"), ("b", &too_big)])),
        Err(StorageError::StoreFull {
            bytes: Usage::charge("kept", "2")
                + Usage::charge("a", "fits")
                + Usage::charge("b", &too_big)
        })
    );
    assert_eq!(mirror.map, before);
    assert_consistent(&mirror);
    assert!(!mirror.has_pending());
    assert_eq!(mirror.take(), Batch::empty());

    let names: Vec<String> = (0..=MAX_ENTRIES).map(|index| index.to_string()).collect();
    let pairs: Vec<Entry<'_>> = names.iter().map(|key| Entry { key, value: "" }).collect();
    // `kept` is live too, so MAX_ENTRIES new keys already pass the limit by two.
    assert_eq!(
        mirror.set(&pairs),
        Err(StorageError::TooManyKeys {
            entries: MAX_ENTRIES + 2
        })
    );
    assert_eq!(mirror.map, before);
    assert_eq!(mirror.take(), Batch::empty());
}

#[test]
fn the_store_limits_hold_at_their_edges() {
    let mut mirror = Mirror::persistent(Map::new());
    let exact = "v".repeat(MAX_STORE_BYTES - Usage::charge("k", ""));
    mirror.set(&entries(&[("k", &exact)])).unwrap();
    assert_eq!(mirror.usage.bytes(), MAX_STORE_BYTES);
    // A full store still takes a value no longer than the one it replaces, and a removal.
    let same_length = "w".repeat(exact.len());
    mirror.set(&entries(&[("k", &same_length)])).unwrap();
    assert_eq!(
        mirror.set(&entries(&[("x", "")])),
        Err(StorageError::StoreFull {
            bytes: MAX_STORE_BYTES + Usage::charge("x", "")
        })
    );
    let one_more = format!("{same_length}w");
    assert_eq!(
        mirror.set(&entries(&[("k", &one_more)])),
        Err(StorageError::StoreFull {
            bytes: MAX_STORE_BYTES + 1
        })
    );
    mirror.remove(&["k"]).unwrap();
    assert_eq!(mirror.usage, Usage::default());

    let names: Vec<String> = (0..MAX_ENTRIES).map(|index| index.to_string()).collect();
    let pairs: Vec<Entry<'_>> = names.iter().map(|key| Entry { key, value: "" }).collect();
    mirror.set(&pairs).unwrap();
    assert_eq!(mirror.usage.entries(), MAX_ENTRIES);
    assert_eq!(
        mirror.set(&entries(&[("one more", "")])),
        Err(StorageError::TooManyKeys {
            entries: MAX_ENTRIES + 1
        })
    );
    // Replacing a live key adds no entry.
    mirror.set(&entries(&[("0", "new")])).unwrap();
    assert_consistent(&mirror);
}

#[test]
fn keys_and_calls_over_their_limits_are_too_large_and_change_nothing() {
    let mut mirror = Mirror::persistent(Map::new());
    let longest = "k".repeat(MAX_KEY_BYTES);
    let too_long = "k".repeat(MAX_KEY_BYTES + 1);
    mirror.set(&entries(&[(&longest, "v")])).unwrap();
    assert_eq!(mirror.get(&[&longest]), Ok(vec![Some("v".into())]));
    mirror.take();
    let refused = Err(StorageError::KeyTooLarge {
        bytes: MAX_KEY_BYTES + 1,
    });
    assert_eq!(
        mirror.set(&entries(&[("a", "1"), (&too_long, "v")])),
        refused
    );
    assert_eq!(
        mirror.remove(&[longest.as_str(), too_long.as_str()]),
        refused
    );
    assert_eq!(mirror.get(&[&too_long]).map(|_| ()), refused);
    assert_eq!(
        mirror.map,
        Map::from([(longest.as_str().into(), "v".into())])
    );
    assert_eq!(mirror.take(), Batch::empty());

    // A call counts its keys and values together.
    let half = "v".repeat(MAX_CALL_BYTES / 2);
    assert_eq!(
        mirror.set(&entries(&[("a", &half), ("b", &half)])),
        Err(StorageError::CallTooLarge {
            bytes: MAX_CALL_BYTES + 2
        })
    );
    let keys: Vec<&str> =
        std::iter::repeat_n(longest.as_str(), MAX_CALL_BYTES / MAX_KEY_BYTES + 1).collect();
    assert_eq!(
        mirror.remove(&keys),
        Err(StorageError::CallTooLarge {
            bytes: MAX_CALL_BYTES + MAX_KEY_BYTES
        })
    );
    assert_eq!(
        mirror.map,
        Map::from([(longest.as_str().into(), "v".into())])
    );
    assert_eq!(mirror.take(), Batch::empty());
}

#[test]
fn a_get_counts_the_values_it_copies_against_the_call_limit() {
    let value = "v".repeat(MAX_STORE_BYTES / 2);
    let mirror = Mirror::persistent(Map::from([("k".into(), value.as_str().into())]));
    assert_eq!(mirror.get(&["k"]), Ok(vec![Some(value.as_str().into())]));
    // Each name copies the value again, and two copies with their keys pass the limit.
    assert_eq!(
        mirror.get(&["k", "k"]),
        Err(StorageError::CallTooLarge {
            bytes: 2 + 2 * value.len()
        })
    );
}

#[test]
fn keys_come_in_code_point_order() {
    let mut mirror = Mirror::persistent(Map::new());
    let keys = [
        "\u{10000}",
        "\u{FFFF}",
        "\u{E000}",
        "b",
        "a\0",
        "a",
        "",
        "\u{7FF}",
    ];
    let pairs: Vec<Entry<'_>> = keys.iter().map(|&key| Entry { key, value: key }).collect();
    mirror.set(&pairs).unwrap();
    // JavaScript's default sort compares UTF-16 code units, and would put U+10000 (a
    // surrogate pair) before U+E000.
    assert_eq!(
        mirror.keys(),
        [
            "",
            "a",
            "a\0",
            "b",
            "\u{7FF}",
            "\u{E000}",
            "\u{FFFF}",
            "\u{10000}"
        ]
        .map(Box::<str>::from)
        .to_vec()
    );
}

#[test]
fn pending_changes_keep_each_keys_newest_change() {
    let mut mirror = Mirror::persistent(Map::from([("old".into(), "o".into())]));
    mirror.set(&entries(&[("a", "1")])).unwrap();
    mirror.set(&entries(&[("a", "2"), ("b", "b")])).unwrap();
    mirror.remove(&["b", "old", "absent"]).unwrap();
    mirror.set(&entries(&[("old", "back")])).unwrap();
    mirror.remove(&["old"]).unwrap();
    assert_eq!(
        pending(&mirror).bytes,
        Usage::charge("a", "2") + Usage::charge("b", "") + Usage::charge("old", "")
    );
    assert_eq!(
        mirror.take(),
        Batch::Changes {
            clear: false,
            changes: changes_of(&[("a", Some("2")), ("b", None), ("old", None)]),
        }
    );
    assert_eq!(pending(&mirror).bytes, 0);
    assert_eq!(mirror.take(), Batch::empty());
    assert!(Batch::empty().is_empty());
}

#[test]
fn a_change_that_leaves_the_map_as_it_was_records_nothing() {
    let mut mirror = Mirror::persistent(Map::from([("a".into(), "1".into())]));
    mirror.set(&entries(&[("a", "1")])).unwrap();
    assert!(!mirror.has_pending());
    mirror.remove(&["absent"]).unwrap();
    assert!(!mirror.has_pending());
    assert_eq!(mirror.clear(), Map::from([("a".into(), "1".into())]));
    mirror.take();
    assert_eq!(mirror.clear(), Map::new());
    assert!(!mirror.has_pending());
    assert_eq!(mirror.take(), Batch::empty());
}

#[test]
fn a_clear_drops_the_changes_before_it_and_keeps_the_ones_after() {
    let mut mirror = Mirror::persistent(Map::from([("disk".into(), "d".into())]));
    mirror.set(&entries(&[("a", "1"), ("b", "2")])).unwrap();
    mirror.remove(&["disk"]).unwrap();
    mirror.clear();
    assert_eq!(pending(&mirror).bytes, 0);
    mirror.set(&entries(&[("c", "3")])).unwrap();
    mirror.remove(&["c"]).unwrap();
    mirror.set(&entries(&[("d", "4")])).unwrap();
    let batch = mirror.take();
    assert_eq!(
        batch,
        Batch::Changes {
            clear: true,
            changes: changes_of(&[("c", None), ("d", Some("4"))]),
        }
    );
    assert!(batch.clears());
    let mut file = HEADER.to_vec();
    write_batch(
        &mut file,
        &Batch::Rewrite(Map::from([
            ("disk".into(), "d".into()),
            ("a".into(), "x".into()),
        ])),
    );
    write_batch(&mut file, &batch);
    assert_eq!(replayed(&file), Map::from([("d".into(), "4".into())]));
    assert_eq!(mirror.take(), Batch::empty());
}

#[test]
fn pending_changes_past_their_limit_become_one_rewrite_of_the_map() {
    let mut mirror = Mirror::persistent(Map::new());
    mirror.set(&entries(&[("kept", "k")])).unwrap();
    mirror.take();
    // Each round leaves one pending removal of a distinct key, charged 1,024 bytes.
    let round = 1024;
    let key_bytes = round - ENTRY_OVERHEAD_BYTES;
    assert_eq!(MAX_PENDING_BYTES % round, 0);
    let rounds = MAX_PENDING_BYTES / round;
    let key = |index: usize| format!("{index:0>key_bytes$}");
    for index in 0..rounds {
        let key = key(index);
        mirror.set(&entries(&[(&key, "")])).unwrap();
        mirror.remove(&[&key]).unwrap();
    }
    assert_eq!(pending(&mirror).bytes, MAX_PENDING_BYTES);
    assert!(!pending(&mirror).rewrite);

    let last = key(rounds);
    mirror.set(&entries(&[(&last, "")])).unwrap();
    assert!(pending(&mirror).rewrite);
    assert!(pending(&mirror).changes.is_empty());
    assert_eq!(pending(&mirror).bytes, 0);
    // Until the writer takes the rewrite, changes go to the map alone.
    mirror.remove(&[&last]).unwrap();
    mirror.set(&entries(&[("late", "l")])).unwrap();
    mirror.clear();
    mirror.set(&entries(&[("later", "l")])).unwrap();
    assert!(pending(&mirror).changes.is_empty());
    assert!(!pending(&mirror).clear);

    let batch = mirror.take();
    assert_eq!(
        batch,
        Batch::Rewrite(Map::from([("later".into(), "l".into())]))
    );
    assert!(batch.clears());
    assert!(!batch.is_empty());
    assert!(!Batch::Rewrite(Map::new()).is_empty());
    assert_eq!(mirror.take(), Batch::empty());
    mirror.set(&entries(&[("after", "a")])).unwrap();
    assert_eq!(
        mirror.take(),
        Batch::Changes {
            clear: false,
            changes: changes_of(&[("after", Some("a"))]),
        }
    );
}

#[test]
fn a_memory_mirror_serves_calls_and_records_nothing() {
    let mut mirror = Mirror::memory(
        MemoryReason::Busy,
        Map::from([("snapshot".into(), "s".into())]),
    );
    assert_eq!(mirror.memory_reason(), Some(MemoryReason::Busy));
    assert_eq!(mirror.get(&["snapshot"]), Ok(vec![Some("s".into())]));
    mirror.set(&entries(&[("a", "1")])).unwrap();
    mirror.remove(&["snapshot"]).unwrap();
    assert_eq!(mirror.map, Map::from([("a".into(), "1".into())]));
    assert!(!mirror.has_pending());
    assert_eq!(mirror.take(), Batch::empty());
    mirror.clear();
    assert!(!mirror.has_pending());
    assert_eq!(mirror.take(), Batch::empty());
    assert_consistent(&mirror);
}

#[test]
fn stop_persisting_drops_pending_changes_and_keeps_the_map() {
    let mut mirror = Mirror::persistent(Map::new());
    assert_eq!(mirror.memory_reason(), None);
    mirror.set(&entries(&[("a", "1")])).unwrap();
    mirror.stop_persisting(MemoryReason::Appeared);
    assert_eq!(mirror.memory_reason(), Some(MemoryReason::Appeared));
    assert!(!mirror.has_pending());
    assert_eq!(mirror.take(), Batch::empty());
    mirror.set(&entries(&[("b", "2")])).unwrap();
    assert_eq!(mirror.take(), Batch::empty());
    assert_eq!(
        mirror.map,
        Map::from([("a".into(), "1".into()), ("b".into(), "2".into())])
    );
    mirror.stop_persisting(MemoryReason::Busy);
    assert_eq!(mirror.memory_reason(), Some(MemoryReason::Appeared));
}

#[test]
fn a_starting_map_is_charged_against_the_limits() {
    let value = "v".repeat(MAX_STORE_BYTES - Usage::charge("k", ""));
    let mut mirror = Mirror::persistent(Map::from([("k".into(), value.as_str().into())]));
    assert_eq!(mirror.usage.bytes(), MAX_STORE_BYTES);
    assert_eq!(
        mirror.set(&entries(&[("x", "")])),
        Err(StorageError::StoreFull {
            bytes: MAX_STORE_BYTES + Usage::charge("x", "")
        })
    );
    let mirror = Mirror::memory(
        MemoryReason::NoLocation,
        Map::from([("k".into(), value.as_str().into())]),
    );
    assert_eq!(mirror.usage.bytes(), MAX_STORE_BYTES);
}

#[test]
fn a_batch_lists_its_changes_in_key_order_for_the_encoder() {
    let batch = Batch::Changes {
        clear: false,
        changes: changes_of(&[("b", None), ("a", Some("1"))]),
    };
    assert_eq!(
        batch.changes().collect::<Vec<_>>(),
        vec![
            crate::Change::Set {
                key: "a",
                value: "1"
            },
            crate::Change::Remove { key: "b" }
        ]
    );
    let rewrite = Batch::Rewrite(Map::from([
        ("z".into(), "26".into()),
        ("y".into(), "25".into()),
    ]));
    assert_eq!(
        rewrite.changes().collect::<Vec<_>>(),
        vec![
            crate::Change::Set {
                key: "y",
                value: "25"
            },
            crate::Change::Set {
                key: "z",
                value: "26"
            }
        ]
    );
}

#[derive(Debug, Clone)]
enum Op {
    Set(Vec<(&'static str, &'static str)>),
    Remove(Vec<&'static str>),
    Clear,
    Take,
}

fn op() -> impl Strategy<Value = Op> {
    let key = prop::sample::select(vec!["", "a", "b", "a\0", "\u{E000}", "\u{10000}"]);
    let value = prop::sample::select(vec!["", "1", "22", "\u{1F600}"]);
    prop_oneof![
        4 => prop::collection::vec((key.clone(), value), 0..4).prop_map(Op::Set),
        2 => prop::collection::vec(key, 0..3).prop_map(Op::Remove),
        1 => Just(Op::Clear),
        2 => Just(Op::Take),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: RngSeed::Fixed(0x6b76_3221),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// The pending changes keep their invariant: what the writer has taken, plus what is
    /// pending, is the map; and the map is what applying every call in order gives.
    #[test]
    fn the_writer_view_plus_pending_changes_is_the_map(ops in prop::collection::vec(op(), 0..40)) {
        let mut mirror = Mirror::persistent(Map::new());
        let mut model = Map::new();
        let mut file = HEADER.to_vec();
        for op in ops {
            match op {
                Op::Set(pairs) => {
                    mirror.set(&entries(&pairs)).unwrap();
                    for (key, value) in pairs {
                        model.insert(key.into(), value.into());
                    }
                }
                Op::Remove(keys) => {
                    mirror.remove(&keys).unwrap();
                    for key in keys {
                        model.remove(key);
                    }
                }
                Op::Clear => {
                    mirror.clear();
                    model.clear();
                }
                Op::Take => {
                    write_batch(&mut file, &mirror.take());
                    prop_assert_eq!(&replayed(&file), &model);
                }
            }
            prop_assert_eq!(&mirror.map, &model);
            prop_assert_eq!(counted(mirror.usage), charged(&model));
        }
        write_batch(&mut file, &mirror.take());
        prop_assert_eq!(&replayed(&file), &model);
        prop_assert!(!mirror.has_pending());
    }
}
