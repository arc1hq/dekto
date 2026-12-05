//! The app's storage in a process: the launch decision over real store directories, the
//! writer thread over a test disk that fails or holds a write when asked, and the quit
//! flush through the production session wiring. Nothing waits on time: each test orders
//! the writer by the writes it sees.
use super::{
    ImageTestDirectory, TestResult,
    stage::{Stage, WATCHDOG},
};
use crate::{
    Outcome, StorageLocation, StorageUnavailable,
    storage::{AppStorage, Disk, STORAGE_STOP_WAIT, Say, Stopped, WriteError, writing},
};
use dekto_storage::{
    Batch, Changes, Entry, FileOperation, HEADER, MAX_PENDING_BYTES, Map, MemoryReason, Opened,
    Storage, Store, StoreError,
};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

/// Every `[storage]` line, without its prefix.
#[derive(Clone, Default)]
struct Said(Arc<Mutex<Vec<String>>>);

impl Said {
    fn say(&self) -> Say {
        let lines = self.0.clone();
        Arc::new(move |text| lines.lock().unwrap().push(text.to_owned()))
    }

    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

/// `<directory>/storage`, which a launch may create.
fn location(directory: &ImageTestDirectory) -> (PathBuf, StorageLocation) {
    let path = directory.0.join("storage");
    (path.clone(), StorageLocation::Directory(path))
}

fn launch(location: &StorageLocation, said: &Said) -> AppStorage {
    AppStorage::launch(location, said.say(), STORAGE_STOP_WAIT).unwrap()
}

fn set(storage: &Storage, key: &str, value: &str) {
    storage.set(&[Entry { key, value }], || false).unwrap();
}

fn get(storage: &Storage, key: &str) -> Option<String> {
    let mut values = storage.get(&[key], || false).unwrap();
    values.pop().unwrap().map(String::from)
}

/// The map a locked open of `path` finds, or a panic naming what it found instead.
fn stored(path: &Path) -> Map {
    match Store::open(path).unwrap() {
        Opened::Locked { map, repair, .. } => {
            assert_eq!(repair, None);
            map
        }
        other => panic!("the store is not free: {other:?}"),
    }
}

/// `key` to `value` for each pair.
fn map(entries: &[(&str, &str)]) -> Map {
    entries
        .iter()
        .map(|&(key, value)| (key.into(), value.into()))
        .collect()
}

/// A batch of `changes` (`None` removes), after a clear if `clear`.
fn changes(clear: bool, changes: &[(&str, Option<&str>)]) -> Batch {
    let changes: Changes = changes
        .iter()
        .map(|&(key, value)| (key.into(), value.map(Into::into)))
        .collect();
    Batch::Changes { clear, changes }
}

/// Writes `pairs` through a writer of its own into the store at `path`, as an earlier run
/// of the app would.
fn written_before(path: &Path, pairs: &[(&str, &str)]) {
    let said = Said::default();
    let app = launch(&StorageLocation::Directory(path.to_owned()), &said);
    for &(key, value) in pairs {
        set(&app.handle(), key, value);
    }
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert_eq!(said.lines(), Vec::<String>::new());
}

#[test]
fn a_launch_without_a_location_keeps_changes_in_memory_and_says_why() {
    let said = Said::default();
    let app = launch(
        &StorageLocation::Unavailable(StorageUnavailable::NoAppId),
        &said,
    );
    let storage = app.handle();
    assert_eq!(storage.memory_reason(), Some(MemoryReason::NoLocation));
    set(&storage, "k", "v");
    assert_eq!(get(&storage, "k").as_deref(), Some("v"));
    assert_eq!(app.stop(), None);
    assert_eq!(
        said.lines(),
        [format!(
            "changes last only as long as this process: {}",
            StorageUnavailable::NoAppId
        )]
    );
}

#[test]
fn a_store_the_launch_finds_is_read_and_written_and_nothing_is_created_unasked() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let (path, location) = location(&directory);
    let said = Said::default();
    let app = launch(&location, &said);
    assert!(app.handle().is_persistent());
    // An app that never writes leaves no directory behind.
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert!(!path.exists());
    written_before(&path, &[("k", "one")]);
    let app = launch(&location, &said);
    let storage = app.handle();
    assert_eq!(get(&storage, "k").as_deref(), Some("one"));
    set(&storage, "k", "two");
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert_eq!(stored(&path), map(&[("k", "two")]));
    assert_eq!(said.lines(), Vec::<String>::new());
    Ok(())
}

