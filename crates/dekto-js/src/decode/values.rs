//! Values more than one decoder reads: four-entry tuples and colours, slider and
//! stepper numbers and line counts.
use super::{At, DecodeError, Decoder, Reason, fail, integer, number};
use dekto_core::Color;
use rquickjs::Value;

impl Decoder<'_> {
    pub(super) fn tuple<T>(
        &self,
        value: Value<'_>,
        decode: impl Fn(Value<'_>) -> Result<T, DecodeError>,
    ) -> Result<[T; 4], DecodeError> {
        let (object, length) = self.array(value, 4)?;
        if length != 4 {
            return Err(fail(Reason::TupleLength("four", length)));
        }
        let item = |index| decode(self.element(&object, index)?).index(index);
        Ok([item(0)?, item(1)?, item(2)?, item(3)?])
    }

    pub(super) fn color(&self, value: Value<'_>) -> Result<Color, DecodeError> {
        self.tuple(value, |value| {
            u8::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
        })
        .map(Color::from)
    }
}

pub(super) fn slider_number(value: Value<'_>) -> Result<f64, DecodeError> {
    dekto_core::slider::validate_number(number(value)?).map_err(|error| fail(error.into()))
}

pub(super) fn slider_step(value: Value<'_>) -> Result<f64, DecodeError> {
    let value = slider_number(value)?;
    if value < 0.0 {
        return Err(fail(
            dekto_core::ValueError::BelowMinimum {
                value,
                minimum: 0.0,
            }
            .into(),
        ));
    }
    Ok(value)
}

pub(super) fn number_of_lines(value: Value<'_>) -> Result<std::num::NonZeroU16, DecodeError> {
    let value = u16::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))?;
    std::num::NonZeroU16::new(value).ok_or_else(|| fail(Reason::Integer))
}
