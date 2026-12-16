//! Applying a `Patch` op to a node's declaration.

use super::{
    MAX_TEXT_BYTES, NodeKind, Slot, Tree, Undo, common_props, containers::is_split,
    containers::is_table, controls::validate_stepper_patch_kind, lifecycle::input_modes_conflict,
    lifecycle::validate_image, lifecycle::validate_input, lifecycle::validate_input_text, limit,
    lists::list_config, lists::metadata_len,
};
use crate::{Kind, NodeId, Patch, Props, Reason, Resource, Scroll};

impl Tree {
    fn apply_leaf_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &mut crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let numeric = match &self.node(slot).kind {
            NodeKind::Element(Kind::Slider(_)) => Some(Reason::SliderMode { id }),
            NodeKind::Element(Kind::Stepper(_)) => Some(Reason::StepperMode { id }),
            _ => None,
        };
        let stepper = matches!(numeric, Some(Reason::StepperMode { .. }));
        if stepper {
            validate_stepper_patch_kind(id, props)?;
        } else if props
            .slider
            .as_ref()
            .and_then(|numeric| numeric.stepper.as_ref())
            .is_some_and(|patch| !patch.is_keep())
        {
            return Err(Reason::Kind { id });
        }
        if let Some(mode) = numeric {
            // The TextInput half of the shared value fields: string sets are the wrong
            // kind, a value reset is a mode change, a default reset is ignored.
            if let Some(input) = &mut props.input {
                match input.default_value {
                    Patch::Keep => {}
                    Patch::Reset => input.default_value = Patch::Keep,
                    Patch::Set(_) => return Err(Reason::Kind { id }),
                }
                if input.value != Patch::Keep {
                    return Err(mode);
                }
            }
        }
        if stepper {
            self.apply_stepper_props(id, slot, props, journal)?;
        } else {
            self.apply_slider_props(id, slot, props, journal)?;
        }
        self.apply_input_props(id, slot, props, journal)?;
        self.apply_image_props(id, slot, props, journal)?;
        if props.animating != Patch::Keep {
            let NodeKind::Element(Kind::ActivityIndicator(current)) = &mut self.node_mut(slot).kind
            else {
                return Err(Reason::Kind { id });
            };
            journal.push(Undo::Indicator {
                slot,
                animating: current.animating,
            });
            patch_or(&mut current.animating, &props.animating, true);
        }
        if matches!(
            self.node(slot).kind,
            NodeKind::Element(Kind::TextInput(_) | Kind::Slider(_) | Kind::Stepper(_))
        ) && props.focusable == Patch::Reset
        {
            props.focusable = Patch::Set(crate::Focusable::Yes);
        }
        Ok(())
    }

    fn apply_props(
        &mut self,
        id: NodeId,
        mut props: crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let metadata_changed = props
            .list
            .as_deref()
            .is_some_and(|update| *update != Patch::Keep);
        let slot = self.slot(id)?;
        validate_searchbox_patch(id, &self.node(slot).kind, props.accessibility.as_deref())?;
        let old_metadata = metadata_len(&self.node(slot).kind);
        self.apply_leaf_props(id, slot, &mut props, journal)?;
        let Some(current) = patch_target(&mut self.node_mut(slot).kind, &props) else {
            return Err(Reason::Kind { id });
        };
        // Preserve reset history even when a later set restores the declaration.
        let retired_split = (current.split.is_some() && props.split == Patch::Reset).then_some(id);
        let old = current.clone();
        patch(&mut current.style, props.style);
        patch(&mut current.hover_style, props.hover_style);
        patch(&mut current.focus_style, props.focus_style);
        patch(&mut current.pressed_style, props.pressed_style);
        patch(&mut current.press, props.press);
        patch(&mut current.context_menu, props.context_menu);
        patch(&mut current.selectable, props.selectable);
        patch(&mut current.focusable, props.focusable);
        patch(&mut current.hidden, props.hidden);
        patch(&mut current.scroll, props.scroll);
        patch_optional(
            &mut current.list,
            props.list.map(|update| *update).unwrap_or_default(),
        );
        apply_view_patch(current, props.view);
        match props.accessibility.map(|accessibility| *accessibility) {
            None | Some(Patch::Keep) => {}
            Some(Patch::Reset) => current.accessibility = None,
            Some(Patch::Set(value)) => {
                current.accessibility = crate::accessibility::canonical(Some(Box::new(value)));
            }
        }
        let conflict = view_conflict(current);
        let split_range = !split_range_valid(current);
        let layered = current.layer.is_some();
        let declared = (
            crate::accessibility::declaration_bytes(old.accessibility.as_deref()),
            crate::accessibility::declaration_bytes(current.accessibility.as_deref()),
        );
        let was_list = old.list.is_some();
        let is_list = current.list.is_some();
        let children = self.sync_list_count(slot, was_list, is_list);
        journal.push(Undo::Props {
            slot,
            props: Box::new(old),
            children,
            retired_split,
        });
        if conflict {
            return Err(Reason::Conflict { id });
        }
        if split_range {
            return Err(Reason::SplitRange { id });
        }
        // Attached nodes never change parent, so this and the attach check are the only
        // places a layer View can end up under something other than a root.
        if layered
            && let Some(parent) = self.node(slot).parent
            && !matches!(self.node(parent).kind, NodeKind::Root)
        {
            return Err(Reason::ChildKind {
                parent: self.node(parent).id,
                child: id,
            });
        }
        if metadata_changed {
            self.batch.touched.metadata.insert(id);
            self.list_metadata_entries =
                self.metadata_total(old_metadata, metadata_len(&self.node(slot).kind))?;
        }
        // The journal entry above restores the old declaration if this fails.
        self.text_bytes = self.text_total(declared.0, declared.1)?;
        if let NodeKind::Element(Kind::Image(image)) = &self.node(slot).kind {
            validate_image(id, image)?;
        }
        Ok(())
    }

    fn apply_image_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let update = props.image.as_deref().filter(|image| !image.is_keep());
        let NodeKind::Element(Kind::Image(current)) = &self.node(slot).kind else {
            return if update.is_some() {
                Err(Reason::Kind { id })
            } else {
                Ok(())
            };
        };
        let Some(update) = update else { return Ok(()) };
        let mut next = current.clone();
        match &update.source {
            Patch::Reset => return Err(Reason::ImageSource { id }),
            Patch::Set(source) => {
                if source.request < current.source.request
                    || (source.request == current.source.request
                        && source.value != current.source.value)
                {
                    return Err(Reason::ImageRequest { id });
                }
                next.source = std::sync::Arc::new(source.clone());
            }
            Patch::Keep => {}
        }
        patch(&mut next.resize_mode, update.resize_mode.clone());
        patch(&mut next.load_start, update.load_start.clone());
        patch(&mut next.load, update.load.clone());
        patch(&mut next.error, update.error.clone());
        validate_image(id, &next)?;
        let total = self.image_bytes - current.source.value.as_str().len()
            + next.source.value.as_str().len();
        limit(
            Resource::TotalImageBytes,
            total,
            crate::MAX_TOTAL_IMAGE_BYTES,
        )?;
        journal.push(Undo::Image {
            slot,
            props: current.clone(),
        });
        self.image_bytes = total;
        self.node_mut(slot).kind = NodeKind::Element(Kind::Image(next));
        Ok(())
    }

    fn apply_input_props(
        &mut self,
        id: NodeId,
        slot: Slot,
        props: &crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let update = props.input.as_deref().filter(|input| !input.is_keep());
        let NodeKind::Element(Kind::TextInput(input)) = &self.node(slot).kind else {
            return match update {
                Some(_) => Err(Reason::Kind { id }),
                None => Ok(()),
            };
        };
        let Some(update) = update else {
            return Ok(());
        };
        if update.value != Patch::Keep
            || matches!(update.multiline, Patch::Reset)
            || (input.multiline.is_none() && update.multiline != Patch::Keep)
            || (input.multiline.is_some() && update.combobox != Patch::Keep)
        {
            return Err(Reason::InputMode { id });
        }
        let mut next = input.clone();
        if let Patch::Set(config) = update.multiline {
            next.multiline = Some(config);
        }
        patch_optional(&mut next.combobox, update.combobox.clone());
        patch(&mut next.secure, update.secure.clone());
        patch(&mut next.frame, update.frame.clone());
        // Checked on what the patch leaves behind, so one patch may trade modes.
        if input_modes_conflict(&next) {
            return Err(Reason::InputMode { id });
        }
        match &update.default_value {
            Patch::Set(text) => {
                let mut validation = next.clone();
                validation.default_value.clone_from(text);
                validate_input(id, &validation)?;
            }
            Patch::Keep | Patch::Reset => {}
        }
        patch(&mut next.placeholder, update.placeholder.clone());
        patch_or(&mut next.editable, &update.editable, true);
        patch_optional(&mut next.max_length_utf16, update.max_length_utf16.clone());
        patch(&mut next.change_text, update.change_text.clone());
        patch(&mut next.submit, update.submit.clone());
        validate_input_text(id, &next.placeholder, next.multiline.is_some())?;
        // default_value is historical, and live text over a lowered limit is kept: the
        // limit constrains later insertions only (`EditState::set_max_length`).
        if next
            .max_length_utf16
            .is_some_and(|limit| limit > MAX_TEXT_BYTES)
        {
            return Err(Reason::InputText { id });
        }
        let text_bytes = self.text_total(input.placeholder.len(), next.placeholder.len())?;
        journal.push(Undo::Input {
            slot,
            props: input.clone(),
        });
        self.text_bytes = text_bytes;
        let node = self.node_mut(slot);
        node.edit_state
            .as_mut()
            .unwrap_or_else(|| unreachable!("input owns state"))
            .set_max_length(next.max_length_utf16);
        node.kind = NodeKind::Element(Kind::TextInput(next));
        Ok(())
    }

    pub(super) fn apply_patch_and_modes(
        &mut self,
        id: NodeId,
        props: crate::PropsPatch,
        journal: &mut Vec<Undo>,
    ) -> Result<(), Reason> {
        let slot = self.slot(id)?;
        let selection_changed = props
            .list
            .as_deref()
            .is_some_and(|patch| !matches!(patch, Patch::Keep))
            && (list_config(&self.node(slot).kind)
                .is_some_and(|config| config.selection.is_some())
                || matches!(props.list.as_deref(), Some(Patch::Set(config)) if config.selection.is_some()));
        let pane_changed = props.split_pane != Patch::Keep;
        let pane_reset = props.split_pane == Patch::Reset;
        let split_changed = props.split != Patch::Keep;
        let outline_row_set = matches!(props.outline_row, Patch::Set(_));
        let table_set = matches!(props.table, Patch::Set(_));
        // A header or body candidate changed, so its parent's shape may have.
        let shape_changed = split_changed
            || props
                .list
                .as_deref()
                .is_some_and(|patch| *patch != Patch::Keep);
        // Only a list patch can remove the flag, so other patches skip the read.
        let was_outline = props
            .list
            .as_deref()
            .is_some_and(|patch| *patch != Patch::Keep)
            && list_config(&self.node(slot).kind).is_some_and(|config| config.outline);
        let previous_pane = if pane_changed {
            common_props(&self.node(slot).kind).and_then(|props| props.split_pane)
        } else {
            None
        };
        let toolbar_changed = props.toolbar != Patch::Keep;
        let previous_toolbar = if toolbar_changed {
            common_props(&self.node(slot).kind).and_then(|props| props.toolbar)
        } else {
            None
        };
        self.apply_props(id, props, journal)?;
        if split_changed && is_split(&self.node(slot).kind) {
            self.batch.touched.splits.insert(id);
        }
        if outline_row_set {
            self.batch.touched.outline_rows.insert(id);
        }
        if table_set {
            self.batch.touched.tables.insert(id);
        }
        if shape_changed
            && let Some(parent) = self.node(slot).parent
            && is_table(&self.node(parent).kind)
        {
            self.batch.touched.tables.insert(self.node(parent).id);
        }
        if was_outline && !list_config(&self.node(slot).kind).is_some_and(|config| config.outline) {
            self.batch.touched.outline_lists.insert(id);
        }
        if pane_changed {
            self.sync_pane_declaration(slot, previous_pane, pane_reset, journal);
        }
        if toolbar_changed {
            self.sync_toolbar_declaration(slot, previous_toolbar, journal);
        }
        self.sync_rows_mode(slot, journal, selection_changed);
        Ok(())
    }
}

