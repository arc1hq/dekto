//! Split View declarations, the `set_split_pane` command and the `split_change`
//! snapshot (protocol v35), with native pane state stored outside the node arena.

use crate::{Color, Direction, NodeId, NonNegative, ValueError};

/// Native pane geometry, independent of declarations and the tree revision.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PaneState {
    /// Last resolved size, or `None` until the first layout shares available space.
    /// Validated points keep native writes within the event protocol's numeric bounds.
    pub size: Option<NonNegative>,
    /// Whether the pane is collapsed; inert without a split parent.
    pub collapsed: bool,
}

impl From<SplitPane> for PaneState {
    fn from(pane: SplitPane) -> Self {
        Self {
            size: pane.default_size,
            collapsed: pane.default_collapsed,
        }
    }
}

/// Native state is sparse: ordinary nodes consume no extra arena storage.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct PaneStates(crate::node_hash::NodeMap<PaneState>);

impl PaneStates {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn get(&self, id: NodeId) -> Option<&PaneState> {
        if self.is_empty() {
            None
        } else {
            self.0.get(&id)
        }
    }

    pub(crate) fn replace(&mut self, id: NodeId, state: Option<PaneState>) -> Option<PaneState> {
        match state {
            Some(state) => self.0.insert(id, state),
            None if self.is_empty() => None,
            None => self.0.remove(&id),
        }
    }
}

/// Largest divider thickness in logical points.
pub const MAX_SPLIT_THICKNESS: f64 = 64.0;

/// Most children a split View may have, and so most panes in one `split_change`.
pub const MAX_SPLIT_PANES: usize = 256;

/// Lowest holding priority; lower priorities absorb container resizes first.
pub const MIN_SPLIT_PRIORITY: u16 = 1;

/// Highest holding priority.
pub const MAX_SPLIT_PRIORITY: u16 = 999;

/// Holding priority of a pane that declares none (`NSLayoutPriorityDefaultLow`).
pub const DEFAULT_SPLIT_PRIORITY: u16 = 250;

/// Divider colour of a split that declares none.
pub const DEFAULT_DIVIDER_COLOR: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 38,
};

/// Divider thickness: finite logical points in `0..=MAX_SPLIT_THICKNESS`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "f64", into = "f64"))]
pub struct SplitThickness(f64);

impl SplitThickness {
    /// The thin style, used when a split declares no thickness.
    pub const DEFAULT: Self = Self(1.0);

    /// Accepts a finite value in `0..=MAX_SPLIT_THICKNESS`.
    ///
    /// # Errors
    /// Returns `OutOfRange` for anything else, NaN and infinities included.
    pub fn new(value: f64) -> Result<Self, ValueError> {
        if (0.0..=MAX_SPLIT_THICKNESS).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ValueError::OutOfRange {
                value,
                minimum: 0.0,
                maximum: MAX_SPLIT_THICKNESS,
            })
        }
    }

    /// The validated thickness in points.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for SplitThickness {
    type Error = ValueError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<SplitThickness> for f64 {
    fn from(value: SplitThickness) -> Self {
        value.0
    }
}

/// Pane holding priority: an integer in `MIN_SPLIT_PRIORITY..=MAX_SPLIT_PRIORITY`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "u16", into = "u16"))]
pub struct SplitPriority(u16);

impl SplitPriority {
    /// The priority of a pane that declares none.
    pub const DEFAULT: Self = Self(DEFAULT_SPLIT_PRIORITY);

    /// Accepts `MIN_SPLIT_PRIORITY..=MAX_SPLIT_PRIORITY`.
    ///
    /// # Errors
    /// Returns `OutOfRange` for a value outside the range.
    pub fn new(value: u16) -> Result<Self, ValueError> {
        if (MIN_SPLIT_PRIORITY..=MAX_SPLIT_PRIORITY).contains(&value) {
            Ok(Self(value))
        } else {
            Err(ValueError::OutOfRange {
                value: f64::from(value),
                minimum: f64::from(MIN_SPLIT_PRIORITY),
                maximum: f64::from(MAX_SPLIT_PRIORITY),
            })
        }
    }

