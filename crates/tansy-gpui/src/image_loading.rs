//! Commit-driven admission, independent of visibility and executor timing.
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    hash::{Hash, Hasher},
    sync::Arc,
};
use tansy_assets::{DecodedImage, LoadError, Roots, Source};
use tansy_core::{
    Event, EventKind, ImageErrorCode, ImageProps, ImageRequest, Kind, NodeId, NodeKind, Tree,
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
            tansy_core::ImageSource::Dropped(handle) => handle.hash(state),
            source => source.as_str().hash(state),
        }
    }
}

#[derive(Clone)]
pub(crate) struct CachedImage {
    pub(crate) ready: crate::retained::image::ReadyImage,
    pub(crate) width: tansy_core::ImageDimension,
    pub(crate) height: tansy_core::ImageDimension,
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
    users: HashMap<NodeId, Job>,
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
    known: HashMap<NodeId, Arc<ImageRequest>>,
    entries: HashMap<Key, usize>,
    slots: HashMap<usize, Entry>,
    membership: HashMap<NodeId, usize>,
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
            known: HashMap::new(),
            entries: HashMap::new(),
            slots: HashMap::new(),
            membership: HashMap::new(),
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
        #[cfg(test)]
        {
            self.bookkeeping += 1;
        }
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
        #[cfg(test)]
        {
            self.bookkeeping += 1;
        }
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
        #[cfg(test)]
        if self.known.contains_key(&node) {
            self.bookkeeping += 1;
        }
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