fn validate_searchbox_patch(
    id: NodeId,
    kind: &NodeKind,
    update: Option<&Patch<crate::Accessibility>>,
) -> Result<(), Reason> {
    if matches!(update, Some(Patch::Set(declaration))
        if declaration.role == Some(crate::AccessibilityRole::SearchBox))
        && !matches!(kind, NodeKind::Element(Kind::TextInput(_)))
    {
        return Err(Reason::Kind { id });
    }
    Ok(())
}

// Each helper applies one `Patch` field: keep leaves the target and set replaces it.
// They differ only in what a reset restores. A field whose reset or set does more
// than that matches its patch where it is applied.

/// Reset restores `T::default()`, built only for a reset.
fn patch<T: Default>(target: &mut T, update: Patch<T>) {
    match update {
        Patch::Keep => {}
        Patch::Reset => *target = T::default(),
        Patch::Set(value) => *target = value,
    }
}

fn apply_view_patch(current: &mut Props, storage: crate::ViewPatchStorage) {
    let update = crate::ViewPatch::from(storage);
    patch(&mut current.window_drag, update.window_drag);
    patch(&mut current.focus_ring, update.focus_ring);
    patch_optional(&mut current.drop, update.drop);
    patch(&mut current.drop_style, update.drop_style);
    patch(&mut current.selected_style, update.selected_style);
    patch(&mut current.inactive_style, update.inactive_style);
    patch_optional(&mut current.number_of_lines, update.number_of_lines);
    patch(&mut current.ellipsize_mode, update.ellipsize_mode);
    patch_optional(&mut current.split, update.split);
    patch_optional(&mut current.outline_row, update.outline_row);
    patch_optional(&mut current.table, update.table);
    patch_optional(&mut current.table_cell, update.table_cell);
    patch_optional(&mut current.chevron, update.chevron);
    patch_optional(&mut current.focus_group, update.focus_group);
    patch_optional(&mut current.focus_entry, update.focus_entry);
    patch_optional(&mut current.toolbar, update.toolbar);
    patch(&mut current.stick_to_end, update.stick_to_end);
    patch(&mut current.at_end_change, update.at_end_change);
    patch(&mut current.layout_change, update.layout_change);
    patch(&mut current.default_action, update.default_action);
    apply_split_pane_patch(&mut current.split_pane, update.split_pane);
    patch_optional(
        &mut current.layer,
        update.layer.map(|layer| *layer).unwrap_or_default(),
    );
}

