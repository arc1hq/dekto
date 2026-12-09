//! Commit-driven admission, independent of visibility and executor timing.
use dekto_assets::{DecodedImage, LoadError, Roots, Source};
use dekto_core::{
    Event, EventKind, HostApiError, ImageErrorCode, ImageProps, ImageRequest, Kind, NodeId,
    NodeKind, NodeMap, Tree, files::Right,
};
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    hash::{Hash, Hasher},
    sync::Arc,
};

use crate::dropped_files;

const EXECUTING: usize = 2;
const PENDING: usize = 64;

#[derive(Clone)]
pub(crate) struct Job {
    pub(crate) node: NodeId,
    pub(crate) source: Arc<ImageRequest>,
}

impl Job {
    pub(crate) fn current<'a>(&self, tree: &'a Tree) -> Option<&'a ImageProps> {
        match tree.get(self.node)?.kind() {
            NodeKind::Element(Kind::Image(props)) if props.source == self.source => Some(props),
            _ => None,
        }
    }

    pub(crate) fn event(&self, tree: &Tree, kind: EventKind) -> Option<Event> {
        let props = self.current(tree)?;
        let interested = match kind {
            EventKind::ImageLoadStart { .. } => props.load_start,
            EventKind::ImageLoad { .. } => props.load,
            EventKind::ImageError { .. } => props.error,
            _ => unreachable!("image jobs produce only lifecycle events"),
        };
        interested.then_some(Event {
            node: self.node,
            kind,
        })
    }
}

/// Decoded CPU bytes; atlas slack and decoder scratch are separate from this budget.
const RESIDENT_BYTES: usize = 128 * 1024 * 1024;
const UNUSED_KEY_BYTES: usize = 64 * 1024 * 1024;
const UNUSED_ENTRIES: usize = 1024;
const NEGATIVES: usize = 256;

#[derive(Clone, Eq)]
struct Key(Arc<ImageRequest>);

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.0.value == other.0.value
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(&self.0.value).hash(state);
        match &self.0.value {
            dekto_core::ImageSource::Dropped(handle) => handle.hash(state),
            source => source.as_str().hash(state),
        }
    }
}

#[derive(Clone)]
pub(crate) struct CachedImage {
    pub(crate) ready: crate::retained::image::ReadyImage,
    pub(crate) width: dekto_core::ImageDimension,
    pub(crate) height: dekto_core::ImageDimension,
}

impl CachedImage {
    fn bytes(&self) -> usize {
        // The validated dimension type bounds both axes to 4096.
        usize::try_from(u32::from(self.width) * u32::from(self.height) * 4)
            .unwrap_or_else(|_| unreachable!("bounded image bytes fit supported platforms"))
    }
}

pub(crate) type Outcome = Result<CachedImage, ImageErrorCode>;

struct Entry {
    key: Key,
    users: NodeMap<Job>,
    result: Option<Outcome>,
    running: bool,
    dispatched: bool,
    stamp: u64,
}

pub(crate) enum Admission {
    Work(Job),
    Waiting,
    Started(Job),
    Hit(Job, Outcome),
}

pub(crate) struct Scheduler {
    #[cfg(test)]
    pub(crate) drops: std::rc::Rc<std::cell::Cell<usize>>,
    #[cfg(test)]
    pub(crate) bookkeeping: usize,
    known: NodeMap<Arc<ImageRequest>>,
    entries: HashMap<Key, usize>,
    slots: HashMap<usize, Entry>,
    membership: NodeMap<usize>,
    lru: BTreeSet<(u64, usize)>,
    pending: VecDeque<Job>,
    executing: usize,
    clock: u64,
    next: usize,
    bytes: usize,
    // The LRU contains exactly completed entries with no live users.
    unused_key_bytes: usize,
    negatives: usize,
    budget: usize,
    pub(crate) retired: Vec<crate::retained::image::ReadyImage>,
    pub(crate) cleared: Vec<NodeId>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self {
            #[cfg(test)]
            drops: std::rc::Rc::default(),
            #[cfg(test)]
            bookkeeping: 0,
            known: NodeMap::default(),
            entries: HashMap::new(),
            slots: HashMap::new(),
            membership: NodeMap::default(),
            lru: BTreeSet::new(),
            pending: VecDeque::new(),
            executing: 0,
            clock: 0,
            next: 0,
            bytes: 0,
            unused_key_bytes: 0,
            negatives: 0,
            budget: RESIDENT_BYTES,
            retired: Vec::new(),
            cleared: Vec::new(),
        }
    }
}

