//! The rare View declarations and their patches: `split` through `table_cell`,
//! `chevron`, `focus_entry` and the toolbar overflow role (v58).
use super::{
    Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, Scanned, boolean, fail,
    props_patch, text, u32_integer, view,
};
use dekto_core::{Props, PropsPatch, Toolbar, ToolbarPriority};
use rquickjs::Value;

impl Decoder<'_> {
    /// Decodes the rare View declarations: `split` through `table_cell`, `chevron`,
    /// `focus_entry` and `toolbar`.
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
        Ok(())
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
            .optional(chevron::field::direction, chevron_direction)?
            .unwrap_or(dekto_core::ChevronDirection::Down);
        let color = object.required(chevron::field::color, |value| self.color(value))?;
        let inactive_color =
            object.optional(chevron::field::inactive_color, |value| self.color(value))?;
        Ok(dekto_core::Chevron {
            direction,
            color,
            inactive_color,
        })
    }

    /// Decodes the rare View declaration patches: `split` through `outline_row`,
    /// `table`, `table_cell`, `chevron`, `focus_entry` and `toolbar`.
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
            .optional(toolbar_item::field::priority, toolbar_priority)?
            .unwrap_or(ToolbarPriority::Standard);
        Ok(Toolbar::Item { priority })
    }
}

fn chevron_direction(value: Value<'_>) -> Result<dekto_core::ChevronDirection, DecodeError> {
    match text(value, 32)?.as_str() {
        "down" => Ok(dekto_core::ChevronDirection::Down),
        "up_down" => Ok(dekto_core::ChevronDirection::UpDown),
        "double_right" => Ok(dekto_core::ChevronDirection::DoubleRight),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

fn toolbar_priority(value: Value<'_>) -> Result<ToolbarPriority, DecodeError> {
    match text(value, 32)?.as_str() {
        "low" => Ok(ToolbarPriority::Low),
        "standard" => Ok(ToolbarPriority::Standard),
        "high" => Ok(ToolbarPriority::High),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