    /// The validated priority.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<u16> for SplitPriority {
    type Error = ValueError;

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<SplitPriority> for u16 {
    fn from(value: SplitPriority) -> Self {
        value.0
    }
}

/// Which two panes a user drag on a divider trades size between (protocol v42).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum DividerDrag {
    /// The panes either side of the divider trade size (v35 behaviour).
    #[default]
    Adjacent,
    /// The pane before the divider trades size with the split's last in-flow pane;
    /// panes between them keep their sizes, and a drag never collapses a pane.
    Last,
}

/// View-only `split` declaration: the container lays its in-flow children along
/// `direction` as panes separated by native dividers. On the wire every field is
/// optional; serialization writes every field.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "crate::protocol::MapOnly<SplitWire>", into = "SplitWire")
)]
pub struct Split {
    /// Main axis of the panes; a row split has vertical dividers.
    pub direction: Direction,
    /// Divider thickness in points, also the gap between panes.
    pub thickness: SplitThickness,
    /// Divider paint colour.
    pub divider_color: Color,
    /// Whether JS subscribes to `split_change` snapshots.
    pub split_change: bool,
    /// Which panes a user divider drag resizes.
    pub drag: DividerDrag,
    /// Points removed from both cross-axis ends of each painted divider; the pointer
    /// band keeps the full cross extent.
    pub divider_inset: NonNegative,
}

impl Default for Split {
    fn default() -> Self {
        Self {
            direction: Direction::Row,
            thickness: SplitThickness::DEFAULT,
            divider_color: DEFAULT_DIVIDER_COLOR,
            split_change: false,
            drag: DividerDrag::Adjacent,
            divider_inset: NonNegative::ZERO,
        }
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitWire {
    #[serde(default = "default_direction")]
    direction: Direction,
    #[serde(default = "default_thickness")]
    thickness: SplitThickness,
    #[serde(default = "default_divider_color")]
    divider_color: Color,
    #[serde(default)]
    split_change: bool,
    #[serde(default)]
    drag: DividerDrag,
    #[serde(default = "zero")]
    divider_inset: NonNegative,
}

#[cfg(feature = "serde")]
const fn default_direction() -> Direction {
    Direction::Row
}

#[cfg(feature = "serde")]
const fn default_thickness() -> SplitThickness {
    SplitThickness::DEFAULT
}

#[cfg(feature = "serde")]
const fn default_divider_color() -> Color {
    DEFAULT_DIVIDER_COLOR
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<SplitWire>> for Split {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SplitWire>) -> Self {
        Self {
            direction: wire.direction,
            thickness: wire.thickness,
            divider_color: wire.divider_color,
            split_change: wire.split_change,
            drag: wire.drag,
            divider_inset: wire.divider_inset,
        }
    }
}

#[cfg(feature = "serde")]
impl From<Split> for SplitWire {
    fn from(split: Split) -> Self {
        Self {
            direction: split.direction,
            thickness: split.thickness,
            divider_color: split.divider_color,
            split_change: split.split_change,
            drag: split.drag,
            divider_inset: split.divider_inset,
        }
    }
}

/// View-only `split_pane` declaration of one pane, inert unless the node's parent
/// declares `split`. Decoding accepts `max < min`; `Tree::apply` rejects such a
/// declaration with `split_range`, because the range is a cross-field rule.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::MapOnly<SplitPaneWire>",
        into = "SplitPaneWire"
    )
)]
pub struct SplitPane {
    /// Smallest main-axis size in points.
    pub min: NonNegative,
    /// Largest main-axis size in points; `None` is unbounded.
    pub max: Option<NonNegative>,
    /// Holding priority; lower priorities absorb container resizes first.
    pub priority: SplitPriority,
    /// Whether the user may collapse the pane. Commands ignore it.
    pub collapsible: bool,
    /// Initial size, applied once when the declaration first appears.
    pub default_size: Option<NonNegative>,
    /// Initial collapsed state, applied once when the declaration first appears.
    pub default_collapsed: bool,
}

impl SplitPane {
    /// Whether `max`, when present, is at least `min`.
    #[must_use]
    pub fn range_valid(&self) -> bool {
        self.max.is_none_or(|max| max.get() >= self.min.get())
    }
}

