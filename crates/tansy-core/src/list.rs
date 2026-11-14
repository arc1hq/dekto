use crate::{MAX_ID, NodeId, Reason, ValueError};

/// Maximum logical rows, independent of mounted node storage.
pub const MAX_LIST_COUNT: u32 = 1 << 24;

/// Maximum disjoint mounted runs per declaration.
pub const MAX_LIST_RUNS: usize = 16;

/// Maximum logical edits per declaration.
pub const MAX_LIST_SPLICES: usize = 256;

/// A half-open logical range bound to consecutive core children.
/// Nonempty within a validated request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct ListRun {
    /// First logical index.
    pub start: u32,
    /// Number of mounted rows.
    pub count: u32,
}

/// One edit in ascending final coordinates; no keys cross the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct ListSplice {
    /// Edit position against the running count.
    pub at: u32,
    /// Rows removed at this position.
    pub remove: u32,
    /// Rows inserted at this position.
    pub insert: u32,
}

/// Bounded wire declaration. Tree-dependent rules are checked atomically by apply.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<RowsWire>", into = "RowsWire")
)]
pub struct ListRowsRequest {
    pub(crate) id: NodeId,
    pub(crate) revision: u64,
    pub(crate) count: u32,
    pub(crate) mounted: Box<[ListRun]>,
    pub(crate) splices: Box<[ListSplice]>,
}

impl ListRowsRequest {
    /// Target list identity.
    #[must_use]
    pub fn id(&self) -> NodeId {
        self.id
    }

    /// Declared logical revision.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Declared logical count.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Bounded mounted runs in child order.
    #[must_use]
    pub fn mounted(&self) -> &[ListRun] {
        &self.mounted
    }

    /// Bounded logical edits in final coordinates.
    #[must_use]
    pub fn splices(&self) -> &[ListSplice] {
        &self.splices
    }

    /// Constructs bounded owned input, rejecting invalid scalar and collection shapes.
    ///
    /// # Errors
    /// Returns `ListRows` for unsafe revisions, oversized counts/collections or empty edits/runs.
    pub fn new(
        id: NodeId,
        revision: u64,
        count: u32,
        mounted: Box<[ListRun]>,
        splices: Box<[ListSplice]>,
    ) -> Result<Self, ValueError> {
        if revision > MAX_ID
            || count > MAX_LIST_COUNT
            || mounted.len() > MAX_LIST_RUNS
            || splices.len() > MAX_LIST_SPLICES
            || mounted.iter().any(|run| run.count == 0)
            || splices
                .iter()
                .any(|splice| splice.remove == 0 && splice.insert == 0)
        {
            return Err(ValueError::ListRows);
        }
        Ok(Self {
            id,
            revision,
            count,
            mounted,
            splices,
        })
    }
}

/// Retained logical declaration. Storage depends only on runs, never logical count.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListRowsState {
    pub(crate) revision: u64,
    pub(crate) count: u32,
    pub(crate) mounted: Box<[ListRun]>,
    pub(crate) children: usize,
}

impl ListRowsState {
    /// Current logical revision, initially zero on entering windowed mode.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Logical row count; unmounted rows consume no per-row storage.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Mounted runs in core child order.
    #[must_use]
    pub fn mounted(&self) -> &[ListRun] {
        &self.mounted
    }

    /// Updates the declaration atomically, changing nothing on failure.
    pub(crate) fn update(&mut self, request: &ListRowsRequest) -> Result<(), Reason> {
        let fail = || Reason::ListRows { id: request.id };
        let revision = if request.splices.is_empty() {
            Some(self.revision)
        } else {
            self.revision
                .checked_add(1)
                .filter(|value| *value <= MAX_ID)
        };
        if revision != Some(request.revision) {
            return Err(fail());
        }
        let mut count = u64::from(self.count);
        let mut previous_end = 0;
        for splice in &request.splices {
            let at = u64::from(splice.at);
            if at < previous_end || at + u64::from(splice.remove) > count {
                return Err(fail());
            }
            count = count - u64::from(splice.remove) + u64::from(splice.insert);
            previous_end = at + u64::from(splice.insert);
        }
        if count != u64::from(request.count) {
            return Err(fail());
        }
        let mut previous_end = 0;
        for run in &request.mounted {
            let end = u64::from(run.start) + u64::from(run.count);
            if u64::from(run.start) < previous_end || end > count {
                return Err(fail());
            }
            previous_end = end;
        }
        self.revision = request.revision;
        self.count = request.count;
        self.mounted.clone_from(&request.mounted);
        Ok(())
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RowsWire {
    id: NodeId,
    revision: u64,
    count: u32,
    #[serde(deserialize_with = "decode_runs")]
    mounted: Box<[ListRun]>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "decode_splices"
    )]
    splices: Option<Box<[ListSplice]>>,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<RowsWire>> for ListRowsRequest {
    type Error = ValueError;
    fn try_from(
        crate::protocol::MapOnly(value): crate::protocol::MapOnly<RowsWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(
            value.id,
            value.revision,
            value.count,
            value.mounted,
            value.splices.unwrap_or_default(),
        )
    }
}

#[cfg(feature = "serde")]
impl From<ListRowsRequest> for RowsWire {
    fn from(value: ListRowsRequest) -> Self {
        Self {
            id: value.id,
            revision: value.revision,
            count: value.count,
            mounted: value.mounted,
            splices: if value.splices.is_empty() {
                None
            } else {
                Some(value.splices)
            },
        }
    }
}

/// Decodes at most `CAP` entries, each from an object (see `MapOnly`).
#[cfg(feature = "serde")]
fn bounded<'de, D, T, const CAP: usize>(deserializer: D) -> Result<Box<[T]>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    struct Visitor<T, const CAP: usize>(std::marker::PhantomData<T>);
    impl<'de, T: serde::Deserialize<'de>, const CAP: usize> serde::de::Visitor<'de>
        for Visitor<T, CAP>
    {
        type Value = Box<[T]>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("bounded list array of objects")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            if sequence.size_hint().is_some_and(|length| length > CAP) {
                return Err(serde::de::Error::custom("list array cap"));
            }
            let mut values = Vec::new();
            while let Some(crate::protocol::MapOnly(value)) = sequence.next_element()? {
                if values.len() == CAP {
                    return Err(serde::de::Error::custom("list array cap"));
                }
                values.push(value);
            }
            Ok(values.into_boxed_slice())
        }
    }
    deserializer.deserialize_seq(Visitor::<T, CAP>(std::marker::PhantomData))
}

