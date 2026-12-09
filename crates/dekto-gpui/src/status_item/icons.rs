//! A session's bundle icons for its status items (TRAY-1).
//!
//! dekto-assets loads each PNG on GPUI's background executor, never on the main thread,
//! the JS thread or in a frame ([`crate::session_core::SessionCore`] starts the loads this
//! state asks for). The outcomes of the [`STATUS_ICON_CACHE`] most recently used paths are
//! kept, failures included, so an app that alternates two icons loads each once and a
//! missing file is not read again at every sync.
//!
//! Each item (slot) has at most one load in flight. A slot that declares another icon
//! while its load runs moves to a new generation, and the old load's outcome is dropped
//! when it lands, so a stale load never shows on a newer declaration; the slot's next load
//! starts with the sync that follows. Whatever lands, a slot shows the pixels its current
//! declaration's path has in the cache, looked up at each sync.
//!
//! An icon that cannot show is reported once per source and session, up to
//! [`STATUS_ICON_REPORTS`] sources.

use super::model::{IconPixels, StatusModel};
use dekto_core::{ImageErrorCode, StatusIcon, StatusItems};
use std::time::Duration;

/// How many loaded icon paths a session keeps, failures included.
pub(crate) const STATUS_ICON_CACHE: usize = 8;

/// The longest a sync waits for the icon loads it started before it shows the items, so
/// an item appears with its icon rather than its text first, unless the files are slow.
pub(crate) const STATUS_ICON_WAIT: Duration = Duration::from_millis(250);

/// How many failing icon sources a session reports. An app that names more broken icons
/// has been told; the reports stop so a hostile bundle cannot grow the list without end.
pub(crate) const STATUS_ICON_REPORTS: usize = 16;

/// A load to start: the bundle path item `slot` declares, under the slot's generation
/// when it was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Load {
    /// The item's position in the declaration.
    pub(crate) slot: usize,
    /// The PNG's path in the app's assets.
    pub(crate) path: String,
    generation: u64,
}

/// What a finished load means for the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Landed {
    /// The slot declares another icon now; the outcome was dropped.
    Stale,
    /// The pixels are cached for the next sync.
    Loaded,
    /// The failure is cached; the item shows its text.
    Failed(ImageErrorCode),
}

/// An icon an item declared, as reports are counted: one report per source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IconSource {
    /// An SF Symbols name.
    Symbol(String),
    /// A PNG path in the app's assets.
    Bundle(String),
}

/// One item's loading state.
#[derive(Debug, Default)]
struct SlotLoad {
    /// The path the slot declares that is not cached yet.
    wanted: Option<String>,
    /// Moves on whenever `wanted` changes; a load of an older generation is stale.
    generation: u64,
    /// Whether a load of this slot runs.
    loading: bool,
}

type Outcome = Result<IconPixels, ImageErrorCode>;

/// A session's icon loads, cache and reports.
#[derive(Debug, Default)]
pub(crate) struct Icons {
    /// Least recently used first; at most [`STATUS_ICON_CACHE`].
    cache: Vec<(String, Outcome)>,
    /// One per item ever declared, at most `MAX_STATUS_ITEMS`.
    slots: Vec<SlotLoad>,
    /// Loads started and not landed yet.
    in_flight: usize,
    /// Closed (dropped) when no load is in flight, which wakes a sync waiting on it.
    settled: Option<(async_channel::Sender<()>, async_channel::Receiver<()>)>,
    /// The sources reported so far.
    reported: Vec<IconSource>,
}

impl Icons {
    /// The loads `items` needs started: one for each item whose bundle icon is not cached,
    /// unless that item has a load running. An item that declares another icon than
    /// before moves to a new generation.
    pub(crate) fn request(&mut self, items: &StatusItems) -> Vec<Load> {
        let declared: Vec<Option<&str>> = items
            .items
            .iter()
            .map(|item| match &item.icon {
                Some(StatusIcon::Bundle { bundle, .. }) => Some(bundle.as_str()),
                Some(StatusIcon::Symbol { .. }) | None => None,
            })
            .collect();
        if self.slots.len() < declared.len() {
            self.slots.resize_with(declared.len(), SlotLoad::default);
        }
        let mut loads = Vec::new();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let path = declared.get(index).copied().flatten();
            let wanted = path.filter(|path| {
                !self
                    .cache
                    .iter()
                    .any(|(cached, _)| cached.as_str() == *path)
            });
            if slot.wanted.as_deref() != wanted {
                slot.generation += 1;
                slot.wanted = wanted.map(str::to_owned);
            }
            if let Some(path) = &slot.wanted
                && !slot.loading
            {
                slot.loading = true;
                self.in_flight += 1;
                loads.push(Load {
                    slot: index,
                    path: path.clone(),
                    generation: slot.generation,
                });
            }
        }
        if self.in_flight > 0 && self.settled.is_none() {
            self.settled = Some(async_channel::bounded(1));
        }
        loads
    }

    /// Takes the outcome of `load`. It is cached when the slot still wants that path
    /// under the same generation, and dropped otherwise.
    pub(crate) fn land(
        &mut self,
        load: Load,
        outcome: Result<dekto_assets::DecodedImage, dekto_assets::LoadError>,
    ) -> Landed {
        self.in_flight = self.in_flight.saturating_sub(1);
        if self.in_flight == 0 {
            self.settled = None;
        }
        let Some(slot) = self.slots.get_mut(load.slot) else {
            unreachable!("a load is asked for by one of the slots, which are never removed")
        };
        slot.loading = false;
        if slot.generation != load.generation {
            return Landed::Stale;
        }
        slot.wanted = None;
        let outcome = outcome
            .map(IconPixels::new)
            .map_err(|error| crate::image_loading::error_code(&error));
        let landed = match &outcome {
            Ok(_) => Landed::Loaded,
            Err(code) => Landed::Failed(*code),
        };
        if self.cache.len() == STATUS_ICON_CACHE {
            let _evicted = self.cache.remove(0);
        }
        self.cache.push((load.path, outcome));
        landed
    }

    /// Gives each of `model`'s bundle icons its cached pixels, marking each path used.
    pub(crate) fn show(&mut self, model: &mut StatusModel) {
        model.show_icons(|path| {
            let index = self
                .cache
                .iter()
                .position(|(cached, _)| cached.as_str() == path)?;
            let entry = self.cache.remove(index);
            let pixels = entry.1.as_ref().ok().cloned();
            self.cache.push(entry);
            pixels
        });
    }

    /// A receiver that closes once no load is in flight; `None` when none is.
    pub(crate) fn settled(&self) -> Option<async_channel::Receiver<()>> {
        self.settled.as_ref().map(|(_, receiver)| receiver.clone())
    }

    /// Whether `source` is reported now: the first time it fails in this session, while
    /// fewer than [`STATUS_ICON_REPORTS`] sources have been.
    pub(crate) fn first_report(&mut self, source: IconSource) -> bool {
        if self.reported.len() >= STATUS_ICON_REPORTS || self.reported.contains(&source) {
            return false;
        }
        self.reported.push(source);
        true
    }
}
