# Stepper

The numeric Stepper: an arrows-only control drawn like `NSStepper`, with native press,
repeat, keys and accessibility actions. Core holds its props and value
(`dekto_core::StepperProps`, `Tree::adjust_stepper`). The renderer side is
`retained/stepper.rs` (hold, geometry, chrome; chevron shapes in `retained/chevron.rs`), `layout::stepper_intrinsic`,
`paint::native::record_stepper` and `selection_colors::StepperColors`. A Stepper with `date`
set is a date field ([date picker](date-picker.md)); it shares the hold, chrome and
colours below.

## Size

A Stepper whose style leaves width or height auto takes the native `NSStepper` frame on
that axis: 20 × 26 pt after `sizeToFit` (ST-0 probe; `layout::STEPPER_WIDTH`,
`STEPPER_HEIGHT`), rounded to device pixels as declared points are.
`layout::stepper_intrinsic` writes it into the converted Taffy style at restyle. A
declared side wins, and min and max still clamp. It is a definite size, not a measure:
no text measure runs, and a column parent does not stretch it. On an auto axis the
native frame is also the minimum size unless the style declares one, so flex pressure
never shrinks the control below 20 × 26, as `NSStepper` never shrinks.

## Press, repeat and keys

The renderer owns one arrow hold (`stepper::Hold`) and exposes its generation and
deadline to a single cancellable Surface timer. Press-down adjusts at once; the first
repeat comes after 500 ms and later ones every 100 ms, on the executor clock, and late
wakes never catch up. Leaving the arrow pauses value edits and keeps the half that was
pressed. A held arrow stops repeating once a step can no longer change the value (core's
`StepperProps::repeatable`). Input and timer handlers notify changed frames and post the
latest value snapshots without waiting on JS. A configuration patch cancels the hold
after it applies, equal patches included; controlled value requests keep the cadence.
Moving focus away stops the hold (`stop_stepper`). Paint reads `stepper_pressed_half`
and `stepper_geometry`. Accessibility calls `adjust_stepper` with a core direction and
notifies on a changed result.

## Paint