impl Default for SplitPane {
    fn default() -> Self {
        Self {
            min: NonNegative::ZERO,
            max: None,
            priority: SplitPriority::DEFAULT,
            collapsible: false,
            default_size: None,
            default_collapsed: false,
        }
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitPaneWire {
    #[serde(default = "zero")]
    min: NonNegative,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::present"
    )]
    max: Option<NonNegative>,
    #[serde(default = "default_priority")]
    priority: SplitPriority,
    #[serde(default)]
    collapsible: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::present"
    )]
    default_size: Option<NonNegative>,
    #[serde(default)]
    default_collapsed: bool,
}

#[cfg(feature = "serde")]
const fn zero() -> NonNegative {
    NonNegative::ZERO
}

#[cfg(feature = "serde")]
const fn default_priority() -> SplitPriority {
    SplitPriority::DEFAULT
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<SplitPaneWire>> for SplitPane {
    fn from(crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SplitPaneWire>) -> Self {
        Self {
            min: wire.min,
            max: wire.max,
            priority: wire.priority,
            collapsible: wire.collapsible,
            default_size: wire.default_size,
            default_collapsed: wire.default_collapsed,
        }
    }
}

#[cfg(feature = "serde")]
impl From<SplitPane> for SplitPaneWire {
    fn from(pane: SplitPane) -> Self {
        Self {
            min: pane.min,
            max: pane.max,
            priority: pane.priority,
            collapsible: pane.collapsible,
            default_size: pane.default_size,
            default_collapsed: pane.default_collapsed,
        }
    }
}

/// A validated `set_split_pane` command: at least one of `size` and `collapsed` is
/// present. Target rules (existence, a `split_pane` View, one request per pane per
/// batch) are checked by `Tree::apply`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        try_from = "crate::protocol::MapOnly<SplitPaneRequestWire>",
        into = "SplitPaneRequestWire"
    )
)]
pub struct SplitPaneRequest {
    id: NodeId,
    size: Option<NonNegative>,
    collapsed: Option<bool>,
}

impl SplitPaneRequest {
    /// Validates the target-independent shape of a command.
    ///
    /// # Errors
    /// Returns `EmptySplitPaneRequest` when both `size` and `collapsed` are absent.
    pub fn new(
        id: NodeId,
        size: Option<NonNegative>,
        collapsed: Option<bool>,
    ) -> Result<Self, ValueError> {
        if size.is_none() && collapsed.is_none() {
            return Err(ValueError::EmptySplitPaneRequest);
        }
        Ok(Self {
            id,
            size,
            collapsed,
        })
    }

    /// The pane to command.
    #[must_use]
    pub const fn id(&self) -> NodeId {
        self.id
    }

    /// Requested size in points, clamped to the pane's range at layout.
    #[must_use]
    pub const fn size(&self) -> Option<NonNegative> {
        self.size
    }

    /// Requested collapsed state.
    #[must_use]
    pub const fn collapsed(&self) -> Option<bool> {
        self.collapsed
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitPaneRequestWire {
    id: NodeId,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::present"
    )]
    size: Option<NonNegative>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::protocol::present"
    )]
    collapsed: Option<bool>,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<SplitPaneRequestWire>> for SplitPaneRequest {
    type Error = ValueError;

    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SplitPaneRequestWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.id, wire.size, wire.collapsed)
    }
}

#[cfg(feature = "serde")]
impl From<SplitPaneRequest> for SplitPaneRequestWire {
    fn from(request: SplitPaneRequest) -> Self {
        Self {
            id: request.id,
            size: request.size,
            collapsed: request.collapsed,
        }
    }
}

/// One pane of a `split_change` snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        from = "crate::protocol::MapOnly<SplitPaneSnapshotWire>",
        into = "SplitPaneSnapshotWire"
    )
)]
pub struct SplitPaneSnapshot {
    /// Pane identity.
    pub node: NodeId,
    /// Size in points; for a collapsed pane, the size it returns to.
    pub size: NonNegative,
    /// Whether the pane is collapsed.
    pub collapsed: bool,
}

// `NonNegative` is finite, so equality is reflexive.
impl Eq for SplitPaneSnapshot {}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitPaneSnapshotWire {
    node: NodeId,
    size: NonNegative,
    collapsed: bool,
}

#[cfg(feature = "serde")]
impl From<crate::protocol::MapOnly<SplitPaneSnapshotWire>> for SplitPaneSnapshot {
    fn from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SplitPaneSnapshotWire>,
    ) -> Self {
        Self {
            node: wire.node,
            size: wire.size,
            collapsed: wire.collapsed,
        }
    }
}

