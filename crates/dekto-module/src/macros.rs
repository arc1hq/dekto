//! `record!` and `string_enum!`: a struct or a unit enum together with its [`Native`] impl,
//! so a typed module's parameters, results and events can be objects and string unions.
//!
//! Both are declarative macros that expand in the module author's crate. Every name they
//! write is a full path (`$crate::…`, `::core::…`, `::std::…`), so the author's crate needs
//! no `use` lines for them, and they add no item besides the type and its impl.
//!
//! [`Native`]: crate::Native

/// Declares a struct that crosses to JavaScript as an object with exactly its fields, and
/// implements [`Native`](crate::Native) for it.
///
/// Each field's key in JavaScript is the field name, or the string literal after `=`.
/// Attributes and doc comments on the struct and on each field pass through, and the struct
/// gets no derives of its own. The struct may not be generic and has at least one field.
/// A field whose name is a raw identifier (`r#type`) needs an explicit key (`= "type"`).
///
/// The impl guarantees:
///
/// - **describe** registers a record definition named after the struct, with one member per
///   field in declaration order, and returns a ref to it. The name is registered before the
///   fields are described, so a field that holds the struct again (through `Option<Box<…>>`
///   or `Vec<…>`) is a ref and describing ends.
/// - **decode** reads an object. Each field is taken by its key in declaration order; an
///   absent or `null` key gives `None` for an `Option` field, and an absent key for any other
///   field is [`DecodeProblem::MissingField`](crate::DecodeProblem::MissingField). The first
///   field that does not fit is the error. Once every field is read, any member left over is
///   [`DecodeProblem::UnknownMembers`](crate::DecodeProblem::UnknownMembers), which gives
///   their count and never a key.
/// - **encode** writes an object with every field in declaration order; `None` is `null`.
///
/// ```
/// dekto_module::string_enum! {
///     /// How `readText` decodes bytes.
///     pub enum Encoding { Utf8 = "utf8", Latin1 = "latin1" }
/// }
///
/// dekto_module::record! {
///     /// What `readText` takes besides the path.
///     #[derive(Debug, PartialEq)]
///     pub struct ReadOptions {
///         pub encoding: Encoding,
///         pub max_bytes: Option<u32> = "maxBytes",
///     }
/// }
///
/// use dekto_module::{Finite, Map, Native, Path, Value};
///
/// let mut members = Map::new();
/// members.insert("encoding".to_owned(), Value::String("utf8".to_owned()))?;
/// let options = ReadOptions::from_value(Value::Object(members), &mut Path::new())?;
/// assert_eq!(options, ReadOptions { encoding: Encoding::Utf8, max_bytes: None });
///
/// let Value::Object(written) = options.into_value()? else { unreachable!() };
/// assert_eq!(written.get("maxBytes"), Some(&Value::Null));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[macro_export]
macro_rules! record {
    (@key $field:ident) => {
        ::core::stringify!($field)
    };
    (@key $field:ident $key:literal) => {
        $key
    };
    (
        $(#[$meta:meta])*
        $vis:vis struct $name:ident {
            $(
                $(#[$field_meta:meta])*
                $field_vis:vis $field:ident : $field_type:ty $(= $key:literal)?
            ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $name {
            $(
                $(#[$field_meta])*
                $field_vis $field: $field_type,
            )+
        }

        impl $crate::Native for $name {
            fn describe(types: &mut $crate::TypeSet) -> $crate::Type {
                types.record::<Self>(::core::stringify!($name), |types| {
                    ::std::vec![$(
                        $crate::Field {
                            key: $crate::record!(@key $field $($key)?),
                            value_type: <$field_type as $crate::Native>::describe(types),
                        },
                    )+]
                })
            }

            fn from_value(
                value: $crate::Value,
                path: &mut $crate::Path,
            ) -> ::core::result::Result<Self, $crate::DecodeError> {
                let mut fields =
                    $crate::RecordDecoder::new(value, ::core::stringify!($name), path)?;
                let decoded = Self {
                    $(
                        $field: fields
                            .field::<$field_type>($crate::record!(@key $field $($key)?))?,
                    )+
                };
                fields.finish()?;
                ::core::result::Result::Ok(decoded)
            }

            fn into_value(self) -> ::core::result::Result<$crate::Value, $crate::EncodeError> {
                let mut record =
                    $crate::RecordEncoder::new([$(::core::stringify!($field)),+].len());
                $(
                    record.field($crate::record!(@key $field $($key)?), self.$field)?;
                )+
                ::core::result::Result::Ok(record.finish())
            }
        }
    };
}

/// Declares a unit enum that crosses to JavaScript as one of a fixed set of strings, and
/// implements [`Native`](crate::Native) for it.
///
/// Each variant names its text after `=`. Attributes and doc comments on the enum and on
/// each variant pass through, and the enum derives `Debug`, `Clone`, `Copy`, `PartialEq`
/// and `Eq`, so the author must not derive those again. It has at least one variant. Two
/// variants with the same text draw an `unreachable_patterns` warning where the enum is
/// declared, even from another crate.
///
/// The impl guarantees:
///
/// - **describe** registers an enum definition named after the enum, with the texts in
///   declaration order, and returns a ref to it.
/// - **decode** reads a string equal to one of the texts as its variant. Any other value,
///   or another string, is a mismatch that lists the texts and never shows the string.
/// - **encode** writes the variant's text.
///
/// ```
/// dekto_module::string_enum! {
///     /// Where a toast appears.
///     pub enum Corner { TopLeft = "top-left", BottomRight = "bottom-right" }
/// }
///
/// use dekto_module::{Native, Path, Value};
///
/// let corner = Corner::from_value(Value::String("top-left".to_owned()), &mut Path::new())?;
/// assert_eq!(corner, Corner::TopLeft);
/// assert_eq!(Corner::BottomRight.into_value()?, Value::String("bottom-right".to_owned()));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[macro_export]
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident = $text:literal
            ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(
            ::core::fmt::Debug,
            ::core::clone::Clone,
            ::core::marker::Copy,
            ::core::cmp::PartialEq,
            ::core::cmp::Eq,
        )]
        $vis enum $name {
            $(
                $(#[$variant_meta])*
                $variant,
            )+
        }

        impl $crate::Native for $name {
            fn describe(types: &mut $crate::TypeSet) -> $crate::Type {
                types.enumeration::<Self>(::core::stringify!($name), &[$($text),+])
            }

            fn from_value(
                value: $crate::Value,
                path: &mut $crate::Path,
            ) -> ::core::result::Result<Self, $crate::DecodeError> {
                match $crate::decode_enum_text(&value, &[$($text),+], path)? {
                    $(
                        $text => ::core::result::Result::Ok(Self::$variant),
                    )+
                    _ => ::core::unreachable!(
                        "decode_enum_text returns one of the texts it is given"
                    ),
                }
            }

            fn into_value(self) -> ::core::result::Result<$crate::Value, $crate::EncodeError> {
                let text: &'static str = match self {
                    $(
                        Self::$variant => $text,
                    )+
                };
                ::core::result::Result::Ok($crate::Value::String(
                    ::std::borrow::ToOwned::to_owned(text),
                ))
            }
        }
    };
}

#[cfg(test)]
mod tests;
