//! App file access for the whole process (DLG-1): one worker thread, started with the first
//! call any session makes, that reads and replaces the files a session's handles name and
//! lists the folders they name, admitting each listing's entries to the session's table; each
//! session's own host over it, holding the session's handle table; the close that ends a
//! session's queued calls, and the worker's stop at quit.
//!
//! The JS thread only queues: [`FileHost::submit`] takes the queue's lock to check and push
//! and returns. The worker holds a session's handle table only to copy a path (and, after
//! a write, to record it), never across I/O. Each session may have at most
//! [`MAX_FILE_CALLS`] calls queued or running, so the queue holds at most that many per
//! session whose calls are not closed, and a replaced session's backlog never makes its
//! replacement's calls `busy`. Nothing here runs per frame or touches the window.

#[cfg(unix)]
mod io;

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::Builder;
use std::time::Duration;

use dekto_core::HostApiError;
use dekto_core::files::{
    FileHandle, FileOperation, FileRequest, FileResult, MAX_FILE_CALLS, MAX_FILE_READ_BYTES,
    MAX_LIST_ENTRIES, SharedGrants,
};
use dekto_js::{FileBusy, FileError, FileHost, FileReply, NativeFiles};
use dekto_thread::ThreadGroup;

/// How long a quit waits for the worker to finish the call it is running: at most one
/// write of [`MAX_FILE_WRITE_BYTES`](dekto_core::files::MAX_FILE_WRITE_BYTES) and its
/// flushes. A write still running past it is left to end with the process; the file then
/// keeps its old content, and its temporary can stay beside it.
pub(crate) const FILES_STOP_WAIT: Duration = Duration::from_secs(1);

/// What a finished call is given to: its [`FileReply`] outside the queue's own tests.
type Answer = Box<dyn FnOnce(Result<FileResult, FileError>) + Send>;

/// The process's file worker and its queue. Main thread only; sessions reach the queue
/// through their [`SessionFiles`].
pub(crate) struct AppFiles {
    shared: Arc<Shared>,
    wait: Duration,
}

impl AppFiles {
    /// A queue whose worker a quit gives `wait` to end. No thread starts here.
    pub(crate) fn new(wait: Duration) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    queue: VecDeque::new(),
                    worker: Worker::Idle,
                }),
                ready: Condvar::new(),
            }),
            wait,
        }
    }

    /// The calls of a new session, which resolve its handles in `grants`. A listing's
    /// entries carry their paths only when `reveal_paths`, the window's
    /// `reveal_picked_paths` grant, as the session's picks do.
    pub(crate) fn session(&self, grants: SharedGrants, reveal_paths: bool) -> SessionFiles {
        SessionFiles(Arc::new(Host {
            shared: self.shared.clone(),
            owner: Arc::new(Owner {
                grants,
                reveal_paths,
                calls: Mutex::new(Calls::default()),
            }),
        }))
    }

    /// Stops the worker, the first time, once the last session's JS thread has ended:
    /// every queued call completes `stopped`, later calls complete `stopped` at once, and
    /// the call the worker is running is given the stop's wait to finish. `None` when the
    /// worker never started or was already stopped.
    pub(crate) fn stop(&self) -> Option<dekto_thread::Stopped> {
        let (queued, group) = {
            let mut state = self.shared.lock();
            let group = match std::mem::replace(&mut state.worker, Worker::Stopped) {
                Worker::Running(group) => Some(group),
                Worker::Idle | Worker::Stopped => None,
            };
            (std::mem::take(&mut state.queue), group)
        };
        self.shared.ready.notify_all();
        for job in queued {
            job.owner.finished();
            (job.answer)(Err(HostApiError::Stopped.into()));
        }
        group.map(|group| group.stop(self.wait))
    }
}

/// One session's file calls: the host its JS submits through, and the main thread's way to
/// end them.
pub(crate) struct SessionFiles(Arc<Host>);

impl SessionFiles {
    /// What the session's JS thread is started with.
    pub(crate) fn native(&self) -> NativeFiles {
        NativeFiles::new(self.0.clone())
    }

