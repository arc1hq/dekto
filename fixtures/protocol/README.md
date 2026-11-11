# Shared protocol fixtures

Each JSON file is an independent runtime session:
`{ "roots": [nativeRootId, ...], "steps": [step, ...] }`.
Register roots in order, then process steps in order on the same Tree.
A successful step is `{ "batch": Batch, "tree": [snapshotNode, ...] }`.
An apply rejection is `{ "batch": Batch, "error": ApplyError }` (version 12 stable codes);
assert the complete Tree is unchanged and continue with the next step.

Snapshots include every retained node in ascending ID order, including detached
subtrees. A snapshot node is `{id, kind, parent, children}`. Root kind and detached
parent are null. Kind uses the protocol representation; View props include default
`style: {}`, `press: false`, `hidden: false` and `scroll: "none"`; Text props have no `scroll`; `hover_style` and `pressed_style` appear only when non-empty; absent Style fields remain absent. Children are
ordered IDs. Revision and allocation high-water are deliberately not snapshot
fields; Rust tests compare the entire arena on rejection, including these values.

`lifecycle.json` exercises mounting, patching, reordering, detachment, destruction,
ID retirement and error atomicity. `matrix-*.json` covers every parent/child kind
combination. Rust deserializes and applies all steps. TypeScript validates the wire
structure of all batches (including structurally valid but semantically rejected
ones). A wire-shape/numeric rejection is `{ "batch": unknown, "decode_error": true }`;
both languages must reject decoding, without applying. `startup.json` also checks
Startup and Acknowledgement messages. Native state semantics are tested in Rust, not reimplemented in JS.

`hidden.json` covers retained visibility, `magnitude.json` the scalar magnitude boundaries, and `depth-*.json` rooted depth acceptance and rejection for append and insert, as a leaf and as a subtree, including detached subtrees.

`scroll.json` covers the View-only `scroll` prop (set, patch, reset) and the `overflow` style field, the `kind` apply error for a scroll patch on Text, and decode errors for `scroll` on Text, unknown or null `scroll` and `overflow` values.

`hover.json` covers `hover_style` and `pressed_style` on Views, paragraphs and inline spans (set, replace, reset, keep, and an empty overlay equal to none), the `cursor` style field, `kind` apply errors for overlay patches on raw text and roots, and decode errors for null, unknown and invalid overlay values and cursors. Serde accepts a JSON array where a style object is expected (derived struct decoding takes sequences), while the live decoder and the schema reject it, so that case is tested per decoder instead.

`keyboard-events.json` and `text-events.json` hold an `events` array instead of steps: each entry is `{ "event": Event }` or `{ "event": unknown, "decode_error": true }`. Rust decodes every event and re-encodes each valid one to the identical JSON, both with serde and with the live QuickJS encoder; TypeScript checks the decode outcome with `eventSchema`. `text-events.json` covers `change_text` selections and composing ranges (including empty ones and `null`) around multi-byte and surrogate-pair text, the largest revision, and rejected revisions, selections, composing values (booleans, arrays, reversed, out-of-range and pair-splitting ranges, a missing field), text types, unknown fields and contradictory priorities. Oversize text (more than 1 MiB) and unpaired surrogates (which serde_json refuses to parse, so the file would not load in Rust) are tested in each language's unit tests instead. Delivery order and coalescing are transport semantics, implemented and tested in Rust only.

`image.json` also declares compact `source_boundaries` cases. TypeScript schema and
live-engine tests expand them to limit and limit+1 strings, avoiding checked-in
eleven-megabyte data strings. Image transaction and batch/retained budget edges
are covered by `crates/tansy-core/tests/image.rs`.

`accessibility.json` covers the v12 `accessibility` prop on View, Text, inline spans,
TextInput and Image: every role and state field, canonical storage (empty strings,
false flags and empty objects equal absence), whole-object keep/reset/set patches,
the 4096-byte label and hint bounds at exactly the limit and one byte over (ASCII,
two-, three- and four-byte characters), `kind` errors with rollback of an earlier
accepted op, and decode errors for unknown or miscased roles, `null`, arrays, extra
keys and wrong `checked` values. Budget accounting and rollback edges are covered by
`crates/tansy-core/tests/accessibility.rs`.
