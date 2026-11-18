# PF-2: Borrow the scroll state in `record_input`

## Context

SC-2 made focus frames about 5% and quiet sibling frames 3–4% slower. It turned
`record_input`'s borrow of the multiline scroll state into a copy
(`if let Some(&scroll) = state.scroll.as_deref()`). `record_input` and `visit_clipping`
are inlined into `drain`, and the copy grew `drain`'s stack frame and added about 30
stack reloads. The measured fixtures hold only Views, so the line never ran there: the
allocator spilled more of the per-node path. One-change builds isolated it: the copy in
`visit_clipping` alone ran at base speed, the copy in `record_input` alone stayed slow,
and `#[inline(never)]` on `record_input` with the copy kept was slower still.

## Decision

`record_input` borrows (`state.scroll.as_deref()`); `visit_clipping` keeps SC-2's copy.

## Why

With the borrow, focus and siblings frames returned from 1.04–1.05 to 0.99–1.00 × base.
Base's own source built at 8 or 32 codegen units was 4–8% slower than at 16, so base's
speed is a good draw of `drain`'s allocation that SC-2 lost and PF-2 restores at the
setting that ships.

## Consequences

Code inlined into `drain` must not add copies, even on branches measured frames never
run, and moving such code out of line is not a fix
([paint loop](../gpui/components/paint-loop.md#no-copies-in-inlined-code)). This restores a
draw, not a structural guarantee; see [PF-3](PF-3.md).
