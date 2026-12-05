//! The split container's numeric values: thickness and priority through their core
//! constructors.
use super::{DecodeError, Reason, fail, integer, number};
use rquickjs::Value;

pub(super) fn split_thickness(value: Value<'_>) -> Result<dekto_core::SplitThickness, DecodeError> {
    dekto_core::SplitThickness::new(number(value)?).map_err(|error| fail(error.into()))
}

pub(super) fn split_priority(value: Value<'_>) -> Result<dekto_core::SplitPriority, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    dekto_core::SplitPriority::new(value).map_err(|error| fail(error.into()))
}
