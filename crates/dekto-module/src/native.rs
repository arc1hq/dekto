//! Rust types that cross between JavaScript and a typed module: what each one is, how it is
//! read from a [`Value`] JavaScript sent, and how it is written back as one.
//!
//! Every decode path returns a [`DecodeError`] and every encode path an [`EncodeError`];
//! neither panics on any value. Both errors name where the problem is and what was wrong,
//! and never show the value or an object key from JavaScript.

use std::collections::BTreeMap;
use std::fmt;

use thiserror::Error;

use crate::limits::{MAX_KEY_BYTES, MAX_SAFE_INTEGER};
use crate::types::{DefinitionKind, Type, TypeSet};
use crate::value::{Finite, Map, MapError, Value, ValueKind};

/// A Rust type that crosses between JavaScript and a typed module: it says what it is,
/// reads itself from a checked [`Value`], and writes itself as one.
///
/// A type with no impl cannot appear in a typed signature, so a type the mapping leaves
/// out (`Vec<u8>` as raw bytes, `f32`, tuples, `HashMap`, `char`, `u128`) is a compile
/// error rather than a refusal at runtime.
pub trait Native: Sized {
    /// Its type, registering any named definition it needs in `types` first.
    fn describe(types: &mut TypeSet) -> Type;

    /// Reads a value JavaScript sent, taking it: strings and byte arrays move, never copy.
    /// `path` names where the value is, for the error; it is as it was when this returns.
    ///
    /// # Errors
    ///
    /// A [`DecodeError`] at the first place, in order, where `value` does not fit.
    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError>;

    /// Writes the value for JavaScript.
    ///
    /// # Errors
    ///
    /// An [`EncodeError`] if the value has no JavaScript form: a NaN or infinite number, an
    /// integer outside ±[`MAX_SAFE_INTEGER`], or a map key over [`MAX_KEY_BYTES`].
    fn into_value(self) -> Result<Value, EncodeError>;

    /// What a missing record member or trailing argument decodes as: `Some` only for
    /// `Option` (and a `Box` of one); `None` means it is required.
    #[must_use]
    fn absent() -> Option<Self> {
        None
    }
}

/// Raw bytes: a `Uint8Array` in JavaScript. A `Vec<u8>` is an array of integers instead,
/// so the two are never confused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Bytes(pub Vec<u8>);

impl From<Vec<u8>> for Bytes {
    /// Wraps the bytes without copying them.
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

impl From<Bytes> for Vec<u8> {
    /// Unwraps the bytes without copying them.
    fn from(bytes: Bytes) -> Self {
        bytes.0
    }
}

/// Where in a call's arguments, or in a value a module returns, a problem is.
///
/// It names argument indices with their declared names, record keys (declared in Rust),
/// array indices, and map members by position only, because a map's keys come from
/// JavaScript. So formatting a path never shows anything JavaScript sent.
///
/// It formats as `argument 1 (options).maxBytes`, `argument 0 (names)[2]` or
/// `argument 0 (headers){member 3}`; a path that does not start at an argument starts with
/// `value`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Path {
    elements: Vec<Element>,
}

/// One step of a [`Path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Element {
    /// A call's argument at `index`, declared as `name`.
    Argument { index: usize, name: &'static str },
    /// A record's member, by its declared key.
    Field(&'static str),
    /// An array's element at this index.
    Index(usize),
    /// A map's member at this position in insertion order.
    Member(usize),
}

impl Path {
    /// The empty path: the value itself.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The path of the argument at `index`, declared as `name`.
    #[must_use]
    pub fn argument(index: usize, name: &'static str) -> Self {
        Self {
            elements: vec![Element::Argument { index, name }],
        }
    }

    /// Runs `decode` with `element` pushed onto the path, and pops it again, whatever
    /// `decode` returns.
    fn within<Decoded>(
        &mut self,
        element: Element,
        decode: impl FnOnce(&mut Self) -> Result<Decoded, DecodeError>,
    ) -> Result<Decoded, DecodeError> {
        self.elements.push(element);
        let decoded = decode(self);
        self.elements.pop();
        decoded
    }
}

impl fmt::Display for Path {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !matches!(self.elements.first(), Some(Element::Argument { .. })) {
            formatter.write_str("value")?;
        }
        for element in &self.elements {
            match element {
                Element::Argument { index, name } => write!(formatter, "argument {index} ({name})"),
                Element::Field(key) => write!(formatter, ".{key}"),
                Element::Index(index) => write!(formatter, "[{index}]"),
                Element::Member(position) => write!(formatter, "{{member {position}}}"),
            }?;
        }
        Ok(())
    }
}

