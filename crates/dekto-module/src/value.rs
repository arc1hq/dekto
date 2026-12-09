//! The values a native module receives and returns.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;

use thiserror::Error;

use crate::limits::{MAX_KEY_BYTES, MAX_SAFE_INTEGER};

/// A value passed between JavaScript and a native module.
///
/// Nothing in this type bounds its size or nesting; a value that crosses to or from
/// JavaScript is held to a [`Budget`](crate::Budget) with [`Value::check`]. Dropping,
/// cloning, comparing and formatting a value recurse to its full depth, so only
/// [`Value::check`] is safe on a value nested arbitrarily deep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// JavaScript `null`.
    Null,
    /// A boolean.
    Bool(bool),
    /// A number that is never NaN or infinite.
    Number(Finite),
    /// A string of valid UTF-8.
    String(String),
    /// Raw bytes (an `ArrayBuffer` or `Uint8Array` in JavaScript).
    Bytes(Vec<u8>),
    /// An array, in order.
    Array(Vec<Value>),
    /// An object whose members keep their insertion order and have distinct keys.
    Object(Map),
}

impl Value {
    /// Which variant this value is, for error messages that must not echo the value.
    #[must_use]
    pub const fn kind(&self) -> ValueKind {
        match self {
            Self::Null => ValueKind::Null,
            Self::Bool(_) => ValueKind::Bool,
            Self::Number(_) => ValueKind::Number,
            Self::String(_) => ValueKind::String,
            Self::Bytes(_) => ValueKind::Bytes,
            Self::Array(_) => ValueKind::Array,
            Self::Object(_) => ValueKind::Object,
        }
    }
}

/// The variant of a [`Value`], without its contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueKind {
    /// [`Value::Null`].
    Null,
    /// [`Value::Bool`].
    Bool,
    /// [`Value::Number`].
    Number,
    /// [`Value::String`].
    String,
    /// [`Value::Bytes`].
    Bytes,
    /// [`Value::Array`].
    Array,
    /// [`Value::Object`].
    Object,
}

impl fmt::Display for ValueKind {
    /// Writes the kind with its article ("a string", "null"), for argument errors.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Null => "null",
            Self::Bool => "a boolean",
            Self::Number => "a number",
            Self::String => "a string",
            Self::Bytes => "bytes",
            Self::Array => "an array",
            Self::Object => "an object",
        })
    }
}

/// An `f64` that is never NaN or infinite.
///
/// `-0.0` is kept as it is, sign included, because JavaScript distinguishes it
/// (`Object.is(-0, 0)` is false) and a module may return it on purpose. Equality is IEEE
/// equality, so `-0.0` equals `0.0`; compare [`f64::to_bits`] of [`Finite::get`] to tell
/// them apart.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Finite(f64);

// NaN is the only f64 that is not equal to itself, and `Finite` never holds it.
impl Eq for Finite {}

impl Finite {
    /// Wraps `number` if it is neither NaN nor infinite.
    ///
    /// # Errors
    ///
    /// [`NonFiniteNumber`] if `number` is NaN, `inf` or `-inf`.
    pub const fn new(number: f64) -> Result<Self, NonFiniteNumber> {
        if number.is_finite() {
            Ok(Self(number))
        } else {
            Err(NonFiniteNumber)
        }
    }

    /// The number, which is finite.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl Finite {
    /// `number` as a number, if it is within ±[`MAX_SAFE_INTEGER`], where an `f64` holds
    /// every integer exactly; `None` outside it.
    #[must_use]
    pub fn from_safe_integer(number: i64) -> Option<Self> {
        if number.unsigned_abs() > MAX_SAFE_INTEGER.unsigned_abs() {
            return None;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "an integer within ±(2^53 − 1) is exact in an f64"
        )]
        let exact = number as f64;
        Some(Self(exact))
    }
}

impl TryFrom<f64> for Finite {
    type Error = NonFiniteNumber;

    /// Same as [`Finite::new`].
    fn try_from(number: f64) -> Result<Self, Self::Error> {
        Self::new(number)
    }
}

impl From<i32> for Finite {
    /// Every `i32` is exactly representable and finite.
    fn from(number: i32) -> Self {
        Self(f64::from(number))
    }
}

impl From<u32> for Finite {
    /// Every `u32` is exactly representable and finite.
    fn from(number: u32) -> Self {
        Self(f64::from(number))
    }
}

/// A number was NaN or infinite, which [`Value`] cannot hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("number is NaN or infinite")]
pub struct NonFiniteNumber;

