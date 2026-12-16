//! Node creation and destruction, with the create-time declaration checks, and the
//! window roots `open_window` registers and `close_window` retires (MW-1).

use super::{
    ClosedWindow, MAX_NODES, MAX_TEXT_BYTES, Node, NodeKind, Slot, Tree, Undo, common_props,
    kind_props, kind_props_mut, limit, lists::list_config, lists::metadata_len,
    props::split_range_valid, props::view_conflict,
};
use crate::{
    FIRST_NODE_ID, Kind, MAX_WINDOW_ROOT, MAX_WINDOWS, NodeId, Overlay, Props, Reason, Resource,
    Scroll, Style, ViewDeclarations, WindowChange, WindowReason, WindowSpec,
};

impl Tree {
    /// Stores a created node's declaration in canonical form and charges its label and
    /// hint to the retained text budget.
    fn charge_declaration(&mut self, kind: &mut Kind) -> Result<(), Reason> {
        if let Some(props) = kind_props_mut(kind) {
            props.accessibility = crate::accessibility::canonical(props.accessibility.take());
            let declared = crate::accessibility::declaration_bytes(props.accessibility.as_deref());
            self.text_bytes = self.text_total(0, declared)?;
        }
        Ok(())
    }

    pub(super) fn apply_create(
        &mut self,
        id: NodeId,
        mut kind: Kind,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        if id.get() < FIRST_NODE_ID || self.high_water.is_some_and(|high_water| id <= high_water) {
            return Err(Reason::Id {
                id,
                high_water: self.high_water,
            });
        }
        validate_create_kind(id, &kind)?;
        limit(Resource::Nodes, self.ids.len() + 1, MAX_NODES)?;
        if let Kind::Raw(text) = &kind {
            self.text_bytes = self.text_total(0, text.len())?;
        }
        if let Kind::Image(image) = &kind {
            validate_image(id, image)?;
            let total = self
                .image_bytes
                .saturating_add(image.source.value.as_str().len());
            limit(
                Resource::TotalImageBytes,
                total,
                crate::MAX_TOTAL_IMAGE_BYTES,
            )?;
            self.image_bytes = total;
        }
        let edit_state = if let Kind::TextInput(input) = &kind {
            validate_input(id, input)?;
            let initial = input.value.as_deref().unwrap_or(&input.default_value);
            let state = crate::editing::EditState::new_with_multiline(
                initial,
                input.max_length_utf16,
                input.multiline.is_some(),
            )
            .map_err(|_| Reason::InputText { id })?;
            self.text_bytes = self.text_total(0, state.text().len())?;
            self.text_bytes = self.text_total(0, input.placeholder.len())?;
            Some(Box::new(state))
        } else {
            None
        };
        if let Kind::Slider(slider) = &mut kind {
            slider.initialize(id)?;
        }
        if let Kind::Stepper(stepper) = &mut kind {
            stepper.initialize(id)?;
        }
        self.charge_declaration(&mut kind)?;
        let entries = kind_props_mut(&mut kind)
            .and_then(|props| props.list.as_deref())
            .map_or(0, |config| config.row_metadata.entries().len());
        self.list_metadata_entries = self.metadata_total(0, entries)?;
        if entries > 0 {
            self.batch.touched.metadata.insert(id);
        }
        // Read once from the owned kind: ordinary creates then skip the split and
        // outline paths without re-reading the arena slot or calling into pane
        // synchronisation.
        let (declares_split, declares_pane, declares_outline_row, declares_table) = match &kind {
            Kind::View(props) => (
                props.split.is_some(),
                props.split_pane.is_some(),
                props.outline_row.is_some(),
                props.table.is_some(),
            ),
            _ => (false, false, false, false),
        };
        let (slot, reused) = self.allocate(Node {
            edit_state,
            id,
            kind: NodeKind::Element(kind),
            parent: None,
            first_child: None,
            last_child: None,
            previous: None,
            next: None,
        });
        journal.push(Undo::Created { slot, reused });
        if declares_split {
            self.batch.touched.splits.insert(id);
        }
        if declares_pane {
            self.sync_pane_declaration(slot, None, false, journal);
        }
        if declares_outline_row {
            self.batch.touched.outline_rows.insert(id);
        }
        // A new node has no parent yet; attaching it marks the table it joins.
        if declares_table {
            self.batch.touched.tables.insert(id);
        }
        self.sync_rows_mode(
            slot,
            journal,
            list_config(&self.node(slot).kind).is_some_and(|config| config.selection.is_some()),
        );
        self.high_water = Some(id);
        Ok(())
    }

