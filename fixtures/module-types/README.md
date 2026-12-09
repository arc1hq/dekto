# Module types fixtures

`example.json` is the JSON `dekto-runner --module-types` prints (format 1), written by hand
and laid out by biome. The runner prints the same members compactly on one line, so tests
that compare it with a runner's output compare parsed values, not bytes. It covers:

- `files` (typed, version 2): every kind, a record holding a record (`ReadOptions` holds
  `Range`), optional fields, enums (`Encoding`, `EntryKind`), bytes, arrays, maps, a record
  that holds itself (`Entry.children`), an optional parameter before a required one
  (`find`'s `root`) and trailing ones (`readText`'s `options`, `find`'s `limit`), and two
  events, one of them a record;
- `settings` (typed, version 1): `any`, `boolean`, `number`, an `i32` range, a parameter
  named `default` (a reserved word), and no events or definitions, whose lists are present
  and empty, as for every typed module;
- `legacy` (untyped, version 3): function names only, and no `events` or `definitions`
  members at all.

Integer ranges are those of real Rust types (`u32`, `i32`, and ±(2^53 − 1) for `u64` and
`i64`), and definitions come in the order the runner first describes them: each function's
parameters then its result, then the events, a record before the definitions its fields
name. So a runner whose modules are declared this way prints the same values:
`crates/dekto-runner/src/modules/types_json_tests.rs` declares them in Rust and checks that
`module_types_json` prints this file's values.

`example.d.ts.golden` is the declaration file `packages/dekto-cli/src/module-types.ts`
renders from `example.json`'s exact bytes; its header's hash is the sha256 of the file as
committed, so reformatting `example.json` changes the golden. Its extension keeps biome
off it, so it pins the renderer's own layout. `packages/dekto-cli/src/module-types.test.ts`
compares it byte for byte and type-checks it against `packages/dekto` in a program of its
own, with a file that calls every module through it. Write it again with
`DEKTO_UPDATE_GOLDENS=1 npx vitest run packages/dekto-cli/src/module-types.test.ts` at
the repository root.

Each module's `version` is a module version, not a protocol version, so
`scripts/check-repo.mjs` lists this file in `FIXTURE_VERSIONS` with the count of modules.
