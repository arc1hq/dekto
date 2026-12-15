# EMITTER-PROPS: the op emitter maps every wire prop by hand

## Context

`packages/dekto/src/op-emitter.ts` turns each React create and update into wire ops. A
prop could be described once in a table that drives create, comparison and patch, but
the emitter runs inside QuickJS-NG for every changed host node of every commit.

## Decision

Every wire prop is written out by hand, in up to four places:

1. its write in `create()`;
2. its `xChanged` comparison in `update()`;
3. its term in the "anything changed" condition before the patch is built;
4. its patch write.

Kind-specific props (Slider, Stepper, TextInput, Image, ActivityIndicator) go in that
kind's block or key list in `update()` instead of places 2 to 4.

Rejected: a table-driven emitter. It cost x1.16 to x1.37 per 10,000-sibling commit on
QuickJS-NG.

## Why

The emitter is on the commit path of every app, and a 10,000-sibling list is a normal
workload. The repetition is cheap to keep correct because a test checks every prop.

## Consequences

- `packages/dekto/src/op-emitter.test.ts` is the guard. It reads every kind's create
  schema in `protocol.schema.ts` (`kind.options`) and renders each (kind, key) pair
  alone through the real reconciler, in a development and a minified production bundle.
  The create must carry the key, an equal render must send nothing, and a change, a
  removal and a re-declaration must each send exactly one patch of that key alone. Every
  patch must set exactly what a fresh create of the same props declares.
- A key added to the schema without a case fails as `<kind>.<key> has no case`. A key
  added to the protocol types (`Kind`, `Props`, `PropsPatch`, ...) without a case fails
  `tsc`.
- Adding a prop means adding its case to `CASES` in that test. A compound prop's case
  lists one variant per field (`eachField`, typed so `tsc` demands every field of the
  protocol type); each variant changes that field alone and must send one patch. A case
  that is not a plain patch states its outcome: a request op (controlled values),
  `creationFixed` with the reason, `unremovable` with the reason, or a removed value
  other than `"reset"`.
- A key the wire takes before any host prop declares it goes in `UNSENT`
  (`wire-prop-cases.test-helper.ts`) instead: the emitter sends none of them, so they have no
  case. The unit that emits one takes it out of `UNSENT`, and `tsc` then demands its case. A
  compound declaration's unsent field is the second type argument of `eachField`.
- Two outcomes are pinned as they behave today, not as the protocol allows:
  - A Stepper's `date` config is never patched, though the wire accepts
    `{"set": DATE}` on a date Stepper ([protocol](../protocol.md#date-mode)).
    `DatePicker` remounts its Stepper instead.
  - TextInput, Slider and Stepper create focusable when `focusable` is absent, but
    `update()` compares `Boolean(focusable)`, so going from `false` to absent sends
    nothing and native stays unfocusable.

## Style handlers (measured 2026-12-05)

The same reasoning applies to `style.ts`. Building each handler from a factory, such as
`scalar(wireKey, parser)` or `oneOf(wireKey, values)`, made inline style normalization
5.3–5.5% slower on QuickJS-NG (20 rounds, text and enum styles). A computed write like
`output[wireKey]` goes through `JS_NewAtomStr` every time, while a static `output.gap`
write does not. So each handler writes its wire key literally. Enum handlers check
their value with a plain `if` and then assign it, not a `switch`. For the same reason,
the emitter's queue flushes in `emitter-queues.ts` are plain functions, not factories.
As factories they cost 291 B raw and 107 B gzipped, because property names do not
minify.
