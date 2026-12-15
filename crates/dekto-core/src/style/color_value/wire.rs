//! The serde form of a declared colour, compiled only with the `serde` feature: one
//! array of four channels, or of eight for a pair, as the live decoder reads it.
use super::ColorValue;

// A plain colour keeps the bytes it had before pairs.
impl serde::Serialize for ColorValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Rgba(color) => color.serialize(serializer),
            Self::Pair { light, dark } => {
                let (light, dark): ([u8; 4], [u8; 4]) = (light.into(), dark.into());
                serializer.collect_seq(light.into_iter().chain(dark))
            }
        }
    }
}

impl<'de> serde::Deserialize<'de> for ColorValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = ColorValue;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("four colour channels, or eight for a light and a dark colour")
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<ColorValue, A::Error> {
                // Refused at its ninth entry, so a long array is never read into memory.
                let mut channels = [0_u8; 8];
                let mut length = 0;
                while let Some(channel) = seq.next_element::<u8>()? {
                    let Some(slot) = channels.get_mut(length) else {
                        return Err(serde::de::Error::invalid_length(length + 1, &self));
                    };
                    *slot = channel;
                    length += 1;
                }
                let [r, g, b, a, dark @ ..] = channels;
                let light = [r, g, b, a].into();
                match length {
                    4 => Ok(ColorValue::Rgba(light)),
                    8 => Ok(ColorValue::Pair {
                        light,
                        dark: dark.into(),
                    }),
                    _ => Err(serde::de::Error::invalid_length(length, &self)),
                }
            }
        }

        deserializer.deserialize_seq(Visitor)
    }
}