/// What a decoder expected, for error messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expected {
    /// `null`.
    Null,
    /// A boolean.
    Boolean,
    /// A number.
    Number,
    /// An integer from `min` to `max`, both inclusive.
    Integer {
        /// The smallest allowed.
        min: i64,
        /// The largest allowed.
        max: i64,
    },
    /// A string.
    String,
    /// Bytes.
    Bytes,
    /// An array.
    Array,
    /// An object: a record or a map.
    Object,
    /// A string equal to one of these texts, which come from Rust.
    OneOf(&'static [&'static str]),
    /// Any value.
    Any,
}

impl Expected {
    /// What decoding `T` expects at the top level, as a message names it: the phrase for a
    /// required argument a call left out. An `Option` expects what it wraps.
    #[must_use]
    pub fn of<T: Native>() -> Self {
        let mut types = TypeSet::new();
        let described = T::describe(&mut types);
        Self::of_type(&described, &types)
    }

    fn of_type(described: &Type, types: &TypeSet) -> Self {
        match described {
            Type::Null => Self::Null,
            Type::Boolean => Self::Boolean,
            Type::Number => Self::Number,
            Type::Integer { min, max } => Self::Integer {
                min: *min,
                max: *max,
            },
            Type::String => Self::String,
            Type::Bytes => Self::Bytes,
            Type::Array { .. } => Self::Array,
            Type::Optional { of } => Self::of_type(of, types),
            Type::Map { .. } => Self::Object,
            Type::Ref { name } => types
                .definitions()
                .iter()
                .find(|definition| definition.name == *name)
                .map_or(Self::Any, |definition| match definition.kind {
                    DefinitionKind::Record { .. } => Self::Object,
                    DefinitionKind::Enum { values } => Self::OneOf(values),
                }),
            Type::Any => Self::Any,
        }
    }
}

impl fmt::Display for Expected {
    /// Writes the expectation with its article ("a string", "an integer from 0 to 255",
    /// `one of "utf8", "latin1"`).
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => formatter.write_str("null"),
            Self::Boolean => formatter.write_str("a boolean"),
            Self::Number => formatter.write_str("a number"),
            Self::Integer { min, max } => write!(formatter, "an integer from {min} to {max}"),
            Self::String => formatter.write_str("a string"),
            Self::Bytes => formatter.write_str("bytes"),
            Self::Array => formatter.write_str("an array"),
            Self::Object => formatter.write_str("an object"),
            Self::OneOf([]) => formatter.write_str("one of no texts"),
            Self::OneOf(texts) => {
                formatter.write_str("one of ")?;
                for (position, text) in texts.iter().enumerate() {
                    if position > 0 {
                        formatter.write_str(", ")?;
                    }
                    write!(formatter, "{text:?}")?;
                }
                Ok(())
            }
            Self::Any => formatter.write_str("any value"),
        }
    }
}

/// What a decoder found instead, without the value itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// A value of this kind.
    Kind(ValueKind),
    /// A number with a fractional part where an integer was expected.
    Fraction,
    /// An integral number outside the expected integer range.
    OutOfRange,
}

impl fmt::Display for Found {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Kind(kind) => kind.fmt(formatter),
            Self::Fraction => formatter.write_str("a number with a fraction"),
            Self::OutOfRange => formatter.write_str("a number outside that range"),
        }
    }
}

