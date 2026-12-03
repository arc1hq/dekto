//! The size and nesting caps a value crossing between JavaScript and a module is held to.

use std::fmt;

use thiserror::Error;

use crate::limits::{
    MAX_CALL_BYTES, MAX_EVENT_BYTES, MAX_KEY_BYTES, MAX_RESULT_BYTES, MAX_VALUE_DEPTH,
    MAX_VALUE_ENTRIES,
};
use crate::value::Value;

/// Which value a [`Budget`] measures; it sets the byte cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BudgetKind {
    /// One call's arguments, capped at [`MAX_CALL_BYTES`].
    Call,
    /// One call's result, capped at [`MAX_RESULT_BYTES`].
    Result,
    /// One event's value, capped at [`MAX_EVENT_BYTES`].
    Event,
}

impl BudgetKind {
    /// The most string, byte and key bytes a value of this kind may hold.
    #[must_use]
    pub const fn byte_limit(self) -> usize {
        match self {
            Self::Call => MAX_CALL_BYTES,
            Self::Result => MAX_RESULT_BYTES,
            Self::Event => MAX_EVENT_BYTES,
        }
    }
}

impl fmt::Display for BudgetKind {
    /// Writes "call", "result" or "event".
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Call => "call",
            Self::Result => "result",
            Self::Event => "event",
        })
    }
}

/// What one call, result or event may still spend.
///
/// A decoder charges each part before it allocates it, so an input over a cap is refused
/// without building it; [`Value::check`] walks a value built by Rust code through the same
/// charges. Every charge compares against what is left instead of adding, so a huge
/// length from untrusted input cannot overflow.
///
/// Counting rules, the same for every kind:
/// - A string or byte array costs its length in bytes (UTF-8 bytes for a string). An
///   object key costs its length too, and on its own is capped at [`MAX_KEY_BYTES`].
///   Null, booleans and numbers cost no bytes.
/// - Each array element and each object member is one entry, capped at
///   [`MAX_VALUE_ENTRIES`] across the whole budget. A call's positional arguments are
///   entries as well, but the argument list is not a level of nesting.
/// - Entering an array or object is one level of depth: a scalar is depth 0, `[]` is
///   depth 1, and depth is capped at [`MAX_VALUE_DEPTH`].
///
/// After a charge fails the budget is spent; discard it.
#[derive(Debug, Clone)]
pub struct Budget {
    kind: BudgetKind,
    bytes: usize,
    entries: usize,
    depth: usize,
}

impl Budget {
    /// A fresh budget for one call's arguments.
    #[must_use]
    pub const fn call() -> Self {
        Self::new(BudgetKind::Call)
    }

    /// A fresh budget for one call's result.
    #[must_use]
    pub const fn result() -> Self {
        Self::new(BudgetKind::Result)
    }

    /// A fresh budget for one event's value.
    #[must_use]
    pub const fn event() -> Self {
        Self::new(BudgetKind::Event)
    }

    /// A fresh budget of `kind`.
    #[must_use]
    pub const fn new(kind: BudgetKind) -> Self {
        Self {
            kind,
            bytes: 0,
            entries: 0,
            depth: 0,
        }
    }

    /// Which value this budget measures.
    #[must_use]
    pub const fn kind(&self) -> BudgetKind {
        self.kind
    }

    /// The bytes charged so far, at most the kind's [`byte_limit`](BudgetKind::byte_limit).
    #[must_use]
    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    /// The entries charged so far, at most [`MAX_VALUE_ENTRIES`].
    #[must_use]
    pub const fn entries(&self) -> usize {
        self.entries
    }

    /// The current depth, at most [`MAX_VALUE_DEPTH`].
    #[must_use]
    pub const fn depth(&self) -> usize {
        self.depth
    }

    /// Charges `bytes` string or byte-array bytes.
    ///
    /// # Errors
    ///
    /// [`LimitError::TooManyBytes`] if the budget's total would pass its kind's byte limit;
    /// nothing is charged then.
    pub fn charge_bytes(&mut self, bytes: usize) -> Result<(), LimitError> {
        let limit = self.kind.byte_limit();
        // `self.bytes` never passes `limit`: it grows only by at most what is left.
        if bytes > limit - self.bytes {
            return Err(LimitError::TooManyBytes {
                kind: self.kind,
                limit,
            });
        }
        self.bytes += bytes;
        Ok(())
    }