#[test]
fn a_store_of_a_newer_format_is_left_untouched() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let (path, location) = location(&directory);
    std::fs::create_dir(&path)?;
    let mut newer = HEADER.to_vec();
    newer[8] = 2;
    newer.extend_from_slice(b"whatever format 2 holds");
    std::fs::write(path.join("data"), &newer)?;
    let said = Said::default();
    let app = launch(&location, &said);
    let storage = app.handle();
    assert_eq!(
        storage.memory_reason(),
        Some(MemoryReason::Newer { format: 2 })
    );
    set(&storage, "k", "v");
    assert_eq!(app.stop(), None);
    assert_eq!(std::fs::read(path.join("data"))?, newer);
    assert_eq!(
        said.lines(),
        [
            "changes last only as long as this process: its storage was written by a newer \
          Dekto (format 2) and is left as it is"
        ]
    );
    Ok(())
}

#[test]
fn a_damaged_store_is_repaired_and_the_line_says_so() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let (path, location) = location(&directory);
    written_before(&path, &[("k", "one")]);
    let data = path.join("data");
    let mut found = std::fs::read(&data)?;
    // The start of a frame whose payload never landed.
    found.extend_from_slice(&[9, 0, 0, 0, 1]);
    std::fs::write(&data, &found)?;
    let said = Said::default();
    let app = launch(&location, &said);
    assert_eq!(get(&app.handle(), "k").as_deref(), Some("one"));
    assert!(app.handle().is_persistent());
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert_eq!(std::fs::read(path.join("data.bad"))?, found);
    assert_eq!(
        said.lines(),
        ["an unfinished write was dropped (1 keys kept); the file as found is data.bad"]
    );
    // Damage that is no unfinished write: a header another program wrote.
    let mut foreign = std::fs::read(&data)?;
    foreign[0] = b'X';
    std::fs::write(&data, &foreign)?;
    let said = Said::default();
    let app = launch(&location, &said);
    assert_eq!(app.handle().keys(|| false)?, Vec::<Box<str>>::new());
    assert_eq!(app.stop(), Some(Stopped::Joined));
    let lines = said.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("the file was damaged ("), "{lines:?}");
    assert!(
        lines[0].ends_with("kept what was readable (0 keys); the file as found is data.bad"),
        "{lines:?}"
    );
    assert_eq!(std::fs::read(path.join("data.bad"))?, foreign);
    Ok(())
}

#[test]
fn a_store_that_cannot_be_opened_keeps_changes_in_memory_and_says_why() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let (path, location) = location(&directory);
    std::fs::create_dir_all(path.join("lock"))?;
    let said = Said::default();
    let app = launch(&location, &said);
    let storage = app.handle();
    assert_eq!(storage.memory_reason(), Some(MemoryReason::NoLocation));
    set(&storage, "k", "v");
    assert_eq!(get(&storage, "k").as_deref(), Some("v"));
    assert_eq!(app.stop(), None);
    let entries: Vec<_> = std::fs::read_dir(&path)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()?;
    assert_eq!(entries, ["lock"]);
    assert_eq!(
        said.lines(),
        [
            "changes last only as long as this process: its storage could not be opened: the \
             storage lock is not a regular file"
        ]
    );
    Ok(())
}

#[test]
fn a_store_another_instance_holds_gives_a_snapshot_in_memory() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let (path, location) = location(&directory);
    written_before(&path, &[("k", "one")]);
    let Opened::Locked { store: other, .. } = Store::open(&path)? else {
        panic!("the store is free")
    };
    let written = std::fs::read(path.join("data"))?;
    let said = Said::default();
    let app = launch(&location, &said);
    let storage = app.handle();
    assert_eq!(storage.memory_reason(), Some(MemoryReason::Busy));
    assert_eq!(get(&storage, "k").as_deref(), Some("one"));
    set(&storage, "k", "two");
    assert_eq!(app.stop(), None);
    drop(other);
    assert_eq!(std::fs::read(path.join("data"))?, written);
    assert_eq!(
        said.lines(),
        [
            "changes last only as long as this process: another instance of the app is using \
          its storage"
        ]
    );
    Ok(())
}

