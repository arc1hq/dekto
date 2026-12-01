//! The layer and popover enum values: one exact wire spelling per variant, anything else
//! an unknown variant.
use super::{DecodeError, Reason, fail, text};
use rquickjs::Value;
use tansy_core::{
    LayerAnimation, PopoverAlign, PopoverInitialFocus, PopoverNavigation, PopoverSide,
};

pub(super) fn layer_animation(value: Value<'_>) -> Result<LayerAnimation, DecodeError> {
    match text(value, 32)?.as_str() {
        "none" => Ok(LayerAnimation::None),
        "fade" => Ok(LayerAnimation::Fade),
        "slide" => Ok(LayerAnimation::Slide),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn popover_side(value: Value<'_>) -> Result<PopoverSide, DecodeError> {
    match text(value, 32)?.as_str() {
        "top" => Ok(PopoverSide::Top),
        "bottom" => Ok(PopoverSide::Bottom),
        "left" => Ok(PopoverSide::Left),
        "right" => Ok(PopoverSide::Right),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn popover_align(value: Value<'_>) -> Result<PopoverAlign, DecodeError> {
    match text(value, 32)?.as_str() {
        "start" => Ok(PopoverAlign::Start),
        "center" => Ok(PopoverAlign::Center),
        "end" => Ok(PopoverAlign::End),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn popover_navigation(value: Value<'_>) -> Result<PopoverNavigation, DecodeError> {
    match text(value, 32)?.as_str() {
        "menu" => Ok(PopoverNavigation::Menu),
        "tab" => Ok(PopoverNavigation::Tab),
        "none" => Ok(PopoverNavigation::None),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}

pub(super) fn popover_initial_focus(value: Value<'_>) -> Result<PopoverInitialFocus, DecodeError> {
    match text(value, 32)?.as_str() {
        "first" => Ok(PopoverInitialFocus::First),
        "checked" => Ok(PopoverInitialFocus::Checked),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
