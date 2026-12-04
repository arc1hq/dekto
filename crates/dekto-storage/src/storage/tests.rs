use std::cell::Cell;
use std::sync::TryLockError;
use std::sync::mpsc;
use std::thread;

use super::{CallError, Storage, Turn};
use crate::codec::Map;
use crate::mirror::tests::{entries, replayed, write_batch};
use crate::{Batch, HEADER, MAX_KEY_BYTES, MemoryReason, StorageError};

const fn shared_across_threads<T: Send + Sync + Clone>() {}
const _: () = shared_across_threads::<Storage>();

fn running() -> bool {
    false
}

/// Every key and its value, read through the handle.
fn contents(storage: &Storage) -> Map {
    let keys = storage.keys(running).unwrap();
    let values = storage.get(&keys, running).unwrap();
    keys.into_iter()
        .zip(values)
        .map(|(key, value)| (key, value.unwrap()))
        .collect()
}

#[test]
fn error_codes_are_stable() {
    assert_eq!(CallError::Stopped.code(), "stopped");
    assert_eq!(
        CallError::from(StorageError::StoreFull { bytes: 1 }).code(),
        "storage_full"
    );
    assert_eq!(
        CallError::from(StorageError::KeyTooLarge { bytes: 1 }).code(),
        "too_large"
    );
    assert_eq!(
        CallError::Stopped.to_string(),
        "the calling session has stopped"
    );
    assert_eq!(
        CallError::from(StorageError::KeyTooLarge { bytes: 1025 }).to_string(),
        "a key of 1025 bytes is longer than 1024 bytes"
    );
}