/// A set over an existing declaration keeps that declaration's `default_size` and
/// `default_collapsed`: they initialize live state once, when the declaration first
/// appears, so later values are validated by decoding and then ignored.
fn apply_split_pane_patch(current: &mut Option<crate::SplitPane>, update: Patch<crate::SplitPane>) {
    match (current.as_mut(), update) {
        (_, Patch::Keep) => {}
        (_, Patch::Reset) => *current = None,
        (Some(previous), Patch::Set(next)) => {
            *previous = crate::SplitPane {
                default_size: previous.default_size,
                default_collapsed: previous.default_collapsed,
                ..next
            };
        }
        (None, Patch::Set(next)) => *current = Some(next),
    }
}

/// A View cannot combine `list` with non-none `scroll`, nor `split` with either, nor
/// `table` with any of the three, nor a toolbar `bar` with any of the four or a `layer`.
pub(super) fn view_conflict(props: &Props) -> bool {
    let scrolls = props.scroll != Scroll::None;
    (props.list.is_some() && scrolls)
        || (props.split.is_some() && (scrolls || props.list.is_some()))
        || (props.table.is_some() && (scrolls || props.list.is_some() || props.split.is_some()))
        || (props.toolbar == Some(crate::Toolbar::Bar)
            && (scrolls
                || props.list.is_some()
                || props.split.is_some()
                || props.table.is_some()
                || props.layer.is_some()))
        || props
            .list
            .as_deref()
            .is_some_and(crate::outline::outline_conflicts)
}

