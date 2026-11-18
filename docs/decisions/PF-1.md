# PF-1: Pin the paint loop's inlining by attribute, not by codegen-unit luck

## Context

TL-9 made focus frames about 5% slower; DP-4 added about 3% more and 11% on the
`views_1000` quiet frame, without touching the paint loop's path. Two causes were found.
GPUI's `Bounds::union` is generic with no `#[inline]`, so its one instance lives in
whichever codegen unit rustc picks; after DP-4 regrouped the units, `emit` called it and
`ClippedQuad::visible` once per painted quad. And TL-9 compiled each focusable node's
hit-record branch to two mask tests, two 16-byte bounds copies and up to two calls,
after which DP-4 cost focus frames a register spill with no source change in `drain`.

## Decision

- `paint::union` computes `Bounds::union` locally, bit-identical to GPUI's;
  `ClippedQuad::visible` is `#[inline]`.
- `HitIndex::push_view` (`#[inline(never)]`) is the loop's one call for a recorded View or
  Image, behind one mask test; its bodies `push_region` and `push_disabled` are
  `#[inline(always)]`.

## Why

The same source at 8 codegen units was already at base speed, so the cost was layout,
not logic. The local union took `views_1000` from 1.10 to about 1.00 × base and made the
fold identical at 8, 16 and 32 units; focus frames went from 1.06–1.08 to 0.985–0.989.
Plain `#[inline]` on the bodies left `push_region` out of line (1.12–1.13 × base).

## Consequences

- Code the loop reaches in other modules carries explicit inline attributes; the rules
  are in [paint loop](../gpui/components/paint-loop.md).
- Quiet sibling frames stayed about 2% above base at 16 units. The same source swings 5%
  between 8, 16 and 32 units, so no source change within the loop's rules removes that.
  32 units met every gate, but would be a workspace profile change and was not made.
