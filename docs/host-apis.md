# Host APIs for apps

Import these APIs from `dekto`. They describe the main window, the native startup
window, except where [Windows](#windows) says otherwise, and require a protocol-v31
binary (`Window` and `useIsKeyWindow` need protocol v65, `StatusItem` protocol v68). Their familiar names do not imply full React Native
compatibility. There is no browser `window` or `navigator`. `fetch` and the web globals
around it are globals, not imports ([Networking](#networking)).

## What the `dekto` entry exports

The `dekto` entry (`packages/dekto/src/index.ts`) exports components, hooks, the host
APIs below, and the types an app meets in their props, event payloads and hook results.
Of the wire protocol it exports only the 20 types that appear in such a signature:
`AccessibilityRole`, `AccessibilityState`, `AccessibilityValue`, `ChangeTextEvent`,
`FocusGroup`, `ImageErrorCode`, `ImageErrorEvent`, `ImageLoadEvent`, `ImageSource`,
`KeyEvent`, `KeyUpEvent`, `LayerAnimation`, `Locale`, `MenuRole`, `Modifiers`,
`ResizeMode`, `TextRange`, `TextSelection`, `Titlebar` and `TransitionEasing`.
Five of its types exist only to type native modules and add nothing to a bundle:
`NativeModuleTypes`, `TypedNativeModule`, `NativeModuleFor`, `NativeModuleType` and
`NativeFunctionType` ([Typed native modules](#typed-native-modules)). The menu bar
icon's types, `StatusItemProps`, `StatusItemIcon`, `StatusMenuItem` and
`StatusMenuRole`, are the package's own, beside the `StatusItem` component
([Menu bar icons](#menu-bar-icons)), and so are `NotificationContent`,
`NotificationError`, `NotificationPermission` and `NotificationResponse`, beside
`Notifications` and `useNotificationResponse` ([Notifications](#notifications)).

Ops, batches, node props, native events, `PROTOCOL_VERSION` and every `MAX_*` limit are
internal and change with the protocol. There is no `dekto/protocol` subpath; package
tests, gallery tests and scripts import them from `packages/dekto/src/protocol.ts` by
relative path. `packages/dekto/src/public-api.test.ts` pins the exact export list, so
adding or removing a public name edits that list in the same change.

No limit is part of the app contract. Text that is app data is repaired in JS: a lone
surrogate (half an emoji, left by a UTF-16 slice) becomes U+FFFD in every Text,
accessibility text, input text, window title and menu label; accessibility text over
4096 UTF-8 bytes, a window title over 1024 and a menu label over 256 are cut to it on a
code point; a single-line input turns each line break in its `value`, `defaultValue` or
`placeholder` into one space (CRLF into one), as typing and paste do; a title or label
turns each control character into a space, and an empty menu label becomes one space.
In production a List's repeated `keyExtractor` keys get keys of their own and
`stickyHeaderIndices` outside the data are dropped; development throws for both at
render. Values only a developer writes throw a JS error at render, which an error
boundary above catches: one Text string or input text over 1 MiB, a `maxLength` that
is not an integer from 0 to 1,048,576, a menu shortcut native refuses, menu labels over
64 KiB in all, and `accessibilityRole="searchbox"` outside a TextInput. An
accessibility label, hint or tooltip that untyped code (`any`, JSON) passes as a number
or bigint is spoken as `String()` writes it; any other non-string throws at render,
naming the prop unless it is a function or an array. Many other prop
limits throw at render too, and services reject an oversized request with `too_large`.
A TextInput's `maxLength` bounds only what the user types, pastes or composes, as HTML's
`maxlength` does: a `value` or `defaultValue` the app sets may be longer, and the field
shows it unchanged.

Limits apps can still reach that JS does not check, so a value over one stops the
session: more than 100,000 native
operations in one commit (about 16,000 `View`-and-`Text` rows outside a windowed List;
the logged error says how many it needed); a tree deeper than 256; more than 65,536
list metadata rows; a SplitView with more than 256 panes; and the per-commit and
retained totals of text (16 MiB), image data (32 MiB per commit, 64 MiB retained) and
list metadata. When native refuses an app's value, the logged error names the public
API it came through.

Values of the wrong type that only untyped code (`any`, JSON) can pass throw a
TypeError at render that names the prop, which an error boundary above catches: a
truthy `accessibilityState` that is not an object (a falsy one declares nothing), a
`selected` or `expanded` in it that is not a boolean, a `checked` that is neither a
boolean nor `"mixed"`, a TextInput `editable`, `useWindowTitle`'s `edited`, a menu
item's `checked` or `disabled`, a Modal or Sheet `visible` and a ToolbarItem
`selected` that is not a boolean (for example `accessibilityState.selected must be a
boolean`, `selected must be a boolean`); an unknown
`accessibilityRole`, menu item `role`, standard menu name, Modal `animationType` or
ToolbarItem `visibilityPriority` throws naming the value too (`Unknown
accessibilityRole "heading"`, `visibilityPriority must be "low", "standard" or "high":
medium`). `null` in an
`accessibilityState` field declares nothing, as `undefined` does, and a `null`
`edited`, menu item `checked` or `disabled`, Modal or Sheet `visible`, Modal
`animationType` or ToolbarItem `selected` takes its default (for `selected`, a plain
item that is not a toggle). A number as a window title or menu label, a bigint
in either, a missing menu label and a number ComboBox item do not stop the session.

## Appearance and window dimensions

`Appearance.getColorScheme()` and `useColorScheme()` return `"light"`, `"dark"`,
or `null` when a backend cannot identify the window's effective appearance.
Native captures the initial value before your bundle runs.
`Appearance.addChangeListener(({ colorScheme }) => …)` returns a subscription
with an idempotent `remove()` method; it reports later changes, not the initial value.

`Appearance.setColorScheme(scheme)` (needs host interface 6) chooses the app's own
appearance, as React Native's does, for a Settings → Appearance choice of System, Light
or Dark: `"light"` or `"dark"` overrides the system, and `"unspecified"`, `null` or
`undefined` follows the system again. The window, its native controls, sheets and
system colours switch at once; `getColorScheme()`, `useColorScheme()` and change
listeners report the new effective scheme with the next sample, not synchronously, so
read the scheme from them rather than from what you asked for. While a scheme is forced,
a system switch changes nothing. The choice lasts for the session: a `dekto dev` reload
or an update starts following the system, and the new bundle's first render sees the
system's scheme, until it calls `setColorScheme` again. So a bundle that applies a
stored choice at startup renders first in the system's scheme and then, one sample
later, in its own. Asking again for the scheme in force does nothing. Any other value
throws a `TypeError` with `code: "invalid_argument"` that names it.

`Dimensions.get("window")` and `useWindowDimensions()` return a frozen
`{ width, height, scale, fontScale }`. Width and height are content dimensions in
logical points, excluding title bar and chrome. `Dimensions` always describes the main
window; inside a `<Window>`, `useWindowDimensions()` describes that window
([Window hooks](#window-hooks)). `scale` is device scale; `fontScale`
is always 1. Do not multiply logical layout sizes by device scale.
`Dimensions.addEventListener("change", ({ window }) => …)` also returns
`{ remove() }` and reports only later size or scale changes. Only `"window"` is
supported; `"screen"` throws `unavailable` (and is excluded by the TS signature).
Unknown names/events and non-function listeners throw `invalid_argument`.

Getters read a synchronous JS-thread cache and are safe during render. Hooks subscribe
only their callers. Dimensions retain object identity across appearance-only changes;
size-only changes do not notify appearance subscribers. Native publishes at most one
sample per 100 ms (10 samples/s), retaining the latest pending sample. Samples are
**eventually current**, with no ordering guarantee against presses or commits. Native
layout and scrolling update independently, even while JS is blocked. Prefer flex
layout for immediate sizing; use these samples for coarse responsive choices.

Keep subscriptions outside large lists. A stable boundary looks like this (with
`stableSource`, `stableRenderItem` and your `Toolbar` defined by the app):

```tsx
import { memo } from "react";
import { List, useWindowDimensions, View } from "dekto";

const StableRows = memo(function StableRows() {
  return (
    <List source={stableSource} renderItem={stableRenderItem} itemExtent={32} />
  );
});

function App() {
  return (
    <View style={{ flex: 1 }}>
      <ResponsiveToolbar />
      <StableRows />
    </View>
  );
}

function ResponsiveToolbar() {
  const { width } = useWindowDimensions();
  return <Toolbar compact={width < 700} />;
}
```

Only the toolbar subscribes; the list still relayouts natively. `List` calls
`renderItem` for every mounted row whenever it renders. A subscribing parent that
recreates list props can therefore rerender 20,000 eager rows on every sample.
Stable keys alone do not prevent that work; windowed lists can still rerender every
mounted row. If a parent must subscribe, keep source, renderItem and style props
stable behind a memoized boundary. **Rows that subscribe to dimensions request their
own rerenders**; avoid that pattern for large lists. Appearance subscriptions have
the same boundary considerations.

`StyleSheet.hairlineWidth` is the constant 1 point, not `1 / scale`: a window's
`scale` changes as it moves between displays, while a `StyleSheet.create` style is
normalized once, so a value derived from the startup sample would stay wrong on the
other display. One point is a macOS separator's width.

## Windows

`<Window>` opens a native window beside the main window while it is mounted and renders
its children into it. The **main window** is the startup window that `render()` fills;
the runner opens it with the launch options (`--title`, `--width`, `launch.json`), and
it is not a `<Window>`. A `<Window>` is a portal inside the app's one React tree, so
state, context and stores reach it as they reach any child, and opening a window and
filling it is one commit, as emptying and closing it is.

```tsx
import { useState } from "react";
import { Text, useMenuBar, Window } from "dekto";

function App() {
  const [settingsOpen, setSettingsOpen] = useState(false);
  useMenuBar({
    appItems: [
      {
        label: "Settings…",
        shortcut: "cmd+,",
        onSelect: () => setSettingsOpen(true),
      },
    ],
  });
  return (
    <>
      <Editor />
      {settingsOpen && (
        <Window
          title="Settings"
          width={480}
          height={360}
          minWidth={360}
          minHeight={240}
          resizable={false}
          onRequestClose={() => setSettingsOpen(false)}
        >
          <SettingsPane />
        </Window>
      )}
    </>
  );
}
```

Document windows are a list in state, `docs.map((doc) => <Window key={doc.id} … />)`. A
new `key` closes the window and opens another.

`WindowProps`:

| Prop                    | Meaning                                                                                                                                      |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `title`                 | The window's title, repaired as `useWindowTitle` repairs one. It follows later renders                                                       |
| `edited`                | Shows the edited dot in the close button; false by default. It follows later renders                                                         |
| `width`, `height`       | The content size the window opens with, in points                                                                                            |
| `minWidth`, `minHeight` | The smallest content size the person can resize it to, each at most the opening size on its axis; absent, the system minimum                 |
| `resizable`             | Whether the person can resize it; true by default                                                                                            |
| `titlebar`              | The system titlebar (the default), or `{ transparent: true, height? }`: content beneath a transparent bar of 28 to 96 points (52 by default) |
| `onRequestClose`        | Called when the person asks to close the window; unmount the `Window` to close it                                                            |

The size props, `resizable`, `titlebar` and whether `onRequestClose` is set are read
when the window opens. Development warns once when one of them changes later, and the
change is ignored. Development also warns about a `Window` without `onRequestClose`.

**Closing.** The close button, Cmd-W and Close Window in the Window menu do not close a
window by themselves: they call `onRequestClose`, and the window closes when the app
unmounts it, as a `Modal` closes. A window that opened without `onRequestClose` has its
close button disabled, and Cmd-W does nothing in it. `onRequestClose` is also called
when the system could not open the window, so the app can unmount it; the app goes on.
While a sheet is up in a window, its close button is off and Close Window is
unavailable in it; while an alert is up, Close Window is unavailable in every window.
Closing the main window quits the app, as before. Quit closes every window without
calling `onRequestClose`. After an uncaught error stops the app, every window shows the stop notice and
can be closed with its close button or Cmd-W, `onRequestClose` or not. A `dekto dev`
reload, the error screen and an update applied now close every window beside the main
one; the new bundle's first render opens the ones it mounts, at new positions.

**Placement.** A new window opens 22 points right of and below the app's key window, or
centred when none of the app's windows is key. Positions and sizes are not restored on the
next launch.

**Inside a window.** `Modal`, `Sheet`, `Popover`, `Menu`, `Picker` and the date
calendar open in the window they are rendered in. `useWindowTitle` there sets that
window's title. `useMenuBar` declares the app's one menu bar wherever it is called,
and a `StatusItem` is the app's wherever it renders ([Menu bar icons](#menu-bar-icons)).
Each window keeps its own focus: when the person switches windows, the focused field
of the window left behind keeps focus and gets no blur. Put an error boundary inside
each `Window`: a render error no boundary catches stops the whole app, every window
included.

**Main window only.** The menu bar, `Alert.alert` (a sheet on the main window),
`Dimensions.get("window")` and `Dimensions.addEventListener` describe or use the main
window wherever they are called.

**Limits.** These throw at render, for the nearest error boundary:

- a `RangeError` for a size that is not a number above 0 and at most 2^24 points, a
  minimum above the opening size, a titlebar height outside 28 to 96 points, a 16th open
  window (15 besides the main one; a window closed in the same commit does not make
  room, since a commit opens before it closes), and once the session has opened 65,535
  windows ("Window identity space exhausted; restart runtime");
- a `TypeError` for a `resizable` or `edited` that is not a boolean, a `titlebar` of
  another shape, and an `onRequestClose` that is not a function.

The open-window count counts the windows committed open and the windows rendered to
open since the last commit, in the same task. A transition that yields between renders
counts fewer, and then native refuses the 16th window, which stops the session.

### Window hooks

`useWindowDimensions()` and `useTitlebar()` answer for the window the calling component
renders in: its `<Window>`, or the main window outside any. Until a window's first
native sample arrives, they answer from its props and the main window:
`useWindowDimensions()` returns the opening `width` and `height`, the main window's
`scale` and `fontScale: 1`; `useTitlebar()` returns
`{ style: "standard", height: 0, leading: 0 }` for a standard titlebar, or
`{ style: "transparent", height, leading: 0 }` with the declared bar height for a
transparent one. After the first sample they follow that window only; a sample of
another window never changes them. `useColorScheme()`, `Appearance` and `useLocale()`
are the app's, the same in every window.

`useIsKeyWindow(): boolean` is true while the calling component's window is the one of
the app's windows that last became key. The main window is key at start. A `<Window>`
is key from the render that opens it, because the system makes a new window key; when
one commit opens several, the last one opened (the highest root, the outer one of
nested windows) is key. After that the hook follows the key window as the person
clicks between windows. When the key window closes, the window key before it is key
again, unless the system makes another window key, which the hook then follows.
Activating another app changes nothing. The hook rerenders only the components whose
answer changed. To make a menu command act on the front document, register its handler
in a component inside that document's `<Window>` while `useIsKeyWindow()` returns true.

## Menu bar icons

`<StatusItem>` puts an icon in the right-hand side of the macOS menu bar, with an
optional title, tooltip and menu ([TRAY-1](decisions/TRAY-1.md)). While it is mounted,
the app has the item; it renders nothing in the window. In this example `usePendingCount`,
`syncNow` and `Settings` are the app's own:

```tsx
import { useState } from "react";
import { StatusItem, Text, Window } from "dekto";

function App() {
  const [paused, setPaused] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const pending = usePendingCount();
  return (
    <>
      <StatusItem
        icon={{
          symbol: paused ? "pause.circle" : "arrow.triangle.2.circlepath",
        }}
        title={pending > 0 ? String(pending) : undefined}
        tooltip={paused ? "Syncing is paused" : `${pending} files waiting`}
        accessibilityLabel="Sync"
        menu={[
          { label: "Sync Now", disabled: paused, onSelect: syncNow },
          {
            label: "Pause Syncing",
            checked: paused,
            onSelect: () => setPaused((p) => !p),
          },
          { type: "separator" },
          {
            label: "Settings…",
            activates: true,
            onSelect: () => setSettingsOpen(true),
          },
          { role: "open" },
          { role: "quit" },
        ]}
      />
      {settingsOpen && (
        <Window
          title="Settings"
          width={420}
          height={300}
          onRequestClose={() => setSettingsOpen(false)}
        >
          <Settings />
        </Window>
      )}
      <Text>Main window content</Text>
    </>
  );
}
```

`StatusItemProps`:

| Prop                 | Meaning                                                                                                               |
| -------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `icon`               | `{ symbol }`, an SF Symbols name, or `{ bundle, template? }`, a PNG in the app's assets ([icons](#status-item-icons)) |
| `title`              | Short text beside the icon, or alone: a counter, a short status, a clock. At most 64 UTF-8 bytes                      |
| `tooltip`            | Shown when the pointer rests on the item. At most 256 UTF-8 bytes                                                     |
| `accessibilityLabel` | What VoiceOver reads for the item. At most 256 UTF-8 bytes                                                            |
| `menu`               | The menu a click opens (`StatusMenuItem[]`); without one the item is an indicator and a click does nothing            |

An item needs an `icon` or a `title`, so the person can see it. Items keep the order
they first mounted in; an item that unmounts and mounts again goes after the others.
A `<StatusItem>` inside a `<Window>` is still the app's: it does not depend on that
window, and it goes away when React unmounts it with the window.

**The menu.** A click opens it natively, even while JS is busy, and JS runs only when
the person picks a command. Entries (`StatusMenuItem`) are:

- a command, `{ label, onSelect, checked?, disabled?, activates?, id? }`: `onSelect`
  runs when the person picks it, `checked` shows a checkmark, `disabled` greys it out,
  and `id` is the app's own metadata, never sent to native;
- a separator, `{ type: "separator" }`;
- a submenu, `{ label, items }`, up to four levels deep counting the item's own menu;
- a native role (`StatusMenuRole`): `{ role: "open" }` is "Open _App_", which brings the
  app to the front and shows its main window, and `{ role: "quit" }` is "Quit _App_",
  which quits as the app menu's Quit does. _App_ is the app's name. Roles never run JS
  and work even after the app stopped.

Status menus take no keyboard shortcuts.

**`activates`.** Opening a `<Window>` does not bring the app to the front, and the
person picks a status menu command while another app is in front. A command with
`activates: true` brings the app to the front before `onSelect` runs, so a Settings
window it opens appears in front. Leave it off for commands that change something in
the background ("Pause Syncing"), so the app the person is using stays in front.

**Updates.** Change the props and the item follows: the menu bar shows the latest props
at most 10 times a second, so a title can tick like a clock, and changes in between are
skipped. An icon swap from JS is fine; a bundle PNG is loaded once and kept while it is
one of the 8 most recently used.

### Status item icons

- `{ symbol: "cloud.fill" }` names an SF Symbol: lowercase letters, digits and single
  dots, at most 64 bytes. It is drawn in the menu bar's own ink in Light, Dark and when
  the item is highlighted.
- `{ bundle: "icons/sync.png" }` names a PNG in the app's `assets` folder (at most 1024
  UTF-8 bytes, no control characters), the folder Image's `{ bundle }` sources come
  from. It is drawn 18 points tall at any size, as wide as its aspect ratio makes it, so
  **ship it 36 px tall** to be sharp on a Retina display; a 16 or 18 px PNG looks soft
  there. At most 256 KiB, 256 px a side, and 4 times as wide as tall. PNG only.
- A PNG is a template unless you say `template: false`: draw it black on transparency,
  and only its alpha counts; it is drawn in the menu bar's own ink like an SF Symbol.
  `template: false` keeps its colours, for a red recording dot for example.

An icon that cannot show is not an error: an SF Symbol name the system does not have,
or a PNG that is missing, outside the assets folder, not a PNG, over the limits or
broken. The item shows its title, or the app's name without one, and the app goes on.
`dekto dev` prints one warning per icon, for example `[runner] render: status item 0:
its icon file is missing; showing its title or the app's name` (items counted from 0
in mount order; the path is not printed). A packaged or plain runner prints it on
stderr as `[warn] render: …`. While a PNG loads, a new item waits up to 250 ms for it
before it shows, and a shown item keeps its old icon for as long; a slower file shows
the text until it arrives.

### Status item text and limits

Text is repaired as `useMenuBar` repairs labels: a control character becomes a space,
a lone surrogate U+FFFD, a value that is not a string is converted with `String`, and
the text is cut on a code point to its limit. An empty title, tooltip or accessibility
label counts as absent, and an empty menu label becomes one space. An icon path is
never repaired, since it would name another file.

At render `StatusItem` throws, for the nearest error boundary:

- a `TypeError` for an item with neither an icon nor a title, a symbol name or icon
  path native refuses, a `template`, `checked`, `disabled` or `activates` that is
  neither a boolean nor absent (`null` is absent), an unknown role, an `onSelect` that
  is not a function, menus nested deeper than four levels, or more than 256 menu
  entries or 32,768 bytes of menu labels over all of the app's items;
- a `RangeError` for a fifth item: an app has at most four.

The totals and the item count are over all of the app's items: those mounted and those
rendered in the same task, an item rendered again counting as it renders now. An item
that unmounts in the same commit still counts, so replacing one of four items with
another in one commit throws: unmount first, or keep the item and change its props. A
render that React splits over several tasks (a long transition) counts only the items
rendered in the task it is in, so it can still reach native with too many items or
entries; native then refuses the batch and the session stops with "Dekto rejected a
malformed commit at …" naming the place, as for `<Window>`'s count.

Children of a `<StatusItem>` are ignored; a development build warns once per item.

### Status items across reloads and errors

The items belong to the app's process, not to one bundle. A `dekto dev` reload or an
update applied now keeps them on screen, inert, until the new bundle's first commit:
until then their commands do nothing, while Open and Quit still work. The new bundle
then shows its own items on the same native items, which are updated in place rather
than removed and added again, so nothing flickers; items it does not declare go away. The `dekto dev`
error screen removes them. After an uncaught error stops the app, every item keeps its
icon and title, and its menu becomes "This app stopped because of an error.", "Open
_App_" and "Quit _App_".

### What status items do not do

Status items show on macOS only; on other platforms the declaration is checked and
kept, and nothing is shown. Not in this version: a popover or window under the item, a
press event for an item without a menu, keyboard shortcuts and icons in status menus,
`data:` and file icon sources, positions remembered across launches, and apps without a
Dock icon.

## Updates

```ts
import { Updates, useUpdateStatus } from "dekto";

const { running, pending, check } = Updates.getStatus();
```

`Updates.getStatus()` and `useUpdateStatus()` return this session's update status, a frozen
`{ running, pending, check }` (needs host interface 4). It is read-only: nothing in it can
change what runs.

- `running` is `{ kind, sequence, trial }`, what this session runs: `kind` is `"embedded"`
  (the package given to the runner) or `"stored"` (a package from the update store),
  `sequence` its signed sequence, and `trial` whether it is a new install still being judged.
- `pending` is the sequence of an installed package the next launch tries, or `null`.
- `check` is this launch's check of its update source: `"none"` (no source, a trial launch,
  a busy store), `"checking"`, then `"installed"`, `"nothing_newer"` or `"failed"`.

A runner without update settings (`dekto-runner bundle.js`, `dekto dev`) runs its bundle as
embedded package 0, below every sequence `dekto build` writes:
`{ running: { kind: "embedded", sequence: 0, trial: false }, pending: null, check: "none" }`.
So a sequence can be compared without a null check, and `check: "none"` claims no check.

Native fills the status before your bundle runs, so the first render already sees what the
launch chose. It changes at most twice in a session: when the check ends (`check` and, for
an install, `pending`) and when a trial is judged (`trial` becomes `false`; one that is
rejected is replaced in the window, and the session that replaces it starts with the status
of what it runs). `Updates.addChangeListener((status) => …)` reports each later change, once,
never the current value, and returns a subscription with an idempotent `remove()`; a
listener that is not a function throws `invalid_argument`. The status carries no error text,
path, URL or key: the runner's `[update]` lines on standard error say why
([ota.md](ota.md#running-with-updates)). An app that imports neither name pays nothing for
them in its bundle.

`Updates.applyPending()` tries the pending package now, in the same window, instead of at the
next launch. It returns nothing and never waits: it only asks, and native decides on a thread
of its own. It throws `code: "unavailable"` (an `Error`) when nothing can be applied: `pending`
is `null`, this session runs a trial, `check` is still `"checking"`, an apply was already
asked for in this process (whatever came of it), or the runner has no update settings
(`dekto dev` included). A taken request goes on exactly as a launch of that trial would
([ota.md](ota.md#applying-the-pending-package-now)):

- The window shows the package in a new session, whose status is `running: { kind: "stored",
  sequence: N, trial: true }` with `pending: null`; this session ends, so save what the user
  would lose first. Until the new session's first commit the window keeps this one's last
  frame, inert.
- When it settles (10 s after its first commit) it is committed and its status changes to
  `trial: false`; the next launch runs it.
- When it throws or never commits within 30 s it is rejected, and what ran before (or the
  package before that) replaces it in the window, without a "stopped" notice.
- When it cannot be tried at all (its files changed on disk, say), or the window cannot
  start its session, nothing changes: this session goes on, its status still names the
  package as `pending`, the reason is an `[update]` line, and the app cannot ask again until
  the next launch.

## Clipboard

```ts
await Clipboard.setString("Hello from Dekto");
```

`setString(text): Promise<void>` submits plain text, including empty text, NUL,
line breaks and Unicode, up to **1 MiB (1,048,576 UTF-8 bytes)**. Oversized text and
lone surrogates reject; nothing is coerced or truncated. Success means best-effort
native submission, without a guarantee of clipboard persistence. There is no rich
text, image or synthesized file-path API.

`getString(): Promise<string>` currently rejects `permission_denied` by default.
Even with a native read grant it rejects `unavailable`: no bounded native clipboard
reader has been established. These rejections never call the platform reader.
A `getString()` or `setString()` whose rejection nobody catches is reported (in the
terminal, and on the error screen under `dekto dev`) and the app goes on.

Native Edit Copy/Paste and keyboard shortcuts are separate. They follow native focus
and selection, work while JS is blocked, and do not route through these Promises or
use these explicit-service grants. These methods do not expose selected text.

## Linking

`Linking.canOpenURL(url): Promise<boolean>` checks native policy and whether an OS
handler is currently discoverable. It opens nothing. A syntactically valid denied
URL resolves `false` without probing OS handlers, as does an allowed URL with no
handler. Invalid input rejects. A `true` result cannot guarantee a later open succeeds.

`Linking.openURL(url): Promise<void>` resolves when the OS accepts the request;
it does not promise page loading, network success or a safe navigation destination.
OS refusal rejects `open_failed`. The adapter is implemented on macOS; unsupported
platforms reject `unavailable`.
A rejection nobody catches is reported (in the terminal, and on the error screen under
`dekto dev`) and the app goes on.

HTTPS is allowed by default. HTTP and address-only mailto require native grants;
file, javascript, data and custom schemes are always denied. Denied opens reject
`denied`. URLs must be absolute primitive strings of 1–8,192 UTF-8 bytes. HTTP(S)
requires a host and forbids credentials. Supply Unicode hosts as ASCII IDNA and
Unicode paths as percent-encoded URI text. Hosts accept ASCII DNS, canonical IPv4
or bracketed IPv6 without zone identifiers; ports must be decimal in 0–65535.
Whitespace, controls, backslashes, lone surrogates, malformed percent escapes and
encoded C0/DEL controls reject. Mailto accepts one ASCII dot-atom address with a
DNS/IPv4 domain, without headers, query, fragment or percent escapes. Its local part
uses letters, digits and `!$&'*+-/=_~.` only, and cannot start with `//`; the
other RFC 5322 characters (`` ` { | } ^ ``) reject `invalid_argument` because macOS
would rewrite them. See the
[protocol URL grammar](protocol.md#linking) for the full contract.
There are no incoming-link subscriptions, initial-URL, settings or intent methods.

## Native modules

```ts
import { NativeModules } from "dekto";

const files = NativeModules.get("files"); // NativeModule | null
if (files !== null && files.version >= 1) {
  const text = await files.call("readText", "/tmp/a.txt");
  const remove = files.addListener("changed", (value) => {});
}
```

A native module is Rust code compiled into the app's own runner, which registers it with
`dekto_runner::main(Modules::new().with(module))`
([host.md](host.md#native-modules-host-interface-5)); package.json `"dekto".native`
names that runner's crate and the modules the bundle needs ([dev.md](dev.md)), and
[native-modules.md](native-modules.md) is the guide to writing them. The stock
runner has none, so there `get` is `null` for every name and `list()` is empty, as they are
on a runner older than host interface 5. An app that does not import `NativeModules` pays
nothing for it in its bundle.

- `NativeModules.list()` is the runner's registry, frozen, in registration order: one
  `{ name, version, functions }` per module, which a bundle cannot change.
- `NativeModules.get(name)` is the module registered as `name`, the same object on every
  call, or `null`. Its `name`, `version` and `functions` are the registry's.
- `module.call(functionName, ...args)` calls the function on the module's own thread and
  returns a Promise of its result; it never throws and never waits. The arguments go to the
  runner as one array, and the runner checks them, not JS. Each argument and the result is
  a `NativeValue`: `null`, a boolean, a finite number, a string, a `Uint8Array` (bytes), an
  array of them or a plain object of them, in key order. Calls to one module run one at a
  time, in the order they were made.
- `module.addListener(event, listener)` calls `listener` with the value of each later event
  of that name the module emits, after the listeners added before it, and returns a remover
  that is idempotent. Each call adds a separate subscription, even for the same function. A
  listener that throws is logged as an error and the app goes on; the others still hear
  the event. Event names are not checked: a name the module never emits is never heard. On a
  runner whose interface 5 predates module events, `addListener` subscribes nothing,
  never throws, and returns a remover that does nothing.

An event a module emits before its call returns reaches its listeners before that call's
Promise settles. Events and results travel in one queue per session, in the order the
module posted them; events emitted while no listener is subscribed are dropped.

A rejected call carries the code of every service's error
([Concurrency, rates and errors](#concurrency-rates-and-errors)): `no_module` when the
runner has no such module or function, `module_failed` when the module returned its own
error, with that error's code in `error.reason` (the `NativeModuleError` type) and its
message in `error.message`, and `module_crashed` when the module panicked in this call or
an earlier one (it takes no more calls); also `invalid_argument` for an argument that is
not a `NativeValue`, `too_large` for arguments or a result over the runner's caps
([host.md](host.md#native-modules-host-interface-5)), `busy`, `not_ready`, `reentrant`,
`stopped` and `token_exhausted`. A module function is native authority that every bundle
the app runs can call, including every update and every npm dependency in it: a module
treats its arguments as untrusted.

### Typed native modules

`NativeModules.get` is generic over the module's name. A declaration file in the app's
TypeScript program that augments the `NativeModuleTypes` interface of `"dekto"` types each
module it names:

```ts
// src/native-modules.d.ts
export {};

declare module "dekto" {
  interface NativeModuleTypes {
    ticker: {
      functions: {
        start: { args: []; result: null };
        running: { args: []; result: boolean };
      };
      events: { tick: number };
    };
  }
}
```

For a name the file declares, `get` returns a `TypedNativeModule` or `null`. Its `call`
takes only a declared function name, followed by that function's `args` tuple, and resolves
to its `result`. Its `addListener` takes only a declared event, and the listener receives
that event's payload type. So `tsc` reports a misspelled function or event, a wrong argument
type or count, and a result or payload used as the wrong type. Any other name, and a name
typed as `string` instead of a literal, gives the untyped `NativeModule`, so an app without
the file type-checks as before. `NativeModuleFor<Name>` is what `get` returns for `Name`.
Each member must fit `NativeModuleType`, with every function a `NativeFunctionType`; a
member that does not fit stays untyped. The file must be a module, as the `export {};` above
makes it: in a file with no top-level `import` or `export`, `declare module "dekto"`
replaces the package's types instead of adding to them. Typing costs no bundle bytes,
because `get` returns the same object either way. The runner still checks every argument,
so a call the types allow but the module refuses rejects as described above.

`dekto dev` writes this file from the app's runner (`"dekto".native.types`, default
`src/native-modules.d.ts`; [dev.md](dev.md#module-types-on-start)), and the app's
tsconfig.json must include it. How a module declares its types, and how they map to
TypeScript, is in [native-modules.md](native-modules.md#typed-modules).

## Storage

```ts
import { useState } from "react";
import { AsyncStorage, Storage } from "dekto";

const [count, setCount] = useState(() => Number(Storage.getItem("count") ?? 0));
// In the press handler:
setCount(count + 1);
Storage.setItem("count", String(count + 1));
const draft = await AsyncStorage.getItem("draft"); // string | null
```

Each app has one key-value store (needs host interface 7) that keeps strings, as React
Native's AsyncStorage and the browser's `localStorage` do; store anything else with
`JSON.stringify`. The runner keeps it for the whole process, so a `dekto dev` reload or
an update that replaces the session sees every write made before it. An app that
imports none of the three names pays nothing for them in its bundle.

`Storage` is synchronous. Each call has taken effect for every later call, in this
session and the next, when it returns:

- `getItem(key)` is the stored string, or `null`.
- `setItem(key, value)` stores `value` under `key`; `removeItem(key)` removes it (a
  missing key is no error); `clear()` removes every key of the app.
- `getAllKeys()` is every key, in code point order. There is no `length` or `key(index)`.
- `persistent` says whether changes reach the disk, asked anew at each read. It is
  `false` when the run has no app id, `HOME` cannot name a place for the store, another
  instance of the app holds it, or a newer Dekto wrote it; changes then last only as long as the process, nothing
  throws, and the runner prints one `[storage]` line saying why.

Unlike the services, `Storage` may be read during render: it emits no work and, on a
runner with storage, never throws for a well-formed key, so a `useState` initializer can start from a stored
value without a first frame that shows the default. Write from handlers and effects, as
with any side effect.

`AsyncStorage` has React Native's names and results over the same data: `getItem`,
`setItem`, `removeItem`, `getAllKeys`, `clear`, `multiGet(keys)` (each key with its
value or `null`, in the order asked), `multiSet(pairs)` (every pair or, when the call is
refused, none; a repeated key's last value wins) and `multiRemove(keys)`. Each is an
`async` function, so it never throws: every refusal rejects. Porting from React Native
changes one import line. `mergeItem`, `multiMerge`, `flushGetRequests` and the legacy
callback arguments are left out, so code that uses them fails to compile.
`useAsyncStorage(key)` returns `{ getItem(), setItem(value), removeItem() }` bound to
`key`; it holds no React state and calls nothing itself.

A call that returns, or an `AsyncStorage` Promise that resolves, has changed the store,
not yet the disk: the runner writes changes shortly after, and a clean quit writes
everything first, waiting at most 1 s. A crash loses at most the last moment of
changes, never part of one call. A disk write that fails later is retried and reported
on standard error, never to JS. `dekto dev` keeps a store of its own, apart from the
installed app's. [storage.md](storage.md) has where the store lives, its file format and
what survives a crash.

A refused call changes nothing. `Storage` throws, and `AsyncStorage` rejects with, an
`Error` (the `StorageError` type) whose own enumerable `code` is
([Concurrency, rates and errors](#concurrency-rates-and-errors)):

- `invalid_argument`: a key or value that is not a string or holds a lone surrogate,
  or a `multiSet` argument that is not an array of `[key, value]` arrays;
- `too_large`: a key over 1,024 UTF-8 bytes, over 8 MiB of keys and values in one
  call, or more than 65,536 keys in one call;
- `storage_full`: the call would take the store past 8 MiB (each entry's key and value
  bytes plus 64) or 65,536 keys;
- `reentrant` or `stopped`, host states a running app does not meet;
- `unavailable`: the runner is older than host interface 7, so it has no storage.

## Notifications

```tsx
import { useState } from "react";
import { Notifications, useNotificationResponse } from "dekto";

function Inbox({ chats }: { chats: Chat[] }) {
  const [open, setOpen] = useState<string | null>(null);
  // In the root component, so clicks reach the app from its first commit on.
  useNotificationResponse(({ data }) => {
    if (data !== null && chats.some((chat) => chat.id === data)) setOpen(data);
  });
  // …
}

async function announce(message: Message) {
  let permission = await Notifications.getPermission();
  if (permission === "undetermined")
    permission = await Notifications.requestPermission();
  if (permission !== "granted") return; // "denied", or "unavailable" on a bare runner
  await Notifications.post({
    id: `chat-${message.chatId}`, // one notification per chat, replaced by the newest
    title: message.from,
    body: message.text,
    data: message.chatId,
    sound: true,
  });
}
```

`Notifications` posts macOS notifications for the whole app and hears the clicks on them
(needs host interface 9). Notifications belong to the app, not to a window: a call names
no window, and a click goes to whatever session runs when it comes. An app that imports
neither name pays nothing for them in its bundle.

| Call                                                                 | What it does                                                                                                                                                                                                                                                                                                                                                      |
| -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Notifications.getPermission(): Promise<NotificationPermission>`     | The permission, without a prompt. Where notifications cannot work it resolves `"unavailable"` instead of rejecting, so it is the feature check an app runs before it offers a "Notify me" switch. Other refusals (`rate_limited`, `busy`, …) reject.                                                                                                              |
| `Notifications.requestPermission(): Promise<NotificationPermission>` | Asks macOS for permission to show alerts and play sounds, and resolves the permission once the request is answered. macOS is expected to show its prompt only while the permission is `"undetermined"`. Rejects `unavailable` where notifications cannot work.                                                                                                    |
| `Notifications.post(content): Promise<string>`                       | Posts a notification and resolves its id once macOS accepted it. Never prompts: it rejects `not_allowed` unless the permission is `"granted"`.                                                                                                                                                                                                                    |
| `Notifications.addResponseListener(listener): { remove(): void }`    | Calls `listener({ id, data })` for each later click on one of this app's notifications, whichever session posted it, after the listeners added before it. Each call adds a separate subscription; `remove()` is idempotent. A listener that is not a function throws `invalid_argument` (a `TypeError`). On a runner without notifications it subscribes nothing. |
| `useNotificationResponse(handler)`                                   | The same while the component is mounted. The latest handler is called, so a new handler each render subscribes nothing new.                                                                                                                                                                                                                                       |

`NotificationPermission` is `"granted"` (provisional and ephemeral permission count as
granted), `"denied"` (refused, or turned off in System Settings), `"undetermined"`
(nobody has asked yet) or `"unavailable"`.

`NotificationContent` is `{ title, subtitle?, body?, id?, data?, sound? }`:

- `title` is required and not empty.
- Posting again with the same `id` asks macOS to replace the earlier notification.
  Without an `id`, native makes a new one (a UUID), so a new notification never replaces
  one left from an earlier run.
- `data` is one string that comes back with the click. Native keeps it in the
  notification's user info, so a click after a reload, an update or a relaunch still carries
  it. Apps that need structure use `JSON.stringify`.
- `sound: true` asks for the default notification sound.
- A field whose value is `undefined` is left out. Any other key, a typo, a symbol or a
  non-enumerable key included, rejects `invalid_argument` before anything is sent.
- Native checks every type, size and character: title and subtitle at most 1,024 UTF-8
  bytes, body and data at most 4,096, id 1 to 256. NUL is refused in every field; other C0
  controls are refused in the title, subtitle and id, and in the body except line feed
  and tab. Over a
  cap is `too_large`; any other rule is `invalid_argument`.

### Clicks

- A click changes no window. JS decides what to show, for example by opening a `<Window>`.
- The first `Notifications` call of the launch, or the first response listener (the
  hook's first mount included), installs the app's notification centre, which is what
  lets clicks reach the app. Until one of them runs, a click on a notification left from
  an earlier launch is lost. An app that cares adds its listener in its root component.
- The click that launched the app is not delivered: the app starts as it always does.
- Clicks follow the running session: a click on a notification posted before a
  `dekto dev` reload or an update apply reaches the session that runs now. Expect ids
  this session never posted; `data` is how the app recognises them.
- A listener that throws is reported (`console.error("Dekto Notifications listener
  failed", …)`), and the others still run.
- If installing fails for a reason other than `unavailable` (for example `not_ready`,
  when a listener is added at the bundle's top level before the first render), the
  facade reports it with `console.error("Dekto Notifications listen failed", …)` and the
  next listener added asks again.

### Where notifications work

macOS gives notifications only to a process inside a `.app` with a bundle identifier.
Outside one, touching the notification system would end the process, so Dekto checks
first and answers `unavailable` without touching it
([NTF-1](decisions/NTF-1.md)).

| How the app runs                                                | Notifications                                                                                                                                                                                                                                                                                                   |
| --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| A bare runner: `dekto-runner bundle.js`, `pnpm gallery`, a test | `unavailable`, and the runner prints one `[notifications]` line on stderr, the first time a call is answered so ([host.md](host.md#notifications-host-interface-9))                                                                                                                                             |
| `dekto dev` with `"dekto".app`, on macOS                        | The runner runs as `<Name> Dev.app`, id `<app id>.dev`, so Dekto uses the notification centre, under a permission of its own apart from the packaged app's ([dev.md](dev.md#notifications-under-dekto-dev)). When the run quits, the runner asks macOS to remove every delivered notification of `<app id>.dev` |
| `dekto dev` without `"dekto".app`                               | `unavailable`, as a bare runner                                                                                                                                                                                                                                                                                 |
| A packaged app (`dekto package`), ad hoc or Developer ID signed | Inside `<Name>.app`, id `"dekto".app`, so Dekto uses the notification centre ([packaging.md](packaging.md#notifications))                                                                                                                                                                                       |
| An app's own runner (`"dekto".native`)                          | As the rows above, by how it was started                                                                                                                                                                                                                                                                        |
| Any platform but macOS                                          | `unavailable`                                                                                                                                                                                                                                                                                                   |

**Not verified.** Nobody has yet watched notifications on screen. Dekto's side is tested:
a real bare runner answers `unavailable` and goes on, and what a packaged app's runner
asks of macOS's notification centre is tested against a stand-in for it. What macOS does with those requests is expected, not checked: the
prompt, the banner with the app's name and icon, the sound, replacing a notification by
id, bringing the app forward on a click, and above all whether macOS lets an ad hoc
signed app, or the unsigned dev app, ask for permission and post. If macOS refuses one,
Dekto turns that into `requestPermission` rejecting `notification_failed`, or `post`
rejecting `not_allowed`.

### Limits and errors

Every `Notifications` method but `addResponseListener` returns a Promise and never
throws synchronously; each refusal rejects with a `NotificationError` (`code: HostApiErrorCode`)
([Concurrency, rates and errors](#concurrency-rates-and-errors)):

- `unavailable`: notifications cannot work here (above), the native policy turned them
  off, or the runner is older than host interface 9. `getPermission` resolves
  `"unavailable"` instead.
- `not_allowed`: a post while the permission is not `"granted"`, or macOS refused this
  app.
- `notification_failed`: macOS refused an allowed call for another reason, or native
  lost the call's answer. The error does not say which macOS error it was.
- `invalid_argument`, `too_large`: the content, above.
- `busy`: 8 calls of this session are in flight (a call is in flight until JS takes its
  answer), or too many answers wait for the main thread.
- `rate_limited`: posts take one token from a bucket of 10 that refills one every 3 s;
  `getPermission` and `requestPermission` share a bucket of 2 that refills 10 a second.
  Both buckets are the process's, so a reload or an update apply does not refill them.
- `not_ready`, `reentrant`, `stopped`, `token_exhausted`, `submission` and
  `window_closed`: host states a running app does not meet.

Nothing here stops the app, and an uncaught rejection is reported as any other is.

## Networking

```ts
const response = await fetch("https://api.example.com/items?page=1", {
  headers: { accept: "application/json" },
  signal: AbortSignal.timeout(10_000),
});
if (!response.ok) throw new Error(`HTTP ${response.status}`);
const items: unknown = await response.json();
```

`fetch`, `Headers`, `Request`, `Response`, `AbortController`, `AbortSignal`, `Event`,
`EventTarget`, `URL`, `URLSearchParams`, `TextEncoder` and `TextDecoder` are globals
(needs host interface 7), as in a browser, and `atob`, `btoa` and `DOMException` come
with the engine. Nothing is imported and an app's bundle pays nothing for them, so a
library that calls the global `fetch` works unchanged. Each class's exact behaviour is in
[host.md](host.md#web-globals-host-interface-7). `fetch` needs no window and no first
render: a bundle may start requests at module top level. A status outside 200–299
resolves, as in a browser; only a failure rejects.

The gallery's card 44, Network (`examples/gallery/src/cards/network.tsx`), fetches a URL
you type, shows the status, header and byte counts and the body's start, and cancels
with an `AbortController`; it fetches nothing until you press Fetch.

### Where requests may go

- `https://` to any host.
- `http://` only to this machine, written as `localhost`, an IPv4 address in 127.0.0.0/8
  (`127.1` reads as `127.0.0.1`) or `[::1]`, on any port. That covers a local dev server.
  A name that merely resolves to loopback does not count, nor do `localhost.` with a
  trailing dot, `[::ffff:127.0.0.1]` or `0.0.0.0`. Nothing goes over the network in
  clear text.
- Every other scheme (`file:`, `data:`, `blob:`, `ftp:`, `ws:`, custom ones) is
  refused.

A refused URL rejects with `code: "denied"` before anything connects. A URL with a user
name or password is a `TypeError` when the `Request` is made; credentials go in headers.
There is no allowlist and no setting that widens or narrows this. No port is refused.

### Redirects

With `redirect: "follow"`, the default, the runner follows 301, 302, 303, 307 and 308
when the response has a `Location`, at most 20 times; the 21st redirect fails `redirect`
and is never requested. 300, 304, 305, 306 and a redirect without `Location` resolve as
the response itself. Every target is checked against the rules above before it is
requested, so a `Location` with a user name or password is `denied`.

- A redirect never moves a request onto this machine from elsewhere: a target on this
  machine (`localhost` or a name under it, 127.0.0.0/8, `0.0.0.0` or `[::1]`, however
  spelled, over http or https, on any port) is `denied` unless the URL that redirected
  was on this machine too. A public name that resolves to loopback is not caught, since
  no name is resolved before the request.
- 301 and 302 after a POST, and 303 after anything but GET or HEAD, continue as a GET
  without a body, and `content-encoding`, `content-language`, `content-location` and
  `content-type` go with the body. 307 and 308 resend the method and body.
- A hop to another origin (scheme, host or port) drops `authorization`, `cookie` and
  `proxy-authorization` for the rest of the chain, even back on the first origin.
- More than one `Location`, or one that does not parse, is `protocol`; a target over
  32,768 bytes is `too_large`.
- `redirect: "error"` fails `redirect` on any redirect status. `redirect: "manual"`
  resolves with the redirect response itself (its status, `location` header,
  `redirected: false`), as Node and Deno do.

`response.url` is the final URL, without a fragment, and `response.redirected` says
whether a redirect was followed. The fragment is never sent.

### What differs from a browser

- **Bodies are buffered.** `fetch` resolves once the whole body has arrived, and `body`
  is always `null`: there is no `ReadableStream`, so `response.body.getReader()` throws a
  `TypeError`. Read with `text()`, `json()`, `arrayBuffer()` or `bytes()`. Server-sent
  events, token-by-token LLM output and long polls wait for the body to end, or fail
  `timeout` at the 300 s deadline. Aborting after `fetch` resolved changes nothing.
- **No `Blob` or `FormData`.** `blob()` and `formData()` reject with `code:
  "unsupported"`, and such a body is a `TypeError`. Build a multipart body yourself as
  bytes. An object that is not a string, `URLSearchParams`, `ArrayBuffer` or view is a
  `TypeError`, never sent as `"[object Object]"`.
- **No cookie jar.** `Set-Cookie` headers are visible through
  `response.headers.getSetCookie()`; send a `Cookie` header yourself. `credentials`,
  `mode`, `cache` and the other browser options are accepted and ignored.
- **No origin.** There is no CORS, no preflight, no opaque response and no forbidden
  request header. The runner owns `accept-encoding`, `connection`, `content-length`,
  `expect`, `host`, `keep-alive`, `proxy-connection`, `te`, `trailer`,
  `transfer-encoding` and `upgrade`, and drops them if a request sets them.
- **`statusText` is always `""`.** The client does not keep the reason phrase.
- **gzip only.** Every request sends `accept-encoding: gzip`, and a response whose one
  `Content-Encoding` is `gzip` or `x-gzip` is inflated; `content-encoding` and
  `content-length` stay in its headers, as in a browser. Any other encoding (`br`,
  `deflate`, a list) arrives as the server sent it.
- **Default headers.** `user-agent` is `dekto/<version>`, the Dekto release the runner
  was built from (an app's own runner too), which says nothing about the app, the user or
  the machine, and `accept` is `*/*`; a request may set
  either. A POST or PUT without a body sends `content-length: 0`.
- **Header values** may not hold a control character other than tab; native refuses one
  (`invalid_argument`) where browsers refuse only NUL, CR and LF.
- **No proxy** (system or environment) and **HTTP/1.1 only**.
- **No `XMLHttpRequest`, `WebSocket` or `EventSource`**, so a library that needs one of
  them does not work.

If your TypeScript configuration includes the DOM library, it types members Dekto does
not have (`body` as a stream, `blob()`, `FormData`); they fail at run time as above.

### Limits

| Limit                                          | Value                                                                                  | Past it                      |
| ---------------------------------------------- | -------------------------------------------------------------------------------------- | ---------------------------- |
| URL                                            | 32,768 UTF-8 bytes                                                                     | `too_large`                  |
| Method                                         | 64 bytes                                                                               | `too_large`                  |
| Request headers                                | 128, and 65,536 bytes of names and values                                              | `too_large`                  |
| Request body                                   | 16 MiB                                                                                 | `too_large`                  |
| Response head                                  | 65,536 bytes and 128 headers                                                           | `protocol`                   |
| Response body, on the wire and after inflation | 16 MiB                                                                                 | `too_large`                  |
| Requests in flight per session                 | 256                                                                                    | `busy`                       |
| Request bodies held per session                | 32 MiB                                                                                 | `busy`                       |
| Arrived bodies JS has not taken, per session   | 32 MiB                                                                                 | `busy`; queued requests wait |
| Requests running at once, per process          | 6, all hosts; the rest queue in order                                                  | they wait                    |
| Redirects                                      | 20                                                                                     | `redirect`                   |
| Connect                                        | 15 s per name lookup and per connect with its TLS handshake                            | `timeout`                    |
| Idle                                           | 60 s between two reads or two writes                                                   | `timeout`                    |
| Deadline                                       | 300 s from when a worker starts the request, redirects and the last body byte included | `timeout`                    |

The limits are Rust constants in `dekto_core::http`, and the six workers are
`dekto_net::MAX_WORKERS`. A `Content-Length` over 16 MiB fails before any body byte is
read, and a gzip body fails once it inflates past 16 MiB, so a decompression bomb costs at most 16 MiB; a body whose compressed size is over
16 MiB fails too. A body shorter than its `Content-Length` is `protocol`. Time spent
waiting for one of the six workers does not count towards the deadline: for a bound on
the whole call, pass `AbortSignal.timeout(ms)` as the `signal`.

### Abort

With an aborted `signal`, `fetch` rejects with `signal.reason` and sends nothing.
Aborting a request in flight rejects its promise with `signal.reason` at once, inside
`abort()`. A queued request then never reaches the server; a running one has its
connection closed, unless it is still looking up the host name or connecting, which ends
within the 15 s connect limit. A POST the server already received may have had its
effect: the app cannot learn the outcome.

### Certificates

HTTPS certificates are verified by macOS against the system's trust settings, so a root
the user or an administrator installed (an enterprise CA, a TLS-inspecting proxy's root)
is trusted. On a network that inspects TLS, a `certificate` error can come
from that inspection. Updates do not use these roots: an update source is checked against
Mozilla's roots and every package by its signature ([ota.md](ota.md)). macOS may fetch
revocation data while it verifies, outside the timeouts above; that holds up one of the
six workers, never the app's JavaScript or the window.

### Reloads, updates and quit

A `dekto dev` reload, an update or rollback that replaces the session, a window close and
a quit each cancel every request of the session that ends: queued ones never start and
running ones have their connections closed, even while its JavaScript is still running.
That session's code never sees them settle. The next session's requests start fresh. A
quit waits at most 200 ms for requests to stop.

### Errors

A request that fails rejects with a `TypeError` whose message is `"Network request
failed: "` and a reason (never a URL, header or body), as in React Native, and whose own
enumerable `code` is one of these:

| Code                                      | Meaning for `fetch`                                                                                                                                       |
| ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `timeout`                                 | The connect, idle or deadline limit passed.                                                                                                               |
| `connect`                                 | The host name did not resolve, the connection was refused, or the server closed it without answering.                                                     |
| `tls`                                     | The TLS handshake failed for a reason other than the certificate, such as a server that does not speak TLS.                                               |
| `certificate`                             | The server's certificate did not verify.                                                                                                                  |
| `protocol`                                | A malformed response: a bad status line or header, a status outside 100–599, a 101, a head over its limit, a truncated or corrupt body, a bad `Location`. |
| `redirect`                                | A redirect under `redirect: "error"`, or more than 20.                                                                                                    |
| `too_large`                               | The URL, method, headers or a body is over its limit.                                                                                                     |
| `denied`                                  | The URL, or a redirect target, is not allowed ([Where requests may go](#where-requests-may-go)).                                                          |
| `busy`                                    | 256 requests in flight, 32 MiB of request bodies held, or 32 MiB of arrived bodies not taken, for the session; or the runner is quitting.                 |
| `invalid_argument`                        | A request native refuses that the JS classes let through, such as a control character in a header value.                                                  |
| `crashed`                                 | The runner's HTTP client lost the request.                                                                                                                |
| `unavailable`                             | The runner gave the engine no HTTP client.                                                                                                                |
| `stopped`, `reentrant`, `token_exhausted` | Host states a running app does not meet.                                                                                                                  |

An argument the JS classes refuse rejects with a `TypeError` and no `code`, as in a
browser: a URL that does not parse ("Invalid URL"), a relative URL, a URL with
credentials, a GET or HEAD with a body, an unknown body type. Read the `code` only when it
is there.

### Libraries

Libraries that call the global `fetch`, read bodies with `text()` or `json()` and cancel
with `AbortController` (a REST client, a GraphQL client's plain queries) need nothing
more. Features that read `response.body` as a stream (`@defer`, multipart subscriptions,
upload or download progress) do not work. There is no `window`, so a library that tells
a browser from a server with `typeof window` takes its server path. TanStack Query does,
and then uses its server defaults for retries and for how long unused data is kept: set
`retry` and `gcTime` in the `QueryClient`'s `defaultOptions`.

## Concurrency, rates and errors

Call services from handlers or effects, never during render; a `Storage` read is the
one exception ([Storage](#storage)). All four async facades turn ordinary synchronous
host admission throws into Promise rejections, and so do a native module's `call`,
every `AsyncStorage` function, every `Notifications` method and `fetch`. Catch errors and use their stable own
enumerable `code`, rather than matching message text:

```ts
try {
  await Linking.openURL("https://example.com");
} catch (error: unknown) {
  if (typeof error === "object" && error !== null && "code" in error) {
    console.error(String(error.code));
  }
}
```

Clipboard get/set share one outstanding slot; Linking query/open share another.
The slots are independent of each other and Alert. A slot includes completion waiting
for JS, so concurrent requests can reject `busy` even below rate limits. Await one
call before starting another in the same family; there is no hidden request queue.

Native-clock limits are 10 clipboard admissions/s with burst 2, 10 handler queries/s
with burst 2, and 1 open/s with burst 1. Opens also have a **60-admission session cap**,
including admitted requests whose OS execution fails. Busy, invalid and denied requests
consume no rate tokens; admitted failures do. A granted clipboard read consumes a
token even though the reader remains unavailable. Sequential awaits can still hit
`rate_limited`; JS timers cannot refill native buckets.

| Code                                                               | Meaning                                                                                                                                                                                               |
| ------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `invalid_argument`                                                 | Wrong type, malformed text/URL, or invalid facade argument.                                                                                                                                           |
| `too_large`                                                        | Text, URL, a request or a response exceeds its limit.                                                                                                                                                 |
| `invalid_utf8`                                                     | Native text is not valid UTF-8; reserved for a bounded reader, currently unavailable.                                                                                                                 |
| `busy`                                                             | This service family's outstanding slot is occupied; for a native module, its queue is full or 256 calls are in flight; for Notifications, 8 calls are in flight; for `fetch`, see [Errors](#errors).  |
| `rate_limited`                                                     | Native rate bucket or the session open cap is exhausted.                                                                                                                                              |
| `not_ready`                                                        | The runtime has not acknowledged the protocol.                                                                                                                                                        |
| `invalid_root`                                                     | There is no sole matching startup window.                                                                                                                                                             |
| `reentrant`                                                        | Admission was attempted during another decode/admission.                                                                                                                                              |
| `stopped`                                                          | The runtime session has stopped.                                                                                                                                                                      |
| `window_closed`                                                    | The owning window closed while JS was still active.                                                                                                                                                   |
| `unavailable`                                                      | Backend/feature is unsupported, including clipboard reads after a grant, screen dimensions, Storage on a runner built without it, notifications outside a `.app`, and `fetch` without an HTTP client. |
| `permission_denied`                                                | Native policy denies explicit clipboard access.                                                                                                                                                       |
| `submission`                                                       | The bounded native command queue refused submission.                                                                                                                                                  |
| `open_failed`                                                      | The OS refused URL opening.                                                                                                                                                                           |
| `token_exhausted`                                                  | Native request identities cannot advance safely in this session.                                                                                                                                      |
| `denied`                                                           | Native URL policy forbids the requested open, or the URL `fetch` asked for.                                                                                                                           |
| `no_module`                                                        | The runner has no native module of that name, or the module no function of that name.                                                                                                                 |
| `module_failed`                                                    | The native module returned its own error; `error.reason` is the module's code.                                                                                                                        |
| `module_crashed`                                                   | The native module panicked in this call or an earlier one, or lost the call's reply.                                                                                                                  |
| `storage_full`                                                     | The call would take the app's key-value store past 8 MiB or 65,536 keys; none of it applied.                                                                                                          |
| `not_allowed`                                                      | A notification post while the person has not allowed notifications, or macOS refused this app.                                                                                                        |
| `notification_failed`                                              | macOS refused an allowed notification call for another reason, or native lost the call's reply.                                                                                                       |
| `timeout`, `connect`, `tls`, `certificate`, `protocol`, `redirect` | A `fetch` failed on the network ([Errors](#errors)).                                                                                                                                                  |
| `crashed`                                                          | The runner's HTTP client lost a `fetch` request.                                                                                                                                                      |
| `unsupported`                                                      | `blob()` or `formData()` on a `Request` or `Response`.                                                                                                                                                |

Service completion runs in a later native task and can overtake queued node input.
Services emit no tree batch, revision or node event. Fatal shutdown may discard pending
results without running JS; a catch does not revive a stopped runtime.

An uncaught rejection of Clipboard, Linking, `Alert.show`, a native module's `call`,
`Notifications` or `fetch` is reported with its message and stack and the app goes on. So is a throw inside a promise
callback (`.then`, an `async` function): it rejects that callback's promise. An exception that escapes a task
stops the app: one thrown from a timer, an immediate, `queueMicrotask` or the script
itself, for example by `Alert.alert` with invalid input or while another alert is open
(`busy`) in a `setTimeout`. So does an error a component throws while it renders that no
error boundary catches, in production as in development: React has unmounted the app's
tree, so the window is empty. Its window then keeps its last frame and says that the app
stopped because of an error; under `dekto dev` the error screen shows it instead. Every
other stop of the app's JavaScript says so the same way.

## Native packager policy

The native launcher controls `dekto_gpui::Options::host_api_policy`, a
`HostApiPolicy` of independent grants: `file_drops` (default true),
`reveal_dropped_paths` (false), `file_dialogs` (true), `reveal_picked_paths` (false),
`read_clipboard` (false), `write_clipboard` (true), `allow_https` (true), `allow_http`
(false), `allow_mailto` (false) and `notifications` (true). With `notifications` false,
every notification call answers as outside a `.app`, before the notification centre is
touched; it is on by default because the person's own macOS prompt gates every post.
The stock runner and `dekto_runner::main` use these defaults: no package.json or
launch.json key sets a grant yet. A launcher can deny writes and HTTPS too. A read grant does not enable
the unavailable reader. This is native configuration, never a commit prop or a JS
permission-setting API: an OTA bundle cannot grant itself authority. Development
bundles do not receive broader grants automatically.

For embedding and scheduling details see the [host contract](host.md) and
[protocol](protocol.md).
