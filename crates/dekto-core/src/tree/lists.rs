//! List rows, selection and row metadata.

use super::{
    MAX_TOTAL_SELECTION_RANGES, NodeKind, Slot, Tree, Undo, changes::SelectionReply, common_props,
    limit,
};
use crate::{Kind, NodeId, Reason, Resource};

#[cfg(test)]
use super::METADATA_VALIDATIONS;

impl Tree {
    /// Retained sparse entries across all live lists, including detached lists.
    #[must_use]
    pub fn list_metadata_entries(&self) -> usize {
        self.list_metadata_entries
    }

    fn metadata_mismatch(&self) -> Option<NodeId> {
        self.batch
            .touched
            .metadata
            .iter()
            .copied()
            .filter(|id| {
                let Some(&slot) = self.ids.get(id) else {
                    return false;
                };
                let Some(config) =
                    common_props(&self.node(slot).kind).and_then(|props| props.list.as_deref())
                else {
                    return false;
                };
                #[cfg(test)]
                METADATA_VALIDATIONS.with(|count| count.set(count.get() + 1));
                let count = if config.windowed {
                    self.rows
                        .get(id)
                        .unwrap_or_else(|| unreachable!("windowed list owns rows"))
                        .count as usize
                } else {
                    self.child_counts.get(*id)
                };
                // Construction guarantees sorted indices, so only the maximum can fail.
                config
                    .row_metadata
                    .entries()
                    .last()
                    .is_some_and(|entry| entry.index() as usize >= count)
            })
            .min()
    }

    pub(super) fn metadata_total(&self, old: usize, new: usize) -> Result<usize, Reason> {
        debug_assert!(old <= self.list_metadata_entries);
        let total = self.list_metadata_entries - old + new;
        limit(
            Resource::TotalListMetadataEntries,
            total,
            crate::MAX_TOTAL_LIST_METADATA_ENTRIES,
        )?;
        Ok(total)
    }

    pub(super) fn validate_list_counts(&self) -> Result<(), Reason> {
        if let Some(id) = self.rows_mismatch() {
            return Err(Reason::ListRows { id });
        }
        if let Some(id) = self
            .batch
            .requests
            .selection_queue
            .iter()
            .filter(|request| self.selection_request_invalid(request))
            .map(|request| request.id)
            .min()
        {
            return Err(Reason::ListSelection { id });
        }
        if let Some(id) = self.metadata_mismatch() {
            return Err(Reason::ListMetadata { id });
        }
        if let Some(id) = self.scroll_mismatch() {
            return Err(Reason::ScrollRequest { id });
        }
        Ok(())
    }

    /// Checks final selectable-list membership, row bounds and single-mode cardinality.
    fn selection_request_invalid(&self, request: &crate::ListSelectionRequest) -> bool {
        let Some(config) = self
            .ids
            .get(&request.id)
            .and_then(|slot| list_config(&self.node(*slot).kind))
        else {
            return true;
        };
        let Some(state) = self.rows.get(&request.id) else {
            return true;
        };
        config.selection.is_none()
            || !crate::selection_ranges_valid(&request.ranges)
            || request.expected_revision > crate::MAX_ID
            || request.ranges.iter().any(|range| {
                u64::from(range.start) + u64::from(range.count) > u64::from(state.count)
            })
            || request
                .anchor
                .into_iter()
                .chain(request.cursor)
                .any(|index| index >= state.count)
            || (config
                .selection
                .is_some_and(|selection| selection.mode == crate::SelectionMode::Single)
                && (request.ranges.len() > 1
                    || request.ranges.first().is_some_and(|range| range.count != 1)))
    }

    /// The smallest scroll target that cannot serve its request in the final tree. A list
    /// takes any target but no animation; a View without a list takes an offset or the end
    /// if exactly one of its axes scrolls, so that the main axis is never a guess (CTL-1).
    fn scroll_mismatch(&self) -> Option<NodeId> {
        self.batch
            .outputs
            .scrolls
            .iter()
            .filter(|request| {
                let Some(&slot) = self.ids.get(&request.id) else {
                    return true;
                };
                let NodeKind::Element(Kind::View(props)) = &self.node(slot).kind else {
                    return true;
                };
                let Some(config) = props.list.as_deref() else {
                    return props.scroll.horizontal() == props.scroll.vertical()
                        || matches!(request.target, crate::ScrollTarget::Index(_));
                };
                if request.animated {
                    return true;
                }
                let crate::ScrollTarget::Index(target) = request.target else {
                    return false;
                };
                let count = if config.windowed {
                    self.rows
                        .get(&request.id)
                        .unwrap_or_else(|| unreachable!("windowed list owns rows"))
                        .count as usize
                } else {
                    self.child_counts.get(request.id)
                };
                target.row() as usize >= count
            })
            .map(|request| request.id)
            .min()
    }