#[cfg(feature = "serde")]
fn decode_runs<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[ListRun]>, D::Error> {
    bounded::<D, ListRun, MAX_LIST_RUNS>(deserializer)
}

#[cfg(feature = "serde")]
fn decode_splices<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<[ListSplice]>>, D::Error> {
    let values = bounded::<D, ListSplice, MAX_LIST_SPLICES>(deserializer)?;
    if values.is_empty() {
        return Err(serde::de::Error::custom("splices must be nonempty"));
    }
    Ok(Some(values))
}

/// Maximum rows in one native range request, excluding the optional focus pin.
pub const MAX_REQUEST_ROWS: u32 = 512;

/// Validated native request: safe revision, ordered bounded range and optional row pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<RangeWire>")
)]
pub struct ListRange {
    revision: u64,
    start: u32,
    end: u32,
    focus: Option<u32>,
    drag: Option<u32>,
}

impl ListRange {
    /// Validates a native logical range and its optional independent pin.
    ///
    /// # Errors
    /// Returns `ValueError::ListRange` for unsafe revisions, reversed or oversized
    /// ranges, endpoints above 2^24, or pins at or above 2^24.
    pub fn new(
        revision: u64,
        start: u32,
        end: u32,
        focus: Option<u32>,
    ) -> Result<Self, ValueError> {
        if revision > MAX_ID
            || start > end
            || end > MAX_LIST_COUNT
            || end - start > MAX_REQUEST_ROWS
            || focus.is_some_and(|row| row >= MAX_LIST_COUNT)
        {
            return Err(ValueError::ListRange);
        }
        Ok(Self {
            revision,
            start,
            end,
            focus,
            drag: None,
        })
    }

    /// Adds a validated independent drag pin without changing the requested range.
    ///
    /// # Errors
    /// Rejects pins at or above the logical row limit.
    pub fn with_drag(mut self, drag: Option<u32>) -> Result<Self, ValueError> {
        if drag.is_some_and(|row| row >= MAX_LIST_COUNT) {
            return Err(ValueError::ListRange);
        }
        self.drag = drag;
        Ok(self)
    }

    /// Returns the separately pinned dragged row, if any.
    #[must_use]
    pub const fn drag(self) -> Option<u32> {
        self.drag
    }

    /// Returns the rows revision against which native computed this request.
    #[must_use]
    pub const fn revision(self) -> u64 {
        self.revision
    }

    /// Returns the first requested logical row.
    #[must_use]
    pub const fn start(self) -> u32 {
        self.start
    }

    /// Returns the exclusive end of the requested range.
    #[must_use]
    pub const fn end(self) -> u32 {
        self.end
    }

    /// Returns the separately pinned logical row, if any.
    #[must_use]
    pub const fn focus(self) -> Option<u32> {
        self.focus
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RangeWire {
    revision: u64,
    start: u32,
    end: u32,
    #[serde(deserialize_with = "deserialize_focus")]
    focus: Option<u32>,
    #[serde(deserialize_with = "deserialize_focus")]
    drag: Option<u32>,
}

// deserialize_with makes null legal while requiring the field to be present.
#[cfg(feature = "serde")]
fn deserialize_focus<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<RangeWire>> for ListRange {
    type Error = ValueError;

    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<RangeWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.revision, wire.start, wire.end, wire.focus)?.with_drag(wire.drag)
    }
}

#[cfg(test)]
// Tests assert construction and application succeed at known valid boundaries.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn exhausted_revisions_and_bounded_splice_passes() {
        let id = NodeId::new(crate::FIRST_NODE_ID).unwrap();
        let mut state = ListRowsState {
            revision: MAX_ID,
            ..ListRowsState::default()
        };
        let echo = ListRowsRequest::new(id, MAX_ID, 0, Box::default(), Box::default()).unwrap();
        state.update(&echo).unwrap();
        let request = ListRowsRequest::new(
            id,
            MAX_ID,
            1,
            Box::default(),
            Box::new([ListSplice {
                at: 0,
                remove: 0,
                insert: 1,
            }]),
        )
        .unwrap();
        let before = state.clone();
        assert_eq!(state.update(&request), Err(Reason::ListRows { id }));
        assert_eq!(state, before);
        for count in [256, MAX_LIST_COUNT] {
            let mut state = ListRowsState {
                count,
                children: 100_000,
                ..ListRowsState::default()
            };
            let splices = (0..MAX_LIST_SPLICES)
                .map(|_| ListSplice {
                    at: 0,
                    remove: 1,
                    insert: 0,
                })
                .collect();
            let request = ListRowsRequest::new(
                id,
                1,
                count - u32::try_from(MAX_LIST_SPLICES).unwrap(),
                Box::default(),
                splices,
            )
            .unwrap();
            state.update(&request).unwrap();
            assert_eq!(
                state.count,
                count - u32::try_from(MAX_LIST_SPLICES).unwrap()
            );
            assert!(state.mounted.is_empty());
            assert_eq!(state.children, 100_000);
        }
    }
}

/// Maximum sparse metadata entries in one list declaration.
pub const MAX_LIST_METADATA_ENTRIES: usize = 65_536;

/// Maximum submitted entries, including repeated replacements, in one batch.
pub const MAX_BATCH_LIST_METADATA_ENTRIES: usize = 262_144;

/// Maximum sparse metadata entries retained across all live lists.
pub const MAX_TOTAL_LIST_METADATA_ENTRIES: usize = 262_144;