    /// Ends the session's calls: queued ones complete `stopped` without touching a file,
    /// later ones complete `stopped` at once, and one the worker is running finishes. The
    /// session's lane is closed by then, so none of it reaches JS. Idempotent, and never
    /// blocks on I/O.
    pub(crate) fn close(&self) {
        let ended = {
            let mut state = self.0.shared.lock();
            self.0.owner.lock().closed = true;
            let (ended, kept) = std::mem::take(&mut state.queue)
                .into_iter()
                .partition(|job: &Job| Arc::ptr_eq(&job.owner, &self.0.owner));
            state.queue = kept;
            ended
        };
        for job in ended {
            job.owner.finished();
            (job.answer)(Err(HostApiError::Stopped.into()));
        }
    }
}

/// [`FileHost`] over the process's queue, for one session's handle table.
struct Host {
    shared: Arc<Shared>,
    owner: Arc<Owner>,
}

impl FileHost for Host {
    /// Queues the call without waiting. A session already holding [`MAX_FILE_CALLS`]
    /// calls hands the reply back as [`FileBusy`]; a closed session or a stopped worker
    /// completes it `stopped`, and a worker that cannot start completes it `io_failed`.
    fn submit(&self, request: FileRequest, reply: FileReply) -> Result<(), FileBusy> {
        self.queue(request, reply, |reply| {
            Box::new(move |result| {
                // A reply that does not answer its call is a bug here, and JS sees
                // `io_failed` for it either way.
                let checked = reply.complete(result);
                debug_assert!(checked.is_ok(), "the worker answers each call's operation");
            })
        })
        .map_err(FileBusy)
    }
}

impl Host {
    /// Queues `request` with `reply`, which `answer` turns into what the call is completed
    /// with, or hands `reply` back unchanged when the session holds [`MAX_FILE_CALLS`]
    /// calls. Starts the worker with the first call.
    fn queue<R>(
        &self,
        request: FileRequest,
        reply: R,
        answer: impl FnOnce(R) -> Answer,
    ) -> Result<(), R> {
        let refusal = {
            let mut state = self.shared.lock();
            let mut calls = self.owner.lock();
            if calls.closed || matches!(state.worker, Worker::Stopped) {
                FileError::from(HostApiError::Stopped)
            } else if calls.in_flight >= MAX_FILE_CALLS {
                return Err(reply);
            } else if let Err(error) = state.start(&self.shared) {
                FileError::Io(error.kind())
            } else {
                calls.in_flight += 1;
                drop(calls);
                state.queue.push_back(Job {
                    owner: self.owner.clone(),
                    request,
                    answer: answer(reply),
                });
                self.shared.ready.notify_one();
                return Ok(());
            }
        };
        // Answered with no lock held: completing a reply posts to its session's lane.
        answer(reply)(Err(refusal));
        Ok(())
    }
}

/// The queue and the worker that drains it.
struct Shared {
    state: Mutex<State>,
    /// Wakes the worker for a queued call or for the stop.
    ready: Condvar,
}

impl Shared {
    /// Recovers a poisoned lock: every critical section is one queue or flag change, so a
    /// panic inside one leaves the state well formed, and losing the queue would leave JS
    /// promises pending.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct State {
    queue: VecDeque<Job>,
    worker: Worker,
}

impl State {
    /// Starts the worker unless it runs: called with the state locked, so two sessions'
    /// first calls start one.
    ///
    /// # Errors
    /// The operating system's error when the thread cannot start; the worker stays idle and
    /// the next call tries again.
    fn start(&mut self, shared: &Arc<Shared>) -> std::io::Result<()> {
        if !matches!(self.worker, Worker::Idle) {
            return Ok(());
        }
        let mut group = ThreadGroup::new();
        let worker = shared.clone();
        group.spawn(Builder::new().name("dekto-files".into()), move || {
            work(&worker);
        })?;
        self.worker = Worker::Running(group);
        Ok(())
    }
}

enum Worker {
    /// No call has come yet.
    Idle,
    /// The worker thread, alone in its group.
    Running(ThreadGroup),
    /// Quit stopped it; nothing more runs.
    Stopped,
}

/// One queued call.
struct Job {
    owner: Arc<Owner>,
    request: FileRequest,
    answer: Answer,
}

/// One session: its handle table, whether its listings reveal paths, and its calls.
struct Owner {
    grants: SharedGrants,
    reveal_paths: bool,
    calls: Mutex<Calls>,
}