    /// Checks one object key of `bytes` bytes against [`MAX_KEY_BYTES`] and charges it.
    ///
    /// # Errors
    ///
    /// [`LimitError::KeyTooLong`] if `bytes` is over [`MAX_KEY_BYTES`], otherwise what
    /// [`charge_bytes`](Self::charge_bytes) returns.
    pub fn charge_key(&mut self, bytes: usize) -> Result<(), LimitError> {
        if bytes > MAX_KEY_BYTES {
            return Err(LimitError::KeyTooLong {
                bytes,
                limit: MAX_KEY_BYTES,
            });
        }
        self.charge_bytes(bytes)
    }

    /// Charges `count` array elements, object members or arguments at once, so a decoder
    /// can refuse a long array before it allocates it.
    ///
    /// # Errors
    ///
    /// [`LimitError::TooManyEntries`] if the total would pass [`MAX_VALUE_ENTRIES`];
    /// nothing is charged then.
    pub fn charge_entries(&mut self, count: usize) -> Result<(), LimitError> {
        // `self.entries` never passes the limit: it grows only by at most what is left.
        if count > MAX_VALUE_ENTRIES - self.entries {
            return Err(LimitError::TooManyEntries {
                limit: MAX_VALUE_ENTRIES,
            });
        }
        self.entries += count;
        Ok(())
    }

    /// Enters one array or object.
    ///
    /// # Errors
    ///
    /// [`LimitError::TooDeep`] if the budget is already at [`MAX_VALUE_DEPTH`]; the depth
    /// is unchanged then.
    pub fn enter(&mut self) -> Result<(), LimitError> {
        if self.depth == MAX_VALUE_DEPTH {
            return Err(LimitError::TooDeep {
                limit: MAX_VALUE_DEPTH,
            });
        }
        self.depth += 1;
        Ok(())
    }

    /// Leaves the array or object the matching [`enter`](Self::enter) entered.
    pub fn leave(&mut self) {
        debug_assert!(self.depth > 0, "Budget::leave without a matching enter");
        self.depth = self.depth.saturating_sub(1);
    }
}

/// Which cap a value broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LimitError {
    /// Arrays and objects nest deeper than [`MAX_VALUE_DEPTH`].
    #[error("value nests more than {limit} arrays and objects")]
    TooDeep {
        /// [`MAX_VALUE_DEPTH`].
        limit: usize,
    },
    /// More than [`MAX_VALUE_ENTRIES`] array elements, object members and arguments.
    #[error("value holds more than {limit} array elements and object members")]
    TooManyEntries {
        /// [`MAX_VALUE_ENTRIES`].
        limit: usize,
    },
    /// More string, byte and key bytes than the budget's kind allows.
    #[error("{kind} holds more than {limit} string, byte and key bytes")]
    TooManyBytes {
        /// The budget that refused.
        kind: BudgetKind,
        /// That kind's [`byte_limit`](BudgetKind::byte_limit).
        limit: usize,
    },
    /// One object key is over [`MAX_KEY_BYTES`].
    #[error("object key is {bytes} bytes; the limit is {limit}")]
    KeyTooLong {
        /// The key's length in bytes.
        bytes: usize,
        /// [`MAX_KEY_BYTES`].
        limit: usize,
    },
}

impl Value {
    /// Charges this value to `budget` by the [`Budget`] counting rules, as a decoder would
    /// while building it. Use it on a value Rust code built, such as a module's result.
    ///
    /// It refuses a nesting level before descending into it, so a value nested arbitrarily
    /// deep costs at most [`MAX_VALUE_DEPTH`] + 1 stack frames here.
    ///
    /// # Errors
    ///
    /// The first [`LimitError`] a charge returns; the budget is spent then.
    pub fn check(&self, budget: &mut Budget) -> Result<(), LimitError> {
        match self {
            Self::Null | Self::Bool(_) | Self::Number(_) => Ok(()),
            Self::String(text) => budget.charge_bytes(text.len()),
            Self::Bytes(bytes) => budget.charge_bytes(bytes.len()),
            Self::Array(items) => {
                budget.enter()?;
                budget.charge_entries(items.len())?;
                for item in items {
                    item.check(budget)?;
                }
                budget.leave();
                Ok(())
            }
            Self::Object(members) => {
                budget.enter()?;
                budget.charge_entries(members.len())?;
                for (key, value) in members.iter() {
                    budget.charge_key(key.len())?;
                    value.check(budget)?;
                }
                budget.leave();
                Ok(())
            }
        }
    }
}
