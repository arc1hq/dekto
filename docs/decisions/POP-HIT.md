# POP-HIT: A passive popover records a plain occluding box

## Context

A passive popover (`navigation: "none"`, the ComboBox popup) recorded no hit region,
and its rows (plain Views and Text) record none of their own. Every hit query over the
popup resolved to what was painted beneath it. A row over a TextInput made
`Renderer::list_press_target` refuse the press (no highlight, no `row_action`, the popup
stayed open), and a row over a Button pressed the Button (CUA-5 C5-1).

## Decision

`place_popover` records the passive popover's snapped placed box with
`HitIndex::passive_popover_box`, right before the popover's own visit: an ordinary
occluding region (`Role::Plain`, no press) whose node is the popover, plus a
`WheelBarrier` that stops wheel input inside the box from reaching scroll containers
painted before it.

## Why

Two alternatives were rejected:

- `Role::PopoverBox`, the blocking popover's box role. `consume_layer_press` absorbs
  presses on it, which would swallow row presses, and it implies a focus scope a
  passive popup must not have.
- The modal's window-wide `scroll_floor`. It would stop wheel input everywhere, not
  only over the popup.

A plain region gives the popup the hit behaviour of an opaque surface and nothing else.
A row with no region resolves through `scroll_chain` to its list, which the popover
encloses, so row presses work over any content. The change was not timed; its cost is
one region and one barrier per shown passive popover per frame, on the cold
`place_popover` path.

## Consequences

- Hover, cursor, tooltip owner, file-drop target, presses, context-menu presses and
  window-drag claims stop at the box. Light dismissal still uses painted geometry
  (`Renderer::passive_outside_press`).
- A passive popup above a blocking popover is not that popover's outside.
- The barrier vector is cleared every frame.
- Rules: [popover](../gpui/components/popover.md#hit-occlusion). Tests:
  `tests/popover_hit.rs`.