`nodes::Interest::STEPPER` is one bit of the `NATIVE` mask, and `record_native` calls
the out-of-line (`#[inline(never)]`) `record_stepper` ([paint loop](paint-loop.md#native-content)). The
traversal holds the held Stepper and the half `stepper_pressed_half` reports (endpoint
stops included, paused-outside excluded). Each visible Stepper records, between its
declared background and border and under its clip:

1. The face, rounded 5 pt (`stepper::CORNER`, measured at 2x from the ST-0 capture).
2. A dimmed half, if exactly one half is dimmed (see [Unavailable arrows](#unavailable-arrows)).
3. Either the pressed half or the idle divider line. There is at most one pressed-half
   fill, and the divider is hidden while a half is pressed, as AppKit hides it.
4. The chevrons, as `PaintOp::Path`s.
5. The focus ring.

The halves split at the device-rounded middle of the whole face, the same split
pointer hits use (`stepper::split`, through `stepper_geometry`). So a Stepper cut by its
scroll box or the window keeps every part in its place, only clipped, and a press on the
part that shows does what is drawn there (hue-15). The divider belongs to the Down half:
1 pt thick, at least one device pixel (`DIVIDER`), inset 3 pt from each side of the face
(`DIVIDER_INSET`); it straddles the split at 2x and sits below it at 1x. There is no border (the captures show none) and no
hover look (AppKit draws none on the arrows). A zero-area or fully clipped Stepper
records nothing. Common hover, pressed and focus overlays still restyle the whole leaf.

### Chevrons

Each chevron is a constant-width stroke fitted to the 2x ST-7 focus captures:
centre-line arms 5 pt across and 5 pt down at 45 degrees (`CHEVRON_REACH`,
`CHEVRON_DROP`) from an apex 2.25 pt from its half's centre towards where it points
(`CHEVRON_APEX`), 1.6 pt wide (`CHEVRON_RADIUS` 0.8 is half of it), meeting in a mitre
and ending in round caps, 11.6 pt across and centred on device pixels in its half. Each
arm is two triangles plus a four-triangle cap fan (`CAP`), twelve non-overlapping
triangles per chevron, so the path size is fixed and a translucent ink stays even. Both
chevrons share one path when they share an ink; only a dimmed arrow splits them. The
constants and the mitre-joined builder live in `retained::chevron`, cached with the
other chevron templates.

Through GPUI's 4x MSAA raster the numeric chevron inks exactly 26.875 pt² at 2x against
`NSStepper`'s 25.6–25.7 (CUA-5 captures and an offscreen probe), within the 6% bar, so
the ST-7 shape stays; the `retained::stepper` MSAA tests pin that number. A date
field's chevrons use a thinner stroke ([date picker](date-picker.md#arrows-and-chevrons)).

### Focus ring

Focus-visible draws a ring from 3 pt outside the frame to 0.5 pt inside it (`Ring::CONTROL` in
`paint/focus_ring.rs`, the numbers every control shares): 3.5 pt wide, outer corner radius 8 pt, in
`keyboardFocusIndicatorColor`. The captures tint the face's outermost device pixel,
which is why the ring overlaps the face. A nonempty `focus_style` replaces the ring, as
it does on a Slider. Pointer focus alone draws no ring.

## Unavailable arrows

At a bound of a non-wrapping Stepper AppKit dims the arrow that cannot act, and so does
Dekto (`stepper::Unavailable::of`): an arrow is unavailable while one step would not
change the live value (core's `repeatable` is false for it). At the minimum the Down
half, and at the maximum the Up half, takes the disabled face and ink, and the divider
takes the disabled colour on that half's side of the split. The face is then drawn as
two non-overlapping halves, so inherited opacity never stacks one face colour on the
other. Paint reads the live value each frame, so any pointer, key, assistive or
held-repeat step and any JS value request dims or restores the arrow in the frame it
requests, and no input path invalidates the dimming. A wrapping Stepper and a date
Stepper never dim an arrow. Pressing an unavailable half still shows the pressed fill;
no native capture shows that state. A disabled Stepper draws the measured disabled
colours (ST-7 captures), not an alpha: a lighter face, divider and ink, with no pressed
half and no ring.

## Inactive window

While the window is inactive, an enabled, available chevron takes
`StepperColors::inactive_ink`: Light 118, Dark 161 (CUA-3 C3-3, CUA-4 C4-1). On screen
`NSStepper` at both sizes goes 36 → 118 in Light and 223 → 161 in Dark when its window
resigns key, as the first-responder `NSDatePicker` does. A disabled or unavailable
chevron keeps the disabled ink, a combination no capture measured. The surface's
activation observer already notifies, so the next frame repaints with no JS batch.

The first click on a Stepper behind steps it and, held, repeats, as `NSStepper` accepts it
([the first click](window.md#the-first-click), hue-13). So neither the press nor a running hold
asks whether the window is key; a window that goes behind stops the hold when it does.

## Colours

`SelectionColors::stepper` (`StepperColors`) rides the selection-colour appearance lane
and holds raw sRGB samples from the 2x captures for the window's appearance:

| Member             | Light   | Dark    | Use                                                               |
| ------------------ | ------- | ------- | ----------------------------------------------------------------- |
| `face`             | #ECECEC | #2F2F2F | control face                                                      |
| `pressed`          | #D5D5D5 | #434343 | pressed half and idle divider                                     |
| `ink`              | #242424 | #DFDFDF | chevrons                                                          |
| `disabled_face`    | #F5F5F5 | #262626 | disabled control, unavailable half                                |
| `disabled_divider` | #DDDDDD | #3B3B3B | divider across a disabled or unavailable half                     |
| `disabled_ink`     | #B6B6B6 | #5C5C5C | disabled or unavailable chevron                                   |
| `inactive_ink`     | 118     | 161     | enabled chevron in an inactive window (grey levels)               |
| `ring`             | system  | system  | `keyboardFocusIndicatorColor`, in the window's drawing appearance |

The Light ring fallback composites over white to the probe's #95B3F6 at alpha 0.5. The
date field's `bezel` and `bezel_border` live in the same struct
([date picker](date-picker.md#bezel)). Paint only reads these; an appearance change
re-resolves them and redraws with no other input. High-contrast variants were not
measured.

## Accessibility

The Stepper publishes one `SpinButton`, which the macOS adapter maps to
`AXIncrementor`, with no accessible children: native `NSStepper` exposes two arrow
children, and Dekto deliberately publishes one node. The name comes from
`accessibilityLabel`. Explicit role and `none` overrides still work, and overriding the
role can remove the incrementor semantics. The node publishes the native numeric value,
minimum, maximum and step, the disabled state and the ordinary focus metadata, with no
string value shadowing the number; native state wins over `accessibilityValue`.
AccessKit 0.24.1 has `numeric_value_step`, but accesskit_macos 0.26.3 does not map it
to an AX step attribute, so no particular spoken increment is promised.

An enabled Stepper advertises Increment and Decrement, plus Focus and ScrollIntoView
where ordinary policy permits, and never Click or SetValue. Each assistive increment or
decrement takes the same core adjustment, event and cache path as pointer and key
input: one adjustment, only `value_change` (`sync` false when subscribed or
controlled), no focus move and no repeat session. The Surface requests a frame when the
action changes state. Delayed requests revalidate live identity, visibility,
accessibility visibility and modal scope; disabled, detached, removed or blocked
targets do nothing. An unsupported SetValue does nothing, yet on macOS
`AXValueSettable` still reads true and an assistive value write returns success without
changing the value (the adapter and AppKit settable-query mismatch described for
TextInputs in [workarounds](../workarounds.md#4-focus-host-div-and-synthetic-accesskit-hierarchy)).
A disabled Stepper advertises no Increment or Decrement but still advertises
`AXScrollToVisible`, because disabled nodes keep the ordinary ScrollIntoView of any node
with a scrolling ancestor, which the macOS adapter offers as that action
(`accesskit_macos-0.26.3/src/node.rs:1184`).

Native edits refresh cached numeric entries without a tree revision or layout change,
including mounted controls published from estimated List rows. A row's content summary
excludes a nested Stepper's label. Realised bounds use the same clipped, presented
geometry as arrow hit testing, including scrolling, sticky placement and sheets. No
Stepper is invented for an unmounted placeholder row.

## Invariants

- No Stepper work runs in render, prepaint or paint other than recording; repeat runs
  on one Surface timer, never per frame.
- Pointer, key, held-repeat and assistive steps all work while JS is blocked.
- A value change does no style, layout or text work.
- An idle Stepper's clock draws and queues no frame. `render_timing -- --stepper-only`
  (1,000 idle Steppers, one held Stepper over 5,000 siblings) fails the run otherwise.
  Its leaves keep their full frames: leaves that shrink until they overlap make GPUI's
  scene bounds tree far slower.

Not verified on screen: VoiceOver recognition and speech, bound announcements, and
whether VoiceOver needs the two arrow children `NSStepper` exposes (ST-7).

Stage IDs: ST-0, ST-4, ST-5, ST-7, C3-3, C4-1, CUA-3, CUA-4, CUA-5, DP-FIX-3, DP-FIX-5, DP-FIX-7, hue-13