/// Classification of a logical row; unspecified rows are ordinary items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ListRowKind {
    /// Ordinary item, explicitly present only when sticky.
    Item,
    /// Section boundary, optionally sticky.
    Header,
    /// Non-item content which cannot stick.
    Decoration,
}

/// Compact validated metadata for one logical row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        try_from = "crate::protocol::MapOnly<MetadataEntryWire>",
        into = "MetadataEntryWire"
    )
)]
pub struct ListRowMetadata {
    index: u32,
    kind: ListRowKind,
    sticky: bool,
}

impl ListRowMetadata {
    /// Constructs a valid entry, rejecting redundant items and sticky decorations.
    ///
    /// # Errors
    /// Returns `ListMetadata` for invalid indices or kind/sticky combinations.
    pub fn new(index: u32, kind: ListRowKind, sticky: bool) -> Result<Self, ValueError> {
        if index >= MAX_LIST_COUNT
            || (kind == ListRowKind::Item && !sticky)
            || (kind == ListRowKind::Decoration && sticky)
        {
            return Err(ValueError::ListMetadata);
        }
        Ok(Self {
            index,
            kind,
            sticky,
        })
    }

    /// Logical index in the full flattened row order.
    #[must_use]
    pub fn index(self) -> u32 {
        self.index
    }

    /// Logical row classification.
    #[must_use]
    pub fn kind(self) -> ListRowKind {
        self.kind
    }

    /// Whether this row may stick.
    #[must_use]
    pub fn sticky(self) -> bool {
        self.sticky
    }
}

/// Immutable bounded sorted table. Cloning shares entries with the undo journal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListMetadata(std::sync::Arc<[ListRowMetadata]>);

impl ListMetadata {
    /// Validates length and ordering before copying borrowed entries.
    ///
    /// # Errors
    /// Returns `ListMetadata` for oversized, unsorted or duplicate entries.
    pub fn new(entries: &[ListRowMetadata]) -> Result<Self, ValueError> {
        if entries.len() > MAX_LIST_METADATA_ENTRIES
            || entries
                .iter()
                .zip(entries.iter().skip(1))
                .any(|(previous, next)| previous.index >= next.index)
        {
            return Err(ValueError::ListMetadata);
        }
        Ok(Self(entries.into()))
    }

    /// Sorted entries; empty tables canonically represent absence.
    #[must_use]
    pub fn entries(&self) -> &[ListRowMetadata] {
        &self.0
    }

    /// Whether the declaration has no overrides.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MetadataEntryWire {
    index: u32,
    kind: ListRowKind,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "metadata_sticky"
    )]
    sticky: bool,
}

#[cfg(feature = "serde")]
fn metadata_sticky<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    if <bool as serde::Deserialize>::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("sticky must be true"))
    }
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<MetadataEntryWire>> for ListRowMetadata {
    type Error = ValueError;
    fn try_from(
        crate::protocol::MapOnly(value): crate::protocol::MapOnly<MetadataEntryWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(value.index, value.kind, value.sticky)
    }
}

