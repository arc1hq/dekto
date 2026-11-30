//! A call's positional arguments and their typed accessors.

use crate::budget::{Budget, LimitError};
use crate::error::ModuleError;
use crate::value::{Map, Value, ValueKind};

/// The positional arguments of one call, in order.
///
/// Each typed accessor returns an `invalid_argument` [`ModuleError`] whose message names
/// the argument's index, the type it expected and the type it found (or how many
/// arguments there are), and never the argument's contents.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Arguments {
    values: Vec<Value>,
}

impl Arguments {
    /// Arguments holding `values`. This does not check them; see [`Arguments::check`].
    #[must_use]
    pub const fn new(values: Vec<Value>) -> Self {
        Self { values }
    }

    /// How many arguments there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether there are no arguments.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The argument at `index`, if there is one.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Value> {
        self.values.get(index)
    }

    /// The arguments as values, for a module that takes them apart itself.
    #[must_use]
    pub fn into_values(self) -> Vec<Value> {
        self.values
    }

    /// Charges the arguments to `budget` by the [`Budget`] counting rules: each argument is
    /// one entry, and the list is not a level of nesting.
    ///
    /// # Errors
    ///
    /// The first [`LimitError`] a charge returns; the budget is spent then.
    pub fn check(&self, budget: &mut Budget) -> Result<(), LimitError> {
        budget.charge_entries(self.values.len())?;
        self.values.iter().try_for_each(|value| value.check(budget))
    }

    /// The string at `index`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` if there is no argument at `index` or it is not a string.
    pub fn string(&self, index: usize) -> Result<&str, ModuleError> {
        match self.argument(index, ValueKind::String)? {
            Value::String(text) => Ok(text),
            other => Err(mismatch(index, ValueKind::String, other)),
        }
    }

    /// The number at `index`, which is finite.
    ///
    /// # Errors
    ///
    /// `invalid_argument` if there is no argument at `index` or it is not a number.
    pub fn number(&self, index: usize) -> Result<f64, ModuleError> {
        match self.argument(index, ValueKind::Number)? {
            Value::Number(number) => Ok(number.get()),
            other => Err(mismatch(index, ValueKind::Number, other)),
        }
    }

    /// The boolean at `index`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` if there is no argument at `index` or it is not a boolean.
    pub fn bool(&self, index: usize) -> Result<bool, ModuleError> {
        match self.argument(index, ValueKind::Bool)? {
            Value::Bool(flag) => Ok(*flag),
            other => Err(mismatch(index, ValueKind::Bool, other)),
        }
    }

    /// The bytes at `index`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` if there is no argument at `index` or it is not bytes.
    pub fn bytes(&self, index: usize) -> Result<&[u8], ModuleError> {
        match self.argument(index, ValueKind::Bytes)? {
            Value::Bytes(bytes) => Ok(bytes),
            other => Err(mismatch(index, ValueKind::Bytes, other)),
        }
    }

    /// The array at `index`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` if there is no argument at `index` or it is not an array.
    pub fn array(&self, index: usize) -> Result<&[Value], ModuleError> {
        match self.argument(index, ValueKind::Array)? {
            Value::Array(items) => Ok(items),
            other => Err(mismatch(index, ValueKind::Array, other)),
        }
    }

    /// The object at `index`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` if there is no argument at `index` or it is not an object.
    pub fn object(&self, index: usize) -> Result<&Map, ModuleError> {
        match self.argument(index, ValueKind::Object)? {
            Value::Object(members) => Ok(members),
            other => Err(mismatch(index, ValueKind::Object, other)),
        }
    }

    /// The argument at `index`, or the error for a call with too few arguments.
    fn argument(&self, index: usize, expected: ValueKind) -> Result<&Value, ModuleError> {
        self.values.get(index).ok_or_else(|| {
            let count = self.values.len();
            let noun = if count == 1 { "argument" } else { "arguments" };
            ModuleError::invalid_argument(format!(
                "argument {index}: expected {expected}, but the call has {count} {noun}"
            ))
        })
    }
}

/// The error for an argument of the wrong type.
fn mismatch(index: usize, expected: ValueKind, found: &Value) -> ModuleError {
    ModuleError::invalid_argument(format!(
        "argument {index}: expected {expected}, found {}",
        found.kind()
    ))
}
