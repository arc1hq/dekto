# TL-5: Inactive-window style is a declared overlay, merged just above `style`

## Context

AppKit dims toolbar text, symbols and the title while a window is not key; Dekto
greyed only the traffic lights. The dimming must follow key changes while JS is
blocked (invariant 7: such styles run in Rust from data JS declares once), and it must
fit the overlay merge, where each set field overrides the one before.

## Decision

Protocol v53 adds `inactive_style`, a partial Style overlay on View, Text (inline
spans included), TextInput and Image, with `hover_style`'s rules. It applies while the
node's window is not key (GPUI's `is_window_active`). Merge order:
`style`, `inactive_style`, `focus_style`, `hover_style`, `pressed_style`, then
`selected_style` and `drop_style` (`dekto_gpui::overlay::effective`, `overlay::field`;
documented on `dekto_core::Props`). `ToolbarItem` declares the measured inks with it.

## Why

The measured dimming is not one alpha (contrast falls to 0.40–0.43 of the key value in
Light, 0.28–0.40 in Dark), so each component declares a colour per scheme, and a key
window of the same app measured identical to an inactive app, so "not key" is the
signal. An inactive window shows no focus ring, so `focus_style` and `inactive_style`
never apply together; hover and press still draw over the dimmed look, as AppKit's
tracking does, so they sit above it.

## Consequences

- `overlay::effective`, `overlay::field` and `overlay::own_cursor` keep this order. A
  `cursor` in the overlay applies to a hovered node like any overlay's.
- Paint never reports a node focused while the window is inactive.
- `Renderer::inactive_styled` indexes the declaring nodes at commit, from core's
  change bit (`NodeChange::inactive_style`, also set for a created node that declares
  one) and from destruction. `Renderer::window_active` restyles exactly those nodes and
  settles once; a window with none does no per-node work; nothing runs per frame.
- ActivityIndicator, Slider and Stepper have no `inactive_style`. Slider greys its fill itself while it is
  recorded (hue-5d), as Stepper does its chevrons.
- Rules: [toolbar](../gpui/components/toolbar.md#inactive-dimming),
  [window](../gpui/components/window.md#activation), [protocol](../protocol.md#style-overlays).
