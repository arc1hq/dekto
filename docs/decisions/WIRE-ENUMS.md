# WIRE-ENUMS: each wire enum's spellings are written once in Rust and pinned in TypeScript

## Context

A fieldless enum whose wire form is one string per variant (`Direction`, `Cursor`,
`MenuRole`, …) had its spellings written by hand in up to five places: the TypeScript
union in `protocol.ts`, the `z.enum` in `protocol.schema.ts`, a test-only serde
`rename_all` on the dekto-core enum, a hand-written `"x" => Ok(Variant)` match in
dekto-js's decoder or encoder, and the `docs/protocol.md` table. They agreed, but only
the shared fixtures checked that, and only for the values the fixtures used.

## Decision

- dekto-core declares each such enum with `wire_enum!`
  (`crates/dekto-core/src/wire_enum.rs`), writing `Variant = "spelling"` once per
  variant. The macro implements `WireEnum`: `SPELLINGS` in declaration order,
  `from_wire(&str) -> Option<Self>` as a generated `match`, and `as_wire(self)`. A
  repeated spelling fails to compile.
- With the test-only `serde` feature the macro keeps serde's derive and renames each
  variant to its spelling, so serde's errors, map form and variant list are the derive's
  own. dekto-core gains no dependency, and serde stays test-only.
- dekto-js decodes every such field with one helper, `variant::<T, MAX_BYTES>`, which
  keeps the field's previous string cap (8, 16 or 32 bytes), its type error for a
  non-string and `Reason::UnknownVariant` for any other string. The encoder writes
  `as_wire`.
- `packages/dekto/src/wire-enums.test.ts` reads the `wire_enum!` invocations from Rust
  source and checks every TypeScript list of the same enum, named row by row, against
  the table: same spellings, same order. A row may compare as a set only with a stated
  reason; `AccessibilityRole`, `PopoverNavigation` and `Resource` do, because the
  schema lists them in another order. Completeness runs both ways: every `wire_enum!`
  has a row or a reason it has none (`Priority`), and every `z.enum` in
  `protocol.schema.ts` is pinned or named as a tagged union's tag.
- `packages/dekto/src/wire-enums-doc.test.ts` pins the `docs/protocol.md` tables that
  list an enum's spellings to the same `wire_enum!` tables, as sets: a row whose values
  cell quotes them (`cursor` under Style values), or a table with one row per spelling
  (the `resize_mode` modes, the `limit` budget names). Every table cell outside Versions
  that quotes two or more values is pinned or exempt with a reason. Enums the document
  lists only in prose, such as the accessibility roles and menu roles, are not pinned.

## Why

A spelling that drifts between the languages passes every TypeScript test and fails
only when native rejects a batch, or, for an encoded enum, when JS ignores an event.
Reading the Rust declaration from source, as LIMIT-PINS does for limits, catches the
drift for every spelling, not just the ones a fixture happens to use. A generated
`match` on `&str` compiles to the same code the hand-written decoders had, so the style
decode hot path does not change.

## Consequences

- A new wire enum is declared with `wire_enum!` and gets a row in `wire-enums.test.ts`
  in the same change; the completeness test fails otherwise. A protocol.md table that
  quotes its spellings gets a row in `wire-enums-doc.test.ts`, which fails until it has.
- Not converted, because their wire form is not a plain string-to-variant table:
  `Patch` (`"keep"`, `"reset"` or an object), `Checked` (a boolean or `"mixed"`),
  `Focusable` (a boolean or `"keyboard"`),
  `AlertButtonStyle` (a second `"cancel"` is its own error, and `Preferred` comes from the
  request's `preferred` index and has no spelling), the
  `"auto"` lengths and margin edge, the tagged `Op`, `Kind`, `EventKind`, `Reason` and
  `ApplyError` forms, `ClipboardOperation`, and `FontFamily` (a generic spelling, which
  the `GenericFontFamily` `wire_enum!` holds, or since v67 a declared family's name).
  `ColorScheme` is a `wire_enum!`, but `setColorScheme` also takes `"unspecified"`, so
  its decoder matches that first.
- Reordering a `wire_enum!` changes serde's "expected one of" text and, for enums that
  derive `Ord` (`MenuModifier`, `ToolbarPriority`), their order; it is not a free
  refactor.
