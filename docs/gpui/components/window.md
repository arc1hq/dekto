# Window

A Dekto app has one **main window**, opened by
`dekto_gpui::application::run_with_environment` or `dekto_gpui::session::run_sessions`,
which can also replace the JS session in it
([session replacement](#session-replacement)), and up to 15 more that its bundle opens
beside it with `open_window` ([several windows](#several-windows)). Sheets, modals,
popovers, tooltips and menus are layers inside the `Surface` of the window they are
declared in; native alerts are AppKit sheets on the main window ([alert](alert.md)),
file panels AppKit sheets on the window that draws their request's root
([file dialog](file-dialog.md)), and neither opens a surface. Modules:
`dekto_gpui::application` (`Surface`), `application::quit_routes` (`Exit`,
`receive_system_quit`), `quit_driver`, `quit_gate`, `quit_lane` and `quit_replies`
([asking before a quit](#asking-before-a-quit)), `main_window`, `session_core`
(`SessionCore`: the tree and the session's services, one GPUI entity that every window of
the session reads), `commit` (the commit path: `Surface::apply` and the window declaration and layer motion helpers),
`window_router` (splits a commit's changes by window), `windows` (the windows a session
opens beside its main one), `session` (`Process`, `run_process`, `run_sessions`),
`stopped` (the [stop notice](#stop-notice)), `dev_notice` (the
[development notice](#development-notice)), `retained::window_drag`, `retained::hit`
(`HitIndex::drag_hit`), `quit_event`, and the root-layer path in `retained::mod` and
`retained::paint`.

Every section below holds for each window unless it names the main window; what is
particular to windows beside the main one is under [several windows](#several-windows).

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
All of it changes in one frame, both ways: `Renderer::transition` starts no transition for
what a change of key status moved and stops the one in flight there, whatever the style
declares, while motion the change leaves alone runs on (hue-10). AppKit's controls turn grey in
one frame (desk-22 saw it for a window that goes inactive), and a face that fades is apart
from its text, whose ink has no transition.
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

### The first click

AppKit makes a window behind key on a primary press, then asks the view under the pointer
whether it wants the press too (`acceptsFirstMouse:`). GPUI's one view says yes for all of it
and marks the press (`MouseDownEvent::first_mouse`), and passes the notice that the window is
key on in a task, so the press comes first. The claimant `FirstClick` of the press walk
(`retained::first_click`) refuses, right after a window move, what AppKit's view refuses
(hue-13): nothing is focused, pressed, selected, dragged or posted, and the click only brings
the window forward. These are the answers of real controls in windows never ordered in (macOS
27.2.1):

| Control                                                                                                      | AppKit's view                                                                            | First click                      |
| ------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------- | -------------------------------- |
| Button, Switch, Checkbox, radio, segment, tab, toolbar item, link in plain Text                              | `NSButton`, `NSSwitch`, `NSSegmentedControl`, a toolbar item's view, a label with a link | acts                             |
| Stepper, Slider, Picker, ComboBox button                                                                     | `NSStepper`, `NSSlider`, `NSPopUpButton`, `NSComboBox`                                   | acts                             |
| List, Table and outline rows, disclosure triangle                                                            | `NSTableView`, `NSOutlineView`                                                           | acts ([rows](list-selection.md)) |
| Split divider                                                                                                | `NSSplitView`                                                                            | drags                            |
| TextInput, secure, search and ComboBox text without the focus; selectable Text that was not the last clicked | `NSTextField` without its field editor                                                   | acts                             |
| The same with the focus, and a multiline TextInput always                                                    | `NSTextView`, which takes a click only on its own selection, to drag the text            | only on the selection            |
| Date field: text, gap and arrows; DateCalendar: days and header                                              | `NSDatePicker`                                                                           | refused                          |
| Table column title and column divider                                                                        | `NSTableHeaderView`                                                                      | refused                          |
| A place that takes no press                                                                                  | `NSView`                                                                                 | refused: a text selection stays  |

Native knows a DateCalendar by the box its focus ring goes round (`is_calendar_frame`), which
covers the header too and is a sibling of the header's row. An app's own grid that is ringed as
a whole is refused the same way. Where an app puts a table or calendar inside a Pressable, a
click on a part of it without a button of its own presses that Pressable. A focusable View, for which AppKit has no control, acts. A
disabled control and a View with only a context menu take no primary press.

A press that acts here begins what it begins in a key window. The late notice ends none of it,
and a window that goes behind again ends all of it: the Stepper's repeat, a drag of a slider,
divider, caret, text selection or row, and an armed window move. Behind an open sheet or modal
nothing under it is reached. Behind a native alert or file panel AppKit gives the window no
press. Scroll indicators take no press in Dekto, so there is none to ask about.

Not measured: what a delivered press does in AppKit, since a window that was never ordered in
gets none; only the answers above are.

#### Presses that AppKit does not ask about

`NSWindow` asks only about some primary presses (prs-1, read in the code of
`-[NSWindow _handleLeftMouseDownEvent:isDelayedEvent:]`, macOS 27.2). A press with Command
alone held, of Shift, Control, Option, Command and Help, or with a click count other than 1
activates nothing: the window stays behind, and the view under the pointer gets the press
unasked. With Shift or Option held besides Command it is an ordinary first click. GPUI marks a
press when it was asked about it (`accepts_first_mouse` and `handle_view_event` in gpui_macos's
window.rs), so these primary presses reach the surface without the mark while its window is
not key, as far as it knows:

- one with Command alone held, in a window that stays behind;
- one in a window that is key already, whose notice GPUI has not delivered yet, as a fast second
  click is.

Both do what they do in a key window, also on controls the table above refuses: a Command-click
toggles a row and gives the list the focus, focuses a date field, drags a column's edge and
places a caret in a single-line field. No claimant of the press walk but `FirstClick` asks
whether the window is key. Where AppKit's control does something else with the Command key on a
screen (desk-25), so does ours (prs-2):

- **A DateCalendar behind** only takes the focus, as `NSDatePicker` does: no day is picked and no
  month turned. The focus goes to the day that Tab enters the calendar on, or stays on the day
  that has it. In a key window the click picks the day, so here the two presses must be told
  apart. `Surface::is_key` asks `NSWindow.isKeyWindow`, which is true before GPUI's notice is
  delivered.
- **A column's title** ignores it in every window, as `NSTableHeaderView` does: nothing is
  sorted, focused or deselected. A column's edge still resizes.
- **A multiline field** takes the focus and leaves its caret and selection alone in every window,
  as `NSTextView` does; a drag selects from the press
  ([First click](text-input.md#first-click)).
- **No control** behind: a text selection stays, as a label's does in AppKit, where a view that
  does not accept the first responder leaves the field editor alone. This is from a probe without
  a screen; desk-25 saw it of a field only. In a key window the click ends the selection, so this
  too asks `Surface::is_key`.

A Control-click comes as a secondary press, which is never marked. AppKit did ask about it, so
GPUI keeps the mark for the next primary press, where it is stale. `FirstClick` therefore refuses
a marked press only in a window that is not key, and treats one with Command alone held as if it
had no mark.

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
reset it to 2x). Opening a second window through an active opener deactivates the
first, and a window opened through GPUI's own opener leaves the key window as it was. A
test of several windows on one session opens them as production does, with a commit
that carries `open_window`, then takes the window with `TestWindow::beside` or
`Headless::open_window`; such a window opens inactive, and the test says which window is
key with `TestWindow::activate`, or `Headless::select_window` and `Headless::activate`
([TestWindow](../README.md#testwindow)). Other second windows use GPUI's raw openers. A
test must not depend on how many frames the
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
lease; nothing runs in render, layout or paint. Each window shows its own root's
declaration. A commit that changes any declaration re-applies every open window's title
and edited state, O(open windows); a window beside the main one with no declaration
shows the app's name (`windows::app_name`).

## Window drag

`retained::window_drag` turns a primary press-down without Control into a native window
move when the press lands on a `window_drag` View, or in the implicit titlebar strip of
a transparent titlebar, and nothing on its hit path takes the press. JS sees no event,
so a window moves while the JS thread is blocked and before the first commit.

The press walk (`retained::pointer::press`) runs the claim after popover light dismiss
and context-menu routing, and before the composition commit and every other press step
(divider, disclosure, stepper, press, input, text, slider, list, reorder). The walk
starts at the innermost node under the press (`HitIndex::drag_hit`; in a paragraph the span that
the press or a context menu goes to, with a look of its own under the pointer or without) and
goes up the whole path to the root, O(depth), never visiting siblings. It claims nothing when it
meets a layer, or a node that some press step takes:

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

A claim records a `DragArm` (origin, click count, claim). It focuses, presses, selects and arms nothing else, so no focus or blur event
is posted; it drops stale press marks, cancels a pending Tab traversal and leaves a
composition alone. The first move with the primary button held at least
`WINDOW_DRAG_THRESHOLD` (1 point) from the origin disarms and calls
`WindowControl::start_move`: AppKit moves a titlebar on its first 1 point step, so a
smaller slip during a double-click still zooms and any larger one moves. A primary
release with a click count of 2 and no move calls `WindowControl::double_click`, which
applies the system's titlebar double-click setting through GPUI. The claim disarms on
every press-down; on a move with the button up (AppKit's drag loop swallows the
release, so nothing waits for one); when the window
goes behind (`Renderer::window_active`); and on a commit that destroys, detaches or hides the claiming View or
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
press to that ancestor. A disabled TextInput is still a TextInput, which the walk treats as
taking the press, and records no box.

A disabled link is a Text, and in a window-drag area it takes the press as well, whatever its
role is. The box of a whole Text is that of its paragraph. A disabled Text inside another is a
range of that paragraph, so `HitIndex::push_disabled_text` records the paragraph's box with its
hit geometry, and the box holds only where a press is on such a range
(`TextHit::disabled_at`): the words around a disabled link move the window. Text that is not
disabled and takes no press goes on moving it.

The flag comes from `Interest::new` on every props refresh. An accessibility-only
commit skips that refresh, so every live change with `accessibility` set re-reads the
flag alone (`Renderer::refresh_disabled`, one slot lookup). A Text inside another has no flag,
so its paragraph is read again, but only if the Text got disabled or enabled. A tree without
disabled nodes pays one mask test per node in paint (`Interest::RECORDED`), an empty list
cleared with the frame, and one empty-list test per press-down. `Region` stays 56 bytes
and `NodeState` 200 (both asserted in tests). With disabled boxes, a press-down costs
O(painted disabled boxes). `render_timing -- --window-drag-only` times press and
release at depth 64 with and without a region.

## Quit

Every quit goes through `quit_routes::Exit`, which tears down a native alert sheet
first ([alert](alert.md#window-close-and-quit)). One the person asks for passes the quit
driver before it ([asking before a quit](#asking-before-a-quit)). Quits that AppKit starts
without the runner arrive as the quit Apple Event (`kCoreEventClass`, `kAEQuitApplication`): a
scripted quit, and logout, restart and shutdown, which add a `kAEQuitReason` parameter.
Dock Quit and Activity Monitor's Quit are expected to send it too (not measured).
AppKit's own handler checks the attached sheet before it calls `terminate:`: on macOS
26 a plain `NSAlert` sheet with two or more buttons makes it reply `userCanceledErr`
(-128) and keep running, one button is pressed and the app quits, and with none it
terminates at once. Dekto therefore replaces the handler; why a delegate method cannot
help is in the [QUIT-1 decision](../../decisions/QUIT-1.md).

`quit_event::install` registers a `DektoQuitEventHandler`, a main-thread-only `NSObject`
subclass whose one ivar is the route its events take (`quit_routes::SystemQuits`).
`quit_event.rs` is one of the seven
`dekto-gpui` modules allowed `unsafe_code` (the others are `appkit.rs`, whose view over a
title bar is a defined class so that the pointer passes through it
([sheet](sheet.md#the-title-bar)), `non_blinking.rs`, the caret
blink setting lookup, `file_dialog/macos.rs`, which creates open and save panels,
`notifications/center.rs`, the notification centre adapter, `status_item/native.rs`,
whose status menu target is a defined class set with `setTarget:` and `setAction:`, and
`secure_input/macos.rs`, which calls Carbon's two
[secure event input](text-input.md#system-protection) functions), and
each of its `unsafe` sites carries a `// SAFETY:` proof.
`setEventHandler:…`, `removeEventHandlerForEventClass:…`, `descriptorType` and
`setParamDescriptor:…` are sent with `msg_send!`,
because objc2-foundation 0.3.2 gates their typed bindings behind
`objc2-core-services`, which the workspace does not lock; objc2 checks their
encodings in debug builds. A `quit_event::Hook` owns the handler, and its `Drop`
removes the registration before it releases the handler.

The handler never waits: it posts `()` with `try_send` on a one-slot channel and returns.
When the app may be asked first it also suspends the event, whose sender then
[waits for the decision](#what-the-sender-hears). `quit_routes::receive_system_quit`, a
foreground task, takes each
request and puts it to the quit driver (`QuitDriver::system_request`) outside the AppKit
callback with no app borrow held. Once such a
request quit, later ones are ignored: `App::quit` sends `terminate:` directly
(`crates/gpui_macos/src/platform.rs:578-595`) and posts no quit event, so the exit
never re-enters the handler; a second event while a request is pending finds the slot
full and goes along with that request, and one after the app quit is received and ignored.
The task owns the hook for
the app's life, so a later event still meets a live handler. It is installed in the run
callback (`quit_routes::install_system_quit`), which GPUI calls from
`applicationDidFinishLaunching:` after AppKit registered its own handler, so Dekto's
replaces it (the upgrade risk is in the QUIT-1 decision). The route never waits on JS and
never touches the command channel, and the `on_app_quit` teardown interrupts JS as for
menu Quit, so a hung JS thread does not delay the exit.

#### What the sender hears

A log out asks every app to quit and is expected to stop when one answers -128 (not
measured), so the reply has to say what the person decided ([QUIT-2](../../decisions/QUIT-2.md)).

| When the event arrives                                           | Its sender hears                                                      |
| ---------------------------------------------------------------- | --------------------------------------------------------------------- |
| No handler and no open question, no running session, or quitting | Success, as the handler returns; the event is never suspended         |
| Otherwise, and the app quits, by any route                       | Success, before the quit                                              |
| Otherwise, and the app stays open                                | `userCanceledErr` (-128), AppKit's own code, once no question is open |
| While `MAX_WAITING` (32) senders wait already                    | Success, as the handler returns                                       |

"Stays open" covers the app's `false`, Cancel in Dekto's alert, a session that is replaced,
stops or fails with the question open, and an event that only repeats a press the app has
refused. An event that arrives while a question is open, also one the menu asked, hears how
that question ends, and so does one whose question Dekto's alert took over.

- `quit_event::Suspended` is one suspended event. Its `Drop` is the only code that resumes
  one, so each is resumed exactly once, and one that is dropped undecided says -128.
- `quit_replies::QuitReplies`, owned by `Exit`, holds them all. `Exit::quit` answers every one
  first, so every quit of Dekto's does; `quit_routes::answer_at_app_quit` does it for a quit that AppKit
  starts without `Exit`, before the shutdown hook, which may end the process.
- `QuitDriver::decide`, through which every press, answer, timer and alert outcome reaches the
  gate while a question is open, answers -128 as soon as none is and the app does not quit.
  Resetting the gate answers it too.
- A request not yet put to the gate is kept apart (`arrived`), so the end of the question
  before it does not answer it.
- Everything here belongs to the main thread. An event the app sends to itself from another
  thread only posts its request, and its sender hears success at once.

The reply leaves inside `resumeWithSuspensionID:`, also when the process exits right after it
(measured with a second process as the sender). A handler that goes or comes between the event and its
request, one main-thread task later, can make the two differ: a sender told success may see
the app ask, as every sender did before.

`tests/platform_quit_event.rs` sends real quit events between two processes; the receiver is
`dekto-gpui-platform-quit-event`, an app with no window, because AppKit hands other processes'
events over on the main thread only. An event a process sends to itself is dispatched
directly, and suspending it ends that send at once with -1712, so no test inside one process
can see a late reply. `quit_driver/sender_tests.rs` checks every ending with stand-in senders.

### Asking before a quit

While the running session says it has a handler (`Handle::set_quit_requests`), the app is
asked before the person's quits. What the rules are is in
[QUIT-2](../../decisions/QUIT-2.md); `quit_gate::QuitGate` decides them and
`quit_driver::QuitDriver`, one per process and the gate's only caller, carries them out.
A bundle sets its listener with `__dekto.quitRequests`
([host.md](../../host.md#quit-requests-host-interface-10)); the runner passes the flag, the
question and the answer between the engine and the driver.

| Path                                                                                                                        | Asks?                                                                                   |
| --------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- |
| Cmd-Q, the app menu's Quit, a `quit` role, a status item's Quit                                                             | Yes                                                                                     |
| The quit Apple Event: Dock Quit, a scripted quit, logout                                                                    | Yes                                                                                     |
| The main window's close button and Close Window                                                                             | Yes; the window stays open meanwhile. In a menu-bar-only app both hide it and never ask |
| `Handle::quit`, `Replacer::quit` (`dekto dev`'s `q`, Ctrl-C and end of stdin), startup failures, a main window that is gone | No: the person did not ask the app                                                      |
| A replaced session                                                                                                          | No: nothing quits                                                                       |
| A session that stopped or failed                                                                                            | No: there is no JS to ask                                                               |

With no handler and nothing open, a request quits inside the call that made it (the Apple
Event's: inside the task that takes it), and the
close button's answer lets AppKit close the window. Otherwise the driver refuses the close
and has the gate decide in a main-thread task of its own, with the time of the press: the
close button and the menu ask from inside an update of the window, which the next steps
update themselves. The gate's effects:

- **Ask.** `main_window::reveal`, which shows a hidden main window too; then
  `Controller::end_sheet_up`, which resolves the app's alert or panel `window_closed`; then
  `Callbacks::quit.ask` with a `QuitRequestId`; then a `QUIT_DELIVERY` timer. So JS finds the
  ended sheet's result before the question, and its "Save changes?" alert is not refused as
  a second one.
- **Alert.** `main_window::reveal`, then [Dekto's own alert](alert.md#dektos-own-alert),
  whose one report goes back to the gate.
- **Quit.** `Exit::quit`.

Native takes a question back through `Callbacks::quit.take_back`, which says whether JS had
taken it. The handler flag and the answer (`Handle::answer_quit`) travel in the session's
`quit_lane`, beside the command queue, so a bundle that fills the queue holds up neither.
The main thread reads the flag at each request; an answer to anything but the open question
goes nowhere and wakes nobody.

The gate, the open question, its timer and its lane end with the session
(`QuitDriver::{start_session, end_session, stop_session}`): when it is replaced, and when
it stops or fails, which ends Dekto's alert too and leaves an alert of the app's alone. A
refused replacement keeps them. A [held](#session-replacement) session can be asked, but no
sheet shows over the frame before it: a person who asks it twice, a second apart, within the
two seconds quits, as for any alert that could not be shown. It has drawn nothing by then.

GPUI decides one quit itself: off macOS its default `QuitMode` quits when the last window
closes, which is the main one.

## Session replacement

A session is one JS runtime's native half: a `SessionCore` (its `Tree`, host services,
flags and callbacks), the `Surface` of its main window and those of the windows it opened
beside it, one command channel and the `Handle` that feeds it, one quit channel, one lane
for quit questions ([asking before a quit](#asking-before-a-quit)), one appearance lane
([appearance](appearance.md#the-apps-own-appearance)), one alert controller, one host API
budget and one set of callbacks. `session::run_sessions` starts the first session in the
main window and replaces the running one there when a worker asks:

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
  nothing else changes, the windows beside the main one included. Then it stops the
  running session, takes the windows it opened beside its main window
  (`SessionWindows::take_all`), holds the frame it drew last ([below](#held-frame)) and,
  once its window update has returned, removes those windows: nothing is posted to the old
  session and nothing quits. Past every refusal, it registers the new session's app fonts
  (`Session::fonts`, a `Fonts { set, registered }`): each face new to the process is
  registered with the text system and verified, a face registered before is reused, the
  set is dropped so no face's bytes are held twice, and `registered` is called once with
  the faces the text will not use ([fonts](../../fonts.md#when-fonts-load)); the result
  becomes `SessionCore.fonts` when the surface is built. A refused session registers
  nothing. `Process::start` does the same for the first session before its `ready`. Last
  it calls `Session::ready` with the new root (0 again),
  a new handle and the snapshot (revision 0), so the new engine starts at once. The new
  surface does not exist yet, and the new session starts with its main window only.

The replacement never waits: closing the channel wakes blocked submitters and it joins
no thread; the embedder interrupts its old engine in `ready`. A stopped session's
callbacks are dropped. Its queued commits and alerts are dropped, a queued clipboard,
link, panel or notification request completes `stopped`, a file panel that was up
resolves `window_closed` and the next session's controller ends its sheet as it ends an
alert's ([file dialog](file-dialog.md#window-close-quit-and-replacement)), and its handle
returns `Closed` (`stopped` for host requests) and no longer quits. A closed channel means
only that its session takes no more work; `Submissions::gone` is the separate signal
that the window closed or the app is quitting.

| Belongs to  | What                                                                                                                                                                                                                                                                                                                                                                                                    | On replacement                                                                                                                                                                                                                                                                                             |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Process     | `on_app_quit` shutdown hook, `Exit`, the quit driver and its gate, quit Apple Event hook and its task, menu listeners and `WindowMenu`, `on_window_closed` exit, run result, startup hook, reduce-motion flag, clipboard contents                                                                                                                                                                       | Kept. `Exit` tears down the new session's alert controller. The quit gate is reset: an open question, its timer and the refusals go. The run result returns to `Ok`, and only the first session's apply error ever sets it                                                                                 |
| Process     | Menu rebuild budget (GPUI never frees menu actions)                                                                                                                                                                                                                                                                                                                                                     | Spent count carries over; the default bar is restored, charged, only if a session's bar is installed                                                                                                                                                                                                       |
| Process     | Forced appearance (`NSApplication.appearance`, the effective appearance readers use)                                                                                                                                                                                                                                                                                                                    | Ends before the new session's first sample, so the new session follows the system; a refused replacement forces it again                                                                                                                                                                                   |
| Process     | Status items (`status_item::StatusBar`, a GPUI `Global`): the native items, the installed menus and their selection tables, the menu target, the selection queue and its delivery task                                                                                                                                                                                                                  | Kept on screen, inert: the old session's commands post and activate nothing, while Open and Quit work. The new session takes the same items over with its first applied batch and updates them in place; a held session shown without a commit takes nothing over ([status item](status-item.md#lifetime)) |
| Process     | App fonts registered with the text system (`fonts::FontRegistry`, a GPUI `Global`), at most `MAX_REGISTERED_FONT_BYTES` (128 MiB)                                                                                                                                                                                                                                                                       | Kept: GPUI never unregisters a face. The new session's faces are registered before its `ready`, reusing every face of the same bytes                                                                                                                                                                       |
| Process     | The notification slot (`notifications::Notifications`: the centre once a call installed it, the process-wide post and permission buckets, the tasks that take second steps and clicks to the main thread)                                                                                                                                                                                               | Kept: a replacement neither reinstalls the centre nor refills its buckets ([NTF-1](../../decisions/NTF-1.md))                                                                                                                                                                                              |
| Main window | Position, size, full screen, key state, native title, edited mark, close button, native menu bar and keymap, attached alert or file panel sheet, platform composition, sprite atlas, a file drag over it                                                                                                                                                                                                | Title, mark, button, bar and keymap return to launch when the new session is shown. The sheet passes to the new controller, which ends it in a later task, or a quit that comes first does. The composition is discarded by a task of its own before any task of the new session                           |
| Session     | `SessionCore` (`Tree`, image scheduler, file handle table, clipboard and linking controllers, alert controller, menu budget and timer, window router, the windows opened beside the main one, `failed`/`stopped`, callbacks), `Renderer` (focus, scroll, selection, layers, motion, presses, text and Taffy state), focus handle, `CommandTarget`, activation, window-closed and app-quit subscriptions | New with the new surface, when the session is shown; the old subscriptions end and the old `CommandTarget` goes nowhere at once. The `Surface` is the only strong holder of its `SessionCore`, so the old tree and renderer live as long as their last frame                                               |
| Session     | The windows opened beside the main window: their platform windows, surfaces, renderers, wakes and environment controllers                                                                                                                                                                                                                                                                               | Removed natively in the replacement's turn, after its main-window update returns; the new session opens what its first render mounts. A refused replacement leaves them open                                                                                                                               |
| Session     | Wakes (Stepper, date, modal, tooltip, indicator, caret), menu timer, environment controller (observers, timer, locale watch), selection-colour controller (observers, caret task, notification observer)                                                                                                                                                                                                | Cancelled at once, even if something still holds the old surface                                                                                                                                                                                                                                           |
| Session     | Command channel and task, quit channel and task, quit question lane and task, appearance lane and task, link admission, clipboard controller and their shared limiter                                                                                                                                                                                                                                   | Closed, cancelled and drained; new ones start empty                                                                                                                                                                                                                                                        |
| Session     | Alert controller, pending, deferred and About alerts, the file panel request that is up, window-closed observer                                                                                                                                                                                                                                                                                         | Retired: nothing is delivered, later requests are refused; a file panel that was up resolves `window_closed`                                                                                                                                                                                               |
| Session     | Image scheduler, decoded bitmaps, image roots, the file handle table (`Session::files`, which the session brought and shares with whoever made it, the runner's file worker included)                                                                                                                                                                                                                   | Scheduler emptied and table cleared at once; bitmaps dropped from the atlas with the held frame. A decode already running finishes on its worker and reports to nobody                                                                                                                                     |
| Session     | Status item sync timer, icon loads, icon cache and icon reports                                                                                                                                                                                                                                                                                                                                         | The armed sync is dropped at once. A load already running finishes on its worker and shows and reports nothing; the new session's cache starts empty                                                                                                                                                       |
| Session     | Motion and scroller preferences, background, launch title, host policy                                                                                                                                                                                                                                                                                                                                  | Read or copied again from launch                                                                                                                                                                                                                                                                           |

A window's `Surface` and its session's `SessionCore` are separate GPUI entities. Surface
code reads the session with `Surface::tree` or by entity read, and changes it inside
`Surface::lease`, which leases the session while the surface's own lease is held.
Nothing reads or updates a `SessionCore` by entity inside that same `SessionCore`'s
update: session leases are sequential, never nested. A window's frame takes one session
lease per phase (`render`, `SurfaceElement::prepaint`, `SurfaceElement::paint`). A commit
takes one session lease. Inside it, `Surface::apply` applies the tree, settles the date
field and the Stepper hold, expires closing modals, arms the window's wakes, posts the
commit's events, starts image decodes, runs the retired callback and settles the edit
history, in that order. It reaches the window's notifications and wakes by the window's
handle (`App::notify`, `Leased`). Only a composition that the commit ends takes a second
lease, to commit its marked text, and so does a batch that fails, to stop the images.
Pointer input and wakes may still take several leases in turn. Opening a platform window
draws it at once, and that draw reads the session, so no window opens while any lease or
window update is held ([several windows](#several-windows)).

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
window title, edited mark, close button and status items stay as the old session left
them; its menu and status menu items post nothing (the status menus' Open and Quit still
work), and the window's own menu items (Close Window, Minimize, Zoom, Edit,
About) are unavailable until the new session is shown. Quit, Hide and the native window
buttons work.

The title bar stays with the frame too (hue-15). AppKit draws a standard one in the look the
app has, so a look the old session forced (`Appearance.setColorScheme`) stays until the new
session is shown, whatever shows it. `Held::show` then forces what that session has asked for
by then (`appearance::Newest::begin`), or lets go, before it builds the surface, and where that
turns the look it has AppKit draw the frame with the bar (`TitlebarWash::present`). A session
that asks for the same look before its first commit, as an app does that calls
`setColorScheme` where its bundle starts, changes nothing: the platform is not told. One that
asks in an effect after its first commit is shown in the system's look until that request
comes. The environment a session starts with is the system's either way: `Process::replace`
lets go of the look to read it and forces it again in the same call
(`appearance::as_system`), which AppKit answers with one more drawing of the same picture.

`session::Held` is the only state: it holds the new session's tree, callbacks, clipboard
controller and first environment sample, in that session's command task.
`Held::until_shown` waits there, and `Held::show` builds the surface with
`Window::replace_root`, gives it the window's state, resumes the environment from the
first sample, applies the first commit and draws, all in one update. The old surface, its
renderer and its bitmaps are freed with it. The session is shown

- with its first commit, applied or rejected;
- without one when it opens an alert or a file panel (each belongs on its own surface),
  when its channel closes (its engine stopped and dropped its handle, `close_submissions`,
  a quit, the window closing) or 2 s (`session::HOLD`) after the replacement.

A clipboard, link or notification request before that needs no surface: it runs at once
and neither shows the session nor extends the bound. A file panel request of a JS session
that already stopped does not show it either: it completes `stopped` (or `window_closed`
once the window is going), and the window keeps the previous session's last frame.
Another replacement drops the held session, whose surface never existed, and the same frame waits for the next one with a bound of its own.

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
- **Drawing.** `Surface::show_stopped` sets `SessionCore::stopped`, once, and asks for a
  frame in the main window and in every window the session opened beside it, so each
  draws the notice. `Surface::render` adds `Surface::stop_notice` after the retained element, so it
  is drawn over the frame and every root layer. It is one GPUI `div` (module `stopped`):
  a window-filling wash in the palette's `sheet_backdrop` with a centred panel in
  `window_background` that holds the text in the label ink, 13 pt system font on 16 pt
  lines, padded 20 × 12 pt with a 10 pt radius and at most 80 % of the window wide (that
  a narrow window wraps the text is not tested). It is built only once the app stopped: the retained
  renderer's layout, paint and hit paths are unchanged and a running app's render pays
  one `Option` test. The inks are read from `Renderer::selection_colors` at every render,
  so the notice follows a later appearance change in Light and Dark; the label ink on the
  window background passes WCAG AA in both fallback palettes.
- **Title bar.** A standard title bar takes the same wash, in every window of the session, by
  the way of an open sheet's ([sheet](sheet.md#the-title-bar), hue-13). `Surface::page_wash`
  folds the notice's wash and what the frame's sheets laid over the page into one colour, so
  with a sheet open the bar and the page still meet without a step. A
  [held frame](#held-frame) is drawn without the notice, so the notice's wash leaves the bar
  when the next session starts; a sheet's stays until the first frame of that session.
  The notice comes at one stroke, so one frame changes page and bar together. The view that
  washes the bar is put there and has drawn itself before that frame, covering nothing
  (`TitlebarWash::seat`, hue-15); the frame changes only its alpha. When the frame added the view
  itself, the bar stayed undimmed on a screen until something else in the window drew. Why is an
  inference, not a proof: AppKit may be past drawing its views while Core Animation commits the
  frame. No window off the screen shows the fault.
  Notice and bar are in the look the app had when it stopped, also one it forced: the page below
  is the app's last frame, and a session that failed keeps its appearance. Under `dekto dev` no
  notice is shown: the error screen is the next session, which forces nothing, so it and its bar
  are in the system's look.
- **Status items.** `Surface::show_stopped` also arms a status item sync. Every item
  keeps its icon and title, and its menu becomes the stopped menu: the same text,
  disabled, a separator, "Open _App_" and "Quit _App_"
  ([status item](status-item.md#stopped-menu)). Open shows the main window with its
  notice; Quit quits.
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
and the node handed to the publication, `tests/sheet_titlebar.rs` the wash on the title bar; `retained/a11y/tests.rs` covers the published
notice and element children through AccessKit's consumer. dekto-runner's
`tests/uncaught.rs` and `tests/stops.rs` cover the whole process.

## Development notice

Under `dekto dev` the main window says over the running app that its build fails (module
`dev_notice`; what a person sees is in [dev.md](../../dev.md#the-strip-over-the-app)).

- **Lane.** Each session has a slot for its newest notice and a one-slot wake
  (`dev_notice::lane`), not the command FIFO: a notice is not ordered with commits, only the
  newest counts, and `Handle::show_dev_notice` never waits. A held session reads the slot
  when it is shown. `Surface::show_stopped` takes the notice away, a replaced session's
  surface goes with its notice, and one whose core failed or stopped accepts none.
- **Drawing.** `Surface::render` adds `Surface::dev_strip` after the retained element and
  before the stop notice. Without a notice that is one `Option` test. It is one GPUI `div`,
  12 pt from the bottom and the sides, centred, 30 pt high. Its inks are the system colours
  `WindowBackground`, `Separator`, `Label` and `Destructive` (HUE-1), read from the renderer
  at each render.
- **Input.** The strip stops the propagation of a mouse press on its box. It has no scroll,
  release or move listener, so a scroll over it reaches the app, a drag from the app ends
  under it, and what lies below it keeps its hover style and cursor.
- **Accessibility.** The `div` has an id and the role `Status`; its synthetic-children hook
  sets the node's label, value and polite live setting, because GPUI's elements have no
  setter for a live region. `tests/dev_notice.rs` checks `announce` through AccessKit's
  consumer. The hook itself cannot run in a test: GPUI's test platform never activates
  accessibility. Nobody has heard it with VoiceOver.

## Several windows

A session's bundle opens windows beside its main window with `open_window` and closes
them with `close_window` ([protocol](../../protocol.md#windows),
[MW-1 decision](../../decisions/MW-1.md)). All of a session's windows are roots of its
one `Tree`, so a commit across windows is one `Tree::apply`. Each window has its own
`Surface` and `Renderer`; they share the session's `SessionCore`.

| Scope   | State                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Process | `Exit`, the quit driver, quit hooks, the main window's handle and close rule, `WindowMenu` and its listeners, menu actions, reduce-motion, clipboard contents, the forced appearance, the status items (`status_item::StatusBar`), the notification slot (`notifications::Notifications`)                                                                                                                                                                                                        |
| Session | `SessionCore`: the `Tree`, `failed` and `stopped`, the event, retired and diagnostic callbacks, the image scheduler, file handle table and image roots, clipboard and linking controllers, the alert controller, the menu budget and timer, the status item sync timer and icon state, the router (`window_router::WindowRouter`), the windows opened beside the main one (`windows::SessionWindows`) and the key record, the declared fonts; the `CommandTarget`, which stays the main window's |
| Window  | `Surface`: the `Renderer` (layout, hit index, focus, scroll, selection, layers, tooltip, toolbars, list windows, file drag, window-drag arm, accessibility cache), the focus handle, the input-method session, the wakes, the environment and selection-colour controllers, activation, close-button state, background and launch title                                                                                                                                                          |

The main window is special in three ways: its close quits the app
(`quit_routes::close_on_window_exit` filters on its window), the app's native alerts are
sheets on it, and custom menu commands post `menu_select` on its root. A file panel is a
sheet on the window that draws its request's root, a window beside the main one included;
closing that window resolves the panel `window_closed` and ends its sheet
([file dialog](file-dialog.md#window-close-quit-and-replacement)). Standard window
menu items (Close Window, Minimize, Zoom, the Edit items) go to the key window's own
`Surface`, as GPUI sends menu actions to the key window; About opens the session's alert
on the main window.

### Opening a window

A batch's `open_window` applies with the rest of the batch. Inside the commit's one
session lease the router (below) makes a slice for each window, and the session records
each opened window with its slice on `SessionCore::windows`. Right after the commit's
update returns, in the same main-thread turn and with no entity lease or window update
held, `windows::settle` closes, then opens, the platform windows the commit asked for. An
open draws the window at once, and that draw reads the session, so it cannot run inside
a lease. The command loop yields after any commit that opened a window, besides every 64
commands, so one main-thread turn opens at most one commit's windows.

- **Options.** `windows::window_options` maps the spec: the content size, the minimum
  size (`None` with no minimum, else both axes, an undeclared one as 0), `is_resizable`,
  and the titlebar, titled by the root's window declaration or else the app's name.
  Sizes are not clamped, as the main window's are not; AppKit is expected to constrain
  an off-screen frame (not checked on screen).
- **Placement.** The window cascades 22 × 22 points (`windows::CASCADE`) from the origin
  of the key window when that is one of the session's windows, and is centred otherwise.
- **First frame.** The new window's `Surface` is built inside the platform's open
  (`Surface::secondary`, on the session's `SessionCore`), with a renderer that holds the
  root alone (`Renderer::opening`). It applies the opening commit's slice for the window
  (created nodes, images, controlled replies, layers, lists) before GPUI's first draw, so
  that draw shows the content. The slice is applied once. `Renderer::new` and
  `Renderer::opening` derive and list-index their own root's subtree only.
- **Registration.** The surface registers with the session at once and is forgotten when
  it is released, so a window the platform closes takes no later commit. It never
  becomes the app's `CommandTarget`, and it follows the motion and scroller preferences
  the session's launch set for the main window.
- **Transparent titlebar.** The traffic lights are placed as the launch window's
  (`application::correct_traffic_lights`) by the spec's bar height.
- **Replacing session.** A replacing session's first commit applies and draws inside the
  main window's update (`Held::show`); the windows it opens open after that update
  returns, in the same turn.

### The router

`window_router::WindowRouter` splits each commit's `ChangeSet` by window on the main
thread, after `Tree::apply`, with nothing from JS. It names no GPUI type (`check:repo`
keeps it in `GPUI_FREE_MODULES`). A node's owner is the window root its parent chain ends
at; a detached node keeps the window that holds it, else the main window, as the one
renderer derived detached Views before windows existed. The router remembers the holder
of each live node a window beside the main one holds; the main window needs no entries.

- **Fast path.** With one root in the tree and no node held elsewhere, the change set
  goes to the main window by move, with no lookup (`Routed::Main`). An app without
  windows pays one emptiness test per commit.
- **Routed path** (`Routed::Split`). Each change goes to its owner's slice. Requests and
  events (split requests, list scrolls and splices, selection edges, slider and selection
  events) go to the window of the node they name. The main slice keeps the session's
  parts (`menu_bar`, `window`, `windows`) and every retired channel, which the session
  reports once. Owner walks are memoized per commit, so a deep mount costs each
  distinct node once.
- **Apply order.** Each window beside the main one that has a surface applies its slice
  inside the same session lease, before the main window applies its own; each window's
  composition commit and event delivery run after the lease. A slice for a window with no
  surface (not open yet, closed, or refused by the platform) reaches no renderer: its
  destroyed nodes' image requests are retired, and its replies and events are posted
  through the main window, so JS still receives them.
- **Stepper.** A Stepper hold in any window ends on a configuration patch as one in the
  main window does: the commit reads each window's `stepper_config_patch` before the batch
  applies, and a window whose patch changed nothing still takes an empty slice, so its
  hold stops and its wake re-arms.
- **Transplants.** A node whose owner differs from its holder moved between windows
  (legal on the wire, never emitted by React). The old holder releases every node of the
  moved subtree it may have derived, as on destroy, and takes each from the parent it has
  there before the commit releases anything else (`Renderer::unlink_departed`). The new
  owner enters every node that arrives into its indexes before its slice applies
  (`Renderer::adopt_subtrees`), and derives the subtrees, through the list rows'
  realisation path, where the slice's created nodes are derived (`realize_adopted`). A
  node the owner held already and the commit moves below one that arrives is not among
  `Adopted::nodes`: it keeps its state, as in a move within the window. Only the topmost
  moved node of a chain is walked, so a commit pays each moved node once.
- **Invariant 6.** A window root and its subtree never reach the main window's renderer,
  so no batch can reach its `unreachable!` for a created native root.

`window_router::Counters` counts splits, walk steps and moved nodes;
`render_timing -- --window-commit-only` times the fast and routed paths.

### Closing a window

- **By commit.** A batch's `close_window` (after its content was removed and destroyed)
  makes `windows::settle` forget the window in the session first, then remove the
  platform window. Its surface, renderer and wakes drop with it. The commit's slice for
  the closing window never reaches its renderer; its replies go through the main window,
  and a Stepper held in it is let go without restyling a destroyed node. A window opened
  and closed in one commit never reaches the platform.
- **By hand.** The close button (GPUI's should-close question,
  `Window::on_window_should_close`) and Close Window (Cmd-W, the Window menu) ask
  `windows::close_requested`, which reads the session each time, never a cached answer:
  - while the session runs JS, a `closable` window stays open and native posts
    `request_close` on its root; the app's commit closes it;
  - a window that opened with `closable: false` stays open and nothing is posted; its
    close button is off (`appkit::close_button_enabled`);
  - once the session failed or stopped, or was replaced, any window closes natively,
    `closable: false` ones included (their close button turns on with the stop notice),
    and nothing is posted;
  - the main window (`main_window::install`) asks the quit driver: it closes at once, which
    quits, unless the app is asked first
    ([asking before a quit](#asking-before-a-quit)). In a menu-bar-only app
    (`Options::menu_bar_app`; [status item](status-item.md#menu-bar-only-apps)) it hides
    instead and asks nothing. If none of the app's windows is left on screen, the app then
    gives the front back ([status item](status-item.md#giving-the-front-back)). An alert, a
    file panel, About or a quit question on the hidden window shows it again first
    ([status item](status-item.md#sheets-on-the-hidden-window)).

  While an in-window sheet is up, that window's close button is off and Close Window is
  withdrawn in it; while the session's alert is up, Close Window is withdrawn in every
  window. While JS is only busy or hung, a window beside the main one does not close;
  Quit and the main window's close never wait on JS: with a handler mounted they ask it,
  and Dekto's alert offers the way out when it does not answer. A quit that goes on closes
  every window without asking each (GPUI's `App::quit`).
- **By the platform.** A window the platform closes anyway (a close that should-close did
  not veto, or that never asks) drops its surface; the session forgets it as the surface
  is released (deferred out of any update). The root stays open with no window to draw
  it until the app closes it.
- **Refused open.** GPUI's `App::open_window` can fail (the test platform never does,
  so tests inject `SessionWindows::opener`). The session then reports
  `RenderDiagnostic::WindowOpen { root }` and posts `request_close` on the root, whether
  or not the window is closable, as if the person had asked to close it. The session
  goes on: the root stays open with no surface, the opening slice's replies reach JS
  through the main window, and the app's close of the root applies as usual.
- **While the app is hidden.** AppKit unhides the whole app for any window ordered on screen
  (measured on macOS 27: `makeKeyAndOrderFront:`, `orderFront:`, `orderFrontRegardless`,
  `orderBack:` and `orderWindow:relativeTo:`). So a window opened while the person has the app
  hidden opens with `show: false` (`main_window::hidden_by_person`) and is kept
  (`main_window::hold`) until `NSApplicationDidUnhideNotification`; then the kept windows are
  shown in open order, the last one in front. JS sees an open window all the while. A dialog
  or a sheet is not held: AppKit brings the app back for it.

### Environment per window

- **First sample.** A window samples itself inside the platform's open, after the
  commit's slice for it applied (`Surface::install_beside`), and publishes that sample at
  once under its own root at revision 0, outside the 100 ms interval. Its size is its
  content size; its titlebar metrics are its own spec's: `{style: "transparent", height,
  leading}` for a transparent bar, else the standard metrics.
- **Later samples.** Each window follows its own bounds and appearance with its own
  controller: the 100 ms leading and trailing throttle, and its own revision counter,
  which never goes backwards. One window's resize never publishes another's root.
- **Delivery.** A window beside the main one publishes through the session's one
  environment callback, borrowed weakly from the main window (`environment::lend`). It
  publishes nothing once its window closes, and nothing once the main window's delivery
  ends: a rejected batch, the session's end, a replacement. An invalid first sample is
  reported through the session's environment diagnostic, and the window then publishes
  nothing (JS keeps its fallback).
- **Shared values.** The locale is captured once per session and shared: a window opens
  with the main window's current locale, and when the main window adopts a new locale (on
  activation, or a time-zone change) every window beside it publishes a new revision with
  it. A window beside the main one that becomes active asks the main window to re-read
  the locale for the session. Only the main window reports locale fallback diagnostics,
  once per session. The appearance is app-wide: when the main window's sample finds the
  colour scheme changed, every window beside it samples in the same turn, and each window
  also follows its own platform appearance notice.

### Key window

The session records which of its windows last became key: at start the main window.
`Surface::key_changed` posts `window_key` on a window's root when that window becomes key
and the record named another of the session's windows. A window the session opens is
recorded as key at its open, as JS records it, so its own becoming key is not announced,
and the window that becomes key next, the main window included, is, even when the new
window never became key (an app in the background). A window that closes stays in the
record, so the window that becomes key after it is announced. A window opened and closed
in one commit, or refused by the platform, never changes the record. Nothing is posted
when a window resigns key, when the app comes back from another app with the same
window key, by a session that never opened a window beside its main one (the main
window's activation is watched from the first such open), or once the session failed.
The test platform cannot show the order of AppKit's activation callbacks between two
windows; that is an on-screen check.

### Known limits

- **Several opens in one commit.** The record names the last window opened, but AppKit
  makes each new window key in turn, so `window_key` may be posted for the earlier ones
  before the last becomes key again (not checked on screen).
- **Hidden content.** A `<Window>` inside a hidden React `Activity` stays open with its
  content hidden: there is no op that hides a window.
- **Transplants** (hostile batches only). An Image moved between windows keeps no bitmap
  until its source changes: the old window retires its request and the new one does not
  re-request it. Scroll offsets do not survive the move (each renderer keeps its own
  dormant scroll map). A TextInput combobox registration in the old window is not dropped.
- **Stopped session with a sheet.** A window beside the main one whose in-window sheet is
  up when the session stops keeps its close button off and Close Window withdrawn, so it
  cannot be closed by hand; Quit still closes it.
- **Failed session redraw.** A session that failed but has not stopped does not redraw
  the windows beside the main one, so a `closable: false` window's close button stays off
  until the window draws again.
- **Alert.** The session's alert is a sheet on the main window, and while it or a file
  panel on any window is up Close Window is withdrawn in every window. A window draws
  again when a sheet on it comes or goes (the main window also when a panel elsewhere
  ends); another window keeps its last frame's Close Window state until it next draws.
  Chosen while a sheet is up, the item does nothing: its listener reads `sheet_open`
  again.
- **Selection colours.** A forced appearance re-resolves the main window's selection
  colours at once (`appearance::apply`); a window beside it re-resolves its own on its
  platform appearance notice, which macOS sends after `NSApplication.appearance` changes
  and GPUI's test platform never sends. Its environment sample is re-taken at once.
- **Not checked on screen:** that the real close button runs should-close and a refusal
  keeps the window open (GPUI answers "close" when the handler's window update fails);
  that Cmd-W reaches the key window's Close Window listener rather than AppKit's
  `performClose:`; which window AppKit makes key after a close; that a commit's
  `remove_window` never consults should-close; that a `closable: false` window's button
  is disabled from its first frame; VoiceOver moving between the windows' trees; per-window
  GPU memory (the test platform measured about 339 KiB of RSS per empty window).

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

- One main window per app, which the runner opens and only its close (or Quit) closes,
  and at most 15 more that the bundle opens; every other surface-like thing is a layer in
  a window or an AppKit sheet on the main window.
- All of a session's windows draw one `Tree`; a commit applies once and the router splits
  its changes by window on the main thread, never waiting on JS. An app without windows
  takes the fast path: its change set goes to the main window by move.
- No platform window opens or closes while an entity lease or window update is held;
  closes run before opens, right after the commit's update, in the same turn.
- A window beside the main one closes by hand only once its session runs no JS; until
  then its close asks the app, and closing it never quits.
- The initial activation state and every change share `Surface::activation_changed`.
- A window drag never waits on JS, posts no JS event and touches no focus, press or
  selection state. The claim walk is O(depth).
- The main thread never waits on JS before a quit. Without a handler a request quits at
  once; with one, a person who keeps asking quits or is offered Quit Anyway
  ([QUIT-2](../../decisions/QUIT-2.md)).
- A quit that goes on happens once, and the quit Apple Event is never refused.
- No batch, event, retirement, completion or reply of a replaced session reaches the
  session after it, and a replacement never waits on JS.
- A frame does no per-root-child work to order layers; ordering happens at commit,
  O(root children).

Stage IDs: INACT-1, INACT-1b, TL-0, TL-3, TL-9, CUA-1, QUIT-1, QUIT-2, LAYER-ORDER, M2-1a, MB-M2, AL-5, MW-1, hue-13, prs-2
