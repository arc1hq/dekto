# Window

A Dekto app has exactly one native window, opened by
`dekto_gpui::application::run_with_environment` or `dekto_gpui::session::run_sessions`,
which can also replace the JS session in it
([session replacement](#session-replacement)). Sheets, modals, popovers, tooltips and menus are layers inside its one `Surface`; native alerts are AppKit sheets on it
([alert](alert.md)) and open no surface. Modules: `dekto_gpui::application` (`Surface`, `Exit`, `receive_system_quit`),
`session` (`Process`, `run_process`, `run_sessions`), `stopped` (the
[stop notice](#stop-notice)), `retained::window_drag`, `retained::hit`
(`HitIndex::drag_hit`), `quit_event`, and the
root-layer path in `retained::mod` and `retained::paint`.

## Activation

The signal is "window is key", GPUI's `Window::is_window_active`: AppKit draws a window
that resigned key inside an active app the same as a window of an inactive app. A
surface starts in the state its window has when it is built, not in "active".
`Surface::new` calls `Surface::activation_changed`, the method the
`observe_window_activation` subscription runs on every later change, so both share one
path. `Renderer::window_active` returns early only when the flag already matches; the
flag starts at "active", so an initial inactive call is never swallowed and an initial
active call is a no-op. The creation-time sync runs before `install_selection_colors`,
so an active window reads the platform colours once; at creation nothing is pressed,
shown or pending, so the inactive branch only sets the flag the first frame reads, posts
no event and arms no timer.

While the window is inactive the renderer draws no focus ring, grey Stepper and date
chevrons, inactive selection fills, and every declared `inactive_style` overlay
([toolbar](toolbar.md#inactive-dimming), [TL-5 decision](../../decisions/TL-5.md)).
Deactivation also hides the tooltip, cancels a held press
([alert](alert.md#cancelled-presses)), stops a Stepper repeat, cancels a reorder drag
and asks an open blocking popover to close. Activation re-reads the platform
preferences and selection colours, which may have changed while another app was active.

Pinned GPUI facts to re-check on upgrade: `Window::new` opens the platform window,
then seeds `Window::active` from `PlatformWindow::is_active()`
(`crates/gpui/src/window.rs:1677`, `:1716`; `is_window_active` returns it,
`window.rs:3204`), which on macOS is `isKeyWindow`
(`crates/gpui_macos/src/window.rs:1848`). With `focus` and `show` set (the
`WindowOptions` defaults, `crates/gpui/src/platform.rs:2801`), `MacWindow::open`
(`crates/gpui_macos/src/window.rs:985`) calls `makeKeyAndOrderFront` (`window.rs:1314`)
before that read. `App::open_window` builds the root view (`crates/gpui/src/app.rs:1616`)
before the first `window.draw` (`app.rs:1625`), so the creation-time state is the
first frame's. Later changes arrive from `windowDidBecomeKey:` and `windowDidResignKey:`
through `window_did_change_key_status` (`crates/gpui_macos/src/window.rs:3217`), which
spawns the activate callback on the foreground executor to set `Window::active` and run
the observers (`crates/gpui/src/window.rs:2181–2193`). A window that becomes key during
creation still delivers one callback, which changes nothing.

### Launch order

`session::run_process` calls `cx.activate(true)` before it opens the window, because a
window can only be key in an active app. The run callback runs from
`applicationDidFinishLaunching:` (`crates/gpui_macos/src/platform.rs:1316`, the call at
`:1349`) after the activation policy is set (`:1320`), and `App::activate`
(`crates/gpui/src/app.rs:1641`) is only `activateIgnoringOtherApps:` on macOS
(`crates/gpui_macos/src/platform.rs:647–650`), needs no window, and does nothing on
Linux and Windows. If AppKit activates asynchronously, the surface is built inactive
and the observer flips it; only an on-screen launch can show which happens.

### Test windows

GPUI's `TestWindow::is_active` is always `false`
(`crates/gpui/src/platform/test/window.rs:432`); its `activate` delivers the change
through `set_active_window` on the next park (`platform/test/platform.rs:391–410`) and
runs `bounds_changed`, which re-reads the platform scale
(`crates/gpui/src/window.rs:3004`). Every test window is active unless its test is about
an inactive window. Unit tests open windows through `tests::OpenActive`
(`add_active_window_view`, `add_active_window`, `open_active_window`): GPUI's opener,
then `headless::activate`, which `Headless::build` and the accessibility measurement
harness also call. It activates through the platform path, parks so the change lands
before the caller commits, and restores a scale the test set (`bounds_changed` would
reset it to 2x). Opening a second window deactivates the first, so a test finishes
with each window before opening the next; GPUI's raw openers remain only for an
inactive or throwaway second window. A test must not depend on how many frames the
surface drew before its first commit: activation adds one (two with a set scale).

## Minimum size

`Options::min_width` and `min_height` (`None` by default) bound how small the user can
make the window's content. `window_options` passes them as GPUI's
`WindowOptions::window_min_size` (`crates/gpui/src/platform.rs:2673`), which macOS applies
with `setContentMinSize:` (`crates/gpui_macos/src/window.rs:1194`). That is a content
size, as the initial `width` and `height` are: the window is created with
`initWithContentRect:` (`window.rs:1084`). With neither set, GPUI gets `None` and
the window keeps the system's own minimum; with one set, the other axis is passed as 0,
which asks for no minimum on it. `Options::validate_minimum` refuses a minimum that is not
finite positive points or is larger than the initial size on its axis
(`MinimumSizeError`), and `validate_size` runs it before startup (`RunError::MinimumSize`).
The runner applies the same rule to `--min-width`, `--min-height` and a packaged app's
`launch.json` ([packaging.md](../../packaging.md#launchjson-format-1)). No JS runs for
it: the limit is AppKit's.

## Titlebar

The runner accepts `--titlebar standard` (the default), `--titlebar transparent` (a 52
point bar) or `--titlebar transparent:<points>` with a finite height in 28..=96.
Repeated flags and invalid values are usage errors (exit 2), parsed before the bundle
is read, so no window opens. Native embedders set `dekto_gpui::Options::titlebar` to
`Titlebar::Standard` or `Titlebar::Transparent { height }`; an invalid height is
`RunError::Titlebar`.

Transparent mode extends content beneath the native controls and gives the app
ownership of titlebar dragging ([window drag](#window-drag)). The controls are centred
in the bar before the first frame, using the live close button `NSView` height and a 19
point left inset (`application::TRAFFIC_LIGHT_X`; `TRAFFIC_LIGHT_HEIGHT`, 14 points,
only bootstraps before the live frame is read). The window keeps its native title for
accessibility, Mission Control and menus. `useTitlebar()` receives the launch height
and the leading space: the live zoom button's right edge plus 8.5 points (the measured
unified-toolbar item gap), rounded up. Full screen and missing controls publish zero
leading space; the reserved height stays. Bounds and appearance observations use the
coalesced environment revisions and invalid-sample diagnostics
([services](services.md#environment)).

## Title and edited state

A window declaration in JS sets the title and the edited indicator
([protocol](../../protocol.md#menu-bars-and-window-declarations)). Changes defer
`set_window_title` and `set_window_edited` to a window update outside the surface
lease; nothing runs in render, layout or paint.

## Window drag

`retained::window_drag` turns a primary press-down without Control into a native window
move when the press lands on a `window_drag` View, or in the implicit titlebar strip of
a transparent titlebar, and nothing on its hit path takes the press. JS sees no event,
so a window moves while the JS thread is blocked and before the first commit.

The press walk (`retained::pointer::press`) runs the claim after popover light dismiss
and context-menu routing, and before the composition commit and every other press step
(divider, disclosure, stepper, press, input, text, slider, list, reorder). The walk
starts at the node hover resolves to (`HitIndex::drag_hit`) and goes up the whole path
to the root, O(depth), never visiting siblings. It claims nothing when it meets a
layer, or a node that some press step takes:

- `window_drag::press_interactive`: `press`, `context_menu`, `focus::can_focus`,
  TextInput, Slider, Stepper, selectable Text, and a node whose
  `accessibility.state.disabled` is true;
- `Renderer::list_takes_press` (the list steps' own resolver,
  `HitIndex::list_press_target`): a selecting list, or a reordering one with a row
  under the pointer;
- a divider or disclosure band as the topmost region, or a disabled box above it
  ([below](#disabled-controls)).

The walk covers the whole path because focus goes to any eligible ancestor and a press
marks every pressable region under the pointer, so a region nested in a Pressable never
claims. Otherwise the first `window_drag` View on the path claims; failing that, the
strip claims when the titlebar is transparent and `y < titlebar.height` (the
environment's published `titlebar`). Full screen never claims; with the standard
titlebar there is no strip.

A region inside a modal, sheet or popover never claims. A press on a modal's own box
(its backdrop) or a sheet's wash claims only inside the strip and, for a sheet, outside
its painted panel. A blocking layer occludes every region below it, so no lower
`window_drag` View claims while it is up. A press outside an open popover posts its
`request_close` as before, and the same press may then claim from the region under the
popover's full-window region, as a transient `NSPopover`'s close continues into a move;
padding inside the popover, and an unpainted blocking layer, still absorb the press
whole.

A claim records a `DragArm` (origin, click count, claim, whether the window was
active). It focuses, presses, selects and arms nothing else, so no focus or blur event
is posted; it drops stale press marks, cancels a pending Tab traversal and leaves a
composition alone. The first move with the primary button held at least
`WINDOW_DRAG_THRESHOLD` (1 point) from the origin disarms and calls
`WindowControl::start_move`: AppKit moves a titlebar on its first 1 point step, so a
smaller slip during a double-click still zooms and any larger one moves. A primary
release with a click count of 2 and no move calls `WindowControl::double_click`, which
applies the system's titlebar double-click setting through GPUI. The claim disarms on
every press-down; on a move with the button up (AppKit's drag loop swallows the
release, so nothing waits for one); when a window that was active at press-down
deactivates; and on a commit that destroys, detaches or hides the claiming View or
resets its `window_drag` (`Renderer::commit_window_drag`, one `Option` test when not
armed).

Effects go through the `WindowControl` trait. `Native` calls GPUI's
`Window::start_window_move` and `Window::titlebar_double_click`; tests install a
recorder as the `window_drag::Controls` global, because GPUI's test window does not
move. The element makes the call after the surface lease ends, while the triggering
event is still current, because AppKit's move loop and a zoom can call back into the
window. A `window_drag` View takes a hover-only hit region (its clipped border box): it
joins hover and occlusion like any region and takes no press, pressed state or `press`
event. Nodes without the prop do no new work.

### Disabled controls

A press on a disabled control takes the press and moves nothing, as AppKit's disabled
controls do. JS sends a disabled control (a disabled `ToolbarItem` among them) no
press, focus, overlay or cursor, so without this rule a press on it would drag the
window.

A View or Image whose `accessibility.state.disabled` is true carries the
`Interest::DISABLED` flag, and paint records its clipped border box with
`HitIndex::push_disabled`, right after the node's own region if it has one. The box
goes into a list beside the hit regions, not into them, and stores how many regions
were recorded before it, so it lies above those and below every later region. Only
`HitIndex::drag_hit` reads the list: when a disabled box contains the press above the
topmost region (below the popover's full-window region when the press has just
light-dismissed one), the claim is taken. A box under a modal or sheet barrier lies
below the barrier, so the barrier's strip rule is unchanged. A region painted inside a
disabled node lies above its box, and its walk meets the disabled node, which
`press_interactive` counts as taking the press. Hover, pressed state, focus, cursors,
context-menu presses and press delivery never see the list: a disabled child of a
hoverable or pressable ancestor still hovers, shows the cursor of, and delivers its
press to that ancestor. Only View and Image record a box; a disabled Text records none,
and a disabled TextInput is still a TextInput, which the walk treats as taking the
press.

The flag comes from `Interest::new` on every props refresh. An accessibility-only
commit skips that refresh, so every live change with `accessibility` set re-reads the
flag alone (`Renderer::refresh_disabled`, one slot lookup). A tree without disabled
nodes pays one mask test per node in paint (`Interest::RECORDED`), an empty list
cleared with the frame, and one empty-list test per press-down. `Region` stays 56 bytes
and `NodeState` 200 (both asserted in tests). With disabled boxes, a press-down costs
O(painted disabled boxes). `render_timing -- --window-drag-only` times press and
release at depth 64 with and without a region.

## Quit

Every quit goes through `application::Exit`, which tears down a native alert sheet
first ([alert](alert.md#window-close-and-quit)). Quits that AppKit starts without the
runner arrive as the quit Apple Event (`kCoreEventClass`, `kAEQuitApplication`): a
scripted quit, and logout, restart and shutdown, which add a `kAEQuitReason` parameter.
Dock Quit and Activity Monitor's Quit are expected to send it too (not measured).
AppKit's own handler checks the attached sheet before it calls `terminate:`: on macOS
26 a plain `NSAlert` sheet with two or more buttons makes it reply `userCanceledErr`
(-128) and keep running, one button is pressed and the app quits, and with none it
terminates at once. Dekto therefore replaces the handler; why a delegate method cannot
help is in the [QUIT-1 decision](../../decisions/QUIT-1.md).

`quit_event::install` registers a `DektoQuitEventHandler` (an `NSObject` subclass whose
one ivar is an `async_channel::Sender<()>`). `quit_event.rs` is one of the two
`dekto-gpui` modules allowed `unsafe_code` (the other is `non_blinking.rs`, the caret
blink setting lookup), and each of its `unsafe` sites carries a `// SAFETY:` proof.
`setEventHandler:…` and `removeEventHandlerForEventClass:…` are sent with `msg_send!`,
because objc2-foundation 0.3.2 gates their typed bindings behind
`objc2-core-services`, which the workspace does not lock; objc2 checks their `UInt32`
encodings in debug builds. A `quit_event::Hook` owns the handler, and its `Drop`
removes the registration before it releases the handler.

The handler only posts `()` with `try_send` on a one-slot channel and returns, and the
event gets an empty (success) reply, so a logout is never cancelled and waits for the
process to exit. `application::receive_system_quit`, a foreground task, takes the first
request and runs `Exit::quit` outside the AppKit callback with no app borrow held.
Exactly one quit happens: `App::quit` sends `terminate:` directly
(`crates/gpui_macos/src/platform.rs:578-595`) and posts no quit event, so the exit
never re-enters the handler; a second event while a request is pending finds the slot
full, and one after the route ran is received and ignored. The task owns the hook for
the app's life, so a later event still meets a live handler. It is installed in the run
callback (`application::install_system_quit`), which GPUI calls from
`applicationDidFinishLaunching:` after AppKit registered its own handler, so Dekto's
replaces it (the upgrade risk is in the QUIT-1 decision). The route never touches JS or the command channel, and the
`on_app_quit` teardown interrupts JS as for menu Quit, so a hung JS thread does not
delay the exit.
`quit_event::tests` sends real quit events to its own process: the Apple Event Manager
dispatches those directly on the calling thread.

## Session replacement

A session is one JS runtime's native half: a `Tree` and the `Surface` that draws it, one
command channel and the `Handle` that feeds it, one quit channel, one appearance lane
([appearance](appearance.md#the-apps-own-appearance)), one alert controller, one host API
budget and one set of callbacks. `session::run_sessions` starts the first
session in the window and replaces the running one there when a worker asks:

- `Replacer::request(payload)` swaps the payload into a one-slot mutex and posts a
  one-slot wake. It never waits for the main thread; a request not served yet is
  superseded and its payload returned; after the window's end begins the payload comes
  back in `ReplaceClosed`. `Replacer::quit` asks for exit and refuses later requests at
  once; after the window's end begins it does nothing. The wake is posted while the slot
  is held, so once the window's end has begun no other thread wakes the main thread: a
  wake from another thread during the app's timed shutdown wait can deadlock GPUI's test
  scheduler, which takes its two locks there in the opposite order to its wake path.
- One foreground task serves requests. It calls `SessionSource::next` with the payload
  while the running session still runs; `None` keeps that session.
- `Process::replace` then does everything in one update of its own, so no deferred effect
  of the running session is pending that could call it back later. It ends the
  appearance the running session forced, then samples and validates the window's
  environment, so the new session starts following the system; an invalid sample is
  reported through `SessionSource::refused`, the forced appearance is forced again and
  nothing else changes. Then it stops the running session, holds
  the frame it drew last ([below](#held-frame)) and calls `Session::ready` with the new
  root (0 again), a new handle and the snapshot (revision 0), so the new engine starts at
  once. The new surface does not exist yet.

The replacement never waits: closing the channel wakes blocked submitters and it joins
no thread; the embedder interrupts its old engine in `ready`. A stopped session's
callbacks are dropped. Its queued commits and alerts are dropped, a queued clipboard or
link request completes `stopped`, and its handle returns `Closed` (`stopped` for host
requests) and no longer quits. A closed channel means only that its session takes no
more work; `Submissions::gone` is the separate signal that the window closed or the app
is quitting.

| Belongs to | What                                                                                                                                                                                                     | On replacement                                                                                                                                                                                                                                                                   |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Process    | `on_app_quit` shutdown hook, `Exit`, quit Apple Event hook and its task, menu listeners and `WindowMenu`, `on_window_closed` exit, run result, startup hook, reduce-motion flag, clipboard contents      | Kept. `Exit` tears down the new session's alert controller. The run result returns to `Ok`, and only the first session's apply error ever sets it                                                                                                                                |
| Process    | Menu rebuild budget (GPUI never frees menu actions)                                                                                                                                                      | Spent count carries over; the default bar is restored, charged, only if a session's bar is installed                                                                                                                                                                             |
| Process    | Forced appearance (`NSApplication.appearance`, the effective appearance readers use)                                                                                                                     | Ends before the new session's first sample, so the new session follows the system; a refused replacement forces it again                                                                                                                                                         |
| Window     | Position, size, full screen, key state, native title, edited mark, close button, native menu bar and keymap, attached alert sheet, platform composition, sprite atlas, a file drag over it               | Title, mark, button, bar and keymap return to launch when the new session is shown. The sheet passes to the new controller, which ends it in a later task, or a quit that comes first does. The composition is discarded by a task of its own before any task of the new session |
| Session    | `Tree`, `Renderer` (focus, scroll, selection, layers, motion, presses, text and Taffy state), focus handle, `CommandTarget`, activation, window-closed and app-quit subscriptions                        | New with the new surface, when the session is shown; the old subscriptions end and the old `CommandTarget` goes nowhere at once. The old tree and renderer live as long as their last frame                                                                                      |
| Session    | Wakes (Stepper, date, modal, tooltip, indicator, caret), menu timer, environment controller (observers, timer, locale watch), selection-colour controller (observers, caret task, notification observer) | Cancelled at once, even if something still holds the old surface                                                                                                                                                                                                                 |
| Session    | Command channel and task, quit channel and task, appearance lane and task, link admission, clipboard controller and their shared limiter                                                                 | Closed, cancelled and drained; new ones start empty                                                                                                                                                                                                                              |
| Session    | Alert controller, pending, deferred and About alerts, window-closed observer                                                                                                                             | Retired: nothing is delivered, later requests are refused                                                                                                                                                                                                                        |
| Session    | Image scheduler, decoded bitmaps, image roots, dropped-file table                                                                                                                                        | Scheduler emptied and table cleared at once; bitmaps dropped from the atlas with the held frame. A decode already running finishes on its worker and reports to nobody                                                                                                           |
| Session    | Motion and scroller preferences, background, launch title, host policy                                                                                                                                   | Read or copied again from launch                                                                                                                                                                                                                                                 |

Menu items carry the identity of the surface that declared them, because GPUI keeps every
past item's action and a menu can be open during a replacement: an old item's token could
name another item of the new runtime, so it posts nothing.

### Held frame

Between a replacement and the new session's first commit the window keeps showing the
frame the old session drew last, so no empty frame is drawn between two sessions.

`session::hold_frame` ends the old surface (callbacks, subscriptions, image loads), draws
one more ordinary frame of it, drops the wakes that frame armed, makes
`retained::LastFrame` the window's root and draws that. The ordinary frame is needed
because a commit applied since the last frame changed the nodes its recording names, and
an occluded window may not have drawn for long. The last draw is needed because GPUI keeps
a frame's listeners and platform input handler until it draws again.

`LastFrame` draws nothing but the old renderer's recording: `Renderer::replay` runs the
same `paint::emit` over the recorded ops, the tooltip and a reorder drag's preview, with
the caret in the phase it had. It reads no pointer and no clock, lays nothing out, asks
for no frame and registers no listener, hitbox, cursor, focus handle, input handler or
accessibility node. Whatever makes GPUI draw (the window becoming key, the pointer
entering it, a resize, an appearance change) gives the same primitives. A resize or an
appearance change therefore does not end the hold: the frame stays where it was, in its
old colours, and a window that grew shows the window fill in the new part. The menu bar,
window title, edited mark and close button stay as the old session left them; its menu
items post nothing, and the window's own menu items (Close Window, Minimize, Zoom, Edit,
About) are unavailable until the new session is shown. Quit, Hide and the native window
buttons work.

`session::Held` is the only state: it holds the new session's tree, callbacks, clipboard
controller and first environment sample, in that session's command task.
`Held::until_shown` waits there, and `Held::show` builds the surface with
`Window::replace_root`, gives it the window's state, resumes the environment from the
first sample, applies the first commit and draws, all in one update. The old surface, its
renderer and its bitmaps are freed with it. The session is shown

- with its first commit, applied or rejected;
- without one when it opens an alert (the alert belongs on its own surface), when its
  channel closes (its engine stopped and dropped its handle, `close_submissions`, a quit,
  the window closing) or 2 s (`session::HOLD`) after the replacement.

A clipboard or link request before that needs no surface: it runs at once and neither
shows the session nor extends the bound. Another replacement drops the held session, whose
surface never existed, and the same frame waits for the next one with a bound of its own.

`ready` gives the engine the environment at the replacement. Nothing follows the window
until the session is shown; then `Surface::resample` compares the window, the locale and
the time zone with that snapshot and publishes one new revision if they differ, under the
usual 100 ms interval, so no change is lost or sent twice.

A file drag over the window is the platform's and goes on; a drop on the held frame
reaches nobody, and one after it reaches the new session. `tests/session_states.rs`
replaces fifty sessions out of 25 awkward states, each once shown by its commit and once
by the bound, and compares every primitive of the held frame with the last one;
`tests/session_held.rs` covers the rest.

## Stop notice

When the app of a process that runs one bundle stops for any reason but shutdown, the
window keeps the app's last frame and says over it "This app stopped because of an error."
(`stopped::STOPPED_TEXT`): an uncaught exception, including a production React render
error no boundary caught, a stop of its JavaScript (a batch it cannot decode, a protocol
version mismatch, heap exhaustion, an engine failure), a batch the window rejects, or an
engine that could not start. Before, the frame froze and nothing told the person using the
app. The runner asks for it once per session; `dekto-runner --dev` never does, as the
command's error screen replaces the session, and nor does an unhandled rejection, which
does not stop the app ([host.md](../../host.md#sessions-in-the-runner)).

- **Ordering.** The request is `Command::Stopped` on the session's command FIFO. From the
  JS thread (an exception or a stop of its JavaScript) `Handle::show_stopped` sends it
  with a blocking send, so a full queue delays it but never drops it, and the commits and
  alerts queued before it apply first, so it covers the frame the app drew last. From the
  main thread (a rejected batch, in the turn that rejected it, or an engine that could not
  start) `Handle::try_show_stopped` sends it without waiting. A full queue refuses that
  one; only a running JS thread fills the queue, and that thread asks again with a
  blocking send when it takes the rejection in. A held session
  ([held frame](#held-frame)) is shown for it, as for an alert.
- **Drawing.** `Surface::show_stopped` sets `Surface::stopped`, once, and asks for a
  frame. `Surface::render` adds `Surface::stop_notice` after the retained element, so it
  is drawn over the frame and every root layer. It is one GPUI `div` (module `stopped`):
  a window-filling wash in the palette's `sheet_backdrop` with a centred panel in
  `window_background` that holds the text in the label ink, 13 pt system font on 16 pt
  lines, padded 20 × 12 pt with a 10 pt radius and at most 80 % of the window wide (that
  a narrow window wraps the text is not tested). It is built only once the app stopped: the retained
  renderer's layout, paint and hit paths are unchanged and a running app's render pays
  one `Option` test. The inks are read from `Renderer::selection_colors` at every render,
  so the notice follows a later appearance change in Light and Dark; the label ink on the
  window background passes WCAG AA in both fallback palettes.
- **Text.** Fixed. An exception's message is the app's own text, of any length; the
  terminal has it. There is no button: nothing restarts an app's JavaScript in its window.
- **Input.** The notice has no listener and does not occlude, so the frozen frame below
  behaves as it did after the failure: native hover and press styles still show, and
  what would reach JS is dropped by the runner's failure latch. The window's own buttons,
  menus and Quit work.
- **Accessibility.** Dekto publishes the notice in its own AccessKit tree, not through the
  GPUI `div`, which carries no role. Once the app stopped, `Surface::stop_announcement`
  hands `stopped::announcement` to `SharedSnapshot::emit`, which publishes it under the
  surface's host after the retained tree's roots. It is an `Alert` whose label and value
  are the text, assertive, with the host's bounds (the whole window), under a fixed
  synthetic key (`retained::a11y::NOTICE_KEY`). The macOS adapter announces a node that
  appears with a value and a live setting other than off
  (`accesskit_macos-0.26.3/src/event.rs:236`). Every later frame republishes it under the
  same id with the same value, so it is announced once (`event.rs:299`). A tree read finds
  it as an `AXGroup` of subrole `AXApplicationAlert` titled with the text
  (`accesskit_macos-0.26.3/src/node.rs:90`, `:238`, `:306`).
  - **Why not the `div`.** On the pinned GPUI, an element with an id and a role pushes
    its node as a child of the nearest node on the stack, here the host
    (`crates/gpui/src/element.rs:437-450`, `crates/gpui/src/window/a11y.rs:429`). The host's
    synthetic-children callback runs after its children's prepaint (`element.rs:483-507`).
    The `div` had a role, and the callback replaced the host's children with Dekto's roots,
    so the `div`'s node had no parent. AccessKit's consumer then panicked on the update
    (`accesskit_consumer-0.38.0/src/tree.rs:307`): the runner exited with code 101 as soon
    as any client had read the window. GPUI's `div` also has no live setter, so its node
    could not be announced.
  - **Element children.** `emit` keeps every node GPUI gave the host before the callback
    as one of its children, after the roots and the notice
    (`Publication::attach`), so no element node can lose its parent.
  - **Tests.** GPUI's test platform never activates accessibility
    (`crates/gpui/src/platform.rs:1441`), so `emit` runs against a model of the builder
    (`HostBuilder`). The model is `retained/a11y/tests.rs` `GpuiHost`.
  - **Not verified on screen.** Neither the announcement nor the absence of the panic was
    checked with VoiceOver or an AX client on a display.

`tests/stopped.rs` covers the drawn notice, its inks, an appearance change after the stop
and the node handed to the publication; `retained/a11y/tests.rs` covers the published
notice and element children through AccessKit's consumer. dekto-runner's
`tests/uncaught.rs` and `tests/stops.rs` cover the whole process.

## Root layer order

The protocol's paint order (a root's ordinary children in child order, then its layers
in child order, later layers on top) is produced at commit.
`Renderer::order_root_layers` moves the root's layer slots, in child order, to the end
of the root's painted child slot list (Taffy keeps core order) and records the tail as
`layers.root` (`popover::Layers`), one `paint::RootLayer` per layer (its slot, and whether it is a popover
or sheet that `place_layer` places, or a modal that enters like a child).

It runs whenever the root's child slot list is rebuilt: every commit that changes the
root's children or any root child's layer declaration, `hidden` or parent.
`prepare_layers` runs `refresh_layers` for those commits and resyncs the root, and
`attach_children` reorders after `refresh_layers`, so the popover and sheet sets it
reads are current. It reads each root child once (`Counters::layer_order_reads`); a
root without layers clears the list and reads nothing.

A frame tests `root_layers.is_empty()`; a surface without root layers never enters
`queue_layers`. With layers, the cold `paint::layers::queue_layers` truncates the root's slot
list to its ordinary prefix (a length store), queues every layer in order
(`Visit::Layer` for a popover or sheet, `Visit::Enter` for a modal) behind the root
visit, and `paint::layers::restore_layers` appends the tail back after the walk into the
capacity the truncate left, so it never allocates. That is O(layers) per frame, with no
per-root-child work; a `debug_assert!` checks that the stored tail matches the slot
list. Every root layer kind takes this path. Hit order follows paint order because the
same walk records both, and accessibility walks the same slot list
(`a11y::Snapshot::queue_children`), so it publishes layers in paint order.

## Invariants

- One native window per app; every other surface-like thing is a layer or an AppKit
  sheet on it.
- The initial activation state and every change share `Surface::activation_changed`.
- A window drag never waits on JS, posts no JS event and touches no focus, press or
  selection state. The claim walk is O(depth).
- A quit happens once, never waits on JS, and never cancels a logout.
- No batch, event, retirement, completion or reply of a replaced session reaches the
  session after it, and a replacement never waits on JS.
- A frame does no per-root-child work to order layers; ordering happens at commit,
  O(root children).

Stage IDs: INACT-1, INACT-1b, TL-0, TL-3, TL-9, CUA-1, QUIT-1, LAYER-ORDER, M2-1a, MB-M2, AL-5
