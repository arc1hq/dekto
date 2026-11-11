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
#[cfg_attr(feature = "serde", serde(try_from = "RowsWire", into = "RowsWire"))]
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
impl TryFrom<RowsWire> for ListRowsRequest {
    type Error = ValueError;
    fn try_from(value: RowsWire) -> Result<Self, Self::Error> {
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
            formatter.write_str("bounded list array")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            if sequence.size_hint().is_some_and(|length| length > CAP) {
                return Err(serde::de::Error::custom("list array cap"));
            }
            let mut values = Vec::new();
            while let Some(value) = sequence.next_element()? {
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
#[cfg_attr(feature = "serde", serde(try_from = "RangeWire"))]
pub struct ListRange {
    revision: u64,
    start: u32,
    end: u32,
    focus: Option<u32>,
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
        })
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
}

// deserialize_with makes null legal while requiring the field to be present.
#[cfg(feature = "serde")]
fn deserialize_focus<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u32>, D::Error> {
    serde::Deserialize::deserialize(deserializer)
}

#[cfg(feature = "serde")]
impl TryFrom<RangeWire> for ListRange {
    type Error = ValueError;

    fn try_from(wire: RangeWire) -> Result<Self, Self::Error> {
        Self::new(wire.revision, wire.start, wire.end, wire.focus)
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