#[cfg(feature = "serde")]
impl From<ListRowMetadata> for MetadataEntryWire {
    fn from(value: ListRowMetadata) -> Self {
        Self {
            index: value.index,
            kind: value.kind,
            sticky: value.sticky,
        }
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for ListMetadata {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(self.entries(), serializer)
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for ListMetadata {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = bounded::<D, ListRowMetadata, MAX_LIST_METADATA_ENTRIES>(deserializer)?;
        Self::new(&entries).map_err(serde::de::Error::custom)
    }
}

#[cfg(all(test, feature = "serde"))]
// Tests deliberately unwrap valid setup and assert rejection results.
#[allow(clippy::unwrap_used)]
mod metadata_tests {
    use super::*;
    use crate::{Batch, ListConfig, Op, PROTOCOL_VERSION, Patch, PropsPatch, Tree};
    use serde_json::json;

    #[test]
    fn compact_validated_shared_metadata() {
        assert!(size_of::<ListRowMetadata>() <= 16);
        let entry = ListRowMetadata::new(0, ListRowKind::Header, true).unwrap();
        let table = ListMetadata::new(&[entry]).unwrap();
        let shared = table.clone();
        assert!(std::sync::Arc::ptr_eq(&table.0, &shared.0));
        assert!(ListMetadata::new(&[entry, entry]).is_err());
        assert!(ListMetadata::new(&vec![entry; MAX_LIST_METADATA_ENTRIES + 1]).is_err());
        let oversized = (0..=MAX_LIST_METADATA_ENTRIES)
            .map(|index| json!({"index": index, "kind": "header"}))
            .collect::<Vec<_>>();
        assert!(serde_json::from_value::<ListMetadata>(json!(oversized)).is_err());
        println!("ListRowMetadata={}", size_of::<ListRowMetadata>());
        assert!(ListRowMetadata::new(MAX_LIST_COUNT, ListRowKind::Header, false).is_err());
        assert!(ListRowMetadata::new(0, ListRowKind::Item, false).is_err());
        assert!(ListRowMetadata::new(0, ListRowKind::Decoration, true).is_err());
        let config: ListConfig =
            serde_json::from_value(json!({"axis":"vertical","item_extent":20,"row_metadata":[]}))
                .unwrap();
        assert!(
            serde_json::to_value(config)
                .unwrap()
                .get("row_metadata")
                .is_none()
        );
    }

    #[test]
    fn replacement_reset_and_rollback_restore_shared_table() {
        let mut tree = Tree::new();
        let original: Batch = serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":[{"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":20,"row_metadata":[{"index":0,"kind":"header"}]}}}}]})).unwrap();
        let mut original = original;
        original.ops.extend([
            Op::Create {
                id: NodeId::new(65537).unwrap(),
                kind: crate::Kind::View(crate::Props::default()),
            },
            Op::Create {
                id: NodeId::new(65538).unwrap(),
                kind: crate::Kind::View(crate::Props::default()),
            },
            Op::Append {
                parent: NodeId::new(65536).unwrap(),
                child: NodeId::new(65537).unwrap(),
            },
            Op::Append {
                parent: NodeId::new(65536).unwrap(),
                child: NodeId::new(65538).unwrap(),
            },
        ]);
        tree.apply(original).unwrap();
        let before = tree.clone();
        let replacement = json!({"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20,"row_metadata":[{"index":1,"kind":"item","sticky":true}]}}}});
        let failing = serde_json::from_value(
            json!({"version":PROTOCOL_VERSION,"ops":[replacement,{"op":"destroy","id":70000}]}),
        )
        .unwrap();
        assert!(tree.apply(failing).is_err());
        assert_eq!(tree, before);
        tree.apply(
            serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":[replacement]}))
                .unwrap(),
        )
        .unwrap();
        assert_ne!(tree, before);
        tree.apply(serde_json::from_value(json!({"version":PROTOCOL_VERSION,"ops":[{"op":"patch","id":65536,"props":{"list":{"set":{"axis":"vertical","item_extent":20}}}}]})).unwrap()).unwrap();
        let config = ListConfig {
            outline: false,
            axis: crate::ListAxis::Vertical,
            reorder: false,
            selection: None,
            windowed: false,
            extent: crate::ListExtent::Fixed(crate::ItemExtent::new(20.0).unwrap()),
            overscan: None,
            row_metadata: ListMetadata::new(
                &(0..65_536)
                    .map(|index| ListRowMetadata::new(index, ListRowKind::Header, false).unwrap())
                    .collect::<Vec<_>>(),
            )
            .unwrap(),
        };
        let batch = Batch {
            version: PROTOCOL_VERSION,
            ops: (0..5)
                .map(|_| Op::Patch {
                    id: NodeId::new(65536).unwrap(),
                    props: PropsPatch {
                        list: Some(Box::new(Patch::Set(config.clone()))),
                        ..PropsPatch::default()
                    },
                })
                .collect(),
        };
        assert!(serde_json::from_value::<Batch>(serde_json::to_value(&batch).unwrap()).is_err());
        let before = tree.clone();
        let error = tree.apply(batch).unwrap_err();
        assert!(matches!(
            error,
            crate::ApplyError::Batch {
                reason: Reason::Limit {
                    resource: crate::Resource::BatchListMetadataEntries,
                    ..
                }
            }
        ));
        assert_eq!(tree, before);
    }
}

/// Maximum canonical ranges in one selection snapshot or request.
pub const MAX_SELECTION_RANGES: usize = 4096;

/// Native list selection cardinality policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SelectionMode {
    /// At most one row.
    Single,
    /// Any bounded canonical set of rows.
    Multiple,
}

/// Native highlight policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SelectionHighlight {
    /// Paint the platform selection highlight.
    #[default]
    Native,
    /// Suppress the native highlight.
    None,
}

/// Exact selection declaration; omitted fields use native defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::MapOnly<SelectionConfigWire>")
)]
pub struct SelectionConfig {
    /// Selection cardinality.
    pub mode: SelectionMode,
    /// Whether native input may clear the last selected row.
    pub allow_empty: bool,
    /// Native highlight policy.
    pub highlight: SelectionHighlight,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionConfigWire {
    mode: SelectionMode,
    #[serde(default = "selection_allows_empty")]
    allow_empty: bool,
    #[serde(default)]
    highlight: SelectionHighlight,
}

#[cfg(feature = "serde")]
const fn selection_allows_empty() -> bool {
    true
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<SelectionConfigWire>> for SelectionConfig {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SelectionConfigWire>) -> Self {
        Self {
            mode: wire.mode,
            allow_empty: wire.allow_empty,
            highlight: wire.highlight,
        }
    }
}

/// One nonempty half-open range of logical row indices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::MapOnly<SelectionRangeWire>")
)]
pub struct SelectionRange {
    /// First row index.
    pub start: u32,
    /// Number of rows.
    pub count: u32,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionRangeWire {
    start: u32,
    count: u32,
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<SelectionRangeWire>> for SelectionRange {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SelectionRangeWire>) -> Self {
        Self {
            start: wire.start,
            count: wire.count,
        }
    }
}

/// Checks the bounded canonical range representation without expanding row indices.
#[must_use]
pub fn selection_ranges_valid(ranges: &[SelectionRange]) -> bool {
    let mut previous_end = None;
    ranges.len() <= MAX_SELECTION_RANGES
        && ranges.iter().all(|range| {
            let start = u64::from(range.start);
            let valid = range.count > 0 && previous_end.is_none_or(|end| start > end);
            previous_end = Some(start + u64::from(range.count));
            valid
        })
}

#[cfg(test)]
thread_local! {
    static SELECTION_REMAP_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Native retained selection; storage is bounded by ranges, never logical rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListSelection {
    pub(crate) mode: SelectionMode,
    ranges: std::sync::Arc<[SelectionRange]>,
    anchor: Option<u32>,
    cursor: Option<u32>,
    revision: u64,
}

impl ListSelection {
    pub(crate) fn new(mode: SelectionMode) -> Self {
        Self {
            mode,
            ranges: std::sync::Arc::default(),
            anchor: None,
            cursor: None,
            revision: 0,
        }
    }

    /// Canonical half-open selected logical ranges.
    #[must_use]
    pub fn ranges(&self) -> &[SelectionRange] {
        &self.ranges
    }

    /// Fixed extension endpoint, if it survived the last row edit.
    #[must_use]
    pub fn anchor(&self) -> Option<u32> {
        self.anchor
    }

    /// Active logical row, if it survived the last row edit.
    #[must_use]
    pub fn cursor(&self) -> Option<u32> {
        self.cursor
    }

    /// Native revision; row remaps do not advance it.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Tests membership without expanding selected rows.
    #[must_use]
    pub fn contains(&self, index: u32) -> bool {
        let position = self.ranges.partition_point(|range| range.start <= index);
        position
            .checked_sub(1)
            .and_then(|position| self.ranges.get(position))
            .is_some_and(|range| index - range.start < range.count)
    }

    pub(crate) fn replace(&mut self, request: &ListSelectionRequest) -> Result<bool, Reason> {
        if self.ranges.as_ref() == request.ranges.as_ref()
            && self.anchor == request.anchor
            && self.cursor == request.cursor
        {
            return Ok(false);
        }
        let revision = self
            .revision
            .checked_add(1)
            .filter(|revision| *revision <= MAX_ID)
            .ok_or(Reason::ListSelection { id: request.id })?;
        self.ranges = request.ranges.clone().into();
        self.anchor = request.anchor;
        self.cursor = request.cursor;
        self.revision = revision;
        Ok(true)
    }

    /// Snapshot in the caller's current logical row space.
    #[must_use]
    pub fn snapshot(&self, rows_revision: u64, sync: bool) -> SelectionChange {
        SelectionChange {
            revision: self.revision,
            rows_revision,
            ranges: self.ranges.to_vec().into_boxed_slice(),
            anchor: self.anchor,
            cursor: self.cursor,
            sync,
        }
    }

    pub(crate) fn remap(
        &mut self,
        id: NodeId,
        splices: &[ListSplice],
        range_budget: usize,
    ) -> Result<(), Reason> {
        debug_assert!(range_budget >= self.ranges.len());
        let Some(first) = splices.first() else {
            return Ok(());
        };
        // Appending after the entire selection preserves the shared range allocation.
        if self
            .ranges
            .last()
            .is_none_or(|range| range.start + range.count <= first.at)
            && self.anchor.is_none_or(|index| index < first.at)
            && self.cursor.is_none_or(|index| index < first.at)
        {
            return Ok(());
        }
        let mut ranges = Vec::<SelectionRange>::new();
        let mut bridges = Vec::new();
        let mut previous_source = None;
        let mut source_index = 0;
        let mut source_start = 0_i64;
        let mut offset = 0_i64;
        let mut selected = self.ranges.iter().peekable();
        let mut anchor = None;
        let mut cursor = None;
        // Each survivor segment and selected range is visited once. Inserted rows
        // lie between segments; budget overflow may bridge those gaps below.
        for splice in splices.iter().map(Some).chain(std::iter::once(None)) {
            let source_end = splice.map_or(i64::from(MAX_LIST_COUNT), |splice| {
                i64::from(splice.at) - offset
            });
            while let Some(range) = selected.peek() {
                #[cfg(test)]
                SELECTION_REMAP_VISITS.with(|visits| visits.set(visits.get() + 1));
                let start = i64::from(range.start).max(source_start);
                let end = (i64::from(range.start) + i64::from(range.count)).min(source_end);
                if start < end {
                    let count =
                        u32::try_from(end - start).map_err(|_| Reason::ListSelection { id })?;
                    let start =
                        u32::try_from(start + offset).map_err(|_| Reason::ListSelection { id })?;
                    if let Some(previous) = ranges
                        .last_mut()
                        .filter(|previous| previous.start + previous.count == start)
                    {
                        previous.count += count;
                    } else {
                        bridges.push(previous_source == Some(source_index));
                        ranges.push(SelectionRange { start, count });
                    }
                }
                if start < end {
                    previous_source = Some(source_index);
                }
                if i64::from(range.start) + i64::from(range.count) > source_end {
                    break;
                }
                selected.next();
                source_index += 1;
            }
            for (endpoint, mapped) in [(self.anchor, &mut anchor), (self.cursor, &mut cursor)] {
                if let Some(index) = endpoint
                    .map(i64::from)
                    .filter(|index| *index >= source_start && *index < source_end)
                {
                    *mapped = Some(
                        u32::try_from(index + offset).map_err(|_| Reason::ListSelection { id })?,
                    );
                }
            }
            if let Some(splice) = splice {
                source_start = source_end + i64::from(splice.remove);
                offset += i64::from(splice.insert) - i64::from(splice.remove);
            }
        }
        // Reserve all surviving ranges first. If splitting exceeds either budget,
        // bridge the rightmost insertion gaps within the same original range.
        let mut excess = ranges.len().saturating_sub(range_budget);
        for bridge in bridges.iter_mut().rev() {
            if *bridge && excess > 0 {
                excess -= 1;
            } else {
                *bridge = false;
            }
        }
        debug_assert_eq!(excess, 0);
        let mut bounded = Vec::<SelectionRange>::with_capacity(ranges.len().min(range_budget));
        for (range, bridge) in ranges.into_iter().zip(bridges) {
            if let Some(previous) = bounded.last_mut().filter(|_| bridge) {
                previous.count = range.start + range.count - previous.start;
            } else {
                bounded.push(range);
            }
        }
        self.anchor = anchor;
        self.cursor = cursor;
        self.ranges = bounded.into();
        Ok(())
    }
}

/// Conditional list-selection replacement, validated independently of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<SelectionRequestWire>")
)]
pub struct ListSelectionRequest {
    /// Target selectable list.
    pub id: NodeId,
    /// Last observed native selection revision.
    pub expected_revision: u64,
    /// Canonical logical ranges.
    pub ranges: Box<[SelectionRange]>,
    /// Fixed extension endpoint, absent when none.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub anchor: Option<u32>,
    /// Active row, absent when none.
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))]
    pub cursor: Option<u32>,
}