    fn rows_mismatch(&self) -> Option<NodeId> {
        self.batch
            .touched
            .rows
            .iter()
            .copied()
            .filter(|id| {
                self.rows.get(id).is_some_and(|state| {
                    let slot = self
                        .ids
                        .get(id)
                        .copied()
                        .unwrap_or_else(|| unreachable!("rows own a node"));
                    let selectable_fixed = list_config(&self.node(slot).kind)
                        .is_some_and(|config| !config.windowed && config.selection.is_some());
                    (selectable_fixed
                        && !self.batch.requests.rows.contains(id)
                        && self.batch.touched.rows_children.contains(id))
                        || state
                            .mounted
                            .iter()
                            .map(|run| u64::from(run.count))
                            .sum::<u64>()
                            != self.child_counts.get(*id) as u64
                })
            })
            .min()
    }

    /// Rows live outside the inline arena so non-list node sizes stay fixed.
    pub(super) fn sync_rows_mode(
        &mut self,
        slot: Slot,
        journal: &mut Vec<Undo>,
        selection_changed: bool,
    ) {
        let id = self.node(slot).id;
        if selection_changed {
            let mode = list_config(&self.node(slot).kind)
                .and_then(|config| config.selection)
                .map(|config| config.mode);
            let previous_mode = self.selections.get(&id).map(|selection| selection.mode);
            if mode != previous_mode {
                let previous = self.selections.remove(&id);
                self.total_selection_ranges -=
                    previous.as_ref().map_or(0, |state| state.ranges().len());
                if let Some(mode) = mode {
                    self.selections.insert(id, crate::ListSelection::new(mode));
                }
                journal.push(Undo::Selection {
                    id,
                    slot,
                    previous,
                    reset: true,
                });
            }
        }
        let id = self.node(slot).id;
        let windowed = matches!(
            &self.node(slot).kind,
            NodeKind::Element(Kind::View(props))
                if props.list.as_ref().is_some_and(|list| list.windowed || list.selection.is_some())
        );
        // Every create and patch passes here: without a windowed list anywhere there
        // is no mode to leave, so ordinary trees pay no hash lookup.
        if !windowed && self.rows.is_empty() {
            return;
        }
        if windowed {
            self.batch.touched.rows.insert(id);
        }
        if windowed != self.rows.contains_key(&id) {
            let previous = self.rows.remove(&id);
            if windowed {
                let children = self.child_counts.get(id);
                self.rows.insert(
                    id,
                    crate::ListRowsState {
                        children,
                        ..crate::ListRowsState::default()
                    },
                );
            }
            self.batch.touched.rows.insert(id);
            journal.push(Undo::Rows {
                id,
                slot,
                previous,
                reset: true,
                splices: Box::default(),
            });
        }
    }

    /// Borrow the logical declaration of a windowed list, including detached lists.
    #[must_use]
    pub fn list_rows(&self, id: NodeId) -> Option<&crate::ListRowsState> {
        self.rows.get(&id)
    }

    pub(super) fn apply_rows(
        &mut self,
        request: &crate::ListRowsRequest,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let id = request.id;
        let slot = self.slot(id)?;
        if let Some(config) = list_config(&self.node(slot).kind)
            && !config.windowed
            && config.selection.is_some()
            && !(if request.count == 0 {
                request.mounted.is_empty()
            } else {
                request.mounted.as_ref()
                    == [crate::ListRun {
                        start: 0,
                        count: request.count,
                    }]
            })
        {
            return Err(Reason::ListRows { id });
        }
        let state = self.rows.get_mut(&id).ok_or(Reason::Kind { id })?;
        if !self.batch.requests.rows.insert(id) {
            return Err(Reason::ListRows { id });
        }
        let previous = state.clone();
        state.update(request)?;
        journal.push(Undo::Rows {
            id,
            slot,
            previous: Some(previous),
            reset: false,
            splices: request.splices.clone(),
        });
        if list_config(&self.node(slot).kind).is_some_and(|config| config.selection.is_some()) {
            let selection = self
                .selections
                .get_mut(&id)
                .unwrap_or_else(|| unreachable!("selectable list owns state"));
            let previous = selection.clone();
            journal.push(Undo::Selection {
                id,
                slot,
                previous: Some(previous),
                reset: false,
            });
            let previous_count = selection.ranges().len();
            let budget =
                MAX_TOTAL_SELECTION_RANGES - (self.total_selection_ranges - previous_count);
            selection.remap(
                id,
                &request.splices,
                budget.min(crate::MAX_SELECTION_RANGES),
            )?;
            self.total_selection_ranges =
                self.total_selection_ranges - previous_count + selection.ranges().len();
        }
        self.batch.touched.rows.insert(id);
        self.batch.touched.metadata.insert(id);
        Ok(())
    }