#[test]
fn a_store_another_instance_makes_after_launch_is_left_alone() -> TestResult {
    for (other_keeps_it, line) in [
        (true, "another instance of the app is using its storage"),
        (
            false,
            "another instance of the app created its storage after this one started",
        ),
    ] {
        let directory = ImageTestDirectory::new()?;
        let (path, location) = location(&directory);
        let said = Said::default();
        let app = launch(&location, &said);
        // Found absent at launch; another instance makes it before this one writes.
        let mut other = Store::create(&path)?;
        other.append(
            false,
            &[dekto_storage::Change::Set {
                key: "k",
                value: "theirs",
            }],
        )?;
        let written = std::fs::read(path.join("data"))?;
        let other = other_keeps_it.then_some(other);
        let storage = app.handle();
        set(&storage, "k", "mine");
        // The writer ends at the write it may not make.
        assert_eq!(app.stop(), Some(Stopped::Joined));
        assert!(!storage.is_persistent());
        assert_eq!(get(&storage, "k").as_deref(), Some("mine"));
        assert_eq!(std::fs::read(path.join("data"))?, written);
        assert_eq!(
            said.lines(),
            [format!("changes last only as long as this process: {line}")]
        );
        drop(other);
    }
    Ok(())
}

/// A disk that shows the test each batch and waits for the test to say how the write
/// ends, so the test decides where the writer's turns begin and end.
struct HeldDisk {
    attempts: mpsc::Sender<Batch>,
    results: mpsc::Receiver<Result<(), WriteError>>,
    synced: Arc<AtomicBool>,
    /// Makes the flush at quit fail.
    sync_fails: Arc<AtomicBool>,
}

/// The test's end of a [`HeldDisk`].
struct Hand {
    attempts: mpsc::Receiver<Batch>,
    results: mpsc::Sender<Result<(), WriteError>>,
    synced: Arc<AtomicBool>,
    sync_fails: Arc<AtomicBool>,
}

impl Hand {
    /// The next batch the writer writes; it waits until [`Hand::end`].
    fn attempt(&self) -> Batch {
        self.attempts
            .recv_timeout(WATCHDOG)
            .expect("the writer writes")
    }

    /// Ends the write the writer is in, failing it if `fails`.
    fn end(&self, fails: bool) {
        let result = if fails {
            Err(WriteError::Failed(StoreError::Io {
                operation: FileOperation::WriteFrame,
                error: std::io::Error::other("disk full"),
            }))
        } else {
            Ok(())
        };
        self.results.send(result).unwrap();
    }
}

impl Disk for HeldDisk {
    fn write(&mut self, batch: &Batch) -> Result<(), WriteError> {
        self.attempts.send(batch.clone()).unwrap();
        self.results.recv_timeout(WATCHDOG).unwrap()
    }

    fn sync(&mut self) -> Result<(), StoreError> {
        self.synced.store(true, Ordering::Release);
        if self.sync_fails.load(Ordering::Acquire) {
            return Err(StoreError::Io {
                operation: FileOperation::SyncData,
                error: std::io::Error::other("device gone"),
            });
        }
        Ok(())
    }
}

/// A writer thread over a [`HeldDisk`] for a new, empty persistent store.
fn held() -> (AppStorage, Hand, Said) {
    let (attempt, attempts) = mpsc::channel();
    let (result, results) = mpsc::channel();
    let synced = Arc::new(AtomicBool::new(false));
    let sync_fails = Arc::new(AtomicBool::new(false));
    let disk = HeldDisk {
        attempts: attempt,
        results,
        synced: synced.clone(),
        sync_fails: sync_fails.clone(),
    };
    let said = Said::default();
    let app = writing(Storage::persistent(Map::new()), disk, said.say(), WATCHDOG).unwrap();
    let hand = Hand {
        attempts,
        results: result,
        synced,
        sync_fails,
    };
    (app, hand, said)
}

