//! Toolbar overflow (protocol v58): the View-only `toolbar` declaration, the
//! `toolbar_overflow` event and the native set of concealed children. A bar's children
//! that declare `item` or `space` may be concealed by native layout, with no commit,
//! when the bar is too narrow; its `overflow` child (the » button) is concealed while no
//! `item` is. Native writes the set through `Tree::set_toolbar_concealed`; JS never
//! reads or writes it except through the event.

use crate::{NodeId, ValueError, node_hash::NodeMap};

#[cfg(feature = "serde")]
mod wire;

/// Most children a `toolbar` bar may have, checked at batch end. It bounds the
/// `toolbar_overflow` payload, native's per-frame pass over a bar and the menu.
pub const MAX_TOOLBAR_CHILDREN: usize = 256;

/// Most items one `toolbar_overflow` event lists: every child of a full bar but its
/// overflow button.
pub const MAX_TOOLBAR_OVERFLOW_ITEMS: usize = 255;

// A literal, so the TypeScript pin can read it; tied to the bar cap here.
const _: () = assert!(MAX_TOOLBAR_OVERFLOW_ITEMS + 1 == MAX_TOOLBAR_CHILDREN);

/// Which items leave a crowded bar first, as `NSToolbarItem.visibilityPriority` orders
/// them: every `Low` item before any `Standard` one, and `High` items last. Within one
/// priority the trailing item leaves first. `Standard` when the wire omits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ToolbarPriority {
    /// Leaves before every standard item.
    Low,
    /// The default.
    #[default]
    Standard,
    /// Leaves after every standard item.
    High,
}

/// View-only `toolbar` declaration: the View's role in an overflowing toolbar. On the
/// wire it is an object with exactly one key naming the role, whose value is an object
/// (`{"bar": {}}`, `{"item": {"priority": "low"}}`); serialization omits a standard
/// priority. A role other than `Bar` is inert unless the View's parent declares `Bar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(from = "wire::ToolbarWire", into = "wire::ToolbarWire")
)]
pub enum Toolbar {
    /// A bar whose `Item` and `Space` children native may conceal. At batch end it has
    /// at most `MAX_TOOLBAR_CHILDREN` children, of which at most one is `Overflow`, and
    /// it declares no `split`, `list`, `table`, `layer` or non-none `scroll`.
    Bar,
    /// A child with a menu row that may leave the bar in its turn.
    Item {
        /// Its place in the order children leave.
        priority: ToolbarPriority,
    },
    /// A spacer that leaves the bar in its turn, as a standard item does, but has no
    /// menu row: `toolbar_overflow` never lists it, and concealing only spacers leaves
    /// the overflow button concealed.
    Space,
    /// The bar's overflow button, shown only while an `Item` child is concealed.
    /// Activating it posts `toolbar_overflow` instead of `press`.
    Overflow,
}

/// The payload of a `toolbar_overflow` event, posted to a bar's overflow button: its
/// concealed `Item` children in child order. Construction guarantees
/// `1..=MAX_TOOLBAR_OVERFLOW_ITEMS` items.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        try_from = "crate::protocol::wire::MapOnly<wire::ToolbarOverflowWire>",
        into = "wire::ToolbarOverflowWire"
    )
)]
pub struct ToolbarOverflow {
    items: Box<[NodeId]>,
}

impl ToolbarOverflow {
    /// Validates the item count.
    ///
    /// # Errors
    /// Returns `ToolbarOverflowItems` for zero items or more than
    /// `MAX_TOOLBAR_OVERFLOW_ITEMS`.
    pub fn new(items: Box<[NodeId]>) -> Result<Self, ValueError> {
        if items.is_empty() || items.len() > MAX_TOOLBAR_OVERFLOW_ITEMS {
            return Err(ValueError::ToolbarOverflowItems { count: items.len() });
        }
        Ok(Self { items })
    }

    /// The concealed items, in the order the poster gave (child order).
    #[must_use]
    pub fn items(&self) -> &[NodeId] {
        &self.items
    }

    /// Bytes the transport charges beyond its per-entry overhead: one identity per item.
    #[must_use]
    pub fn payload_bytes(&self) -> usize {
        self.items.len() * size_of::<NodeId>()
    }
}

/// One concealed child: its bar, and whether it has a menu row (`Item`, not `Space`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Concealed {
    pub(crate) bar: NodeId,
    pub(crate) row: bool,
}

/// What one bar has concealed. Only bars with a concealed child have an entry.
#[derive(Debug, Clone, PartialEq, Default)]
struct BarConcealment {
    children: crate::NodeSet,
    /// How many of `children` have a menu row.
    rows: usize,
}

/// Native concealment, outside the node arena and the tree revision. Each entry is a
/// live `Item` or `Space` child of a live `Bar`, so nothing reads a stale one: apply
/// prunes a child when it is destroyed, removed from its bar or changes its role, and
/// every child of a bar that stops being one; rollback restores what it pruned.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct ToolbarStates {
    children: NodeMap<Concealed>,
    bars: NodeMap<BarConcealment>,
}

impl ToolbarStates {
    pub(crate) fn is_empty(&self) -> bool {
        self.children.is_empty()
    }

    /// Whether `child` is concealed.
    pub(crate) fn conceals(&self, child: NodeId) -> bool {
        !self.is_empty() && self.children.contains_key(&child)
    }

    /// Whether `bar` has a concealed child with a menu row, which shows its overflow
    /// button.
    pub(crate) fn has_rows(&self, bar: NodeId) -> bool {
        !self.is_empty() && self.bars.get(&bar).is_some_and(|bar| bar.rows > 0)
    }

    /// The concealed children of `bar`, in no particular order.
    pub(crate) fn of(&self, bar: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.bars
            .get(&bar)
            .into_iter()
            .flat_map(|bar| bar.children.iter().copied())
    }

    pub(crate) fn insert(&mut self, child: NodeId, concealed: Concealed) {
        let previous = self.children.insert(child, concealed);
        debug_assert!(previous.is_none(), "a child is concealed in one bar once");
        let bar = self.bars.entry(concealed.bar).or_default();
        bar.children.insert(child);
        bar.rows += usize::from(concealed.row);
    }

    /// Removes `child`, returning what it was, or `None` when it was not concealed.
    pub(crate) fn remove(&mut self, child: NodeId) -> Option<Concealed> {
        if self.is_empty() {
            return None;
        }
        let concealed = self.children.remove(&child)?;
        let std::collections::hash_map::Entry::Occupied(mut entry) = self.bars.entry(concealed.bar)
        else {
            unreachable!("a concealed child's bar has an entry");
        };
        let bar = entry.get_mut();
        bar.children.remove(&child);
        bar.rows -= usize::from(concealed.row);
        if bar.children.is_empty() {
            debug_assert_eq!(bar.rows, 0);
            entry.remove();
        }
        Some(concealed)
    }
}
