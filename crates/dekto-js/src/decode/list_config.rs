//! A View's `list` declaration: axis, row extents, overscan, row metadata, reorder,
//! outline, selection and `stick_to_end`.
use super::{
    At, Atom, Budget, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, boolean,
    fail, number, true_only, u32_integer, variant,
};
use dekto_core::{ItemExtent, ListAxis, ListConfig, Overscan};
use rquickjs::Value;

impl Decoder<'_> {
    fn selection_config(
        &self,
        value: Value<'_>,
    ) -> Result<dekto_core::SelectionConfig, DecodeError> {
        scan_list! { selection_config { mode, allow_empty, highlight } }

        let object = self.scanned(value, &selection_config::keys(self.keys))?;
        let mode = object.required(
            selection_config::field::mode,
            variant::<dekto_core::SelectionMode, 32>,
        )?;
        let allow_empty = object
            .optional(selection_config::field::allow_empty, boolean)?
            .unwrap_or(true);
        let highlight = object
            .optional(
                selection_config::field::highlight,
                variant::<dekto_core::SelectionHighlight, 32>,
            )?
            .unwrap_or(dekto_core::SelectionHighlight::Native);
        Ok(dekto_core::SelectionConfig {
            mode,
            allow_empty,
            highlight,
        })
    }

    pub(super) fn list(&self, value: Value<'_>) -> Result<Box<ListConfig>, DecodeError> {
        scan_list! {
            list {
                axis,
                item_extent,
                overscan,
                estimated_item_extent,
                windowed,
                row_metadata,
                reorder,
                selection,
                outline,
                stick_to_end,
            }
        }

        let object = self.scanned(value, &list::keys(self.keys))?;
        let present = object.present;
        let axis = object.required(list::field::axis, variant::<ListAxis, 32>)?;
        let extent = match (
            present.has(list::item_extent),
            present.has(list::estimated_item_extent),
        ) {
            (true, false) => dekto_core::ListExtent::Fixed(
                object.required(list::field::item_extent, item_extent)?,
            ),
            (false, true) => dekto_core::ListExtent::Estimated(
                object.required(list::field::estimated_item_extent, estimated_item_extent)?,
            ),
            _ => return Err(fail(Reason::VariantCount)),
        };
        let overscan = object.optional(list::field::overscan, overscan)?;
        let selection =
            object.optional(list::field::selection, |value| self.selection_config(value))?;
        Ok(Box::new(ListConfig {
            outline: object
                .optional(list::field::outline, true_only)?
                .unwrap_or(false),
            selection,
            row_metadata: object
                .optional(list::field::row_metadata, |value| self.metadata(value))?
                .unwrap_or_default(),
            windowed: object
                .optional(list::field::windowed, true_only)?
                .unwrap_or(false),
            reorder: object
                .optional(list::field::reorder, true_only)?
                .unwrap_or(false),
            axis,
            extent,
            overscan,
            // A plain boolean like the View prop of the same name (CTL-1).
            stick_to_end: object
                .optional(list::field::stick_to_end, boolean)?
                .unwrap_or(false),
        }))
    }

    fn metadata(&self, value: Value<'_>) -> Result<dekto_core::ListMetadata, DecodeError> {
        scan_list! { metadata { index, kind, sticky } }

        let (array, length) = self.array(value, dekto_core::MAX_LIST_METADATA_ENTRIES)?;
        let remaining = self
            .metadata_left
            .get()
            .checked_sub(length)
            .ok_or_else(|| fail(Reason::Budget(Budget::BatchListMetadataEntries)))?;
        self.metadata_left.set(remaining);
        let mut entries = Vec::with_capacity(length);
        for position in 0..length {
            let value = self.element(&array, position)?;
            let decode = || {
                let object = self.scanned(value, &metadata::keys(self.keys))?;
                let index = object.required(metadata::field::index, u32_integer)?;
                let kind = object.required(
                    metadata::field::kind,
                    variant::<dekto_core::ListRowKind, 32>,
                )?;
                let sticky = object
                    .optional(metadata::field::sticky, true_only)?
                    .unwrap_or(false);
                dekto_core::ListRowMetadata::new(index, kind, sticky)
                    .map_err(Reason::from)
                    .map_err(fail)
            };
            entries.push(decode().index(position)?);
        }
        dekto_core::ListMetadata::new(&entries)
            .map_err(Reason::from)
            .map_err(fail)
    }
}

fn item_extent(value: Value<'_>) -> Result<ItemExtent, DecodeError> {
    ItemExtent::new(number(value)?).map_err(|error| fail(error.into()))
}

fn estimated_item_extent(value: Value<'_>) -> Result<dekto_core::EstimatedItemExtent, DecodeError> {
    dekto_core::EstimatedItemExtent::new(number(value)?).map_err(|error| fail(error.into()))
}

fn overscan(value: Value<'_>) -> Result<Overscan, DecodeError> {
    Overscan::new(number(value)?).map_err(|error| fail(error.into()))
}