/// Why a value did not decode, without the value itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeProblem {
    /// The value is not what the type expects.
    Mismatch {
        /// What the type expects.
        expected: Expected,
        /// What was there instead.
        found: Found,
    },
    /// A record's object lacks the required member `key`.
    MissingField {
        /// The member's declared key.
        key: &'static str,
    },
    /// A record's object has `count` members that are none of its fields.
    UnknownMembers {
        /// The record's definition name.
        record: &'static str,
        /// How many members are left over; at least 1.
        count: usize,
    },
}

impl fmt::Display for DecodeProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mismatch { expected, found } => {
                write!(formatter, "expected {expected}, found {found}")
            }
            Self::MissingField { key } => write!(formatter, "missing {key}"),
            Self::UnknownMembers { record, count: 1 } => {
                write!(formatter, "has 1 member that is not a field of {record}")
            }
            Self::UnknownMembers { record, count } => {
                write!(
                    formatter,
                    "has {count} members that are not fields of {record}"
                )
            }
        }
    }
}

/// A value JavaScript sent does not fit the declared type: where, and why. Its message
/// never shows the value or an object key JavaScript sent.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{path}: {problem}")]
pub struct DecodeError {
    path: Path,
    problem: DecodeProblem,
}

impl DecodeError {
    /// The error for `problem` at `path`.
    #[must_use]
    pub fn new(path: &Path, problem: DecodeProblem) -> Self {
        Self {
            path: path.clone(),
            problem,
        }
    }

    /// The error for a value of the wrong kind at `path`.
    #[must_use]
    pub fn mismatch(path: &Path, expected: Expected, found: &Value) -> Self {
        Self::new(
            path,
            DecodeProblem::Mismatch {
                expected,
                found: Found::Kind(found.kind()),
            },
        )
    }

    /// Where the problem is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What the problem is.
    #[must_use]
    pub fn problem(&self) -> &DecodeProblem {
        &self.problem
    }
}

/// Why a module's value has no JavaScript form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EncodeProblem {
    /// A number is NaN or infinite.
    #[error("the number is NaN or infinite")]
    NotFinite,
    /// An integer is outside ±[`MAX_SAFE_INTEGER`], where JavaScript numbers lose precision.
    #[error("the integer is outside -{MAX_SAFE_INTEGER} to {MAX_SAFE_INTEGER}")]
    UnsafeInteger,
    /// A map key or record key is over [`MAX_KEY_BYTES`] bytes.
    #[error("the key is {bytes} bytes; the limit is {MAX_KEY_BYTES}")]
    KeyTooLong {
        /// The key's length in bytes.
        bytes: usize,
    },
    /// A record wrote two members with the same declared key.
    #[error("the record has two fields keyed {key:?}")]
    DuplicateField {
        /// The repeated key, declared in Rust.
        key: &'static str,
    },
}

/// A module's value has no JavaScript form: where, and why. Its message never shows the
/// value or a map key.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{}: {problem}", self.path())]
pub struct EncodeError {
    /// The path from the innermost step outwards: each container adds its step as the error
    /// leaves it, which costs a push rather than an insert at the front.
    outward: Vec<Element>,
    problem: EncodeProblem,
}

impl EncodeError {
    /// The error for `problem` at the value being encoded.
    #[must_use]
    pub fn new(problem: EncodeProblem) -> Self {
        Self {
            outward: Vec::new(),
            problem,
        }
    }

    /// Where the problem is, from the outermost value encoded.
    #[must_use]
    pub fn path(&self) -> Path {
        Path {
            elements: self.outward.iter().rev().copied().collect(),
        }
    }

    /// What the problem is.
    #[must_use]
    pub fn problem(&self) -> EncodeProblem {
        self.problem
    }

    /// The same error, seen from the container that holds the value at `element`.
    fn within(mut self, element: Element) -> Self {
        self.outward.push(element);
        self
    }
}