    /// Returns the retained range count across attached and detached lists in O(1).
    #[must_use]
    pub const fn total_selection_ranges(&self) -> usize {
        self.total_selection_ranges
    }

    /// Reads native selection for a selectable list, including detached lists.
    #[must_use]
    pub fn list_selection(&self, id: NodeId) -> Option<&crate::ListSelection> {
        self.selections.get(&id)
    }

    /// Applies a native replacement without advancing the tree revision.
    ///
    /// # Errors
    /// Rejects missing/nonselectable targets, invalid ranges/endpoints/cardinality,
    /// aggregate range budget overflow, and exhausted selection revisions.
    /// Failure leaves the state unchanged.
    pub fn select_rows(
        &mut self,
        id: NodeId,
        ranges: Box<[crate::SelectionRange]>,
        anchor: Option<u32>,
        cursor: Option<u32>,
    ) -> Result<bool, Reason> {
        let slot = self.slot(id)?;
        if list_config(&self.node(slot).kind).is_none_or(|config| config.selection.is_none()) {
            return Err(Reason::Kind { id });
        }
        let request = crate::ListSelectionRequest::new(id, 0, ranges, anchor, cursor)
            .map_err(|_| Reason::ListSelection { id })?;
        if self.selection_request_invalid(&request) {
            return Err(Reason::ListSelection { id });
        }
        let selection = self
            .selections
            .get_mut(&id)
            .unwrap_or_else(|| unreachable!("selectable list owns state"));
        let total = self.total_selection_ranges - selection.ranges().len() + request.ranges.len();
        if total > MAX_TOTAL_SELECTION_RANGES {
            return Err(Reason::ListSelection { id });
        }
        let changed = selection.replace(&request)?;
        self.total_selection_ranges = total;
        Ok(changed)
    }

    pub(super) fn apply_selection_requests(
        &mut self,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        for request in std::mem::take(&mut self.batch.requests.selection_queue) {
            let slot = self.slot(request.id)?;
            let selection = self
                .selections
                .get_mut(&request.id)
                .ok_or(Reason::ListSelection { id: request.id })?;
            match request.expected_revision.cmp(&selection.revision()) {
                std::cmp::Ordering::Less => {
                    journal.push(Undo::SelectionReply {
                        id: request.id,
                        reply: SelectionReply::Resync,
                    });
                }
                std::cmp::Ordering::Greater => {
                    return Err(Reason::ListSelection { id: request.id });
                }
                std::cmp::Ordering::Equal => {
                    let total = self.total_selection_ranges - selection.ranges().len()
                        + request.ranges.len();
                    if total > MAX_TOTAL_SELECTION_RANGES {
                        return Err(Reason::ListSelection { id: request.id });
                    }
                    let previous = selection.clone();
                    if selection.replace(&request)? {
                        self.total_selection_ranges = total;
                        journal.push(Undo::Selection {
                            id: request.id,
                            slot,
                            previous: Some(previous),
                            reset: false,
                        });
                        journal.push(Undo::SelectionReply {
                            id: request.id,
                            reply: SelectionReply::Ack,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn request_list_selection(
        &mut self,
        request: crate::ListSelectionRequest,
    ) -> Result<(), Reason> {
        let slot = self.slot(request.id)?;
        if list_config(&self.node(slot).kind).is_none_or(|config| config.selection.is_none()) {
            return Err(Reason::Kind { id: request.id });
        }
        let revision = self
            .selections
            .get(&request.id)
            .unwrap_or_else(|| unreachable!("selectable list owns state"))
            .revision();
        if !self.batch.requests.selections.insert(request.id)
            || request.expected_revision > revision
        {
            return Err(Reason::ListSelection { id: request.id });
        }
        self.batch.requests.selection_queue.push(request);
        Ok(())
    }
}

pub(super) fn list_config(kind: &NodeKind) -> Option<&crate::ListConfig> {
    common_props(kind).and_then(|props| props.list.as_deref())
}

pub(super) fn metadata_len(kind: &NodeKind) -> usize {
    list_config(kind).map_or(0, |config| config.row_metadata.entries().len())
}
