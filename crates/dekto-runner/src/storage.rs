//! The app's key-value storage for the whole process: the choice made at launch, on the
//! main thread before the window opens, of where changes go; the writer thread that puts
//! them on disk; and the flush at quit. Every session's JS calls the one [`Storage`]
//! handle, so a `dekto dev` reload or an update replacement sees every earlier change, and
//! nothing here runs per session.
//!
//! What the process cannot keep past its end, it keeps in memory: the handle then reports
//! itself not persistent and one `[storage]` line on stderr says why. Nothing about it is
//! JS-visible apart from `persistent`, and nothing here prints to stdout, which is the line
//! protocol under `--dev`.
#[cfg(unix)]
mod writer;

use crate::StorageLocation;
use dekto_storage::{Map, MemoryReason, Storage};
use dekto_thread::ThreadGroup;
use std::{cell::RefCell, sync::Arc, time::Duration};

/// How long a quit waits for the writer to write the last changes and flush them to
/// storage. The runner exits from its own quit callback on macOS, before GPUI's timed wait,
/// so this is the runner's own budget, not GPUI's.
pub(crate) const STORAGE_STOP_WAIT: Duration = Duration::from_secs(1);

/// The start of the line for a store that keeps its changes in memory only; the reason
/// follows.
const MEMORY_ONLY: &str = "changes last only as long as this process: ";

/// Receives the text of each `[storage]` line, without the prefix: [`stderr`] outside
/// tests. Called on the main thread and the writer's.
pub(crate) type Say = Arc<dyn Fn(&str) + Send + Sync>;

/// Prints each line on stderr as `[storage] <text>`.
pub(crate) fn stderr() -> Say {
    Arc::new(|text| eprintln!("[storage] {text}"))
}

/// The process's app storage: the handle every session's JS calls, and the writer thread
/// that writes its changes, if it has one. Main thread only.
pub(crate) struct AppStorage {
    storage: Storage,
    /// The writer thread, alone in its group; `None` once stopped, and for a store that
    /// keeps its changes in memory.
    writer: RefCell<Option<ThreadGroup>>,
    /// What [`AppStorage::stop`] gives the writer.
    wait: Duration,
    say: Say,
}

/// What [`AppStorage::stop`] did with the writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stopped {
    /// It wrote the last changes, flushed them and ended within the wait, and was joined.
    Joined,
    /// It was still writing when the wait ran out, and is left to end with the process.
    Detached,
}

impl AppStorage {
    /// A store that keeps its changes in memory and says nothing: what a process gets
    /// when nothing launched storage for it.
    pub(crate) fn memory() -> Self {
        Self::in_memory(MemoryReason::NoLocation, Map::new(), Arc::new(|_| {}))
    }

    /// The storage `location` gives, decided now: in memory, with one line saying why,
    /// when there is no location, the store is another instance's, a newer Dekto wrote it
    /// or it cannot be opened; otherwise the store's data, with a writer thread named
    /// `dekto-storage` that owns the store directory and writes each batch of changes.
    /// A store the open repaired says so in one line. A quit gives the writer `wait`.
    ///
    /// # Errors
    /// The error of a writer thread that could not start.
    pub(crate) fn launch(
        location: &StorageLocation,
        say: Say,
        wait: Duration,
    ) -> std::io::Result<Self> {
        match location {
            StorageLocation::Unavailable(why) => {
                say(&format!("{MEMORY_ONLY}{why}"));
                Ok(Self::in_memory(MemoryReason::NoLocation, Map::new(), say))
            }
            #[cfg(unix)]
            StorageLocation::Directory(path) => writer::open(path, say, wait),
            #[cfg(not(unix))]
            StorageLocation::Directory(_) => {
                let _ = wait;
                say(&format!("{MEMORY_ONLY}this platform has no store"));
                Ok(Self::in_memory(MemoryReason::NoLocation, Map::new(), say))
            }
        }
    }

    fn in_memory(reason: MemoryReason, map: Map, say: Say) -> Self {
        Self {
            storage: Storage::memory(reason, map),
            writer: RefCell::new(None),
            wait: Duration::ZERO,
            say,
        }
    }

    /// The handle a session's JS calls; every session gets the same store.
    pub(crate) fn handle(&self) -> Storage {
        self.storage.clone()
    }

    /// Stops the writer, the first time, once the last session's JS thread has ended: it
    /// writes every change made so far, flushes the store to storage and releases it.
    /// Waits for that at most the launch's wait; a writer still inside a write is left to
    /// end with the process, which says so in one line, and the file then holds what was
    /// written before. `None` if there was no writer, or it was already stopped. JS can
    /// still change the store afterwards; nothing writes those changes.
    pub(crate) fn stop(&self) -> Option<Stopped> {
        let writer = self.writer.borrow_mut().take()?;
        self.storage.request_stop();
        let stopped = writer.stop(self.wait);
        debug_assert_eq!(stopped.joined + stopped.detached, 1, "one writer thread");
        if stopped.detached == 0 {
            // It has written, flushed and dropped the store; a panic in it has nobody left
            // to report to.
            return Some(Stopped::Joined);
        }
        (self.say)(&format!(
            "the last changes were not written within {} ms of quitting; the file keeps \
             what was written before",
            self.wait.as_millis()
        ));
        Some(Stopped::Detached)
    }
}

#[cfg(unix)]
pub(crate) use writer::Disk;
#[cfg(all(test, unix))]
pub(crate) use writer::WriteError;

/// Starts the writer thread `dekto-storage`, which writes `storage`'s changes to `disk`
/// until [`AppStorage::stop`], and gives it `wait` to end.
#[cfg(unix)]
pub(crate) fn writing(
    storage: Storage,
    disk: impl Disk + Send + 'static,
    say: Say,
    wait: Duration,
) -> std::io::Result<AppStorage> {
    let handle = storage.clone();
    let lines = say.clone();
    let mut group = ThreadGroup::new();
    // The group hears that the writer ended only once the closure has dropped `disk`, so
    // the store's lock is released before a quit joins it.
    group.spawn(
        std::thread::Builder::new().name("dekto-storage".into()),
        move || {
            let mut disk = disk;
            writer::write(&handle, &mut disk, &lines);
        },
    )?;
    Ok(AppStorage {
        storage,
        writer: RefCell::new(Some(group)),
        wait,
        say,
    })
}

/// The line for a store that went memory-only for `reason` after launch.
#[cfg(unix)]
fn memory_line(reason: MemoryReason) -> String {
    let why = match reason {
        MemoryReason::Busy => "another instance of the app is using its storage".to_owned(),
        MemoryReason::Appeared => {
            "another instance of the app created its storage after this one started".to_owned()
        }
        MemoryReason::Newer { format } => format!(
            "its storage was written by a newer Dekto (format {format}) and is left as it is"
        ),
        MemoryReason::NoLocation => "it has no place for its storage".to_owned(),
    };
    format!("{MEMORY_ONLY}{why}")
}