#[cfg(feature = "serde")]
impl From<SplitPaneSnapshot> for SplitPaneSnapshotWire {
    fn from(pane: SplitPaneSnapshot) -> Self {
        Self {
            node: pane.node,
            size: pane.size,
            collapsed: pane.collapsed,
        }
    }
}

/// Latest snapshot of every pane of one split View, in child order. Construction
/// guarantees `1..=MAX_SPLIT_PANES` panes.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        try_from = "crate::protocol::MapOnly<SplitChangeWire>",
        into = "SplitChangeWire"
    )
)]
pub struct SplitChange {
    panes: Box<[SplitPaneSnapshot]>,
    active: bool,
}

impl SplitChange {
    /// Validates the pane count.
    ///
    /// # Errors
    /// Returns `SplitPanes` for zero panes or more than `MAX_SPLIT_PANES`.
    pub fn new(panes: Box<[SplitPaneSnapshot]>, active: bool) -> Result<Self, ValueError> {
        if panes.is_empty() || panes.len() > MAX_SPLIT_PANES {
            return Err(ValueError::SplitPanes { count: panes.len() });
        }
        Ok(Self { panes, active })
    }

    /// Every pane in child order.
    #[must_use]
    pub fn panes(&self) -> &[SplitPaneSnapshot] {
        &self.panes
    }

    /// Whether a divider drag on this split is in progress.
    #[must_use]
    pub const fn active(&self) -> bool {
        self.active
    }

    /// Bytes the transport charges beyond its per-entry overhead: one in-memory pane
    /// record per pane.
    #[must_use]
    pub fn payload_bytes(&self) -> usize {
        self.panes.len() * size_of::<SplitPaneSnapshot>()
    }
}

#[cfg(feature = "serde")]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitChangeWire {
    #[serde(deserialize_with = "decode_panes")]
    panes: Box<[SplitPaneSnapshot]>,
    active: bool,
}

#[cfg(feature = "serde")]
impl TryFrom<crate::protocol::MapOnly<SplitChangeWire>> for SplitChange {
    type Error = ValueError;

    fn try_from(
        crate::protocol::MapOnly(wire): crate::protocol::MapOnly<SplitChangeWire>,
    ) -> Result<Self, Self::Error> {
        Self::new(wire.panes, wire.active)
    }
}

#[cfg(feature = "serde")]
impl From<SplitChange> for SplitChangeWire {
    fn from(change: SplitChange) -> Self {
        Self {
            panes: change.panes,
            active: change.active,
        }
    }
}

/// Decodes at most `MAX_SPLIT_PANES + 1` entries, so an oversized array fails without
/// buffering it; `SplitChange::new` reports the count error.
#[cfg(feature = "serde")]
fn decode_panes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Box<[SplitPaneSnapshot]>, D::Error> {
    struct Visitor;

    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Box<[SplitPaneSnapshot]>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("at most 256 split panes")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut sequence: A,
        ) -> Result<Self::Value, A::Error> {
            let mut panes = Vec::new();
            while let Some(pane) = sequence.next_element::<SplitPaneSnapshot>()? {
                if panes.len() == MAX_SPLIT_PANES {
                    return Err(serde::de::Error::custom("split pane cap"));
                }
                panes.push(pane);
            }
            Ok(panes.into_boxed_slice())
        }
    }

    deserializer.deserialize_seq(Visitor)
}

#[cfg(all(test, feature = "serde"))]
mod tests {
    use super::*;

    #[test]
    fn empty_declarations_decode_to_defaults_and_serialize_every_field()
    -> Result<(), Box<dyn std::error::Error>> {
        let split: Split = serde_json::from_str("{}")?;
        assert_eq!(split, Split::default());
        assert_eq!(
            serde_json::to_value(split)?,
            serde_json::json!({"direction":"row","thickness":1.0,"divider_color":[0,0,0,38],"split_change":false,"drag":"adjacent","divider_inset":0.0})
        );
        let pane: SplitPane = serde_json::from_str("{}")?;
        assert_eq!(pane, SplitPane::default());
        assert_eq!(
            serde_json::to_value(pane)?,
            serde_json::json!({"min":0.0,"priority":250,"collapsible":false,"default_collapsed":false})
        );
        Ok(())
    }