#[test]
fn a_failed_write_is_kept_and_written_with_the_next_changes() {
    let (app, hand, said) = held();
    let storage = app.handle();
    set(&storage, "a", "1");
    assert_eq!(hand.attempt(), changes(false, &[("a", Some("1"))]));
    hand.end(true);
    set(&storage, "b", "2");
    assert_eq!(
        hand.attempt(),
        changes(false, &[("a", Some("1")), ("b", Some("2"))])
    );
    // While that write is held, a clear makes the kept changes moot.
    storage.clear(|| false).unwrap();
    set(&storage, "c", "3");
    hand.end(true);
    assert_eq!(hand.attempt(), changes(true, &[("c", Some("3"))]));
    hand.end(false);
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert!(hand.synced.load(Ordering::Acquire));
    // No write came without a change to wake the writer, or at quit with nothing left.
    assert!(hand.attempts.try_recv().is_err());
    assert_eq!(
        said.lines(),
        [
            "could not write: appending to data failed: disk full; the changes are kept and \
             written with the next ones",
            "the changes a failed write kept are written now",
        ]
    );
}

#[test]
fn quit_writes_the_changes_made_during_the_last_write_and_flushes() {
    let (app, hand, said) = held();
    let storage = app.handle();
    set(&storage, "a", "1");
    assert_eq!(hand.attempt(), changes(false, &[("a", Some("1"))]));
    set(&storage, "b", "2");
    storage.request_stop();
    hand.end(false);
    assert_eq!(hand.attempt(), changes(false, &[("b", Some("2"))]));
    assert!(!hand.synced.load(Ordering::Acquire));
    hand.end(false);
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert!(hand.synced.load(Ordering::Acquire));
    assert_eq!(said.lines(), Vec::<String>::new());
}

#[test]
fn a_write_that_fails_at_quit_says_so() {
    let (app, hand, said) = held();
    let storage = app.handle();
    set(&storage, "a", "1");
    hand.attempt();
    storage.request_stop();
    hand.end(true);
    assert_eq!(hand.attempt(), changes(false, &[("a", Some("1"))]));
    hand.end(true);
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert_eq!(
        said.lines(),
        [
            "could not write: appending to data failed: disk full; the changes are kept and \
             written with the next ones",
            "could not write the last changes before quitting: appending to data failed: disk full",
        ]
    );
}

#[test]
fn a_flush_that_fails_at_quit_says_so() {
    let (app, hand, said) = held();
    set(&app.handle(), "a", "1");
    hand.attempt();
    hand.end(false);
    hand.sync_fails.store(true, Ordering::Release);
    assert_eq!(app.stop(), Some(Stopped::Joined));
    assert_eq!(
        said.lines(),
        ["could not flush the store before quitting: flushing data failed: device gone"]
    );
}

#[test]
fn a_writer_inside_a_write_at_quit_is_left_to_end_with_the_process() {
    let (attempt, attempts) = mpsc::channel();
    let (result, results) = mpsc::channel();
    let disk = HeldDisk {
        attempts: attempt,
        results,
        synced: Arc::default(),
        sync_fails: Arc::default(),
    };
    let said = Said::default();
    let app = writing(
        Storage::persistent(Map::new()),
        disk,
        said.say(),
        std::time::Duration::ZERO,
    )
    .unwrap();
    set(&app.handle(), "a", "1");
    attempts.recv_timeout(WATCHDOG).unwrap();
    assert_eq!(app.stop(), Some(Stopped::Detached));
    assert_eq!(app.stop(), None);
    assert_eq!(
        said.lines(),
        [
            "the last changes were not written within 0 ms of quitting; the file keeps what \
          was written before"
        ]
    );
    result.send(Ok(())).unwrap();
}

