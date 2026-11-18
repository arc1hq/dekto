# PF-3: Spawn the caret-settings task from its own module

## Context

CARET-1b made focus and held-Stepper frames about 5% and quiet sibling frames about 4%
slower, with `paint::drain`'s source and callees unchanged. One-change release builds at
16 codegen units traced it to the task `install_selection_colors` spawns, which runs
only at install and on a non-blinking notification, never in a measured frame. Spawned
inline, it moved `drain` into a different codegen unit, and the allocator spilled more of
the per-node loop (151 to 178 stack reloads). None of the functions that differed
between the units is one `drain` calls; the LLVM mechanism was not identified.

## Decision

Spawn the task from `selection_colors::caret_changes::watch`, a nested module with the
same body. A free function in the same module, with or without `#[inline(never)]`, did
not help.

## Why

`drain` then is instruction-identical to the base build's, and on CARET-1b itself focus
frames measured 0.988–1.003 × base.

## Consequences

- Any change can regroup the units again; the `drain` reload count against the base build
  is the cheap check
  ([paint loop](../gpui/components/paint-loop.md#codegen-unit-sensitivity)).
- On the later TL-5 base the fix left 1–2% on focus and 2–3% on held rows although
  `drain` and `emit` matched the fast builds. TL-5 adds an 8-byte `inactive_style`
  overlay to every node's props and one more overlay check; the rest was not attributed.
