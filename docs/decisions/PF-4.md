# PF-4: One codegen unit per module for tansy-gpui release builds

## Context

`paint::drain`'s release code flipped between two register allocations (151 and 178
stack reloads, frame 0x430 in both) after changes that `drain` never reaches. R-GPUI-45's
`Wake<K>` commit, which touched only `application.rs`, flipped it, and PF-3's spawned task
had done the same before. Per-pass LLVM dumps of `drain` (`-print-changed`, filtered to
`drain`) in the fast and slow builds were identical up to the first pre-link
`InlinerPass` on `drain`. There, five GPUI generic instances that `drain`'s inlined
helpers call were inlined pre-link in the slow build and stayed calls in the fast one:
`Bounds<Pixels>::intersect`, `Corners<Pixels>::all`,
`Corners<Pixels>::clamp_radii_for_quad_size`, `Edges<Pixels>::all` and
`Point<Pixels>::clone`. In the fast build they were inlined later, after ThinLTO
imported them.

These generics have no `#[inline]`, so rustc emits one shared instance of each,
placed in a unit named after its GPUI module. At 16 units the partitioner keeps merging
the smallest units into the sixteenth largest by inlined-item overlap. Code changes
anywhere in the crate change the sizes, and so which unit absorbs `gpui::geometry`. In
the fast build it landed elsewhere (base: unit 3, `drain` in 13). In the slow build it
landed in `drain`'s unit (both in 8), and the earlier inlining gave a different IR and
the worse allocation. Every other function `drain`'s pre-link inliner took was a local
copy or in `paint` itself, the same in both builds. The same mechanism moved `emit`:
GPUI's generic `Interactivity::paint` instance was inlined into it or not depending on
its unit. PF-3's spawned task is consistent with this mechanism, but that build was not
re-examined.

## Decision

- Release builds split tansy-gpui into one codegen unit per module
  (`[profile.release.package.tansy-gpui] codegen-units = 4096`, above the 249 units the
  crate has today). With more units allowed than modules, rustc merges none, so the unit
  that holds `paint` holds only `paint`'s items and the local copies they use. Every
  generic instance from another module is in another unit and is inlined, if at all, after
  ThinLTO import, whatever else changes.
- `emit` paints translucent text through an out-of-line `paint::translucent::paint`, so
  GPUI's `Interactivity::paint` is never inlined into `emit` at any unit count.

## Why

With the setting, `drain` was instruction-identical to the refactor base's fast
build (v3, c4f1aa8d) on base, on base plus R-GPUI-45's two commits (both 178 at 16
units), and on three synthetic changes elsewhere: a new spawned-task module in
`application.rs`, a second caller of the GPUI geometry generics in `hit.rs`, and a new
private function in `layout.rs`. `emit` was identical across all six of those builds. A
source-only fix cannot restore the fast code. Attributes can only make the geometry
calls local copies, which inlines them pre-link, and that is the slow state.
`#[inline(never)]` on `ParagraphState::hit`, the one callee whose declared attributes
differed between the units, left `drain` at 178.

## Consequences

- Nothing outside `paint.rs` can change `drain`'s or `emit`'s code. What remains:
  `paint.rs` itself, the bodies of their callees, and the toolchain.
- Every function in the crate loses pre-link inlining of other modules' code. It still
  gets ThinLTO's cross-module inlining. The binary grows by about 1.5%
  (render_timing 16.77 → 17.02 MB) because each unit carries its own copies of the
  `#[inline]` functions it uses. tansy-gpui's release compile was not slower in these
  builds (about 20 s for the lib).
- A crate with one unit (PLACE-1, and an accidental `--emit=llvm-ir` build here: frame
  0x410, 219 reloads) inlines everything early, the other extreme.
- `crates/tansy-gpui/scripts/paint-codegen.sh TARGET [REFERENCE]` prints `drain`'s and
  `emit`'s frame, stack reloads and size, plus the unit count, and says whether each
  function matches a reference build.
