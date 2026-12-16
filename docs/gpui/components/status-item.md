# Status item

A status item is an icon an app puts in the right-hand side of the macOS menu bar, with
an optional title, tooltip and menu ([TRAY-1](../../decisions/TRAY-1.md)). The app
declares its items with `<StatusItem>` ([host APIs](../../host-apis.md#menu-bar-icons)),
which JS sends as the main root's `status_items` declaration
([protocol](../../protocol.md#status-items)). dekto-core validates and retains it per
root (`dekto_core::StatusItems`, `Tree::status_items`). The native half is
`dekto_gpui::status_item`: the process's `StatusBar`, the pure model and diff in
`status_item/model.rs`, a session's icon loads in `status_item/icons.rs`, and the AppKit
items in `status_item/native.rs`.

On macOS each declared item is one `NSStatusItem`, and AppKit opens its `NSMenu` by
itself when the person clicks the item, so the menu opens, highlights and shows its
checkmarks while JS is busy. JS runs only when the person picks a command. On every
other platform the declaration decodes, validates, is retained and is diffed exactly as
on macOS, and nothing is shown ([other platforms](#other-platforms)).

## Modules

| Module                         | Owns                                                                                                                                                                                                                                                                                        |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `status_item.rs`               | `StatusBar`, the process's one GPUI global: the installed items, the session whose declaration they show, the main window `open` shows, the platform, and the task that delivers choices. The `StatusPlatform` seam, the selection queue (`Offers`), `install`, `sync`, `end` and `deliver` |
| `status_item/model.rs`         | What native shows: `StatusModel` per declaration, each slot's chrome, flat menu rows and selection table, the stopped menu, tag packing, and `Installed::update`, the diff to platform changes. Pure, no GPUI type (`check:repo` `GPUI_FREE_MODULES`)                                       |
| `status_item/icons.rs`         | A session's bundle icon loads: the cache, one load per item, generations, the settle signal and the report bound                                                                                                                                                                            |
| `status_item/native.rs`        | The AppKit platform (macOS only): `NSStatusItem` per slot, the button's chrome, `NSMenu` from the rows, icon images from checked pixels, and `DektoStatusMenuTarget`. One of the `dekto-gpui` modules allowed `unsafe_code` ([window](window.md#quit))                                      |
| `status_item/recorded.rs`      | `Recorded`, the platform the test harnesses install (`cfg(any(test, feature = "test-support"))`): it records every call and rebuilds what would show                                                                                                                                        |
| `test_support/status_probe.rs` | `dekto_gpui::status_probe::StatusItemProbe` (test-support, macOS): builds status menus and buttons through the production code, unattached, for the main-thread bin                                                                                                                         |

The session's side is in `session_core.rs` (`SessionCore::status_items_committed`,
`update_status_items`, the sync timer and the icon state), `commit.rs`, which calls it
after every applied batch, `stopped.rs` (`Surface::show_stopped` arms a sync) and
`session.rs` (`install_native` right after the main window opens, `status_item::end`
when a session ends).

In a [menu-bar-only app](#menu-bar-only-apps), `status_item.rs`
applies the safety net (`StatusModel::with_safety_net` in `status_item/model.rs`, and
`StatusModel::fallback` before any session declared items) to every shown model, and
shows the fallback item `STATUS_FALLBACK_WAIT` (1 s) after `install` if no item shows by
then. `main_window.rs` decides the mode and holds the main window's part in it.

## Sync

- **Commit.** After a batch applies, `commit.rs` calls
  `SessionCore::status_items_committed` with `ChangeSet::status_items`. It arms a sync
  when the declaration changed, and on the session's first commit after it took over
  items another session declared ([lifetime](#lifetime)). The router copies
  `status_items` into the main window's slice (`window_router.rs`), so a declaration
  made while a `<Window>` is open still syncs.
- **Coalescing.** `SessionCore::update_status_items` arms at most one sync at a time.
  The sync runs from a spawned task, never inside the commit's lease: at once when the
  session's last sync was `STATUS_SYNC_INTERVAL` (100 ms) ago or more, and otherwise at
  that time. It reads the declaration retained when it runs, so changes in between are
  skipped and only the latest is shown. There is no cumulative cap: the menus are
  Dekto's own `NSMenu`s, not GPUI's never-freed menu actions
  ([menu bar](menu-bar.md#rebuild-budget)), and the interval bounds the work to 10
  syncs a second of at most 256 menu entries.
- **Icons first.** A sync first starts the loads the declaration's bundle icons need and
  waits for them, at most `STATUS_ICON_WAIT` (250 ms), then shows the items
  ([icons](#icons)).
- **Model and diff.** The sync builds a `StatusModel` from the retained declaration, the
  app's name (`WindowMenu::app_name`, the name the menu bar uses) and the session's
  state, and `Installed::update` returns the platform calls that show it, in order: per
  kept slot its chrome, then its menu; then new slots in order; then removed slots from
  the end.
  - A chrome change (icon, loaded pixels, title, tooltip, label) is `set_chrome`.
  - A menu whose rows changed (labels, checkmarks, enabled states, structure) gets a new
    build and `set_menu`, which installs a new `NSMenu`.
  - A menu with the same rows and new tokens keeps its build and native menu and takes
    the new selection table, so a menu the person has open stays usable and its rows
    now post the new tokens.
  - More slots are `create`d after the others, fewer `remove`d from the end. A kept
    slot is the same native item, so its position stays.
- **Failed sessions.** A failed session's armed sync shows nothing, unless the session
  stopped ([lifetime](#lifetime)); an ended session's armed sync is dropped with it.

## Menus and tags

A slot's menu is flat rows in document order (`model::Row`): an item, a separator, and a
submenu bracketed by its start and end. The platform builds an `NSMenu` from them with
one stack, linear in the rows, and two menus of the same shape compare equal.

Tokens and `activates` are not in the rows. They live in the slot's selection table,
one entry per choosable row, in document order: a command (its token and whether it
`activates`) or a role. A disabled command and the stopped notice have no entry and show
disabled.

Roles are labelled natively: `open` is "Open _App_" and `quit` "Quit _App_", where
_App_ is the app's name.

A menu item's tag packs the build of its menu in the high 47 bits and its row in the low
16 (`model::Tag`), so it stays a non-negative `NSInteger`. Builds start at 1 and grow by
one with every rebuilt menu, so a choice made in a replaced or removed menu names a build
no slot has and resolves to nothing. Build 0, the tag AppKit gives an untagged item,
never names a menu. At ten rebuilds a second the 47-bit build wraps after more than
400,000 years.

## AppKit

All AppKit calls are in dekto-gpui, on the GPUI main thread.

- **Install.** `status_item::install_native(main, cx)` is the one production install, in
  `run_process` right after the main window opens: `native::AppKit` on macOS,
  `Unsupported` elsewhere. `status_item::install(make, main, cx)` takes a factory that
  receives the selection queue (`Offers`), so the platform's menu target holds its own
  clone; the harnesses pass a `Recorded` platform.
- **Items.** One `NSStatusItem` per slot, made with `NSVariableStatusItemLength` by
  `create` and removed with `removeStatusItem:` by `remove`, from the end. `set_chrome`
  and `set_menu` change the same item in place. When the platform is dropped it removes
  every item before it releases the menu target.
- **Chrome** (`native::apply_chrome`, which replaces everything the previous chrome
  set):
  - image: an SF Symbol from `imageWithSystemSymbolName:accessibilityDescription:`, with
    the accessibility label as its description, a template as AppKit makes it; or a
    bundle icon's image once its pixels are loaded ([icons](#icons)). An unknown symbol,
    and a bundle icon still loading or failed, give no image;
  - title: beside an image, the declared title or none. Without an image it is never
    empty: the title, else the app's name, else `"Dekto"`
    (`native::LAST_RESORT_TITLE`, reached only with a blank app name). An item with
    neither image nor title would have no width, and its menu could never open;
  - image position: `NSImageLeading` with a title, `NSImageOnly` without, `NSNoImage`
    without an image;
  - tooltip: `setToolTip:`, cleared when absent;
  - accessibility label: `setAccessibilityLabel:` with the declared `label`, cleared
    when absent, so VoiceOver falls back to AppKit's own reading of the title or the
    image's description.
- **Menus** (`native::menu`): `nil` for a slot without rows, so a click shows nothing
  and the item is an indicator. Every menu and submenu has `autoenablesItems` off:
  enabled states are the declaration's. A row with a table entry is enabled, tagged, and
  has the target `DektoStatusMenuTarget` and the action `select:`; a row without one is
  disabled, with no target, no action and tag 0. A checkmark is
  `NSControlStateValueOn`. A separator is `separatorItem`; a submenu is an item whose
  `submenu` is a new `NSMenu` titled with its label. Status menus have no key
  equivalents.
- **The menu target.** One `DektoStatusMenuTarget`, a main-thread-only `NSObject`
  subclass (`define_class!`), lives as long as the platform and is the target of every
  menu item ever built. A menu item does not retain its target, so a menu the person
  keeps open after it was replaced must still message a live object. Its one ivar is the
  `Offers` clone. `select:` downcasts the sender to `NSMenuItem`, reads its tag and
  `try_send`s it on the bounded queue (`STATUS_SELECTION_QUEUE` = 16), then returns. A
  full queue drops the click. The callback never calls into GPUI or JS, and never waits.
- **Unsafe.** The class definition, its `init`, `setTarget:` and `setAction:` per row,
  the bitmap rep initialiser and the pixel copy are the module's `unsafe` sites, each
  with a `// SAFETY:` proof. The module is listed in
  `crates/dekto-js/src/tests/unsafe_scope.rs`.

## Choices

One foreground task, started by `install`, takes tags off the queue and calls
`status_item::deliver`, which resolves the tag in the installed tables. A tag of a
replaced or removed menu resolves to nothing and does nothing.

- **Command.** It posts `menu_select` with its token on `CommandTarget.root`, the main
  root, only while the session whose declaration is installed is `CommandTarget.session`.
  When it `activates`, it first calls `PlatformEffects::activate` (in production
  `cx.activate(true)`), so a window the command opens comes to the front; a command
  without it leaves the frontmost app alone. The renderer routes `menu_select` through
  the main root's declarations, so the menu bar's and the status items' tokens share one
  session-wide space, as [the menu bar](menu-bar.md#js-declarations) does.
- **`quit`.** `PlatformEffects::quit`, which asks the quit driver, as the app menu's Quit
  does ([window](window.md#asking-before-a-quit)). It posts no `menu_select`. An app that is
  asked has its main window shown first, hidden or not, so its question can be seen.
- **`open`.** `main_window::reveal`: `PlatformEffects::activate`, then
  `PlatformEffects::show_main` on the main window the bar was installed with (in
  production `activate_window()`, whose `makeKeyAndOrderFront:` also shows a hidden
  window). It posts nothing.

Roles act whatever the session's state: during a held frame, after a replacement and
after a stop. Neither waits on JS.

## Icons

- **SF Symbols.** Shown by name through `imageWithSystemSymbolName:`. A name the system
  does not have gives no image; the item shows its title, or the app's name, and the
  session reports it.
- **Bundle PNGs.** A session loads each with `dekto_assets::load_icon(relative, roots)`
  on GPUI's background executor, never on the main thread, the JS thread or in a frame
  (`status_item/icons.rs`, started by `SessionCore::load_status_icons`). The roots are
  the session's assets grant (`image_roots`), and the path is confined as an Image's
  `bundle` source is. Limits are dekto-assets constants: `MAX_STATUS_ICON_BYTES`
  (256 KiB; the metadata and the read are both bounded), `MAX_STATUS_ICON_DIMENSION`
  (256 px a side) and `MAX_STATUS_ICON_ASPECT` (4: the width at most four times the
  height; a tall icon is not bounded). PNG only. Over a limit is
  `LoadError::IconTooLarge`, checked from the PNG header before any pixel is decoded.
- **The image.** `native::icon_image` builds an `NSBitmapImageRep` whose plane AppKit
  allocates (8-bit RGBA, straight alpha, meshed, device RGB), checks its geometry, fills
  it row by row from the checked BGRA (swapped to RGBA), and retags it sRGB, as a PNG's
  colours are. It is never built from the file's bytes, so AppKit's image decoders never
  parse bundle data. It is drawn `STATUS_ICON_POINTS` (18) points tall, with the width
  from the aspect ratio (`native::icon_points`), so a 36 px tall PNG is sharp on a 2×
  display. It is a template, drawn in the menu bar's own ink, unless the declaration says
  `template: false`. The accessibility label is also the image's description.
- **Cache.** Per session, the outcomes of the `STATUS_ICON_CACHE` (8) most recently
  used paths, failures included, so an app that alternates two icons loads each once and
  a missing file is not read again at every sync. The cache is keyed by path; `template`
  is applied when the image is built.
- **Churn.** At most one load per item runs. An item that declares another icon while
  its load runs moves to a new generation, and the old load's outcome is dropped when it
  lands. The loaded pixels are part of the item's chrome (`Chrome::pixels`, compared by
  identity, never by content), so an icon landing is an ordinary chrome change.
- **Waiting.** A sync waits for the loads it started, at most `STATUS_ICON_WAIT`
  (250 ms), before it shows anything, so a new item appears with its icon and a shown
  item changes from one icon to the next without showing its text in between. A load
  slower than that shows the text until it lands; the load then arms a new sync, which
  shows the icon.
- **Reports.** An icon that cannot show is a `RenderDiagnostic::StatusIcon { item,
  problem }`, never an apply error: the session runs on. `problem` is
  `StatusIconProblem::UnknownSymbol`, or `Asset` with the code an Image's load failure
  gives (`TooLarge` covers the icon limits). It is reported once per failing source
  (path or symbol name) and session, for at most `STATUS_ICON_REPORTS` (16) sources a
  session. `item` is the item's position in the declaration, from 0; neither the path
  nor the symbol is echoed, since both come from the bundle. A bundle failure is reported
  when its load lands; an unknown symbol after a sync shows it, and a session that takes
  over unchanged items learns of theirs too. `dekto dev` prints it as
  `[runner] render: status item 0: …`, and a packaged or plain runner as
  `[warn] render: …` on stderr.

## Limits

The declaration's limits (4 items, 256 menu entries, depth 4, text and path bytes) are
dekto-core's and are in [protocol](../../protocol.md#status-items). Native adds these:

| Constant                    | Where                   | Value   | Bounds                                               |
| --------------------------- | ----------------------- | ------- | ---------------------------------------------------- |
| `STATUS_SYNC_INTERVAL`      | `status_item.rs`        | 100 ms  | the shortest time between two syncs of one session   |
| `STATUS_SELECTION_QUEUE`    | `status_item.rs`        | 16      | choices waiting for delivery; a full queue drops one |
| `STATUS_ICON_WAIT`          | `status_item/icons.rs`  | 250 ms  | how long a sync waits for the icon loads it started  |
| `STATUS_ICON_CACHE`         | `status_item/icons.rs`  | 8       | icon paths a session keeps, failures included        |
| `STATUS_ICON_REPORTS`       | `status_item/icons.rs`  | 16      | failing icon sources a session reports               |
| `STATUS_ICON_POINTS`        | `status_item/native.rs` | 18      | the height an icon is drawn at, in points            |
| `MAX_STATUS_ICON_BYTES`     | dekto-assets            | 256 KiB | an icon PNG's encoded size                           |
| `MAX_STATUS_ICON_DIMENSION` | dekto-assets            | 256     | an icon's width and height in pixels                 |
| `MAX_STATUS_ICON_ASPECT`    | dekto-assets            | 4       | an icon's width as a multiple of its height          |

## Lifetime

The items belong to the process (`StatusBar` is created once, in `run_process`); each
sync records the session whose declaration is installed, by its main surface's entity id.

| When                                                                                 | What shows                                                                                                                                                                                                                                             | Whose JS gets choices                   |
| ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------- |
| Launch                                                                               | Nothing until a commit declares items                                                                                                                                                                                                                  | —                                       |
| A commit changes the declaration                                                     | The same items, updated in place within `STATUS_SYNC_INTERVAL`; new ones after the others, removed ones from the end                                                                                                                                   | the running session                     |
| A session ends (a `dekto dev` reload, an update applied now, the dev error screen)   | `Surface::end_session` calls `status_item::end`, so the bar forgets it as the declarer, and drops its armed sync. The items stay, inert: their commands post and activate nothing; `open` and `quit` still work                                        | nobody, until a session takes them over |
| The new session's first applied batch                                                | It takes the items over, whether or not the batch changes the declaration: the sync shows its declaration on the same native items, so nothing flickers and the person's ⌘-drag placement is not reset by Dekto. Items it does not declare are removed | the new session                         |
| A held session shown without a commit (an alert, a file panel, the 2 s `HOLD` bound) | The old items, inert; nothing is taken over until the session's first commit                                                                                                                                                                           | nobody                                  |
| The dev error screen                                                                 | Its first batch declares nothing, so its takeover removes every item                                                                                                                                                                                   | —                                       |
| The app stops because of an error (`Surface::show_stopped`)                          | Every item keeps its chrome and its menu becomes the stopped menu ([below](#stopped-menu))                                                                                                                                                             | nobody (the runner's failure latch)     |
| Quit                                                                                 | The items go with the process; nothing waits on JS                                                                                                                                                                                                     | —                                       |

Takeover is `SessionCore::status_items_committed`: a session's first commit arms a sync
when the bar shows items it did not declare (`status_item::inherited`). The sync runs
from a task after the batch has applied, so a session that declares the same number of
items updates them in place instead of removing and creating them. `Surface::inherit`
does not touch the items: it runs inside `Held::show`, before the batch applies, and a
sync there would remove items the batch is about to declare again.

`STATUS_SYNC_INTERVAL` is kept per `SessionCore`, so a new session's first sync is not
delayed by the old session's last one: a replacement costs at most one extra sync.

### Stopped menu

`Surface::show_stopped` arms a sync. A stopped session shows, for every item, its chrome
and the stopped menu: the stop notice "This app stopped because of an error."
(`stopped::STOPPED_TEXT`, disabled), a separator, "Open _App_" and "Quit _App_". An item
declared without a menu gets this menu too.

- A session that stopped after one of its commits armed a sync shows its own declaration
  with that menu, even when the stop came from a rejected batch.
- A session that stopped before its first commit has no declaration of its own; the
  items it took over keep their chrome and get the stopped menu
  (`Installed::stopped`).
- A session that failed without stopping (a replaced one) shows nothing more.

`dekto-runner --dev` never asks for the stop notice, since the command's error screen
replaces the session ([window](window.md#stop-notice)), so the stopped menu does not
appear under `dekto dev`.

## Menu-bar-only apps

`dekto_gpui::Options::menu_bar_app`, off by default, is an app that runs from the menu bar
only (TRAY-1 Stage B; [for apps](../../host-apis.md#menu-bar-apps)). The runner sets it from
`--menu-bar-app`, which `dekto dev` passes, or from a packaged app's `launch.json`; a bundle
or an update never does. What it changes is in `main_window.rs` and `status_item.rs`.

### Sheets on the hidden window

An alert, a file panel and About are sheets on a window, and the main window may be hidden
when one comes. So `main_window::reveal_for_sheet` runs before the sheet is asked for: in
`prompt.rs`, `Controller::present` calls it for every alert, Dekto's own quit alert and
About, and `Controller::open_dialog` for a panel on the main window. It shows the window and
activates the app, as the `open` role does. A question to the app before a quit shows the
window earlier, before JS is asked ([window](window.md#asking-before-a-quit)).

The window shows before the sheet begins: GPUI's `activate` and `prompt` each queue their
AppKit call on the main thread (`crates/gpui_macos/src/window.rs:1812` and `:1733`), and the
window's is queued first. A panel begins in a main-thread task queued after it too.

It does nothing in an app that is not a menu-bar-only one, for a panel on another window, or
when the main window is on screen, if only behind another app's. "On screen" is
`-[NSWindow isVisible]`. A request that is refused, for `busy` for example, shows nothing.

### Giving the front back

Ordering the only window out leaves the app active, and the keyboard goes nowhere. So when
the main window hides, or a window beside it closes, while the app is in front and none of
its windows is on screen (`main_window::leave_front`), the app calls `-[NSApplication hide:]`,
the call of its own Hide item, after which macOS puts the next app in front. Of the other
calls in `NSApplication.h`, `yieldActivationToApplication:` activates nothing by its own
comment, and the header does not say what `deactivate` does.

Dekto remembers that it hid the app itself and undoes it with `unhideWithoutActivation`
(`return_from_back`) before it opens a window, and forgets it once the app comes back in any
other way (`follow_unhide`). `open` and a command that activates unhide the app whoever hid
it, because the person asked for it. The app does not give the front back at launch, while
another app is in front, while it is hidden already, while another window of the app is on
screen, or during a quit.

An app that the person hid (Cmd-H, Hide Others, the Dock) stays hidden when it opens a window
([window](window.md), "While the app is hidden").

Only Dekto's windows count: a panel that AppKit puts up by itself does not keep the front.

## Other platforms

`Unsupported` (`cfg(not(target_os = "macos"))`) shows nothing and never reports an
unknown symbol. Everything above it runs as on macOS: the declaration is decoded,
validated, retained and diffed, and bundle icons are loaded and their failures reported,
because the load path is platform-independent and so tested everywhere. `native.rs` and
the AppKit features are `cfg(target_os = "macos")`.

## Threads

- Nothing in a render, layout or paint path touches status items; syncs run from tasks
  after commits.
- Native never calls or waits on JS. AppKit opens and draws the menu; a choice goes
  from the menu target through the bounded queue to the foreground task, which posts an
  event like any other.
- Icon files are read and decoded on GPUI's background executor.
- Every AppKit callback only posts on a bounded channel and a foreground task delivers,
  as the quit event handler does ([window](window.md#quit)).

## Testing

- **Model** (`src/tests/status_item_model.rs`, through the module's crate API): the
  model of a declaration, fallback titles, rows and tables, tag packing, the diff
  (chrome only, a reshaped menu, the same shape with new tokens, add and remove at the
  end) and the stopped menu; the safety net: the fallback item (running and stopped),
  the appended Quit (a menu without one, an item without a menu, a full menu), a Quit
  anywhere keeping every menu, and the fallback's slot taken in place. Pure, no GPUI.
- **Wiring** (`src/tests/status_items.rs`, with `Headless` and `Recorded`): a commit
  shows its declaration from a task after the commit; changes inside the interval are
  coalesced into one sync of the latest, driven by the test clock, no sleeps; a choice
  posts `menu_select` on the main root; a choice in a replaced menu posts nothing; a full
  queue drops choices without waiting; a declaration made while a `<Window>` is open
  still syncs; `activates`, `quit` and `open`; the stopped menu, after a rejected batch
  too.
- **Icons** (`src/tests/status_icons.rs`): the cache, generations, the settle signal,
  reports, and the production commit path with the fixture PNGs
  `crates/dekto-assets/tests/fixtures/status-template-36.png` and
  `status-colour-72x36.png`. dekto-assets' own tests cover `load_icon`'s refusals.
- **Replacement** (`tests/session_status_items.rs`, with `headless::Sessions`): the same
  count is updated in place after the first batch, extras are removed from the end, a
  first batch that declares nothing removes the items, a session shown without a commit
  takes nothing over, the old items are inert while their roles work, a session that
  stops before its first commit gives the old items the stopped menu, and a replaced
  session's armed sync is dropped. In a menu-bar-only app (`Options::menu_bar_app` in
  `Sessions::run`): the fallback a second after launch and its roles, the first declared
  items taking its place, no fallback when an item is declared in time, the fallback
  again when every item goes, the appended Quit, the stopped fallback, the close button
  and Close Window hiding the main window while the session runs and giving the front
  back, and `open` and re-opening showing it.
- **The front** (`src/tests/menu_bar_front.rs`): when it is given, when not, and what undoes
  it, with the platform's calls recorded.
- **Sheets on the hidden window** (`src/tests/menu_bar_sheets.rs`): an alert, About and a
  file panel show it and activate the app before the sheet is asked for, each time; a refused
  request, a panel on another window, a window already on screen and a windowed app change
  nothing.
- **Launch** (`src/tests/main_window.rs`): `LaunchMode`, what a menu-bar-only app
  decides at launch. The process wiring that consumes it (the Accessory policy, the
  hidden window, no activation, the reopen handler) runs only in `run_process` on the
  real platform, so only the Stage B on-screen checks cover it.
- **AppKit without a status bar.** The plain rules (`symbol_name`, `shown_title`,
  `image_position`, `icon_points`) are libtest tests in `src/status_item/native/tests.rs`
  (macOS only). Menus, buttons and icon images are checked on the main thread by the
  `dekto-gpui-platform-status-menu` bin, run by `tests/platform_status_menu.rs` (the
  `platform_fonts` pattern), through `StatusItemProbe`: it builds unattached `NSMenu`s
  and `NSButton`s with the production code, performs each row's action and checks the
  offered tag, titles, checkmarks and enabled states, and reads back an icon's point
  size, pixels and template flag. It never makes an `NSStatusItem`.
- **Test API.** `Headless` and `headless::Sessions` install a `Recorded` bar and offer
  `status_items()` (what the platform was told to show), `take_status_calls()` and
  `select_status(tag)`, which queues a choice as a click does. `Sessions` also offers
  `menu_effects()`, `window_active()` and `deactivate()` for the roles and `activates`,
  and `press_close_button()`, `choose_close_window()`, `reopen()` and
  `take_main_window_calls()` (`headless::MainWindowCall`: `Hide`, `Show`, and `GiveFront`
  and `Unhide` for the front) for a
  menu-bar-only app, which it runs on every platform when its `Options` ask for one
  (unlike `run_process`, which ignores the option off macOS). A Quit chosen in `Sessions`
  goes on through the quit driver, so the app quits.

## Not verified

Creating, changing and removing real status items needs a window server and a person,
so none of it runs in `pnpm check`. These are AppKit behaviours the design relies on
that no test here checks:

- a newly created item goes to the left of the app's older ones, and a ⌘-dragged
  position is kept while the item exists;
- `setMenu:` while the old menu is open is safe, and the open menu stays the old one
  until it closes (its choices then resolve to nothing, or to the new tokens when only
  the tokens changed);
- `activateIgnoringOtherApps:` from a status menu choice brings the app to the front on
  macOS 14 and later;
- the process's items disappear when it exits;
- template images follow the menu bar's ink in Light, Dark and highlighted, and a sRGB
  colour icon looks right on a wide-gamut display;
- VoiceOver reads the accessibility label;
- for a menu-bar-only app: a `show: false` main window samples, applies commits and
  draws a correct first frame when `activate_window()` first shows it; `orderOut:`
  (deferred out of `windowShouldClose:`) leaves GPUI's window state consistent; GPUI's
  `with_windowing(Headless)` on macOS sets only the Accessory policy;
- for a sheet on the hidden window: `activateIgnoringOtherApps:` brings the app to the front
  when nobody clicked anything, as when a timer shows an alert; the window is on screen when
  its sheet begins;
- what `isVisible` says for a window in the Dock, and for one of an app the person hid with
  Cmd-H. Dekto takes NO as not on screen, for the sheets and for giving the front back;
- `hide:` puts the app that was behind in front and gives it the keyboard.

## Invariants

- No render, layout or paint path touches status items, and nothing waits on JS.
- At most one sync per session per `STATUS_SYNC_INTERVAL`; each shows the latest
  retained declaration.
- A shown item is never empty: without an image it shows a title.
- A choice resolves only through the installed tables; a replaced or removed menu's
  choice does nothing, and a command posts only for the session whose declaration is
  installed while it is the command target.
- Native builds images only from pixels dekto-assets checked, and text only from
  validated declarations.
- An AppKit callback only posts on a bounded channel; a foreground task delivers.

Stage IDs: TRAY-1
