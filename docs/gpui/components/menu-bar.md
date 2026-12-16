# Menu bar

Every Dekto app has a native macOS menu bar: the default bar without a JS declaration,
the declared menus mapped onto native menus with one. The default bar, actions and
platform effects are `dekto_gpui::app_menu` (`menus`, `PlatformEffects`,
`MenuCommand`, `MenuDisabled`, `RebuildBudget`), with the menu of `dekto dev` in
`app_menu::develop`. The declaration grammar and its
validation are `dekto_core::menu_bar` (`MenuShortcut`), the JS API
`packages/dekto/src/menu-bar.ts`. Item availability is decided on the Surface
(`application::Surface::window_items` and the Edit item listeners).

## Default bar

`dekto-gpui` installs the bar at startup, before any JS runs:

- App menu: About _Name_, a separator, Services, Hide _Name_, Hide Others, Show All,
  Quit _Name_.
- Edit menu: Undo, Redo, Cut, Copy, Paste, Select All, each with its `OsAction`.
- Window menu: Minimize, Zoom, Close Window. AppKit makes the menu named exactly
  "Window" the window list.

_Name_ is `Options::app_name`. The runner sets it from a packaged app's launch.json
`name`, which `dekto package` writes as `CFBundleName` (see
[packaging.md](../../packaging.md#launchjson-format-1)); without one, from `<Name>` of an
executable at `<Name>.app/Contents/MacOS/<file>`, as the path spells it, else the window
title, else "Dekto". The bold first title in the bar is AppKit's (the bundle or process
name), not this name. The path is not used when launch.json states a name because
`open` can report it in another Unicode form: "Café Counter.app" with "é" as one code
point is reported decomposed (seen on macOS 26), which made the items differ from the
title in text matching.

## The Develop menu

`Options::develop_menu` adds a fourth menu, `Develop`, with one item, `Reload`, after every
other menu of every bar: the default one and each the app declares. The option is a callback
(`DevelopMenu`), `None` by default. `dekto-runner` sets it in one place, when it serves
`dekto dev` (`--dev`), so no bundle, launch.json or other flag can bring the menu into a
packaged app. The runner's callback writes the `reload` line
([dev.md](../../dev.md#reload-from-the-window)); it does not load anything itself.

- `Reload` is an app-level `on_action` listener, as Quit is. It is there with no window, with no
  focus, while a native sheet or a Dekto sheet is up and after the session failed, and nothing
  on its path waits for JS: the callback runs on the main thread and queues one line.
- Its ⌘R is a label as every shortcut of the bar is. If the app's declaration has exactly ⌘R,
  enabled or disabled and at any depth, `Reload` is installed without a binding, since two items
  with one key equivalent would leave the choice to AppKit. Each rebuild decides it anew, so a
  later declaration without ⌘R gives it back. ⇧⌘R and the like take nothing.
- A menu-bar-only app is an accessory, for which macOS shows no menu bar. The menu is installed
  there too, but a person cannot open it.
- It counts as one action in the rebuild budget, at the start and at every rebuild.

## Label-only shortcuts

Menu shortcuts (⌘H, ⌥⌘H, ⌘Q, ⌘Z, ⇧⌘Z, ⌘X, ⌘C, ⌘V, ⌘A, ⌘M, ⌘W, the ⌘R of the
[Develop menu](#the-develop-menu) and every declared shortcut) are labels only. Every binding requires the `dekto_menu_label` key context
(`app_menu::LABEL_CONTEXT`), which no element declares, so GPUI never matches one at
key time and keys keep their route: JS `key_down`, then the focused TextInput's own
clipboard and undo keys. The macOS backend still shows each binding as its item's key
equivalent, because it falls back to an action's first binding. Only a key nobody
consumed (`performKeyEquivalent:` returns NO) reaches the menu bar, where AppKit
validates the item and dispatches its action; a focused TextInput never leaves ⌘C and
the rest to the menu. Bindings load only through `KeyBinding::load` and
`KeyBindingContextPredicate::parse`. A failure of the default bar is `RunError::Menu`,
returned before any menu, binding or listener is installed.

## App items

Hide, Hide Others, Show All and Quit are app-level `on_action` listeners, available
with no window, with no focus and while an alert sheet is up. The platform calls go
through `PlatformEffects`; the headless harness counts them (`Headless::menu_effects`),
because GPUI's test platform does not implement hiding. Quit goes to the quit driver, which
asks an app that has a handler first ([window](window.md#asking-before-a-quit)). A quit that
goes on runs the process's exit (`quit_routes::Exit`, see
[alert](alert.md#window-close-and-quit)), then `App::quit`: on macOS `terminate:`,
`applicationWillTerminate:`, then `App::shutdown`.
The `on_app_quit` teardown closes the transport, which releases a JS thread blocked in
`submit_blocking`; the runner's shutdown then interrupts and joins JS and exits.

About presents a native sheet through the alert controller
([alert](alert.md#about-sheet-and-a-waiting-alert)). Its listener is conditional, so it
lives on the Surface: GPUI's global listeners cannot express conditional availability.

## Edit menu

Undo, Redo, Cut, Copy, Paste and Select All act on the focused TextInput, else on the
window's text selection. For a focused input each item runs the input's key path
(`Surface::run_input_action`, the part of the key handler after the key is mapped) with
the `KeyAction` its shortcut maps to (Undo and Redo `Edit(Undo | Redo)`, Cut and Copy
`Copy { cut }`, Paste `Paste`, Select All `Edit(SelectAll)`), then settles the
composition and notifies, as a key does. Clipboard writes, the paste byte budget,
read-only and length refusals, history grouping, controlled-input revisions and
replies, marked text and multiline all behave exactly as for the key. An item is not a
key: it posts no `key_down` or `key_up`, only the edit's own `change_text` and
selection events. Without a focused input, Copy and Select All act on the text
selection (`Surface::run_selection_action`; see [selectable text](selectable-text.md)).

### Availability

AppKit validates an item with `App::is_action_available`: does the action have a
listener on the active window's focused dispatch path in the last drawn frame, or a
global listener (`crates/gpui/src/app.rs:2885`, `crates/gpui/src/window.rs:3581`,
`crates/gpui/src/key_dispatch.rs:382`)? The Surface host div is that path, because the
Surface keeps GPUI focus. The Surface registers an item's listener only while the item
applies, by one rule, `Renderer::edit_availability`. With a focused input (live, shown
and inside the top modal's scope): Select All always, Copy with a non-empty selection,
Paste, Undo and Redo when `editable`, Cut when both. Without one, the window's text
selection (`Renderer::text_edit_availability`) offers Copy with a non-empty selection,
and Select All. With neither, every item shows disabled. Undo and Redo do not check
for history: an empty history is the key's no-op.

The rule is at most one frame old, since every focus, selection and prop change
notifies, and it decides only the greyed look. A chosen item re-resolves its target
when it runs and does nothing if there is none, so an item offered by a frame whose
input has since been destroyed changes nothing.

## Window menu

Minimize and Zoom use window listeners and `PlatformEffects`, so tests never call
GPUI's unimplemented test-platform methods. Close Window goes to the key window's
`Surface`. In the main window it does what the close button does (`main_window::close`): it
hides the window of a menu-bar-only app, and otherwise asks the quit driver
([window](window.md#asking-before-a-quit)). If there is nothing to ask it removes the window,
and the main-window observer then quits through `quit_routes::Exit`, including the alert
sheet teardown. In a window the
bundle opened beside it, it asks `windows::close_requested`: while the session runs JS it
posts `request_close` on the window's root (or does nothing for a window opened with
`closable: false`), and once the session failed, stopped or was replaced it removes the
window natively, which never quits ([window](window.md#several-windows)). Close Window is
withdrawn in a window while a Dekto sheet is presented in it
([sheet](sheet.md#close-window-gate)), and in every window while the session's alert is
up. Custom commands keep posting `menu_select` on the main root whichever window is key;
apps read `useIsKeyWindow()` to act on the front window.

## Native-sheet gate

The alert controller owns one shared `sheet_open` flag, set while a JS alert, the
About sheet, a file panel ([file dialog](file-dialog.md)) or
[Dekto's own alert](alert.md#dektos-own-alert) is up. While it holds, the
Surface withdraws the Edit, Close Window and About listeners; Minimize, Zoom and the
global Quit and Hide listeners stay. The Edit gate wraps `edit_availability` once, and
stale Edit and Close listeners also check the flag when dispatched. `Reload` stays too. Sheet completion notifies the Surface, which restores the
listeners in its next frame.

## JS declarations

The declaration grammar, its limits, standard-menu placement, `menu_select` tokens and
the null default are in [protocol](../../protocol.md#menu-bars-and-window-declarations).
Accepted `ChangeSet::menu_bar` changes map the root's retained declaration to native
menus in the apply task. The App menu always keeps About, Services, Hide, Hide Others,
Show All and Quit, and declared `app_items` follow About. Roles reuse the default
actions and conditional listeners, including the native-sheet gate.

An enabled command with a shortcut uses `MenuCommand`; a disabled one uses
`MenuDisabled`, which has no listener (AppKit validation overrides GPUI's disabled
bit). Commands without shortcuts use separate enabled and disabled action types that
never enter the keymap. Global command listeners post `menu_select` for stale tokens of
the running session too, because GPUI keeps old native tags; JS filters them. An item of
a [replaced session](window.md#session-replacement) posts nothing. Status item menus
post `menu_select` on the main root too, with tokens from the same session-wide space,
but they are Dekto's own `NSMenu`s rather than GPUI menus, so neither the keymap nor the
rebuild budget below applies to them ([status item](status-item.md)).

Shortcut strings come only from core's validated closed grammar
(`MenuShortcut::is_valid`) and load fallibly as label-only bindings. Enter and Tab are
not in the grammar, because the pinned macOS key-equivalent conversion does not map
them. Replacing the declaration clears and reinstalls the owned keymap. The protocol's
cap of 128 custom shortcuts matters natively because GPUI scans bindings by action type
while it builds the native menu: payload comparisons are bounded by 128² plus fixed
native-role work, not by the square of all commands. A loading failure
of the closed grammar is an internal assertion, and in release builds a typed
`MenuShortcut` diagnostic that leaves the previous bar intact.

## Rebuild budget

GPUI's macOS backend never frees its `menu_actions` allocations, so native rebuilds are
bounded (`app_menu::RebuildBudget`): at most one per accepted batch and one per 250 ms
(`RebuildBudget::INTERVAL`), the startup interval included. A single foreground timer
reads the latest retained declaration, which coalesces intermediate changes. The
cumulative cap is 2,000,000 action items (`RebuildBudget::CAP`), counting duplicate
native roles and every startup action; the startup bar counts against it. On
exhaustion, if a declared bar is installed, one final rebuild restores the exact default
bar and keymap, which removes custom commands whose JS handlers may already be stale;
its fixed cost, 14 actions and one more with the Develop menu, may exceed the cap. No further rebuild happens; later commits
still validate and retain, and one typed `MenuBudget` diagnostic is deferred per session.
The count outlives a session, as the actions do, and restoring the default bar for the
next session is charged too. The cap bounds the leak at roughly 64 MB at an estimated 32
bytes per action, a design estimate, not a measured process-memory bound.

## Invariants

- No menu shortcut is ever matched at key time; keys reach JS and the focused input
  first.
- Quit, Hide, Hide Others, Show All and, under `dekto dev`, Reload are always available, and the
  main thread never waits on JS for them.
- Without `Options::develop_menu` there is no Develop menu, no `Reload` listener and no ⌘R.
- No render, layout or paint path calls JS or rebuilds the native menu.
- Native rebuilds are bounded per batch, per 250 ms and in total.

Stage IDs: HOT-1, MB-M0a, MB-M0b, MB-M0c, MB-M0d, MB-M2, MB-FIX