#[derive(Default)]
struct Calls {
    /// Calls queued or running, at most [`MAX_FILE_CALLS`].
    in_flight: usize,
    /// The session ended: later calls complete `stopped`.
    closed: bool,
}

impl Owner {
    /// Its calls, locked after the queue whenever both are; a panic inside leaves a
    /// count or a flag, so a poisoned lock still guards valid state.
    fn lock(&self) -> MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A call of this session left the queue for good.
    fn finished(&self) {
        let mut calls = self.lock();
        debug_assert!(calls.in_flight > 0, "only a queued call finishes");
        calls.in_flight = calls.in_flight.saturating_sub(1);
    }
}

/// The worker: takes the oldest call, does it, frees its session's slot, then answers it,
/// until the stop. A slot is freed before the answer so that JS, which counts a call until
/// it takes the reply, never holds fewer calls than the queue counts for it.
fn work(shared: &Shared) {
    loop {
        let job = {
            let mut state = shared.lock();
            loop {
                if let Some(job) = state.queue.pop_front() {
                    break job;
                }
                if matches!(state.worker, Worker::Stopped) {
                    return;
                }
                state = shared
                    .ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Job {
            owner,
            request,
            answer,
        } = job;
        let result = perform(&owner.grants, request, owner.reveal_paths);
        owner.finished();
        answer(result);
    }
}

/// Does one call against `grants`: the handle must carry the operation's right, and the
/// table's lock is held only to copy the path, record a write or admit a listing.
fn perform(
    grants: &SharedGrants,
    request: FileRequest,
    reveal_paths: bool,
) -> Result<FileResult, FileError> {
    let FileRequest { handle, operation } = request;
    let path = grants
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .resolve_for(handle, operation.right())?;
    match operation {
        FileOperation::ReadText => {
            let bytes = read(&path)?;
            String::from_utf8(bytes)
                .map(FileResult::Text)
                .map_err(|_| HostApiError::InvalidUtf8.into())
        }
        FileOperation::ReadBytes => read(&path).map(FileResult::Bytes),
        FileOperation::WriteText(text) => write(grants, handle, &path, text.as_bytes()),
        FileOperation::WriteBytes(bytes) => write(grants, handle, &path, &bytes),
        FileOperation::List => list(grants, handle, &path, reveal_paths),
    }
}

/// The whole file at `path`, at most [`MAX_FILE_READ_BYTES`].
fn read(path: &std::path::Path) -> Result<Vec<u8>, FileError> {
    #[cfg(unix)]
    return io::read(path, MAX_FILE_READ_BYTES);
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(HostApiError::Unavailable.into())
    }
}

/// Lists the folder at `path`, which `handle` names, and admits its first
/// [`MAX_LIST_ENTRIES`] entries by name to `grants` as one group, with the rights the
/// folder passes on (DLG-1). The folder is checked again as the entries are admitted, so a
/// folder evicted while it was read is `not_found` and admits nothing.
fn list(
    grants: &SharedGrants,
    handle: FileHandle,
    path: &std::path::Path,
    reveal_paths: bool,
) -> Result<FileResult, FileError> {
    #[cfg(unix)]
    {
        let listed = io::list(path, MAX_LIST_ENTRIES)?;
        let entries = grants
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .admit_listing(handle, &listed.entries, reveal_paths)?;
        Ok(FileResult::Listing {
            entries,
            total: listed.total,
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (grants, handle, path, reveal_paths, MAX_LIST_ENTRIES);
        Err(HostApiError::Unavailable.into())
    }
}

/// Replaces the file at `path` with `bytes`, and records the write in `grants` once the new
/// content took the name, so a save target becomes readable (DLG-1).
fn write(
    grants: &SharedGrants,
    handle: FileHandle,
    path: &std::path::Path,
    bytes: &[u8],
) -> Result<FileResult, FileError> {
    #[cfg(unix)]
    {
        let written = io::write(path, bytes);
        if written.replaced {
            grants
                .write()
                .unwrap_or_else(PoisonError::into_inner)
                .record_write(handle);
        }
        written.result.map(|()| FileResult::Written)
    }
    #[cfg(not(unix))]
    {
        let _ = (grants, handle, path, bytes);
        Err(HostApiError::Unavailable.into())
    }
}

#[cfg(test)]
pub(crate) mod tests;