    pub(super) fn destroy(&mut self, id: NodeId, journal: &mut Vec<Undo>) -> Result<(), Reason> {
        let slot = self.slot(id)?;
        let node = self.node(slot);
        if node.kind == NodeKind::Root {
            return Err(Reason::Kind { id });
        }
        if let Some(parent_slot) = node.parent {
            return Err(Reason::Attached {
                id,
                parent: self.node(parent_slot).id,
            });
        }
        let mut stack = vec![slot];
        while let Some(slot) = stack.pop() {
            let mut child = self.node(slot).first_child;
            while let Some(slot) = child {
                stack.push(slot);
                child = self.node(slot).next;
            }
            let id = self.node(slot).id;
            // Destroying a large subtree must not pay a lookup per node when no
            // windowed list exists.
            if let Some(previous) = (!self.rows.is_empty())
                .then(|| self.rows.remove(&id))
                .flatten()
            {
                journal.push(Undo::Rows {
                    id,
                    slot,
                    previous: Some(previous),
                    reset: false,
                    splices: Box::default(),
                });
            }
            if list_config(&self.node(slot).kind).is_some_and(|config| config.selection.is_some()) {
                let previous = self
                    .selections
                    .remove(&id)
                    .unwrap_or_else(|| unreachable!("selectable list owns state"));
                self.total_selection_ranges -= previous.ranges().len();
                journal.push(Undo::Selection {
                    id,
                    slot,
                    previous: Some(previous),
                    reset: false,
                });
            }
            if !self.panes.is_empty()
                && let Some(previous) = self.panes.replace(id, None)
            {
                journal.push(Undo::Pane {
                    id,
                    previous: Some(previous),
                });
            }
            self.prune_concealed(id, journal);
            let node = self.slots.take(slot);
            self.text_bytes -= owned_text_bytes(&node);
            self.list_metadata_entries -= metadata_len(&node.kind);
            let children = if list_config(&node.kind).is_some() {
                self.child_counts.take(id)
            } else {
                0
            };
            if let NodeKind::Element(Kind::Image(image)) = &node.kind {
                self.image_bytes -= image.source.value.as_str().len();
            }
            self.ids.remove(&node.id);
            self.free.push(slot);
            journal.push(Undo::Destroyed {
                slot,
                node: Box::new(node),
                children,
            });
        }
        Ok(())
    }
}

/// Window roots `open_window` registers and `close_window` retires (MW-1). Both cost
/// O(open windows) at most and never touch a child.
impl Tree {
    pub(super) fn open_window(
        &mut self,
        root: NodeId,
        spec: WindowSpec,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        if !(1..=MAX_WINDOW_ROOT).contains(&root.get())
            || self.ids.contains_key(&root)
            || self
                .window_high_water
                .is_some_and(|high_water| root <= high_water)
        {
            return Err(Reason::Id {
                id: root,
                high_water: self.window_high_water,
            });
        }
        limit(Resource::Windows, self.roots.len() + 1, MAX_WINDOWS)?;
        limit(Resource::Nodes, self.ids.len() + 1, MAX_NODES)?;
        if !spec.minimum_fits() {
            return Err(Reason::Window {
                root,
                reason: WindowReason::Size,
            });
        }
        let (slot, reused) = self.allocate(Node {
            id: root,
            kind: NodeKind::Root,
            edit_state: None,
            parent: None,
            first_child: None,
            last_child: None,
            previous: None,
            next: None,
        });
        self.roots.push(slot);
        self.declarations.open(root, spec);
        self.window_high_water = Some(root);
        self.batch
            .outputs
            .windows
            .push(WindowChange::Opened { root, spec });
        journal.push(Undo::OpenedWindow { slot, reused });
        Ok(())
    }