impl ListSelectionRequest {
    /// Validates safe revision, canonical ranges and bounded optional row indices.
    ///
    /// # Errors
    /// Returns `ListSelection` for any invalid field.
    pub fn new(
        id: NodeId,
        expected_revision: u64,
        ranges: Box<[SelectionRange]>,
        anchor: Option<u32>,
        cursor: Option<u32>,
    ) -> Result<Self, ValueError> {
        if expected_revision > MAX_ID
            || !selection_ranges_valid(&ranges)
            || anchor
                .into_iter()
                .chain(cursor)
                .any(|index| index >= MAX_LIST_COUNT)
        {
            return Err(ValueError::ListSelection);
        }
        Ok(Self {
            id,
            expected_revision,
            ranges,
            anchor,
            cursor,
        })
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionRequestWire {
    id: NodeId,
    expected_revision: u64,
    #[serde(deserialize_with = "decode_selection_ranges")]
    ranges: Box<[SelectionRange]>,
    #[serde(default, deserialize_with = "crate::protocol::present")]
    anchor: Option<u32>,
    #[serde(default, deserialize_with = "crate::protocol::present")]
    cursor: Option<u32>,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<SelectionRequestWire>> for ListSelectionRequest {
    type Error = ValueError;
    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SelectionRequestWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(
            wire.id,
            wire.expected_revision,
            wire.ranges,
            wire.anchor,
            wire.cursor,
        )
    }
}

#[cfg(feature = "serde")]
fn decode_selection_ranges<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[SelectionRange]>, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Box<[SelectionRange]>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("canonical bounded selection ranges")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            if sequence
                .size_hint()
                .is_some_and(|length| length > MAX_SELECTION_RANGES)
            {
                return Err(serde::de::Error::custom("selection range cap"));
            }
            let mut ranges = Vec::new();
            let mut previous_end = None;
            while let Some(range) = sequence.next_element::<SelectionRange>()? {
                if ranges.len() == MAX_SELECTION_RANGES
                    || range.count == 0
                    || previous_end.is_some_and(|end| u64::from(range.start) <= end)
                {
                    return Err(serde::de::Error::custom("noncanonical selection ranges"));
                }
                previous_end = Some(u64::from(range.start) + u64::from(range.count));
                ranges.push(range);
            }
            Ok(ranges.into_boxed_slice())
        }
    }
    deserializer.deserialize_seq(Visitor)
}

