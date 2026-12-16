# TL-5: Inactive-window style is a declared overlay that covers the press and the hover

## Context

AppKit dims toolbar text, symbols and the title while a window is not key; Dekto
greyed only the traffic lights. The dimming must follow key changes while JS is
blocked (invariant 7: such styles run in Rust from data JS declares once), and it must
fit the overlay merge, where each set field overrides the one before.

## Decision

Protocol v53 adds `inactive_style`, a partial Style overlay on View, Text (inline
spans included), TextInput and Image, with `hover_style`'s rules. It applies while the
node's window is not key (GPUI's `is_window_active`). Merge order:
`style`, `focus_style`, `hover_style`, `pressed_style`, `inactive_style`, then
`selected_style` and `drop_style` (`dekto_gpui::overlay::effective`, `overlay::field`;
documented on `dekto_core::Props`). `ToolbarItem` declares the measured inks with it.

## Why

The measured dimming is not one alpha (contrast falls to 0.40–0.43 of the key value in
Light, 0.28–0.40 in Dark), so each component declares a colour per scheme, and a key
window of the same app measured identical to an inactive app, so "not key" is the
signal. An inactive window shows no focus ring, so `focus_style` and `inactive_style`
never apply together.

Until hue-10 hover and press lay above the overlay. But a held look is written for the key
window: a filled button that Command-click holds in a window behind drew its accent face
under the dark title of the inactive look (desk-22). A plain click had the same for its
first frames, because GPUI hears the press before the window is key. Now the inactive look
covers both, face and title together, and the held look starts in the frame in which the
window is key. AppKit draws a held look of its own there, a little darker (a button 43/255
and not 36, a selected segment 70 and not 50). Dekto draws none, because that needs an
overlay for two states at once.

## Consequences

- `overlay::effective`, `overlay::field` and `overlay::own_cursor` keep this order. A
  `cursor` in the overlay applies to a hovered node like any overlay's.
- A field that both overlays set has the inactive value while the window is not key. The
  controls that do so are a filled `Button` and a selected segment.
- A node that declares a transition does not animate what a change of the key window
  changes: `Focus::key_changing` makes `Renderer::transition` snap it, so a face and the ink
  on it, which has no transition, change in one frame. A running animation that the change
  does not touch goes on.
- Paint never reports a node focused while the window is inactive.
- `Renderer::inactive_styled` indexes the declaring nodes at commit, from core's
  change bit (`NodeChange::inactive_style`, also set for a created node that declares
  one) and from destruction. `Renderer::window_active` restyles exactly those nodes and
  settles once; a window with none does no per-node work; nothing runs per frame.
- ActivityIndicator, Slider and Stepper have no `inactive_style`. Slider draws its fill as
  AppKit's ink itself while it is recorded (hue-5d, hue-10), as Stepper does its chevrons.
- Rules: [toolbar](../gpui/components/toolbar.md#inactive-dimming),
  [window](../gpui/components/window.md#activation), [protocol](../protocol.md#style-overlays).
