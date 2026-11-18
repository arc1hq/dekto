# Paint loop

`tansy_gpui::retained::paint` records a frame by popping `Visit`s off one stack in
`drain`, which calls `record_node` per visited node, then replays the ops in `emit`.
`drain` runs for every node of every painted frame, and its speed depends on how LLVM
inlines into it and allocates its registers. These are the rules for code in and around
it; the decisions behind them are [PF-1](../../decisions/PF-1.md),
[PF-2](../../decisions/PF-2.md) and [PF-3](../../decisions/PF-3.md).

## The per-node loop

`drain` is `#[inline(never)]` and the only caller of `record_node`, so the frame and the
reorder preview share one copy of the loop. `record_node` is `#[inline(always)]` with
exactly one call site, so its single-caller helpers inline into it; a second caller makes
every node pay for calls ([sticky](sticky.md#paint-and-input)). Callees in other modules
carry explicit attributes, so no codegen-unit grouping decides their inlining: small
node accessors (`Interest::slider`, …) are `#[inline]`; `slider::quads`,
`Animations::path`, the `HitIndex` pushes and `InputState::record` are
`#[inline(never)]`. Nothing the loop calls is `#[cold]` (13–17% slower per node), and the
rare per-kind branches stay in `record_node`. `Context`, `Visit` and `NodeState` stay 28,
40 and 200 bytes (test `paint::sticky_optimization_preserves_hot_record_sizes`).

## Native content

Slider, Stepper, chevron mark, split dividers and outline disclosure are native content.
Each is one bit of `nodes::Interest::NATIVE`, set at refresh with the other interests,
and `record_native_leaf` makes one mask test per node. Behind it one out-of-line
`record_native` dispatches per kind, taking scalars (slot, corner, size, origin,
opacity, clip), never `&Visited`: a separate test in `record_node`, or a call taking
`&Visited`, cost every node 5–25%. Each kind records through its own out-of-line, not
`#[cold]`, function with the same scalars (`record_slider`, `record_stepper`,
`record_chevron`); dividers and disclosure push a `Visit` before the children so they pop
after them. A new kind adds a bit, a branch in `record_native` and a recorder, and no
test to `record_node`.

## Hit records and quad runs

A View or Image with `Interest::recorded` makes one call, `HitIndex::push_view`
(`#[inline(never)]`), behind one mask test; it pushes the region, then the disabled box
above it. Its bodies `push_region` and `push_disabled` are `#[inline(always)]`, because
under plain `#[inline]` LLVM kept `push_region` out of line.

`paint_quad_run` folds visible bounds with the local `paint::union`, not GPUI's
`Bounds::union`, whose one generic instance lives in whichever codegen unit rustc picks;
outside `emit`'s unit every quad would pay a call. `paint::union` picks GPUI's exact
corners (test `paint::union_matches_gpui_bounds_union`, signed zeros, NaN and negative
sizes included), and `ClippedQuad::visible` is `#[inline]`. Run grouping is
[workarounds §9](../workarounds.md#9-quad-run-layers-depend-on-scene-ordering).

## No copies in inlined code

Code inlined into `drain` must not add copies that grow its frame, even on branches the
frame never runs: `record_input` borrows the multiline scroll state
(`state.scroll.as_deref()`), where a copy cost about 30 stack reloads and 5% on focus
frames; `visit_clipping`'s copy measured as fast and stays. `#[inline(never)]` to hide a
copy is slower, not a fix.

## Codegen-unit sensitivity

Release builds use the default 16 codegen units (no profile override). Code added
anywhere in `tansy-gpui` can regroup the units and give `drain` a worse register
allocation with no change to its source, as a spawned task once did
(`selection_colors::caret_changes`). A change shows it left `drain` alone by building
release before and after at 16 units and comparing `drain`'s disassembly: frame size and
stack reloads (`ldr`/`ldur` from `[sp]`), with `emit` matching too. If they moved, time
the focus, held-Stepper, siblings and `views_1000` rows of
`crates/tansy-gpui/examples/render_timing.rs` interleaved against the base. A rise with
no source change on the loop's path is codegen layout: find and move what regrouped the
units rather than changing `drain`. Such a fix restores a draw, not a guarantee.

## Redraw requests at native state changes

Every native state change that affects pixels (accepted batches, accessibility actions,
focus, pointer and drag release, animation, modal and tooltip deadlines, selection colour
and appearance, activation, alert completion) requests a frame from the main thread at
the point of change: notify the Surface entity, or refresh its window, outside render,
layout and paint, never waiting for JS or another input event. Tests observe the frames
with no follow-up input. Recurring demand is coalesced per source per frame
([workarounds §7](../workarounds.md#7-animation-scheduling-one-coalesced-next-frame-request),
[FRAME-REQUEST](../../decisions/FRAME-REQUEST.md)). Headless draws prove nothing about
compositor presentation; stale gallery captures need an on-screen re-check.

Stage IDs: PF-1, PF-2, PF-3
