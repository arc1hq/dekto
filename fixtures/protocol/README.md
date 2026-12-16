# Shared protocol fixtures

Each JSON file is an independent runtime session:
`{ "roots": [nativeRootId, ...], "steps": [step, ...] }`.
Register roots in order, then process steps in order on the same Tree.
Batches state no `version`: see [Versions](#versions).
A successful step is `{ "batch": Batch, "tree": [snapshotNode, ...] }`.
A successful step may state `"focuses": [{id, focused}, ...]`, the batch's
`ChangeSet::focuses` in order. The Rust walker checks it on every successful step and reads
a missing one as `[]`, so a step whose `focus` ops are reported must state them.
An apply rejection is `{ "batch": Batch, "error": ApplyError }` (version 17 stable codes);
assert the complete Tree is unchanged and continue with the next step.

## Versions

Fixtures leave out the current protocol version, and the loaders add it, so a protocol
bump rewrites no fixture. Rust tests load fixtures with `fixture::parse`
(`crates/dekto-core/tests/integration/support/fixture.rs`, which dekto-core's unit tests
and dekto-js's tests also compile), TypeScript tests with `readFixture`
(`packages/dekto/src/fixture.test-helper.ts`). Both fill in, and touch nothing else:

- `version` in each batch (`steps[].batch` and `batches[]`), in the Startup and
  Acknowledgement messages (`startup`, `acknowledgement`) and in the values of
  `startup_cases[]` and `acknowledgement_cases[]`, where that value is an object without
  a `version`;
- `expected` in a step's `version` apply error (`steps[].error.reason` whose `code` is
  `"version"`), where the reason has none.

A test that decodes one of these must load it this way: a missing `version` is itself a
decode error, so a raw batch that expects a decode error passes for the wrong reason.
Other places keep what they state: `reason_cases` and `apply_error_cases` in
`root-map-only.json` spell a `version` reason with its own numbers.

A file that tests old versions states them and is listed, with the count, in
`FIXTURE_VERSIONS` (`scripts/check-repo.mjs`), which `pnpm check:repo` enforces. It also
fails on an `expected` stated in a step's `version` error.

- `stepper.json`, `style-boundaries.json` and `table.json` each hold one batch at an old
  version that apply refuses with the `version` error.
- `host-api.json` holds three Startup messages at version 30, which decoding refuses.

None of these changes in a bump. A message with a missing `version` cannot be written
at the places above, since the loaders fill it in.

## Snapshots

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

`font-family.json` covers the v67 declared `font_family` names. Its session declares `"fonts": ["Inter", "Lora"]`, as its Startup would: the live JS decoder's run gives its session those fonts, and serde and the TypeScript schema, which have no session, ignore the key. Steps create a paragraph, its overlays and a TextInput with declared and generic families, patch them, and refuse names that break the family-name grammar (a space, a leading digit or `_`, a non-ASCII letter, a case variant of `system` or `monospace`, 33 bytes, the empty string) on every decoder. A grammatical name the session does not declare fails only the live decoder, so dekto-js's own tests cover it.

`colors.json` covers the v69 colour pairs and system colours in the four style colours, a slider's three, a split's divider and a chevron's two. Accepted: pairs in a base style and in an overlay, beside a plain colour; a patch from a pair to a plain colour and back; a pair of two equal colours, which stays a pair; each of the seventeen names, in a base and in an overlay, over a pair and over another name, and a pair over a name; and pairs and names as the colours of a chevron, a split and a slider, created and patched. Decode errors: 0, 3, 5, 7 and 9 channels, a last channel of 256, -1, 1.5 or `null`, two arrays in one, `null` and an object; a misspelt name, one in camel case, one with a space after it, an empty one, one of 35 bytes, and names in an array; a pair or a name as the colour of a shadow; a short tuple, a channel of 256 or a name no system colour has as a colour of a chevron, a slider or a split.

`append-text.json` covers the v69 `append_text` op. Accepted: on a raw text made in the same
batch and still empty, on one from an earlier batch, twice in one batch, with an empty piece,
after and before a `text` of the same node, and with a pair of surrogates, a combining mark and
a line break. Apply errors, each after an accepted piece: `missing` for an unallocated ID and
for a node destroyed earlier in the batch, `kind` for a View, a Text and the root, and one after
`append_text`, `text` and `append_text` of one node; the step after them shows that no piece
stayed. Decode errors: a missing, `null` or mistyped `id` or `text`, an extra key and a miscased
op. A lone surrogate and the size caps are in each language's unit tests.

`hidden.json` covers retained visibility, `magnitude.json` the scalar magnitude boundaries, and `depth-*.json` rooted depth acceptance and rejection for append and insert, as a leaf and as a subtree, including detached subtrees.

`scroll.json` covers the View-only `scroll` prop (set, patch, reset) and the `overflow` style field, the `kind` apply error for a scroll patch on Text, and decode errors for `scroll` on Text, unknown or null `scroll` and `overflow` values.

`hover.json` covers `hover_style` and `pressed_style` on Views, paragraphs and inline spans (set, replace, reset, keep, and an empty overlay equal to none), the `cursor` style field, `kind` apply errors for overlay patches on raw text and roots, and decode errors for null, unknown and invalid overlay values and cursors. Serde accepts a JSON array where a style object is expected (derived struct decoding takes sequences), while the live decoder and the schema reject it, so that case is tested per decoder instead.

`keyboard-events.json` and `text-events.json` hold an `events` array instead of steps: each entry is `{ "event": Event }` or `{ "event": unknown, "decode_error": true }`. Rust decodes every event and re-encodes each valid one to the identical JSON, both with serde and with the live QuickJS encoder; TypeScript checks the decode outcome with `eventSchema`. `text-events.json` covers `change_text` selections and composing ranges (including empty ones and `null`) around multi-byte and surrogate-pair text, the largest revision, the required boolean `sync` (true and false accepted; missing, `null` and non-boolean rejected), and rejected revisions, selections, composing values (booleans, arrays, reversed, out-of-range and pair-splitting ranges, a missing field), text types, unknown fields and contradictory priorities. Oversize text (more than 1 MiB) and unpaired surrogates (which serde_json refuses to parse, so the file would not load in Rust) are tested in each language's unit tests instead. Delivery order and coalescing are transport semantics, implemented and tested in Rust only.

`image.json` also declares compact `source_boundaries` cases. TypeScript schema and
live-engine tests expand them to limit and limit+1 strings, avoiding checked-in
eleven-megabyte data strings. Image transaction and batch/retained budget edges
are covered by `crates/dekto-core/tests/integration/image.rs`.

`text-input-controlled.json` covers v13 controlled inputs: creation with `value`,
`set_input_state` acknowledgements (text only, selection only and backward, both),
a stale request's resync, an exact echo with no reply, a request on an input created
in the same batch, a stale request beside a valid sibling, every apply error with
rollback of an earlier op (`input_revision` for a future revision and a second request
in one batch; `input_text` for pair-splitting, out-of-range, new-text-relative and
multiline selections or text; `input_mode`, `kind`, `missing`), request text over
`max_length_utf16` (a limit set earlier in the batch, and one a lowering kept live text
over) that applies before a later op's `missing` rolls the batch back, a limit lowered
below the live text that keeps it and owes no reply,
mode errors for `value` with `default_value` and for `value`/`default_value` patches,
and decode errors for every malformed request shape (no text or selection, `null`,
arrays, extra keys, fractional, negative, string and unsafe revisions or offsets). Its
successful steps may carry two extra assertions, checked by Rust only: `inputs`, a list
of `{id, text, revision, selection, composing}` live edit states in the `change_text`
payload shape, and `replies`, the commit's `[{id, reply}]` with `reply` `"ack"` or
`"resync"` in ascending ID order. Native editing between steps is not representable
here, so composition and native-typing interleavings are covered by
`crates/dekto-core/tests/integration/controlled_input.rs`.

`text-input-secure.json` covers the v69 `secure` field: decode errors for every value
that is no boolean, for other spellings of the name and for other kinds; every patch
form on one live input; `input_mode`, with rollback of an earlier op, for `secure`
beside `multiline` or `combobox` at creation and by patch; `kind` on a View; and one
patch that trades `combobox` for `secure` and back. What word commands do in a secure
input is covered by `crates/dekto-core/tests/integration/secure_input.rs`.

`text-input-frame.json` covers the v69 `frame` field: decode errors for every value that
is no boolean, for other spellings of the name and for other kinds; creation beside
`multiline`, `secure` and a style with a box of its own, which core accepts; every patch
form on one live input; and `kind`, with rollback of an earlier op, on a View.

`accessibility.json` covers the v12 `accessibility` prop on View, Text, inline spans,
TextInput and Image: every role and state field, canonical storage (empty strings,
false flags and empty objects equal absence), whole-object keep/reset/set patches,
the 4096-byte label and hint bounds at exactly the limit and one byte over (ASCII,
two-, three- and four-byte characters), `kind` errors with rollback of an earlier
accepted op, and decode errors for unknown or miscased roles, `null`, arrays, extra
keys and wrong `checked` values. Budget accounting and rollback edges are covered by
`crates/dekto-core/tests/integration/accessibility.rs`. Its `{"value":"x"}` case predates v25; it
now fails as a non-object `value` rather than as an unknown key.

`tooltip.json` covers the v25 `tooltip` field of the `accessibility` declaration on View,
Text, an inline span, TextInput and Image: a tooltip-only declaration is stored, an empty
tooltip (alone or beside empty label and hint) equals absence, whole-object Set and reset
add, replace and remove it, exactly 4096 bytes (ASCII and four-byte characters) is
accepted, a `kind` error rolls back an earlier tooltip Set, and decode errors cover
`null`, numbers, arrays, objects, booleans, 4097 bytes in one-, two- and four-byte
characters, on create and on patch, and miscased or misspelled keys. Budgets and the
`NodeChange::tooltip` flag are covered by `crates/dekto-core/tests/integration/tooltip.rs`.

`accessibility-value.json` covers the v25 Picker additions to the `accessibility`
declaration on View, Text, an inline span, TextInput and Image: the `combobox` role, a
`value` of `{"text": STRING}` alone or beside other fields, `{}` and `{"text": ""}`
equal to absence (alone, beside empty label and tooltip, and beside a role), whole-object
Set and reset that add, replace and remove it, exactly 4096 bytes (ASCII and four-byte
characters), a `kind` error that rolls back an earlier value Set, and decode errors for
a `null`, string, number, boolean or array `value`, a `null`, non-string, over-cap
(one-, two- and four-byte) or object `text`, unknown and miscased keys, on create and on
patch, and miscased or unknown role names. Budgets, rollback and change flags are
covered by `crates/dekto-core/tests/integration/accessibility_value.rs`.

`popover-initial-focus.json` covers the v25 popover `initial_focus` field: `checked` on
menu and tab navigation, explicit `first` equal to absence (serde output omits the
default, so it never appears in a snapshot), Set changing it both ways, keep and reset,
and decode errors for `null`, empty, miscased, unknown, numeric, boolean, array and
object values on create and on patch, a camel-cased key and the field on a modal.

`activity-indicator.json` covers v14 leaf defaults, Root/View parents, refused children and Text parents, strict props decoding, animating keep/set/reset, kind-mismatched patches and atomic rollback. It runs through core serde/application, the live JS decoder and TypeScript validation.

`layer.json` covers the v20 View-only `layer` prop: decode errors in create and patch for
`null`, an empty or array outer object, a bare string, unknown and miscased variants, two
variants, a `null`, array or string `modal`, unknown inner fields, bad or miscased
animations and non-boolean `open`; `layer` on Text, TextInput, Image, ActivityIndicator and
Slider (no such field); a detached layer View with canonical defaults; `child_kind` with
rollback for append and insert under a View and for a layer patch on a View attached under
a View; append and insert under a root; set, keep, equal set and reset patches; `kind` for a
layer patch on every other kind, Raw and a root; and the `dialog` and `alertdialog` roles
(miscased spellings fail). Its `events` cover the payload-free ordered discrete
`request_close`, `show` and `dismiss` events, rejecting contradictory or missing priority,
payload fields and unknown or miscased kinds; Rust also re-encodes them with the live
QuickJS encoder.

`context-menu.json` covers the v24 View-and-Text `context_menu` prop: creation on a View, a paragraph and an inline span; keep, reset and set patches; `kind` errors with rollback of an earlier accepted op for set and reset patches on TextInput, Image, ActivityIndicator, Slider and Raw, and for a root; explicit keep accepted on every leaf kind; and decode errors for the field on the four leaf kinds, non-boolean values and malformed patches. It also covers the `menuitemcheckbox` and `menuitemradio` roles with `checked` state (miscased and misspelled names fail). Its `events` cover the ordered discrete `context_menu` event: fractional coordinates up to 2^24 − 0.5 in both signs are accepted; missing, `null`, string, boolean, array, object and out-of-range (2^24 + 0.5, ±(2^24 + 1), 1e300) coordinates, extra fields, a `point` array, miscased kinds, a missing node and missing or contradictory priorities are rejected. Valid fixture coordinates are fractional because serde re-encodes an integral coordinate with a fraction (`44.0`) while JavaScript prints `44`; the exact ±2^24 bounds, integral values and NaN are tested in each language's unit tests instead.

`style-position.json` covers the v22 `position` and `inset` Style fields on Views, paragraphs and overlays: every SignedLength kind (auto, points, percent), negative values, the 2^24 bounds in both units and both signs, set/reset/keep patches, and decode errors for magnitudes above the bound, tuples of three, five and zero entries, `null` (field and entry), bare strings and objects for the tuple, numbers, empty objects, two keys, unknown keys, `null` and string values inside an entry, miscased or unknown `auto` spellings, and unknown, miscased, `null` and numeric positions, in creates and in style and overlay patches. JSON cannot carry non-finite numbers (serde_json refuses `1e999`), so NaN and the infinities are tested in each language's unit tests instead.

`split.json` covers the v35 split wire. Decode errors: `split` and `split_pane` as
`null`, arrays, scalars, unknown keys, unknown or miscased `direction`, `thickness`
above 64 or negative, short or out-of-range `divider_color`, `min`/`max`/`default_size`
below 0 or above 2^24, `priority` 0, 1000, fractional or non-numeric, `null` fields and
non-boolean flags; both keys on Text and TextInput creates; `null`, array and invalid
`set` patches; `set_split_pane` with neither field, `null` fields, out-of-range sizes,
extra keys, a missing or unsafe id. Accepted steps show the canonical full form of
`{}` and of every bound (`thickness` 0 and 64, `priority` 1, sizes 0 and 2^24). Apply errors, each after an earlier accepted op so rollback is observable:
`split_range` (`max < min`) on create and patch, `conflict` for split with scroll or list
(create and patch, conflict before range), `kind` for split patches on Text, Raw and a
root. A set over an existing pane keeps its initial defaults; reset then set takes new
ones. `set_split_pane` cases cover accepted commands (no tree change), the check at the
op rather than at batch end, a pane created in the same batch, and `missing`, `kind`
(no declaration, Text, Raw, root, removed earlier in the batch) and `split_request`.
`events` covers `split_change`: 1, 2 and 256 panes, `active` both ways, size bounds, and
rejection of 0 or 257 panes, missing, extra or `null` fields, an array pane, out-of-range
sizes, an unsafe node and a contradictory priority. Flags, Rust-built kinds and size
budgets are covered by `crates/dekto-core/tests/integration/split.rs`.

`split-drag.json` covers the v42 split fields `drag` and `divider_inset`. Decode errors:
miscased, unknown, empty, numeric, boolean, `null`, array and object `drag` values;
negative, above 2^24, string, `null`, boolean and array insets; unknown `inset`,
`dividerInset` and `drag_mode` keys; the same in `set` patches. Accepted steps show the
full form with each field defaulted and set (`last`, inset 6 and 2^24), a set that
replaces one field and so resets the other, a keep and a reset. NaN cannot be written
in JSON and is tested in each language's unit tests. Change flags are covered by
`crates/dekto-core/tests/integration/split.rs`.

`outline-apply.json` covers the v36 outline apply rules on a root holding an outline
list with three declared rows, an empty outline list and a plain View. `conflict` for an
outline list that is horizontal, has no `selection`, enables `reorder` or declares a
sticky item, header or decoration in `row_metadata`, on create and on a whole config set
after an accepted row patch. Batch-level `outline_row` for a declared View left detached,
under a plain View, the root, a plain selectable list or another row; for a row removed,
or moved to a plain View; for the smallest of several failing IDs; and for rows left
declared when the list's flag is removed by a set or a reset, including a row removed
after that. Accepted steps move a row to the other outline list, remove and destroy one,
reset and remove one, and remove the flag after resetting the last row. TypeScript only
checks that every batch is wire-valid: final parents are tree state, so Rust is the only
authority for these errors. Change flags, rollback and visit counts are covered by
`crates/dekto-core/tests/integration/outline.rs` and
`crates/dekto-core/src/tree/outline_validation_tests.rs`.

`sheet.json` covers v37 sheet declarations: default-open and closed panels, equal
patches and modal/sheet variant changes, strict create/patch decoding, View-only
fields, direct-root attachment, and rollback of an earlier valid sheet edit when a
later op fails with `kind` or `child_kind`. Change flags are asserted in the core
layer tests; emitter equality is asserted in the TypeScript mutation tests.

`stepper.json` covers the v38 arrows-only Stepper leaf: defaults, equal and reverse
bounds (`stepper_range` at apply), magnitudes, fractional and subnormal numbers,
strict create/patch decoding (null, wrong types, unknown and forbidden fields, step
0 and −0), the exact `set_stepper_value` request with its accepted, stale, duplicate
and missing-target outcomes, mode conflicts (`stepper_mode`), range-patch clamp
snapshots and a v37 batch rejected by the v38 host. `stepper-adjust.json` holds the
golden native adjustment cases (AppKit parity: past an endpoint the value wraps to
the opposite endpoint, or clamps when not wrapping), compared bitwise; Rust consumes
it now and the JS Stepper's parity test will too.

`text-line-limit.json` covers the v41 Text `number_of_lines` and `ellipsize_mode`
declarations: absent, 1, N and the 65,535 upper bound; every ellipsis mode; zero,
negative, fractional, huge, string, null and container errors; wrong case and unknown
keys; rejection on non-Text kinds and non-map values; and set, keep and reset
serialization. The TS, core and QuickJS suites all consume it.

`menu-shortcuts.json` holds no steps. It lists native's closed shortcut key set
(`keys.command`, the printable keys and `space`, which need cmd or ctrl, and
`keys.other`, which do not), the bindings native reserves (`reserved`) and shortcuts
outside the key set (`refused`), each in the wire shape `{key, mods}`. `useMenuBar`
mirrors the key set and the reserved bindings so that it refuses a shortcut at render
instead of sending one native refuses. dekto-core's `menu_bar` integration test checks
native's side (every key under every modifier set, each reserved binding a
`duplicate_shortcut`, each refused entry a `shortcut`, and no other single ASCII
character a key); `menu-bar.test.ts` checks the hook's side the same way.

