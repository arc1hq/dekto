# FRAME-REQUEST: Frame demand is requested once per source per drawn frame

## Context

GPUI's only next-frame hook is `Window::request_animation_frame`
(crates/gpui/src/window.rs:2942). Each call pushes one `on_next_frame` callback that
notifies the view (crates/gpui/src/window.rs:2922); GPUI does not coalesce. Tansy draws one custom element
over tens of thousands of nodes, so asking per node (per spinner, per transition, per
measured row) would queue thousands of callbacks a frame.

## Decision

Every frame-demand source decides once per drawn frame, from frame-level state, and asks
at most once: native animation demand at the end of `Renderer::paint`
(`Animations::request_frame`: the final recording drew motion and reduce motion is off),
measured-list continuation at the end of `Renderer::layout` (guarded by
`list::Measurement::continuation`, once per measurement frame), and the bounded layout
completions (table first mirror, capped split resolution per container, popover
placement retry, text and reorder autoscroll). Only the final recording of a frame
decides animation demand; idle storage reads no clock and requests nothing.

## Why

Frame demand then stays O(1) in the number of animated nodes. A JS-free surface animates
with zero style or layout writes, and hidden, culled or detached nodes stop requesting
without any per-node bookkeeping. Layout continuation is not decorative, so it ignores
reduce motion.

## Consequences

- New motion or continuation must join an existing per-frame flag, not call
  `request_animation_frame` per node.
- Tests count delivered callbacks with `simulate_next_frame` (crates/gpui/src/window.rs:2952), e.g.
  `tests::list` (`== 1`, `== 0`), `tests::modal_motion` and `tests::sheet_motion`.
- The rule lives in [workarounds §7](../gpui/workarounds.md#7-animation-scheduling-one-coalesced-next-frame-request).