/// Reads an object as a record: one [`field`](Self::field) per declared member, then
/// [`finish`](Self::finish), which refuses any member left over.
///
/// Each field is taken out of the object in O(1) amortised time, so decoding a record is
/// linear in its fields and members.
#[derive(Debug)]
pub struct RecordDecoder<'path> {
    members: Map,
    record: &'static str,
    path: &'path mut Path,
}

impl<'path> RecordDecoder<'path> {
    /// Starts reading `value` as the record whose definition is named `record`.
    ///
    /// # Errors
    ///
    /// A mismatch expecting an object if `value` is not one.
    pub fn new(
        value: Value,
        record: &'static str,
        path: &'path mut Path,
    ) -> Result<Self, DecodeError> {
        match value {
            Value::Object(members) => Ok(Self {
                members,
                record,
                path,
            }),
            other => Err(DecodeError::mismatch(path, Expected::Object, &other)),
        }
    }

    /// Takes the member `key` and decodes it. An absent member is [`Native::absent`] when
    /// that is `Some`.
    ///
    /// # Errors
    ///
    /// [`DecodeProblem::MissingField`] if the member is absent and required, and the
    /// member's own [`DecodeError`] if it does not fit.
    pub fn field<T: Native>(&mut self, key: &'static str) -> Result<T, DecodeError> {
        match self.members.take(key) {
            Some(value) => self
                .path
                .within(Element::Field(key), |path| T::from_value(value, path)),
            None => T::absent()
                .ok_or_else(|| DecodeError::new(self.path, DecodeProblem::MissingField { key })),
        }
    }

    /// Ends the record.
    ///
    /// # Errors
    ///
    /// [`DecodeProblem::UnknownMembers`] with their count if any member was not taken as a
    /// field.
    pub fn finish(self) -> Result<(), DecodeError> {
        match self.members.len() {
            0 => Ok(()),
            count => Err(DecodeError::new(
                self.path,
                DecodeProblem::UnknownMembers {
                    record: self.record,
                    count,
                },
            )),
        }
    }
}

/// Writes a record as an object, one [`field`](Self::field) per declared member, in
/// declaration order.
#[derive(Debug, Default)]
pub struct RecordEncoder {
    members: Map,
}

impl RecordEncoder {
    /// An encoder with room for `fields` members.
    #[must_use]
    pub fn new(fields: usize) -> Self {
        Self {
            members: Map::with_capacity(fields),
        }
    }

    /// Encodes `value` as the member `key`, after every member written so far.
    ///
    /// # Errors
    ///
    /// The member's own [`EncodeError`]; [`EncodeProblem::KeyTooLong`] if `key` is over
    /// [`MAX_KEY_BYTES`] bytes; [`EncodeProblem::DuplicateField`] if `key` was written
    /// already.
    pub fn field<T: Native>(&mut self, key: &'static str, value: T) -> Result<(), EncodeError> {
        let value = value
            .into_value()
            .map_err(|error| error.within(Element::Field(key)))?;
        self.members
            .insert(key.to_owned(), value)
            .map_err(|error| match error {
                MapError::KeyTooLong { bytes } => {
                    EncodeError::new(EncodeProblem::KeyTooLong { bytes })
                        .within(Element::Field(key))
                }
                MapError::DuplicateKey { .. } => {
                    EncodeError::new(EncodeProblem::DuplicateField { key })
                }
            })
    }

    /// The object, with its members in the order they were written.
    #[must_use]
    pub fn finish(self) -> Value {
        Value::Object(self.members)
    }
}

/// The one of `texts` that `value` is, for a string enum; the texts come from Rust.
///
/// # Errors
///
/// A mismatch expecting [`Expected::OneOf`] `texts` if `value` is not a string or is a
/// string equal to none of them.
pub fn decode_enum_text(
    value: &Value,
    texts: &'static [&'static str],
    path: &Path,
) -> Result<&'static str, DecodeError> {
    if let Value::String(text) = value
        && let Some(found) = texts.iter().find(|candidate| **candidate == text.as_str())
    {
        return Ok(found);
    }
    Err(DecodeError::mismatch(path, Expected::OneOf(texts), value))
}