/// Whether a declared pane range has `max` at least `min`; no declaration is valid.
pub(super) fn split_range_valid(props: &Props) -> bool {
    props
        .split_pane
        .as_ref()
        .is_none_or(crate::SplitPane::range_valid)
}

/// The common props a patch may edit on this node, or `None` when the patch
/// touches a field the kind does not have (`kind`).
fn patch_target<'kind>(
    kind: &'kind mut NodeKind,
    props: &crate::PropsPatch,
) -> Option<&'kind mut Props> {
    match kind {
        NodeKind::Element(Kind::View(current)) if keeps_text_only(props) => Some(current),
        NodeKind::Element(Kind::ActivityIndicator(indicator)) if keeps_control_only(props) => {
            Some(&mut indicator.props)
        }
        NodeKind::Element(Kind::Slider(slider)) if keeps_control_only(props) => {
            Some(&mut slider.props)
        }
        NodeKind::Element(Kind::Stepper(stepper))
            if keeps_control_only(props) && props.press == Patch::Keep =>
        {
            Some(&mut stepper.props)
        }
        NodeKind::Element(Kind::Image(image)) if keeps_leaf_only(props) => Some(&mut image.props),
        NodeKind::Element(Kind::TextInput(input)) if keeps_leaf_only(props) => {
            Some(&mut input.props)
        }
        NodeKind::Element(Kind::Text(current)) if keeps_view_only(props) => Some(current),
        NodeKind::Root
        | NodeKind::Element(
            Kind::View(_)
            | Kind::Text(_)
            | Kind::Raw(_)
            | Kind::TextInput(_)
            | Kind::Image(_)
            | Kind::ActivityIndicator(_)
            | Kind::Slider(_)
            | Kind::Stepper(_),
        ) => None,
    }
}