`windows.json` covers the v65 window ops on one session: an `open_window` filled in the
same batch; every spec field with integer spellings; the bounds (2^24 and a fractional
size, minimums equal to the size, explicit defaults, titlebar heights 28 and 96). Its
apply errors roll back an earlier op: `window` reason `size` on either axis (by 1 and by
0.5); `id` with the window `high_water` for a live root, one below the high-water, root 0
and 65536; `window` reason `native` for root 0 and `not_empty`; `kind` for an element and
for `menu_bar` on a window root; `missing`. Other steps set a title on a window root;
empty and close a window in one batch, after which its ID is refused and content
appended to it fails `missing`; open and close one window in one batch (nothing remains,
and the high-water moves); open sixteen windows and fail `limit` `windows` 16/17 at the
seventeenth; and close a window to free its slot for an open in the same batch. Its
`events` cover `window_key`: ordered, discrete and payload-free, rejecting other
priorities, a missing priority or node, a payload field, miscased kinds and a fractional
node. Rust applies every step (the shared fixture walker's mirror follows
`ChangeSet::windows`, since an opened root is never `created` and a closed one is never
`destroyed`); TypeScript checks the wire shapes. `decode-errors.json` holds the malformed
`open_window` and `close_window` shapes, each beside an accepted neighbour in
`windows.json`.