impl Native for () {
    fn describe(_: &mut TypeSet) -> Type {
        Type::Null
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match value {
            Value::Null => Ok(()),
            other => Err(DecodeError::mismatch(path, Expected::Null, &other)),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::Null)
    }
}

impl Native for bool {
    fn describe(_: &mut TypeSet) -> Type {
        Type::Boolean
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match value {
            Value::Bool(flag) => Ok(flag),
            other => Err(DecodeError::mismatch(path, Expected::Boolean, &other)),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::Bool(self))
    }
}

impl Native for Finite {
    fn describe(_: &mut TypeSet) -> Type {
        Type::Number
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match value {
            Value::Number(number) => Ok(number),
            other => Err(DecodeError::mismatch(path, Expected::Number, &other)),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::Number(self))
    }
}

impl Native for f64 {
    fn describe(types: &mut TypeSet) -> Type {
        Finite::describe(types)
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        Finite::from_value(value, path).map(Finite::get)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Finite::new(self)
            .map(Value::Number)
            .map_err(|_| EncodeError::new(EncodeProblem::NotFinite))
    }
}

/// `bound` (an integer type's `MIN` or `MAX`) clamped to ±[`MAX_SAFE_INTEGER`].
fn safe_bound(bound: impl TryInto<i64>) -> i64 {
    // Only a `MAX` above `i64::MAX` (of `u64` or a 64-bit `usize`) fails to convert, and it
    // is above the safe range as well.
    bound.try_into().map_or(MAX_SAFE_INTEGER, |bound: i64| {
        bound.clamp(-MAX_SAFE_INTEGER, MAX_SAFE_INTEGER)
    })
}

/// Reads an integral number within `min..=max`, the range of `Integer` clamped to the safe
/// range. `-0` reads as 0.
fn decode_integer<Integer: TryFrom<i64>>(
    value: &Value,
    path: &Path,
    min: i64,
    max: i64,
) -> Result<Integer, DecodeError> {
    let expected = Expected::Integer { min, max };
    let refuse = |found| DecodeError::new(path, DecodeProblem::Mismatch { expected, found });
    let Value::Number(number) = value else {
        return Err(refuse(Found::Kind(value.kind())));
    };
    let number = number.get();
    if number.fract() != 0.0 {
        return Err(refuse(Found::Fraction));
    }
    #[expect(clippy::cast_precision_loss, reason = "2^53 − 1 is exact in an f64")]
    let safe = MAX_SAFE_INTEGER as f64;
    if number.abs() > safe {
        return Err(refuse(Found::OutOfRange));
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the number is integral and within ±(2^53 − 1), so it converts exactly"
    )]
    let whole = number as i64;
    Integer::try_from(whole).map_err(|_| refuse(Found::OutOfRange))
}

/// Writes an integer, if it is within ±[`MAX_SAFE_INTEGER`].
fn encode_integer(number: impl TryInto<i64>) -> Result<Value, EncodeError> {
    // An integer that does not convert to `i64` is beyond ±2^63, outside the safe range.
    number
        .try_into()
        .ok()
        .and_then(Finite::from_safe_integer)
        .map(Value::Number)
        .ok_or(EncodeError::new(EncodeProblem::UnsafeInteger))
}

macro_rules! native_integer {
    ($($integer:ty),* $(,)?) => {$(
        impl Native for $integer {
            fn describe(_: &mut TypeSet) -> Type {
                Type::Integer {
                    min: safe_bound(<$integer>::MIN),
                    max: safe_bound(<$integer>::MAX),
                }
            }

            fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
                decode_integer(
                    &value,
                    path,
                    safe_bound(<$integer>::MIN),
                    safe_bound(<$integer>::MAX),
                )
            }

            fn into_value(self) -> Result<Value, EncodeError> {
                encode_integer(self)
            }
        }
    )*};
}

