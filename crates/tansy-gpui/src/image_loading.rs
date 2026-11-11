//! Commit-driven admission, independent of visibility and executor timing.
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use tansy_assets::{DecodedImage, LoadError, Roots, Source};
use tansy_core::{
    Event, EventKind, ImageErrorCode, ImageProps, ImageRequest, Kind, NodeId, NodeKind, Tree,
};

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

#[derive(Default)]
pub(crate) struct Scheduler {
    known: HashMap<NodeId, Arc<ImageRequest>>,
    pending: VecDeque<Job>,
    executing: usize,
}

impl Scheduler {
    /// Returns None for subscription/mode-only patches and equal source declarations.
    pub(crate) fn changed(&mut self, node: NodeId, props: &ImageProps) -> Option<Job> {
        if self.known.get(&node) == Some(&props.source) {
            return None;
        }
        self.known.insert(node, props.source.clone());
        self.pending.retain(|job| job.node != node);
        Some(Job {
            node,
            source: props.source.clone(),
        })
    }

    pub(crate) fn retire(&mut self, node: NodeId) {
        self.known.remove(&node);
        self.pending.retain(|job| job.node != node);
    }

    /// Active synchronous jobs keep their slot until completion, even if superseded.
    pub(crate) fn admit(&mut self, job: Job) -> Result<Option<Job>, Job> {
        if self.executing < EXECUTING {
            self.executing += 1;
            Ok(Some(job))
        } else if self.pending.len() < PENDING {
            self.pending.push_back(job);
            Ok(None)
        } else {
            Err(job)
        }
    }

    pub(crate) fn stop(&mut self) {
        self.pending.clear();
    }

    pub(crate) fn complete(&mut self) -> Option<Job> {
        debug_assert!(self.executing > 0);
        if let Some(job) = self.pending.pop_front() {
            Some(job)
        } else {
            self.executing -= 1;
            None
        }
    }
}

/// All allocation, source copying, disk reads and decoding happen inside the worker.
pub(crate) fn load(job: &Job, roots: Option<&Roots>) -> Result<DecodedImage, LoadError> {
    let source = match &job.source.value {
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