`status-items.json` covers the v68 `status_items` op on the native root: the design's
declarations (an SF Symbol item with every menu entry kind, a bundle icon with `template`
false and true, explicit false command flags, an empty `menu`), an equal declaration,
`[]` twice, and every bound at its limit (64-byte titles in ASCII and four-byte
characters, 256-byte tooltip, label and menu label, a 64-byte symbol, a 1024-byte icon
path, depth 4, 256 menu entries over the declaration, the largest token). Its apply errors
roll back an earlier `status_items`: `kind` for a window root `open_window` opened (with
a list and with `[]`) and for an element, and `missing`. The snapshots show no status
items, since core keeps them beside the tree. `decode-errors.json` holds the malformed
shapes every decoder refuses: a missing, `null` or non-array `items`, `null` and unknown
keys on an item, an icon and a menu entry, a `shortcut`, roles outside `open` and `quit`,
`separator: false`, unsafe tokens, five items, 257 entries in one list and a submenu at
depth 4. The rules core's serde decoder leaves to `StatusItems::validate` (text and
label bytes and controls, the symbol grammar, the content rule, the label budget, entries
over several lists and duplicate tokens) are refused at decode by the live decoder and the
schema, so they are tested in each language's unit tests instead.

`focus-request.json` covers the v69 `focus` op. Accepted steps focus and blur every kind
with props, a hidden and a detached View among them, keep op order and repeats, stand beside
a text op and beside a patch that hides the target, target a node the same batch created, and
drop a request whose target the batch destroys later, alone or with its parent. Decode
errors: a missing, `null`, numeric (0 and 1), string, object or array `focused`; a missing,
`null`, string, fractional, negative, unsafe or array `id`; unknown and miscased keys; an
array in place of the op; and a miscased op or a `blur` op, also beside a valid request.
Apply errors, for true and for false: `missing`, and `kind` for the root and raw text, each
after an accepted op; `kind` for a window root; and `missing` for a target created after the
request or destroyed before it. The last step shows that no refused request reaches a later
batch.