native_integer!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize);

impl Native for String {
    fn describe(_: &mut TypeSet) -> Type {
        Type::String
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match value {
            Value::String(text) => Ok(text),
            other => Err(DecodeError::mismatch(path, Expected::String, &other)),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::String(self))
    }
}

impl Native for Bytes {
    fn describe(_: &mut TypeSet) -> Type {
        Type::Bytes
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match value {
            Value::Bytes(bytes) => Ok(Self(bytes)),
            other => Err(DecodeError::mismatch(path, Expected::Bytes, &other)),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(Value::Bytes(self.0))
    }
}

impl<T: Native> Native for Vec<T> {
    fn describe(types: &mut TypeSet) -> Type {
        Type::Array {
            items: Box::new(T::describe(types)),
        }
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        let Value::Array(items) = value else {
            return Err(DecodeError::mismatch(path, Expected::Array, &value));
        };
        let mut decoded = Self::with_capacity(items.len());
        for (index, item) in items.into_iter().enumerate() {
            decoded.push(path.within(Element::Index(index), |path| T::from_value(item, path))?);
        }
        Ok(decoded)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        let mut items = Vec::with_capacity(self.len());
        for (index, item) in self.into_iter().enumerate() {
            items.push(
                item.into_value()
                    .map_err(|error| error.within(Element::Index(index)))?,
            );
        }
        Ok(Value::Array(items))
    }
}

impl<T: Native> Native for Option<T> {
    fn describe(types: &mut TypeSet) -> Type {
        Type::Optional {
            of: Box::new(T::describe(types)),
        }
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        match value {
            Value::Null => Ok(None),
            other => T::from_value(other, path).map(Some),
        }
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        self.map_or(Ok(Value::Null), Native::into_value)
    }

    fn absent() -> Option<Self> {
        Some(None)
    }
}

impl<T: Native> Native for Box<T> {
    fn describe(types: &mut TypeSet) -> Type {
        T::describe(types)
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        T::from_value(value, path).map(Box::new)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        (*self).into_value()
    }

    fn absent() -> Option<Self> {
        T::absent().map(Box::new)
    }
}

impl<T: Native> Native for BTreeMap<String, T> {
    fn describe(types: &mut TypeSet) -> Type {
        Type::Map {
            values: Box::new(T::describe(types)),
        }
    }

    fn from_value(value: Value, path: &mut Path) -> Result<Self, DecodeError> {
        let Value::Object(members) = value else {
            return Err(DecodeError::mismatch(path, Expected::Object, &value));
        };
        let mut decoded = Self::new();
        for (position, (key, member)) in members.into_iter().enumerate() {
            let member = path.within(Element::Member(position), |path| {
                T::from_value(member, path)
            })?;
            decoded.insert(key, member);
        }
        Ok(decoded)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        let mut members = Map::with_capacity(self.len());
        for (position, (key, member)) in self.into_iter().enumerate() {
            let at = Element::Member(position);
            let member = member.into_value().map_err(|error| error.within(at))?;
            members.insert(key, member).map_err(|error| match error {
                MapError::KeyTooLong { bytes } => {
                    EncodeError::new(EncodeProblem::KeyTooLong { bytes }).within(at)
                }
                MapError::DuplicateKey { .. } => {
                    unreachable!("a BTreeMap's keys are distinct")
                }
            })?;
        }
        Ok(Value::Object(members))
    }
}

impl Native for Value {
    fn describe(_: &mut TypeSet) -> Type {
        Type::Any
    }

    fn from_value(value: Value, _: &mut Path) -> Result<Self, DecodeError> {
        Ok(value)
    }

    fn into_value(self) -> Result<Value, EncodeError> {
        Ok(self)
    }
}

#[cfg(test)]
mod tests;
