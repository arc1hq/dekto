//! Toolbar overflow (protocol v58): the concealed set native writes, the pruning that
//! keeps it to live hideable children of live bars, and the batch-end bar shape check.

use super::{NodeKind, NodeRef, Slot, Tree, Undo, common_props, limit};
use crate::toolbar::Concealed;
use crate::{Kind, NodeId, Reason, Resource, Toolbar};

impl Tree {
    /// Replaces the set of `bar`'s children that native layout conceals with
    /// `children`, without advancing the tree revision, as `set_pane_state` does. A
    /// repeated ID counts once. Returns whether the set changed.
    ///
    /// # Errors
    /// Returns, before changing anything, `Missing` for an unknown ID, `Kind` when `bar`
    /// is not a View declaring `toolbar.bar` or a child declares neither `item` nor
    /// `space`, and `NotChild` for a child whose parent is not `bar`.
    pub fn set_toolbar_concealed(
        &mut self,
        bar: NodeId,
        children: &[NodeId],
    ) -> Result<bool, Reason> {
        let bar_slot = self.slot(bar)?;
        if !is_bar(&self.node(bar_slot).kind) {
            return Err(Reason::Kind { id: bar });
        }
        let mut wanted = crate::NodeMap::default();
        for &child in children {
            let node = self.node(self.slot(child)?);
            if node.parent != Some(bar_slot) {
                return Err(Reason::NotChild { parent: bar, child });
            }
            let row = match common_props(&node.kind).and_then(|props| props.toolbar) {
                Some(Toolbar::Item { .. }) => true,
                Some(Toolbar::Space) => false,
                Some(Toolbar::Bar | Toolbar::Overflow) | None => {
                    return Err(Reason::Kind { id: child });
                }
            };
            wanted.insert(child, Concealed { bar, row });
        }
        let stale = self
            .toolbars
            .of(bar)
            .filter(|child| !wanted.contains_key(child))
            .collect::<Vec<_>>();
        wanted.retain(|child, _| !self.toolbars.conceals(*child));
        for child in &stale {
            self.toolbars.remove(*child);
        }
        let changed = !stale.is_empty() || !wanted.is_empty();
        for (child, concealed) in wanted {
            self.toolbars.insert(child, concealed);
        }
        Ok(changed)
    }

    /// Whether native layout conceals `child` in its toolbar bar; false for an ID that
    /// is unknown or not in the set.
    #[must_use]
    pub fn toolbar_concealed(&self, child: NodeId) -> bool {
        self.toolbars.conceals(child)
    }

    /// Unconceals `child`, journaled, when native layout concealed it.
    pub(super) fn prune_concealed(&mut self, child: NodeId, journal: &mut Vec<Undo>) {
        if let Some(concealed) = self.toolbars.remove(child) {
            journal.push(Undo::Concealed { child, concealed });
        }
    }

    /// Follows a patch of the node's `toolbar` declaration from `previous`: marks the
    /// bar it is or sits in for the batch-end check, unconceals it unless it stays an
    /// `item`, and unconceals every child of a bar that stops being one.
    pub(super) fn sync_toolbar_declaration(
        &mut self,
        slot: Slot,
        previous: Option<Toolbar>,
        journal: &mut Vec<Undo>,
    ) {
        let node = self.node(slot);
        let (id, parent) = (node.id, node.parent);
        let current = common_props(&node.kind).and_then(|props| props.toolbar);
        if current == previous {
            return;
        }
        if current == Some(Toolbar::Bar) {
            self.batch.touched.toolbars.insert(id);
        }
        if let Some(parent) = parent.map(|parent| self.node(parent))
            && is_bar(&parent.kind)
        {
            let parent = parent.id;
            self.batch.touched.toolbars.insert(parent);
        }
        if previous == Some(Toolbar::Bar) && !self.toolbars.is_empty() {
            for child in self.toolbars.of(id).collect::<Vec<_>>() {
                self.prune_concealed(child, journal);
            }
        }
        if !matches!(
            (previous, current),
            (Some(Toolbar::Item { .. }), Some(Toolbar::Item { .. }))
        ) {
            self.prune_concealed(id, journal);
        }
    }

    /// Fails for the smallest live touched bar with more than `MAX_TOOLBAR_CHILDREN`
    /// children (`limit`) or more than one `overflow` child (`toolbar`). Reads at most
    /// `MAX_TOOLBAR_CHILDREN + 1` children of each bar, so a wide parent costs no more.
    pub(super) fn validate_toolbars(&self) -> Result<(), Reason> {
        let mut failure: Option<(NodeId, Reason)> = None;
        for &id in &self.batch.touched.toolbars {
            let Some(bar) = self.get(id).filter(|node| is_bar(node.kind())) else {
                continue;
            };
            let (children, buttons) = bar
                .children()
                .take(crate::MAX_TOOLBAR_CHILDREN + 1)
                .map(declaration)
                .fold((0, 0), |(children, buttons), declared| {
                    (
                        children + 1,
                        buttons + usize::from(declared == Some(Toolbar::Overflow)),
                    )
                });
            let reason = match limit(
                Resource::ToolbarChildren,
                children,
                crate::MAX_TOOLBAR_CHILDREN,
            ) {
                Err(reason) => reason,
                Ok(()) if buttons > 1 => Reason::Toolbar { id },
                Ok(()) => continue,
            };
            if failure.as_ref().is_none_or(|(smallest, _)| id < *smallest) {
                failure = Some((id, reason));
            }
        }
        failure.map_or(Ok(()), |(_, reason)| Err(reason))
    }
}

/// The node's `toolbar` declaration, if it has one.
fn declaration(node: NodeRef<'_>) -> Option<Toolbar> {
    common_props(node.kind()).and_then(|props| props.toolbar)
}

pub(super) fn is_bar(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Element(Kind::View(props)) if props.toolbar == Some(Toolbar::Bar))
}