`scroll-request.json` covers v69 `scroll_list` on Views and `animated`. Accepted steps move a
vertical and a horizontal View by offset and to the end, with `animated` absent, false and
true; state `animated: false` beside each target of a list; order four targets; and give a
View its axis, or turn a list into a scrolling View, later in the batch. Decode errors:
`null`, 0, 1, a string, an object and an array as `animated` beside each target, `animated`
without a target, and unknown or miscased keys. `scroll_request` at batch end: a View that
scrolls no axis or both, an `index` on a scrolling View, `animated: true` beside each target
of a list, a Text, raw text and the root, a View whose axis is reset or doubled or which is
destroyed later, and the smallest of three failing IDs. At the op: a second request for a
View, equal or not, and `missing`. `list-scroll.json` holds the v29 rules of lists.

`layout-interests.json` covers the v69 `stick_to_end`, `at_end_change` and `layout_change`
props, the `stick_to_end` list field and the two events. Steps create and patch each prop on
each kind that takes it (an inline span too), with explicit false equal to absence and
`"keep"` accepted on every kind with props; store the View-only props on Views that scroll
nothing or both axes, and on a list; and set, clear and leave out the list field in all four
list shapes. Decode errors: values that are no boolean, at create and in a patch; malformed
patches; other spellings; and each prop in the create props of a kind that lacks it, false
included. `kind`, with rollback of an earlier op, for set true, set false and reset on every
such kind, on raw text and on the root. `events` covers both events: missing, `null`,
mistyped, extra and out-of-range fields, negative sizes, and missing or contradictory
priorities. Accepted numbers are fractional, as in `context-menu.json`; the exact bounds, NaN
and `undefined` are in `focus-scroll-layout-wire.test.ts`, while in Rust the field types
(`Finite`, `NonNegative`) admit nothing else.

`default-action.json` covers the v69 `default_action` View prop (HUE-1): true and an explicit
false at create; set, reset and keep, the last on a Text too; `kind`, with rollback of an
earlier op, for every other patch of a Text, and for the root; and as decode errors, values
that are no boolean at create and in a patch, malformed patches, the camel-case spelling, and
the prop in the create props of each other kind, false included.
