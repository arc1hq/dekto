//! The split container's numeric and enum values: thickness and priority through their
//! core constructors, the divider drag as one exact wire spelling per variant.
use super::{DecodeError, Reason, fail, integer, number, text};
use rquickjs::Value;

pub(super) fn split_thickness(value: Value<'_>) -> Result<dekto_core::SplitThickness, DecodeError> {
    dekto_core::SplitThickness::new(number(value)?).map_err(|error| fail(error.into()))
}

pub(super) fn split_priority(value: Value<'_>) -> Result<dekto_core::SplitPriority, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    dekto_core::SplitPriority::new(value).map_err(|error| fail(error.into()))
}

pub(super) fn divider_drag(value: Value<'_>) -> Result<dekto_core::DividerDrag, DecodeError> {
    match text(value, 32)?.as_str() {
        "adjacent" => Ok(dekto_core::DividerDrag::Adjacent),
        "last" => Ok(dekto_core::DividerDrag::Last),
        _ => Err(fail(Reason::UnknownVariant)),
    }
}
