//! What a native module is made of, with no JavaScript engine, GPUI or node-tree dependency.
//!
//! A native module is Rust code compiled into an app's own runner and called from
//! JavaScript. This crate holds the types both sides agree on: [`Value`] (with [`Finite`]
//! numbers and insertion-ordered [`Map`] objects), a call's [`Arguments`], the [`Module`]
//! trait and its [`ModuleError`], the [`Context`] a call gets and the [`Emitter`] in it
//! that sends events to JavaScript, the name rule ([`validate_name`], [`check_registry`]),
//! and the `MAX_*` limits that every value crossing between JavaScript and a module
//! is held to through a [`Budget`].
//!
//! For typed modules it also holds the [`Native`] trait, which reads a Rust type from a
//! [`Value`] and writes it back with a [`Path`] in every error, and the data model of what a
//! typed module declares ([`ModuleTypes`], [`Type`], [`Definition`], collected in a
//! [`TypeSet`]). Two macros write a [`Native`] type for the author: [`record!`] for a struct
//! that crosses as an object, and [`string_enum!`] for a unit enum that crosses as one of a
//! set of strings. A [`TypedModule`] declares its functions with typed Rust handlers and
//! its events as [`EventName`]s, and [`Typed`] makes it a [`Module`] that decodes every
//! argument before a handler runs; its emitter sends a declared event with
//! [`Emitter::send`].

mod arguments;
mod budget;
mod error;
mod event;
mod limits;
mod macros;
mod module;
mod names;
mod native;
#[cfg(test)]
mod test_values;
mod typed;
mod types;
mod value;

pub use arguments::Arguments;
pub use budget::{Budget, BudgetKind, LimitError};
pub use error::{INVALID_ERROR_CODE, ModuleError};
pub use event::{Context, EmitError, Emitter, Event, EventName, EventSink, PostError, SendError};
pub use limits::{
    MAX_CALL_BYTES, MAX_DEFINITIONS, MAX_ERROR_CODE_BYTES, MAX_ERROR_MESSAGE_BYTES,
    MAX_EVENT_BYTES, MAX_EVENTS, MAX_FUNCTIONS, MAX_KEY_BYTES, MAX_MODULES, MAX_NAME_BYTES,
    MAX_PARAMETERS, MAX_PENDING_CALLS, MAX_QUEUED_CALLS, MAX_QUEUED_EVENT_BYTES, MAX_QUEUED_EVENTS,
    MAX_RESULT_BYTES, MAX_SAFE_INTEGER, MAX_TYPE_NODES, MAX_VALUE_DEPTH, MAX_VALUE_ENTRIES,
};
pub use module::Module;
pub use names::{EnumTextError, NameError, RegistryError, check_registry, validate_name};
pub use native::{
    Bytes, DecodeError, DecodeProblem, EncodeError, EncodeProblem, Expected, Found, Native, Path,
    RecordDecoder, RecordEncoder, decode_enum_text,
};
pub use typed::{Events, Functions, Handler, Typed, TypedModule};
pub use types::{
    Definition, DefinitionKind, EventType, Field, FunctionType, ModuleTypes, Parameter, Type,
    TypeSet,
};
pub use value::{Finite, Map, MapError, NonFiniteNumber, Value, ValueKind};

#[cfg(test)]
mod tests;
