//! Values more than one decoder reads: four-entry tuples and colours, slider and
//! stepper numbers and line counts.
use super::{At, DecodeError, Decoder, Reason, fail, integer, number, variant};
use dekto_core::{Color, ColorValue, SystemColor};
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
        self.tuple(value, channel).map(Color::from)
    }

    /// A colour that a window resolves: four channels, eight for a light and a dark colour,
    /// or a system colour's name. Only the fields native resolves read it: the four style
    /// colours, a slider's three, a split's dividers and a chevron's inks. A shadow reads
    /// [`Self::color`], which refuses a pair and a name (HUE-1).
    pub(super) fn color_value(&self, value: Value<'_>) -> Result<ColorValue, DecodeError> {
        if value.is_string() {
            return variant::<SystemColor, 32>(value).map(ColorValue::System);
        }
        let (object, length) = self.array(value, 8)?;
        let item = |index| channel(self.element(&object, index)?).index(index);
        let color = |first: usize| -> Result<Color, DecodeError> {
            Ok([
                item(first)?,
                item(first + 1)?,
                item(first + 2)?,
                item(first + 3)?,
            ]
            .into())
        };
        match length {
            4 => color(0).map(ColorValue::Rgba),
            8 => Ok(ColorValue::Pair {
                light: color(0)?,
                dark: color(4)?,
            }),
            _ => Err(fail(Reason::TupleLength("four or eight", length))),
        }
    }
}

/// One colour channel, an integer in `0..=255`.
fn channel(value: Value<'_>) -> Result<u8, DecodeError> {
    u8::try_from(integer(value)?).map_err(|_| fail(Reason::Integer))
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
