//! The rare View declarations and their patches: `split` through `table_cell`,
//! `chevron`, `focus_entry`, the toolbar overflow role (v58), and `stick_to_end` with the
//! `at_end_change` and `layout_change` interests (CTL-1), and `default_action` (HUE-1).
use super::kind_props::layout_change;
use super::split_values::{split_priority, split_thickness};
use super::{
    Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, Scanned, boolean, fail,
    nonnegative, props_patch, u32_integer, variant, view,
};
use dekto_core::{Props, PropsPatch, Toolbar, ToolbarPriority};
use rquickjs::Value;

impl Decoder<'_> {
    /// Decodes the rare View declarations: `split` through `table_cell`, `chevron`,
    /// `focus_entry`, `toolbar`, `stick_to_end`, `at_end_change`, `default_action` and
    /// `layout_change`.
    pub(super) fn view_declarations(
        &self,
        object: &Scanned<'_, '_>,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if let Some(split) = object.optional(view::field::split, |value| self.split(value))? {
            props.split = Some(split);
        }
        if let Some(pane) =
            object.optional(view::field::split_pane, |value| self.split_pane(value))?
        {
            props.split_pane = Some(pane);
        }
        if let Some(row) =
            object.optional(view::field::outline_row, |value| self.outline_row(value))?
        {
            props.outline_row = Some(row);
        }
        if let Some(table) = object.optional(view::field::table, |value| self.table(value))? {
            props.table = Some(table);
        }
        if let Some(cell) =
            object.optional(view::field::table_cell, |value| self.table_cell(value))?
        {
            props.table_cell = Some(cell);
        }
        if let Some(chevron) = object.optional(view::field::chevron, |value| self.chevron(value))? {
            props.chevron = Some(chevron);
        }
        if let Some(entry) = object.optional(view::field::focus_entry, u32_integer)? {
            props.focus_entry = Some(entry);
        }
        if let Some(toolbar) = object.optional(view::field::toolbar, |value| self.toolbar(value))? {
            props.toolbar = Some(toolbar);
        }
        if let Some(stick_to_end) = object.optional(view::field::stick_to_end, boolean)? {
            props.stick_to_end = stick_to_end;
        }
        if let Some(at_end_change) = object.optional(view::field::at_end_change, boolean)? {
            props.at_end_change = at_end_change;
        }
        if let Some(default_action) = object.optional(view::field::default_action, boolean)? {
            props.default_action = default_action;
        }
        layout_change(object, view::field::layout_change, props)
    }

    fn split(&self, value: Value<'_>) -> Result<dekto_core::Split, DecodeError> {
        scan_list! {
            split {
                direction,
                thickness,
                divider_color,
                split_change,
                drag,
                divider_inset,
            }
        }

        let object = self.scanned(value, &split::keys(self.keys))?;
        let mut split = dekto_core::Split::default();
        if let Some(direction) = object.optional(
            split::field::direction,
            variant::<dekto_core::Direction, 32>,
        )? {
            split.direction = direction;
        }
        if let Some(thickness) = object.optional(split::field::thickness, split_thickness)? {
            split.thickness = thickness;
        }
        if let Some(color) =
            object.optional(split::field::divider_color, |value| self.color_value(value))?
        {
            split.divider_color = color;
        }
        if let Some(split_change) = object.optional(split::field::split_change, boolean)? {
            split.split_change = split_change;
        }
        if let Some(drag) =
            object.optional(split::field::drag, variant::<dekto_core::DividerDrag, 32>)?
        {
            split.drag = drag;
        }
        if let Some(inset) = object.optional(split::field::divider_inset, nonnegative)? {
            split.divider_inset = inset;
        }
        Ok(split)
    }

    fn split_pane(&self, value: Value<'_>) -> Result<dekto_core::SplitPane, DecodeError> {
        scan_list! {
            split_pane {
                min,
                max,
                priority,
                collapsible,
                default_size,
                default_collapsed,
            }
        }

        let object = self.scanned(value, &split_pane::keys(self.keys))?;
        let mut pane = dekto_core::SplitPane::default();
        if let Some(min) = object.optional(split_pane::field::min, nonnegative)? {
            pane.min = min;
        }
        if let Some(max) = object.optional(split_pane::field::max, nonnegative)? {
            pane.max = Some(max);
        }
        if let Some(priority) = object.optional(split_pane::field::priority, split_priority)? {
            pane.priority = priority;
        }
        if let Some(collapsible) = object.optional(split_pane::field::collapsible, boolean)? {
            pane.collapsible = collapsible;
        }
        if let Some(size) = object.optional(split_pane::field::default_size, nonnegative)? {
            pane.default_size = Some(size);
        }
        if let Some(collapsed) = object.optional(split_pane::field::default_collapsed, boolean)? {
            pane.default_collapsed = collapsed;
        }
        Ok(pane)
    }

    fn outline_row(&self, value: Value<'_>) -> Result<dekto_core::OutlineRow, DecodeError> {
        scan_list! { outline_row { level, expandable, expanded } }

        let object = self.exact(value, &outline_row::keys(self.keys))?;
        let level = object.required(outline_row::field::level, u32_integer)?;
        let expandable = object.required(outline_row::field::expandable, boolean)?;
        let expanded = object.required(outline_row::field::expanded, boolean)?;
        dekto_core::OutlineRow::new(level, expandable, expanded)
            .map_err(Reason::from)
            .map_err(fail)
    }

    fn table(&self, value: Value<'_>) -> Result<dekto_core::Table, DecodeError> {
        scan_list! { table { alternating } }

        let object = self.scanned(value, &table::keys(self.keys))?;
        let mut table = dekto_core::Table::default();
        if let Some(alternating) = object.optional(table::field::alternating, boolean)? {
            table.alternating = alternating;
        }
        Ok(table)
    }

    fn table_cell(&self, value: Value<'_>) -> Result<dekto_core::TableCell, DecodeError> {
        scan_list! { table_cell { column } }

        let object = self.exact(value, &table_cell::keys(self.keys))?;
        object.required(table_cell::field::column, |value| {
            dekto_core::TableCell::new(u32_integer(value)?).map_err(|error| fail(error.into()))
        })
    }

    /// A `{direction?, color, inactive_color?}` object: `color` is required, `direction`
    /// defaults to `down`, and `inactive_color` (v59), when present, is a colour like
    /// `color`.
    fn chevron(&self, value: Value<'_>) -> Result<dekto_core::Chevron, DecodeError> {
        scan_list! { chevron { direction, color, inactive_color } }

        let object = self.scanned(value, &chevron::keys(self.keys))?;
        object.require(chevron::field::color)?;
        let direction = object
            .optional(
                chevron::field::direction,
                variant::<dekto_core::ChevronDirection, 32>,
            )?
            .unwrap_or(dekto_core::ChevronDirection::Down);
        let color = object.required(chevron::field::color, |value| self.color_value(value))?;
        let inactive_color = object.optional(chevron::field::inactive_color, |value| {
            self.color_value(value)
        })?;
        Ok(dekto_core::Chevron {
            direction,
            color,
            inactive_color,
        })
    }

    /// Decodes the rare View declaration patches: `split` through `outline_row`,
    /// `table`, `table_cell`, `chevron`, `focus_entry`, `toolbar`, `stick_to_end`,
    /// `at_end_change` and `default_action`.
    pub(super) fn view_declarations_patch(
        &mut self,
        object: &Scanned<'_, '_>,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        if let Some(patch) =
            self.patch_field(object, props_patch::field::split, |decoder, value| {
                decoder.split(value)
            })?
        {
            result.split = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::split_pane, |decoder, value| {
                decoder.split_pane(value)
            })?
        {
            result.split_pane = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::outline_row, |decoder, value| {
                decoder.outline_row(value)
            })?
        {
            result.outline_row = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::table, |decoder, value| {
                decoder.table(value)
            })?
        {
            result.table = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::table_cell, |decoder, value| {
                decoder.table_cell(value)
            })?
        {
            result.table_cell = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::chevron, |decoder, value| {
                decoder.chevron(value)
            })?
        {
            result.chevron = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::focus_entry, |_, value| {
                u32_integer(value)
            })?
        {
            result.focus_entry = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::toolbar, |decoder, value| {
                decoder.toolbar(value)
            })?
        {
            result.toolbar = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::stick_to_end, |_, value| {
                boolean(value)
            })?
        {
            result.stick_to_end = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::at_end_change, |_, value| {
                boolean(value)
            })?
        {
            result.at_end_change = patch;
        }
        if let Some(patch) =
            self.patch_field(object, props_patch::field::default_action, |_, value| {
                boolean(value)
            })?
        {
            result.default_action = patch;
        }
        Ok(())
    }

    /// A `toolbar` role (v58): an object with exactly one key, `bar`, `item`, `space` or
    /// `overflow`, whose value is an object; only `item` takes a field, `priority`.
    fn toolbar(&self, value: Value<'_>) -> Result<Toolbar, DecodeError> {
        scan_list! { toolbar { bar, item, space, overflow } }

        let object = self.scanned(value, &toolbar::keys(self.keys))?;
        match object.present {
            toolbar::bar => object
                .required(toolbar::field::bar, |value| self.exact(value, &[]))
                .map(|_| Toolbar::Bar),
            toolbar::item => {
                object.required(toolbar::field::item, |value| self.toolbar_item(value))
            }
            toolbar::space => object
                .required(toolbar::field::space, |value| self.exact(value, &[]))
                .map(|_| Toolbar::Space),
            toolbar::overflow => object
                .required(toolbar::field::overflow, |value| self.exact(value, &[]))
                .map(|_| Toolbar::Overflow),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    /// An `item` body: `{priority?}`, where an absent priority is `standard`.
    fn toolbar_item(&self, value: Value<'_>) -> Result<Toolbar, DecodeError> {
        scan_list! { toolbar_item { priority } }

        let object = self.scanned(value, &toolbar_item::keys(self.keys))?;
        let priority = object
            .optional(
                toolbar_item::field::priority,
                variant::<ToolbarPriority, 32>,
            )?
            .unwrap_or(ToolbarPriority::Standard);
        Ok(Toolbar::Item { priority })
    }
}
