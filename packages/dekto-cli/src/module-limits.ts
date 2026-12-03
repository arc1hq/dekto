// The limits of native modules that the CLI checks, equal to the `pub const`s of the same
// names in crates/dekto-module/src/limits.rs (pinned by
// packages/dekto/src/rust-constants.test.ts), so that a requirement `dekto build` signs
// names only what a runner can register.

/** Most modules one runner registers, so most one update can need. */
export const MAX_MODULES = 64;

/** Longest module name in bytes. */
export const MAX_NAME_BYTES = 64;
