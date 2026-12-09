//! Tests of the crate's public API; none needs a private item, which is the surface the
//! engine and runner crates code against.

mod arguments;
mod budget;
mod error;
mod event;
mod names;
mod value;

use crate::Value;
use crate::test_values::{Recording, context, number, object};

/// `depth` arrays, each holding the next; `nested(0)` is `null` and `nested(1)` is `[null]`.
fn nested(depth: usize) -> Value {
    (0..depth).fold(Value::Null, |inner, _| Value::Array(vec![inner]))
}

/// A string of `bytes` ASCII bytes.
fn text(bytes: usize) -> Value {
    Value::String("x".repeat(bytes))
}