/// Reset restores `default`.
pub(super) fn patch_or<Value: Copy>(target: &mut Value, update: &Patch<Value>, default: Value) {
    match *update {
        Patch::Keep => {}
        Patch::Reset => *target = default,
        Patch::Set(value) => *target = value,
    }
}

/// Reset clears an optional declaration; set stores the value converted with `From`,
/// which boxes it for a boxed declaration.
pub(super) fn patch_optional<Value, Stored: From<Value>>(
    target: &mut Option<Stored>,
    update: Patch<Value>,
) {
    match update {
        Patch::Keep => {}
        Patch::Reset => *target = None,
        Patch::Set(value) => *target = Some(Stored::from(value)),
    }
}

/// Whether a patch leaves every View-only prop (`scroll`, `list`, `layer`, `focus_group`,
/// `window_drag`, `focus_ring`, `drop`, `drop_style`, `split`, `split_pane`, `outline_row`, `table`,
/// `table_cell`, `chevron`, `focus_entry`, `toolbar`, `stick_to_end`, `at_end_change`, `default_action`)
/// unchanged, as a patch must on every other kind with props.
fn keeps_view_only(props: &crate::PropsPatch) -> bool {
    props.window_drag == Patch::Keep
        && props.focus_ring == Patch::Keep
        && props.chevron == Patch::Keep
        && props.focus_entry == Patch::Keep
        && props.toolbar == Patch::Keep
        && props.stick_to_end == Patch::Keep
        && props.at_end_change == Patch::Keep
        && props.default_action == Patch::Keep
        && props.drop == Patch::Keep
        && props.split == Patch::Keep
        && props.outline_row == Patch::Keep
        && props.table == Patch::Keep
        && props.table_cell == Patch::Keep
        && props.split_pane == Patch::Keep
        && props.drop_style == Patch::Keep
        && props.focus_group == Patch::Keep
        && props.scroll == Patch::Keep
        && props
            .list
            .as_deref()
            .is_none_or(|update| *update == Patch::Keep)
        && props
            .layer
            .as_deref()
            .is_none_or(|update| *update == Patch::Keep)
}

/// Whether a patch leaves every Text-only declaration unchanged.
fn keeps_text_only(props: &crate::PropsPatch) -> bool {
    props.selectable == Patch::Keep
        && props.number_of_lines == Patch::Keep
        && props.ellipsize_mode == Patch::Keep
}

/// Whether a leaf patch leaves View/Text-only declarations unchanged.
fn keeps_leaf_only(props: &crate::PropsPatch) -> bool {
    keeps_view_only(props)
        && props.context_menu == Patch::Keep
        && keeps_text_only(props)
        && props.selected_style == Patch::Keep
}

/// Whether a Slider, Stepper or `ActivityIndicator` patch leaves every declaration those
/// kinds lack unchanged: the leaf-only ones, and `inactive_style` (v53) and
/// `layout_change` (CTL-1), which only View, Text, `TextInput` and Image take.
fn keeps_control_only(props: &crate::PropsPatch) -> bool {
    keeps_leaf_only(props)
        && props.inactive_style == Patch::Keep
        && props.layout_change == Patch::Keep
}
