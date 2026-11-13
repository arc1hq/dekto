use crate::{MAX_LIST_COUNT, MAX_MAGNITUDE, NodeId};

/// Invalid target-independent scroll values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ScrollError {
    /// Row is outside the logical index space.
    #[error("scroll row must be below 2^24")]
    Row,
    /// Alignment is nonfinite or outside zero through one.
    #[error("view_position must be finite in 0..=1")]
    ViewPosition,
    /// Offset from alignment is nonfinite or too large.
    #[error("view_offset must be finite with magnitude at most 2^24")]
    ViewOffset,
    /// Absolute logical offset is nonfinite or outside the content bound.
    #[error("offset must be finite in 0..=2^50")]
    Offset,
    /// An end request whose flag is not exactly `true`.
    #[error("end must be true")]
    End,
}

/// Validated logical row and alignment, preserving full double precision.
// Four-byte packing keeps the inline three-variant target within 24 bytes.
#[repr(C, packed(4))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IndexTarget {
    view_position: f64,
    view_offset: f64,
    row: u32,
}

// The constructor rejects NaN, so equality on the fields is total.
impl Eq for IndexTarget {}

impl IndexTarget {
    /// Constructs a bounded row and finite alignment.
    ///
    /// # Errors
    /// Rejects a row outside 2^24 or alignment values outside the wire bounds.
    pub fn new(row: u32, view_position: f64, view_offset: f64) -> Result<Self, ScrollError> {
        if row >= MAX_LIST_COUNT {
            return Err(ScrollError::Row);
        }
        if !view_position.is_finite() || !(0.0..=1.0).contains(&view_position) {
            return Err(ScrollError::ViewPosition);
        }
        if !view_offset.is_finite() || view_offset.abs() > MAX_MAGNITUDE {
            return Err(ScrollError::ViewOffset);
        }
        Ok(Self {
            view_position,
            view_offset,
            row,
        })
    }

    /// Logical row, strictly below the maximum list count.
    #[must_use]
    pub fn row(self) -> u32 {
        self.row
    }

    /// Finite alignment in the inclusive unit interval.
    #[must_use]
    pub fn view_position(self) -> f64 {
        self.view_position
    }

    /// Finite signed alignment offset bounded by 2^24.
    #[must_use]
    pub fn view_offset(self) -> f64 {
        self.view_offset
    }
}

/// Finite absolute main-axis offset in the logical content range.
#[repr(C, packed(4))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollOffset(f64);

// The constructor rejects NaN, so equality on the value is total.
impl Eq for ScrollOffset {}

impl ScrollOffset {
    /// Validates an absolute main-axis offset.
    ///
    /// # Errors
    /// Rejects nonfinite, negative or greater-than-2^50 values.
    pub fn new(value: f64) -> Result<Self, ScrollError> {
        if !value.is_finite() || !(0.0..=1_125_899_906_842_624.0).contains(&value) {
            return Err(ScrollError::Offset);
        }
        Ok(Self(value))
    }

    /// Finite logical point offset.
    #[must_use]
    pub fn get(self) -> f64 {
        self.0
    }
}

/// Where a one-shot list request moves its list; constructors uphold wire bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollTarget {
    /// Align a logical row.
    Index(IndexTarget),
    /// Set the absolute main-axis offset.
    Offset(ScrollOffset),
    /// Move to the final content end.
    End,
}

/// One accepted request to move a list's main-axis offset once. Never retained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(try_from = "ScrollListWire", into = "ScrollListWire")
)]
pub struct ListScroll {
    /// Target identity, checked against the final tree at batch end.
    pub id: NodeId,
    /// Validated one-shot destination.
    pub target: ScrollTarget,
}

const _: () = assert!(size_of::<ListScroll>() <= 32);

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum ScrollListWire {
    Index {
        id: NodeId,
        index: f64,
        #[serde(default)]
        view_position: f64,
        #[serde(default)]
        view_offset: f64,
    },
    Offset {
        id: NodeId,
        offset: f64,
    },
    End {
        id: NodeId,
        end: bool,
    },
}

#[cfg(feature = "serde")]
impl TryFrom<ScrollListWire> for ListScroll {
    type Error = ScrollError;

    fn try_from(wire: ScrollListWire) -> Result<Self, Self::Error> {
        Ok(match wire {
            ScrollListWire::Index {
                id,
                index,
                view_position,
                view_offset,
            } => {
                if !index.is_finite()
                    || index.fract() != 0.0
                    || !(0.0..f64::from(MAX_LIST_COUNT)).contains(&index)
                {
                    return Err(ScrollError::Row);
                }
                // The finite integer was checked against the u32 subset above.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let row = index as u32;
                Self {
                    id,
                    target: ScrollTarget::Index(IndexTarget::new(row, view_position, view_offset)?),
                }
            }
            ScrollListWire::Offset { id, offset } => Self {
                id,
                target: ScrollTarget::Offset(ScrollOffset::new(offset)?),
            },
            ScrollListWire::End { id, end: true } => Self {
                id,
                target: ScrollTarget::End,
            },
            ScrollListWire::End { end: false, .. } => return Err(ScrollError::End),
        })
    }
}

#[cfg(feature = "serde")]
impl From<ListScroll> for ScrollListWire {
    fn from(request: ListScroll) -> Self {
        match request.target {
            ScrollTarget::Index(target) => Self::Index {
                id: request.id,
                index: f64::from(target.row()),
                view_position: target.view_position(),
                view_offset: target.view_offset(),
            },
            ScrollTarget::Offset(offset) => Self::Offset {
                id: request.id,
                offset: offset.get(),
            },
            ScrollTarget::End => Self::End {
                id: request.id,
                end: true,
            },
        }
    }
}