    pub(super) fn close_window(
        &mut self,
        root: NodeId,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let slot = self.slot(root)?;
        let node = self.node(slot);
        if node.kind != NodeKind::Root {
            return Err(Reason::Kind { id: root });
        }
        if self.declarations.spec(root).is_none() {
            return Err(Reason::Window {
                root,
                reason: WindowReason::Native,
            });
        }
        if node.first_child.is_some() {
            return Err(Reason::Window {
                root,
                reason: WindowReason::NotEmpty,
            });
        }
        let position = self
            .roots
            .iter()
            .position(|&registered| registered == slot)
            .unwrap_or_else(|| unreachable!("a live root is registered"));
        self.roots.remove(position);
        let records = self.declarations.close(root);
        let node = self.slots.take(slot);
        self.ids.remove(&root);
        self.free.push(slot);
        // A window this batch opened leaves no trace; one that was open before reports
        // its close.
        let windows = &mut self.batch.outputs.windows;
        match windows.iter().position(
            |change| matches!(change, WindowChange::Opened { root: opened, .. } if *opened == root),
        ) {
            Some(opened) => {
                windows.remove(opened);
            }
            None => windows.push(WindowChange::Closed { root }),
        }
        journal.push(Undo::ClosedWindow {
            slot,
            closed: Box::new(ClosedWindow {
                node,
                records,
                position,
            }),
        });
        Ok(())
    }

    /// Undoes `open_window`. Rollback runs in reverse, so the root is the last
    /// registered one again.
    pub(super) fn rollback_opened_window(&mut self, slot: Slot, reused: bool) {
        let registered = self.roots.pop();
        debug_assert_eq!(registered, Some(slot));
        let root = self.node(slot).id;
        self.declarations.forget(root);
        self.rollback_created(slot, reused);
    }

    /// Undoes `close_window`, putting the root back at its registration position.
    pub(super) fn rollback_closed_window(&mut self, slot: Slot, closed: ClosedWindow) {
        let ClosedWindow {
            node,
            records,
            position,
        } = closed;
        let retired = self.free.pop();
        debug_assert_eq!(retired, Some(slot));
        debug_assert!(position <= self.roots.len());
        let root = node.id;
        self.ids.insert(root, slot);
        self.slots.restore(slot, node);
        self.roots.insert(position, slot);
        self.declarations.reopen(root, records);
    }
}

fn owned_text_bytes(node: &Node) -> usize {
    let declared = crate::accessibility::declaration_bytes(
        common_props(&node.kind).and_then(|props| props.accessibility.as_deref()),
    );
    declared
        + match &node.kind {
            NodeKind::Element(Kind::Raw(text)) => text.len(),
            NodeKind::Element(Kind::TextInput(input)) => {
                node.edit_state
                    .as_ref()
                    .unwrap_or_else(|| unreachable!("input owns state"))
                    .text()
                    .len()
                    + input.placeholder.len()
            }
            _ => 0,
        }
}

pub(super) fn validate_input_text(id: NodeId, text: &str, multiline: bool) -> Result<(), Reason> {
    limit(Resource::TextBytes, text.len(), MAX_TEXT_BYTES)?;
    if text.contains(['\r', '\u{2028}', '\u{2029}']) || (!multiline && text.contains('\n')) {
        return Err(Reason::InputText { id });
    }
    Ok(())
}

/// Whether the declaration asks for more than one of multiline, combobox and secure. The
/// last two are kinds of single-line input, and a suggestion list would show a secret.
pub(super) fn input_modes_conflict(input: &crate::TextInputProps) -> bool {
    let modes = [
        input.multiline.is_some(),
        input.combobox.is_some(),
        input.secure,
    ];
    modes.into_iter().filter(|declared| *declared).count() > 1
}

/// Create-time declaration rules. An empty `default_value` is its default, so it is
/// indistinguishable from absence and does not conflict with a controlled `value`.
pub(super) fn validate_input(id: NodeId, input: &crate::TextInputProps) -> Result<(), Reason> {
    if (input.value.is_some() && !input.default_value.is_empty()) || input_modes_conflict(input) {
        return Err(Reason::InputMode { id });
    }
    if input.props.scroll != Scroll::None || input.props.list.is_some() {
        return Err(Reason::Kind { id });
    }
    let initial = input.value.as_deref().unwrap_or(&input.default_value);
    validate_input_text(id, initial, input.multiline.is_some())?;
    validate_input_text(id, &input.placeholder, input.multiline.is_some())?;
    // Initial text over the limit is the app's (old data, say) and is kept: the limit
    // bounds only what the user adds (`EditState`).
    if input
        .max_length_utf16
        .is_some_and(|limit| limit > MAX_TEXT_BYTES)
    {
        return Err(Reason::InputText { id });
    }
    Ok(())
}

