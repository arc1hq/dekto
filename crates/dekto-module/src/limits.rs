//! The limits native modules and their callers are held to.
//!
//! Each value is a literal expression with no reference to another constant, so a
//! TypeScript mirror can be pinned to it (docs/decisions/LIMIT-PINS.md).

/// Most modules one runner registers; [`check_registry`](crate::check_registry) refuses one more.
pub const MAX_MODULES: usize = 64;

/// Most functions one module lists; [`check_registry`](crate::check_registry) refuses a
/// module that lists more.
pub const MAX_FUNCTIONS: usize = 64;

/// Longest module, function or event name in bytes; [`validate_name`](crate::validate_name)
/// refuses a longer one.
pub const MAX_NAME_BYTES: usize = 64;

/// Most string, byte and key bytes one call's arguments hold together; a
/// [`Budget::call`](crate::Budget::call) refuses one more.
pub const MAX_CALL_BYTES: usize = 1024 * 1024;

/// Deepest nesting of arrays and objects in one value: a scalar is depth 0 and `[]` is
/// depth 1. Every [`Budget`](crate::Budget) refuses one level more.
pub const MAX_VALUE_DEPTH: usize = 32;

/// Most array elements plus object members in one call, result or event (a call's
/// positional arguments count as entries); every [`Budget`](crate::Budget) refuses one more.
pub const MAX_VALUE_ENTRIES: usize = 65_536;

/// Longest object key in bytes; [`Map::insert`](crate::Map::insert) and
/// [`Budget::charge_key`](crate::Budget::charge_key) refuse a longer one.
pub const MAX_KEY_BYTES: usize = 256;

/// Most string, byte and key bytes one call's result holds; a
/// [`Budget::result`](crate::Budget::result) refuses one more.
pub const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;

/// Most calls waiting for one module's worker; one more is rejected as busy.
pub const MAX_QUEUED_CALLS: usize = 32;

/// Most calls in flight for one session; one more is rejected as busy.
pub const MAX_PENDING_CALLS: usize = 256;

/// Most string, byte and key bytes one event's value holds; a
/// [`Budget::event`](crate::Budget::event) refuses one more.
pub const MAX_EVENT_BYTES: usize = 1024 * 1024;

/// Most events emitted but not yet delivered to one session; emitting one more fails.
pub const MAX_QUEUED_EVENTS: usize = 256;

/// Most bytes of the events waiting for one session together, each event costing
/// [`Event::bytes`](crate::Event::bytes) (its value's string, byte and key bytes plus its
/// name's bytes); emitting an event that would exceed it fails.
pub const MAX_QUEUED_EVENT_BYTES: usize = 8 * 1024 * 1024;

/// Longest [`ModuleError`](crate::ModuleError) message in bytes; a longer one is cut on a
/// character boundary at or below it.
pub const MAX_ERROR_MESSAGE_BYTES: usize = 4096;

/// Longest [`ModuleError`](crate::ModuleError) code in bytes; a longer one is replaced by
/// [`INVALID_ERROR_CODE`](crate::INVALID_ERROR_CODE).
pub const MAX_ERROR_CODE_BYTES: usize = 64;
