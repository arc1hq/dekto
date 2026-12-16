# Scroll indicators

ScrollViews, Lists and multiline TextInputs draw overlay indicator bars in Rust; with
the overlay scroller style they hide at rest as AppKit's knobs do. Visibility is
`retained/indicator.rs` (`Indicators`, owned by `retained::animation::Animations`),
geometry `retained/scroll.rs`, drawing `retained/paint.rs` (`shown_indicators`), the
hold timer `Surface::arm_indicator_timer` and the style read `crate::scroller::Preference`.

## Geometry and style

A bar is 6 pt thick (`INDICATOR_THICKNESS`, AppKit's overlay knob at rest, measured on
screen in TB-0 and CUA-1), inset 2 pt (`INDICATOR_INSET`) and at least 16 pt long
(`INDICATOR_MIN_LENGTH`). It has no hit region and no track.

With the overlay style (`NSScroller.preferredScrollerStyle == .overlay`: Show scroll bars
"When scrolling", or "Automatically" without a mouse) bars hide at rest. With "Always",
or where no style is reported (headless tests, other platforms), every overflowing bar is
drawn. `Preference` reads the style at startup and on every window activation, never per
frame. Dekto does not observe `NSPreferredScrollerStyleDidChangeNotification`, so a
change made while Dekto stays active applies at the next activation.

## Colour

A bar is `secondaryLabelColor`, as AppKit fills the knob of a scroll view with it (hue-5b): dark in
Light and light in Dark.

| Appearance | Knob                          | On the window's background     |
| ---------- | ----------------------------- | ------------------------------ |
| Light      | black at 127/255 (0x0000007F) | (128,128,128) on (255,255,255) |
| Dark       | white at 140/255 (0xFFFFFF8C) | (154,154,154) on (30,30,30)    |

- **How it was read.** Off screen, on macOS 27.2: a window that was never ordered in held an
  `NSScrollView`, `flashScrollers` showed its knob, whose layer fades in to an opacity of 1, and
  that layer was read. It is a plain fill in this colour, 6 pt across, with no rim. A plain
  scroll view, an `NSTextView` and an `NSTableView`, and both axes, all agree.
- **Increase Contrast.** The two high-contrast appearances, asked for by name, gave the same knob.
  The system setting itself was not turned on; a bar takes whatever it makes of the colour.
- **Not `drawKnob`.** Called by hand into a bitmap, `-[NSScroller drawKnob]` draws an older look:
  7 pt across, black or white at 128/255, with a 1 pt rim. A scroll view does not use it, and 6 pt
  is what TB-0 and CUA-1 measured on screen.
- **The appearance decides, not the content.** AppKit's knob stays black in a Light window over a
  scroll view, text view or table with a nearly black background. Only its `scrollerKnobStyle`
  changes that, and an app has to set it. Dekto's bar does the same and has no prop for it.
- **A change of appearance** turns the bars that show at once, as AppKit turns its knob. They keep
  their present alpha, their hold does not start again, and no commit takes part. The colour is one
  of the window's system colours ([appearance](appearance.md)), read when those are, and
  looked up only where a bar is recorded.

## Show, hold and fade

An offscreen probe of `NSScrollerImpPair` measured AppKit: a scroll shows the knob at
once; 0.5 s after the last scroll (or gesture end) it fades out over 0.25 s on an
S-shaped curve. Dekto matches it:

- An offset-moving scroll shows the bar and restarts a 500 ms hold (`HOLD`), then a
  250 ms fade (`FADE_OUT`, GPUI `ease_in_out`). Sources: wheel and trackpad (only
  containers that moved), focus, keyboard, placeholder and traversal reveals, list
  Home/End/Page keys, programmatic list scrolls (`place_list_scroll`), scroll requests
  of Views (`place_requested`), multiline caret reveals, and selection and reorder autoscroll.
- Anchoring, restores, clamps and `reset_list_offset` show nothing, as a content-size
  change shows no AppKit knob.
- An area that first appears (at launch, in a new window, or remounted) stays hidden
  until it scrolls. On screen AppKit showed no knob for a new scroll view or window in
  any of 7 tries (CUA-5), so Dekto has no flash or fade-in.
- The pointer over the 17 pt strip (`HOVER_STRIP`, AppKit's overlay scroller width on
  macOS 26) beside a shown or fading bar holds it; leaving restarts the hold. Hover is
  re-resolved on pointer moves and after each recording at a still pointer. A hidden bar
  ignores the pointer.
- Reduce Motion skips the fade.

## Cost

Only bars that are not hidden have state, a sparse map of `Shown` entries, so a window at
rest reads no clock for indicators, tests nothing on pointer moves, arms no timer and
requests no frame, from its first frame. `NodeState` and `ScrollState` carry no indicator
state. Alpha is a pure function of latest activity, hover and the frame clock, so a
rehover recording draws the same value and an occluded window catches up. One surface
timer waits out the hold; frames are requested only while an alpha moves.

`Indicators::scrolled` is the only source of entries and runs in event handlers,
prepaint autoscroll or layout, never inside a recording. The clock is read
(`begin_frame`, `Animations::ensure_clock`) before every recording while an entry exists,
and a clock-less sample is asserted unreachable. Entries the final recording did not draw
are dropped at `end_frame`. How paint passes scroll state here is codegen-sensitive; see
[paint loop](paint-loop.md).

## Known differences from AppKit

AppKit expands the knob and shows a track on hover, holds the knob while fingers rest
mid-gesture, and lets the knob be dragged; Dekto does none of these. With "Always", AppKit draws
its wider legacy scrollers in a track; Dekto keeps the bar above, in the same colour. Not checked on
screen: a knob on content-size change, hover reveal of a hidden knob, and AppKit's
Reduce Motion behaviour.

## Invariants

- A window at rest has no indicator state, reads no clock for it, arms no timer and
  requests no frame.
- Indicators run entirely in Rust, with no JS involvement.

Stage IDs: SC-1, SC-2, CUA-5, TB-0, CUA-1, hue-5b
