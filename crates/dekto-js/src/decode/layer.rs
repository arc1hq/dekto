//! A View's `layer` declaration: a modal, a popover and its anchor, or a sheet.
use super::{
    At, Atom, DecodeError, Decoder, Field, Keys, Persistent, Presence, Reason, boolean, fail,
    finite, id, nonnegative, variant,
};
use dekto_core::{
    Finite, Layer, ModalLayer, NonNegative, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
    PopoverLayer, PopoverNavigation, PopoverSide,
};
use rquickjs::Value;

impl Decoder<'_> {
    /// Exact variant shapes keep live and serde decoding in agreement.
    pub(super) fn layer(&self, value: Value<'_>) -> Result<Layer, DecodeError> {
        scan_list! { layer { modal, popover, sheet } }

        let object = self.scanned(value, &layer::keys(self.keys))?;
        match object.present {
            layer::modal => object
                .required(layer::field::modal, |value| self.modal_layer(value))
                .map(Layer::Modal),
            layer::popover => object
                .required(layer::field::popover, |value| self.popover_layer(value))
                .map(Layer::Popover),
            layer::sheet => object
                .required(layer::field::sheet, |value| self.sheet_layer(value))
                .map(Layer::Sheet),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_anchor(&self, value: Value<'_>) -> Result<PopoverAnchor, DecodeError> {
        scan_list! { popover_anchor { node, point } }

        let object = self.scanned(value, &popover_anchor::keys(self.keys))?;
        match object.present {
            popover_anchor::node => object
                .required(popover_anchor::field::node, id)
                .map(PopoverAnchor::Node),
            popover_anchor::point => object
                .required(popover_anchor::field::point, |value| {
                    self.popover_point(value)
                })
                .map(PopoverAnchor::Point),
            _ => Err(fail(Reason::VariantCount)),
        }
    }

    fn popover_point(&self, value: Value<'_>) -> Result<[Finite; 2], DecodeError> {
        let (point, length) = self.array(value, 2)?;
        if length != 2 {
            return Err(fail(Reason::TupleLength("two", length)));
        }
        let item = |index| finite(self.element(&point, index)?).index(index);
        Ok([item(0)?, item(1)?])
    }

    fn popover_layer(&self, value: Value<'_>) -> Result<PopoverLayer, DecodeError> {
        scan_list! {
            popover_layer {
                anchor,
                side,
                align,
                offset,
                match_width,
                navigation,
                initial_focus,
            }
        }

        let object = self.scanned(value, &popover_layer::keys(self.keys))?;
        let anchor = object.required(popover_layer::field::anchor, |value| {
            self.popover_anchor(value)
        })?;
        let mut result = PopoverLayer {
            anchor,
            side: PopoverSide::default(),
            align: PopoverAlign::default(),
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::default(),
            initial_focus: PopoverInitialFocus::default(),
        };
        if let Some(side) =
            object.optional(popover_layer::field::side, variant::<PopoverSide, 32>)?
        {
            result.side = side;
        }
        if let Some(align) =
            object.optional(popover_layer::field::align, variant::<PopoverAlign, 32>)?
        {
            result.align = align;
        }
        if let Some(offset) = object.optional(popover_layer::field::offset, nonnegative)? {
            result.offset = offset;
        }
        if let Some(match_width) = object.optional(popover_layer::field::match_width, boolean)? {
            result.match_width = match_width;
        }
        if let Some(navigation) = object.optional(
            popover_layer::field::navigation,
            variant::<PopoverNavigation, 32>,
        )? {
            result.navigation = navigation;
        }
        if let Some(focus) = object.optional(
            popover_layer::field::initial_focus,
            variant::<PopoverInitialFocus, 32>,
        )? {
            result.initial_focus = focus;
        }
        Ok(result)
    }

    fn sheet_layer(&self, value: Value<'_>) -> Result<dekto_core::SheetLayer, DecodeError> {
        scan_list! { sheet_layer { open } }

        let object = self.scanned(value, &sheet_layer::keys(self.keys))?;
        let mut result = dekto_core::SheetLayer::default();
        if let Some(open) = object.optional(sheet_layer::field::open, boolean)? {
            result.open = open;
        }
        Ok(result)
    }

    fn modal_layer(&self, value: Value<'_>) -> Result<ModalLayer, DecodeError> {
        scan_list! { modal_layer { animation, open } }

        let object = self.scanned(value, &modal_layer::keys(self.keys))?;
        let mut result = ModalLayer::default();
        if let Some(animation) = object.optional(
            modal_layer::field::animation,
            variant::<dekto_core::LayerAnimation, 32>,
        )? {
            result.animation = animation;
        }
        if let Some(open) = object.optional(modal_layer::field::open, boolean)? {
            result.open = open;
        }
        Ok(result)
    }
}
