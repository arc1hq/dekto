# MENU-FIX2: Consume presses while the painted scope is stale

## Context

A commit can open or close a modal or blocking popover between two paints. Hit regions
are a frame old, so a pointer-down in that gap is resolved against old geometry. It
could light-dismiss a popover that is not drawn yet, or press a background control
through a layer that has just opened. Separately, MENU-S2 allowed an anchor inside a
later popover layer, so two popovers anchored inside each other formed a cycle that
kept both valid.

## Decision

- The element records the blocking layer each completed paint represented
  (`painted_blocking`). When the committed topmost blocking layer differs from it,
  `Renderer::consume_layer_press` consumes pointer-down whole, before composition,
  focus or pressed handling. Its release is consumed too. Surface release also checks
  the current scope.
- Anchors inside the same or a later popover layer, or inside an earlier invalid one,
  are invalid (`Renderer::anchor_layer_valid`). Validation runs in layer order over a
  layer-order map built once per commit.

## Why

The rejected option was to guess a light dismissal from the stale regions, which closes
or presses the wrong thing. Consuming the press costs at most one press in a one-frame
gap, while the new layer is not on screen yet. Ordered validation removes cycles
without recursive anchor walks: an anchor in a later layer is simply invalid, and each
anchor stays at most 256 parent steps with constant-time lookups. No timing was
measured for either rule; the evidence is the headless regressions that dispatch input
in the same GPUI update as the apply.

## Consequences

- `consume_layer_press` must keep running before every other pointer-down step.
- Key input needs no such guard, because pinned GPUI draws a dirty window before it
  routes a key.
- Mutual anchors invalidate both layers, post one `request_close` each per transition
  and stop width continuations. A submenu anchored in an earlier valid menu stays valid.
- Rules live in [popover](../gpui/components/popover.md) (committed scope, anchor
  validity) and [menu](../gpui/components/menu.md) (pointer highlight follows only hits
  inside the menu subtree).
