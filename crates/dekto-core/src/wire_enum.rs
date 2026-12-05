//! Fieldless enums whose wire form is one fixed string per variant. The `wire_enum!`
//! invocation is the only place a spelling is written in Rust: decoders, encoders and the
//! test-only serde derive all read it from there, and `packages/dekto`'s
//! `wire-enums.test.ts` reads the same invocations to pin the TypeScript schema to them
//! (WIRE-ENUMS).

/// A fieldless enum whose wire form is one fixed string per variant, declared with
/// `wire_enum!`.
///
/// Guarantees: `SPELLINGS` lists every variant's spelling once, in declaration order, and
/// no two are equal (a repeated spelling does not compile, since the generated match
/// would have an unreachable arm). `from_wire` and `as_wire` are inverse: for every
/// variant `v`, `from_wire(v.as_wire()) == Some(v)`, and `from_wire` returns `None` for
/// every string not in `SPELLINGS`.
pub trait WireEnum: Copy + Sized + 'static {
    /// Every variant's spelling, in declaration order.
    const SPELLINGS: &'static [&'static str];

    /// The variant `spelling` names, matched exactly (case-sensitive, no trimming), or
    /// `None` for any other string.
    fn from_wire(spelling: &str) -> Option<Self>;

    /// This variant's spelling, one of `SPELLINGS`.
    fn as_wire(self) -> &'static str;
}

/// Declares a fieldless enum with one wire spelling per variant, written
/// `Variant = "spelling"`, and implements [`WireEnum`] for it. With the test-only `serde`
/// feature it also derives serde with each variant renamed to its spelling, so serde's own
/// derive produces the wire form and its errors from the same table.
///
/// Attributes before the enum and before each variant (docs, derives, `#[default]`) pass
/// through unchanged.
macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident = $spelling:literal
            ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
        $vis enum $name {
            $(
                $(#[$variant_meta])*
                #[cfg_attr(feature = "serde", serde(rename = $spelling))]
                $variant,
            )+
        }

        impl $crate::WireEnum for $name {
            const SPELLINGS: &'static [&'static str] = &[$($spelling),+];

            #[inline]
            #[deny(
                unreachable_patterns,
                reason = "a repeated spelling would leave a variant no wire string decodes to"
            )]
            fn from_wire(spelling: &str) -> Option<Self> {
                match spelling {
                    $($spelling => Some(Self::$variant),)+
                    _ => None,
                }
            }

            #[inline]
            fn as_wire(self) -> &'static str {
                match self {
                    $(Self::$variant => $spelling,)+
                }
            }
        }
    };
}

#[cfg(test)]
mod tests;
