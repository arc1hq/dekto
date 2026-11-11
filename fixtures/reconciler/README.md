# Reconciler conformance goldens

Each JSON file is an independent session: `{ scenario, roots, batches }`.
Register the native roots in order, then apply the batches in order to one Tree.
IDs start again at 65536 in each session. Files contain exactly the emitted batches,
including intermediate hidden states; mutation-free commits have no entry.

`packages/tansy/src/renderer.test.ts` regenerates scenarios in memory using the real
pinned reconciler and compares the exact operations with these files. Every fake-host
commit is validated against the dev-only wire schema. The Rust integration test
`crates/tansy-core/tests/reconciler.rs` loads every JSON file and requires acceptance
of every ordered batch. It does not run React or reimplement the JS renderer.

To deliberately update after reviewing an intended renderer change:

```
TANSY_UPDATE_GOLDENS=1 pnpm exec vitest run packages/tansy/src/renderer.test.ts
pnpm exec biome format --write fixtures/reconciler
CARGO_TARGET_DIR=/tmp/tansy-target-ts cargo test -p tansy-core --all-features
```

Review every changed golden; successful native application alone does not prove that
an intended UI order is correct. The ordinary test run never writes files.

Version 4 goldens retain hidden nodes: Suspense and Activity emit hidden-prop
patches. `raw-hidden-update` exercises Activity directly inside Text, including
a hidden text update and deletion. `hidden-prop` covers explicit application
visibility. Hidden descendants are destroyed with their retained parent.

Version 5 adds `scroll-view`: a `ScrollView` mounts as a viewport View with `scroll` holding a content View with `shrink: 0`; switching `horizontal` patches both, and a host View's `scroll` prop is set, patched and reset.

Version 6 adds `hover-press`: a `Pressable` mounts as a pressable View with `hover_style` and `pressed_style`, a nested Text carries `cursor` and its own `hover_style`; changing an overlay patches only that overlay, equal overlays send nothing, a new base padding re-completes the overlay's edges, and removing overlays resets them.

Version 13 adds `text-input-controlled`: a `TextInput` with `value` mounts with `value` only (an accompanying `defaultValue` is dropped), a changed value sends one `set_input_state` against the last acknowledged revision, with the selection mapped from the last native one (a caret at the end stays at the end), in the same batch as the rest of the commit, an acknowledgement sends nothing, and a request precedes a patch that lowers `max_length_utf16` and follows one that raises it. The Rust runner applies these batches to a tree that sees no native typing, so the scenario only names acknowledged revisions; typing races are asserted inline in `renderer.test.ts`.
