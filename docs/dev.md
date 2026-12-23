# `dekto dev`

`dekto dev` runs an app from its sources and brings every save to it while it runs: React keeps
its state ([Fast Refresh](#fast-refresh)), and where that is not safe the app is loaded again
in the same window. It is for macOS on Apple silicon. This file is what it does for a developer
and the contract between the command and the runner it starts.

## Run it

In an app's directory, or anywhere below it:

```sh
dekto dev            # the entry comes from package.json, else src/index.tsx
dekto dev app.tsx    # another entry, relative to the working directory
```

The app is the directory of the nearest package.json at or above the working directory.

| Option                  | Meaning                                                                                                                 |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `--title <text>`        | Window title                                                                                                            |
| `--width <points>`      | Window width                                                                                                            |
| `--height <points>`     | Window height                                                                                                           |
| `--min-width <points>`  | The narrowest the window can be made, at most the width; a runner older than the flag stops at once with its usage line |
| `--min-height <points>` | The shortest the window can be made, at most the height; an older runner stops at once with its usage line too          |
| `--titlebar <style>`    | `standard`, `transparent` or `transparent:<points>`                                                                     |
| `--runner <path>`       | The runner to start (see [The runner](#the-runner))                                                                     |
| `--no-fast-refresh`     | The same as `"fastRefresh": false` below                                                                                |
| `--help`                | Print the usage                                                                                                         |

In this repository, `pnpm dev` in `examples/counter`, `examples/stall`, `examples/gallery`,
`examples/chat`, `examples/menu-bar` or `examples/updates`, and `pnpm dev:counter`,
`pnpm dev:stall`, `pnpm dev:gallery`, `pnpm dev:chat`, `pnpm dev:menu-bar` and
`pnpm dev:updates` at the root, run an example this way. The ones at the root build the command
first; in an example's directory it has to be built once, with `pnpm build` at the root.
`pnpm counter`, `pnpm stall`, `pnpm gallery`, `pnpm chat` and `pnpm menu-bar` still build and run
the production bundle; `pnpm updates` builds and runs the update demo
([ota.md](ota.md#try-it)). Under `dekto dev` the updates example has no update settings, so it
shows embedded package 0 and its button stays disabled.

## Configuration

package.json holds it under `"dekto"`; every key is optional:

```json
{
  "dekto": {
    "entry": "src/index.tsx",
    "title": "App",
    "width": 1280,
    "height": 860
  }
}
```

| Key                     | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `app`                   | The app id updates name, such as `com.example.notes`; `dekto build` needs it, and `dekto dev` passes it to the runner as `--app` ([The runner](#the-runner))                                                                                                                                                                                                                                                                                                               |
| `entry`                 | The module to start from, relative to the app                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `name`                  | The packaged app's name; defaults to `title` ([packaging.md](packaging.md))                                                                                                                                                                                                                                                                                                                                                                                                |
| `icon`                  | The packaged app's icon: a `.png` or `.icns` file in the app                                                                                                                                                                                                                                                                                                                                                                                                               |
| `updates`               | A packaged app's update settings ([packaging.md](packaging.md#updates-over-the-air))                                                                                                                                                                                                                                                                                                                                                                                       |
| `signing`               | `{ "identity": … }`: the packaged app's Developer ID ([packaging.md](packaging.md#developer-id))                                                                                                                                                                                                                                                                                                                                                                           |
| `native`                | `{ "crate": <the app's runner crate, relative>, "modules": { <name>: <min version> }, "types"?: <declaration file, relative, ending in .d.ts> }`: the app's own runner ([The app's own runner](#the-apps-own-runner)), the native modules the bundle needs, which `dekto build` states in every update ([ota.md](ota.md#the-manifest)), and where `dekto native types` writes their types (default `src/native-modules.d.ts`, [`dekto native types`](#dekto-native-types)) |
| `title`                 | A string                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `width`, `height`       | Points, above 0                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `minWidth`, `minHeight` | Points, above 0: the smallest the window can be made, at most `width` and `height` (the runner opens 640 × 480 when they are not set). Packaging one needs a runner that reads it ([packaging.md](packaging.md#launchjson-format-1))                                                                                                                                                                                                                                       |
| `titlebar`              | `standard`, `transparent` or `transparent:<points>`, from 28 to 96 points                                                                                                                                                                                                                                                                                                                                                                                                  |
| `menuBarApp`            | `true` or `false`: whether the app runs from the menu bar only ([host-apis.md](host-apis.md#menu-bar-apps)). No option of the command changes it. `dekto dev` passes `--menu-bar-app`; packaging needs a runner that reads the key ([packaging.md](packaging.md#what-it-reads))                                                                                                                                                                                            |
| `fastRefresh`           | `true` or `false`: whether the command may refresh the running app, which keeps its state, instead of loading it again ([HOT-1](decisions/HOT-1.md)). Default `true` ([Fast Refresh](#fast-refresh))                                                                                                                                                                                                                                                                       |

An option on the command line wins over its key. A key that is not in this table, or a value
that cannot be used, stops the command with one line that names the key. The configuration is
read once, at the start. If the app has a directory `assets`, it is where
`{ bundle: "…" }` image sources are read.

Fonts are the `.ttf` and `.otf` faces in `assets/fonts/<Family>/`, and the runner loads them
for each session ([fonts.md](fonts.md), [FONTS-1](decisions/FONTS-1.md)). Every successful build also checks them
the way `dekto build` does ([ota.md](ota.md#building-and-publishing)), but prints each problem
as a warning, so a bad font never stops a build. The runner's own font check is deeper: it
skips a face it cannot use, prints a `fonts:` warning, and the family falls back to the system
font. Under `dekto dev` each such warning is a `diagnostic` line whose text starts with
`fonts: `, printed as `[runner] fonts: …`; the line protocol does not change. Adding, changing or removing a font is a change in `assets`, so it starts a build and a
reload, and the new session shows the change without a restart.

## While it runs

Bundles are development bundles: `process.env.NODE_ENV` is `"development"`, React is its
development build and the JavaScript heap is larger than in production. The app's console is
printed as `[log]`, `[info]`, `[debug]`, `[warn]` and `[error]` lines; the last two go to
stderr.

An npm package is found by its `exports`, under the conditions `import` and `default`, and
without `exports` by `module` and then `main`. `browser` is not read, and Node's modules do
not exist, so a package that needs a DOM or `fs` does not bundle or does not work.

In a terminal, `r` reloads the last bundle that built, also while a build fails, and `q` or
Ctrl-C ends the command. Keys are not read from a pipe or a file. `r` does not build.

Colours are used if stdout is a terminal, the stream written to is one, and `NO_COLOR` is
unset; any value, an empty one too, turns them off. Control characters other than newline and
tab are removed from everything the command prints. The runner's stderr is passed on as it
is.

### Reload from the window

While `dekto dev` runs the app, its menu bar has one more menu after the app's own, `Develop`,
with one item: `Reload`, Cmd-R. It does exactly what `r` does in the terminal, also when the
command has no terminal: the app starts again, whole and with fresh state. A save is different:
it [keeps the state](#fast-refresh) where it can, and a refresh that is still on its way gives
way to the reload. The menu is there only under `dekto dev`; a packaged app, or one run from a
bundle, never has it.

| What is going on                            | Cmd-R                                                  | `Develop`, `Reload` |
| ------------------------------------------- | ------------------------------------------------------ | ------------------- |
| The app runs, or the error screen is up     | Reloads                                                | Reloads             |
| The app hangs, in `while (true) {}` for one | Reloads                                                | Reloads             |
| The app's own menu has Cmd-R                | Does what the app's item says                          | Reloads             |
| The same, and the app hangs                 | Shows nothing: the app's item waits for its JavaScript | Reloads             |
| An alert or a sheet is up                   | Reloads; an answer it would have given goes nowhere    | Reloads             |
| A file dialog is up                         | Reloads, unless the dialog takes the key itself        | Reloads             |

- The app comes first. If its [menu](gpui/components/menu-bar.md#the-develop-menu) declares
  exactly Cmd-R, a disabled item too, `Reload` has no shortcut until a later menu leaves
  Cmd-R out.
- An app that takes Cmd-R only in `onKeyDown` gets the key and is loaded again as well. Declare
  the command in the app's menu instead: then Cmd-R is the app's alone.
- However often it is asked for, by a key that is held down for one, at most one more load waits
  behind the one that runs.
- Before the first build has succeeded the terminal says "Nothing to reload yet."
- macOS shows no menu bar for a [menu-bar-only app](host-apis.md#menu-bar-apps), so there is no
  `Develop` to open. Press `r` in the terminal; Cmd-R can work only while a window of the app has
  the keyboard.
- Not verified on screen: whether a file dialog takes Cmd-R, and Cmd-R in a menu-bar-only app.

### How it ends

| Exit code     | When                                                                                         |
| ------------- | -------------------------------------------------------------------------------------------- |
| 0             | The window was closed, or `q` or Ctrl-C was pressed in the terminal                          |
| 130, 143, 129 | SIGINT, SIGTERM or SIGHUP arrived (128 and the signal's number)                              |
| 1             | The runner crashed, cannot be started or does not match, or the configuration cannot be used |
| 2             | The command line cannot be understood                                                        |

In a [menu-bar-only app](host-apis.md#menu-bar-apps) closing the main window only hides it, so
the command goes on until the app quits. It then prints "The window was closed." all the same.

Ctrl-C in a terminal is 0 by decision: while it listens to keys the command receives Ctrl-C
as a key, the same as `q`, and no signal is sent. `kill -INT`, or Ctrl-C where stdin is not a
terminal, is a signal.

Ending closes the window, and closing the window ends the command. The command asks the
runner to quit; a second `q`, Ctrl-C or signal, or a runner that takes too long
([`GRACE_MILLISECONDS`](#limits)), kills it. If the command is killed itself, the runner sees
the end of its stdin and quits, so no window is left behind.

## What a save does

A build starts when a file changes that the newest build read, wherever it is: in the app, in
a linked package of the workspace, in node_modules. So does a change of anything in `assets`,
or of the package.json or tsconfig.json in the app's directory. It does not matter how an
editor saves (in place, or by renaming a new file over the old one), and a file that is
deleted and created again, or added by a new import, is followed. Files that are not in the
bundle start nothing.

While builds fail any file of the app may hold the fix and starts one, except below
directories whose name starts with a dot.

There is one build at a time. Changes during a build that it can have missed become one more
build after it, and builds that finish while the runner is busy become one load or refresh, to
the newest.

Changes are heard from the system (FSEvents), not polled for. Changes to a package.json or a
tsconfig.json outside the app's directory are not followed, nor is a new file that would win
over the one an import resolves to now; restart the command, or save a file that is in the
bundle. A volume that sends no change events, such as a network volume, starts no builds, and
the system may drop events when very many files change at once; the next save is heard again.
So may the command itself, in the moment a build starts or stops reading a directory outside
the app: a save then of a file that no build read, while builds fail, starts nothing until the
next save. Saves of the files a build read, of assets and of the configuration are never lost
that way.

## Fast Refresh

A save sends the changed modules to the app that runs and not a new bundle. They run again in
its JavaScript engine, and React puts the new components in the place of the old ones. It is on
by default, for every file of the app and of a linked package. Why it is built this way is in
[HOT-1](decisions/HOT-1.md).

### What is kept and what runs again

| Kept                                                                                                       | Runs again                                                                                                                                                      |
| ---------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `useState`, `useReducer` and `useRef` of every component whose hooks are the same                          | The changed modules, from their first line                                                                                                                      |
| Everything of the components that did not change: focus, scroll offsets, the text and selection of a field | The modules that use a changed one, up to those that export only components, or to the entry                                                                    |
| Open windows, popovers and sheets whose component is still rendered                                        | The render of each component of those modules, and its `useEffect`, `useLayoutEffect`, `useMemo` and `useCallback`, whatever their dependencies: clean-up first |
| All modules that are in neither list, with their variables                                                 |                                                                                                                                                                 |

- A component whose hooks changed is mounted again and starts with fresh state: another hook, one
  more, another order, another initial value of a `useState`, or a change in a hook of the app
  that it calls. The terminal says "Refreshed …" then too. So does a class component, always.
- A module that exports only components is where a change ends. Save `theme.ts` and the
  components that use it run again; save `button.tsx` and only its own do. Keep constants and
  functions that others use out of a component's file, or its users run too.
- Only what a module exports itself is looked at. `export const Card = { Header, Body }` exports
  an object and not components, so the users of that module run again.
- A component without a name that a file exports by default keeps its state, but its users run
  again. With a name, or in `memo(…)`, they do not.

### What the terminal says

- `Refreshed src/app.tsx.`, or `Refreshed src/theme.ts and 12 modules that use it.` It is
  printed once the new code has run and React has drawn it without an error.
- `Nothing to refresh: the app runs this code.` after a save that changed no text, or one that
  took back an edit that did not build.
- `Reloaded src/index.tsx: <reason>.` when the app was loaded whole, with fresh state.
- `The build failed. The app keeps running; waiting for a fix.` The errors are above it. The app
  stays as it was, without an error screen, and the fix refreshes it. The window says so too
  ([The strip over the app](#the-strip-over-the-app)).
- `Fast Refresh is off, so every save reloads the app: <why>.`, once for each reason.

### When the app is loaded again

Whenever a refresh could leave the app in a state that its code never makes:

| Reason in the terminal                                                       | What to know                                                                                                                                                                                                                                             |
| ---------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `<module> no longer exports only components`                                 | Only the save that adds the other export; the next ones refresh                                                                                                                                                                                          |
| `<module> asks for a reload`                                                 | It has a [`@refresh reload` comment](#comments-that-ask-for-more)                                                                                                                                                                                        |
| `<module> is not part of the app`                                            | A change in `node_modules` or in `@dekto/core`                                                                                                                                                                                                           |
| `<file> changed`                                                             | An asset, or the package.json or tsconfig.json of the app or of a linked package, also a file such a tsconfig.json extends. One outside the app's directory counts with the next save. The first import from another linked package is such a change too |
| `it was not running`, `it had failed`                                        | The error screen was up: after an error at run time the state cannot be trusted                                                                                                                                                                          |
| `it was still starting`, `it was loaded again during the build`              | A save, or `r`, that came before the load was done                                                                                                                                                                                                       |
| `what was running could not be refreshed`                                    | The build before this one could only run as a bundle                                                                                                                                                                                                     |
| `it did not answer within 2 seconds`                                         | The new code ran for too long ([Limits](#limits))                                                                                                                                                                                                        |
| `after many refreshes, to free memory`                                       | React keeps the old components of a session ([Limits](#limits))                                                                                                                                                                                          |
| `the refresh did not run (…)` and two that say the answer was not understood | Not expected; please report it                                                                                                                                                                                                                           |

`r`, or [`Reload`](#reload-from-the-window) in the window, loads the newest build at any time and
gives no reason. Use it when an app looks stale: a module that did not run again may still hold
what it computed from the old code.

An app that uses something only a whole bundle can have runs as its bundle, and every save loads
it again: a `data:` URL import, a file imported as another type than its name says, or a file
that both imports and requires a package which has a different file for each. The "Fast Refresh is
off" line names the file.

### Comments that ask for more

`// @refresh reset` in a file mounts its components again at every change of it.
`// @refresh reload` loads the app again at every change of it. Either starts its own line, in a `//` comment
or in a block comment, and only those words matter. If a file has both, `reload` wins.

### Code outside components

The first lines of a module run again with it, so what they started before has to end. These
end by themselves, also if the edit took them out: `setTimeout` and `setInterval`, and the
listeners of `Appearance`, `Dimensions`, `Notifications`, `Updates` and of each module that
`NativeModules.get` returns.

Not undone: a `WebSocket`, a running `fetch`, `AbortSignal.timeout`, `setImmediate`, listeners of
an `EventTarget`, subscribers of a store, what a module puts on `globalThis`, and whatever a
promise callback or a handler started. Start those in an effect, which has a clean-up, or put
`// @refresh reload` in the file.

A timer belongs to the module that is running when it starts, also if a function of another
module starts it. If `clock.ts` starts one shared interval for its first subscriber, and `app.tsx`
subscribes outside a component, a save of `app.tsx` stops that interval and `clock.ts` believes
that it still runs. Subscribe in an effect, or start the interval at the top level of `clock.ts`.

A changed module that only a later `import()` asks for loses its timers and listeners at the
save and gets them when it runs next.

### What can still fail after "Refreshed …"

An error that the new code puts off further, with a timer say, and a batch that the window
refuses, such as a tree deeper than 256. Each is shown as any failure is, with the error screen.

### What differs from production

There are two differences beside those of every [development bundle](#while-it-runs):

1. Nothing is left out: a module runs even if nobody uses what it exports, where a production
   bundle can drop it.
2. Modules run when they are first required, as CommonJS modules do, and not one after the other
   in one script. In a cycle of imports a module can see less, or more, of another one.

Little of that can be seen. `import()` of an ES module gives a new object each time, with the
same exports, so compare the exports. `export * from` in a cycle of imports has the names that
the other module had exported by then. A JSON file that is imported both with and without
`with { type: "json" }` is one object, and two in a bundle. The engine has two more globals,
`__dektoHot` and, for a moment after each save, `__dektoSettling`. `dekto build`,
`dekto publish` and `dekto package` have none of this.

### Turning it off

`dekto dev --no-fast-refresh`, or `"fastRefresh": false` in package.json. Every save then loads
the app again as a bundle, which is closest to production, and a build error is shown on the
error screen. If `oxc-transform` is not installed, because optional dependencies were skipped,
the command says "Fast Refresh is off …" once and does the same.

## What a reload keeps

A reload replaces the session, which is everything the bundle made, with a new one in a fresh
JavaScript engine.

| Kept                                                                                                                                                                 | Dropped                                                                                                                                                  |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The process and the main window: position, size, full screen, key window                                                                                             | All JavaScript and React state                                                                                                                           |
| Appearance and locale tracking                                                                                                                                       | Scroll positions, focus, selection, text being composed, undo                                                                                            |
| The clipboard                                                                                                                                                        | Open popovers, sheets and alerts                                                                                                                         |
| The app's stored data (`Storage`, `AsyncStorage`)                                                                                                                    |                                                                                                                                                          |
| Menu bar icons (`StatusItem`): the same items stay, inert, until the new bundle's first commit shows its own in their place; Open and Quit in their menus still work | The menu bar, window title and close button state the bundle declared                                                                                    |
|                                                                                                                                                                      | The windows the bundle opened beside the main window (`Window`): they close, and the new bundle opens the ones its first render mounts, at new positions |

Menu bar icons are not removed and added again: the new bundle's first commit updates
the same items in place, so they do not flicker; items it does not declare go away
then, and the error screen removes them all
([host-apis.md](host-apis.md#status-items-across-reloads-and-errors)).

An alert or a host request of the old session gets no answer in the new one. Its `fetch`
requests are cancelled: queued ones never start and running ones have their connections
closed, even while its JavaScript is still running.

The old session's last frame stays in the main window until the new one's first commit, so
a reload shows no blank window. The windows beside it close in the reload's own turn, before
the new bundle starts, without calling the old bundle's `onRequestClose`; an error screen
closes them the same way. A bundle that shows nothing keeps the old frame for a short time
([`HOLD`](#limits)); then the window is empty. The old frame does not react meanwhile, but the
window's own buttons close and minimise it. A session that fails before its first commit keeps
the old frame in the same way until the error screen comes; a first batch that native rejects
shows an empty window until then.

## Errors

A build error, an uncaught exception, an unhandled rejection, an uncaught React error and a
session that stops are shown in the terminal and on an error screen in the window. Both name
the author's `file:line:column`, with the source line and the lines next to it.

In the terminal:

- A failure is its title and message, the source with a caret, the stack and React's
  component stack. Places are relative to the app; lines and columns count from 1, columns in
  UTF-16 units. A source line that is cut has "…" where it was.
- The source shown is the one the running bundle was built from, not the file as it is now.
- Frames of `react`, `react-reconciler`, `scheduler`, `@dekto/core`, the host and what the bundler
  put into the bundle are one line, `… n framework frames`, unless there are no others. A package is known by the nearest
  package.json that has a name, so linked packages count too. Positions in React's files are
  those of the files on disk, except columns on the five reconciler lines that Dekto's
  patch rewrites ([RECONCILER-PATCH](decisions/RECONCILER-PATCH.md)); their excerpts show
  the patched code that ran.
- After a refresh a stack can lead through several scripts. Each place and each excerpt is of the
  text that ran, also if the file is another by now. A frame of Fast Refresh itself is left out
  like those of React, and is called `Fast Refresh` if there is nothing else to show.
- Stacks in console text are mapped in place.

The error screen replaces the app when a session fails (its first uncaught exception, or its
stop), when it reports an unhandled rejection, which does not fail it, and when a build fails,
the first one too. An app that [Fast Refresh](#fast-refresh) can bring the fix to is not
replaced for a build that fails: it stays as it is, the errors are in the terminal, and a
[strip](#the-strip-over-the-app) in the window says so. In a
[menu-bar-only app](host-apis.md#menu-bar-apps) the error screen does not show the main window
when that is hidden, so look at the terminal. It removes the app's menu bar icons, and the icon
Dekto shows in their place has "Open _App_", which shows the window with the error screen.

A good build, `r` or `Reload` loads the app again. While a build fails the last two load the last
version that worked. These are never an error screen:

- a build warning, and an error that a React boundary caught or React recovered from;
- an exception in an event handler: it is an error in the terminal, with its place, and the
  app goes on with its state;
- a failure of a session that a newer load is already replacing;
- a failure of the screen itself, which is one sentence in the terminal.

The screen is a React app of the command's own, built on the `@dekto/core` and the `react` that the
app's entry resolves. If it cannot be built, because the app has no `@dekto/core`, that is said once
and errors are in the terminal only. It shows less than the terminal, which has everything;
control characters and lone surrogates are shown as U+FFFD and tabs as four blanks. Its code
and line numbers are monospaced (`fontFamily: "monospace"`, SF Mono on macOS), so columns line
up and the underline sits under the characters it marks. The marked place is underlined and in
view in any window: if it does not fit, the lines lose the indentation they share, and then its
own line is cut at the start, with "…". The cut assumes 7.5 points for each ASCII character
(SF Mono's advance at 12 points is 7.418) and 17 for any other.

### The strip over the app

While the build fails and the app runs on, what the window shows is older than the sources. A
small strip near the bottom of the window says so: `Build failed: src/app.tsx:12:5: ` and the
first line of the message. It names the first error; the terminal has all of them.

- It is there when the app stays up after a build that failed, also because the error screen
  could not be built, and when `r` or `Reload` has loaded the last version that worked. The next
  good build takes it away, without waiting for the app to run that build.
- A load and the error screen take its place, so an app that fails under it shows the error, not
  the strip.
- It is one line, cut with "…" where the window ends, in the system's colours for the window's
  appearance. Control characters, and those that turn the text around them, are shown as U+FFFD.
- It is drawn over the app, a `Sheet` or `Popover` included, and moves nothing in it; an alert or
  a file dialog, which macOS draws, is above it. It takes no focus and no key. A press on it does
  nothing; one beside it is the app's as always, and so is scrolling over it. A drag that began in
  the app ends where the button is let go, also on it.
- Only the app's main window has it, not the windows the app opened beside it. If a
  [menu-bar-only app](host-apis.md#menu-bar-apps) has hidden that window, nothing shows it: the
  strip is there when the window is shown again, if the build still fails then. Closing the main
  window of any other app ends the app.
- VoiceOver is given each new text once, as a polite announcement, and finds the strip as an
  element of the window.
- A packaged app never has it, and neither has a bundle the runner was given without `--dev`.

## Processes and threads

```
dekto dev (Node)                          dekto-runner --dev (Rust)
  esbuild, in its own process               main thread      GPUI, the window, the node tree
  watches, builds, maps errors              one JS thread    per session; each has its engine
  decides what is loaded                    dekto-input      reads and checks stdin's lines
        |  stdin: load, refresh,            dekto-load       reads bundles, the newest load only
        |         notice, quit              dekto-output     writes stdout's lines
        +---------------------------->
        <----------------------------+      one helper       per replaced session: joins its JS
           stdout: what sessions did,                        thread, so the main thread never waits
                   and reload
           stderr: free text
```

There is no server, no port and no network. `packages/dekto-cli/src/session.ts` holds every
decision of the command as a pure function. The runner is started in a process group of its
own, so a Ctrl-C the terminal sends as a signal reaches only the command. The runner's side of
sessions is in [host.md](host.md#sessions-in-the-runner), the window's in
[window.md](gpui/components/window.md#session-replacement).

Bundles are `<app>/node_modules/.cache/dekto/dev/run-<pid>/app.<build>.js` and
`error.<screen>.js`. Their source maps stay in memory. With Fast Refresh `app.<build>.js` is
the full script of a build, `patch.<build>.js` what brings the running app to it, and
`settle.js` asks whether that is done ([Refreshes](#refreshes)). A patch is removed when no
module runs with the code it brought any more, so there is at most one for each module that was
edited since the app was loaded whole. A file is removed when the runner will not read it
again, the directory at the end, and the directories of processes that are gone at the next
start. Two runs of one app do not disturb each other.

## The runner

The command takes the first of these:

1. `--runner <path>`;
2. `DEKTO_RUNNER`, if it is not empty;
3. with `"dekto".native`, the app's own runner, which cargo builds
   ([The app's own runner](#the-apps-own-runner));
4. the package `dekto-runner-<platform>-<arch>` installed for the command itself, found by
   Node's import algorithm and never through `NODE_PATH`. Only `darwin-arm64` exists;
5. in this repository only, and only if that package has no `bin/`: what
   `cargo build --release -p dekto-runner` builds.

`pnpm build:runner` fills the package's `bin/` in this repository; it then wins over cargo and
can be older than the sources, which the command says in one line. Remove the directory to
build from source again. Before every start the package's binary is hashed and compared with
`bin/runner.json` (`target`, `protocol`, `hostInterface`, `version`, `sha256`, `bytes`), which
only `scripts/build-runner.mjs` writes. That finds a damaged or mixed-up installation, not an
attacker: the manifest lies beside the binary.

Before either cargo build (steps 3 and 5) the command says in one line when `RUSTFLAGS` or
`CARGO_ENCODED_RUSTFLAGS` is set, even to an empty value, or a
`CARGO_TARGET_<TRIPLE>_RUSTFLAGS` holds a flag: cargo then uses it instead of the rustflags
of the crate's or the checkout's `.cargo/config.toml`, which align every function to 64 bytes
([PF-5](decisions/PF-5.md)), so the runner may paint slower (a target variable only when
cargo builds for its triple; the line names it whatever the triple). The line names every
such variable. `CARGO_BUILD_RUSTFLAGS` adds to the config's flags, so it is not named. The
build goes on with those flags. `pnpm build:runner` removes them all before it builds, so it
says nothing.

The runner's `hello` is compared with the `dektoRunner` versions in the package.json of the
`@dekto/core` the app resolves, before the first load. esbuild says which one that is, as it does for
the bundle: from the entry's real path, with tsconfig paths, symbolic links, `NODE_PATH` and
conditions. The versions have to be equal. An app that resolves no `@dekto/core` is not checked.
This happens once, at the start.

`dekto-runner --dev` takes the window options of `dekto-runner <bundle.js>`. Both take
`--menu-bar-app`, which has no value. `--timings` with `--dev` is a usage error (exit code 2).
Both take `--app <id>` too, the app id by the rule of `--update-app`
([ota.md](ota.md#running-with-updates)), at most once; `dekto dev` passes `"dekto".app` as it. The app id names the directory of the app's stored data, which the
runner reads from `HOME` alone, as a packaged app's update store
([packaging.md](packaging.md#what-it-runs)):

| Run                                                                                   | Stored data                                              |
| ------------------------------------------------------------------------------------- | -------------------------------------------------------- |
| `dekto-runner --dev --app <id>`, as `dekto dev` starts it                             | `$HOME/Library/Application Support/<app id>/storage-dev` |
| `dekto-runner <bundle.js> --app <id>`, a run with `--update-app <id>`, a packaged app | `$HOME/Library/Application Support/<app id>/storage`     |
| No app id, or a `HOME` that is not set, empty, not UTF-8 or not absolute              | none                                                     |

A dev run has its own directory beside the packaged app's, so a development run and the
installed app never use the same data. An app without `"dekto".app` runs with no directory:
its data lasts only as long as the runner, and the runner prints one `[storage]` line saying
so. [storage.md](storage.md) has the rest.
A runner older than `--app` stops at once with its usage line, as for `--min-width`. For
`"dekto".menuBarApp` the command asks first: it runs the runner with `--version --json` before
it starts anything, and a runner that does not say `launch.menuBarApp` stops it with exit code
1 and one line that says to pass a dekto-runner of this release. An app without the key is
never asked.

`dekto-runner --version [--json]` prints its versions, as JSON with the names that `hello` has.
Both also state the runner's native modules as `modules`, an object `{ "<name>": <version> }`
in registration order (`{}` for the stock runner;
[host.md](host.md#native-modules-host-interface-5)). With `"dekto".native`, the command
compares its `modules` with the `hello` line's before the first load: a module the runner lacks
or has older than `"dekto".native` needs stops the command with 1 and a line that names it, as
a version mismatch does. A runner that states no `modules` has none. Without `"dekto".native`
nothing is checked. Once the `hello` is accepted, the command prints the runner's modules in
one line, by name in byte order, such as `Runner modules: greeting 1, ticker 1.`; a reload does
not print it again. A runner with no module, or with `modules` in a shape the command does not
read, gets no such line, so a plain app's output is unchanged. The names follow the module name
rule ([native-modules.md](native-modules.md#names)), so they carry no control characters.

## Notifications under dekto dev

macOS gives notifications only to a process inside a `.app` with a bundle identifier. A bare
runner has none: every `Notifications` call answers `unavailable`, and the runner prints one
`[notifications]` line on stderr the first time a call is answered so; a click listener
alone prints nothing ([host.md](host.md#notifications-host-interface-9) quotes the line).

On macOS, an app with `"dekto".app` gets a dev app, and the command starts the runner through
it: `<app>/node_modules/.cache/dekto/dev-app.noindex/<Name> Dev.app`. It holds two things:

- `Contents/Info.plist`, with `CFBundleIdentifier` `<app id>.dev`, `CFBundleName` and
  `CFBundleDisplayName` `<Name> Dev`, and `CFBundleExecutable` `dekto-runner`, and, for a
  menu-bar-only app, `LSUIElement`;
- `Contents/MacOS/dekto-runner`, a symbolic link to the runner. Nothing is copied or signed,
  so a rebuilt runner is used at once.

`<Name>` is `"dekto".name`, else the window title (a `--title` flag's too), else the app id:
the first for which `<Name> Dev` follows `dekto package`'s name rule
([packaging.md](packaging.md#what-it-reads)). The `.noindex` folder is there to keep
Spotlight from offering it as an app.

The runner gets the same arguments, input and output as without the dev app. The Dock and the
app menu are expected to call it `<Name> Dev`, with a generic icon. The notification
permission belongs to `<app id>.dev`, apart from the packaged app's `<app id>`, as dev storage
is apart.

The dev app stays between runs, so macOS sees one app, not one per run. Each start uses it
as it is when it is current, and makes it again when its Info.plist or its link differs, as
after another runner. Another name makes another dev app beside it. In that folder the
command never follows, reads past the size it expects or replaces anything that is not exactly
what it makes. In these cases it starts the bare runner after one line on stderr,
`Notifications are unavailable in this run: <why>.`:

- something else is there;
- the folder cannot be written;
- the app id is longer than 249 characters, so `<app id>.dev` is no app id;
- none of the three names fits the name rule.

Off macOS, and without `"dekto".app`, nothing changes.

A runner started with `--dev` asks macOS to remove the app's delivered notifications from
Notification Center when it quits, if it installed the notification centre. A click on a dev
notification left behind would start the dev app with no arguments, and the runner would print
its usage and exit with 2. A runner that is killed removes nothing.

Not verified on screen yet: that macOS lets the unsigned dev app ask for permission and post,
the name and icon the Dock shows, that Spotlight skips the folder, and that the removal reaches
Notification Center before the runner ends. If macOS refuses the dev app, Dekto turns that into
`requestPermission` rejecting `notification_failed`, or `post` rejecting `not_allowed`; test
notifications in a packaged app instead
([packaging.md](packaging.md#notifications)).

## The app's own runner

An app with native modules runs its own runner: Dekto's runner with the app's modules
registered, built from a Rust crate in the app. `"dekto".native.crate` names its directory,
which must resolve inside the app, symbolic links resolved, and hold a Cargo.toml. The
command builds it with
`cargo build --release --manifest-path <crate>/Cargo.toml --message-format=json-render-diagnostics`
in the crate's directory, where cargo finds the crate's `.cargo/config.toml` and rustup its
`rust-toolchain.toml`, and runs the one binary of that crate cargo names; a crate with none
or several is refused by name. `dekto package` builds it the same way.

`dekto native init` writes such a crate, by default into `native/` (`--crate <dir>`, relative
to the app): Cargo.toml, a workspace of its own whose one binary registers the typed module
`greeting` 1, whose `hello(name)` resolves to a string, in `src/main.rs`; copies of Dekto's `rust-toolchain.toml`, `.cargo/config.toml`
and the `[profile.release.package.dekto-gpui]` table of its Cargo.toml, without which the
runner works but may paint slower; and a `.gitignore` of `target/`. It never replaces a
file: if any of them exists, nothing is written. The crate depends on `dekto-runner` and
`dekto-module` either by path into a checkout of Dekto (`--dekto-path <dir>`), whose
Cargo.lock it starts from so that it builds with the versions Dekto is tested with, or by git
(`--dekto-git <url> --dekto-rev <rev>`). Then it adds `"native": { "crate": <dir>,
"modules": { "greeting": 1 } }` to package.json's `"dekto"`, keeping the order of its keys,
unless package.json has a `"dekto".native`, which it leaves as it is and prints what it
would be. Its last line says that the first `dekto dev` writes the module types to
`src/native-modules.d.ts` (or `"dekto".native.types`) and that tsconfig.json must include
that file: init builds nothing, so it writes no types. A CLI installed outside a checkout
copies the build settings its build took from the checkout it was built in. [native-modules.md](native-modules.md) covers writing the
modules, their limits and their errors.

### Module types

`dekto-runner --module-types` prints what the runner's native modules declare and exits 0.
It takes no other argument, opens no window and runs no JS. Like every command, it runs only
once the registry check passed ([native-modules.md](native-modules.md#names)), so it never
prints types the runner would refuse. A write that fails, such as to a pipe whose reader is
gone, is `[fatal] could not write the module types: …` and status 1; a stdout that is closed
or not open for writing is not reported (Rust's stdout ignores that error), so the output is
empty with status 0. A runner older than the flag stops with its usage line
and status 2. `dekto_runner::module_types_json(&Modules)` returns the same text, for an
app's own crate tests, after the same registry check.

The output is one line of compact JSON ending in `\n`, format 1:

- the document is `{ "format": 1, "modules": [...] }`, with the modules in registration
  order;
- a typed module is `{ "name", "version", "typed": true, "functions", "events",
  "definitions" }`. `events` and `definitions` are always present, `[]` when empty. A
  function is `{ "name", "parameters": [{ "name", "type" }], "result" }` and an event
  `{ "name", "type" }`, in declaration order;
- a definition is `{ "name", "kind": "record", "fields": [{ "key", "type" }] }` or
  `{ "name", "kind": "enum", "values": [<text>...] }`. Definitions come in the order the
  module's types first name them: each function's parameters, then its result, then the
  events, a record before the definitions its fields name;
- an untyped module is `{ "name", "version", "typed": false, "functions": [{ "name" }] }`,
  with no `events` or `definitions`;
- a type is `{ "kind": ... }` with one of the kinds `null`, `boolean`, `number`, `string`,
  `bytes` and `any`, or `integer` with `min` and `max` (the crate's integer types state
  their range clamped to ±(2^53 − 1)), `array` with `items`, `optional` with `of`, `map`
  with `values`, or `ref` with the `name` of a definition of the same module.

Members come in the order listed here, so one registry always prints the same bytes.
[`fixtures/module-types/example.json`](../fixtures/module-types/example.json) is an example;
the runner's tests print it from Rust modules that declare the same things.

### `dekto native types`

`dekto native types` writes the runner's module types as a declaration file that augments
`@dekto/core`'s `NativeModuleTypes`, so `NativeModules.get` is typed
([host-apis.md](host-apis.md#typed-native-modules)). The file is `"dekto".native.types`, a path relative to the
app that ends in `.d.ts`, and by default `src/native-modules.d.ts`; like the crate, it must
resolve inside the app, symbolic links resolved. The command needs `"dekto".native`. It finds
the runner as `dekto dev` does (`--runner <path>`, `DEKTO_RUNNER`, else it builds the app's
runner crate), runs `<runner> --module-types` with no input, and then, in this order:

1. it reads the runner's stdout whole, up to 16,777,216 bytes (16 MiB,
   `MAX_MODULE_TYPES_BYTES` in `packages/dekto-cli/src/module-types.ts`). A runner that
   cannot start, writes more, stops with a status other than 0 or 2 (the line names its
   first line on stderr, or how it ended) or prints nothing is refused;
2. it checks the output against format 1 and the limits of
   [native-modules.md](native-modules.md#limits), and refuses it with the first problem;
3. it checks the runner's modules against `"dekto".native.modules`, as `hello` is checked
   ([The runner](#the-runner)): a runner that lacks a module or has it older is refused
   with the same words, so a stock runner or a wrong `--runner` never writes the file;
4. it compares the header of the file on disk. The first line of a generated file says so,
   and the second states the renderer's version, the sha256 of the exact bytes the runner
   printed, and each module's name and version, such as
   `// dekto-module-types 1 sha256:3f9a… greeting@1 ticker@1`. When the renderer's version
   and the hash are the current ones, the file is left as it is, so a formatter may reflow
   its body. A file that does not start with the generated first line is never replaced:
   it may be the developer's own;
5. it writes the file through a new file beside it, renamed over the old one, and makes its
   directory if needed.

Each refusal is one line, status 1, and nothing is written. A runner older than the flag
stops with its usage error, status 2; the command then says `The runner <path> does not
report module types (it is older than this dekto-cli); <file> is unchanged.` and exits
with 1. With `--check` the command writes nothing in any case: it makes the same checks
and exits with 1 when the file is missing or does not hold the runner's types, and with 0
when it does. It opens no window and runs no JavaScript.

### Module types on start

With `"dekto".native`, `dekto dev` asks the runner it is about to start (`--runner`,
`DEKTO_RUNNER`, else the crate it built) for its module types before it starts it, and
makes the checks of [`dekto native types`](#dekto-native-types) in their order. When it
writes the file, it says so in one line, such as `Wrote src/native-modules.d.ts with the
types of the runner's modules: greeting 1.`; a file whose header states the runner's types
is left as it is, and nothing is said. A refusal, including a runner that lacks a module
or has it older than `"dekto".native` needs, stops the command with 1 and its line before
the runner starts, and nothing is written. A runner older than the flag gets one line on
stderr, `The runner <path> does not report module types (it is older than this
dekto-cli); <file> is unchanged.`, and the command goes on; its `hello` is then checked as
before ([The runner](#the-runner)). The file is written at start only, before the first
build, and esbuild never reads a `.d.ts`, so writing it starts no rebuild.

The types are those of the runner the developer built, where each module has some version
V, while package.json states the oldest version M that serves the bundle. When V is newer
than M, the bundle can use what V added, which fails on a runner with M. Once the runner's
`hello` is accepted, the command prints one warning on stderr for each such module, by
name:

```text
The app's runner has greeting 2, but package.json "dekto".native needs only greeting 1; the types in src/native-modules.d.ts are greeting 2's, so a bundle that uses what greeting 2 added fails on a runner with greeting 1. Raise "dekto".native.modules.greeting to 2, or use only what greeting 1 has.
```

It is a warning, not a refusal: authors raise a module first and its minimum when they
ship. A runner older than `--module-types` gets none, since its types are unknown.

`dekto package` makes the same comparison and never writes the file. After the runner's
`--version --json` and its module check, it runs `--module-types` as `dekto native types
--check` does; a file that is missing or stale, a runner older than the flag and types the
CLI refuses are each a warning, and the app is still packaged. Each module the runner's
`--version --json` states newer than package.json needs is the warning above. `dekto build`
builds no runner: it reads the versions from the header of the file and gives the same
warning for each module newer than package.json needs. Without the file, or without a
header dekto wrote, it says nothing; a file it cannot read is a warning.

## Line protocol 1

UTF-8 JSON, one object per line that ends in `\n`; nothing else ends a line, not U+2028.
The command writes to the runner's stdin, the runner to its stdout. `LINE_PROTOCOL` is the
version on both sides. Unknown members are ignored. The runner's stdout carries these lines and
nothing else: what a library prints there goes to stderr, which is free text. What either side
cannot use is not fatal: the runner answers a `diagnostic` and ignores the line, the command
prints it.

`session` is a whole number above 0 that the command chooses, larger with every `load`.
`refresh` is one too, larger with every `refresh`. The runner repeats both in its answer and
reads no order from `refresh`; in a `refresh` or `notice` line each is at most
9,007,199,254,740,991.

| To the runner | Members                      | Meaning                                                                                                                                                                                                                       |
| ------------- | ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `load`        | `session` `bundle` `assets`? | Replace the session with this bundle, and if it names a directory, its assets. Both are absolute paths. `bundle` is also the script's name in stacks, exactly as given. Only the newest load that is not being served is kept |
| `refresh`     | `session` `refresh` `bundle` | Evaluate the script at this absolute path in the running session `session`, which keeps its state. `bundle` is also its name in stacks. [Refreshes](#refreshes) has the answers                                               |
| `notice`      | `session` `text`?            | Say `text` in the [strip](#the-strip-over-the-app) over the app of the running session `session`, in place of what it says, or without `text`, or with a blank one, take the strip away                                       |
| `quit`        |                              | Close the window and exit with 0. The end of stdin means the same                                                                                                                                                             |

| To the command   | Members                                                                           | Meaning                                                                                                                                       |
| ---------------- | --------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `hello`          | `line_protocol` `runner` `protocol` `host_interface` `modules` `refresh` `notice` | The first line, before any window. `refresh` is 1 if the runner takes `refresh` lines, and `notice` if it takes `notice` lines                |
| `window`         |                                                                                   | The window exists; loads are accepted, also one that came before                                                                              |
| `started`        | `session`                                                                         | The session before is stopped and this one's engine was started                                                                               |
| `loaded`         | `session`                                                                         | The script and its microtasks have completed. It may follow an `exception` of the script, so it is not success                                |
| `applied`        | `session`                                                                         | The first batch of the session was applied; once per session                                                                                  |
| `load_failed`    | `session` `message`                                                               | The bundle could not be read, or the window refused it; the session before goes on                                                            |
| `console`        | `session` `level` `text`                                                          | `level` is `log`, `info`, `warn`, `error` or `debug`                                                                                          |
| `exception`      | `session` `message` `stack` `rejection`                                           | The session failed and its frame stays; if `rejection` is true it goes on. `message` starts with the Error's name                             |
| `stopped`        | `session` `reason` `detail`                                                       | JavaScript stopped. `reason` is `decode`, `version`, `apply`, `engine` or `out_of_memory`; the first one of a session                         |
| `refreshed`      | `session` `refresh` `result`?                                                     | The refresh script and its microtasks have completed. `result` is its value if that is a text, which the runner passes on unread              |
| `refresh_failed` | `session` `refresh` `reason` `message`                                            | Any other end of a refresh; `message` is for people. `reason` is `failed`, `superseded`, `replaced`, `stopped`, `not_running` or `unreadable` |
| `diagnostic`     | `text`                                                                            | Anything else worth a line in the terminal                                                                                                    |
| `reload`         |                                                                                   | A person chose `Reload` in the menu bar or pressed its shortcut. The command answers with a `load`, or not at all                             |
| `bye`            | `code`                                                                            | The last line of an orderly exit                                                                                                              |

- A line with `"truncated":true` has a `message`, `stack`, `text` or `detail` that was cut, at
  a code point's boundary.
- A load that a newer one supersedes before it was served, one that comes after the window
  closed, and a last line without `\n` get no answer. A load whose session is not larger than
  that of the last well-formed load is a `diagnostic`.
- Every `refresh` line the runner can parse gets exactly one answer, `refreshed` or
  `refresh_failed`, unless the process exits first. One it cannot parse is a `diagnostic`,
  as any other line is.
- A `notice` gets no answer. One for a session that does not have the window does nothing: the
  load that took the window has taken the strip away. One that comes before the first frame of
  its session is shown with that frame. The runner takes any text and makes it one line of
  bounded length ([Limits](#limits)). The command sends none to a runner whose `hello` has no
  `notice`, which is older than the line.
- What is sent of a text, and how many lines wait, is bounded: see [Limits](#limits). Only a
  command that writes `refresh` lines and never reads makes more wait: one short answer for
  each refresh that ended before it was served.
- `detail` is the decoder's text for `decode`, the reason of the rejection for `apply`, both
  versions for `version`, the engine's message for `engine` and the limit for
  `out_of_memory`.
- `console`, `diagnostic` and a session's later `exception` lines may be dropped if the
  command reads too slowly; one `diagnostic` then says how many, where they would have been.
  No other line is dropped, but at most one `reload` waits to be written.
- The main thread writes `reload` whatever the session does, and the runner does nothing else
  with it: what is loaded is the command's decision. A command that does not know the line
  prints it as free text.
- The process exits with 0 after an orderly quit, also if sessions failed, and with another
  code only if the runner itself could not run. SIGTERM ends it without `bye`; closing its
  stdin is the orderly way.
- A `load` or `refresh` that takes for ever to read, as one that names a pipe can, delays later
  ones but neither `quit` nor the end of stdin. At the end the main thread waits for the
  JavaScript thread, and for the command as long as it reads: its one wait for the command.

### Refreshes

A refresh script runs in the session that has the window, as one more task of its JavaScript
([host.md](host.md#refresh-scripts)).

| `reason`      | The script                            | The session and what follows                                                                            |
| ------------- | ------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| `failed`      | May have run in part                  | It has failed and shows its last frame. An `exception` or `stopped` line says why                       |
| `superseded`  | Never ran                             | It goes on until the newer refresh or the load that goes instead. That refresh has an answer of its own |
| `replaced`    | May have run                          | A load has taken its window, and the `started` of the new session comes next                            |
| `stopped`     | May have run                          | Its JavaScript has stopped, for which there is a `stopped` line, or the app is ending                   |
| `not_running` | Never ran                             | It does not have the window: it never had it, or a load or the end of the app has taken it              |
| `unreadable`  | Never ran: its file could not be read | It goes on as it was                                                                                    |

- The script comes under the bundle's rules: at most 32 MiB of UTF-8. A session that cannot run
  it refuses it before the file is read.
- One script runs at a time. Of those asked for behind it, the newest runs next and the others
  are `superseded` at once. A script that never ends gets no answer until a load or the end of
  the app interrupts it.
- What the script and its microtasks throw or reject comes before the answer. What a later task
  throws comes after it, such as a render error that React does not catch, and so can the
  `stopped` of a batch that the window rejects: `refreshed` says only that the script ran to its
  end.
- `failed` is enough to know that the session has failed. The line that says why comes before
  it, or soon after it if the session fails while the refresh is being refused. An `exception`
  is missing only if the command reads too slowly and the session had sent many before
  ([Limits](#limits)).
- The command sends more than one `refresh` for each save. After the patch comes a small script
  that answers `settling` until the tasks queued before it have run, then `settled`. Only then is
  "Refreshed …" printed, because an error that React cannot give to a boundary is on its line
  after the `refreshed` of the patch.
- From the patch to the last answer the command waits 2 seconds ([Limits](#limits)), then it loads
  the app again, once. After `failed` or `stopped` it waits for the line that says why and shows
  the error screen; if that line is missing, the app is loaded again when the 2 seconds are over.
- A `result` is at most 65,536 bytes of UTF-8 (`dekto_js::MAX_REFRESH_RESULT_BYTES`). A longer
  one is cut at a code point's boundary without `truncated`, so a script that returns much has to
  return something whose end can be told. JSON can write it six times as long. The limit on a
  line is for lines to the runner; a line to the command has none, so no result is refused.

## Limits

Each is a named value in the code, and `packages/dekto-cli/src/dev-doc.test.ts` compares this
table with it.

| Limit                                                                  | Value                       | Where                                                                  |
| ---------------------------------------------------------------------- | --------------------------- | ---------------------------------------------------------------------- |
| Wait for a runner that was asked to quit, then it is killed            | 3,000 ms                    | `GRACE_MILLISECONDS` in `packages/dekto-cli/src/dev.ts`                |
| Wait for a refresh, then the app is loaded again                       | 2,000 ms                    | `REFRESH_PATIENCE_MILLISECONDS` in `packages/dekto-cli/src/session.ts` |
| Patches of one session, above which the app is loaded again            | 67,108,864 bytes (64 MiB)   | `REFRESH_BUDGET_BYTES` in `packages/dekto-cli/src/session.ts`          |
| Old frame without a commit of the new session                          | 2 s                         | `HOLD` in `crates/dekto-gpui/src/session.rs`                           |
| Characters of the strip that are kept; the rest is "…"                 | 512                         | `MAX_NOTICE_CHARACTERS` in `crates/dekto-gpui/src/dev_notice.rs`       |
| Bundle                                                                 | 33,554,432 bytes (32 MiB)   | `MAX_BUNDLE_BYTES` in `crates/dekto-runner/src/lib.rs`                 |
| JavaScript heap of a development session                               | 268,435,456 bytes (256 MiB) | `Limits::development` in `crates/dekto-js/src/lib.rs`                  |
| Line to the runner; a longer one is ignored                            | 65,536 bytes                | `MAX_LINE_BYTES` in `crates/dekto-runner/src/dev/input.rs`             |
| Each text in a line to the command; a longer one is cut                | 65,536 bytes                | `MAX_TEXT_BYTES` in `crates/dekto-runner/src/dev/message.rs`           |
| Result of a refresh; a longer one is cut, without `truncated`          | 65,536 bytes                | `MAX_REFRESH_RESULT_BYTES` in `crates/dekto-js/src/refresh.rs`         |
| Exceptions of a session that are never dropped                         | 16                          | `KEPT_EXCEPTIONS` in `crates/dekto-runner/src/dev/report.rs`           |
| Lines waiting that may be dropped; dropping ends at half               | 4,096                       | `MAX_OFFERED_LINES` in `crates/dekto-runner/src/dev/output.rs`         |
| Their bytes; dropping ends at half                                     | 4,194,304 bytes (4 MiB)     | `MAX_OFFERED_BYTES` in `crates/dekto-runner/src/dev/output.rs`         |
| Bytes of other lines waiting, above which no load or refresh is served | 1,048,576 bytes (1 MiB)     | `MAX_BACKLOG_BYTES` in `crates/dekto-runner/src/dev/output.rs`         |
| Wait at the end for a command that reads nothing                       | 1 s                         | `PATIENCE` in `crates/dekto-runner/src/dev/output.rs`                  |
| Build errors on the error screen                                       | 10                          | `SCREEN_LIMITS.problems` in `packages/dekto-cli/src/screen-data.ts`    |
| Message on it, in UTF-16 units                                         | 8,192                       | `SCREEN_LIMITS.message` in `packages/dekto-cli/src/screen-data.ts`     |
| Title, place, frame, source line or the strip's line, in UTF-16 units  | 500                         | `SCREEN_LIMITS.line` in `packages/dekto-cli/src/screen-data.ts`        |
| Frames of one stack on it                                              | 100                         | `SCREEN_LIMITS.frames` in `packages/dekto-cli/src/screen-data.ts`      |
| Source lines on it                                                     | 9                           | `SCREEN_LIMITS.sourceLines` in `packages/dekto-cli/src/screen-data.ts` |

The other bounds of a session are the host's ([host.md](host.md#runtime-rules-and-budgets)) and
the protocol's ([protocol.md](protocol.md)).

## Checks by hand

Neither opens a window or is part of `pnpm check`.

- `pnpm pack:release` runs `pnpm build:runner`, packs `dekto-runner-darwin-arm64`, `@dekto/core`,
  `dekto-cli` and `create-dekto` into `dist/npm/` (git-ignored), lists every packed file with
  its mode and size, and checks them: the files each package ships and no others, no test
  files, `LICENSE` and `README.md`, the executable bits, one version and exact dependencies on
  each other, no dependency at all for `create-dekto` and exact versions for the apps it makes,
  and no path of the machine that packed them. It writes `dist/npm/SHA256SUMS` and publishes
  nothing. Each package's `prepack` builds what it ships: `@dekto/core` compiles `src` into `dist`
  (modules and declarations of what `src/index.ts` reaches), `dekto-cli` bundles its `dist`,
  and the runner's refuses a `bin/` that is missing or of another version or protocol. The
  runner's `bin/` stays filled afterwards, so it wins over cargo here (see above).
- `node scripts/accept-dev.mjs` installs the tarballs in `dist/npm/`, as `SHA256SUMS` names
  them, in a folder outside the repository. There the app type-checks strictly against the
  packed declarations (`skipLibCheck: false`, no Node types, one copy of React and of its
  types), bundles to the size it has from `src`, and, without cargo, loads, refreshes after an
  edit, breaks, shows the error screen and loads the fix. Then it runs `dekto build` and
  `dekto package`, signed ad hoc, in the same folder. Then the packed `create-dekto`, installed
  there with npm, makes a second app; once its package.json is seen to name the release's exact
  versions, the script points pnpm at the tarballs, and the app installs offline, type-checks
  with its own tsconfig, loads, refreshes, breaks and loads its fix, and is built and packaged
  the same way. It needs `pnpm pack:release` and a debug build of `dekto-runner-headless`.
- `node scripts/measure-dev.mjs saves`, `… refreshes`, `… reloads` and `… refresh-memory`
  measure what follows, each in about a minute; `--count` and `--until-reload` make a run
  longer. They need `pnpm build` and a release build of `dekto-runner-headless`.

## Measurements

On an Apple M4 Pro with Node 24.11, 2026-12-23, load average 1 to 3 and no other build
running, development bundles, the release profile of the window-less runner, 120 saves each
(`scripts/measure-dev.mjs`). Nothing is painted in that runner, so neither figure includes a
frame on a screen, and the two do not end at the same point: a load ends at `applied`, its first
batch in the node tree; a refresh ends at the last `refreshed`, when its JavaScript, React's
commit and the batch that it sends are done, which is also when "Refreshed …" is printed.

| Save to the end, ms             | Fast Refresh: median | p95 | max | Whole load: median | p95 | max |
| ------------------------------- | -------------------- | --- | --- | ------------------ | --- | --- |
| counter, `src/index.tsx`        | 84                   | 86  | 88  | 98                 | 100 | 102 |
| gallery, `src/index.tsx`        | 185                  | 189 | 225 | 329                | 334 | 342 |
| gallery, `src/cards/button.tsx` | 96                   | 100 | 101 |                    |     |     |
| gallery, its 61 modules in turn | 104                  | 181 | 348 | 329                | 335 | 344 |

| Where a refresh's time goes, median ms | counter | gallery entry | gallery card |
| -------------------------------------- | ------- | ------------- | ------------ |
| save → the build starts                | 14      | 15            | 15           |
| build: esbuild, oxc, linking           | 66      | 73            | 72           |
| writing the bundle and the patch       | 0.5     | 0.6           | 0.6          |
| send: patch file → `refresh` line      | 0.2     | 0.5           | 0.5          |
| run: the patch up to the edited module | 1.7     | 2.9           | 2.7          |
| commit: React's refresh and its batch  | 0.5     | 92            | 4.8          |
| settle → the last `refreshed`          | 0.3     | 0.5           | 0.4          |

| Where a whole load's time goes, median ms | counter | gallery |
| ----------------------------------------- | ------- | ------- |
| save → the build starts                   | 12      | 12      |
| esbuild                                   | 59      | 62      |
| bundle file, load line                    | 0.4     | 1.4     |
| load → started                            | 0.6     | 2.0     |
| started → loaded                          | 25      | 61      |
| loaded → applied                          | 0.5     | 192     |

- The build is most of a refresh. esbuild still makes the whole bundle at each save, and the
  modules for the patch cost 7 to 11 ms more. Running the patch costs milliseconds; what costs
  more is React drawing again what the change reaches.
- A save of the entry draws the whole app again. So does a module that much of it uses: in
  gallery, `kit.tsx` took 320 and 348 ms, `cards/list.tsx` about 200, and everything else under 200.
- A patch of gallery is 87 KB for a card, 95 KB for the entry and up to 440 KB for a module that
  many others use; of counter, 49 KB.

200 refreshes of one file in one session, after 0, 20, 100 and 200 (heap in use, as `leaks`
counts it, then resident memory of the runner):

| Refreshes             | 0         | 20        | 100       | 200       |
| --------------------- | --------- | --------- | --------- | --------- |
| gallery, a card: heap | 99.6 MiB  | 100.0 MiB | 100.6 MiB | 101.3 MiB |
| its resident memory   | 113.6 MiB | 113.8 MiB | 114.0 MiB | 114.1 MiB |
| counter: heap         | 8.3 MiB   | 8.5 MiB   | 9.2 MiB   | 9.9 MiB   |
| its resident memory   | 29.5 MiB  | 29.8 MiB  | 30.4 MiB  | 31.1 MiB  |

That is 8 to 9 KiB of heap for each refresh, which React keeps of the old components. Threads
and open files stay the same, and so do the run directory's 4 files from the first refresh on.
The command loads the app again once the session has had 64 MiB of patches ([Limits](#limits)):
after 771 refreshes of the card, by then about 6.6 MiB more heap at that rate, and the new
session had the heap of a fresh one, 99.8 MiB. The command itself, Node, grew from 190 to 332
MiB of resident memory over the 200 refreshes of the card; in another run from 236 to 399 MiB
over 772, so more slowly the longer it ran.

Of whole loads, on 2026-11-26: with esbuild's own watcher, which looks at a sample of the files
every 100 ms, the same saves took 133, 335 and 439 ms (median) and 180, 386 and 689 ms (p95).
On screen, with a real window, counter took 142, 194 and 293 ms (min, median, max of 20 saves,
±190 ms) from the write to the first capture that showed it; that was with esbuild's watcher.

200 reloads of gallery in one runner process, after 20, 100 and 200: 145 MiB of resident
memory each time; 82.3 MiB of heap in use, 61 KiB more at the end; 5 threads, 4 open files and
2 files in the run directory each time.

The error screen costs 44 ms once, after the first load, and 28 to 30 ms for each failure.
Checking the packaged runner's hash costs about 7 ms at the start.

## Not there

- An API for modules to take part in a refresh (`import.meta.hot`), and state that survives an
  error at run time.
- React DevTools and a JavaScript debugger.
- Type checking: run `tsc --noEmit --watch` beside it.
- esbuild plugins or options of the app's own.
- Other platforms than macOS on Apple silicon, and remote devices.
- A command that creates an app, and published npm packages. Update packages are
  `dekto build`, `dekto keygen` and `dekto publish`, in
  [ota.md](ota.md#building-and-publishing).
