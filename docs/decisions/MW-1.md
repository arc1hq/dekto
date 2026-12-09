# MW-1: Several native windows in one app, as roots of one tree

## Context

A Dekto app had exactly one native window. Its layers and AppKit sheets lived in it, and
startup carried `roots: [0]`. Settings windows, inspectors and document windows need a
second window. dekto-core already registered several native roots, listed them in
registration order and kept menu and title declarations per root, and its depth limit
was already measured from a window root. The JS renderer already supported several
React roots and a per-root `RootPortalContext` that layers use.

## Decision

- **App API.** One declarative `<Window>` component, a portal inside the app's one React
  root. While it is mounted, its native window is open. There is no imperative
  `Windows.open()` in v1. The startup window that `render()` fills stays the **main
  window**. An app that never mounts `<Window>` sends the same bytes as before.
- **Closing.** A close click, Cmd-W or Window ▸ Close on a secondary window does not
  close it. Native posts `request_close` on the window's root. The app unmounts the
  `<Window>`, and that commit closes it, as `Modal` works. Without an `onRequestClose`
  the window opens with `closable: false`. Once the session has stopped or been replaced,
  a secondary window closes natively. Closing the main window still quits.
- **Protocol.** Two root-scoped ops:
  - `open_window {root, window: spec}`. JS chooses each window's root ID in 1..65535 at
    commit, strictly increasing and never reused, as element IDs are.
  - `close_window {root}`, on an empty window `open_window` opened.

  A batch puts its opens first and its closes last, so one batch opens a window and
  fills it, or empties it and closes it, atomically. Other additions:
  - a `window_key` event (ordered, discrete, payload-free);
  - a `windows` limit (`MAX_WINDOWS` = 16 open, the main window included);
  - a `window` apply error with reason `size`, `native` or `not_empty`;
  - `menu_bar` on a JS-opened root fails `kind`.

  The wire version moves 64 → 65 (mw-1b). The host interface moves 7 → 8 (mw-2, alone)
  for `getEnvironment(root?)` and a per-root environment lane.
- **dekto-core.** One `Tree` with several roots, not a tree per window: one ID space,
  one revision, one journal, so a commit across windows is still one atomic
  `Tree::apply`.
  - The per-root record beside the menu and title declarations holds each JS-opened
    root's `WindowSpec`.
  - A window high-water beside the node high-water keeps root IDs from repeating; a
    rejected batch restores it.
  - `ChangeSet.windows` reports each window that opened or closed, in op order. A
    window opened and closed in one batch is not reported.
  - Opening costs O(1). Closing costs O(open windows), at most 16. Neither touches a
    child.
- **dekto-gpui.** One `Renderer` per window. `Surface` splits into a per-session
  `SessionCore` (tree, images, clipboard, alerts, flags, menu budget) and a per-window
  `Surface`. A router splits each `ChangeSet` by window on the main thread. It never
  waits on JS, and with no secondary window it hands the whole change set to the main
  window unchanged.
- **Main window only in v1:**
  - **Menu bar:** one app-wide bar, declared from anywhere. Apps read
    `useIsKeyWindow` for front-window commands. There are no per-window menu bars.
  - **Alerts:** they stay sheets on the main window.
  - **`Dimensions.get("window")`:** it reports the main window.
- **Not in v1:**
  - floating panels;
  - frame restore across launches;
  - secondary windows that survive a `dekto dev` reload (a reload closes them, and the
    app re-opens them);
  - a time-based limit on window churn.

  A platform window that fails to open is reported as a diagnostic, and the app is asked
  to close it with `request_close`; the session continues.

## Why

A portal in one React root makes opening a window and filling it one React commit, so one
batch (invariant 2). It also lets state, context and error boundaries flow across
windows with no wiring. Separate React roots would commit separately, could show an
empty frame and share no context.

One tree keeps commits atomic across windows without a cross-tree journal, and node IDs
are already global, so events need no window tag.

The main window keeps its startup role so that single-window apps and their batches,
fixtures and goldens do not change.

Sixteen windows is far above common use and keeps a runaway loop within memory: each
window costs an `NSWindow`, a Metal layer and its own sprite atlas, an unmeasured few
MB or more.

## Consequences

- dekto-core knows windows only as JS-opened roots with a spec. It names no GPUI type,
  and core stays free of "which window is this node in". The router walks
  `NodeRef::parent()` itself.
- A hostile batch can open and close windows repeatedly:
  - one main-thread turn opens at most 15, because the command loop yields after a
    commit that opened one;
  - a session opens at most 65,535 in all (the root ID space), after which `open_window`
    fails `id`.
- A closed root's ID is retired like a destroyed node's. Every later op that names it
  fails `missing`, and reopening it fails `id`.
- `ChangeSet.windows` never puts a closed root in `destroyed`. An opened root appears
  in `live` only with `children`, never as `created`, as native root registration does
  not.
- The transparent titlebar bounds (28..=96 points, default 52) are dekto-core
  constants, so core validates a spec. The runner and dekto-gpui still write them as
  literals.
- Units: mw-1a (core), mw-1b (wire 65), mw-2 (dekto-js, host interface 8), mw-3
  (`SessionCore` split), mw-4 (test harness), mw-5 (router), mw-6a/6b (open, close,
  failure paths), mw-7 (per-window environment and key window), mw-8a/8b (JS
  `<Window>`), mw-9 (docs), mw-10 (gallery).
