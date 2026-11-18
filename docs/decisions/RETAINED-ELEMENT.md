# RETAINED-ELEMENT: one retained custom element draws each window

## Context

GPUI's own model rebuilds an element tree every frame. Its cached views
(`AnyView::cached`) need a definite size, and invalidating the root rebuilt everything:
about 8.5 ms at 5,000 nodes and 40 ms at 20,000, far above a one-node update budget.

## Decision

`tansy-gpui` draws the whole Tansy tree through one custom GPUI `Element`
(`tansy_gpui::retained::element`) that keeps a persistent Taffy tree with dirty tracking,
paints quads, text and images directly (`Window::paint_layer` where geometry does not
overlap), and does its own hit testing, clipping and culling. `tansy-core` reports what
each batch changed: `tansy_core::Tree::apply` returns a `ChangeSet` (live node changes
plus destroyed ids), with no GPUI or Taffy type in it. GPUI is still used below the
element level: focus handles, the input handler and IME, AccessKit synthetic children,
the image atlas, cursor and hitbox APIs.

## Why

With a persistent layout a one-node update measured 0.1–0.7 ms at 5,000 nodes even when
the change moved nearly every node, and `paint_layer` cut 5,000 quads from 1.8 ms to
0.2 ms. The old recursive div renderer was kept as a test-only oracle, and the retained
renderer was accepted only after differential tests and byte-identical screenshots.

## Consequences

- The recursive div renderer lives on only in `tansy_gpui::tests::legacy`, as the oracle
  for differential tests.
- Tansy reimplements what GPUI's div gives for free (scrolling, lists, hover styles), all
  in Rust and driven by data JS declares once (AGENTS.md invariant 7).
- The paint loop is performance-critical and codegen-sensitive: see
  [paint-loop](../gpui/components/paint-loop.md).
- GPUI behaviour Tansy mirrors or depends on is listed in
  [workarounds](../gpui/workarounds.md) (for example §9 scene ordering, §10 rounding and
  clipping).