impl Scheduler {
    #[cfg(test)]
    pub(crate) fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    pub(crate) fn changed(&mut self, node: NodeId, props: &ImageProps) -> Option<Job> {
        test_count!(self.bookkeeping);
        if self.known.get(&node) == Some(&props.source) {
            return None;
        }
        self.release(node);
        self.known.insert(node, props.source.clone());
        Some(Job {
            node,
            source: props.source.clone(),
        })
    }

    fn entry(&self, index: usize) -> &Entry {
        self.slots
            .get(&index)
            .unwrap_or_else(|| unreachable!("cache indices refer to occupied entries"))
    }

    fn entry_mut(&mut self, index: usize) -> &mut Entry {
        self.slots
            .get_mut(&index)
            .unwrap_or_else(|| unreachable!("cache indices refer to occupied entries"))
    }

    fn touch(&mut self, index: usize) {
        test_count!(self.bookkeeping);
        self.remove_unused(index);
        self.clock = self
            .clock
            .checked_add(1)
            .unwrap_or_else(|| unreachable!("cache clock exhausted"));
        let stamp = self.clock;
        let entry = self.entry_mut(index);
        entry.stamp = stamp;
        if entry.users.is_empty() && entry.result.is_some() {
            self.unused_key_bytes += entry.key.0.value.as_str().len();
            if matches!(self.entry(index).result, Some(Err(_))) {
                self.negatives += 1;
            }
            self.lru.insert((stamp, index));
        }
    }

    fn release(&mut self, node: NodeId) {
        if let Some(index) = self.membership.remove(&node) {
            let entry = self.entry_mut(index);
            entry.users.remove(&node);
            self.touch(index);
            if self.entry(index).users.is_empty()
                && !self.entry(index).running
                && self.entry(index).result.is_none()
            {
                let key = self.entry(index).key.clone();
                self.pending.retain(|job| Key(job.source.clone()) != key);
                self.remove(index);
            }
            self.trim_unused();
        }
    }

    pub(crate) fn retire(&mut self, node: NodeId) {
        test_count!(
            self.bookkeeping,
            usize::from(self.known.contains_key(&node))
        );
        self.known.remove(&node);
        self.release(node);
    }

    fn remove_unused(&mut self, index: usize) {
        let stamp = self.entry(index).stamp;
        if self.lru.remove(&(stamp, index)) {
            self.unused_key_bytes -= self.entry(index).key.0.value.as_str().len();
            if matches!(self.entry(index).result, Some(Err(_))) {
                self.negatives -= 1;
            }
        }
    }

    fn trim_unused(&mut self) {
        while self.lru.len() > UNUSED_ENTRIES || self.unused_key_bytes > UNUSED_KEY_BYTES {
            debug_assert!(!self.lru.is_empty());
            self.evict(false);
        }
        while self.negatives > NEGATIVES {
            self.evict(true);
        }
    }

    fn evict(&mut self, negative_only: bool) -> bool {
        let victim = self.lru.iter().find_map(|&(_, index)| {
            (!negative_only || matches!(self.entry(index).result, Some(Err(_)))).then_some(index)
        });
        let Some(index) = victim else {
            return false;
        };
        self.remove(index);
        true
    }

    fn remove(&mut self, index: usize) {
        self.remove_unused(index);
        let entry = self
            .slots
            .remove(&index)
            .unwrap_or_else(|| unreachable!("occupied cache victim"));
        self.lru.remove(&(entry.stamp, index));
        self.entries.remove(&entry.key);
        for node in entry.users.keys() {
            self.membership.remove(node);
            self.cleared.push(*node);
        }
        if let Some(Ok(image)) = entry.result {
            self.bytes -= image.bytes();
            self.retired.push(image.ready);
        }
    }