/// Latest native selection snapshot in an explicitly revisioned row space.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<SelectionChangeWire>")
)]
pub struct SelectionChange {
    /// Native selection revision.
    pub revision: u64,
    /// Logical row-space revision.
    pub rows_revision: u64,
    /// Canonical logical ranges.
    pub ranges: Box<[SelectionRange]>,
    /// Fixed extension endpoint, or null.
    pub anchor: Option<u32>,
    /// Active row, or null.
    pub cursor: Option<u32>,
    /// Whether this snapshot only acknowledges a controlled request.
    pub sync: bool,
}

impl SelectionChange {
    /// Keeps the newest snapshot without hiding an undelivered native change.
    #[must_use]
    pub fn coalesce(self, mut next: Self) -> Self {
        next.sync &= self.sync;
        next
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectionChangeWire {
    revision: u64,
    rows_revision: u64,
    #[serde(deserialize_with = "decode_selection_ranges")]
    ranges: Box<[SelectionRange]>,
    #[serde(deserialize_with = "crate::protocol::required_nullable")]
    anchor: Option<u32>,
    #[serde(deserialize_with = "crate::protocol::required_nullable")]
    cursor: Option<u32>,
    sync: bool,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<SelectionChangeWire>> for SelectionChange {
    type Error = ValueError;
    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SelectionChangeWire>,
    ) -> Result<Self, Self::Error> {
        if wire.rows_revision > MAX_ID {
            return Err(ValueError::ListSelection);
        }
        let request = ListSelectionRequest::new(
            NodeId::new(0)?,
            wire.revision,
            wire.ranges,
            wire.anchor,
            wire.cursor,
        )?;
        Ok(Self {
            revision: request.expected_revision,
            rows_revision: wire.rows_revision,
            ranges: request.ranges,
            anchor: request.anchor,
            cursor: request.cursor,
            sync: wire.sync,
        })
    }
}

/// Ordered primary double-click on a mounted selectable item row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "crate::protocol::MapOnly<RowActionWire>")
)]
pub struct RowAction {
    /// Mounted wrapper identity.
    pub row: NodeId,
    /// Logical row index.
    pub index: u32,
}

#[cfg(feature = "serde")]
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RowActionWire {
    row: NodeId,
    index: u32,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<RowActionWire>> for RowAction {
    type Error = ValueError;
    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<RowActionWire>,
    ) -> Result<Self, Self::Error> {
        if wire.index >= MAX_LIST_COUNT {
            return Err(ValueError::ListSelection);
        }
        Ok(Self {
            row: wire.row,
            index: wire.index,
        })
    }
}

#[cfg(all(test, feature = "serde"))]
// Test fixtures intentionally fail loudly when construction or expected application fails.
#[allow(clippy::unwrap_used)]
mod selection_wire_tests {
    use crate::{Batch, Event, NodeId, PROTOCOL_VERSION, Tree};
    use serde_json::{Value, json};

    fn batch(ops: Value) -> Batch {
        serde_json::from_value(Value::Object(
            [
                (String::from("version"), json!(PROTOCOL_VERSION)),
                (String::from("ops"), ops),
            ]
            .into_iter()
            .collect(),
        ))
        .unwrap()
    }

    fn setup() -> Tree {
        let mut tree = Tree::new();
        tree.add_root(NodeId::new(0).unwrap()).unwrap();
        tree.apply(batch(json!([
            {"op":"create","id":65536,"kind":{"view":{"list":{"axis":"vertical","item_extent":28,"selection":{"mode":"multiple"}}}}},
            {"op":"create","id":65537,"kind":{"view":{}}},
            {"op":"create","id":65538,"kind":{"text":{}}},
            {"op":"append","parent":65536,"child":65537},
            {"op":"append","parent":65536,"child":65538},
            {"op":"list_rows","id":65536,"revision":1,"count":2,"mounted":[{"start":0,"count":2}],"splices":[{"at":0,"remove":0,"insert":2}]}
        ]))).unwrap();
        tree
    }

