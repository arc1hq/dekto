# Paint loop

`dekto_gpui::retained::paint` records a frame by popping `Visit`s off one stack in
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
rare per-kind branches stay in `record_node`. `Context`, `Visit`, `NodeState` and
`PaintOp` stay 28, 40, 232 and 200 bytes (test
`paint::sticky_optimization_preserves_hot_record_sizes`).

## Shadows

A node's drop shadow (v64) costs the loop one test of `Decoration::shadow`, a flag in the
decoration's padding: the shadow itself lives beside the node arena
(`nodes::shadow::Shadows`), so the decoration `drain` copies per node grows from 80 to
84 bytes, not by a whole shadow, and `NodeState` stays 232. A
flagged node calls the out-of-line `record_shadow` before its background, which queues a
`PaintOp::Shadow`; `emit` paints it through the out-of-line `paint_shadow`, inside the
node's clip and outside any layer. As its own op it ends the quad run before it, as an
image does, so it takes an order above every quad it overlaps that was drawn earlier;
inside a run's layer it would share the run's order, and GPUI draws a shadow before
every quad of its own order ([workarounds §9](../workarounds.md#9-quad-run-layers-depend-on-scene-ordering)).

Culling grows every clip by the largest shadow offset in the window
(`Nodes::shadow_reach`, read once per recording into `Traversal::shadow_reach`), so a
node outside a clip whose moved shadow box meets it is visited. Growing the clip moves
every child extent alike, so the binary search and `ChildOrder` are untouched; with no
shadow the reach is zero and a frame visits and reads exactly what it did before. The
reach is a counted multiset of each shadow's larger offset, updated where a node's
decoration is written (`Nodes::decorate`) and where its state is removed, so it shrinks
when the largest shadow goes. One shadow anywhere widens every clip by its offset, at
most `MAX_SHADOW_OFFSET` (1,024 pt). Blur is not counted: GPUI culls a shadow whose moved
box misses the content mask whatever its blur (`Scene::insert_primitive`).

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

Release builds split dekto-gpui into one codegen unit per module
(`[profile.release.package.dekto-gpui] codegen-units` in the root `Cargo.toml`, set above
the crate's module count), so rustc merges no units ([PF-4](../../decisions/PF-4.md)). At
the default 16 units, code added anywhere regrouped them and moved GPUI's generic
instances, which have no `#[inline]`, into or out of `drain`'s unit. That decided whether
they were inlined before or after ThinLTO, and `drain` switched between 151 and 178 stack
reloads with no change to its source. With no merging, only `paint.rs`, its callees'
bodies and the toolchain can change `drain`'s and `emit`'s code. Paint's child modules
(`paint/decoration.rs`, `layers.rs`, `native.rs`, `preview.rs`, `shadow.rs`, `sticky.rs`) are units of
their own, so every function there that `drain`, `record_node`, `emit` or
`visit_clipping` calls directly, or through an `#[inline]` function, carries an explicit
attribute: `background`, `border`, `strokes`, `radii`, `image_radii`, `indicator` and
`record_decoration` are `#[inline]`, the others `#[inline(never)]`. Functions with no attribute there
(`record_slider`, `record_chrome`, `place_sheet`, `place_popover`) are called only from
an `#[inline(never)]` function in their own module.

The decoration quad builders stay in `paint/decoration.rs` with `#[inline]`. pf-6 timed
the alternatives in release against 563ea224 (before the split) and 2454b054: moving them
back into `paint.rs` with `background` out of line cost the 5,000-node reflow paint-only
and no-change rows 3.6–4.1 % without lowering the focus rows' median; with `background`
keeping its hint the moved builders gave a `drain` instruction-identical to the one in
place; taking `background`, `radii` or `record_decoration` out of line was no better or
slower (`record_decoration` out of line: focus 1.15, with the smallest frame and the
fewest stack reloads of any arm, so reload counts do not predict these rows). At 2454b054
the focus rows are 1.01–1.03 of 563ea224 in default mode, but 1.02–1.06 over
`--focus-only` processes: the build is a per-process mixture, with about 11 of 30
processes in a slow state (0.089 against 0.085 ms at 5,000 nodes) where 563ea224 had 1 of
30; moving the builders back removed the slow processes but raised the median. The
`siblings` paint-only, no-change and first-mount rows are 1.02–1.04, and the 20,000-node
list middle insert and remove about 1.02. `drain`'s layouts trade focus against siblings,
and per-side borders and shadows add real per-node work; these costs are accepted.

To show a change left them alone, build release before and after and run
`crates/dekto-gpui/scripts/paint-codegen.sh AFTER_TARGET BEFORE_TARGET`. It prints frame
size, stack reloads (`ldr`/`ldur` from `[sp]`) and instruction count for both functions,
and whether each is identical. If they moved, time the focus, held-Stepper, siblings and
`views_1000` rows of `crates/dekto-gpui/examples/render_timing/` interleaved against the
base. Keep the unit setting above the module count, which the script also prints. Once
modules outnumber it, rustc merges again and the draw returns.

Where `drain` lands matters as well as what it contains. Two builds with an
instruction-identical `drain` ran the focus frames about 9 % apart because its start
address modulo 64 differed, and an unrelated edit could draw the slow residue. Every
function is therefore aligned to 64 bytes ([PF-5](../../decisions/PF-5.md),
`.cargo/config.toml`), and `paint-codegen.sh` prints each function's `start-mod-64`
(expected 0) and compares instructions with trailing alignment padding ignored. A single
slow focus round in an A/B can still come from the ASLR slide, which varies per process;
judge focus rows over many processes, not one.

Translucent text paints through the out-of-line `translucent::paint`, so GPUI's
generic `Interactivity::paint`, which has no `#[inline]`, is never inlined into `emit`.
Inlined, it grew `emit`'s frame for a branch only translucent text takes.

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

Stage IDs: PF-1, PF-2, PF-3, PF-4
