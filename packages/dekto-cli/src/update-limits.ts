// The caps of an update package, equal to the `pub const`s of the same names in
// crates/dekto-updates/src/lib.rs, and the caps on an app's fonts, equal to those in
// crates/dekto-core/src/font_family.rs and crates/dekto-assets/src/fonts.rs (all pinned by
// packages/dekto/src/rust-constants.test.ts), so that `dekto build` and `dekto publish`
// refuse what the runner's verifier would refuse, and `dekto build` the fonts the runner
// would skip.

/** The manifest format of an update that needs no native module. */
export const MANIFEST_FORMAT = 1;

/** The manifest format of an update that needs native modules: format 1 plus `modules`. */
export const MODULES_MANIFEST_FORMAT = 2;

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

/** Longest font family name, the name of its folder in `assets/fonts/`. */
export const MAX_FONT_FAMILY_BYTES = 32;

/** Most font families one app declares, folders in `assets/fonts/` holding a face. */
export const MAX_FONT_FAMILIES = 32;

/** Largest font face file. */
export const MAX_FONT_BYTES = 8 * 1024 * 1024;

/** Most font face files across all of an app's families. */
export const MAX_FONT_FACES = 64;

/** Largest sum of an app's font face files. */
export const MAX_FONT_TOTAL_BYTES = 32 * 1024 * 1024;
