# LIMIT-PINS: TypeScript limits are pinned to their Rust declarations

## Context

TypeScript repeats many dekto-core limits and wire defaults: for render-time errors, for
the dev-only validator in `protocol.schema.ts`, and for component defaults. A copy that
drifts from Rust passes every TS test and fails only when native rejects a batch.

## Decision

`packages/dekto/src/rust-constants.test.ts` pins every TypeScript limit or wire default
that mirrors a Rust constant. It reads the Rust declaration's source with
`rust-constants.test-helper.ts`, which evaluates a small whitelisted literal grammar and
never uses `eval`.

- Every `MAX_*` export of `protocol.ts`, and `PROTOCOL_VERSION`, has a row; a
  completeness test fails otherwise.
- A module-private TS constant is read by name from the package's production `src/*.ts`
  files and must be declared exactly once. Moving it between modules keeps the pin;
  renaming it fails the row.
- A default or bound that lives in a parameter default, a guard or a comparison (Slider
  and Stepper ranges, split defaults, split priority bounds, focus-group columns) is
  pinned by rendering through the real reconciler with the value read from Rust.
- A shipped comparison that keeps a literal is pinned with
  `readPackageLiteral(file, /site (capture)/)`. The pattern must match exactly once and
  its capture must evaluate to a number, so a rewritten site fails. Pinned this way:
  `menu-bar.ts` `useMenuBar` depth, item count and menu count; `list.ts`
  `scrollToOffset` offset; `list-diff.ts` splice cap; `host-validate.ts`
  `validateTextLines` bound and message (`MAX_NUMBER_OF_LINES`).
- `RUNNER_PINS` pins package.json `dektoRunner` (wire version, host interface) and the CLI's
  `LINE_PROTOCOL`, read as text so that `@dekto/core` imports nothing of the CLI.
- `packages/dekto-cli/src/dev-doc.test.ts` pins the limits, protocol tables, options and
  configuration keys of docs/dev.md to the code of both languages, read as text.
- A Rust limit that TypeScript mirrors is a named `pub const`: an inline literal has no
  declaration to read. Where a type is the bound (`number_of_lines` is a `NonZeroU16`),
  the constant is asserted equal to it at compile time.
- Wire enum spellings are pinned the same way, from `wire_enum!` invocations, by
  `wire-enums.test.ts` ([WIRE-ENUMS](WIRE-ENUMS.md)).

## Why

A shipped module that imports a limit pays for it. esbuild keeps an imported `const` as
a hoisted variable and does not inline it across modules (an `enum` member is inlined).
So a shipped comparison keeps a literal when the imported name would grow a measured
bundle, and the pin keeps that literal equal to Rust.

## Consequences

- Adding a mirrored limit adds a row to `rust-constants.test.ts` in the same change.
- Where a dev-only constant sits in a shipped module matters. esbuild merges adjacent
  retained `const`s into one `var` statement; a tree-shaken declaration between two
  retained ones splits it and costs every app bytes (4 B measured). `protocol.ts` keeps
  the limits that only validation uses at the end of the file, after every constant a
  bundle retains.
- With esbuild 0.28.2 an unused `export const` with an arithmetic initialiser stays in
  every bundle; an unused numeric literal is dropped. `2 ** 50` cost 9 B, so
  `protocol.ts` writes `1_125_899_906_842_624`; `MAX_BATCH_IMAGE_BYTES`,
  `MAX_TOTAL_IMAGE_BYTES`, `MAX_DROP_BYTES` and `MAX_LIST_COUNT` were `32 * 1024 * 1024`,
  `64 * 1024 * 1024`, `256 * 1024` and `1 << 24` and cost the minimal app 27 B gzip
  until they became literals (tidy-2). `bundle.test.ts` ("the minimal app carries no
  numeric constant it never reads") fails when one comes back.
- Editing a module that is in the bundle can change esbuild's minified-name assignment.
  That has moved gzip by up to about 20 B either way with no change in raw size.
- `crates/dekto-js/src/decode/window_declarations.rs` decodes the window title, menus,
  menu depth and menu items with the dekto-core names. The two menu label limits
  (`MAX_MENU_LABEL_BYTES`, `MAX_TOTAL_MENU_LABEL_BYTES`) are still literals in its
  `fn menu_label`, pinned by the tests in `tests::menu_limits`.
