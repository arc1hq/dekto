# Slider

Core owns a Slider's live value (`Tree::slider_state`, changed only through
`Tree::set_slider_value`, which clamps, snaps and refuses a disabled slider).
`dekto_gpui::retained::slider` holds the geometry, pointer drag, keys and adjustments
(its module doc states the geometry); the focus ring is `Ring::CONTROL` of
[focus](focus.md#the-focus-ring) round the thumb's capsule;
`retained::paint::native::record_slider` draws it. JS declares it once and never runs per frame.

## Paint

Track, fill, thumb and focus ring are ordinary quads (`slider::quads`) between the
background and border, at the live value, under the clip in effect; a value change needs
a frame but no layout or restyle. A slider whose content box has no area records nothing.

The shapes are NSSlider's, drawn off screen on macOS 27.2 at its four sizes (hue-11), and
all lie inside the content box:

| Part  | Shape                                                                          |
| ----- | ------------------------------------------------------------------------------ |
| Thumb | a capsule as high as the box and 4 pt wider than high, without a line: 20 × 16 |
| Track | 6 pt thick with round ends, as wide as the box, centred on its height          |
| Fill  | the track's shape from its left end to the thumb's centre                      |

The thumb's centre travels the box's width less one thumb, so the thumb meets the box's edges
at both ends, and a press or a drag in the last half thumb of either end gives exactly the
bound. At the minimum the fill lies whole under the thumb. A box narrower than a thumb makes
the thumb as wide as itself, and one lower than 6 pt the track as high as itself. Without a
`style.height` JS gives 16 pt, NSSlider's regular size; `height: 20` gives its large size, a 24
× 20 thumb. The 6 pt were measured at the regular size only.

The thumb's edge is two shadows, black, the same in both appearances, when the window is not
key and when the slider is disabled: a wide one at 0.095 with a blur of 10, 2.5 pt down, and
over it a tight one at 0.075 with a blur of 1.75, 1 pt down. desk-23, a look at the controls
beside AppKit's on a screen (macOS 27.2), fitted them to NSSlider and NSSwitch: within 20 pt of
the thumb they differ from NSSlider's picture by 0.70 grey levels of 255 (rms), where the one
shadow of before (0.15, 3 and 1) differed by 1.70. They are constants of `slider.rs`, and the
Switch's thumb declares the same ([button](button.md#shapes)). They are no node's style, so they
have an op of their own, `PaintOp::ThumbShadows`, between the fill and the thumb
(`shadow::paint_thumb_shadows`), which ends a quad run as every shadow does: each slider drawn
costs one more draw batch, as with one shadow, since GPUI draws neighbouring shadows together.
They are no part of `Nodes::shadow_reach`, so a slider that lies less than 2.5 pt above a clip
casts nothing into it.

The track, fill and thumb colours each take one colour, a pair or a system colour's name,
resolved for the window while the quads are recorded (HUE-1). An undeclared fill is
`"accent"` (`SliderProps::DEFAULT_FILL_COLOR`); the ring is the system's colour whatever the fill. An undeclared track is
NSSlider's, black at 25/255 in Light and white at 25/255 in Dark
(`SliderProps::DEFAULT_TRACK_COLOR`): 230 on white and 52 on the 30 window, as desk-22 read
AppKit's in Dark, where the opaque grey 200 of before was the brightest thing in the control
(hue-10).

In a window that is not key the fill is grey whatever its declared colour, and there is no
focus ring (hue-5d). `record_slider` reads the window's key state while it records, so a key
change costs a repaint: no batch, event or layout. hue-5d drew NSSlider off screen on macOS
27.2, key and not key: the fill goes from the accent, or from an app's `trackFillColor`, to
label ink at 36/255 over the track (58/255 in all), the same with and without tick marks; the
track and the white thumb do not change. Dekto draws that ink over its default track, 197 on
white and 81 on the 30 window (hue-10). Over a track of the app's own (`track_color`) it draws an
opaque grey 170 in both appearances instead: NSSlider takes no such colour, and over a light
track in Dark the ink could not be told from the track. 170 is NSProgressIndicator's own grey.

A disabled slider's fill is a fainter grey, whatever its tint, and it has no focus ring; the
track and the thumb stay as they are. It is the same ink at 13/255 over the default track,
37/255 in all, 218 on white and 63 on the 30 window, as NSSlider draws it in a key window. In
a window that is not key NSSlider's is 42/255 in all, 5 levels away, and Dekto's stays. Over a
track of the app's own it is the opaque grey 170 of an inactive one, so there the two look the
same.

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