#[test]
fn kept_changes_past_their_limit_become_a_copy_of_the_store() {
    let (app, hand, _said) = held();
    let storage = app.handle();
    set(&storage, "keep", "1");
    assert_eq!(hand.attempt(), changes(false, &[("keep", Some("1"))]));
    // Each turn removes a thousand 1 KiB keys it set, so the kept removals grow by about
    // a megabyte a turn while the store stays small. The turn's two calls are made while
    // the writer is held inside the write before, so it takes them as one batch: a writer
    // left free could take the set alone, and every later write would fall a turn behind.
    let mut turn = 0;
    let copy = loop {
        let keys: Vec<String> = (0..1000)
            .map(|index| format!("{turn:04}{index:04}{}", "k".repeat(1016)))
            .collect();
        let entries: Vec<Entry<'_>> = keys.iter().map(|key| Entry { key, value: "" }).collect();
        storage.set(&entries, || false).unwrap();
        storage.remove(&keys, || false).unwrap();
        hand.end(true);
        let batch = hand.attempt();
        turn += 1;
        if let Batch::Rewrite(_) = batch {
            break batch;
        }
        assert!(
            turn * 1000 * 1088 <= MAX_PENDING_BYTES + 1000 * 1088,
            "{turn}"
        );
    };
    assert_eq!(copy, Batch::Rewrite(map(&[("keep", "1")])));
    assert_eq!(turn, MAX_PENDING_BYTES / (1000 * 1088) + 1);
    set(&storage, "x", "2");
    hand.end(true);
    assert_eq!(
        hand.attempt(),
        Batch::Rewrite(map(&[("keep", "1"), ("x", "2")]))
    );
    hand.end(false);
    assert_eq!(app.stop(), Some(Stopped::Joined));
}

#[test]
fn quit_flushes_what_the_last_session_stored() -> TestResult {
    let directory = ImageTestDirectory::new()?;
    let (path, location) = location(&directory);
    let said = Said::default();
    let mut stage = Stage::open_storage(Rc::new(launch(&location, &said)))?;
    let session =
        stage.load("__dekto.storage({op:'set',keys:['k'],values:['v']});console.log('set');");
    stage.wait(session, "log: set");
    assert_eq!(stage.quit(), Outcome::Success);
    // Busy while a writer that was never stopped still holds the store.
    assert_eq!(stored(&path), map(&[("k", "v")]));
    assert_eq!(said.lines(), Vec::<String>::new());
    Ok(())
}

#[test]
fn the_documented_limits_are_the_constants() -> TestResult {
    use dekto_storage::{
        COMPACT_SLACK_BYTES, ENTRY_OVERHEAD_BYTES, FORMAT, MAX_CALL_BYTES, MAX_ENTRIES,
        MAX_FILE_BYTES, MAX_KEY_BYTES, MAX_STORE_BYTES,
    };
    let doc = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/storage.md");
    let text = std::fs::read_to_string(doc)?;
    // Rows whose first cell is a constant's name and whose second starts with a number.
    let documented: std::collections::BTreeMap<&str, usize> = text
        .lines()
        .filter_map(|line| {
            let mut cells = line.split('|').map(str::trim).skip(1);
            let name = cells.next()?.strip_prefix('`')?.strip_suffix('`')?;
            let value = cells.next()?.split(' ').next()?.replace(',', "");
            Some((name, value.parse().ok()?))
        })
        .collect();
    let constants = [
        ("MAX_KEY_BYTES", MAX_KEY_BYTES),
        ("MAX_STORE_BYTES", MAX_STORE_BYTES),
        ("ENTRY_OVERHEAD_BYTES", ENTRY_OVERHEAD_BYTES),
        ("MAX_ENTRIES", MAX_ENTRIES),
        ("MAX_CALL_BYTES", MAX_CALL_BYTES),
        ("MAX_PENDING_BYTES", MAX_PENDING_BYTES),
        ("COMPACT_SLACK_BYTES", COMPACT_SLACK_BYTES),
        ("MAX_FILE_BYTES", MAX_FILE_BYTES),
        ("FORMAT", usize::try_from(FORMAT)?),
        (
            "STORAGE_STOP_WAIT",
            usize::try_from(STORAGE_STOP_WAIT.as_millis())?,
        ),
    ];
    assert_eq!(documented, constants.into_iter().collect());
    Ok(())
}
