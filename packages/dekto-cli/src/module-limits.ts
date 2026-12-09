// The limits of native modules that the CLI checks, equal to the `pub const`s of the same
// names in crates/dekto-module/src/limits.rs (pinned by
// packages/dekto/src/rust-constants.test.ts), so that a requirement `dekto build` signs
// names only what a runner can register, and so that the module types a runner prints
// (module-types.ts) are held to the bounds the runner's own types obey.

/** Most modules one runner registers, so most one update can need. */
export const MAX_MODULES = 64;

/** Longest module name in bytes. */
export const MAX_NAME_BYTES = 64;

/** Most functions one module lists. */
export const MAX_FUNCTIONS = 64;

/** Deepest nesting of arrays and objects in one value; bounds nested inline types too. */
export const MAX_VALUE_DEPTH = 32;

/** Most parameters one typed function declares. */
export const MAX_PARAMETERS = 8;

/** Most events one typed module declares. */
export const MAX_EVENTS = 64;

/**
 * Most type nodes in one typed module's declarations: every inline type in its
 * signatures, events and definitions counts one, and so do every record field and every
 * enum text.
 */
export const MAX_TYPE_NODES = 1024;

/** Most record and enum definitions one typed module declares. */
export const MAX_DEFINITIONS = 1024;

/** The bound, either sign, of a declared integer range: `Number.MAX_SAFE_INTEGER`. */
export const MAX_SAFE_INTEGER = 9_007_199_254_740_991;
