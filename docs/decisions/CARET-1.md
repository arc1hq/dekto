# CARET-1: the caret toggles at half opacity instead of ramping

## Context

AppKit's insertion point (macOS 26, `NSTextInsertionIndicator`) blinks with a repeating
Core Animation group: each segment ramps opacity in four 37.5 ms steps and then holds. In
Dekto every visible caret change is a window repaint driven from Rust by a timer, and
invariant 7 forbids per-frame JS.

## Decision

The caret is either drawn or not. It switches where AppKit's ramp crosses half opacity,
`min(75 ms, segment / 2)` into each segment, so one blink cycle costs two repaints. The
phase is computed from the executor clock and an (input, edit revision) restart key. The
surface holds at most one timer, armed for the next toggle, and its wake only requests a
frame.

Alternatives rejected:

- Drawing the four-step ramp: eight repaints a second instead of two.
- A steady caret, the earlier behaviour: visibly unlike every AppKit field.

## Why

The half-opacity switch matches AppKit's on-screen duty cycle. With the default 650 / 350
ms periods the caret is hidden 35% of the time, and an on-screen capture showed 5 of 14
frames with no caret. A toggle shapes, lays out and measures nothing, so its cost is one
quiet frame.

## Consequences

- `retained::input_caret` keeps the phase arithmetic and `Surface::arm_caret_timer` keeps
  one replaceable task. A blink must stay layout-free, batch-free and JS-free, and must
  never move caret geometry or IME rectangles.
- The fade-in on regaining key and AppKit's ~50 ms restart latency are not reproduced.
- The user's blink periods and "Prefer non-blinking" (CARET-1b) feed the same phase.
  "Prefer non-blinking" has no AppKit or Objective-C accessor; it is declared only in
  `AXSettings.h` (macOS 15+), and a static link would fail to launch before macOS 15. So
  `non_blinking` loads `Accessibility.framework` with `dlopen` and resolves the function
  and its notification name with `dlsym`. A missing symbol reads as "blink". It is
  `dekto-gpui`'s second allowlisted unsafe module, after `quit_event`.
- The rules live in [text input](../gpui/components/text-input.md#blink).