    /// Checks handle membership before cache reuse without resolving a native path.
    /// Unknown handles never seed negative cache entries for future issued identities.
    pub(crate) fn admit_with_dropped(
        &mut self,
        job: Job,
        dropped: &dropped_files::Shared,
    ) -> Result<Admission, Job> {
        if let tansy_core::ImageSource::Dropped(handle) = job.source.value
            && !dropped
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(handle)
        {
            return Ok(Admission::Hit(job, Err(ImageErrorCode::NotFound)));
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
                users: HashMap::from([(job.node, job.clone())]),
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
    let tansy_core::ImageSource::Dropped(handle) = job.source.value else {
        return load(job, roots);
    };
    let path = dropped
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .resolve(handle)
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    // Grant only this file's canonical parent; the existing loader retains secure
    // descriptor-relative opens, nonblocking regular-file checks and decode budgets.
    let path = path.canonicalize()?;
    let parent = path.parent().ok_or(LoadError::EmptyPath)?;
    let name = path.file_name().ok_or(LoadError::EmptyPath)?;
    let roots = Roots {
        assets: None,
        files: Some(tansy_assets::FileRoot::new(parent)?),
    };
    tansy_assets::load(&Source::File { path: name.into() }, &roots)
}

pub(crate) fn load(job: &Job, roots: Option<&Roots>) -> Result<DecodedImage, LoadError> {
    let source = match &job.source.value {
        // This helper has no native session authority; workers use load_with_dropped.
        tansy_core::ImageSource::Dropped(_) => {
            return Err(LoadError::Io(std::io::Error::from(
                std::io::ErrorKind::NotFound,
            )));
        }
        tansy_core::ImageSource::Bundle(relative) => Source::Bundle {
            relative: relative.clone(),
        },
        tansy_core::ImageSource::File(path) => Source::File { path: path.into() },
        tansy_core::ImageSource::Data(uri) => Source::DataUri(uri.clone()),
    };
    tansy_assets::load(&source, roots.unwrap_or(&Roots::default()))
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
mod cache_tests {
    use super::*;
    use tansy_core::{ImageRequestId, ImageSource};

    fn job(node: u64, path: &str) -> Job {
        Job {
            node: NodeId::new(node)
                .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}")),
            source: Arc::new(ImageRequest {
                request: ImageRequestId::new(1)
                    .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}")),
                value: ImageSource::Bundle(path.into()),
            }),
        }
    }

    fn bitmap() -> CachedImage {
        CachedImage {
            ready: crate::retained::image::ReadyImage::from_bgra(1, 1, vec![0; 4])
                .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}")),
            width: 1
                .try_into()
                .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}")),
            height: 1
                .try_into()
                .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}")),
        }
    }

    fn admit(cache: &mut Scheduler, job: &Job) -> Admission {
        cache
            .admit(job.clone())
            .unwrap_or_else(|_| unreachable!("test admission"))
    }

    #[test]
    fn equality_includes_source_authority_and_full_value() {
        let bundle = job(1, "a");
        let mut file = bundle.clone();
        file.source = Arc::new(ImageRequest {
            request: file.source.request,
            value: ImageSource::File("a".into()),
        });
        assert!(Key(bundle.source.clone()) != Key(file.source));
        assert!(Key(bundle.source) != Key(job(2, "b").source));
    }

    #[test]
    fn shared_decode_and_remount_reuse_exact_bitmap() {
        let mut cache = Scheduler::default();
        let first = job(1, "a");
        let second = job(2, "a");
        assert!(matches!(admit(&mut cache, &first), Admission::Work(_)));
        cache.started(&first);
        assert!(matches!(admit(&mut cache, &second), Admission::Started(_)));
        assert_eq!(cache.executing, 1);
        let deliveries = cache.finish(&first, Ok(bitmap()));
        assert_eq!(deliveries.len(), 2);
        let first_ready = &deliveries
            .first()
            .unwrap_or_else(|| unreachable!("two deliveries"))
            .1
            .as_ref()
            .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}"))
            .ready;
        let second_ready = &deliveries
            .get(1)
            .unwrap_or_else(|| unreachable!("two deliveries"))
            .1
            .as_ref()
            .unwrap_or_else(|error| unreachable!("valid fixture: {error:?}"))
            .ready;
        assert!(Arc::ptr_eq(&first_ready.bitmap, &second_ready.bitmap));
        cache.complete();
        cache.retire(first.node);
        cache.retire(second.node);
        assert!(matches!(
            admit(&mut cache, &job(3, "a")),
            Admission::Hit(_, Ok(_))
        ));
        assert_eq!(cache.executing, 0);
        assert_eq!(cache.bytes, 4);
    }

    #[test]
    fn lru_byte_accounting_and_all_pinned_limit() {
        let mut cache = Scheduler::default();
        cache.set_budget(8);
        let first = job(1, "a");
        let second = job(2, "b");
        let third = job(3, "c");
        admit(&mut cache, &first);
        cache.finish(&first, Ok(bitmap()));
        cache.complete();
        admit(&mut cache, &second);
        cache.finish(&second, Ok(bitmap()));
        cache.complete();
        assert_eq!(cache.bytes, 8);
        admit(&mut cache, &third);
        assert!(matches!(
            cache.finish(&third, Ok(bitmap())).first(),
            Some((_, Err(ImageErrorCode::ResourceLimit)))
        ));
        cache.complete();
        assert!(!cache.entries.contains_key(&Key(third.source.clone())));
        cache.retire(first.node);
        cache.retire(second.node);
        // Touch A so B is oldest. A->B->A remains cached while B is evicted.
        cache.touch(
            *cache
                .entries
                .get(&Key(first.source.clone()))
                .unwrap_or_else(|| unreachable!("cached A")),
        );
        admit(&mut cache, &third);
        assert!(
            cache
                .finish(&third, Ok(bitmap()))
                .first()
                .unwrap_or_else(|| unreachable!("one delivery"))
                .1
                .is_ok()
        );
        cache.complete();
        assert_eq!(cache.bytes, 8);
        assert_eq!(cache.retired.len(), 1);
        assert!(cache.entries.contains_key(&Key(first.source.clone())));
        assert!(!cache.entries.contains_key(&Key(second.source.clone())));
        assert!(matches!(
            admit(&mut cache, &job(4, "a")),
            Admission::Hit(_, Ok(_))
        ));
    }

    #[test]
    fn negative_lru_is_bounded_and_resource_limit_is_never_cached() {
        let mut cache = Scheduler::default();
        for node in 1..=256 {
            let request = job(node, &format!("{node}"));
            admit(&mut cache, &request);
            cache.finish(&request, Err(ImageErrorCode::NotFound));
            cache.complete();
            cache.retire(request.node);
        }
        assert_eq!(cache.negatives, 256);
        assert!(matches!(
            admit(&mut cache, &job(257, "1")),
            Admission::Hit(_, Err(ImageErrorCode::NotFound))
        ));
        cache.retire(job(257, "1").node);
        let newest = job(258, "new");
        admit(&mut cache, &newest);
        cache.finish(&newest, Err(ImageErrorCode::Denied));
        cache.complete();
        cache.retire(newest.node);
        assert_eq!(cache.negatives, 256);
        assert!(cache.entries.contains_key(&Key(job(1, "1").source)));
        assert!(!cache.entries.contains_key(&Key(job(2, "2").source)));
        let limited = job(259, "limited");
        admit(&mut cache, &limited);
        cache.finish(&limited, Err(ImageErrorCode::ResourceLimit));
        cache.complete();
        assert!(matches!(admit(&mut cache, &limited), Admission::Work(_)));
    }

    #[test]
    fn five_thousand_live_users_share_one_load() {
        let mut cache = Scheduler::default();
        let first = job(1, "a");
        admit(&mut cache, &first);
        for node in 2..=5000 {
            assert!(matches!(
                admit(&mut cache, &job(node, "a")),
                Admission::Waiting
            ));
        }
        let deliveries = cache.finish(&first, Ok(bitmap()));
        assert_eq!(deliveries.len(), 5000);
        assert!(deliveries.iter().all(|(_, result)| result.is_ok()));
        assert_eq!(cache.bytes, 4);
        assert!(cache.lru.is_empty());
    }

    #[test]
    fn two_thousand_live_sources_load_before_unused_count_is_bounded() {
        let mut cache = Scheduler::default();
        for node in 1..=2000 {
            let request = job(node, &format!("{node}"));
            assert!(matches!(admit(&mut cache, &request), Admission::Work(_)));
            assert!(
                cache
                    .finish(&request, Ok(bitmap()))
                    .iter()
                    .all(|(_, result)| result.is_ok())
            );
            cache.complete();
        }
        assert_eq!(cache.entries.len(), 2000);
        assert_eq!(cache.bytes, 8000);
        assert!(cache.lru.is_empty());
        for node in 1..=2000 {
            cache.retire(job(node, "").node);
        }
        assert_eq!(cache.entries.len(), UNUSED_ENTRIES);
        assert_eq!(cache.lru.len(), UNUSED_ENTRIES);
        assert!(!cache.entries.contains_key(&Key(job(1, "1").source)));
        assert!(cache.entries.contains_key(&Key(job(2000, "2000").source)));
    }

    #[test]
    fn only_unused_source_key_bytes_are_bounded() {
        let mut cache = Scheduler::default();
        let huge = job(1, &"a".repeat(UNUSED_KEY_BYTES + 1));
        admit(&mut cache, &huge);
        cache.finish(&huge, Ok(bitmap()));
        cache.complete();
        assert_eq!(cache.entries.len(), 1);
        assert_eq!(cache.unused_key_bytes, 0);
        cache.retire(huge.node);
        assert!(cache.entries.is_empty());
        assert_eq!(cache.unused_key_bytes, 0);
    }

    #[test]
    fn live_negative_results_do_not_consume_unused_cache_limits() {
        let mut cache = Scheduler::default();
        for node in 1..=2000 {
            let request = job(node, &format!("{node}"));
            admit(&mut cache, &request);
            cache.finish(&request, Err(ImageErrorCode::NotFound));
            cache.complete();
        }
        assert_eq!(cache.entries.len(), 2000);
        assert_eq!(cache.negatives, 0);
        for node in 1..=2000 {
            cache.retire(job(node, "").node);
        }
        assert_eq!(cache.entries.len(), NEGATIVES);
        assert_eq!(cache.negatives, NEGATIVES);
    }

    #[test]
    fn superseded_pending_job_releases_key_without_consuming_execution() {
        let mut cache = Scheduler::default();
        for node in 1..=3 {
            admit(&mut cache, &job(node, &format!("{node}")));
        }
        cache.retire(
            NodeId::new(3).unwrap_or_else(|error| unreachable!("valid fixture: {error:?}")),
        );
        assert!(cache.pending.is_empty());
        assert_eq!(cache.entries.len(), 2);
        assert_eq!(cache.executing, 2);
    }
}