/// An object's members: insertion-ordered, with distinct keys of at most
/// [`MAX_KEY_BYTES`] bytes each.
///
/// Inserting, finding and taking a member are O(1) amortised: a hash index beside the
/// ordered members finds a key without scanning. The index keeps its own copy of each key,
/// so a map's keys take twice their bytes in memory. A taken member leaves an empty slot
/// behind until the map is dropped, so iterating costs every member ever inserted.
#[derive(Clone, Default)]
pub struct Map {
    /// The members in insertion order. [`Map::take`] empties a slot instead of removing
    /// it, so the slots after it keep their indices.
    slots: Vec<Option<(String, Value)>>,
    /// Each member's key and the index of its slot; holds exactly the keys of the filled
    /// slots, so its length is the map's.
    positions: HashMap<String, usize>,
}

impl Map {
    /// An empty map.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty map with room for `capacity` members without reallocating. Charge the
    /// members to a [`Budget`](crate::Budget) first when `capacity` comes from untrusted
    /// input.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            positions: HashMap::with_capacity(capacity),
        }
    }

    /// Appends a member after every existing one.
    ///
    /// # Errors
    ///
    /// [`MapError::KeyTooLong`] if `key` is over [`MAX_KEY_BYTES`] bytes, and
    /// [`MapError::DuplicateKey`] if the map already has `key`. Either way the map is
    /// unchanged.
    pub fn insert(&mut self, key: String, value: Value) -> Result<(), MapError> {
        if key.len() > MAX_KEY_BYTES {
            return Err(MapError::KeyTooLong { bytes: key.len() });
        }
        match self.positions.entry(key) {
            Entry::Occupied(occupied) => Err(MapError::DuplicateKey {
                key: occupied.key().clone(),
            }),
            Entry::Vacant(vacant) => {
                let key = vacant.key().clone();
                vacant.insert(self.slots.len());
                self.slots.push(Some((key, value)));
                Ok(())
            }
        }
    }

    /// The value under `key`, found in O(1).
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        let position = *self.positions.get(key)?;
        Some(&self.member(position).1)
    }

    /// Removes the member under `key` and returns its value, in O(1) amortised; `None` if
    /// the map has no such member. The other members keep their order, and
    /// [`len`](Self::len) no longer counts the one taken.
    pub fn take(&mut self, key: &str) -> Option<Value> {
        let position = self.positions.remove(key)?;
        #[expect(
            clippy::indexing_slicing,
            reason = "positions holds only indices of slots, and slots never shrink"
        )]
        let slot = &mut self.slots[position];
        let Some((_, value)) = slot.take() else {
            unreachable!("positions holds only the indices of filled slots");
        };
        Some(value)
    }

    /// How many members the map has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    /// Whether the map has no members.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// The members in insertion order.
    #[must_use]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Value)> {
        Members {
            slots: self.slots.iter(),
            remaining: self.len(),
        }
    }

    /// The member in the filled slot at `position`.
    #[expect(
        clippy::indexing_slicing,
        reason = "callers pass an index from positions, which holds only indices of slots, \
                  and slots never shrink"
    )]
    fn member(&self, position: usize) -> &(String, Value) {
        debug_assert!(position < self.slots.len());
        let Some(member) = &self.slots[position] else {
            unreachable!("positions holds only the indices of filled slots");
        };
        member
    }
}

/// The members of a [`Map`] in insertion order, skipping the slots [`Map::take`] emptied.
struct Members<'map> {
    slots: std::slice::Iter<'map, Option<(String, Value)>>,
    /// How many filled slots are left in `slots`.
    remaining: usize,
}

impl<'map> Iterator for Members<'map> {
    type Item = (&'map str, &'map Value);

    fn next(&mut self) -> Option<Self::Item> {
        let (key, value) = self.slots.by_ref().flatten().next()?;
        debug_assert!(self.remaining > 0);
        self.remaining -= 1;
        Some((key.as_str(), value))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for Members<'_> {}

impl IntoIterator for Map {
    type Item = (String, Value);
    type IntoIter = std::iter::Flatten<std::vec::IntoIter<Option<(String, Value)>>>;

    /// The members in insertion order.
    fn into_iter(self) -> Self::IntoIter {
        self.slots.into_iter().flatten()
    }
}

impl PartialEq for Map {
    /// Two maps are equal when they hold equal members in the same order.
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl Eq for Map {}

impl fmt::Debug for Map {
    /// Writes the members in insertion order, without the index.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

/// Why [`Map::insert`] refused a member.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MapError {
    /// The key is over [`MAX_KEY_BYTES`] bytes.
    #[error("object key is {bytes} bytes; the limit is {MAX_KEY_BYTES}")]
    KeyTooLong {
        /// The key's length in bytes.
        bytes: usize,
    },
    /// The map already has a member with this key.
    #[error("duplicate object key {key:?}")]
    DuplicateKey {
        /// The repeated key, at most [`MAX_KEY_BYTES`] bytes.
        key: String,
    },
}