    /// Checks the handle's read right before cache reuse without resolving a native
    /// path. A refused handle never seeds a negative cache entry, so neither a future
    /// issued identity nor a save target that later becomes readable inherits it.
    pub(crate) fn admit_with_dropped(
        &mut self,
        job: Job,
        dropped: &dropped_files::Shared,
    ) -> Result<Admission, Job> {
        if let dekto_core::ImageSource::Dropped(handle) = job.source.value
            && let Err(error) = dropped
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .check(handle, Right::Read)
        {
            return Ok(Admission::Hit(job, Err(error_code(&refused(error)))));
        }
        self.admit(job)
    }

    pub(crate) fn admit(&mut self, job: Job) -> Result<Admission, Job> {
        let key = Key(job.source.clone());
        if let Some(&index) = self.entries.get(&key) {
            self.membership.insert(job.node, index);
            self.entry_mut(index).users.insert(job.node, job.clone());
            self.touch(index);
            let entry = self.entry(index);
            return Ok(if let Some(result) = &entry.result {
                Admission::Hit(job, result.clone())
            } else if entry.dispatched {
                Admission::Started(job)
            } else {
                Admission::Waiting
            });
        }
        if self.executing == EXECUTING && self.pending.len() == PENDING {
            return Err(job);
        }
        let index = self.next;
        self.next = self
            .next
            .checked_add(1)
            .unwrap_or_else(|| unreachable!("cache index exhausted"));
        self.entries.insert(key.clone(), index);
        self.membership.insert(job.node, index);
        let running = self.executing < EXECUTING;
        self.slots.insert(
            index,
            Entry {
                key,
                users: [(job.node, job.clone())].into_iter().collect(),
                result: None,
                running,
                dispatched: false,
                stamp: 0,
            },
        );
        if running {
            self.executing += 1;
            Ok(Admission::Work(job))
        } else {
            self.pending.push_back(job);
            Ok(Admission::Waiting)
        }
    }

    pub(crate) fn started(&mut self, job: &Job) -> Vec<Job> {
        let index = *self
            .entries
            .get(&Key(job.source.clone()))
            .unwrap_or_else(|| unreachable!("dispatched entry exists"));
        let entry = self.entry_mut(index);
        entry.dispatched = true;
        entry.users.values().cloned().collect()
    }

    pub(crate) fn finish(&mut self, job: &Job, mut result: Outcome) -> Vec<(Job, Outcome)> {
        let index = *self
            .entries
            .get(&Key(job.source.clone()))
            .unwrap_or_else(|| unreachable!("executing entries survive until worker completion"));
        if let Ok(image) = &result {
            let bytes = image.bytes();
            while self.bytes + bytes > self.budget {
                if !self.evict(false) {
                    result = Err(ImageErrorCode::ResourceLimit);
                    break;
                }
            }
        }
        let deliveries = self
            .entry(index)
            .users
            .values()
            .cloned()
            .map(|job| (job, result.clone()))
            .collect();
        if matches!(result, Err(ImageErrorCode::ResourceLimit)) {
            self.remove(index);
        } else {
            if let Ok(image) = &result {
                self.bytes += image.bytes();
            }
            let entry = self.entry_mut(index);
            entry.result = Some(result);
            self.touch(index);
            self.trim_unused();
        }
        deliveries
    }

    pub(crate) fn stop(&mut self) {
        self.pending.clear();
    }

    /// Ends every request and moves every decoded bitmap to `retired`, because the
    /// session is being replaced. A worker still executing then reports to nobody: see
    /// [`Scheduler::awaits_workers`].
    pub(crate) fn shut_down(&mut self) {
        self.stop();
        self.known.clear();
        self.executing = 0;
        let indices: Vec<usize> = self.slots.keys().copied().collect();
        for index in indices {
            self.remove(index);
        }
    }

    /// Whether a worker is executing for this scheduler. False when a worker reports
    /// means that the scheduler shut down under it.
    pub(crate) fn awaits_workers(&self) -> bool {
        self.executing > 0
    }