    #[test]
    fn nonwindowed_selection_requires_rows_on_every_children_change() {
        let mut tree = setup();
        let before = tree.clone();
        let error = tree
            .apply(batch(json!([{"op":"remove","parent":65536,"child":65537},{"op":"append","parent":65536,"child":65537}])))
            .unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({"level":"batch","reason":{"code":"list_rows","id":65536}})
        );
        assert_eq!(tree, before);
        tree.apply(batch(json!([{"op":"patch","id":65536,"props":{}}])))
            .unwrap();
        tree.apply(batch(json!([
            {"op":"remove","parent":65536,"child":65537},{"op":"append","parent":65536,"child":65537},
            {"op":"list_rows","id":65536,"revision":2,"count":2,"mounted":[{"start":0,"count":2}],"splices":[{"at":0,"remove":1,"insert":0},{"at":1,"remove":0,"insert":1}]}
        ]))).unwrap();
    }

    #[test]
    fn full_mounted_run_and_final_selection_bounds_are_checked_atomically() {
        let mut tree = setup();
        for mounted in [
            json!([]),
            json!([{"start":1,"count":1}]),
            json!([{"start":0,"count":1},{"start":1,"count":1}]),
        ] {
            assert!(
                tree.apply(batch(
                    json!([{"op":"list_rows","id":65536,"revision":1,"count":2,"mounted":mounted}])
                ))
                .is_err()
            );
        }
        for fields in [
            json!({"ranges":[{"start":1,"count":2}]}),
            json!({"ranges":[],"cursor":2}),
            json!({"ranges":[],"anchor":2}),
        ] {
            let mut request = json!({"op":"set_list_selection","id":65536,"expected_revision":0});
            request
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            let before = tree.clone();
            assert_eq!(
                serde_json::to_value(tree.apply(batch(json!([request]))).unwrap_err()).unwrap(),
                json!({"level":"batch","reason":{"code":"list_selection","id":65536}})
            );
            assert_eq!(tree, before);
        }
        tree.apply(batch(json!([{"op":"set_list_selection","id":65536,"expected_revision":0,"ranges":[{"start":0,"count":2}]}]))).unwrap();
    }

    #[test]
    fn selected_overlay_flags_equality_reset_and_rollback() {
        let mut tree = setup();
        let target = NodeId::new(65538).unwrap();
        for value in [json!("keep"), json!("reset"), json!({"set":{}})] {
            let changes = tree
                .apply(batch(
                    json!([{"op":"patch","id":65538,"props":{"selected_style":value}}]),
                ))
                .unwrap();
            assert!(changes.live.iter().all(|change| !change.selected_style()));
        }
        let update =
            json!({"op":"patch","id":65538,"props":{"selected_style":{"set":{"opacity":0.5}}}});
        let changes = tree.apply(batch(json!([update.clone()]))).unwrap();
        assert!(
            changes.live.iter().any(|change| change.id == target
                && change.selected_style()
                && !change.layout_style)
        );
        assert!(tree.apply(batch(json!([update]))).unwrap().live.is_empty());
        let before = tree.clone();
        assert!(tree.apply(batch(json!([{"op":"patch","id":65538,"props":{"selected_style":"reset"}},{"op":"destroy","id":99999}]))).is_err());
        assert_eq!(tree, before);
        for id in [0, 65536] {
            let update = json!({"op":"patch","id":id,"props":{"selected_style":{"set":{"width":{"points":22}}}}});
            if id == 0 {
                assert!(tree.apply(batch(json!([update]))).is_err());
            } else {
                assert!(
                    tree.apply(batch(json!([update])))
                        .unwrap()
                        .live
                        .iter()
                        .any(|change| change.selected_style() && change.layout_style)
                );
            }
        }
    }

    #[test]
    fn selection_kind_single_mode_and_net_zero_overlay_rules() {
        let mut tree = setup();
        let selection_patch = json!({"list":{"set":{"axis":"vertical","item_extent":28,"selection":{"mode":"single"}}}});
        let before = tree.clone();
        let error = tree
            .apply(batch(
                json!([{"op":"patch","id":65538,"props":selection_patch}]),
            ))
            .unwrap_err();
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            json!({"level":"op","op":0,"reason":{"code":"kind","id":65538}})
        );
        assert_eq!(tree, before);
        tree.apply(batch(
            json!([{"op":"patch","id":65536,"props":selection_patch}]),
        ))
        .unwrap();
        for ranges in [
            json!([{"start":0,"count":2}]),
            json!([{"start":0,"count":1},{"start":2,"count":1}]),
        ] {
            assert!(tree.apply(batch(json!([{"op":"set_list_selection","id":65536,"expected_revision":0,"ranges":ranges}]))).is_err());
        }
        let changes = tree
            .apply(batch(json!([
                {"op":"patch","id":65538,"props":{"selected_style":{"set":{"opacity":0.5}}}},
                {"op":"patch","id":65538,"props":{"selected_style":"reset"}}
            ])))
            .unwrap();
        assert!(changes.live.is_empty());
        tree.apply(batch(
            json!([{"op":"patch","id":65538,"props":{"selected_style":{"set":{"opacity":0.5}}}}]),
        ))
        .unwrap();
        let changes = tree
            .apply(batch(
                json!([{"op":"patch","id":65538,"props":{"selected_style":"reset"}}]),
            ))
            .unwrap();
        assert!(
            changes
                .live
                .iter()
                .any(|change| change.selected_style() && !change.layout_style)
        );
    }

    #[test]
    fn selection_coalescing_keeps_native_change_and_counts_payload() {
        let event: Event = serde_json::from_value(json!({"node":65536,"kind":"selection_change","revision":1,"rows_revision":2,"ranges":[{"start":0,"count":1}],"anchor":null,"cursor":0,"sync":false,"priority":"discrete"})).unwrap();
        assert_eq!(event.kind.payload_bytes(), 8);
        assert_eq!(
            event.kind.delivery(),
            crate::Delivery::Latest(crate::Channel::Selection)
        );
        let crate::EventKind::SelectionChange(change) = event.kind else {
            unreachable!()
        };
        let mut next = (*change).clone();
        next.sync = true;
        next.revision = 2;
        let coalesced = change.coalesce(next);
        assert!(!coalesced.sync);
        assert_eq!(coalesced.revision, 2);
        assert_eq!(size_of::<crate::Props>(), 64);
        assert_eq!(size_of::<crate::PropsPatch>(), 120);
        assert_eq!(size_of::<crate::EventKind>(), 80);
        assert_eq!(size_of::<crate::NodeChange>(), 32);
        assert_eq!(size_of::<crate::SelectionRange>(), 8);
    }
}

