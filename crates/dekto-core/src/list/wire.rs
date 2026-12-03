//! Serde mirror of the `list` wire shapes, compiled only with the `serde` feature: the
//! Rust test DSL and the oracle the production decoder is diffed against.
use super::{
    ListMetadata, ListRange, ListRowKind, ListRowMetadata, ListRowsRequest, ListRun,
    ListSelectionRequest, ListSplice, MAX_LIST_COUNT, MAX_LIST_METADATA_ENTRIES, MAX_LIST_RUNS,
    MAX_LIST_SPLICES, MAX_SELECTION_RANGES, RowAction, SelectionChange, SelectionConfig,
    SelectionHighlight, SelectionMode, SelectionRange,
};
use crate::{MAX_ID, NodeId, ValueError};

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RowsWire {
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

impl TryFrom<crate::protocol::wire::MapOnly<RowsWire>> for ListRowsRequest {
    type Error = ValueError;
    fn try_from(
        crate::protocol::wire::MapOnly(value): crate::protocol::wire::MapOnly<RowsWire>,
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
            while let Some(crate::protocol::wire::MapOnly(value)) = sequence.next_element()? {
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

fn decode_runs<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[ListRun]>, D::Error> {
    bounded::<D, ListRun, MAX_LIST_RUNS>(deserializer)
}

fn decode_splices<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Box<[ListSplice]>>, D::Error> {
    let values = bounded::<D, ListSplice, MAX_LIST_SPLICES>(deserializer)?;
    if values.is_empty() {
        return Err(serde::de::Error::custom("splices must be nonempty"));
    }
    Ok(Some(values))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RangeWire {
    revision: u64,
    start: u32,
    end: u32,
    #[serde(deserialize_with = "deserialize_focus")]
    focus: Option<u32>,
    #[serde(deserialize_with = "deserialize_focus")]
    drag: Option<u32>,
}

// deserialize_with makes null legal while requiring the field to be present.
fn deserialize_focus<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

impl TryFrom<crate::protocol::wire::MapOnly<RangeWire>> for ListRange {
    type Error = ValueError;

    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<RangeWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.revision, wire.start, wire.end, wire.focus)?.with_drag(wire.drag)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MetadataEntryWire {
    index: u32,
    kind: ListRowKind,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        deserialize_with = "metadata_sticky"
    )]
    sticky: bool,
}

fn metadata_sticky<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    if <bool as serde::Deserialize>::deserialize(deserializer)? {
        Ok(true)
    } else {
        Err(serde::de::Error::custom("sticky must be true"))
    }
}

impl TryFrom<crate::protocol::wire::MapOnly<MetadataEntryWire>> for ListRowMetadata {
    type Error = ValueError;
    fn try_from(
        crate::protocol::wire::MapOnly(value): crate::protocol::wire::MapOnly<MetadataEntryWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(value.index, value.kind, value.sticky)
    }
}

impl From<ListRowMetadata> for MetadataEntryWire {
    fn from(value: ListRowMetadata) -> Self {
        Self {
            index: value.index,
            kind: value.kind,
            sticky: value.sticky,
        }
    }
}

impl serde::Serialize for ListMetadata {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(self.entries(), serializer)
    }
}

impl<'de> serde::Deserialize<'de> for ListMetadata {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entries = bounded::<D, ListRowMetadata, MAX_LIST_METADATA_ENTRIES>(deserializer)?;
        Self::new(&entries).map_err(serde::de::Error::custom)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SelectionConfigWire {
    mode: SelectionMode,
    #[serde(default = "selection_allows_empty")]
    allow_empty: bool,
    #[serde(default)]
    highlight: SelectionHighlight,
}

const fn selection_allows_empty() -> bool {
    true
}

impl From<crate::protocol::wire::MapOnly<SelectionConfigWire>> for SelectionConfig {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SelectionConfigWire>,
    ) -> Self {
        Self {
            mode: wire.mode,
            allow_empty: wire.allow_empty,
            highlight: wire.highlight,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SelectionRangeWire {
    start: u32,
    count: u32,
}

impl From<crate::protocol::wire::MapOnly<SelectionRangeWire>> for SelectionRange {
    fn from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SelectionRangeWire>,
    ) -> Self {
        Self {
            start: wire.start,
            count: wire.count,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SelectionRequestWire {
    id: NodeId,
    expected_revision: u64,
    #[serde(deserialize_with = "decode_selection_ranges")]
    ranges: Box<[SelectionRange]>,
    #[serde(default, deserialize_with = "crate::protocol::wire::present")]
    anchor: Option<u32>,
    #[serde(default, deserialize_with = "crate::protocol::wire::present")]
    cursor: Option<u32>,
}

impl TryFrom<crate::protocol::wire::MapOnly<SelectionRequestWire>> for ListSelectionRequest {
    type Error = ValueError;
    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SelectionRequestWire>,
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SelectionChangeWire {
    revision: u64,
    rows_revision: u64,
    #[serde(deserialize_with = "decode_selection_ranges")]
    ranges: Box<[SelectionRange]>,
    #[serde(deserialize_with = "crate::protocol::wire::required_nullable")]
    anchor: Option<u32>,
    #[serde(deserialize_with = "crate::protocol::wire::required_nullable")]
    cursor: Option<u32>,
    sync: bool,
}

impl TryFrom<crate::protocol::wire::MapOnly<SelectionChangeWire>> for SelectionChange {
    type Error = ValueError;
    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<SelectionChangeWire>,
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RowActionWire {
    row: NodeId,
    index: u32,
}

impl TryFrom<crate::protocol::wire::MapOnly<RowActionWire>> for RowAction {
    type Error = ValueError;
    fn try_from(
        crate::protocol::wire::MapOnly(wire): crate::protocol::wire::MapOnly<RowActionWire>,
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
