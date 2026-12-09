//! Serde-only `style` helpers, compiled only with the `serde` feature: the `MapOnly`
//! conversions, the null check and field diagnostic the `style!` macro's per-field
//! decoders use, the margin edge's number-or-`"auto"` form, the number-or-tuple form of
//! border widths and radii, and the font family's generic-or-name string.
use super::{
    Corners, Edges, FontFamily, GenericFontFamily, MarginEdge, Overlay, Style, StyleStorage,
};
use crate::{FamilyName, Finite, NonNegative, WireEnum};

impl From<crate::protocol::wire::MapOnly<Style>> for Overlay {
    fn from(crate::protocol::wire::MapOnly(style): crate::protocol::wire::MapOnly<Style>) -> Self {
        Self::new(style)
    }
}

pub(super) fn non_null<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

// serde's error trait accepts Display rather than a structured path. Keep field
// and source separate until that final formatting boundary.
pub(super) struct FieldDiagnostic<Error> {
    pub(super) field: &'static str,
    pub(super) source: Error,
}

impl<Error: std::fmt::Display> std::fmt::Display for FieldDiagnostic<Error> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.field, self.source)
    }
}

impl From<crate::protocol::wire::MapOnly<Style>> for StyleStorage {
    fn from(crate::protocol::wire::MapOnly(style): crate::protocol::wire::MapOnly<Style>) -> Self {
        style.into()
    }
}

// A point edge stays a bare number, so every numeric margin keeps its wire bytes.
impl serde::Serialize for MarginEdge {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Points(points) => serializer.serialize_f64(points.get()),
            Self::Auto => serializer.serialize_str("auto"),
        }
    }
}

impl<'de> serde::Deserialize<'de> for MarginEdge {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl serde::de::Visitor<'_> for Visitor {
            type Value = MarginEdge;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a finite number of points or \"auto\"")
            }

            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<MarginEdge, E> {
                Finite::new(value)
                    .map(MarginEdge::Points)
                    .map_err(E::custom)
            }

            #[expect(
                clippy::cast_precision_loss,
                reason = "an integer that rounds is past 2^24 and refused either way"
            )]
            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<MarginEdge, E> {
                self.visit_f64(value as f64)
            }

            #[expect(
                clippy::cast_precision_loss,
                reason = "an integer that rounds is past 2^24 and refused either way"
            )]
            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<MarginEdge, E> {
                self.visit_f64(value as f64)
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<MarginEdge, E> {
                if value == "auto" {
                    Ok(MarginEdge::Auto)
                } else {
                    Err(E::unknown_variant(value, &["auto"]))
                }
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

// One string either way. With no session at hand, a name is checked by its grammar
// only; whether a session declares it is the live decoder's check.
impl serde::Serialize for FontFamily {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for FontFamily {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let spelling = <String as serde::Deserialize>::deserialize(deserializer)?;
        if let Some(generic) = GenericFontFamily::from_wire(&spelling) {
            return Ok(Self::Generic(generic));
        }
        FamilyName::new(&spelling)
            .map(Self::Named)
            .map_err(serde::de::Error::custom)
    }
}

/// Four nonnegative values whose wire form is one number when they agree and a
/// four-value tuple otherwise: border widths and corner radii.
pub(super) trait Uniform: Copy + From<[NonNegative; 4]> + Into<[NonNegative; 4]> {}

impl Uniform for Edges<NonNegative> {}

impl Uniform for Corners<NonNegative> {}

// Four equal values are written as the bare number JS sends for them, so a tree read
// back from a fixture compares equal to the wire bytes that built it.
#[expect(
    clippy::ref_option,
    reason = "serde's serialize_with hands the field over by reference"
)]
pub(super) fn write_uniform<S: serde::Serializer, T: Uniform>(
    value: &Option<T>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let Some(value) = value else {
        return serializer.serialize_none();
    };
    let four: [NonNegative; 4] = (*value).into();
    let [first, second, third, fourth] = four;
    if second == first && third == first && fourth == first {
        serde::Serialize::serialize(&first, serializer)
    } else {
        serde::Serialize::serialize(&four, serializer)
    }
}

pub(super) fn uniform<'de, D: serde::Deserializer<'de>, T: Uniform>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    struct Visitor<T>(std::marker::PhantomData<T>);

    impl<'de, T: Uniform> serde::de::Visitor<'de> for Visitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a nonnegative number or four of them")
        }

        fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<T, E> {
            NonNegative::new(value)
                .map(|one| T::from([one; 4]))
                .map_err(E::custom)
        }

        #[expect(
            clippy::cast_precision_loss,
            reason = "an integer that rounds is past 2^24 and refused either way"
        )]
        fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<T, E> {
            self.visit_f64(value as f64)
        }

        #[expect(
            clippy::cast_precision_loss,
            reason = "an integer that rounds is past 2^24 and refused either way"
        )]
        fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<T, E> {
            self.visit_f64(value as f64)
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<T, A::Error> {
            let mut next = |index| {
                seq.next_element::<NonNegative>()?
                    .ok_or_else(|| serde::de::Error::invalid_length(index, &self))
            };
            let four = [next(0)?, next(1)?, next(2)?, next(3)?];
            if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                return Err(serde::de::Error::invalid_length(5, &self));
            }
            Ok(T::from(four))
        }
    }

    deserializer
        .deserialize_any(Visitor(std::marker::PhantomData))
        .map(Some)
}
