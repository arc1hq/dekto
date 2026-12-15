# CTL-1: Refs, focus, scrolling and layout events ride the commit, and native does the rest

## Context

A chat window needs to focus its composer, keep its transcript at the newest message while
text streams in, and know a width now and then. Dekto had none of that for ordinary
elements. A ref on a host element was `null`. Only List, Table and SplitView had
imperative handles. A ScrollView's offset was native and nothing could ask it to move.

A List's scroll call already showed the way. It queues a request and makes React commit,
and the op goes at the end of that commit's one batch.

## Decision

- **Refs.** `ref` on a host component, and on each control that has one focusable element,
  gives a stable `ViewHandle`: `focus()`, `blur()`, `isFocused()`. The reconciler's
  `getPublicInstance` makes it on first use and keeps it in a `WeakMap`, so an element
  without a ref costs nothing. A SegmentedControl's ref gives one handle for all its
  segments, made in JS: `focus()` goes to the focused segment, else to the one Tab enters
  on. A ScrollView's ref gives `scrollTo` and `scrollToEnd`. A
  handle kept after unmount does nothing.
- **Path to native.** A call queues an op and forces a React commit, which carries it in
  its one batch after everything else. `setState` then `focus()` in one handler is one
  batch, with the state first. Nothing is sent outside a commit.
- **Wire.** The version stays 69, which no release carried before these fields.
  - A new op, `focus {id, focused}`, both fields required.
  - `scroll_list` keeps its name and also takes a View with exactly one scroll axis. It
    gains an optional `animated`, default `false`.
  - `stick_to_end` and the interest `at_end_change` on a View, `stick_to_end` in a list
    config, and the interest `layout_change` on View, Text, Image and TextInput. Each
    interest has one event of the same name.
- **What core checks.**
  - A `focus` target must exist (`missing`) and be an element with props (`kind` for a
    root or raw text) when the op runs. Core does not know whether it can take focus, so
    that is never an error. A request whose target the same batch destroys is dropped.
  - A scroll target is judged against the final tree, as a list's is. `scroll_request`
    covers a View with no scroll axis or two, an `index` on a View without rows, and an
    animated request to a list.
- **One merge rule for focus.** Core accepts any number of `focus` ops, keeps their order
  in `ChangeSet::focuses` and merges nothing. Native folds them in order: `focused: true`
  takes the result if its target is eligible, `focused: false` clears the result if it is
  that target. Focus then changes at most once per window and commit. JS keeps the last
  occurrence of each (element, `focused`) pair, which gives the same result.
- **Focus follows the rules Tab and layers already follow.** Eligibility is judged after
  the whole batch. A hidden, unfocusable, concealed or layer-blocked target is ignored,
  and only a `focus` event reports success. A request never raises a window or makes it
  key.
- **`autoFocus`** is a JS-only prop, read once when the element is created. Its op is in the
  batch that opens the Modal, Sheet or Window, so it replaces the layer's first focusable
  element before any event is posted.
- **Scrolling runs in Rust.** An animated `scrollTo` is a fixed 250 ms ease-out. It jumps
  under Reduce Motion, and the person's own scrolling cancels it.
- **`stickToEnd`** keeps a view at its end while its content or viewport changes, in the
  frame that draws the change. Any movement towards the start stops it. Coming within
  1 point of the end, or `scrollToEnd()`, resumes it.
- **`onAtEndChange(atEnd)`** posts one latest-value event per crossing of that same 1-point
  test, only for a view that declares it, with or without `stickToEnd`. The first value is
  posted only if it is `false` after the first layout. `at_end_change` and `layout_change`
  each have their own latest channel: a View can declare both, and sharing one would let a
  new frame replace an undelivered answer.
- **`onLayout`** posts an element's frame relative to its parent, rounded to device pixels,
  after a layout that changed it. Only the newest value is kept, at most
  1,024 are posted per frame, and an app that declares none pays one comparison per frame.
  Reports wait while a layout-changing transition runs.
- **Budget.** `minimalApp` goes to 63,950 bytes once, for the whole batch of features this
  belongs to. The last JS unit (ctl-6) lowered it to 63,850, for a need of 63,750.
- **Hidden elements.** JS delivers `layout_change` and `at_end_change` while the element is
  hidden too, because native does not repeat a value it posted.

## Why

- **A request is an effect of a commit.** A microtask that sent its own batch would be 46
  bytes smaller, but it could focus an element native does not have yet.
- **Sequence matters for focus.** `a.focus(); b.focus(); b.blur()` must leave nothing
  focused. Keeping only the last call per element would leave `a` focused.
- **An ineligible focus target is not an error.** The person can make an element ineligible
  at any moment, so an error would reject a whole commit for a race.
- **One scroll axis only.** An offset on a View that scrolls both ways would have to guess
  its axis.
- **No animation on a list.** Estimated rows move the destination while the list travels.
- **`animated` defaults to false** so that both Dekto scrollers act alike.
- **No `onScroll`.** Staying at the end, stopping when the person scrolls up, returning on
  request and showing a "Jump to latest" button are all covered without per-frame
  JavaScript.
- **No `measure()`.** JS cannot wait for the main thread, so its answer could only be a
  promise that may be stale when it arrives.

## Consequences

- `ChangeSet::list_scrolls` names Views as well as lists. Code that reads it must look at
  the node before it touches list state. The renderer keeps a View's requests apart,
  because a bundle could otherwise put a View into the list tables.
- A commit that holds only requests names no live node. Whoever acts on one has to mark the
  accessibility tree dirty.
- Core hands focus requests to the report after it is built, so a commit that changes one
  text and asks for focus keeps the short text-only path and still delivers the request.
- The window router hands each request to the window its target is in after the commit, so
  `autoFocus` in a window the commit opens arrives with that window's first content.
- The native half of focus has landed: the renderer carries out a commit's requests as
  "One merge rule for focus" says ([how](../gpui/components/focus.md#focus-requests)).
- The native half of scroll requests, `stick_to_end` and `at_end_change` on a View has landed
  ([how](../gpui/components/scroll-view.md)). `stick_to_end` in a list has not.
- The native half of `layout_change` has landed
  ([how](../gpui/components/layout-events.md)).
- Out of v1: `clear()`, `setSelection()`, `selectTextOnFocus`, `measure()`, `onScroll`,
  animated List scrolling, and an event for a refused focus.
- Units: ctl-1a (the `focus` op, scroll requests on Views, this record), ctl-1b (the props
  and events in core and the engine), ctl-1c (TypeScript's mirror, fixtures and protocol
  docs), ctl-2 (native focus), ctl-3 (native scrolling), ctl-4 (native layout events), ctl-5
  and ctl-5b (handles), ctl-6 (the ScrollView handle, `stickToEnd`, `onAtEndChange`,
  `onLayout`), ctl-7 (`stickToEnd` on List), ctl-8 (guide and gallery).