#[cfg(test)]
mod retained_selection_tests {
    use super::*;

    #[test]
    fn overflow_bridges_rightmost_insertions_first() -> Result<(), ValueError> {
        let id = NodeId::new(65536)?;
        let mut selection = ListSelection::new(SelectionMode::Multiple);
        let request = ListSelectionRequest::new(
            id,
            0,
            Box::new([SelectionRange {
                start: 0,
                count: 10,
            }]),
            None,
            None,
        )?;
        assert!(selection.replace(&request).is_ok());
        assert!(
            selection
                .remap(
                    id,
                    &[
                        ListSplice {
                            at: 2,
                            remove: 0,
                            insert: 1
                        },
                        ListSplice {
                            at: 5,
                            remove: 0,
                            insert: 1
                        },
                    ],
                    2
                )
                .is_ok()
        );
        assert_eq!(
            selection.ranges(),
            &[
                SelectionRange { start: 0, count: 2 },
                SelectionRange { start: 3, count: 9 },
            ]
        );
        Ok(())
    }

    #[test]
    fn append_after_selection_reuses_ranges_without_visiting_them() -> Result<(), ValueError> {
        let mut selection = ListSelection::new(SelectionMode::Multiple);
        selection.ranges = (0..4096)
            .map(|index| SelectionRange {
                start: index * 2,
                count: 1,
            })
            .collect();
        let previous = selection.clone();
        SELECTION_REMAP_VISITS.with(|visits| visits.set(0));
        assert!(
            selection
                .remap(
                    NodeId::new(65536)?,
                    &[ListSplice {
                        at: 100_000,
                        remove: 0,
                        insert: 1
                    }],
                    MAX_SELECTION_RANGES,
                )
                .is_ok()
        );
        assert_eq!(SELECTION_REMAP_VISITS.with(std::cell::Cell::get), 0);
        assert!(std::sync::Arc::ptr_eq(&selection.ranges, &previous.ranges));
        Ok(())
    }

    #[test]
    fn remap_visits_ranges_and_splices_without_expanding_rows() -> Result<(), ValueError> {
        let mut selection = ListSelection::new(SelectionMode::Multiple);
        selection.ranges = (0..4096)
            .map(|index| SelectionRange {
                start: index * 20,
                count: 10,
            })
            .collect();
        let splices: Vec<_> = (0..256)
            .map(|index| ListSplice {
                at: index * 21 + 10,
                remove: 0,
                insert: 1,
            })
            .collect();
        SELECTION_REMAP_VISITS.with(|visits| visits.set(0));
        assert!(
            selection
                .remap(NodeId::new(65536)?, &splices, MAX_SELECTION_RANGES)
                .is_ok()
        );
        assert!(SELECTION_REMAP_VISITS.with(std::cell::Cell::get) <= 4096 + 256);
        assert_eq!(selection.ranges().len(), 4096);
        Ok(())
    }

    #[test]
    fn exhausted_selection_revision_refuses_real_change_but_accepts_echo() -> Result<(), ValueError>
    {
        let id = NodeId::new(65536)?;
        let mut selection = ListSelection::new(SelectionMode::Multiple);
        selection.revision = MAX_ID;
        let echo = ListSelectionRequest::new(id, MAX_ID, Box::default(), None, None)?;
        assert_eq!(selection.replace(&echo), Ok(false));
        let request = ListSelectionRequest::new(
            id,
            MAX_ID,
            Box::new([SelectionRange { start: 1, count: 1 }]),
            None,
            None,
        )?;
        let before = selection.clone();
        assert_eq!(
            selection.replace(&request),
            Err(Reason::ListSelection { id })
        );
        assert_eq!(selection, before);
        Ok(())
    }

    #[test]
    fn interval_remap_matches_row_model_for_all_small_single_edits() -> Result<(), ValueError> {
        let id = NodeId::new(65536)?;
        for bits in 0_u32..256 {
            for at in 0..=8 {
                for remove in 0..=8 - at {
                    for insert in 0..=2 {
                        let mut selection = ListSelection::new(SelectionMode::Multiple);
                        let mut ranges = Vec::<SelectionRange>::new();
                        let mut rows = Vec::new();
                        for index in 0..8 {
                            let selected = bits & (1 << index) != 0;
                            rows.push(selected);
                            if selected {
                                if let Some(previous) = ranges
                                    .last_mut()
                                    .filter(|range| range.start + range.count == index)
                                {
                                    previous.count += 1;
                                } else {
                                    ranges.push(SelectionRange {
                                        start: index,
                                        count: 1,
                                    });
                                }
                            }
                        }
                        selection.ranges = ranges.into();
                        selection.anchor = Some(3);
                        selection.cursor = Some(6);
                        let splice = ListSplice { at, remove, insert };
                        assert!(selection.remap(id, &[splice], MAX_SELECTION_RANGES).is_ok());
                        rows.splice(
                            at as usize..(at + remove) as usize,
                            std::iter::repeat_n(false, insert as usize),
                        );
                        for (index, expected) in rows.into_iter().enumerate() {
                            assert_eq!(
                                selection.contains(
                                    u32::try_from(index).map_err(|_| ValueError::ListSelection)?
                                ),
                                expected,
                                "bits={bits} splice={splice:?}"
                            );
                        }
                        assert!(selection_ranges_valid(selection.ranges()));
                        assert_eq!(selection.revision(), 0);
                        let endpoint = |index| {
                            if index < at {
                                Some(index)
                            } else if index < at + remove {
                                None
                            } else {
                                Some(index - remove + insert)
                            }
                        };
                        assert_eq!(selection.anchor(), endpoint(3));
                        assert_eq!(selection.cursor(), endpoint(6));
                    }
                }
            }
        }
        Ok(())
    }
}
