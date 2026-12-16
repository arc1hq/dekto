# Slider

Core owns a Slider's live value (`Tree::slider_state`, changed only through
`Tree::set_slider_value`, which clamps, snaps and refuses a disabled slider).
`dekto_gpui::retained::slider` holds the geometry, pointer drag, keys and adjustments
(its module doc states the geometry and focus ring);
`retained::paint::native::record_slider` draws it. JS declares it once and never runs per frame.

## Paint

Track, fill, thumb and focus ring are ordinary quads (`slider::quads`) between the
background and border, at the live value, under the clip in effect; a value change needs
a frame but no layout or restyle. A part with no area is not recorded (a slider at its
minimum draws no fill), since the scene drops a quad whose clipped, device-snapped bounds
are empty (crates/gpui/src/window.rs:4934; crates/gpui/src/scene.rs:87).

The track, fill and thumb colours each take one colour, a pair or a system colour's name,
resolved for the window while the quads are recorded (HUE-1). An undeclared fill, and with
it the focus ring, is `"accent"` (`SliderProps::DEFAULT_FILL_COLOR`).

## Pointer drag

A primary press on an enabled slider starts a drag, posts `slide_start` when subscribed
and jumps the value to the pointer; each held move maps x onto the track, clamped to its
ends. Any release posts `slide_end` exactly when the drag posted `slide_start`, and
`SurfaceElement::paint`'s up listener delivers it before any press the same release
completes. A slider destroyed, detached or hidden mid-drag ends the drag silently.

No GPUI drag API is needed: AppKit keeps sending `mouseDragged:` to the pressed view,
even outside the window, as a `MouseMoveEvent` with `pressed_button` set
(crates/gpui_macos/src/events.rs:298), and `Window::dispatch_mouse_event` calls every
mouse listener regardless of hit testing (crates/gpui/src/window.rs:6215). Real capture
outside the window has been exercised only headless (`simulate_mouse_*`).

## Keys

The key router (`retained/focus/keys.rs`) calls `Renderer::slider_key` in its value stage,
after queueing the key's own events and only when no navigation handler consumed the key, so JS sees `key_down` before the value it caused; repeats adjust
too. Right/Up and Left/Down move one step (`slider::small_step`: the step, or 1% of the
range when continuous), PageUp/PageDown one page (`slider::page_step`: 10% of the range
rounded to whole steps, at least one; also the published jump), Home/End to the ends. A
key held with Control, Option, Command or Function is left alone (GPUI reports no
Function modifier for these keys, crates/gpui_macos/src/events.rs:361); Shift is
ignored. Keys and assistive adjustment post `value_change` only; `slide_*` stay
pointer-only.

## Accessibility

`Window::on_a11y_action` passes each listener the request's `Option<&ActionData>`
(crates/gpui/src/window.rs:7314; crates/gpui/src/window.rs:7332);
each listener runs `application::accessibility_request`, which decodes it: on a slider
`SetValue` acts only on `ActionData::NumericValue` (`AccessibilityAction::request`; a
string value is a TextInput's text set). The pinned adapter
(accesskit_macos-0.26.3/src/node.rs) sends a number as `NumericValue` (:556), offers
`AXIncrement`, `AXDecrement` and a settable value only for advertised actions (:1216,
:1238), and reads `AXValue` from `numeric_value` when there is no string value (:335). A
slider never advertises Click, so no `AXPress` is sent (:668) and GPUI's synthetic
click fallback (crates/gpui/src/window.rs:7350) cannot jump the value.

A native value change moves neither the tree revision nor the layout, so it calls
`Renderer::a11y_values_changed`; the next quiet frame's `SharedSnapshot::build` rewrites
the published numeric values in place (`refresh_native_values` via `Rc::make_mut`)
instead of rebuilding. A focused slider in an unrealized list row is published
(`retained::a11y::lists`) with its role but no values or adjust actions. Real VoiceOver
adjustment has not been exercised.

Stage IDs: none
