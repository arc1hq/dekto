# LIST-WINDOW: JS mounts only the rows near the viewport

## Context

A virtualised List that keeps every row mounted in React does not scale. Mounting rows
(a View and two Texts) in QuickJS measured 48 ms for 1,000 rows, 554 ms for 10,000 and
2.9 s for 50,000, and 10,000 realistic rows exceed the ops-per-commit cap. Native
windowing over fully mounted rows fixes layout and paint, but not React's mount cost or
its memory.

## Decision

The List may ask JS to mount rows ahead of the viewport through coarse, coalesced native
range requests (`dekto_core::list::ListRange`), never one per frame. Scrolling, the
layout window and placeholder space for unmounted rows stay in Rust and never wait on JS.
While JS is blocked, rows it has not mounted paint as native placeholders. This is the
one bounded exception in AGENTS.md invariant 7.

## Why

The user chose this on 2026-11-10 over keeping every row mounted and over a template
List. It was built in stages: a native layout window over mounted rows first, then
measured extents with keyed anchoring, then the range-demand mailbox with generation and
request race rules.

## Consequences

- Range requests leave the frame through `App::defer`
  ([workarounds §14](../gpui/workarounds.md)).
- The request threshold is coarse (stage LC-6) and the JS heap while scrolling a 100,000
  row list is bounded by a test (stage LC-12, `dekto-js` `windowed_heap` tests).
- List behaviour, budgets and placeholders: [list](../gpui/components/list.md).
- `stick_to_end` keeps to this. JS mounts the window at the end and nothing before it, and
  Rust holds the end in every frame, with placeholders for rows JS has not mounted yet
  ([how](../gpui/components/scroll-view.md#lists)).

Stage IDs: LC-6, LC-12
