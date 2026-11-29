// The caps of an update package, equal to the `pub const`s of the same names in
// crates/tansy-updates/src/lib.rs (pinned by packages/tansy/src/rust-constants.test.ts), so
// that `tansy build` and `tansy publish` refuse what the runner's verifier would refuse.

/** The manifest format `tansy build` writes and `tansy publish` signs. */
export const MANIFEST_FORMAT = 1;

/** Largest `manifest.json`. */
export const MAX_MANIFEST_BYTES = 1024 * 1024;

/** Most entries in the manifest's `files`, the bundle not counted. */
export const MAX_FILES = 4096;

/** Largest `bundle.js`. */
export const MAX_BUNDLE_BYTES = 32 * 1024 * 1024;

/** Largest asset. */
export const MAX_ASSET_BYTES = 8 * 1024 * 1024;

/** Largest sum of the bundle and every asset. */
export const MAX_TOTAL_BYTES = 256 * 1024 * 1024;
