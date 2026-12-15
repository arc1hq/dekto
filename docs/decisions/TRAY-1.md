# TRAY-1: Status items are one declaration on the main root, shown by process-owned native items

## Context

Apps want an icon in the right-hand side of the macOS menu bar: a sync status, a
recording dot, a counter, a clock. AppKit calls it a status item (`NSStatusItem`);
Windows and Linux call it a tray icon. It has an icon or a short title, a tooltip, and
an optional menu that AppKit opens by itself when the person clicks it.

Dekto already had the shape this needs. The menu bar is a root-scoped replacement
declaration in the op batch: JS declares it once, dekto-core validates and retains it
per root, native opens it without JS, and a choice comes back as a `menu_select` event
on the main root ([protocol](../protocol.md#menu-bars-and-window-declarations)). GPUI
has nothing for status items, so native has to build them itself.

## Decision

- **App API: one declarative `<StatusItem>` component, with nothing imperative.** While
  it is mounted, its item is in the menu bar. It renders nothing in the window. It takes
  `icon` (an SF Symbols name, or a PNG from the app's assets), `title`, `tooltip`,
  `accessibilityLabel` and `menu`. Menu entries are commands with `onSelect`, `checked`,
  `disabled` and `activates`, separators, submenus, and two native roles, `open` and
  `quit`. A component, like `<Window>`, gives each item an identity, so several items
  are natural; a hook would identify them only by call order, and an imperative API
  would need a host function, a handle space and lifetime rules across reloads.
- **Protocol: one root-scoped replacement declaration, `status_items`, on the native
  startup root.** `{"op":"status_items","root":0,"items":[…]}` replaces the whole list;
  `items: []` declares none and is the start state. As for `menu_bar`, the root must be
  a native one: a JS-opened window root fails `kind`, because status items belong to
  the app, as the menu bar does ([MW-1](MW-1.md)). Rollback restores the previous list, and
  `ChangeSet::status_items` is set only when the final list differs from the pre-commit
  one. dekto-core stores an empty list as no entry, so "declared none" and "never
  declared" are equal.
- **No new event, host function or `__dekto` member.** Command tokens come from the
  session-wide menu token space the menu bar already uses, and a choice posts the
  existing `menu_select` on the main root. Roles post nothing. The feature costs one wire
  bump and no host-interface bump.
- **Limits.** These are dekto-core constants, and every TypeScript mirror is pinned
  ([LIMIT-PINS](LIMIT-PINS.md)):

  | Constant                        | Value  | Bounds                                               |
  | ------------------------------- | ------ | ---------------------------------------------------- |
  | `MAX_STATUS_ITEMS`              | 4      | items in one declaration                             |
  | `MAX_STATUS_MENU_ITEMS`         | 256    | menu entries over every item and level               |
  | `MAX_MENU_DEPTH` (shared)       | 4      | an item's own menu is level 1                        |
  | `MAX_MENU_LABEL_BYTES` (shared) | 256    | one command or submenu label, non-empty, no controls |
  | `MAX_TOTAL_STATUS_LABEL_BYTES`  | 32,768 | all menu labels together                             |
  | `MAX_STATUS_TITLE_BYTES`        | 64     | `title`, non-empty, no controls                      |
  | `MAX_STATUS_TEXT_BYTES`         | 256    | `tooltip` and `label` each, non-empty, no controls   |
  | `MAX_STATUS_SYMBOL_BYTES`       | 64     | `[a-z0-9.]`, no leading, trailing or doubled dot     |
  | `MAX_STATUS_ICON_PATH_BYTES`    | 1,024  | a bundle icon path, non-empty, no controls           |

  An item must have an icon or a title, or nothing would show it. Status menus take no
  keyboard shortcuts. A violation is the apply error `status_items` with one of `count`,
  `depth`, `label`, `label_budget`, `text`, `symbol`, `path`, `content` or
  `duplicate_item`.

  The live decoder and the TypeScript schema refuse every one of these at decode, as
  both do for `menu_bar`. The live decoder checks each rule as it meets the value, in
  `StatusItems::validate`'s order, so its decode error names the reason apply would give,
  at the value that breaks it. Core's serde decoder, the test oracle, leaves the text,
  grammar and cross-list rules to `validate`, so the shared protocol fixtures cannot hold
  those cases: each language's unit tests cover them.
- **Its own types.** dekto-core's status menu is not the menu bar's `MenuItem`: it has no
  shortcuts, its roles are `open` and `quit` rather than the menu bar's, and only it has
  `activates`. The two share the token type, the separator, the label rule, the depth
  limit and the label limit.
- **Native items belong to the process, not to a session.** A `dekto dev` reload or an
  applied update keeps the items on screen, inert, until the new session's first applied
  batch, whether or not it changes the declaration; native then shows that session's
  declaration on the same items, in place, so nothing flickers and Dekto does not move
  them. Items the new session does not declare are removed then, so a batch that leaves
  the list empty removes them all. When the app stops because of an error, each item
  keeps its icon and its menu becomes the stop notice line, "Open _App_" and "Quit
  _App_".
- **Native applies changes at most every 100 ms**, so a title can tick like a clock.
  Only the latest declaration is applied.
- **`activates`.** Opening a `<Window>` does not activate the app, and a status menu is
  chosen while another app is frontmost. A command declared with `activates: true` makes
  native activate the app before it posts the choice, so a "Settings…" window does not
  open behind the frontmost app. Commands without it leave the frontmost app alone.
- **Roles.** `open` ("Open _App_") activates the app and shows the main window. `quit`
  ("Quit _App_") quits as the app menu's Quit does ([QUIT-1](QUIT-1.md) for the quit
  event). Neither waits on JS.
- **Icons.** SF Symbols, and PNGs from the app's assets, drawn 18 points tall with the
  width from the aspect ratio, at most 4:1. A PNG is a template, drawn in the menu bar's
  own ink, unless `template: false`. Native builds the image from pixels dekto-assets has
  already checked, never from the file's bytes. An unknown symbol or a bad PNG is a
  reported warning, not an error: the item shows its title, or the app's name. A sync
  waits at most 250 ms for the icon loads it started, so an item does not show its text
  first unless the file is slow. A session reports at most 16 failing icon sources, each
  once.
- **No packager grant.** Any app may show status items, as it may declare a menu bar or
  open windows. A bundle can show at most four items with at most 256 entries, change
  them ten times a second, and activate the app only when the person picks a command
  that asks for it. It cannot read files outside its assets, load icons from the network
  or a file grant, or post choices itself.
- **The callback rule.** An AppKit callback only posts on a bounded channel, and a
  foreground task delivers, as the quit event handler does. A full channel drops the
  click.
- **Menu-bar-only apps (Stage B) keep the main window and hide it.** An app declares
  `"menuBarApp": true` in package.json; `dekto package` writes `LSUIElement` into
  Info.plist and `menuBarApp` into launch.json, and the runner takes `--menu-bar-app`.
  A bundle can never turn it on or off. In that mode:
  - the process starts with the Accessory activation policy, so it has no Dock icon;
  - the main window opens hidden, and the app does not take focus at launch;
  - **closing the main window hides it instead of quitting.** This amends MW-1's rule
    that closing the main window quits, **for this mode only**; everywhere else it
    stands. When that leaves no window of the app on screen, the app gives the front back
    to the app behind it, because an active app without a window swallows what the person
    types;
  - `open`, and reopening the app from Finder, show the main window again;
  - native always keeps a way to open and quit the app: while no item is declared it
    shows a fallback item with "Open _App_" and "Quit _App_", and when no declared menu
    has the `quit` role it appends "Quit _App_" to the first item's menu;
  - an alert, a file dialog or a quit question whose target is the hidden main window
    shows the window and activates the app first. A window that is on screen behind another
    app stays there for an alert or a file dialog, as in any app;
  - a notification click activates the app as it does in any app, and Dekto changes no
    window: JS decides, for example by mounting a `<Window>`. No JS API shows the hidden
    main window in v1;
  - `dekto dev` keeps the mode; the error screen does not show itself, and the fallback
    item's Open shows it;
  - a stopped app shows the stopped menu only, and Open shows the window with its stop
    notice.

  Stage B was gated: it was to go on only after its on-screen checks passed on a real
  desktop, and otherwise to stop behind its native option with no plumbing. They passed
  (desk-20).

## Why

- **A declaration, not a request.** Invariant 7 asks for native behaviour declared once
  by JS. The menu opens, highlights, shows checkmarks and enabled states in AppKit with
  JS blocked; JS runs only when the person picks a command. Nothing asks JS a question
  and waits, so no host function or service is needed.
- **The main root, like the menu bar.** Status items do not depend on any window
  existing. A `<StatusItem>` inside a `<Window>` registers on the main root, and a
  choice posts there whichever window is key.
- **Process-owned items avoid flicker.** Removing and re-adding items on every reload
  would make them jump and lose the person's ⌘-drag position. There is no default
  status item to restore, unlike the menu bar.
- **Hidden, not absent.** About ten paths in the native session assume exactly one
  main window: its handle, quitting when it closes, alerts as sheets on it, its first
  environment sample, the held frame, the stop notice, the command target, launch
  activation, dev's `window` line and the dev error screen. Each keeps working on a
  hidden window. Removing the window would need all of them redesigned.

## Consequences

- dekto-core gains plain data and limits: `StatusItems`, `StatusItemsError`,
  `StatusRole`, `Op::StatusItems`, `Reason::StatusItems`, `ChangeSet::status_items` and
  `Tree::status_items`. Validation is one iterative walk, linear in the entries.
- An app without `<StatusItem>` sends the same bytes as before.
- The JS side is one module, `status-item.ts`, installed into the main root's
  declarations through an `extend` hook the first time a `<StatusItem>` renders, so an
  app that never imports it ships none of it (`minimalApp` +39 B for the hook and the
  fatal-message row; `statusItem` 1223 B gzip at tray-2).
- dekto-gpui gains one more module allowed `unsafe_code`, for the AppKit status item,
  menu target and image building. All AppKit calls stay in dekto-gpui, on the main
  thread.
- On Linux and Windows the declaration decodes, validates and is retained, and nothing
  is shown.
- Out of v1: a popover or window under the item, a press event without a menu,
  shortcuts and icons in status menus, `data:` and file icon sources, remembered
  positions across launches, a packager grant, and a JS API to show the hidden main
  window.
- Units: tray-1a (core), tray-1b (wire bump and decode), tray-2 (JS `<StatusItem>`),
  tray-3a1, tray-3a2 and tray-3b (native model, wiring and lifetime), tray-4 (AppKit),
  tray-5 (icons), tray-6 (docs), tray-7 (gallery); Stage B: tray-8 (the gated mode),
  tray-9 (plumbing), tray-10 (alerts and dialogs reveal the window, docs, example).
