//! The rare View declarations and their patches: `split` through `table_cell`,
//! `chevron`, `focus_entry` and the toolbar overflow role (v58).
use super::{
    At, Atom, DecodeError, Decoder, Keys, Persistent, Presence, Reason, boolean, fail, focus_entry,
    list_integer, props_patch, text, view,
};
use dekto_core::{Props, PropsPatch, Toolbar, ToolbarPriority};
use rquickjs::{Object, Value};

impl Decoder<'_> {
    /// Decodes the rare View declarations: `split` through `table_cell`, `chevron`,
    /// `focus_entry` and `toolbar`.
    pub(super) fn view_declarations(
        &self,
        object: &Object<'_>,
        present: Presence,
        props: &mut Props,
    ) -> Result<(), DecodeError> {
        if present.has(view::split) {
            props.split = Some(
                self.split(self.get(object, &self.keys.split)?)
                    .field("split")?,
            );
        }
        if present.has(view::split_pane) {
            props.split_pane = Some(
                self.split_pane(self.get(object, &self.keys.split_pane)?)
                    .field("split_pane")?,
            );
        }
        if present.has(view::outline_row) {
            props.outline_row = Some(
                self.outline_row(self.get(object, &self.keys.outline_row)?)
                    .field("outline_row")?,
            );
        }
        if present.has(view::table) {
            props.table = Some(
                self.table(self.get(object, &self.keys.table)?)
                    .field("table")?,
            );
        }
        if present.has(view::table_cell) {
            props.table_cell = Some(
                self.table_cell(self.get(object, &self.keys.table_cell)?)
                    .field("table_cell")?,
            );
        }
        if present.has(view::chevron) {
            props.chevron = Some(
                self.chevron(self.get(object, &self.keys.chevron)?)
                    .field("chevron")?,
            );
        }
        if present.has(view::focus_entry) {
            props.focus_entry =
                Some(focus_entry(self.get(object, &self.keys.focus_entry)?).field("focus_entry")?);
        }
        if present.has(view::toolbar) {
            props.toolbar = Some(
                self.toolbar(self.get(object, &self.keys.toolbar)?)
                    .field("toolbar")?,
            );
        }
        Ok(())
    }

    fn table(&self, value: Value<'_>) -> Result<dekto_core::Table, DecodeError> {
        scan_list! { table { alternating } }

        let (object, present) = self.scan(value, &table::keys(self.keys))?;
        let mut table = dekto_core::Table::default();
        if present.has(table::alternating) {
            table.alternating =
                boolean(self.get(&object, &self.keys.alternating)?).field("alternating")?;
        }
        Ok(table)
    }

    fn table_cell(&self, value: Value<'_>) -> Result<dekto_core::TableCell, DecodeError> {
        let object = self.fields(value, &[&self.keys.column])?;
        let column = list_integer(self.get(&object, &self.keys.column)?).field("column")?;
        dekto_core::TableCell::new(column)
            .map_err(|error| fail(error.into()))
            .field("column")
    }

    /// A `{direction?, color, inactive_color?}` object: `color` is required, `direction`
    /// defaults to `down`, and `inactive_color` (v59), when present, is a colour like
    /// `color`.
    fn chevron(&self, value: Value<'_>) -> Result<dekto_core::Chevron, DecodeError> {
        scan_list! { chevron { direction, color, inactive_color } }

        let (object, present) = self.scan(value, &chevron::keys(self.keys))?;
        if present.lacks(chevron::color) {
            return Err(fail(Reason::MissingField)).field("color");
        }
        let direction = if present.has(chevron::direction) {
            chevron_direction(self.get(&object, &self.keys.direction)?).field("direction")?
        } else {
            dekto_core::ChevronDirection::Down
        };
        let color = self
            .color(self.get(&object, &self.keys.color)?)
            .field("color")?;
        let inactive_color = if present.has(chevron::inactive_color) {
            Some(
                self.color(self.get(&object, &self.keys.inactive_color)?)
                    .field("inactive_color")?,
            )
        } else {
            None
        };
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
        object: &Object<'_>,
        present: Presence,
        result: &mut PropsPatch,
    ) -> Result<(), DecodeError> {
        if present.has(props_patch::split) {
            result.split = self
                .patch(self.get(object, &self.keys.split)?, |decoder, value| {
                    decoder.split(value)
                })
                .field("split")?;
        }
        if present.has(props_patch::split_pane) {
            result.split_pane = self
                .patch(
                    self.get(object, &self.keys.split_pane)?,
                    |decoder, value| decoder.split_pane(value),
                )
                .field("split_pane")?;
        }
        if present.has(props_patch::outline_row) {
            result.outline_row = self
                .patch(
                    self.get(object, &self.keys.outline_row)?,
                    |decoder, value| decoder.outline_row(value),
                )
                .field("outline_row")?;
        }
        if present.has(props_patch::table) {
            result.table = self
                .patch(self.get(object, &self.keys.table)?, |decoder, value| {
                    decoder.table(value)
                })
                .field("table")?;
        }
        if present.has(props_patch::table_cell) {
            result.table_cell = self
                .patch(
                    self.get(object, &self.keys.table_cell)?,
                    |decoder, value| decoder.table_cell(value),
                )
                .field("table_cell")?;
        }
        if present.has(props_patch::chevron) {
            result.chevron = self
                .patch(self.get(object, &self.keys.chevron)?, |decoder, value| {
                    decoder.chevron(value)
                })
                .field("chevron")?;
        }
        if present.has(props_patch::focus_entry) {
            result.focus_entry = self
                .patch(self.get(object, &self.keys.focus_entry)?, |_, value| {
                    focus_entry(value)
                })
                .field("focus_entry")?;
        }
        if present.has(props_patch::toolbar) {
            result.toolbar = self
                .patch(self.get(object, &self.keys.toolbar)?, |decoder, value| {
                    decoder.toolbar(value)
                })
                .field("toolbar")?;
        }
        Ok(())
    }

    /// A `toolbar` role (v58): an object with exactly one key, `bar`, `item`, `space` or
    /// `overflow`, whose value is an object; only `item` takes a field, `priority`.
    fn toolbar(&self, value: Value<'_>) -> Result<Toolbar, DecodeError> {
        scan_list! { toolbar { bar, item, space, overflow } }

        let (object, present) = self.scan(value, &toolbar::keys(self.keys))?;
        match present {
            toolbar::bar => self
                .fields(self.get(&object, &self.keys.bar)?, &[])
                .map(|_| Toolbar::Bar)
                .field("bar"),
            toolbar::item => self
                .toolbar_item(self.get(&object, &self.keys.item)?)
                .field("item"),
            toolbar::space => self
                .fields(self.get(&object, &self.keys.space)?, &[])
                .map(|_| Toolbar::Space)
                .field("space"),
            toolbar::overflow => self
                .fields(self.get(&object, &self.keys.overflow)?, &[])
                .map(|_| Toolbar::Overflow)
                .field("overflow"),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    /// An `item` body: `{priority?}`, where an absent priority is `standard`.
    fn toolbar_item(&self, value: Value<'_>) -> Result<Toolbar, DecodeError> {
        scan_list! { toolbar_item { priority } }

        let (object, present) = self.scan(value, &toolbar_item::keys(self.keys))?;
        let priority = if present.has(toolbar_item::priority) {
            toolbar_priority(self.get(&object, &self.keys.priority)?).field("priority")?
        } else {
            ToolbarPriority::Standard
        };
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