    #[test]
    fn drag_and_inset_decode_strictly() -> Result<(), Box<dyn std::error::Error>> {
        let split: Split = serde_json::from_str(r#"{"drag":"last","divider_inset":6}"#)?;
        assert_eq!(split.drag, DividerDrag::Last);
        assert_eq!(split.divider_inset, NonNegative::new(6.0)?);
        let adjacent: Split = serde_json::from_str(r#"{"drag":"adjacent"}"#)?;
        assert_eq!(adjacent, Split::default());
        assert_eq!(
            serde_json::to_value(split)?.get("drag"),
            Some(&serde_json::json!("last"))
        );
        for wire in [
            r#"{"drag":"Last"}"#,
            r#"{"drag":"neighbour"}"#,
            r#"{"drag":1}"#,
            r#"{"drag":null}"#,
            r#"{"divider_inset":-1}"#,
            r#"{"divider_inset":16777217}"#,
            r#"{"divider_inset":"6"}"#,
            r#"{"divider_inset":null}"#,
            r#"{"inset":6}"#,
        ] {
            assert!(serde_json::from_str::<Split>(wire).is_err(), "{wire}");
        }
        Ok(())
    }

    #[test]
    fn scalar_bounds_are_inclusive() {
        assert!(SplitThickness::new(64.0).is_ok());
        assert!(SplitThickness::new(0.0).is_ok());
        assert!(SplitThickness::new(64.0001).is_err());
        assert!(SplitThickness::new(-0.5).is_err());
        assert!(SplitThickness::new(f64::NAN).is_err());
        assert!(SplitPriority::new(1).is_ok());
        assert!(SplitPriority::new(999).is_ok());
        assert!(SplitPriority::new(0).is_err());
        assert!(SplitPriority::new(1000).is_err());
    }

    #[test]
    fn range_valid_requires_max_at_least_min() -> Result<(), ValueError> {
        let pane = |min, max: Option<f64>| -> Result<SplitPane, ValueError> {
            Ok(SplitPane {
                min: NonNegative::new(min)?,
                max: max.map(NonNegative::new).transpose()?,
                ..SplitPane::default()
            })
        };
        assert!(pane(10.0, None)?.range_valid());
        assert!(pane(10.0, Some(10.0))?.range_valid());
        assert!(!pane(10.0, Some(9.5))?.range_valid());
        Ok(())
    }

    #[test]
    fn requests_need_a_field() -> Result<(), ValueError> {
        let id = NodeId::new(crate::FIRST_NODE_ID)?;
        assert_eq!(
            SplitPaneRequest::new(id, None, None),
            Err(ValueError::EmptySplitPaneRequest)
        );
        assert!(SplitPaneRequest::new(id, None, Some(false)).is_ok());
        assert!(SplitPaneRequest::new(id, Some(NonNegative::ZERO), None).is_ok());
        Ok(())
    }

    #[test]
    fn change_counts_and_payload_are_bounded() -> Result<(), ValueError> {
        let pane = SplitPaneSnapshot {
            node: NodeId::new(crate::FIRST_NODE_ID)?,
            size: NonNegative::ZERO,
            collapsed: false,
        };
        assert_eq!(
            SplitChange::new(Box::default(), false),
            Err(ValueError::SplitPanes { count: 0 })
        );
        let full = SplitChange::new(vec![pane; MAX_SPLIT_PANES].into(), true)?;
        assert_eq!(full.payload_bytes(), MAX_SPLIT_PANES * 24);
        assert_eq!(
            SplitChange::new(vec![pane; MAX_SPLIT_PANES + 1].into(), true),
            Err(ValueError::SplitPanes {
                count: MAX_SPLIT_PANES + 1
            })
        );
        Ok(())
    }

    #[test]
    fn oversized_pane_arrays_fail_while_decoding() {
        let pane = serde_json::json!({"node":65537,"size":1.0,"collapsed":false});
        let change =
            |count| serde_json::json!({"panes": vec![pane.clone(); count], "active": false});
        assert!(serde_json::from_value::<SplitChange>(change(MAX_SPLIT_PANES)).is_ok());
        assert!(serde_json::from_value::<SplitChange>(change(MAX_SPLIT_PANES + 1)).is_err());
        assert!(serde_json::from_value::<SplitChange>(change(0)).is_err());
    }
}