    pub(crate) fn complete(&mut self) -> Option<Job> {
        debug_assert!(self.executing > 0);
        if let Some(job) = self.pending.pop_front() {
            let index = *self
                .entries
                .get(&Key(job.source.clone()))
                .unwrap_or_else(|| unreachable!("pending entry exists"));
            self.entry_mut(index).running = true;
            Some(job)
        } else {
            self.executing -= 1;
            None
        }
    }
}

/// All allocation, source copying, disk reads and decoding happen inside the worker.
/// Resolves native handles on the worker, before any filesystem operation.
pub(crate) fn load_with_dropped(
    job: &Job,
    roots: Option<&Roots>,
    dropped: &dropped_files::Shared,
) -> Result<DecodedImage, LoadError> {
    let dekto_core::ImageSource::Dropped(handle) = job.source.value else {
        return load(job, roots);
    };
    let path = dropped
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve_for(handle, Right::Read)
        .map_err(refused)?;
    // Grant only this file's canonical parent; the existing loader retains secure
    // descriptor-relative opens, nonblocking regular-file checks and decode budgets.
    let path = path.canonicalize()?;
    let parent = path.parent().ok_or(LoadError::EmptyPath)?;
    let name = path.file_name().ok_or(LoadError::EmptyPath)?;
    let roots = Roots {
        assets: None,
        files: Some(dekto_assets::FileRoot::new(parent)?),
    };
    dekto_assets::load(&Source::File { path: name.into() }, &roots)
}

/// An image needs the handle's read right (DLG-1). An unknown or evicted handle is
/// `not_found`; a handle that may not be read, such as a save target before its first
/// write, is `denied`. Neither names the path.
fn refused(error: HostApiError) -> LoadError {
    let kind = match error {
        HostApiError::NotFound => std::io::ErrorKind::NotFound,
        _ => std::io::ErrorKind::PermissionDenied,
    };
    LoadError::Io(std::io::Error::from(kind))
}

pub(crate) fn load(job: &Job, roots: Option<&Roots>) -> Result<DecodedImage, LoadError> {
    let source = match &job.source.value {
        // This helper has no native session authority; workers use load_with_dropped.
        dekto_core::ImageSource::Dropped(_) => {
            return Err(LoadError::Io(std::io::Error::from(
                std::io::ErrorKind::NotFound,
            )));
        }
        dekto_core::ImageSource::Bundle(relative) => Source::Bundle {
            relative: relative.clone(),
        },
        dekto_core::ImageSource::File(path) => Source::File { path: path.into() },
        dekto_core::ImageSource::Data(uri) => Source::DataUri(uri.clone()),
    };
    dekto_assets::load(&source, roots.unwrap_or(&Roots::default()))
}

pub(crate) fn error_code(error: &LoadError) -> ImageErrorCode {
    use LoadError as E;
    match error {
        E::Io(error) => match error.kind() {
            std::io::ErrorKind::NotFound => ImageErrorCode::NotFound,
            std::io::ErrorKind::PermissionDenied => ImageErrorCode::Denied,
            _ => ImageErrorCode::Decode,
        },
        E::RootNotDirectory
        | E::EmptyPath
        | E::NulPath
        | E::AbsolutePath
        | E::ParentTraversal
        | E::WindowsPrefix
        | E::BackslashPath
        | E::OutsideRoot
        | E::BundleDenied
        | E::FileDenied
        | E::NotRegularFile
        | E::UnsupportedFilePlatform => ImageErrorCode::Denied,
        E::PathTooLong
        | E::EncodedTooLarge
        | E::DataUriTooLarge
        | E::Dimensions
        | E::IconTooLarge
        | E::Decode(image::ImageError::Limits(_)) => ImageErrorCode::TooLarge,
        E::UnsupportedScheme
        | E::UnsupportedMediaType
        | E::UnsupportedFormat
        | E::MediaTypeMismatch => ImageErrorCode::UnsupportedFormat,
        E::DataUriGrammar | E::InvalidBase64 | E::Decode(_) | E::DecoderPanic => {
            ImageErrorCode::Decode
        }
    }
}

#[cfg(test)]
mod cache_tests;
