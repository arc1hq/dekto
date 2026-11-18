# TIP-T3: The tooltip is drawn outside the paint op list

## Context

The native tooltip box must draw above every root child and layer, under the window's
content mask only. The retained element paints through a recorded list of `PaintOp`s
that `emit` replays. The obvious design was a tooltip op at the end of that list.

## Decision

The tooltip is not a `PaintOp`. `Renderer::paint` calls `paint_tooltip` right after
`emit` returns, once `rehover` has settled ownership, and draws the box quad and the
memoised lines directly. A frame with no tooltip state pays one `Option` test; the
drawing body is out of line. A commit that changes a shown tooltip's text only sets a
stale flag; the next paint compares content and reshapes if needed.

## Why

Two op encodings were measured and rejected. An op holding an `Rc` of the shaped lines
gave every `PaintOp` drop glue, which made quiet 5k and 20k sibling frames about 7%
slower. A plain `Copy` op plus an extra `emit` parameter still made frames that repaint
text about 11% slower, in shapes with no tooltip. Dropping the memo on the commit path
put its drop glue there and made 20k-row list insert and remove frames 4–15% slower
(TIP-T3R2), so the commit sets a flag instead.

## Consequences

- `emit` and the op list must stay the same code whether or not a tooltip is shown.
- The tooltip records no hit region and is not a node.
- The memo lives in the `Shown` phase so every way out of it drops the shaping.
- Timing probes for tooltips live in their own example binary, `tooltip_timing`:
  compiled into `render_timing`, these shapes made an unrelated text row there bimodal.
- Rules live in [tooltip](../gpui/components/tooltip.md).