/// Every style a node declares: its base style and each nonempty overlay. The patterns
/// name every field, so an overlay added later does not compile until it is placed here.
fn declared_styles(props: &Props) -> impl Iterator<Item = &Style> {
    let Props {
        style,
        hover_style,
        focus_style,
        pressed_style,
        press: _,
        context_menu: _,
        selectable: _,
        focusable: _,
        hidden: _,
        scroll: _,
        list: _,
        accessibility: _,
        view,
        focus_group: _,
    } = props;
    let ViewDeclarations {
        drop_style,
        selected_style,
        inactive_style,
        window_drag: _,
        focus_ring: _,
        number_of_lines: _,
        ellipsize_mode: _,
        layer: _,
        drop: _,
        split: _,
        split_pane: _,
        outline_row: _,
        table: _,
        table_cell: _,
        chevron: _,
        focus_entry: _,
        toolbar: _,
        stick_to_end: _,
        at_end_change: _,
        layout_change: _,
        default_action: _,
    } = &**view;
    let overlays = [
        hover_style,
        focus_style,
        pressed_style,
        drop_style,
        selected_style,
        inactive_style,
    ];
    std::iter::once(&**style).chain(overlays.into_iter().filter_map(Overlay::style))
}

pub(super) fn validate_image(id: NodeId, image: &crate::ImageProps) -> Result<(), Reason> {
    let props = &image.props;
    if props.scroll != Scroll::None
        || props.list.is_some()
        || declared_styles(props).any(|style| style.padding.is_some())
    {
        return Err(Reason::Kind { id });
    }
    limit(
        Resource::ImageBytes,
        image.source.value.as_str().len(),
        image.source.value.byte_limit(),
    )
}

fn validate_create_kind(id: NodeId, kind: &Kind) -> Result<(), Reason> {
    if !matches!(kind, Kind::Text(_))
        && kind_props(kind).is_some_and(|props| {
            props.selectable
                || props.number_of_lines.is_some()
                || props.ellipsize_mode != crate::EllipsizeMode::Tail
        })
    {
        return Err(Reason::Kind { id });
    }
    if !matches!(kind, Kind::View(_))
        && kind_props(kind).is_some_and(|props| {
            props.layer.is_some()
                || props.focus_group.is_some()
                || props.window_drag
                || props.focus_ring
                || props.drop.is_some()
                || !props.drop_style.is_empty()
                || props.split.is_some()
                || props.outline_row.is_some()
                || props.split_pane.is_some()
                || props.table.is_some()
                || props.table_cell.is_some()
                || props.chevron.is_some()
                || props.focus_entry.is_some()
                || props.toolbar.is_some()
                || props.stick_to_end
                || props.at_end_change
                || props.default_action
        })
    {
        return Err(Reason::Kind { id });
    }
    if !matches!(kind, Kind::View(_) | Kind::Text(_))
        && kind_props(kind)
            .is_some_and(|props| props.context_menu || !props.selected_style.is_empty())
    {
        return Err(Reason::Kind { id });
    }
    if !matches!(
        kind,
        Kind::View(_) | Kind::Text(_) | Kind::TextInput(_) | Kind::Image(_)
    ) && kind_props(kind)
        .is_some_and(|props| !props.inactive_style.is_empty() || props.layout_change)
    {
        return Err(Reason::Kind { id });
    }
    if let Kind::ActivityIndicator(indicator) = kind
        && (indicator.props.scroll != Scroll::None || indicator.props.list.is_some())
    {
        return Err(Reason::Kind { id });
    }
    if let Kind::Text(props) = kind
        && (props.scroll != Scroll::None || props.list.is_some())
    {
        return Err(Reason::Kind { id });
    }
    if let Kind::View(props) = kind {
        if view_conflict(props) {
            return Err(Reason::Conflict { id });
        }
        if !split_range_valid(props) {
            return Err(Reason::SplitRange { id });
        }
    }
    Ok(())
}
