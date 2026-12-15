//! The queue between whoever has a line for the CLI and the thread that writes it, so
//! that a CLI that stops reading delays nothing but that thread.
use super::message::Message;
use std::{
    collections::VecDeque,
    io::Write,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Most offered lines that wait at a time.
pub(crate) const MAX_OFFERED_LINES: usize = 4096;

/// Most bytes of offered lines that wait at a time.
pub(crate) const MAX_OFFERED_BYTES: usize = 4 * 1024 * 1024;

/// Bytes of kept lines that may wait before loads and refreshes do.
pub(crate) const MAX_BACKLOG_BYTES: usize = 1024 * 1024;

/// Bytes of messages one write takes from the queue, if it holds that many.
const BATCH_BYTES: usize = 64 * 1024;

/// How long [`Lines::finish`] waits for a reader that reads nothing.
const PATIENCE: Duration = Duration::from_secs(1);

/// The lines waiting to be written. No call but [`Lines::wait_for_room`] and
/// [`Lines::finish`] waits for the reader.
///
/// Memory is bounded: offered lines by [`MAX_OFFERED_LINES`] and [`MAX_OFFERED_BYTES`],
/// kept ones because a session keeps a bounded number and no load or refresh is served while
/// more than [`MAX_BACKLOG_BYTES`] of them wait. A refresh that ends unserved keeps one short
/// line at once, since the thread that reads the CLI's lines must not wait: a CLI that asks
/// and never reads makes as many wait as it writes. One `reload` waits at a time.
#[derive(Clone)]
pub(crate) struct Lines(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    /// Told when there may be something to write.
    filled: Condvar,
    /// Told when something was written or the queue ended.
    drained: Condvar,
}

#[derive(Default)]
struct State {
    queue: VecDeque<Entry>,
    offered: Total,
    kept: Total,
    /// Offered lines dropped since the last one that says how many.
    dropped: u64,
    /// Offered lines are dropped until half of the room is free again, so that a reader
    /// that is only slower does not get a count for every line.
    dropping: bool,
    /// Whether a `reload` waits. Another would ask for nothing more.
    reload_waits: bool,
    stage: Stage,
    /// Writes completed.
    written: u64,
}

struct Entry {
    message: Message,
    weight: usize,
    kept: bool,
}

#[derive(Default)]
struct Total {
    lines: usize,
    bytes: usize,
}

impl Total {
    fn add(&mut self, weight: usize) {
        self.lines += 1;
        self.bytes += weight;
    }

    fn remove(&mut self, weight: usize) {
        debug_assert!(self.lines > 0 && self.bytes >= weight);
        self.lines -= 1;
        self.bytes -= weight;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Open,
    /// The last line is in the queue.
    Ending,
    /// Nothing is written any more.
    Ended,
}

impl State {
    fn push(&mut self, message: Message, kept: bool) {
        let weight = message.weight();
        if kept {
            self.kept.add(weight);
        } else {
            self.offered.add(weight);
        }
        self.queue.push_back(Entry {
            message,
            weight,
            kept,
        });
    }

    fn pop(&mut self) -> Option<Entry> {
        let entry = self.queue.pop_front()?;
        if entry.kept {
            self.kept.remove(entry.weight);
        } else {
            self.offered.remove(entry.weight);
        }
        if entry.message == Message::Reload {
            self.reload_waits = false;
        }
        Some(entry)
    }

    /// Says how many lines were dropped, if any, where they would have been.
    fn count_dropped(&mut self) {
        if let Some(count) = self.take_dropped() {
            self.push(count, true);
        }
    }

    fn take_dropped(&mut self) -> Option<Message> {
        match std::mem::take(&mut self.dropped) {
            0 => None,
            1 => Some("1 line was dropped: it came faster than lines are read".to_owned()),
            dropped => Some(format!(
                "{dropped} lines were dropped: they came faster than lines are read"
            )),
        }
        .map(Message::diagnostic)
    }

    /// Whether an offered line of `weight` is dropped.
    fn drops(&mut self, weight: usize) -> bool {
        // While lines are dropped, only half of the room counts.
        let share = if self.dropping { 2 } else { 1 };
        self.dropping = self.offered.lines >= MAX_OFFERED_LINES / share
            || self.offered.bytes + weight > MAX_OFFERED_BYTES / share;
        self.dropping
    }

    fn has_room(&self) -> bool {
        self.kept.bytes <= MAX_BACKLOG_BYTES
    }

    /// The messages of the next write, at least one; `None` if there are none now.
    fn batch(&mut self) -> Option<Vec<Message>> {
        let mut bytes = 0;
        let mut messages = Vec::new();
        while bytes < BATCH_BYTES
            && let Some(entry) = self.pop()
        {
            bytes += entry.weight;
            messages.push(entry.message);
        }
        if messages.is_empty() {
            messages.extend(self.take_dropped());
        }
        (!messages.is_empty()).then_some(messages)
    }
}

impl Lines {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Shared {
            state: Mutex::default(),
            filled: Condvar::new(),
            drained: Condvar::new(),
        }))
    }

    /// Held only to move messages in and out; nothing panics meanwhile.
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues a line that is never dropped, unless the queue has ended. Whoever calls
    /// this keeps a bounded number of lines per session and one per refresh.
    pub(crate) fn keep(&self, message: Message) {
        let mut state = self.state();
        if state.stage == Stage::Open {
            state.count_dropped();
            state.push(message, true);
            self.0.filled.notify_one();
        }
    }

    /// Queues a `reload`, which is never dropped, unless one waits already: however often the
    /// person asks while the CLI does not read, it finds one.
    pub(crate) fn reload(&self) {
        let mut state = self.state();
        if state.stage == Stage::Open && !state.reload_waits {
            state.count_dropped();
            state.push(Message::Reload, true);
            state.reload_waits = true;
            self.0.filled.notify_one();
        }
    }

    /// Queues a line, or drops and counts it if too much waits.
    pub(crate) fn offer(&self, message: Message) {
        let mut state = self.state();
        if state.stage != Stage::Open {
            return;
        }
        if state.drops(message.weight()) {
            state.dropped += 1;
        } else {
            state.count_dropped();
            state.push(message, false);
            self.0.filled.notify_one();
        }
    }

    /// Waits until few enough kept lines wait to be written; false once the queue ended.
    pub(crate) fn wait_for_room(&self) -> bool {
        let state = self
            .0
            .drained
            .wait_while(self.state(), |state| {
                state.stage == Stage::Open && !state.has_room()
            })
            .unwrap_or_else(PoisonError::into_inner);
        state.stage == Stage::Open
    }

    /// Takes `last` and nothing after it, then waits until everything is written, as long
    /// as the reader reads: at most [`PATIENCE`] for each write. The process ends here, so
    /// it is the only wait for the reader that the main thread ever does.
    pub(crate) fn finish(&self, last: Option<Message>) {
        self.finish_within(last, PATIENCE);
    }

    fn finish_within(&self, last: Option<Message>, patience: Duration) {
        let mut state = self.state();
        if state.stage == Stage::Open {
            state.count_dropped();
            if let Some(last) = last {
                state.push(last, true);
            }
            state.stage = Stage::Ending;
            self.0.filled.notify_one();
            // A load or refresh that waits for room waits no more.
            self.0.drained.notify_all();
        }
        loop {
            let written = state.written;
            let waited = self
                .0
                .drained
                .wait_timeout_while(state, patience, |state| {
                    state.stage != Stage::Ended && state.written == written
                })
                .unwrap_or_else(PoisonError::into_inner);
            state = waited.0;
            if state.stage == Stage::Ended || waited.1.timed_out() {
                return;
            }
        }
    }

    /// Writes lines to `output` until the last one or a failure, after which nothing is
    /// queued any more. Call it on a thread of its own.
    ///
    /// # Errors
    /// Returns the failure, which a reader that has gone causes.
    pub(crate) fn write_to(&self, mut output: impl Write) -> std::io::Result<()> {
        let _ended = EndOnDrop(self);
        let mut text = Vec::new();
        while let Some(messages) = self.next_batch() {
            text.clear();
            for message in messages {
                serde_json::to_writer(&mut text, &message)?;
                text.push(b'\n');
            }
            output.write_all(&text)?;
            output.flush()?;
            self.state().written += 1;
            self.0.drained.notify_all();
        }
        Ok(())
    }

    /// Waits for the messages of the next write; `None` after the last.
    fn next_batch(&self) -> Option<Vec<Message>> {
        let mut state = self.state();
        loop {
            if let Some(messages) = state.batch() {
                return Some(messages);
            }
            if state.stage != Stage::Open {
                return None;
            }
            state = self
                .0
                .filled
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Ends the queue when its writer ends, however it does.
struct EndOnDrop<'lines>(&'lines Lines);

impl Drop for EndOnDrop<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.stage = Stage::Ended;
        let unwritten = std::mem::take(&mut state.queue);
        drop(state);
        drop(unwritten);
        self.0.0.drained.notify_all();
    }
}

#[cfg(test)]
mod tests;