#[test]
fn an_interrupted_call_is_refused_under_the_lock_before_anything_changes() {
    let storage = Storage::persistent(Map::from([("a".into(), "1".into())]));
    let checks = Cell::new(0);
    let interrupted = || {
        checks.set(checks.get() + 1);
        // The hook runs while the call holds the store's lock.
        assert!(matches!(
            storage.shared.state.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        true
    };
    let too_long = "k".repeat(MAX_KEY_BYTES + 1);
    assert_eq!(
        storage.set(&entries(&[("b", "2"), (&too_long, "")]), interrupted),
        Err(CallError::Stopped)
    );
    assert_eq!(storage.remove(&["a"], interrupted), Err(CallError::Stopped));
    assert_eq!(storage.clear(interrupted), Err(CallError::Stopped));
    assert_eq!(storage.get(&["a"], interrupted), Err(CallError::Stopped));
    assert_eq!(storage.keys(interrupted), Err(CallError::Stopped));
    assert_eq!(checks.get(), 5);
    assert_eq!(contents(&storage), Map::from([("a".into(), "1".into())]));
    assert_eq!(storage.take(), Batch::empty());
}

#[test]
fn calls_report_the_limit_they_break() {
    let storage = Storage::persistent(Map::new());
    let too_long = "k".repeat(MAX_KEY_BYTES + 1);
    let refused = Err(CallError::Refused(StorageError::KeyTooLarge {
        bytes: MAX_KEY_BYTES + 1,
    }));
    assert_eq!(storage.set(&entries(&[(&too_long, "")]), running), refused);
    assert_eq!(storage.remove(&[&too_long], running), refused);
    assert_eq!(storage.get(&[&too_long], running).map(|_| ()), refused);
    assert_eq!(storage.take(), Batch::empty());
}

#[test]
fn a_persistent_store_hands_its_changes_to_the_writer() {
    let storage = Storage::persistent(Map::from([("disk".into(), "d".into())]));
    assert!(storage.is_persistent());
    assert_eq!(storage.memory_reason(), None);
    storage.set(&entries(&[("a", "1")]), running).unwrap();
    let mut file = HEADER.to_vec();
    write_batch(
        &mut file,
        &Batch::Rewrite(Map::from([("disk".into(), "d".into())])),
    );
    let turn = storage.wait();
    assert!(!turn.last);
    write_batch(&mut file, &turn.batch);
    storage.clear(running).unwrap();
    storage.set(&entries(&[("b", "2")]), running).unwrap();
    write_batch(&mut file, &storage.take());
    assert_eq!(replayed(&file), Map::from([("b".into(), "2".into())]));
    assert_eq!(storage.take(), Batch::empty());

    storage.remove(&["b"], running).unwrap();
    storage.request_stop();
    let turn = storage.wait();
    assert!(turn.last);
    write_batch(&mut file, &turn.batch);
    assert_eq!(replayed(&file), Map::new());
    // A stopped store still answers, and a wait after the stop does not block.
    storage.set(&entries(&[("late", "l")]), running).unwrap();
    assert_eq!(contents(&storage), Map::from([("late".into(), "l".into())]));
    assert!(storage.wait().last);
}

#[test]
fn a_memory_store_serves_calls_and_gives_the_writer_nothing() {
    let storage = Storage::memory(
        MemoryReason::Busy,
        Map::from([("snapshot".into(), "s".into())]),
    );
    assert!(!storage.is_persistent());
    assert_eq!(storage.memory_reason(), Some(MemoryReason::Busy));
    assert_eq!(
        storage.get(&["snapshot"], running),
        Ok(vec![Some("s".into())])
    );
    storage.set(&entries(&[("a", "1")]), running).unwrap();
    storage.clear(running).unwrap();
    storage.set(&entries(&[("b", "2")]), running).unwrap();
    assert_eq!(contents(&storage), Map::from([("b".into(), "2".into())]));
    assert_eq!(storage.take(), Batch::empty());
    // Nothing will ever be pending, so the writer's wait returns at once as the last.
    assert_eq!(
        storage.wait(),
        Turn {
            batch: Batch::empty(),
            last: true
        }
    );
    assert_eq!(
        format!("{storage:?}"),
        "Storage { memory_reason: Some(Busy), .. }"
    );
}

#[test]
fn stop_persisting_keeps_the_values_and_ends_the_writer() {
    let storage = Storage::persistent(Map::new());
    storage.set(&entries(&[("a", "1")]), running).unwrap();
    storage.stop_persisting(MemoryReason::Appeared);
    assert!(!storage.is_persistent());
    assert_eq!(storage.memory_reason(), Some(MemoryReason::Appeared));
    assert_eq!(
        storage.wait(),
        Turn {
            batch: Batch::empty(),
            last: true
        }
    );
    storage.set(&entries(&[("b", "2")]), running).unwrap();
    assert_eq!(storage.take(), Batch::empty());
    assert_eq!(
        contents(&storage),
        Map::from([("a".into(), "1".into()), ("b".into(), "2".into())])
    );
    storage.stop_persisting(MemoryReason::Busy);
    assert_eq!(storage.memory_reason(), Some(MemoryReason::Appeared));
}

#[test]
fn a_waiting_writer_wakes_for_a_change_and_for_the_flip() {
    let storage = Storage::persistent(Map::new());
    let (waiting, about_to_wait) = mpsc::channel();
    let writer = thread::spawn({
        let storage = storage.clone();
        move || {
            let mut turns = Vec::new();
            for _ in 0..2 {
                waiting.send(()).unwrap();
                turns.push(storage.wait());
            }
            turns
        }
    });
    // Each change comes after the writer said it is about to wait, so it most likely finds
    // the writer blocked; a turn already due would be seen without a wake-up either way.
    about_to_wait.recv().unwrap();
    storage.set(&entries(&[("a", "1")]), running).unwrap();
    about_to_wait.recv().unwrap();
    storage.stop_persisting(MemoryReason::Appeared);
    let turns = writer.join().unwrap();
    assert_eq!(
        turns,
        vec![
            Turn {
                batch: Batch::Changes {
                    clear: false,
                    changes: [("a".into(), Some("1".into()))].into_iter().collect(),
                },
                last: false,
            },
            Turn {
                batch: Batch::empty(),
                last: true,
            },
        ]
    );
}

/// The `round`-th call of the JS thread in the two-thread test, applied to `model` too.
fn call(storage: &Storage, model: &mut Map, round: usize) {
    let key = format!("k{}", round % 37);
    let value = round.to_string();
    if round % 101 == 100 {
        storage.clear(running).unwrap();
        model.clear();
    } else if round % 3 == 2 {
        storage.remove(&[&key], running).unwrap();
        model.remove(key.as_str());
    } else {
        let other = format!("k{}", (round * 7) % 37);
        storage
            .set(&entries(&[(&key, &value), (&other, &value)]), running)
            .unwrap();
        model.insert(key.as_str().into(), value.as_str().into());
        model.insert(other.as_str().into(), value.as_str().into());
    }
}

#[test]
fn a_writer_thread_takes_every_change_a_js_thread_makes() {
    let storage = Storage::persistent(Map::from([("disk".into(), "d".into())]));
    let writer = thread::spawn({
        let storage = storage.clone();
        move || {
            let mut file = HEADER.to_vec();
            write_batch(
                &mut file,
                &Batch::Rewrite(Map::from([("disk".into(), "d".into())])),
            );
            loop {
                let turn = storage.wait();
                write_batch(&mut file, &turn.batch);
                if turn.last {
                    return file;
                }
            }
        }
    });
    let js = thread::spawn({
        let storage = storage.clone();
        move || {
            let mut model = Map::from([("disk".into(), "d".into())]);
            for round in 0..5_000 {
                call(&storage, &mut model, round);
            }
            model
        }
    });
    let model = js.join().unwrap();
    storage.request_stop();
    let file = writer.join().unwrap();
    assert_eq!(contents(&storage), model);
    assert_eq!(replayed(&file), model);
}

#[test]
fn concurrent_calls_apply_whole_and_in_some_order() {
    let storage = Storage::persistent(Map::new());
    let rounds = 2_000;
    let threads: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|name| {
            let storage = storage.clone();
            thread::spawn(move || {
                for round in 0..rounds {
                    let value = format!("{name}{round}");
                    storage
                        .set(&entries(&[("x", &value), ("y", &value)]), running)
                        .unwrap();
                    let read = storage.get(&["x", "y"], running).unwrap();
                    assert_eq!(read[0], read[1], "a set applies whole");
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    let read = storage.get(&["x", "y"], running).unwrap();
    assert_eq!(read[0], read[1]);
    let last = read[0].as_deref().unwrap();
    assert!(
        last == format!("a{}", rounds - 1) || last == format!("b{}", rounds - 1),
        "{last}"
    );
    let mut file = HEADER.to_vec();
    write_batch(&mut file, &storage.take());
    assert_eq!(replayed(&file), contents(&storage));
}
