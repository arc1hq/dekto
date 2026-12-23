# Dekto protocol version 69

This is the wire contract between the JS bundle and the native host at protocol version 69
(`PROTOCOL_VERSION` in `dekto_core` and `packages/dekto/src/protocol.ts`). Sections are by
topic and describe the current version only. [Versions](#versions) lists what each version
added. The embedded host functions are in [host.md](host.md), the app-facing host APIs in
[host-apis.md](host-apis.md).

## Ownership and transport

- `dekto-core` owns the retained tree and imports no UI or JS-engine types.
- GPUI owns the main thread; JS executes on a dedicated thread.
- Render, layout and paint never call JS or wait for its thread.
- Channels carry owned data; no engine handles, closures or borrowed values.
- A React commit that mutates host nodes or window-level declarations or requests a native effect (`scroll_list`, `focus`, `set_split_pane`) sends exactly one batch. A commit with neither sends nothing.
- An empty batch is still legal on the wire and advances the revision; senders have no reason to produce one.
- The engine adapter decodes live values directly; JSON here is a fixture/debug representation, not a JSON bridge.
- Apply errors are fatal to the mounted app: stop commits until runtime restart so host state cannot diverge.
- Serialize native root registration and commits. Publish only successful trees to the renderer.
- Bound channel queues; legal large commits still consume CPU and memory.

## Decode rules

- Reject unknown keys/variants, incorrect types, undefined, fractional integers and nonfinite numbers without coercion.
- Reject null except `menu_bar.menu`, the `window` op `title`, environment `color_scheme`, event `change_text.composing`, `list_range.focus`/`drag`, `selection_change.anchor`/`cursor` and dropped-file `path`; optional fields may be absent, never null.
- Exact objects have only the fields shown below; tuples have exactly the declared number of entries. An object is never accepted as an array: a batch, an op (even one led by its `op` tag), props, a patch, a Style, a `set` value or any nested object given as an array, positional or empty, fails decode.
- Live-value decoding is driven by the schema, not by the data: read only the fields a shape defines, so cycles and extra depth cannot extend traversal.
- Reading a property may run bundle code (getters, proxies). That is not a trust boundary, because the bundle already runs arbitrary JS; the decoder must only stay safe: a `commit` entered while another is decoding throws, and no Rust borrow is held across a property read.
- Enforce resource budgets before allocating: check `ops` length, key counts and string lengths against their caps before building vectors or copying strings.
- A decode failure precedes application. Report its path/op index when available; never submit partial batches.
- Numeric style failures include the field and constraint. Rust constructors return typed constraints; serde Style decoding adds the style field.
- Version values decode as u32, then startup/application checks agreement. TypeScript `isBatch` checks decode outcome, not semantic acceptance. It has no session, so it checks a `font_family` name by its grammar only; whether the session declares it is a decode check.

## Startup

| Message                                | Required fields                                                              | Example                         |
| -------------------------------------- | ---------------------------------------------------------------------------- | ------------------------------- |
| Native startup (`Startup`)             | version: u32; roots: ID[]; environment: EnvironmentSnapshot; fonts: string[] | See [Environment](#environment) |
| JS acknowledgement (`Acknowledgement`) | version: u32                                                                 | `{"version":69}`                |

- Register each native root with `Tree::add_root` before publishing its ID.
- Both peers reject a version mismatch before app execution/commits.
- The protocol requires host interface 10 ([host.md](host.md)); there is no separate host negotiation or fallback. Host interface 4 added the update status (getUpdates, listenUpdates) and the request to apply the pending package now (applyUpdate); host interface 5 added native module calls and events (modules, module, listenModules); host interface 6 added the app's own appearance (setColorScheme); host interface 7 added the app's key-value storage (storage) and the web globals, fetch among them; host interface 8 added an environment per window root (getEnvironment(root)); host interface 9 added open and save dialogs (dialog), file access (files) and notifications (notifications, listenNotifications); host interface 10 adds the app's listener for quit requests (quitRequests), the stream globals, crypto, structuredClone, Blob, File and FormData. None changes a wire type.
- Startup has exactly one root, with its environment snapshot. Decoding `Startup` validates the snapshot against `roots`, so invalid initial samples fail startup.
- `fonts` lists the font families the app declares, one per folder `assets/fonts/<Family>/` that holds a face file, whether or not its faces later load; it is `[]` when the app declares none. Each name is an ASCII letter, then ASCII letters, digits, `-` or `_`, at most `MAX_FONT_FAMILY_BYTES` (32) bytes, and never `system` or `monospace` in any case. Names compare case-sensitively. The list is sorted by bytes, holds no name twice and at most `MAX_FONT_FAMILIES` (32) names. Native builds it from names it has already checked; decoding a `Startup` (the serde mirror and the TypeScript schema) refuses a missing or `null` list, a name that breaks the grammar, an unsorted or repeated list and one over the cap. The bundle reads it as `__dekto.startup.fonts`, a frozen array. A style's `font_family` (v67) accepts exactly these names besides `"system"` and `"monospace"` ([Style values](#style-values)).

### Environment

Startup carries required `environment` data, independent of Batch, Op, Event and tree
revision:

```json
{
  "version": 69,
  "roots": [0],
  "fonts": ["Inter", "Lora"],
  "environment": {
    "root": 0,
    "revision": 0,
    "color_scheme": "dark",
    "titlebar": { "style": "standard", "height": 0, "leading": 0 },
    "locale": {
      "tag": "en-US",
      "date_pattern": "M/d/y",
      "long_date_pattern": "EEEE, MMMM d, y",
      "first_weekday": 1,
      "digits": ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
      "months": [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December"
      ],
      "months_standalone": [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December"
      ],
      "months_standalone_abbreviated": [
        "Jan",
        "Feb",
        "Mar",
        "Apr",
        "May",
        "Jun",
        "Jul",
        "Aug",
        "Sep",
        "Oct",
        "Nov",
        "Dec"
      ],
      "weekdays": [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday"
      ],
      "weekdays_very_short": ["S", "M", "T", "W", "T", "F", "S"],
      "weekdays_standalone_short": ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]
    },
    "window": { "width": 1000, "height": 700, "scale": 2, "font_scale": 1 }
  }
}
```

Every object has exactly these keys, and `window`, `titlebar` and `locale` are objects,
never arrays. Environment `root` is the window the snapshot describes: in `Startup` the
sole registered native root, later that root or the root of a window `open_window`
opened ([Windows](#windows)). Revision is a monotonic integer per root in
0..9007199254740991, incremented only on publication of changed values and never
wrapped; each window root counts its own, starting at 0. At exhaustion retain the last snapshot and report a
typed diagnostic once. `color_scheme` is `light`, `dark`, or explicit null when a
backend cannot identify appearance. It is the environment's only nullable field (see
[Decode rules](#decode-rules)); missing color is invalid. Width and height are finite
logical content units in 0..16777216; scale is finite in (0,16]; font_scale is exactly 1.
Invalid initial samples fail startup; invalid later samples retain the last good value
and report once per invalid episode. A snapshot describes the window of its root: its
content size, scale and titlebar are that window's, and its colour scheme and locale
are the app's.
How native throttles and delivers samples, and the JS environment API, are in
[host.md](host.md) and [host-apis.md](host-apis.md).

The `titlebar` object has all three fields: `style` is `"standard"` or `"transparent"`;
`height` and `leading` are finite logical points in `0..=16777216`. Missing fields,
null, unknown keys and invalid metrics fail validation. The independent environment
revision and publication rules apply. Native publishes standard style and zero metrics
by default; transparent launch mode publishes its reserved height and live control
leading space (zero in full screen or with missing buttons), keeping the last valid
sample on invalid metrics. A window root publishes the titlebar its `open_window` spec
declares, with its own control leading space. `useTitlebar()` returns referentially stable metrics and
subscribes only to that slice; titlebar-only changes do not notify dimensions or
appearance subscribers.

#### Locale

`locale` is an exact map-only object, Gregorian only. All eleven keys are required. Wire
order: `months_standalone_abbreviated` follows `months_standalone`, and
`weekdays_standalone_short` follows `weekdays_very_short`. Missing keys, null, unknown keys, arrays in place of the
object and wrong types fail validation in both languages.

| Field                           | Bound                                                                    |
| ------------------------------- | ------------------------------------------------------------------------ |
| `tag`                           | 1..=64 bytes of ASCII letters, digits and `-` (BCP 47 characters)        |
| `date_pattern`                  | 1..=64 UTF-8 bytes; the grammar below, with exactly one `y`, `M` and `d` |
| `long_date_pattern`             | 1..=64 UTF-8 bytes; the grammar below, names allowed                     |
| `first_weekday`                 | integer in 1..=7; 1 is Sunday                                            |
| `digits`                        | exactly 10 strings (zero to nine) of 1..=8 UTF-8 bytes each              |
| `months`                        | exactly 12 names, January first                                          |
| `months_standalone`             | exactly 12 names, January first                                          |
| `months_standalone_abbreviated` | exactly 12 names, January first                                          |
| `weekdays`                      | exactly 7 names, Sunday first (Foundation order)                         |
| `weekdays_very_short`           | exactly 7 names, Sunday first                                            |
| `weekdays_standalone_short`     | exactly 7 names, Sunday first                                            |

Each name is 1..=128 UTF-8 bytes. No string may contain a Unicode `Cc` character (C0
U+0000..U+001F, DEL U+007F, C1 U+0080..U+009F) or a lone surrogate; bidi marks such as
U+200F and other format characters are allowed. The whole object is at most 8192 bytes,
measured as the UTF-8 length of its compact JSON encoding (`JSON.stringify` with no
whitespace; `"` and `\` count two bytes). Key order does not change the length. Every
field at its plain-character bound takes 7,983 bytes, so within the per-field bounds the
limit is reachable only through escaped characters. A name-array validation error names
its list (for example `names:months_standalone_abbreviated` or
`names:weekdays_standalone_short`).

`months_standalone` is the full name and `weekdays_very_short` the narrow one ("S").
`months_standalone_abbreviated` and `weekdays_standalone_short` are AppKit's calendar
header ("Nov 2026") and weekday row ("Su Mo Tu We Th Fr Sa"), measured on screen in
CUA-2.

**Pattern grammar.** Pattern letters are ASCII `A`-`Z` and `a`-`z` (Unicode TR35); any
other character outside quotes is a literal, so `y年M月d日` and Thai text parse as
literals. `'text'` is quoted literal text and `''` is one literal quote, inside or
outside quotes; an unclosed quote is invalid.

| Token        | Meaning                               | Allowed in               |
| ------------ | ------------------------------------- | ------------------------ |
| `y`, `yy`, … | full year, never two digits           | both                     |
| `M`, `MM`    | month number, unpadded or zero-padded | both                     |
| `d`, `dd`    | day number, unpadded or zero-padded   | both                     |
| `MMMM`       | month name from `months`              | `long_date_pattern` only |
| `E`, `EEEE`  | weekday name from `weekdays`          | `long_date_pattern` only |

Any other letter (an era `G`, an hour `h`) or width (`MMM`, `ddd`, `EEE`) is invalid.
`date_pattern` must contain exactly one each of `y`, `M` and `d`; `long_date_pattern`
has no field-count rule. `dekto-core` parses patterns (`parse_pattern`) into typed
tokens; a snapshot that validates always parses. JS checks the grammar only in tests;
the package entry point never imports the checker.

**Native capture (macOS).** At startup, `dekto-gpui` reads the user's
`autoupdatingCurrentLocale` through a Gregorian `NSCalendar` and an `NSDateFormatter`
whose locale has its `calendar` keyword replaced by `gregorian`:
`dateFormatFromTemplate` of `yMd` and `yMMMMEEEEd`, `firstWeekday`, `monthSymbols`,
`standaloneMonthSymbols`, `shortStandaloneMonthSymbols` (CLDR width "abbreviated", for
`months_standalone_abbreviated`), `weekdaySymbols` and `veryShortWeekdaySymbols`.
Foundation has no symbol list for CLDR's "short" weekday width: `shortWeekdaySymbols`
are the abbreviated "Sun" and `veryShortWeekdaySymbols` the narrow "S". So
`weekdays_standalone_short` is a second Gregorian formatter of the same locale, pinned
to UTC with the format `cccccc`, formatting noon UTC of Sunday 1970-01-04 and the six
days after it. Digits are an `NSNumberFormatter` for the locale formatting 0 to 9, so
the locale's numbering system (including `@numbers=` overrides) decides them. The tag is
the identifier with `@` keywords dropped and `_` turned into `-`. A field outside its
bound or the grammar is replaced, never truncated: patterns by `y-MM-dd` and
`EEEE, d MMMM y`, every other field by its en-US value; a field that would break the
8 KiB limit falls back too. Native reports each replaced field once per capture through
the existing non-fatal environment diagnostic (`EnvironmentError::Locale`), and repeats
nothing while the same fallback recurs. Other platforms publish the en-US constants.

**Publication.** Each time the window becomes active, native reads the locale and
the system time-zone name again. When either differs from what was last published,
it publishes a new environment revision at once, outside the 100 ms bounds interval,
carrying any pending bounds sample. This is the one exception to "revisions advance
only on changed values": a time-zone change republishes an unchanged locale so JS can
recompute "today" from `new Date()`. Revision exhaustion still stops publication.
Bounds and appearance samples reuse the last captured locale and never read
Foundation. Activation is the trigger because Foundation's
`NSCurrentLocaleDidChangeNotification` and `NSSystemTimeZoneDidChangeNotification`
can only be observed through `unsafe` registration, which this workspace confines to
the engine heap probe. A settings change reaches an inactive app; a time-zone change
while the window stays active is seen at the next activation.

**JS.** `getLocale()` and `useLocale()` (own module and store, like `useTitlebar`)
return the host's frozen locale object, arrays included. The value keeps its identity
while every field is equal, so a republish with an unchanged locale, and bounds,
appearance or titlebar changes, rerender no `useLocale` caller. An app that imports
neither bundles neither.

## Identities and content

- ID is an integer in 0..9007199254740991 (2^53−1); Rust `NodeId` enforces this at construction/decode.
- Root IDs occupy 0..65535: the native roots startup registers (root 0) and the window roots JS opens with `open_window` (1..=65535, [Windows](#windows)). JS creates allocate 65536..9007199254740991.
- JS create IDs strictly increase globally across all windows. Successful creates advance the high-water mark.
- Destroyed/skipped IDs never become available again; failed batches consume none.
- Exhausted identity space requires a fresh runtime.
- There is no implicit root. JS cannot create, patch, detach or destroy a root; it opens and closes window roots only with `open_window` and `close_window`, and never closes a native root.
- Retained roots are explicit `NodeKind::Root`; JS content is `NodeKind::Element(Kind)`.
- Detached subtrees persist until attached or destroyed; renderer root iteration excludes them.
- Every attached node occurs once in its parent's ordered list and has the matching parent link.
- Cycles, sharing and dangling references are forbidden.

| Parent            | View | Text | TextInput | Image | ActivityIndicator | Slider | Stepper | Raw | Root |
| ----------------- | ---- | ---- | --------- | ----- | ----------------- | ------ | ------- | --- | ---- |
| Root              | yes  | yes  | yes       | yes   | yes               | yes    | yes     | no  | no   |
| View              | yes  | yes  | yes       | yes   | yes               | yes    | yes     | no  | no   |
| Text              | no   | yes  | no        | no    | no                | no     | no      | yes | no   |
| TextInput         | no   | no   | no        | no    | no                | no     | no      | no  | no   |
| Image             | no   | no   | no        | no    | no                | no     | no      | no  | no   |
| ActivityIndicator | no   | no   | no        | no    | no                | no     | no      | no  | no   |
| Slider            | no   | no   | no        | no    | no                | no     | no      | no  | no   |
| Stepper           | no   | no   | no        | no    | no                | no     | no      | no  | no   |
| Raw               | no   | no   | no        | no    | no                | no     | no      | no  | no   |

A View carrying `layer` (see [Layers](#layers)) is the one exception to the View row: only a Root
may parent it.

| Content                                   | Shape/example                                                                                                                                                                    | Meaning                                                                                      |
| ----------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| View                                      | `{"view":{}}`                                                                                                                                                                    | Container with View Props                                                                    |
| Text                                      | `{"text":{}}`                                                                                                                                                                    | Paragraph with Text Props; nested Text is an inline span                                     |
| TextInput                                 | `{"text_input":{}}`                                                                                                                                                              | Input leaf with core-owned live edit state; `combobox` links (v44), `secure`, `frame` (v69)  |
| Image, ActivityIndicator, Slider, Stepper | variants `image`, `activity_indicator`, `slider`, `stepper`                                                                                                                      | Leaves; see [Leaf kinds](#leaf-kinds)                                                        |
| Raw                                       | `{"raw":"hello"}`                                                                                                                                                                | React text instance; no props/events/children                                                |
| View Props                                | `{"style":{},"hover_style":{},"pressed_style":{},"press":false,"focusable":false,"focus_style":{},"hidden":false,"scroll":"none"}`                                               | All fields optional; defaults shown; every other View field is in the props table below      |
| Text Props                                | `{"style":{},"hover_style":{},"pressed_style":{},"press":false,"focusable":false,"focus_style":{},"hidden":false}`                                                               | All fields optional; the fields the props table marks for Text; View-only fields fail decode |
| PropsPatch                                | `{"style":"reset","hover_style":{"set":{}},"pressed_style":"keep","press":{"set":true},"focusable":{"set":true},"focus_style":"reset","hidden":"reset","scroll":{"set":"both"}}` | All fields optional; omission keeps current value                                            |
| Patch<T>                                  | `"keep"`, `"reset"`, `{"set":VALUE}`                                                                                                                                             | Preserve, restore default, replace                                                           |

Raw text (a `raw` create, a `text` op or the piece of an `append_text` op) is a string like
any other: native rejects a lone surrogate and a string over `MAX_TEXT_BYTES` UTF-8 bytes. For
`append_text` that limit holds for the whole text with the piece added. The JS renderer never
sends one. It replaces each lone surrogate with U+FFFD. Text over `MAX_TEXT_BYTES` throws: at
render (`createTextInstance`), or for a replaced string in `updateText`, before the update
changes anything. An error boundary above recovers, so that commit's batch carries its other
changes without the refused text, and the fallback follows in the next batch.

A raw text that grew at its end travels as its new piece. The renderer compares the next string
with the one it holds, both after the repair above. If the held one is not empty and the next
one begins with it, the op is `append_text` with the rest; otherwise it is `text` with the whole
string. Apps do nothing for this. The piece never cuts a surrogate pair: both strings are
well-formed, so where the old one ends a character ends. When an app's own string ends inside a
pair, that half is shown and held as U+FFFD. The next string, with the pair whole, no longer
begins with what is held, so it travels whole and comes out right.

Every create prop and declaration of View and Text, and the common props the leaves share.
A kind whose column is empty has no such key: naming it in that kind's create props fails
decode, and a non-keep patch naming it on that kind, on Raw or on a root is an apply
`{"code":"kind","id":ID}` error.
Leaf-specific props are in [Leaf kinds](#leaf-kinds).

| Prop              | View | Text | TextInput | Image | ActivityIndicator | Slider | Stepper | Specified in                                                                 |
| ----------------- | ---- | ---- | --------- | ----- | ----------------- | ------ | ------- | ---------------------------------------------------------------------------- |
| `style`           | yes  | yes  | yes       | yes   | yes               | yes    | yes     | [Style values](#style-values)                                                |
| `hover_style`     | yes  | yes  | yes       | yes   | yes               | yes    | yes     | [Style overlays](#style-overlays)                                            |
| `pressed_style`   | yes  | yes  | yes       | yes   | yes               | yes    | yes     | [Style overlays](#style-overlays)                                            |
| `focus_style`     | yes  | yes  | yes       | yes   | yes               | yes    | yes     | [Style overlays](#style-overlays), [Focus and keyboard](#focus-and-keyboard) |
| `inactive_style`  | yes  | yes  | yes       | yes   |                   |        |         | [Style overlays](#style-overlays)                                            |
| `selected_style`  | yes  | yes  |           |       |                   |        |         | [Style overlays](#style-overlays)                                            |
| `drop_style`      | yes  |      |           |       |                   |        |         | [Style overlays](#style-overlays)                                            |
| `press`           | yes  | yes  | yes       | yes   | yes               | yes    |         | [Hover, pressed and cursor](#hover-pressed-and-cursor), [Events](#events)    |
| `focusable`       | yes  | yes  | yes       | yes   | yes               | yes    | yes     | [Focus and keyboard](#focus-and-keyboard)                                    |
| `hidden`          | yes  | yes  | yes       | yes   | yes               | yes    | yes     | this section                                                                 |
| `accessibility`   | yes  | yes  | yes       | yes   | yes               | yes    | yes     | [Accessibility](#accessibility)                                              |
| `context_menu`    | yes  | yes  |           |       |                   |        |         | this section                                                                 |
| `layout_change`   | yes  | yes  | yes       | yes   |                   |        |         | this section                                                                 |
| `selectable`      |      | yes  |           |       |                   |        |         | [Text props](#text-props)                                                    |
| `number_of_lines` |      | yes  |           |       |                   |        |         | [Text props](#text-props)                                                    |
| `ellipsize_mode`  |      | yes  |           |       |                   |        |         | [Text props](#text-props)                                                    |
| `scroll`          | yes  |      |           |       |                   |        |         | this section                                                                 |
| `stick_to_end`    | yes  |      |           |       |                   |        |         | this section                                                                 |
| `at_end_change`   | yes  |      |           |       |                   |        |         | this section                                                                 |
| `list`            | yes  |      |           |       |                   |        |         | [Lists](#lists)                                                              |
| `layer`           | yes  |      |           |       |                   |        |         | [Layers](#layers)                                                            |
| `focus_group`     | yes  |      |           |       |                   |        |         | [Focus groups](#focus-groups)                                                |
| `focus_entry`     | yes  |      |           |       |                   |        |         | [Focus groups](#focus-groups)                                                |
| `default_action`  | yes  |      |           |       |                   |        |         | [Default button](#default-button)                                            |
| `drop`            | yes  |      |           |       |                   |        |         | [File drops](#file-drops)                                                    |
| `window_drag`     | yes  |      |           |       |                   |        |         | [Window drag regions](#window-drag-regions)                                  |
| `focus_ring`      | yes  |      |           |       |                   |        |         | [Focus ring](#focus-ring)                                                    |
| `split`           | yes  |      |           |       |                   |        |         | [Split views](#split-views)                                                  |
| `split_pane`      | yes  |      |           |       |                   |        |         | [Split views](#split-views)                                                  |
| `outline_row`     | yes  |      |           |       |                   |        |         | [Outlines](#outlines)                                                        |
| `table`           | yes  |      |           |       |                   |        |         | [Tables](#tables)                                                            |
| `table_cell`      | yes  |      |           |       |                   |        |         | [Tables](#tables)                                                            |
| `chevron`         | yes  |      |           |       |                   |        |         | [Chevron](#chevron)                                                          |
| `toolbar`         | yes  |      |           |       |                   |        |         | [Toolbars](#toolbars)                                                        |

- `hidden` defaults to false on every kind with props. A hidden node and its entire subtree take no layout space, are not painted and receive no interaction events (CSS `display: none`). Blur and `change_text` snapshots still synchronize retained native state. JS declares `hidden` from the `hidden` prop or React Native's `display: "none"` in the element's `style`; either one hides it ([Style values](#style-values)), and the node stays hidden when an Activity or Suspense boundary around it shows its content again.
- Hidden nodes retain their IDs and can be patched, restructured and revealed normally. Raw nodes have no props; JS hides raw text by replacing it with an empty string.
- Setting style replaces the whole object. JS merges declarative style fields before sending it.
- `scroll` is `"none"`, `"vertical"`, `"horizontal"` or `"both"`, default none, valid on View only. It is retained, patchable and resettable like `press` and `hidden`; a real change sets `NodeChange::scroll`. A patch naming `scroll` (anything but `"keep"`) on a Text target is an apply error `{"code":"kind","id":ID}`: decode cannot know the target's kind. Rust callers that build a Text with a scroll value get the same error from `Tree::apply`.
- A View with a scroll axis is a scroll container: it clips like `overflow: "hidden"` and lays out as a CSS scroll container, Taffy `Overflow::Scroll` on each scroll axis (with no scrollbar gutter) and `Overflow::Hidden` on the other. As in CSS, its automatic minimum size is zero and its children are still flex items of its padding box: a child with nonzero `shrink` shrinks along the main axis to fit. JS `ScrollView` therefore wraps its children in a content View with `shrink: 0`, as React Native does, and lays it along the scroll axis (column for vertical, row for horizontal).
- The scroll offset is native state, never a prop: it is kept across commits while the node lives, clamped to `[0, content − viewport]` (Taffy's scroll width and height, which include the container's end padding) after every layout, zeroed on an axis that stops scrolling, and dropped when `scroll` is reset to none or the node is destroyed. There is no scroll anchoring: a size change above the viewport moves the content below it. There is no `onScroll` event. `scroll_list` moves a View that scrolls one axis ([Scroll requests](#scroll-requests)); the methods of a `ScrollView`'s ref send it.
- `context_menu` (v24) is a boolean, default false, on View and Text only, inline spans included. It is retained and patchable like `press`: `"keep"`, `"reset"` (false) or `{"set":BOOL}`. TextInput, Image, ActivityIndicator, Slider and Stepper props have no such field, so naming it in their create props fails decode. A patch naming it (anything but `"keep"`) on one of those kinds, on Raw or on a root is an apply `{"code":"kind","id":ID}` error, and a Rust-built leaf with `context_menu: true` fails create the same way. Serde output omits it when false. A real change sets `NodeChange::press`, the press-interest flag, because both decide hit regions and inline-span targets; there is no separate flag. It declares interest in the `context_menu` event (see [Events](#events)), which native posts from pointer input (see [Hover, pressed and cursor](#hover-pressed-and-cursor)) and from the ShowContextMenu action (see [Accessibility](#accessibility)). A span takes part as it does for `press`: the target is the innermost interested span of a paragraph, else the paragraph or View. A node with `context_menu` gets a hit region even without press, hover or cursor interest, so like a pressable node it hides regions painted below it from hover and the cursor.
- `stick_to_end` and `at_end_change` (v69, [CTL-1](decisions/CTL-1.md)) are View-only booleans, default false, each retained and patchable like `press`. `stick_to_end` asks native to keep the View at its end while its content or its viewport changes. `at_end_change` declares interest in the `at_end_change` event ([Events](#events)) and does not need `stick_to_end`. Both belong to the View's own scrolling: on a View whose `scroll` is none or `"both"` they are stored without effect. On a View with a `list`, `at_end_change` is about the list's end, and `stick_to_end` is stored without effect: the list's config has its own. A real change of either sets `NodeChange::scroll`. JS declares them from a ScrollView's `stickToEnd` and `onAtEndChange`, and `at_end_change` also from a List's.
- `layout_change` (v69) is a boolean, default false, on View, Text, TextInput and Image. It declares interest in the `layout_change` event ([Events](#events)). An inline Text stores it without effect. A real change sets `NodeChange::press`, the interest flag. JS declares it while an element has `onLayout`.
- Each of these three takes only a boolean: `null`, numbers and strings fail decode. A Rust-built node of a kind that lacks one fails create with `kind` when it is true. Serde output omits each when false.
- No handler IDs or functions cross the wire; press and context-menu are native event interest.

### Text props

- `selectable` (v27) is a Text-only boolean, default false. It is retained and patchable: `"keep"`, `"reset"` (false) or `{"set":BOOL}`; serde omits false. Naming it on any other kind's create props fails decode. A non-keep patch on any other kind, Raw or a root returns `{"code":"kind","id":ID}` with atomic rollback; a Rust-built non-Text with `selectable: true` fails create likewise. A real change sets `NodeChange::press`; an equal set does not. Nested Text spans store it without effect: only the outer paragraph declares selection. Native gestures, paint, keys and copying are in [selectable text](gpui/components/selectable-text.md). Press targets have priority over selection, including a Text's own `onPress`. Selection posts no events and changes neither the accessibility tree nor Tab order. Use read-only TextInput for a focusable field with a caret and keyboard selection.
- `number_of_lines` (v41) and `ellipsize_mode` (v41) are Text-only:

| Text prop         | Values                                   | Default           |
| ----------------- | ---------------------------------------- | ----------------- |
| `number_of_lines` | integer 1–65535                          | absent: unlimited |
| `ellipsize_mode`  | `"tail"`, `"middle"`, `"head"`, `"clip"` | `"tail"`          |

Both declarations are retained, serialized, and patched with `keep`, `reset`, or
`{"set": value}`. Reset removes the cap or restores tail. Other kinds reject them;
non-keep patches on other kinds fail atomically with `kind`. Nested Text stores
both without effect: only the outer paragraph controls wrapping and truncation.
An ellipsis declaration without a cap has no display effect.

At a definite width, native shaping limits the paragraph to at most the declared
rows and replaces omitted text with `…`; clip omits the affix. Head and middle
apply to one nonselectable row; multi-row and selectable paragraphs use tail.
Max-content width remains the full source width. Width changes re-truncate
natively without JS. All retained source ranges keep their original run styles.
Accessibility names and values use the full source text. Native shaping and caching are
in [text](gpui/components/text.md#line-limits).

Pointer selection resolves displayed source offsets; the ellipsis maps to the
prefix cut, a source grapheme boundary. Word/paragraph gestures, keyboard
selection, Select All and Copy operate on the full source text, including hidden
text; selection paint covers only displayed glyphs. This preserves native copy
semantics without inventing offsets for the generated ellipsis.

JS uses `numberOfLines` and `ellipsizeMode`, validated before native emission:
`<Text numberOfLines={1} ellipsizeMode="tail" style={{ minWidth: 0 }}>Cell</Text>`.

A Text's min-content and max-content widths are its unwrapped line, as GPUI's text system shapes it. This
holds whatever width the paragraph was measured at earlier in the same layout: GPUI's own `StyledText` can
answer an intrinsic probe from an earlier, narrower measurement
([workarounds §11](gpui/workarounds.md#11-retained-shaping-alignment-hit-tests-and-headless-probes)), and
Dekto does not. A flex item's automatic minimum width is its min-content width. So a Text in a row wraps only when it, and every View
between it and the row, declares `minWidth: 0`. Checkbox and Switch put the app's label in a View that
declares it, and RadioGroup's own label Text declares it before `labelStyle`. An app's label Text still
needs `style={{ minWidth: 0 }}` to wrap inside a narrow Checkbox or Switch row (look-3).

### Window drag regions

- View accepts optional `window_drag: true` (v43); false, null and other types fail decode.
  Other node kinds reject the key. Patches accept `"keep"`, `"reset"` and `{"set":true}`;
  non-keep patches on non-Views (including roots and Raw) fail atomically with `kind`.
  Reset disables the declaration. A real change sets `NodeChange::press`; equal and
  net-zero updates leave change flags clear.
- A `window_drag` View is a native window drag region. It takes a hover-only hit region (its
  clipped border box). Hover and occlusion treat it like any region, and it takes no press.
  Native moves the window from it with no JS event, so a drag works while JS is blocked. The
  claim and move rules, the implicit titlebar strip and disabled controls are in
  [window](gpui/components/window.md#window-drag).
- JS exposes `windowDrag?: true` on View. `Toolbar` declares it
  ([toolbar](gpui/components/toolbar.md)).

### Focus ring

- View accepts optional `focus_ring: true` (v69), as `window_drag` is accepted: false, null and
  other types fail decode, other kinds reject the key, patches take `"keep"`, `"reset"` and
  `{"set":true}`, and a real change sets `NodeChange::press`.
- The system's focus ring goes round the border box of a View that declares it, in its corner
  radii, while focus is visible on one of these: the View itself; its parent, when it is the
  first child and not focusable itself; a member of its focus group; a member of its child's focus group
  ([focus](gpui/components/focus.md#the-focus-ring)). After a click it shows only on a member of a focus group
  with the `grid` role that is ringed as a whole, as a calendar is ([after a click](gpui/components/focus.md#after-a-click)). Native finds the one box per frame from
  the focused node. A `focus_style` on that node replaces the ring. The ring is paint only: it
  has no layout, takes no pointer and sends no event.
- JS exposes `focusRing?: boolean` on View and omits the key for false.

### Chevron

A View may declare `chevron` (v50), a native chevron or magnifier mark that native draws
from a cached template. It replaces text glyphs ("⌵", "⌄", "🔍") whose size and position
depended on CoreText font fallback and line-box metrics.

```json
"chevron": {"direction": "up_down", "color": [34, 34, 34, 255]}
"chevron": {"direction": "double_right", "color": [111, 111, 111, 255], "inactive_color": [181, 181, 181, 255]}
```

| Field                  | Value                                                       | Default        |
| ---------------------- | ----------------------------------------------------------- | -------------- |
| `direction`            | `"down"`, `"up_down"`, `"double_right"` or `"search"` (v69) | `down`         |
| `color`                | ColorValue (v69; a Color before)                            | none           |
| `inactive_color` (v59) | ColorValue, as `color`                                      | `color` itself |

- **Decode.** `color` is required, `direction` and `inactive_color` optional;
  serialization writes `direction` and `color` always and `inactive_color` only when
  declared. Any other key (`inactiveColor` included), another direction (`"Down"`,
  `"up-down"`, `"left"`, a trailing space), `null` for the declaration or any field, a
  non-object, and a `color` or `inactive_color` that is no
  [ColorValue](#style-values) fail decode, in create props and in a patch `set`. The
  patch is `"keep"`, `"reset"` (no mark) or `{"set": …}`; a `set` without
  `inactive_color` removes it.
- **Kinds.** View only. Text props have no `chevron` key, so a Text create naming one
  fails decode; a patch that sets or resets it on any kind but View is an apply `kind`
  error, as for `table`. JS throws `Text cannot draw a chevron` before anything is sent.
- **Paint.** The mark is centred in the View's content box (inside border and padding)
  after the View's background and before its children and border, in `color` times the
  inherited opacity. Native resolves a pair and a name where it records the mark, so a
  change of appearance, accent or contrast repaints it in the frame that restyles the
  window, with no batch. While the View's window is not key, or the View is behind an open
  sheet (what `inactive_style` follows,
  [Inactive-window overlay](#inactive-window-overlay)), a declared `inactive_color`
  replaces `color`, times the same opacity; without one the mark keeps `color`. When the window gains or loses key status the frame that activation change
  draws repaints the mark, with no commit and no JS, so it follows activation while JS
  is blocked. Its ink box is snapped to whole device pixels. Hover, pressed, focus,
  selected and inactive overlays do not change either ink, since they style fields the
  declaration does not read; a component that needs another ink patches the
  declaration.
- **Geometry.** `down` is NSComboBox's chevron: a 7.5 x 4.5 pt ink box, 45 degree
  arms, a 1.5 pt stroke with round caps and a round join. `up_down` is NSPopUpButton's
  pair: an up chevron above a down one, centres 6 pt apart, 7.5 x 10.5 pt. The
  measurements are in [chevron](gpui/components/chevron.md#measured-targets).
  `double_right` (v58) is the mark of a toolbar's overflow button
  ([Toolbars](#toolbars)): two right chevrons with the same 1.5 pt stroke, 45 degree
  arms and round caps and join, each 7.75 x 14 pt, the second 7.75 pt after the first,
  so the mark is 15.5 x 14 pt, the ink box desk-15 measured on `NSToolbar`'s » button.
  `search` (v69) has no direction: it is NSSearchField's magnifier, a lens 10 pt across
  with a 1.1 pt stroke and a 1.4 pt handle to the lower right, 12.5 x 12.5 pt. It is a
  value of this field because it is the same kind of mark, so it needs no prop of its own.
- **Layout.** On each axis its style leaves auto, the View takes the ink box's size as
  its size and minimum, as a Stepper takes its native frame, so a childless chevron
  View needs no font. A declared width or height wins.
- **Changes.** A new `direction` is a layout change (the intrinsic size); a new
  `color` or `inactive_color` alone is a paint-only style change.
- **Accessibility.** The mark publishes nothing. A chevron View is published only by
  its own declaration, like any View: without one it is transparent, and on a labelled
  button the button keeps its label and gains no child.
- **Input.** The declaration takes no hit region; a chevron View is interactive only
  through its other props.
- **JS.** Host prop `chevron` on View, in the wire shape. Equality is by value (an
  omitted direction equals `"down"`), so a component that rebuilds the object each
  render sends nothing until a field changes. `ComboBox` declares it on its button
  (`{color}`, a pair of 34 and 230). `Picker` draws `up_down` in its value ink: `"label"`,
  on a disabled trigger the pair of black at 230/255 and white at 216/255, or the colour its
  `itemStyle` sets, a pair or a name included. Neither declares `inactive_color`: no
  inactive ink of theirs has been measured. `Toolbar`'s » declares `double_right` in
  the pair of grey 111 and 141 with `inactive_color` 181 and 98, `NSToolbar`'s »
  measured on screen with the window key and not key
  ([toolbar](gpui/components/toolbar.md#inactive-dimming)). `SearchField` draws its
  magnifier with `search` in the pair of grey 127 and 151, without an
  `inactive_color`: NSSearchField's is the same in a window that is not key.
- **Shared fixture.** `fixtures/protocol/chevron.json` holds create, patch `set`,
  `reset` and `keep` with and without `inactive_color`, a `set` that removes it, `search`, the
  Text apply error and every decode reject in create and in patch `set`. Rust serde,
  QuickJS and the TypeScript schema all run it.

### Style overlays

A Style overlay is a partial Style that native applies over `style` while a state holds.
Every overlay has the same fields, decoding and validation as `style`, and is retained,
patchable (`"keep"`, `"reset"`, `{"set":STYLE}`) and resettable like `style`, default
empty. All style overlays must be objects; arrays are rejected both on create and in
patch `set` values. An empty overlay is the same value as none: setting `{}` over none is
no change, and serde output omits it.

| Overlay                | Kinds                                                | Applies while                                                                | Change flag                                             | JS prop         |
| ---------------------- | ---------------------------------------------------- | ---------------------------------------------------------------------------- | ------------------------------------------------------- | --------------- |
| `inactive_style` (v53) | View, Text (inline spans included), TextInput, Image | the node's window is not key, or the node is behind an open sheet            | `NodeChange::inactive_style` (shared with `drop_style`) | `inactiveStyle` |
| `focus_style`          | every kind with props                                | the node is focus-visible ([Focus and keyboard](#focus-and-keyboard))        | `NodeChange::focus_style`                               | `focusStyle`    |
| `hover_style`          | every kind with props, inline spans included         | the node is hovered ([Hover, pressed and cursor](#hover-pressed-and-cursor)) | `NodeChange::hover_style`                               | `hoverStyle`    |
| `pressed_style`        | every kind with props, inline spans included         | the node is pressed ([Hover, pressed and cursor](#hover-pressed-and-cursor)) | `NodeChange::pressed_style`                             | `pressedStyle`  |
| `selected_style` (v34) | View, Text (inline spans included)                   | the node's nearest row is selected and its owner is emphasized               | `NodeChange::selected_style`                            | `selectedStyle` |
| `drop_style` (v33)     | View                                                 | the node is the resolved target of a file drag ([File drops](#file-drops))   | `NodeChange::drop_style` (shared with `inactive_style`) | `dropStyle`     |

- The effective style is `style`, then `focus_style` while focus-visible, then
  `hover_style` while the node is hovered, then `pressed_style` while it is pressed, then
  `inactive_style` while the window is not key or the node is behind an open sheet, then
  `selected_style` while its row is selected and emphasized, then `drop_style` while it is the resolved drop target, each
  field the overlay sets overriding the one before. Native evaluates every state without
  JS. An inactive window shows no focus ring, so `focus_style` and `inactive_style` never
  apply together; a hover and a press there show only in the fields `inactive_style` leaves
  alone ([TL-5](decisions/TL-5.md)).
- Padding, margin, inset, border widths and border radii are one field each, `flex`
  sets `grow`, `shrink` and `basis`, and the four shadow keys make `shadow`. JS completes
  each of these an overlay sets from `style` before sending it, so a hover `paddingTop`
  keeps the base's other edges and a hover `shadowRadius` the base's shadow colour.
- The table's kinds are the only ones with the key. Elsewhere naming it in
  create props fails decode, a Rust-built node carrying a non-empty one fails create with
  `kind`, and a non-keep patch on such a kind, on Raw or on a root is an apply `kind`
  error; the batch rolls back whole.
- A real change sets the overlay's flag. `layout_style` is set too when a
  field `Style::same_layout` classifies as layout changes, whether or not the overlay is
  active. `drop_style` and `inactive_style` share one bit, read as
  `NodeChange::drop_style` or `NodeChange::inactive_style`; a consumer re-reads both
  overlays. A created node that declares a non-empty `inactive_style` sets that bit too,
  so a renderer can index declarations without reading every created node's props.
  Equal values, keep and net-zero changes set nothing; failed batches restore
  declarations and flags atomically.
- Transition fields in an overlay animate it like any style change (see
  [Style values](#style-values)). What a change of the key window, or a sheet that opens
  or closes over the node, changes is drawn at once, with no transition.

#### Inactive-window overlay

```json
{
  "text": {
    "style": { "color": [29, 29, 31, 255] },
    "inactive_style": { "color": [178, 178, 178, 255] }
  }
}
```

- `inactive_style` applies while the node's window is not key: another window of the app
  is key, or another app is active. AppKit draws both the same way, and it is the state
  GPUI reports as `is_window_active`. A `cursor` in it applies to a hovered node like any
  overlay's.
- It applies behind an open sheet too, as AppKit gives the key window to the sheet and draws
  everything behind it as in a window that is not key. Behind the sheet is every node that is
  neither in the last open sheet that is not `hidden` nor in a root layer after it: the page,
  an earlier sheet, a popover that was there before. A menu or popover opened from the sheet
  is after it. A `modal` layer changes nothing. The look starts at the commit that opens the
  sheet and ends at the one that closes it, while the wash still fades. It is only a look:
  the window stays key for keys, the pointer, focus and tooltips.
- The renderer keeps the set of nodes that declare the overlay, at commit, from the
  `NodeChange::inactive_style` bit and from destruction. When the window gains or loses key
  status it restyles exactly those nodes, in the frame the activation change draws, with no
  commit and no JS, so it works while JS is blocked; a window that declares none does no
  per-node work. When the front sheet changes it restyles the declaring nodes whose place
  behind it changed, in the same commit, and JS sends nothing for them. A paint-only
  overlay repaints; a layout field relays out.
- JS takes `inactiveStyle` on View, Pressable, Text (a nested Text applies it to that
  span), TextInput and Image, completed from `style` like the other overlays. A Slider,
  Stepper or ActivityIndicator host node carrying it throws `<type> does not support
  inactiveStyle`; an Image's may not set padding. `ToolbarItem` declares the measured
  dimming ([toolbar](gpui/components/toolbar.md#inactive-dimming)); the toolbar's »
  dims through its chevron's `inactive_color` ([Chevron](#chevron)), which an overlay
  cannot change.
- **Shared fixture.** `fixtures/protocol/inactive-style.json` creates the overlay on all
  four kinds, sets, keeps and resets it, rolls back a batch whose last op patches an
  ActivityIndicator (`kind`), and rejects null, array, string, number, boolean and
  invalid-field overlays, a null or unknown patch, and the key on control creates. Rust
  serde, QuickJS and the TypeScript schema all run it.

#### Selected-row overlay

`selected_style` applies while the node's nearest row is selected and that row's owner is
emphasized (native emphasis semantics). The nearest row is a list row
([Selection](#selection)) or a focus group's cell ([Focus groups](#focus-groups)), whichever
is nearer. A cursor in it gives the node hover interest. List and OutlineList apps style
selected-row text through `selectedStyle`; native does not flip label colours
([list selection](gpui/components/list-selection.md#selected-style)).

#### Drop-target overlay

View-only `drop_style` applies only to the resolved drop target of a file drag, over every
other overlay. Its target rules and the `drop` declaration are in
[File drops](#file-drops). Its `cursor` is not read.

### Hover, pressed and cursor

- Hovered follows CSS `:hover`. Hit regions are the border boxes of nodes and paragraphs with `press`, `context_menu`, `focusable`, `window_drag`, `drop`, an accessibility `tooltip`, a non-empty `hover_style`, or a `cursor` in `style`, `pressed_style`, `selected_style` or `inactive_style`, and of selectable paragraphs, clipped to the window and to every clipping ancestor, scroll offsets applied; hidden nodes have none. The node under the pointer is the topmost (last painted) region containing it, or, in a paragraph, the innermost span under the pointer with a `hover_style` or `cursor`. That node and all its ancestors are hovered. A node with none of these has no region and does not occlude regions below it, for hover as for press; siblings overlap through `position` and `inset`, negative margins or overflowing content, and the later one in tree order is on top.
- Hover is resolved again on pointer move, in every frame drawn while the pointer is in the window (so after a scroll moves content under it, or a commit changes layout), and cleared when the pointer leaves the window. A frame whose hover change applies a layout-affecting overlay lays out again before it is drawn but does not resolve hover a second time; the next pointer event does.
- Pressed follows CSS `:active`: a primary-button press-down without Control over a region with `press` presses the node a release there would deliver to (the innermost pressable span of a paragraph, else the paragraph or View) and all its ancestors; `pressed_style` applies to any of them that declare one. Where that node is a View, the Texts directly in it that have no `press` of their own, its labels, are pressed with it, which `:active` does not do: a button can darken its title wherever on it the press is. A held Space presses the labels of the focused node the same way, and a Text that a commit puts into the held View, takes out of it or gives a `press` follows with that commit. The press holds while the pointer leaves the node or the window and ends on any button release, or when a commit destroys, detaches or hides the target or an ancestor of it.
- Control + primary press-down is a context-menu request: it presses and focuses nothing, posts `context_menu` to the target the [`context_menu`](#identities-and-content) prop resolves, and does nothing where no node declares `context_menu`.
- `cursor` is `"default"`, `"pointer"` or `"text"`. The pointer shows the cursor the innermost hovered node declares in its effective style, else the platform arrow. A TextInput whose effective style sets no cursor declares `"text"` (the I-beam); a style cursor on it still wins. A selectable outer paragraph with no `press` on itself or an ancestor declares `"text"` the same way; a pressable span in a selectable paragraph declares `"default"` unless an ancestor declares a cursor.
- There are no hover or press-down events. JS receives nothing until a completed press, delivered on release exactly as before. All of this runs on the main thread from native state, so it continues while JS is blocked.

### Accessibility

```json
"accessibility": {
  "role": "button",
  "label": "Save",
  "hint": "Saves the document",
  "tooltip": "Save (⌘S)",
  "value": { "text": "Medium" },
  "live": "polite",
  "hidden": false,
  "state": { "disabled": false, "selected": false, "checked": "mixed",
             "expanded": true, "busy": false }
}
```

- One optional, retained prop (v12) on every kind with props (all common props
  shapes). Raw has no props. Inline Text spans store it without effect, as they do
  `focusable`.
- Exact object: every field optional; unknown keys, `null`, wrong types and arrays fail
  decode. `state` is an exact object of optional booleans, except `checked`, which is
  `true`, `false` or `"mixed"`.
- `role` is closed: `none`, `button`, `link`, `text`, `header`, `image`, `checkbox`,
  `switch`, `radio`, `radiogroup`, `tab`, `tablist`, `tabpanel`, `list`, `menu`,
  `menuitem`, `menuitemcheckbox`, `menuitemradio`, `toolbar`, `alert`, `textbox`,
  `searchbox`, `dialog`, `alertdialog`, `combobox`, `progressbar`, `grid` (`dialog` and
  `alertdialog` from v20, the two menu-item roles from v24, `combobox` from v25,
  `progressbar` from v26, `tabpanel` from v34, `searchbox` from v35, `grid` from v48).
  Unknown values (including other casings such as `Grid` and `GRID`, neighbouring names such as `gridcell` and
  `treegrid`, and a trailing space) fail decode in both languages. `combobox` is a closed
  select control that shows its chosen item as its
  `value` (AccessKit `ComboBox`, macOS `AXPopUpButton`), not an editable text field.
  It publishes its label, value and Click action when pressable; accessibility-hidden
  trigger content leaves it childless. `menuitemcheckbox` and
  `menuitemradio` publish AccessKit `MenuItemCheckBox` and `MenuItemRadio`; their checked
  value is `state.checked`, published like a checkbox's. `tabpanel` publishes AccessKit
  `TabPanel`.
  `none` is not the same as absent: it makes a node that would get an implicit role
  transparent. `textbox` names an editable text field; a TextInput publishes that
  role natively without declaring it. `searchbox` is valid only on TextInput; other
  node kinds fail decode on creation. An accessibility patch declaring it on a
  non-TextInput fails atomically with `kind`; the TS validator checks targets
  created in the same batch and otherwise defers target-kind checks to Rust. The
  package sends neither: `AccessibilityProps` excludes the role (only `TextInputProps`
  takes it), and a host element other than TextInput that declares it throws at
  render, on mount and on update, naming `SearchField`.
  It publishes AccessKit `SearchInput` (macOS AXTextField
  with subrole AXSearchField), retaining normal TextInput editing behavior.
- `grid` is a two-dimensional container of cells, such as `DateCalendar`'s month grid,
  valid on every kind that takes an `accessibility` declaration, in create props and in
  patch `set`, like `list` or `tablist`. The role adds no native navigation: arrows come
  from the node's own `focus_group` ([Focus groups](#focus-groups), a grid when it
  declares `columns`). It publishes AccessKit `Role::Grid`, which accesskit_macos 0.26.3
  maps to `AXTable`. AccessKit treats a Grid as a container with selectable children, so
  macOS advertises `AXRows`, `AXSelectedRows` and `AXSelectedChildren`. They list only
  item-like children (list items, tabs, menu items and the like), so a grid of button
  cells, as the calendar's are, publishes empty row lists; each cell is still a child with
  its own role, label and `selected` state. VoiceOver behaviour is not verified. The
  shared fixture `fixtures/protocol/accessibility-grid.json` holds the accept cases
  (create with a seven-column grid group, patch `set`, `reset`) and the reject cases,
  each in a create and in a patch; Rust serde, QuickJS and the TypeScript schema all run
  it.
- `label`, `hint`, `tooltip` and `value.text` are UTF-8 strings of at most 4096 bytes
  each (`MAX_ACCESSIBILITY_TEXT_BYTES`). Live decoding checks the length against that cap and
  the remaining batch text budget before copying. The JS package never sends a longer
  one or a lone surrogate: `accessibilityDeclaration` replaces each lone surrogate with
  U+FFFD, then cuts the text to the cap on a code point (`wire-text.ts` `spokenText`).
  It never sends a non-string either: a label, hint or tooltip that untyped app code
  passes as a number or bigint is sent as `String()` writes it (then cut like any
  text), and `0`, `NaN`, `0n` and `false` declare nothing, as an empty string does. A
  boolean, a symbol or an object without a numeric `length`, and a `value.text` that is
  not a string, throws a TypeError at render (`createInstance`, or the emitter's
  `update` before it changes any state) that names the prop, such as
  `accessibilityLabel must be a string`; a function or an array throws at the same
  place, with the engine's own TypeError, which names no prop.
- `tooltip` (v25) is the text native shows in a tooltip while the pointer rests on the
  node. It has the same decode rules, canonical form, budgets and whole-object patch as
  `label` and `hint`; a declaration with only a tooltip is not empty and is stored.
  `hidden: true` hides the node from assistive technology only and does not affect the
  tooltip. There is no top-level tooltip prop and no tooltip event. Native ownership,
  timing, placement and paint are in [tooltip](gpui/components/tooltip.md). The accessibility
  snapshot follows the accname `title` fallback: the tooltip names a node that has no
  `label`, is not Label-role (a Text keeps its visible text as the value) and has no
  content by the bounded content-only summary unlabelled headers use (a TextInput's
  value is not content); any other node gets it as the description unless a `hint` is
  declared, which wins. Without a role, a View with a tooltip → Group and an Image
  with one → Image, as with a `label`. The drawn bubble is never published (no
  Tooltip-role node) and AccessKit's own `tooltip` property is left unset.
- `accessibility.value` (text from v25, numeric range from v26) is the exact object
  `{text?:string, now?:number, min?:number, max?:number}`. Numeric keys must be all
  three or none: finite numbers with magnitude ≤ 2^53−1 and `min ≤ now ≤ max`.
  Equal bounds are valid; signed zero is normalized. Unknown keys, null, arrays,
  partial triples, wrong types and invalid numbers/order fail before application.
  Text has the same cap and budgets as labels, counted exactly once, and is restored on
  rollback. Empty text is
  absent; `{}` is absent, but an all-zero triple is a real value. The whole-object
  patch replaces all old text and numbers; a change sets only accessibility.
  `progressbar` maps to AccessKit ProgressIndicator (macOS AXProgressIndicator).
  Declared numeric values publish numeric value and min/max. A numeric
  ProgressIndicator omits the string value, since the pinned macOS adapter reads
  strings before numbers; retained text still counts toward budgets. Other roles
  preserve their string value alongside numbers. Label-role nodes, TextInput and
  Slider keep their native values, regardless of declared role.
- `accessibility.live` (v33) is optional `polite` or `assertive`; absence means off. Null, wrong types
  and unknown values fail decode. A change sets the existing `NodeChange::accessibility`
  flag. Native live regions announce `value.text`, not the label.
- Canonical form: an empty `label`, `hint`, `tooltip` or `value`, `hidden`, `disabled` or
  `busy` set to false, an empty `state` and an empty object all equal absence, and `Tree::apply`
  stores an empty declaration as none. `selected`, `checked` and `expanded` are
  tri-state: absent means not applicable, which differs from `false`. Snapshots and
  serde output omit absent fields.
- Patch the whole object with `"keep"`, `"reset"` or `{"set":DECLARATION}`. Setting an
  empty declaration equals reset. Patching it on Raw or a root is a `kind` error, like
  any patch of those.
- Labels, hints, tooltips and value texts count toward `total_text_bytes` while retained
  and toward
  `batch_text_bytes` for every declaration in a create or Set patch, even an unchanged
  one. Destroy releases them. A failed batch restores the old declaration and both
  budgets.
- A real retained change sets `NodeChange::accessibility`. It invalidates neither
  layout nor paint: the GPUI renderer does no derived-state work for an
  accessibility-only change (not even the paragraph re-read other inline-span changes
  cause); only the accessibility snapshot is rebuilt. The exceptions are `tooltip` and a
  focus group cell's `selected` state. A net change of the retained tooltip text also sets
  `NodeChange::tooltip` (always together with `accessibility`), because it decides whether
  the node takes hover, so a renderer re-derives that node's hover interest; a change of
  any other field leaves `tooltip` clear and keeps the fast path. A cell's `selected`
  state decides whether its `selected_style` overlays apply ([Focus groups](#focus-groups)).
- Native semantics (AccessKit snapshot, published only while a platform adapter is
  active): a declared `role` always wins over the implicit one. `none` publishes no
  node (its semantic descendants attach to the nearest published ancestor), except
  that a clipping View keeps a bare Group so scrolled-out content stays clipped.
  Without a role: Text → Label, TextInput → TextInput, a pressable View or Image →
  Button, a labelled Image → Image, a focusable View or Image → Group, a View with a
  declared `label` or `hint` → Group, a clipping View → Group; anything else is
  transparent. An animating ActivityIndicator → ProgressIndicator with no numeric
  value (indeterminate); a stopped indicator has no implicit role unless labelled,
  in which case it → Group. A declared role still wins, including `none`.
  `label` is the name, except on Label-role nodes where it replaces the
  visible text as the value; `hint` is the description; `disabled`, `busy`, `selected`,
  `expanded` and `checked` (`true`/`false`/`"mixed"`) are published only when declared.
  TextInput publishes its placeholder as the separate AccessKit `placeholder` property
  (macOS `AXPlaceholderValue`), never as its live value or name. A ScrollView waives
  its semantic clip while it contains the published focus, so the platform filter
  cannot drop an off-screen ancestor of that focus; focus elsewhere restores the clip.
  Buttons and checkboxes without a label are named from their descendants by the
  platform; a `switch` without a label is named natively by a bounded summary of its
  subtree text (as list rows are). Neither AccessKit nor macOS names a heading from
  its contents, so a `header` without a label is named natively by the same bounded
  summary restricted to content: nested controls (a TextInput or Slider, a declared
  `button`, `link`, `checkbox`, `switch`, `radio`, `tab`, `menuitem`,
  `menuitemcheckbox`, `menuitemradio`, `combobox` or `textbox`,
  or, without a declared role, a `press` or `focusable` node) are skipped with their
  subtrees, as they publish their own names. It is derived at most once per accepted
  batch, the same for a pinned SectionList header and a row without layout; an
  unmounted header placeholder stays unnamed. `hidden: true` removes the
  whole subtree, including a focused node inside it (focus then falls back to the
  surface).
- Lists (native only, no wire change): a list View publishes `List` and each published
  direct row `ListItem`, unless they declare a role. The list carries `size_of_set`, its
  visible row count: hidden rows do not count, while
  accessibility-hidden rows do, so that counting costs nothing per row; they are
  only not published. Each published row carries `position_in_set`, its visible rank
  plus one, so positions skip hidden rows and follow insert, remove and reorder. A list
  publishes the rows intersecting its viewport, one neighbour row on each side, and the
  row holding focus wherever it is, never its other overscan rows: the consumer filter
  drops all but the first row outside a clipping list on each side, so while a
  published row holds focus the list does not mark itself as clipping. A row without
  layout is a childless node at the box `item_extent` arithmetic gives it, named by its
  declared `label`, else (a header by its content, as above) by the text of its
  subtree in tree order (paragraphs and labelled descendants separated by one space, a labelled descendant read by its label,
  hidden and accessibility-hidden subtrees skipped, at most 512 nodes and 4096 bytes).
  It advertises ScrollIntoView, which reveals it by index arithmetic; the next frame
  publishes the new rows. When focus is inside such a row, the focused node is
  published as its only child, at the row's box, and is the consumer's focus. A row
  declared `none` or accessibility-hidden publishes nothing. On macOS VoiceOver counts the published rows
  and ignores the set fields; other platforms read them. JS List accepts optional
  `getItemAccessibility(item, index) => AccessibilityProps` for the wrapper row outside
  `renderItem` content; equal canonical results emit no patch.
- Actions (native only, no wire change): published nodes advertise Click where they
  have `press` or are a TextInput, Focus where they are focusable, ScrollIntoView
  where an ancestor scrolls (ScrollView or list), and SetValue on a TextInput that is
  `editable` and whose accessibility state does not declare `disabled`. Requests are re-validated when they
  arrive, which can be after later commits: a destroyed, detached, hidden or
  accessibility-hidden target, a target outside the active modal scope, inline text,
  or a list row the list cannot lay out (empty viewport) is a
  no-op. Click posts one ordered `press`
  for a `press` node. If that node can take focus (focusable, shown, in the active
  scope), Click first focuses it exactly as a pointer press does: one blur/focus
  pair, no focus-visible, no reveal. It focuses a `"keyboard"` node too, which a pointer
  press would not. A popover the press opens therefore returns
  focus to it. A `press` node that cannot take focus keeps focus where it is. On a
  TextInput, Click first focuses the field as keyboard focus would. Focus moves focus exactly as Tab does (blur and
  focus events, focus-visible, reveal in every scroll ancestor and by index arithmetic
  in lists). ScrollIntoView reveals by the same rule without moving focus. Blur clears
  focus when sent to the focus target or the surface host, and never takes window
  focus from the surface. Events are queued natively and reach JS through the normal
  ordered queue; no action waits on JS. ShowContextMenu posts `context_menu` on a node
  that declares it; it is not advertised on a node in
  a List row outside the realized window, which has no painted box to post at.
  SetValue with a string (macOS sets `AXValue`) on such a TextInput, focused or not,
  single-line or multiline, is one native edit that replaces the whole text, exactly
  like a paste over a full selection: line breaks are normalized as typing and paste
  normalize them (single-line: CRLF, CR, LF, U+2028 and U+2029 each become one space;
  multiline: LF), `max_length_utf16` and `MAX_TEXT_BYTES` refuse it atomically when the
  result would be over the limit (no truncation; an empty value always applies), the
  caret goes to the end, and a marked range of the input is replaced in the same edit,
  after which the platform input-method session is discarded. It posts exactly one
  `change_text` (`sync: false`, `composing: null`) when the text or selection changed,
  and nothing when it did not, and it is one undo step of its own, never merged with
  typing before or after it (mid-composition, that step also takes back the preedit).
  A read-only or `disabled` input, any other node kind, a numeric SetValue on an input,
  and a stale target are no-ops.
- Popover layers (native only, no wire change): a `navigation: "menu"` popover has the
  implicit role Menu and a `"tab"` popover Dialog, neither with the modal flag (a passive
  `"none"` popover has no implicit role and publishes as an ordinary View); declared
  roles win and the declared label is the name. Its bounds, and every descendant's, are
  the placed box paint draws (flip, snap and device-pixel translation; see [Layers](#layers)). A
  popover paint does not draw (invalid anchor, or a node anchor that has never
  painted) publishes nothing. The modal rule in [Layers](#layers) applies to the topmost blocking
  layer: while a popover is topmost the accessibility root publishes only it and the
  shown layers after it, so neither the trigger nor a dialog under the menu is
  published until it closes. A change of the topmost layer or of a popover's placed box
  invalidates the accessibility cache.
- JS (`packages/dekto`) takes React Native-shaped props on View, Text, Pressable,
  TextInput, Image and the ScrollView container (not its inner content View):
  `accessibilityRole`, `accessibilityLabel` or `aria-label`,
  `accessibilityHint`, `accessibilityState`, `accessibilityValue`,
  `accessibilityLiveRegion`, `tooltip`, `accessibilityElementsHidden` or
  `aria-hidden`. Every component that takes accessibility props takes `tooltip`. Where
  both members of an alias pair are set, the ARIA name wins; an
  `undefined` member does not count. `Pressable` defaults `accessibilityRole` to
  `"button"`. `accessibilityRole: "grid"` is in the `AccessibilityRole` union and the
  schema. The emitter sends the canonical declaration, so equal props emit no patch.
  JS never sends a role or state native would refuse to decode. A role outside the
  closed list above (`null` and inherited object keys such as `"constructor"`
  included) throws `TypeError("Unknown accessibilityRole <value>")`; a truthy
  `accessibilityState` that is not an object throws
  `accessibilityState must be an object`, and a falsy one (`false`, `0`, `""`)
  declares nothing; a `selected` or `expanded` that is not a boolean, and a `checked`
  that is neither a boolean nor `"mixed"`, throws naming the field, such as
  `accessibilityState.selected must be a boolean`. `null` in `selected`, `checked` or
  `expanded` declares nothing, as `undefined` does (React Native's reading);
  `disabled` and `busy` stay truthiness flags. Each throw is at render
  (`createInstance`), or in the emitter's `update` before it changes any state.

The JS emitter never throws while it creates a node. Every check of a host element's
own props runs in React's `createInstance` (render) or at the start of an update, before
either changes anything: the host-kind rules for `split`, `split_pane`, `outline_row`,
`table`, `table_cell` and `chevron`, ActivityIndicator's container props and
`animating`, Stepper's `press`, a layer declaration that is not an object (or a popover
whose anchor is not an object), a TextInput `value`, `default_value` or
`placeholder` that is not a string (a `value` of `null` is repaired to `""`, so the
input is controlled and empty), a TextInput `editable` that is not a boolean (`null`
included), and an `accessibilityRole` or `accessibilityState` native would not decode
(see [Accessibility](#accessibility)). The emitter gives a node its ID only as it pushes the
node's `create`, so an error boundary that recovers never makes it `destroy` an ID
native never had. A `slider` or `stepper` create declaration omits a field whose value
is `undefined`, as an update resets it.

## Style values

| Type                       | Wire examples                                              | Constraints                                                  |
| -------------------------- | ---------------------------------------------------------- | ------------------------------------------------------------ |
| Length                     | `"auto"`, `{"points":12}`, `{"percent":150}`               | Finite nonnegative numbers; magnitude at most 16777216       |
| SignedLength               | `"auto"`, `{"points":-4}`, `{"percent":-50}`               | Finite signed numbers; magnitude at most 16777216            |
| Color                      | `[255,0,0,255]`                                            | Four integer channels in 0..255, straight RGBA               |
| ColorValue                 | `[255,0,0,255]`, `[255,255,255,255,0,0,0,255]`, `"label"`  | A Color; a light and a dark one's channels; or a name        |
| Padding                    | `[1,2,3,4]`                                                | Top/right/bottom/left, finite nonnegative points             |
| Margin                     | `[-1,"auto",0,0]`                                          | Top/right/bottom/left, each finite signed points or `"auto"` |
| Inset                      | `[{"points":0},"auto","auto",{"percent":-10}]`             | Top/right/bottom/left, each a SignedLength                   |
| BorderWidth                | `1`, `[0,0,1,0]`                                           | One, or four top/right/bottom/left: finite nonnegative       |
| BorderRadius               | `6`, `[6,6,0,0]`                                           | One, or four clockwise from the top left: finite nonnegative |
| Opacity                    | `0.5`                                                      | Finite in inclusive 0..1                                     |
| Shadow                     | `{"color":[0,0,0,77],"offset_x":0,"offset_y":-3,"blur":3}` | Exactly these four; offsets in ±1024, blur in 0..=256 points |
| Other numeric style values | `12`                                                       | Finite nonnegative                                           |

- Every numeric style value has magnitude at most 16777216 (2^24), including percentages, edges and flex factors. Larger values fail construction and decode with the value and bound, before application. GPUI uses f32; this bound preserves exact whole-number conversion and leaves arithmetic headroom.
- Measurements are logical points, independent of device scale.
- A ColorValue (v69, [HUE-1](decisions/HUE-1.md)) is what `background`, `border_color`, `color` and `text_decoration_color` take, in a base style and in every overlay, and what a slider's three colours, a split's `divider_color` and a chevron's two take. Four channels are one colour, with the bytes it always had. Eight are a pair, and native draws the light or the dark one by the window's effective appearance, the one `useColorScheme` reports. A string is one of the [colour names](#colour-names), and native draws what macOS has for it in that window. It resolves a style's pair or name when it applies the style, so paint reads finished colours, and a slider's, a split's or a chevron's where it records that part, out of the same table. A change of appearance, and for a name also of the accent colour or of Increase Contrast, resolves every live node's colours again in one pass: no batch, no JS and no layout. The change snaps: it starts no transition, and a `background` or `border_color` in flight whose colour it moves stops and draws the new target, while an opacity, a margin and a colour it leaves alone run on. Any other number of channels fails decode (`ops[0].kind.view.style.background: expected four or eight tuple entries, got 5`; over eight, `array entries budget exceeded`), as does a channel that is no integer in 0..=255, with its index. A string that is no name fails with `unknown variant`, and one over 32 bytes with `string bytes budget exceeded`. The one other colour, `shadow.color`, is a Color and refuses a pair and a name. JS sends a pair for `{ light, dark }` and a name for its camelCase spelling, and refuses either, naming the prop, where a plain colour belongs: `View style.shadowColor: invalid value accent`.
- Percent units are percentage points, resolved against the containing block (flex basis uses its main axis).
- Auto min/max denotes unconstrained intrinsic/default bounds.
- JS parses color strings. Core accepts numeric channels and, in a ColorValue, a name; renderers normalize/premultiply as needed.
- Every Style field is optional; absence selects these defaults.

| Fields                                       | Type                                                                                  | Default                                   |
| -------------------------------------------- | ------------------------------------------------------------------------------------- | ----------------------------------------- |
| direction                                    | `"row"` or `"column"`                                                                 | column                                    |
| justify                                      | `"start"`, `"center"`, `"end"`, `"space_between"`, `"space_around"`, `"space_evenly"` | start                                     |
| align                                        | `"start"`, `"center"`, `"end"`, `"stretch"`                                           | stretch                                   |
| flex_wrap                                    | `"no_wrap"`, `"wrap"`                                                                 | no_wrap                                   |
| align_content                                | `justify`'s values or `"stretch"`                                                     | start (on a wrapping container)           |
| align_self                                   | `"auto"`, `"start"`, `"center"`, `"end"`, `"stretch"`                                 | auto (the parent's `align`)               |
| aspect_ratio                                 | width over height, a number in 2^-24..=2^24                                           | none                                      |
| gap                                          | nonnegative number                                                                    | 0                                         |
| row_gap, column_gap                          | nonnegative number                                                                    | `gap`                                     |
| padding                                      | Padding                                                                               | [0,0,0,0]                                 |
| margin                                       | Margin                                                                                | [0,0,0,0]                                 |
| position                                     | `"relative"`, `"absolute"`                                                            | relative                                  |
| inset                                        | Inset                                                                                 | ["auto","auto","auto","auto"]             |
| width, height                                | Length                                                                                | auto                                      |
| min_width, min_height, max_width, max_height | Length                                                                                | auto                                      |
| grow, shrink                                 | nonnegative number                                                                    | 0, 1 respectively                         |
| basis                                        | Length                                                                                | auto                                      |
| background                                   | ColorValue                                                                            | transparent [0,0,0,0]                     |
| border_width                                 | BorderWidth                                                                           | 0                                         |
| border_radius                                | BorderRadius                                                                          | 0                                         |
| border_style                                 | `"solid"`, `"dashed"`                                                                 | solid                                     |
| border_color                                 | ColorValue                                                                            | transparent [0,0,0,0]                     |
| transition_duration                          | integer milliseconds in 0..=10000                                                     | 0 (no transition)                         |
| transition_easing                            | `"linear"`, `"ease_in"`, `"ease_out"`, `"ease_in_out"`                                | ease_in_out                               |
| opacity                                      | number in 0..1                                                                        | 1                                         |
| color                                        | ColorValue                                                                            | inherited or the system label colour      |
| font_size                                    | nonnegative points                                                                    | inherited or 14                           |
| font_weight                                  | `"normal"`, `"medium"`, `"semibold"`, `"bold"` (400, 500, 600, 700)                   | inherited or normal                       |
| font_family                                  | `"system"`, `"monospace"` or a declared family's name (v67)                           | inherited or system                       |
| font_style                                   | `"normal"`, `"italic"`                                                                | inherited or normal                       |
| font_numeric_spacing                         | `"proportional"`, `"tabular"`                                                         | inherited or proportional                 |
| line_height                                  | nonnegative points                                                                    | inherited or 1.2 times resolved font_size |
| text_align                                   | `"start"`, `"center"`, `"end"`                                                        | inherited or start                        |
| text_decoration_line                         | `"none"`, `"underline"`, `"line_through"`, `"underline_line_through"`                 | inherited or none                         |
| text_decoration_color                        | ColorValue                                                                            | inherited or the run's text colour        |
| overflow                                     | `"visible"`, `"hidden"`                                                               | visible                                   |
| cursor                                       | `"default"`, `"pointer"`, `"text"`                                                    | the platform arrow                        |
| shadow                                       | Shadow                                                                                | none                                      |

- `font_style` and the decoration fields (v61) are text keys like `font_family`. `font_style` `"italic"` selects the family's italic face at the resolved weight (the system and the monospaced UI font both have one at every weight); there is no oblique. It is a layout change (`NodeChange::layout_style`): it reshapes and remeasures the paragraph or input. `text_decoration_line` draws a line under the text, through it, both, or none, each 1 logical point thick (a native constant snapped to device pixels; no wire number sizes it) and solid, at GPUI's underline position (the line's top padding plus ascent plus 0.618 of its descent) and strikethrough position. `text_decoration_color` colours both lines, times the span's nested opacity; without it each line takes its run's text colour. Ancestor opacity fades the lines as it fades the glyphs. Both are paint-only (`NodeChange::style` without `layout_style`): a change, a hover or a pressed overlay repaints the paragraph without remeasuring it. Nested Text inherits all three span by span, the line as a whole and the colour on its own, and a nested span that declares `"none"` draws no line where its parent draws one (React Native's model; CSS cannot cancel a parent's decoration). Adjacent runs that resolve to the same declared line colour are stroked as one line; a line without a colour is stroked once per run, so it changes colour where the text does. A wrapped run is stroked on each row it occupies, and a truncated line's ellipsis takes the line of the run it replaces. Only Text draws lines: TextInput applies `font_style` alone, and JS refuses the decoration keys on it (`TextInput style.textDecorationLine: unsupported on TextInput`). JS takes React Native's spellings, `fontStyle`, `textDecorationLine` (`"none"`, `"underline"`, `"line-through"`, `"underline line-through"`) and `textDecorationColor`; it validates `textDecorationStyle`, whose only accepted value is `"solid"`, and sends nothing for it, and throws `invalid value` for `"dashed"`, `"dotted"` or `"double"`. Decode rejects any other string with `unknown variant`, React Native's hyphenated spellings included, and a non-string with `expected string`. VoiceOver announces neither italic nor either line (macOS accessibility reports them only from text-range nodes, which a paragraph does not publish), as it does not announce bold: a strikethrough that means something, such as a done item, needs an `accessibilityLabel` or state that says so.
- `font_numeric_spacing` (v62) is a text key like `font_style`. `"tabular"` turns the font's OpenType `tnum` feature on, so every digit takes one advance and columns of figures line up; `"proportional"` is the font's own digits, the default. The system UI font and the monospaced one both have tabular figures (the monospaced one's digits are one width already). It is a layout change (`NodeChange::layout_style`): it reshapes and remeasures the paragraph or input, including from a hover, pressed or other overlay, and from an overlay on a measured list row's text. Nested Text inherits it span by span, and a span that declares `"proportional"` cancels an enclosing span's `"tabular"`. Text and TextInput apply it; JS refuses it on a View (`View style.fontVariant: unsupported on View`). JS takes React Native's `fontVariant`, an array: `["tabular-nums"]` sends `"tabular"`, and `["proportional-nums"]` or `[]` sends `"proportional"`, since a declared list overrides what a span inherits or what the base style under an overlay declares, while an absent key sends nothing. A repeated member is accepted. Every other member (`"small-caps"`, `"oldstyle-nums"`, `"lining-nums"`, `"stylistic-one"` and the rest), `"tabular-nums"` with `"proportional-nums"`, a non-string member and a value that is not an array throw `invalid value` (`Text style.fontVariant: invalid value small-caps`). Decode rejects any other string with `unknown variant`, React Native's member names included, and a non-string with `expected string`.
- `border_width`, `border_radius` (four values since v63) and `border_style` (v63). A bare number is the same value on every side or corner and is what JS sends when all four agree, so a style without a per-side key keeps the bytes it had before v63; native stores four values either way. A tuple of any other length, a non-array, and a negative, non-finite or out-of-range member fail decode (`ops[0].kind.view.style.border_width: expected four tuple entries, got 3`, or the member's path and its value error). Each side's width insets the content box on that side (Taffy's border, each side snapped to device pixels as a stroke on its own) and is a layout field (`NodeChange::layout_style`), in every overlay too. Radii and `border_style` are paint-only. Paint draws one border quad with the four widths, one `border_color` and the four radii, each radius clamped to half the box's shorter side on its own; the fill shares the clamped radii. A box draws a border when any side is wider than zero and the colour is not transparent. `"dashed"` strokes every side in dashes (GPUI's `BorderStyle::Dashed`). Nothing new animates: widths, radii and style change at once, while `border_color` keeps animating. Every kind that paints a decoration takes them: View, Text's box, TextInput and Image; the kinds whose look native owns keep their single-width behaviour. A text field's focus ring box paints a border when any side is wider than zero in a visible colour, so a TextInput with only a bottom line is its own ring box (see [text-input](gpui/components/text-input.md#focus-ring)). Borders are not in the accessibility tree, and frames stay border boxes. JS takes React Native's keys: `borderTopWidth`, `borderRightWidth`, `borderBottomWidth`, `borderLeftWidth` and the left-to-right aliases `borderStartWidth` (left) and `borderEndWidth` (right); `borderTopLeftRadius`, `borderTopRightRadius`, `borderBottomRightRadius`, `borderBottomLeftRadius` and the aliases `borderTopStartRadius`, `borderTopEndRadius`, `borderBottomEndRadius` and `borderBottomStartRadius`. A side or corner key wins over `borderWidth` or `borderRadius` whatever the key order or array position, as in React Native, and an alias wins over its physical key. An overlay that sets any width or radius key sends the whole field completed from `style`, as for padding: `hoverStyle: { borderBottomWidth: 2 }` over `borderWidth: 1` sends `[1,1,2,1]`. `borderStyle` takes `"solid"` or `"dashed"` and is sent whenever declared, so an overlay's `"solid"` overrides a dashed base; `"dotted"`, `"double"` and every other value throw `invalid value` (`View style.borderStyle: invalid value dotted`). Per-side colours (`borderTopColor` and the rest), the logical-logical corners (`borderStartStartRadius` and the rest), the `borderBlock` keys and `borderCurve` stay unsupported: one quad draws one colour.
- `shadow` (v64) draws one drop shadow under the box. The decoder takes exactly its four fields; a missing or unknown field, a non-object, a non-finite value or one past its bound fails decode with the field's path (`ops[0].kind.view.style.shadow.blur: 256.5 must be in 0..=256`). `color` carries React Native's `shadowOpacity` in its alpha, and a zero alpha draws nothing. JS omits the field whenever the resolved alpha is zero, so a style without a visible shadow keeps its bytes, and an overlay that declares a shadow key sends a transparent shadow to remove the base's. The shadow is the node's border box moved by the offset, with the box's per-corner radii, each clamped to the box as the fill's are, blurred by `blur`. GPUI's `div` paints `box_shadow` the same way, and `blur` is its `blur_radius` one to one, which on screen matches Core Animation's `shadowRadius` (fitted Gaussian σ 6.0 against 5.8 pt at radius 6, 12.0 against 11.8 at radius 12, at the same darkness). It is drawn before the node's fill, above everything painted before the node, so a later card's shadow falls on an earlier card. GPUI draws the blur up to three radii past the moved box, but orders and culls the shadow by the moved box alone. A shadow whose moved box misses its clip draws nothing, though its blur would reach in, and blur that leaves the moved box is ordered against later primitives only through that box ([workarounds §9](gpui/workarounds.md#9-quad-run-layers-depend-on-scene-ordering)). An ancestor's `overflow: "hidden"` or scroll axis clips descendant shadows; a node's own overflow does not clip its own. It is paint-only in every overlay (`NodeChange::style` without `layout_style`): a hover shadow repaints without a layout. It does not animate, is not hit-testable, adds nothing to the accessibility tree, and changes neither boxes nor scroll extents. Culled paint grows every clip by the largest shadow offset in the window, so a node just outside a clip whose moved shadow reaches in is still drawn; a window without shadows culls as before. A List row outside the list's layout window is not laid out, so its shadow cannot reach into the viewport. View, Text's box and Image take it; a nested Text span draws none, as it draws no background. JS takes React Native's iOS keys:
  - `shadowColor`: any colour, black by default.
  - `shadowOffset`: `{ width, height }`, both required, each finite with magnitude at most 1024; `{ width: 0, height: -3 }` by default.
  - `shadowOpacity`: 0..=1, 0 by default.
  - `shadowRadius`: 0..=256, 3 by default.

  A value outside these throws `invalid value` (`View style.shadowRadius: invalid value 300`). An overlay that sets any of them sends the shadow resolved from `[style, overlay]`, as for padding: `hoverStyle: { shadowRadius: 10 }` keeps the base's colour, offset and opacity. TextInput, ActivityIndicator, Slider and Stepper refuse all four (`TextInput style.shadowColor: unsupported on TextInput`); native still draws a shadow a TextInput's wire style declares. `elevation`, `boxShadow`, spread, inset shadows and the `textShadow` keys stay unsupported.
- Transition fields (v16) are ordinary Style fields, including in every overlay. The after-change effective style supplies the transition, so an overlay can fade in and out with different timing. JS uses `transitionDuration` and `transitionEasing`.
- Duration rejects negative, fractional, nonfinite and greater-than-10000 values; unknown easing strings fail decode. The easing names map respectively to GPUI's `linear`, `quadratic`, `ease_out_quint()` and `ease_in_out` curves (`crates/gpui/src/elements/animation.rs` at the pinned Zed revision `58e29b6`). These are **not CSS cubic-bezier curves**.
- Animatable fields are `background`, `border_color` and `opacity` (paint-only), and `margin`; all other fields change instantly. The renderer animates the paint fields natively, starting from the displayed value at the first frame that shows the change; a node not drawn in the previous frame (created, revealed, newly realized in a list window, re-attached or culled) takes the new value at once. Margin edges interpolate linearly in points with the same timing, interruption, visibility and reduce-motion rules; each frame restyles only the animating node before layout, so siblings, hit regions and accessibility bounds follow its layout. Margin changes inside measured (estimated-mode) list rows snap to avoid per-frame remeasurement; inside fixed-extent rows they animate without changing the row extent. Each edge animates on its own, and only when it is points both before and after the change: an edge that becomes `"auto"` or stops being `"auto"` changes at once, in the same frame, while the node's other point edges keep animating (so a node with a permanent `"auto"` edge still animates its other edges). An edge in flight that becomes `"auto"` and then points again changes at once rather than animating from where it was.
- Text-only fields on Views are stored without effect, and so are `overflow` on Text and `flex_wrap` on Text and TextInput.
- A style key whose value is `undefined` is the key absent, as in React Native: `{ width: wide ? 10 : undefined }` declares no width, and in a style array a later `undefined` unsets the key an earlier entry set (React Native flattens arrays key by key). This holds for every key and every style prop, overlays included. JS rejects a style key it does not map, at commit and whatever its value other than `undefined`: `View style.borderTopColor: unsupported style key`, or `unsupported on View` for a text key on a View, `unsupported on Text` for `overflow` on Text, and `unsupported on Text` or `unsupported on TextInput` for `flexWrap` on Text or TextInput, `unsupported on TextInput` for a decoration key on TextInput, and `unsupported on` TextInput, ActivityIndicator, Slider or Stepper for a shadow key on one of those. The public `ViewStyle` and `TextStyle` types declare the React Native style keys Dekto does not map (`borderTopColor`, `marginBlock`, `boxShadow` and the rest of React Native 0.79's list) as `never`, so one carried by a spread conditional, a variable or a `StyleSheet.create` entry is a type error as well.
- Three React Native spellings are JS-only and add no wire field. `display` (`"none"` or `"flex"`, on every kind) is the element's retained `hidden` prop, not a style field: `"none"` hides the element as `hidden` does, either one hiding it, and `"flex"` or no key leaves the choice to `hidden`. The last declared value of the flattened style wins, as for every key, so a later `"flex"` or `undefined` in a style array shows the element again. A change of `display` alone sends one `hidden` patch and no style patch, and a render that keeps it sends nothing. Any other value throws `View style.display: invalid value grid`. An overlay cannot hide a node: `display` with any value in `hoverStyle`, `pressedStyle`, `focusStyle`, `dropStyle`, `selectedStyle` or `inactiveStyle` throws `View hoverStyle.display: unsupported in hoverStyle`, while a base `display` beside an overlay is fine. The logical edges `marginStart`, `marginEnd`, `paddingStart`, `paddingEnd`, `start` and `end` are left-to-right aliases, since Dekto lays out left to right only (React Native's `direction` stays unsupported): Start is Left and End is Right, with the same values (`"auto"` on the two margin keys, signed points, percentages and `"auto"` on `start` and `end`). As in Yoga, a Start or End key wins over the Left or Right key of its family whatever their order, in one object, across a style array and from a base style under an overlay (a hover `marginLeft` does not move a node whose base declares `marginStart`), and both win over the Horizontal and family keys. The Block and Inline families (`marginBlock`, `paddingInlineStart`, `insetInline` and the rest) stay unsupported. `StyleSheet.hairlineWidth` is the constant 1, a macOS separator's width in points; React Native computes it from the screen's scale once at startup, but a window's scale changes as it moves between displays and a `StyleSheet.create` style is normalized once, so a scale-derived constant could not follow it.
- `position` and `inset` (v22) are layout fields on View and Text, including in overlays. A change of either sets `NodeChange::layout_style`; the renderer maps both to Taffy. JS maps `position`, `top`, `right`, `bottom`, `left`, the `start` and `end` aliases and the `inset` shorthand and sends complete four-edge tuples. `relative` keeps the box in flow and `inset` offsets it after flow layout without moving siblings; `absolute` takes it out of flow and places it by `inset` against its parent's padding box. Paint and hit order stay tree order; there is no `zIndex`. One exception, from GPUI's text painter: a paragraph's glyphs that lie outside its line boxes (a `line_height` below the font's ascent plus descent) are ordered by those boxes, so a box that overlaps only that ink, not the line box, can paint on the wrong side of it. Anything that overlaps the line box keeps tree order. A list's direct children (rows) store both without effect, like their main-axis sizes. They are not animatable: a declared transition never animates them and they change instantly like every non-animatable field (there is no per-field transition list, so there is nothing to reject). Every node that is not absolute is the containing block of its absolute children, so an absolute box is always placed against its own parent. Absolute descendants of a list row take no part in the row's measured extent. A modal layer keeps its window-filling layout whatever `position` and `inset` it declares.
- An `"auto"` margin edge (v60) takes, as CSS and Taffy do, an equal share of the positive free space its axis leaves, and never grows a box. On the main axis the free space is a line's after flexible lengths resolve, so a growing sibling on the same line takes it all first and auto margins get zero; with no positive free space (an overflowing line) they are zero and `justify` applies as without them. `marginLeft: "auto"` on the last child of a row pushes it to the end; `"auto"` on both main edges centres an item. On the cross axis an item with an `"auto"` cross margin is never stretched, whatever `align` or `align_self` say: it keeps its content cross size, and its auto cross margins take the line's remaining cross space, so both centre it. An item thicker than its line with both cross margins `"auto"` is centred and overflows both sides (Taffy at the pin; the CSS specification would put its start margin at zero instead). An absolute box with both insets of an axis set shares the free space between its auto margins of that axis (both centre it); with an `"auto"` inset its auto margins are zero. Auto margins count as zero in an item's hypothetical size and wherever native places the box itself: a list row, a table cell, and modal, popover and sheet layers. A split pane's cross-axis auto margin applies (it stops the pane stretching across the split); its main-axis margins are the split's. Auto margins are layout fields in every overlay, as point margins are. JS accepts `"auto"` on `margin`, `marginHorizontal`, `marginVertical`, the four sides, `marginStart` and `marginEnd`, resolved by the same specificity as numbers; it refuses `"auto"` on padding keys and a percentage margin with `invalid value` (`View style.marginLeft: invalid value 50%`). Decode rejects any other string with `unknown variant`.
- `flex_wrap` and `align_self` (v55) are layout fields, including in every overlay (hover, pressed, focus, drop, selected, inactive); a change of either sets `NodeChange::layout_style`, and an overlay that sets one lays out again in the frame it draws, without JS. Neither animates: a declared transition changes them at once, as it does `position`. Decode rejects any other string with `unknown variant` and `null` or a non-string with `expected string`. JS maps `flexWrap` (`"nowrap"` to `"no_wrap"`, `"wrap"`) and `alignSelf` (`"auto"`, `"flex-start"` to `"start"`, `"center"`, `"flex-end"` to `"end"`, `"stretch"`). React Native also takes `flexWrap: "wrap-reverse"` and `alignSelf: "baseline"`; Dekto has neither, and JS throws `View style.flexWrap: invalid value wrap-reverse` or `View style.alignSelf: invalid value baseline`, as it does for any other value.
- `flex_wrap: "wrap"` starts a new line wherever the next child would overflow the container's main axis. `gap` spaces the lines as it spaces the children (one `gap` sets both axes; `row_gap` and `column_gap` override one each, v57). Lines pack as `align_content` says; absent it, they pack at the container's cross start, as in React Native (Yoga's default `alignContent`, `flex-start`), and are never stretched: extra cross space stays after the last line. So in a wrapping container without `align_content` each line is as thick as its thickest child, and `align: "stretch"` stretches a child to its line, not to the container: a wrapping column with a definite width stretches each child only to the widest child of its line, not to the column's width, and a wrapping row whose children have no height of their own lays them out zero tall. A container that does not wrap keeps its single line across its whole cross size, as before v55.
- `flex_wrap` takes effect only on a View (or an Image, Slider, Stepper or ActivityIndicator, which have no flow children) that does not scroll. JS refuses it on Text and TextInput; native keeps a paragraph's and an input's one line whatever the wire says. A scroll container (`scroll` other than `"none"`) keeps one line so its content still stretches across the viewport: a ScrollView's `contentContainerStyle` reaches its content View, which wraps normally. A split owns its line of panes ([Split views](#split-views)), and a list View stores it without effect, since its rows are not laid out as its flex children ([Lists](#lists)).
- `align_self` aligns one flex item on its parent's cross axis, overriding the parent's `align` for that item; `"auto"` and an absent field both follow the parent's `align`. It moves and, with `"stretch"`, sizes only that item, along its parent's cross axis. An absolute box is the exception, aligned as CSS aligns absolute boxes (Taffy): `align_self` acts on its vertical axis whatever its parent's direction, and with both `top` and `bottom` set and an auto height, `"start"`, `"center"` and `"end"` give it its content height at that edge or the middle, where an unset field, `"auto"` or `"stretch"` fill the room between the insets. A list's rows, a table's cells and modal, popover and sheet layers store it without effect: rows stretch across the list, a cell fills its row, and a layer's geometry is native.
- `row_gap` and `column_gap` (v57) take exactly `gap`'s values, bounds and decode errors, each its own optional field. `row_gap` is the space between rows, the vertical gap; `column_gap` the space between columns, the horizontal gap. Each wins over `gap` on its own axis and falls back to it when absent, so `gap: 8, row_gap: 16` spaces items in a row 8 points apart and wrapped lines 16 apart, and a column's items 16 apart. The resolution runs natively after the overlay merge, so a hover `row_gap` over a base `gap` changes only the vertical gap, and a hover `gap` over a base `row_gap` changes only the horizontal one; JS never folds one field into another. A set zero wins like any other value. A list spaces its rows by the gap on its axis ([Lists](#lists)), and a split owns both of its gaps ([Split views](#split-views)). JS maps `rowGap` and `columnGap` as it maps `gap`, on every kind that takes `gap` (Text and TextInput included, where they space nothing but the one text leaf).
- `align_content` (v57) distributes a wrapping container's lines along its cross axis: `"start"`, `"center"`, `"end"`, `"stretch"` (each line grows by an equal share), `"space_between"`, `"space_around"` and `"space_evenly"`, with `gap` (or the specific gap) still between lines. It acts only where `flex_wrap: "wrap"` takes effect, and only when the container's cross size leaves room beyond its lines: a declared size, a minimum size, or a stretch by its parent. A container whose lines size it has no room to distribute, so every value lays it out as `"start"`. Lines that overflow the container fall back as CSS and Taffy do: `"stretch"`, `"space_between"`, `"space_around"` and `"space_evenly"` pack at the start, and `"center"` and `"end"` overflow on the start side; a single line with room around it is centred by `"space_around"` and `"space_evenly"`. Absent, a wrapping container packs its lines at the start (React Native's default) and every other container keeps Taffy's single-line default, so a style without it lays out as before v57. Wherever native keeps one line (Text, TextInput, scroll containers and so list Views, and splits) it is stored without effect, mapped exactly as if absent. A table cell and a modal layer wrap their children like any View, so their `align_content` applies. It is a layout field, including in every overlay; a change sets `NodeChange::layout_style`, an overlay that sets it lays out again in the frame it draws, without JS, and a declared transition changes it at once. Decode rejects any other string with `unknown variant` and `null` or a non-string with `expected string`. JS maps `alignContent`: `"flex-start"` to `"start"`, `"center"`, `"flex-end"` to `"end"`, `"stretch"`, `"space-between"`, `"space-around"` and `"space-evenly"` to their snake-case names, on every kind (Text and TextInput included, which cannot wrap). These are the seven values React Native's `alignContent` takes; any other, CSS's `"start"`, `"end"` and `"normal"` included, throws `View style.alignContent: invalid value normal`.
- `aspect_ratio` (v56) is width divided by height. An axis whose size is auto takes its size from the other axis through the ratio, whether that axis is declared, a percentage, stretched by the parent's `align` or grown by flex; with both sizes definite it does nothing. It measures the border box, padding and border included (CSS `aspect-ratio` under `box-sizing: border-box`). Min and max sizes clamp each axis and are carried through the ratio to the other axis, as Taffy does after CSS Working Group issue 10997: `width: 100, maxHeight: 30, aspectRatio: 1` lays out 30 by 30. It is a layout field, including in every overlay; a change sets `NodeChange::layout_style`, an overlay that sets one lays out again in the frame it draws without JS, and a declared transition changes it at once. Decode rejects zero, negative, non-finite and out-of-range values with the value and its bound, and `null` or a non-number with `expected number`. JS takes `aspectRatio` as a number in the same range and sends it unchanged; React Native's string form (`"16 / 9"`) and any other value throw `View style.aspectRatio: invalid value 16 / 9` at commit (write `16 / 9` as a number). It applies to View, Text, TextInput and Image. A modal layer, a table cell and a split pane store it without effect, since native owns their geometry, as do a fixed list's rows, whose extent is declared; a measured list's rows honour it, deriving their extent from the list's cross size (an extent above 2^24 points is refused like any other: the row keeps its estimated extent and is not drawn).
- Paint culls the children of a clipping container by binary search along its main axis only while their main-axis starts and ends never decrease in child order. A wrapping container's next line starts again at the main-axis start, so one with more than 16 children under a clip tests every child against the clip on each painted frame, scroll-only frames included: linear in its children. A grid of thousands of tiles stays cheaper as a column of single-line rows, whose rows are searched.
- Decode rejects a non-finite inset value or one with magnitude above 2^24 in either unit, a tuple without exactly four entries, `null` anywhere, an object with zero, two or unknown keys, and any `position` other than the two names. Unlike width percentages, inset percentages can grow a box: an absolute box with both opposing insets set and an auto size in that axis is as large as its containing block minus both insets, so negative percentages multiply size along an ancestor path. The renderer's percentage growth bound counts them: in each axis where both insets are set and the size is auto, the factor is `1 - (start + end) / 100`, with point insets counting as 0%, and the larger of the two axes' factors multiplies the node's growth before its ratio and percentages; past the 2^24 path bound, that axis's inset percentages become 0%.
- `overflow` (v5): `overflow: "hidden"` on a View clips the painting and hit testing of its descendants to its padding box, intersected with every clip around it, and lays the View out as Taffy `Overflow::Hidden` (automatic minimum size zero). The clip is the rectangle: GPUI content masks have no corner radii, so `border_radius` does not round it.
- Layout fields on inline Text spans are stored without effect; text styles, overlays, cursor and press interest apply.
- Text fields inherit through nested Text only.
- `font_family` (v54) names a generic family or (v67) a family the app declares: `"system"` is the platform UI font, `"monospace"` the platform's monospaced UI font (on macOS what `NSFont.monospacedSystemFont` returns, SF Mono, with its own Regular, Medium, Semibold and Bold faces), and any other accepted value is one of the session's [Startup](#startup) `fonts`, compared exactly (case-sensitively). A declared family draws the face of its folder that CSS font matching picks for the run's `font_weight` and `font_style`, with no synthetic bold or italic; a family none of whose faces loaded draws as `"system"` at the requested weight and style, so a family that failed at runtime never turns a commit into an error. Any other value, including a name the session does not declare, a different case of a declared name, a case variant of a generic name, `null` or a number, fails decode with `unknown variant` or `expected string`, and a string over `MAX_FONT_FAMILY_BYTES` (32) with the string budget's error; JS throws `Text style.fontFamily: invalid value <value>` at commit. Membership is a decode check: the serde mirror and the TypeScript schema, which have no session, check a name by the grammar of Startup's `fonts` only. Like `font_weight` it is a text key: View rejects it in JS (`unsupported on View`), Text and TextInput apply it, nested Text inherits it span by span, and every overlay (hover, pressed, focus, drop, selected, inactive) may set it. A change is a layout change (`NodeChange::layout_style`): it reshapes and remeasures the paragraph or input. Stepper's date field stores it without effect, as it does other kinds' text keys.
- An absent `color` (v51) is not black. The root of an unset colour chain (a Text whose own style and every enclosing Text leave it unset) draws in the window's system label colour, `NSColor.labelColor` resolved under the window's effective appearance with its alpha: black at 216/255 in Light and white at 216/255 in Dark. Nested Text with no colour inherits its parent span's ink, whichever it is. Opacity still multiplies the ink. A TextInput without `color` draws its value (single-line and multiline), caret and marked-text underline in the same label colour, as an editable `NSTextField` does on screen, and its placeholder in `NSColor.placeholderTextColor` (black at 0.5 in Light, white at 140/255 in Dark); a TextInput with an explicit `color` draws its placeholder in that colour at half its alpha in both appearances. Any explicit colour, `[0,0,0,255]` included, is drawn as declared in every appearance, and an explicit colour on a Text is inherited by its nested Text as before. JS sends a declared colour as its value and never elides one equal to an old default. **An app that draws its own light background in Dark mode, or its own dark background in Light mode, must set a text colour on the Text and TextInput it draws there.**
- The window itself, unless the native host sets `Options.background` (optional, unset by default), is filled, including unoccupied space, with `NSColor.windowBackgroundColor` resolved under the window's effective appearance (white in Light, `[30, 30, 30]` in Dark), so an app with no background of its own needs no text colour. A host that sets `Options.background` gets exactly that colour in every appearance, white included; text it draws there follows the rule above.
- Native caches both inks and the window fill per window, resolved with the selection colours (outside render, layout and paint), and re-resolves them when the window's appearance changes (Light, Dark, Increase Contrast), with no commit. A change re-reads every paragraph and input: their run colours change and they repaint in the same frame as the fill, with no relayout and no JS involvement. The inks and their measured values are in [appearance](gpui/components/appearance.md#default-text-inks).
- Surfaces whose component declares a ColorValue pair or name change with the window, in the same native pass, also while JS is blocked, and no batch says so ([HUE-1](decisions/HUE-1.md)). They are `Modal`'s opaque fill and `Sheet`'s panel (`window_background`; a Sheet has padding 19 inside a 1 pt border, clear in Light and `#4b4b4b` in Dark), Popover's and Menu's default panels (white in Light, `#373737` in Dark) with Menu's text, highlight and separators, the bezels and inks of SearchField and ComboBox with ComboBox's button and popup, and a Picker's face (`fill`), value, placeholder, focus border and list. A `style` that sets one plain `backgroundColor` keeps that colour in both appearances.
- The controls declare their colours the same way, so they too change natively and no batch says so. `"accent"` is every filled face of Checkbox, Switch, RadioGroup, SegmentedControl and Tabs, ProgressBar's fill and Slider's fill, and `"label"` the Picker's chevrons. No control declares a colour for its focus ring, which is the system's ([focus ring](#focus-ring)). The rest are pairs: SegmentedControl's separators black or white α25 over its track (`"fill"`) and its labels #222222 and white α216, ProgressBar's track black α15 and white α20 with an edge of black α18 and white α10, off Checkbox and RadioGroup faces and the off Switch track black or white α25, without a line, the Switch thumb white with two drop shadows, the same in every state; Table's and Toolbar's inks, faces and lines, DateCalendar's, and ComboBox's chevron #222222 and #e6e6e6. Disabled: off faces and tracks black or white α13, a checked or mixed Checkbox and a selected RadioGroup item black or white α19 with the mark in `"tertiaryLabel"`, an on Switch's track and a selected segment #1c74f4 and #227ffe at α180, the Switch's thumb white. No name stands for AppKit's dimmed accent, so those last two stay blue under another accent. An app's own colour there is drawn at 180/255 of its alpha. A held segment that is selected is `"accentPressed"`, or its tint mixed with a tenth of black or white. In a window that is not key a selected segment is black or white α33 over the track (α16 disabled) through `inactive_style`, whatever its tint, and its label has the unselected ones' colour. A checked or mixed Checkbox, an on Switch and a selected RadioGroup item are there black or white α36 (α19 disabled) the same way, whatever their colour, with the mark in `"label"` (`"tertiaryLabel"` disabled; the Switch's thumb does not change), and ProgressBar's fill is #aaaaaa in both appearances. A disabled segment fades only its label; a disabled Picker trigger draws grey 135 α21 with a transparent border, fades its value and chevron by one opacity and draws both black α230 and white α216. A focused DateCalendar's selected day is `"selection"`, and its today digit is the pair #2962d9 and #4f9ef8, which does not follow the accent. Only what is no colour still waits for JS: DateCalendar reads `useColorScheme` for the geometry of its Dark box, as does any app style that reads the hook. An app that paints a light Menu or Picker surface in Dark must set its text colours. ActivityIndicator keeps its own grey default. Checkbox, RadioGroup and DisclosureGroup labels, and DisclosureGroup's marks, sit on whatever the app draws and follow the label colour (DisclosureGroup's `markStyle` sets its marks' colour). The native Stepper and date field draw their own colours ([appearance](gpui/components/appearance.md#per-component-dark-choices)).
- Opacity multiplies down the ancestor chain.
- GPUI preserves ordinary percentages, including 300%, but bounds at 2^24 the product of the factors by which percentages, stretching absolute insets and aspect ratios multiply sizes along an ancestor path (point sizes, flex growth and a fixed list row's own factors are not counted: its declared extent and the list's cross size fix both of its sizes). A measured list row counts its own factors like any node: its ratio derives its extent, and its percentages and insets, which the list overrides, count too, conservatively. Each node multiplies the growth it passes on by every factor that can multiply a size through it, each counted as at least one, in a fixed order: the larger of its two stretching absolute inset factors, then its aspect ratio's factor (the ratio or its reciprocal, whichever is larger, since it multiplies one axis's size into the other), then its largest percentage among width, height, min/max sizes and basis. A factor is admitted only while the product stays within 2^24; past it, that axis's inset percentages become 0%, the ratio is dropped for that node and a percentage becomes 100%. So `width: "300%", aspectRatio: 0.5` passes on 3 × 2 = 6 times its parent's growth, and where a ratio and a percentage on one node each fit but not together, the ratio stays and the percentage becomes 100%. The product is conservative: it also multiplies factors that size different axes, and counts a ratio on a node that declares both sizes. Inline span layout remains ignored. This prevents observed non-finite Taffy bounds for 256 nested maximum percentages and for 256 nested extreme ratios. Point geometry and flex factors have no additional clamp.
- Min greater than max is legal; renderer flex layout applies min precedence.

### Colour names

The names a ColorValue takes (v69, [HUE-1](decisions/HUE-1.md)), each with the `NSColor` it
stands for. "Held" is that colour under 10% of black in Light and of white in Dark, the face of
a held `NSButton`, which no `NSColor` names. JS spells them in camelCase. Native reads all of
them with the window's selection colours, outside render, layout and paint, and again when the
appearance changes and when the window becomes active.

| System colour         | `NSColor`                           | For                                         |
| --------------------- | ----------------------------------- | ------------------------------------------- |
| `label`               | `labelColor`                        | Text; what text with no colour draws in     |
| `secondary_label`     | `secondaryLabelColor`               | Text of less importance, such as a subtitle |
| `tertiary_label`      | `tertiaryLabelColor`                | Text of still less importance               |
| `placeholder`         | `placeholderTextColor`              | The hint in an empty field                  |
| `link`                | `linkColor`                         | A link                                      |
| `separator`           | `separatorColor`                    | A line between two parts of one content     |
| `window_background`   | `windowBackgroundColor`             | What a window fills itself with             |
| `control_background`  | `controlBackgroundColor`            | Behind a list or a table                    |
| `text_background`     | `textBackgroundColor`               | Behind text that can be edited              |
| `fill`                | `secondarySystemFillColor`          | The translucent grey face of a push button  |
| `accent`              | `controlAccentColor`                | The accent colour chosen in System Settings |
| `accent_pressed`      | `controlAccentColor`, held          | The accent under a held mouse button        |
| `selection`           | `selectedContentBackgroundColor`    | Behind a selected row                       |
| `selected_label`      | `alternateSelectedControlTextColor` | Text on `accent` or `selection`             |
| `destructive`         | `systemRedColor`                    | What deletes something                      |
| `destructive_pressed` | `systemRedColor`, held              | The same under a held mouse button          |
| `focus_ring`          | `keyboardFocusIndicatorColor`       | The ring around what takes keys             |

`fill` needs macOS 14. On an older macOS, off macOS and where AppKit gives no finite value, a
name draws the value measured for the window's appearance
([appearance](gpui/components/appearance.md#colour-pairs-and-names)).

## Lists

`list` is a View-only optional prop. Its exact shape is
`{"axis":"vertical","item_extent":40,"overscan":120}` (fixed) or
`{"axis":"vertical","estimated_item_extent":40,"overscan":120}` (measured).
`axis` is required and is `"vertical"` or `"horizontal"`. Exactly one extent
field is required; both are finite, greater than zero and at most 2^24 points.
Both fields together, even with one explicitly undefined, fail decode. `overscan` is optional, finite, at least zero
and at most 2^24 points; absence selects the native default. Null, undefined,
missing required fields and unknown keys fail decode. Text has no `list` field.
A Rust-built Text with a list, or a non-keep list patch on Text, fails apply
with `kind`. Omitted list means ordinary View; patches use `keep`, `reset`
(removes the list) or `{"set":CONFIG}`. A patch replaces the whole config. A real
retained change sets the `list` change-set flag.

Both fixed and estimated declarations, all-children or windowed, also accept these
optional fields, each described in its own section:

| Field          | Shape                            | Section                           |
| -------------- | -------------------------------- | --------------------------------- |
| `windowed`     | exactly `true`                   | [Windowed lists](#windowed-lists) |
| `row_metadata` | array of `{index,kind,sticky?}`  | [Row metadata](#row-metadata)     |
| `reorder`      | exactly `true`                   | [Reordering](#reordering)         |
| `selection`    | `{mode,allow_empty?,highlight?}` | [Selection](#selection)           |
| `outline`      | exactly `true`                   | [Outlines](#outlines)             |
| `stick_to_end` | boolean, default false           | below                             |

`stick_to_end` (v69) is a plain boolean, so an explicit false is legal and equals
absence; null and undefined fail decode. It is the list's counterpart of the View prop of
that name, which a list ignores, and means the same for the list's own axis
([how](gpui/components/scroll-view.md#lists)).

A list View is itself the scroll container along `axis`. Combining it with
`scroll` other than `"none"` is an apply `conflict` error with payload `{id}`.
The check runs after all fields of each create or patch, so replacing one
mode with the other in one patch is legal. Separate ops cannot temporarily
violate this rule, even if a later op would fix it. Failure rolls back the
whole batch. `split` and `table` also conflict with `list` at the same position
(see [Split views](#split-views) and [Tables](#tables)), as do some `outline`
combinations (see [Outlines](#outlines)).

The native windowing contract is:

- Each direct child is one row, in child order. Rows lie back to back along
  `axis`, separated by the list's gap on that axis, inside its padding box: a
  vertical list's `row_gap`, a horizontal list's `column_gap` (v57), each falling
  back to `gap`; the other one is stored without effect. The list's own
  `flex_wrap` (v55) and `align_content` (v57) are stored without effect: rows never wrap.
- In fixed mode every row's main-axis size is exactly `item_extent`. Its own main-axis size,
  min/max, basis, grow, shrink, main-axis margins and `aspect_ratio` (v56) are ignored.
  A measured row's `aspect_ratio` derives its extent from its cross size, and counts toward the percentage growth bound of the row's subtree ([Style values](#style-values)).
- Rows stretch across the list's content box. Their cross-axis size styles
  and `align_self` are ignored; cross-axis point margins still apply, and an `"auto"`
  margin counts as zero on both axes, so the row still stretches. Layout inside a
  row is ordinary.
- A list never sizes to its rows, on either axis. Its size comes from its own
  size styles, from flex, or from a parent's cross-axis stretch. Where all of
  these leave an axis `auto`, that axis collapses to the list's padding and
  border, where a ScrollView would size to its content.
- Hidden rows take no space and no gap. Gaps occur only between visible rows.
- Offset is native and clamped as for any scroll container, and is keyed-anchored
  across commits. Before a commit changes a list's rows (insert, remove, move,
  hide, unhide), its declared extent (`item_extent` or `estimated_item_extent`)
  or its style (gap, padding), the native side
  records the anchor: the first visible row whose end lies strictly after the
  viewport's leading edge, identified by its native node identity, and the
  signed number of points from that row's start to the edge. That is the
  position the user last saw, including any wheel scroll since the last frame.
  After all of the commit's changes are applied, the list scrolls so that the
  anchor row starts at the same distance from the edge. Op order inside a batch
  is never visible, and the row index is rebuilt once per commit, not once per
  sibling op. If the anchor row was removed or hidden, the first surviving
  visible row after it in the old order keeps its old screen position; if there
  is none, the nearest surviving row before it does; if no row survives, the
  offset is zero. A React remount gives a row a new identity, which counts as
  removing the old row.
- A moved anchor row does not drag the viewport: it counts as removed, and only
  rows that did not move are fallbacks, so the content around its old position
  stays put. Rows inserted or removed around it move nothing. When rows are
  reordered, a surviving row did not move if some largest set of surviving rows
  that kept their relative order contains it. When order alone cannot tell, as
  when two adjacent rows swap places, neither moved. Rows moved past the anchor
  from elsewhere do not move it.
- At the start, stay at the start. If the offset on the list's axis is exactly
  zero when the anchor is recorded, the list is not anchored and the offset
  stays zero, so rows inserted at the top become visible, as CSS
  `overflow-anchor` behaves at the scroll origin. A wheel scroll between the
  commit and the next frame chooses the position again, by the same rule.
- Anchoring only keeps a screen position, then the offset is clamped to the new
  content. Content shorter than the viewport, or too short to hold the anchor at
  its position, scrolls only as far as it can. Reaching the end does not make the
  list follow later appends: rows appended below keep the current content in
  place. A change of `axis` or fixed/measured mode, and turning a View into a list, start at offset
  zero. A list hidden by `hidden` keeps its anchor and restores it when shown.
  A rejected batch changes neither offset nor anchor. A `list` patch that keeps
  the extent mode and value (an `overscan` or `axis` change) does not rebuild the row index.
  Hover, pressed and focus overlays that change gap or padding are not commits
  and are not anchored. A focus reveal, applied after anchoring, still moves the
  list.
- Content main-axis length is start/end padding plus the sum of visible row
  extents plus gaps. Compute in f64 without a separate content-length cap.
  The row-count and per-row extent bounds keep logical content below 2^50
  points, including gaps and padding. ScrollView content retains its Taffy
  f32 layout limit.
- Only rows intersecting the viewport extended by `overscan` points on both
  sides are laid out, shaped, painted and hit-tested. Default overscan is one
  viewport length on each side. Outside rows retain core nodes, props and
  events, and remain in Tab order. Keyboard focus scrolls them into view by
  index arithmetic, with the rule for any scroll container: a row that starts
  before the viewport or is longer than it is aligned to its start, and a row
  that ends after it is aligned to its end. The focus target's own box is then
  revealed as in any scroll container, and the window follows the resulting
  offset in the same frame. In an estimated list this holds only for a row whose
  island is ready; otherwise the reveal is pending, as described below. A focused
  row leaving the window keeps focus.

Both modes retain every React row in the core tree and realize only the
native window described above. Leaving that window is not a hide or detach:
focus and a held press survive, but release can complete a press only on a
currently hit-tested target. Nested native scroll offsets survive window eviction;
layout and shaped text are released and rebuilt on re-entry. Rows in a zero-sized
viewport remain in Tab order and may hold focus, but cannot be revealed or draw a
focus ring. Native implementation: [List](gpui/components/list.md).

### Measured rows

In measured mode (v15), `estimated_item_extent` is a provisional border-box main-axis
hint, excluding gap, for never-measured rows. Native Taffy layout uses definite
cross space and intrinsic main space, respecting the row's main size/min/max;
main margins and sibling flex grow/shrink/basis do not participate. Actual row
extents may be zero. Hidden rows contribute neither extent nor gap. Dirty and
evicted rows retain their last measured extent as a hint. An estimate edit
updates only never-measured rows; same-axis edits preserve measured hints.
Mode changes discard all measurements. Axis changes retain the index but reset
every row's hint, measured or not, to the declared estimate. An estimate edit is a
commit like any other: the keyed anchor absorbs the change of never-measured rows
above it, so rows on screen do not move. Both modes use keyed commit anchoring;
changing mode or axis resets to the new mode's clamped start.

A list that shows no row, because all that it has measured are empty, keeps no place but an
edge: its start, or the end it follows. If most of the rows that it found empty change in one
go and one gets an extent, it goes back to that edge in the same frame, and takes those that
it has not measured since to be as long as estimated. A `scroll_list` or `focus` request that
is still settling wins over the edge. If fewer change, the list stays with those. An `index`,
`offset` or `end` that such a list is told settles only once it shows rows again and those
around the place are measured, so it stands there as if its rows had never been empty, or at
its end if they do not reach that far. Wheel input over the list, though it moves nothing, a
pointer press in the list and whatever else ends a request end it sooner. A press or a wheel
elsewhere in the window does not, whether or not it moves the focus or another scroll
container: a press or a wheel ends only the requests of the lists that it lies in, or whose
row it focuses.

Estimated lists share a surface budget of 32 row-island computations per native
frame, including nested lists, re-entry after eviction and focus retries. A row
whose island is already ready and clean costs nothing. Fixed lists take no
tokens: they lay out their whole window in every frame. Each estimated
list considers at most 512 distinct candidate rows per frame and keeps at most
that many ready islands; the rest of its window stays placeholders. Focus
destinations come first, then visible anchors, viewport rows and overscan; lists share work
fairly across continuation frames. Unready rows reserve native placeholder
space and show the list background, without hit targets, press completion or
focus rings. Cached clean rows can paint. Native continuation frames stop when
eligible admitted work is complete; pathological dense windows may remain
partly placeholders. No JS callback or per-frame wire message is involved.

Measurement corrections preserve the leading keyed anchor's screen position,
subject to content clamping, using f64 prefix geometry before narrowing to
device coordinates. Content inside the anchor may reflow. During pending focus
reveal, the destination row instead holds its screen position while measurements
settle. A commit re-establishes the canonical leading anchor. A focus destination
that cannot become ready this frame remains pending and gets priority on the
next frame. New navigation supersedes it; moving wheel input or pointer press
cancels the old reveal. An unreachable destination (empty main
viewport, or zero cross extent in an estimated list) drops the reveal while
keeping focus. Native window selection uses logical visible/overscan intervals independently
of which rows have ready islands. Accessibility uses logical viewport rows
plus one neighbour on each side and the row holding focus wherever it is,
including placeholders (see [Accessibility](#accessibility)).

Invalid measured geometry keeps the prior hint and reports the native-only
`RenderDiagnostic::InvalidExtent { list, row }`, at most once per row/signature,
after layout/paint outside the surface lease. This is neither an ApplyError nor
a wire event; no measurement or offset crosses the protocol. The rejected row
leaves the window in that frame; a later frame lays it out at its retained hint,
without measuring or reporting it again under the same signature, and
continuation frames then stop. A changed signature measures and may report
again. List content uses full f64 prefix sums; subtract-before-narrowing keeps
placement precision independent of long scroll offsets. List offsets, maxima, anchors and wheel
remainders are f64 logical points; a row's viewport-relative position is
`(start - offset) * scale`, computed in f64 and only then narrowed to f32 device
pixels, so sub-point wheel steps move rows at any prefix.

### Row metadata

`row_metadata` (v23) is optional on both fixed and estimated declarations,
in mounted and windowed mode. Entries are exact `{index,kind,sticky?}` objects:
`index` is a u32 below `MAX_LIST_COUNT` (2^24), and entries must be strictly
increasing and unique. `kind` is `item`, `header` or `decoration`. Present `sticky`
must be exactly `true`; absence means false. An explicit `item` must stick;
`decoration` cannot stick; `header` may be nonsticky. Unknown keys and explicit
null/undefined are rejected. Unspecified rows are ordinary nonsticky items.
An empty array canonicalizes to absence. A list patch replaces the whole table;
leaving `row_metadata` out removes it. JS suppresses canonically unchanged tables.

A table has at most 65,536 entries. A batch may submit at most 262,144 entries,
counting repeated replacements. Live decoding checks both caps before accessing
entries or allocating their native table. Core stores compact immutable shared
entries so undo-journal config clones do not duplicate the table.

Core charges at most 262,144 entries across all live lists, including detached
lists. Replacement, table omission, list reset and subtree destruction release
previous entries; rollback restores the exact total and shared declarations.
The retained cap is checked at each create/replacement in operation order.

At batch end, core validates affected surviving lists against their final mounted
child count or windowed logical count. Config patches and row edits may appear in
either order. Child edits and `list_rows` trigger validation even without a config
patch; switching out of windowed mode uses the final mounted count. Every index
must be strictly below that count. Failure rejects the whole batch with batch-level
`list_metadata {id}`, choosing the smallest offending list ID. Existing `list_rows`
run/child mismatch validation takes precedence. Validation visits only affected
lists and uses the maximum sorted index and maintained child counts, with no
metadata or sibling scan per operation.
JS keeps this rule when a list's own update is refused in the commit that edits its
children (a value native would refuse, thrown to an error boundary). React removes the
rows before it updates the list, and the refused update carries the table that fits
them, so native still holds the old one. That commit's batch then also carries a list
patch: the config native holds, without the entries at or past the list's new count
(its attached children, or for a windowed list the logical count after the batch's
`list_rows`). It sends no patch when every entry is inside that count. React unmounts
that list in its next commit, so nothing diffs against the smaller table.
Metadata always uses full logical coordinates, independent of `list_rows.mounted`.
It is not automatically splice-remapped. The renderer uses it for sticky header
placement, painting, hit testing, focus reveal and accessibility (header role, item
ranks); see the SectionList paragraphs below and
[Sticky section headers](gpui/components/sticky.md). No op or event carries
metadata.

### JS List and SectionList

JS `List` takes readonly data, renderItem({item,index}), keyExtractor(item,index),
exactly one of itemExtent or estimatedItemExtent, optional horizontal, overscan (points), style and hidden. It emits
one list View with scroll none and one keyed host View wrapper per item. A wrapper
lays its children out along the list's axis, as React Native's horizontal cells do: in
a horizontal list every wrapper carries the one shared style `flexDirection: "row"`,
and in a vertical list wrappers carry no style and keep the default column. Inside a
row, children therefore take their own main-axis size and, unless they set
`alignSelf`, stretch across the list, on either axis (`flexGrow: 1` fills a fixed
row). Switching `horizontal` patches each mounted wrapper's style once, together with
the `list` patch, and creates no node.

The JS `List` guarantees: the config it emits is exactly one of the two wire
shapes; it throws a `TypeError` before rendering when both or neither of
`itemExtent` and `estimatedItemExtent` are present (an explicitly undefined
one counts as present), or when either value or `overscan` is outside its wire
range; `getItemAccessibility(item, index)` declares accessibility on each wrapper
row, outside `renderItem`'s content, and cannot replace the row's key (its result
is typed, not filtered: an untyped caller's extra View props reach the wrapper); a
duplicate `keyExtractor` result throws at render in development builds; production
gives each repeat a React key of its own among the mounted rows (the key, NUL and the
row index, lengthened with NUL until unused), so native's children and mounted runs
agree, for one Set insertion per rendered row; changing only
the declared extent emits one `list` patch and an unchanged render emits nothing.
It does not guarantee, and the native side does not provide: per-item estimates,
string keys on the wire (row identity is the wrapper's native node, so a remount
is a new row), measurement or scroll callbacks, follow-tail
(sticky headers exist only through `stickyHeaderIndices` and `SectionList`), a
frame-time bound for a single expensive row, or that all rows
of a window are ready in the first frame.

`List.stickyHeaderIndices` declares sorted unique sticky item indices. Development
throws at render for indices that are not sorted, unique integers inside `data`;
production keeps the ones inside `data`, sorted and unique, and sends valid indices as
given. `SectionList`
accepts immutable keyed sections and emits header boundaries, items, optional footers
and leading/trailing section separator decoration rows. Item separators share the
preceding item wrapper, so a separator follows its item along the list's axis (below
it in a vertical list, after it in a horizontal one) without an extra host node per
row. The wrapper is the row: a fixed `itemExtent` covers the item and its separator
together, and a measured list measures the wrapper, so the separator's extent is part
of its item's row on both axes. Headers default to sticky and carry the header
accessibility role, including null-rendered boundaries. Fixed `itemExtent` sizes
every logical row, including decorations; use `estimatedItemExtent` for mixed
heights. A windowed list
(SectionList or `List.stickyHeaderIndices`) also mounts, as one extra one-row run, the
row that governs the leading edge at the start of each nonempty mounted range: the
last header or sticky item at or before that start, none when it is a nonsticky
header. The pin is derived in the same commit from the final range and the
committed `row_metadata` (a binary search, no per-request scan), so section edits,
removals and stickiness changes re-derive it; it never adds a batch or wire field, and
a request whose runs equal the committed ones sends nothing. Native still decides
which mounted row draws as the sticky header. The run limit is under
[JS `List`](#js-list).

Usage: `SectionList` takes `sections` (each `{key, data}`, optionally with its own
`renderItem`, `keyExtractor` and `ItemSeparatorComponent`), `renderItem({item, index,
section})` with `index` local to the section, `keyExtractor`, and optional
`renderSectionHeader`, `renderSectionFooter`, `ItemSeparatorComponent` and
`SectionSeparatorComponent`; a header, footer or section separator row exists only when
its prop is given. Headers stick unless `stickySectionHeadersEnabled={false}`, which
keeps them as boundaries and header roles. It takes List's other props unchanged:
exactly one of `itemExtent` (every row, headers and decorations included, has that
extent) or `estimatedItemExtent` (rows are measured; the natural choice when headers
and items differ in size), `windowed`, `initialNumToRender`, `horizontal` (headers hold
the left edge), `overscan`, `style`, `hidden`, and `getItemAccessibility` receiving the
section item info. Sections are immutable: `SectionList` memoizes on the `sections`
array reference and does not observe entries replaced or changed in place, so pass a new
array to change them. The
test bench's card 17 is a windowed 200-section example.

### Scroll requests

`scroll_list` (v29) requests one native movement of a list along its axis, or (v69) of a
View that scrolls exactly one axis, without retaining state:
`{"op":"scroll_list","id":65536,"index":120,"view_position":0.5,"view_offset":-8}`,
`{"op":"scroll_list","id":65536,"offset":4400}`, or
`{"op":"scroll_list","id":65536,"end":true,"animated":true}`.
Exactly one target, `index`, `offset` or `end`, is required. Index is an integer in `0..2^24` (exclusive upper
bound). Only index accepts optional finite `view_position` in `0..=1` (default 0)
and finite signed `view_offset` with magnitude at most 2^24 (default 0).
Absolute offset is finite in `0..=2^50` (`MAX_SCROLL_OFFSET`); end must be exactly
true. `animated` (v69) is an optional boolean beside any target, default false; it is no
target itself. Negative zero equals zero. Unknown keys, null and undefined fail decode.
The list's axis, or the View's `scroll`, selects the direction; native clamps to the real
content end. Requests carry no text/image bytes and count toward the op cap.

At op time the target must exist and may receive only one request in the batch.
After row and metadata totals are checked, every requested target must still be
live and be a View with a list, or a View without one whose `scroll` is `"vertical"` or
`"horizontal"`. An `index` needs a list and must be below its final count (logical
count in windowed mode, direct child count including hidden rows otherwise).
`animated: true` needs a View without a list: a list moves at once.
Failures report `scroll_request` for the smallest failing ID at batch end.
A list config or a `scroll` may be patched later in the batch, and `list_rows` may precede
or follow the request. Destroying the target later fails, and so does leaving it with
neither a list nor exactly one scroll axis.
Accepted requests appear once in `ChangeSet::list_scrolls`, in op order; rejected
batches publish none. Core does not retain or journal them. Native carries out a View's
request in the first layout that places it, at once or as a 250 ms ease-out
([rules](gpui/components/scroll-view.md)). A requested scroll is a
native effect, so a commit whose only content is a `scroll_list` still sends a
batch. The op's place among the others is under
[Ordered operations](#ordered-operations).

A ScrollView's ref exposes `scrollTo({x?, y?, animated?})` and `scrollToEnd({animated?})`
([CTL-1](decisions/CTL-1.md)). `scrollTo` sends the offset of the axis the ScrollView scrolls
when it is called and nothing if that one is absent. It throws `TypeError` for a value that is
not finite and brings every other into `0..=2^50`. `animated` is sent only when it is true. The
request goes in the batch of the next commit, which the call brings about if nothing else
does, before that batch's `focus` ops. Of several for one ScrollView only the last is sent,
and none is for one that is gone. A ScrollView always scrolls exactly one axis, so no call
reports `scroll_request`.

List and SectionList refs expose `scrollToIndex`, `scrollToOffset` and `scrollToEnd`;
calls during render are unsupported and undetected, and `animated: true` throws
`TypeError`. SectionList also exposes `scrollToLocation({sectionIndex, itemIndex?})`:
`itemIndex` defaults to 0 and addresses data items, unlike React Native's header-counting
coordinate; empty sections target their first decoration row or throw `RangeError` if
none exists. Both lists accept `initialScrollIndex` in flattened logical rows, consumed
once at the first nonempty commit (including its creating batch); windowed lists mount
the initial reservoir at that row. Later prop changes preserve the list and do not scroll.

### Windowed lists

A list config optionally carries `"windowed": true` (v19). Absence selects the
all-children mode; explicit false, null and unknown fields fail decode. Fixed and
estimated sizing retain their exclusive shapes. Native windowed rendering is
described in [List](gpui/components/list.md).

A list has a logical row declaration while it is windowed or declares `selection`
(see [Selection](#selection)). A config change that gives a list a declaration, or
takes it away, resets the declaration to count 0, revision 0 and no mounted runs.
Adding or removing `windowed` on a list that keeps `selection` keeps its
declaration. Native resets the scroll offset and discards remembered row extents
when the `windowed` flag changes, as it does when a windowed list switches between
fixed and estimated sizing or changes axis.

`{"op":"list_rows","id":65536,"revision":1,"count":16777216,"mounted":[],"splices":[{"at":0,"remove":0,"insert":16777216}]}`
declares 2^24 logical rows, none mounted, for a View with a windowed list. Its
children, in core order, bind to the concatenated logical indices of `mounted`.
Logical count allocates no
per-row storage. Hidden mounted rows retain the ordinary list hiding rules; apps
should filter data instead of hiding unmounted logical rows.

Decode accepts an integer count in `0..=MAX_LIST_COUNT` (2^24), a safe integer
revision in `0..=2^53-1`, and 0..`MAX_LIST_RUNS` (16) exact `{start,count}` runs.
Run fields are u32 integers and run count must be positive. Optional `splices` is
1..`MAX_LIST_SPLICES` (256) exact `{at,remove,insert}` u32 objects, each with a
positive remove or insert; absence means no edits, while an empty array fails
decode. Caps are checked before allocating collection storage from declared lengths.

Each op with splices must use previous revision + 1, without exceeding the safe
integer range. Without splices it keeps the revision and logical count. Initially
N rows require revision 1 and one insert splice at 0. Splices are processed in one
pass against the running count: `at + remove` cannot exceed it; `at` must be at
least the preceding `at + insert` in final coordinates; the resulting count must
finish equal to the declared bounded count. Runs must be
ascending, nonoverlapping, and end within that count. A non-windowed selectable
list has one more run rule (see [Selection](#selection)).

Check order is target existence → View with a windowed or selectable list (`kind`) →
second `list_rows` for that list in the batch (`list_rows`) → revision → splices → runs.
After ordered ops, touched surviving lists with a declaration must have summed run lengths
equal to their direct child count, checked in O(runs) using maintained child counts.
A mismatch is batch-level `list_rows`; if multiple lists mismatch the smallest ID
is reported. All failures restore logical declarations, revisions and child counts.
`list_rows` has stable `{code:"list_rows",id:ID}` reason payload at op or batch level.
It counts as one op and carries no text bytes.

`NodeChange.list_rows` marks changed logical declarations. `ChangeSet.list_splices`
owns nonempty accepted splice arrays in op order, at most one per list per batch;
a mode reset discards that list's earlier splice arrays in the batch.
Mode resets also invalidate the declaration through `list` and `list_rows`, even
when final props are unchanged. `ChangeSet.list_resets` names the lists that were there
before the batch and whose logical declaration began, started over or ended in it:
consumers discard the old logical index and reset the offset before reading the final
declaration. A list that only starts another selection, or none, is in `retired_channels`
and not in `list_resets`: it keeps its rows, what is known of them and its place.

Native requests rows through the exact event
`{"node":65536,"kind":"list_range","revision":0,"start":0,"end":512,"focus":null,"drag":null,"priority":"continuous"}`.
All fields are required; extra fields and contradictory priorities fail decode.
Revision is a safe integer in 0..=2^53-1, `start <= end <= MAX_LIST_COUNT`
(2^24), and `end - start <= MAX_REQUEST_ROWS` (512). `focus` is null or an
integer in 0..<2^24, and may lie outside the requested range. `drag` (v33) is null
or a logical row index below 16777216; it pins a reorder source (see
[Reordering](#reordering)). Native additionally
bounds the range and pins by its current logical count. JS ignores requests whose
revision differs from its committed rows revision. Delivery is latest on `range`:
a newer pending request replaces the older one in place, while a later ordered
event seals the preceding request. The fixed-size payload costs zero variable bytes.

A windowed list View owns the latest `range` channel, a selectable list owns the
latest `selection` channel, and a windowed selectable list owns both. The event log
is keyed by (node, channel); tail key accounting allows four keys per node: these two,
`layout` and `at_end`. Destroying
the list, a reset of its logical rows declaration and a reset of its selection
(removing `selection` or changing `mode`) include the list in
`ChangeSet::retired_channels`; `Handle::retire` drops its pending events on all its
channels. Views and Texts that declared `layout_change` or `at_end_change` are included
too, when they are destroyed and when they give up their last interest and own no other
channel. The whole rule is in [host.md](host.md), under `Handle::retire`.
A selectable list that only stops or starts being windowed keeps its logical rows and its
selection, so it is not included: retiring it would also drop its pending
`selection_change`. JS ignores a pending `list_range` of a list that is no longer windowed.
JS dispatches a request to the windowed List at continuous priority, also while the
list or an ancestor is hidden (including a hidden React Activity), so a request posted
just before hiding remains usable. An identical or stale request produces no batch, so
native must not wait for a reply.

#### What native renders

Native lays out a windowed list over its logical count, not its child count:
content length, scroll range, anchoring (through the declared splices, by the
Lists rules) and seeks are logical. Only mounted rows are laid out, painted and
hit-tested, under the window and budget rules of an all-children list. Each
unmounted stretch is a placeholder: it reserves its rows' space and shows the
plain list background, with no hit target, hover, press completion or focus ring.
Fixed rows take `item_extent`. An estimated row keeps its measured extent when it
unmounts and reuses it when it mounts again, so a remount does not move content;
never-measured rows take the estimate. Remembered extents are capped natively
(4 MiB per list, 16 MiB per surface); the farthest from the viewport are forgotten
first and take the estimate again.

#### When native posts `list_range`

Native decides from final frame geometry after each drawn frame, never from layout
or paint, and posts at most one request per list per frame. A list hidden by
itself or an ancestor, or with an empty viewport or zero cross size, posts
nothing.

What a list must not lack are the rows of its layout window: those in the viewport and
`overscan` beyond it on either side. The range of a list that measures its rows also has the
rows of no extent right before and after those, up to 64 at either edge, as an unmounted one
could not get an extent; if all its rows are empty, there is nowhere to scroll to, and it
has the 512 at the edge the list keeps. Until it has been through them all, a list that shows
none of its rows asks for those that it does not know yet. If most of the empty rows that it
has mounted change in one go meanwhile, and one gets an extent, all have: the list goes
[back to the edge it keeps](#measured-rows), takes the unmounted rows too to be as long as
estimated, and asks for the rows there at once.

A request is needed when a row of the layout window is unmounted, when the mounted rows
fail to cover the viewport plus 1.5 viewports ahead in the scroll direction, or when a
mounted run reaches more than a viewport past the reservoir. For this, the rows of the last
request count as the mounted ones until JS has answered it: that is what JS will have, and
it takes away every row the request does not name.

The request names the layout window and half a viewport more on either side first, then a
reservoir ahead (max(3V, overscan + V)) and behind (max(1.5V, overscan + 0.5V)), or 2.25V
on each side before any wheel input, at most 512 rows in all; V is the viewport length.
Where 512 rows are too few for the first part, the viewport takes the place of the layout
window, with what there is room for on either side, half a viewport at most. Where they are
too few for the viewport with the rows of no extent around it, it goes without those. Where
the list still lacks a row once JS has answered, and shows none or has moved less than half
a viewport since it asked, its rows are shorter than estimated, by how much it cannot know:
the next request names at least twice as many rows as that one, up to 512, the additional
ones on the side where that one fell short. When the mounted row holding focus lies outside
that range, it is sent as `focus`. When the mounted source row of a reorder drag lies
outside it, it is sent as `drag`.

Requests are coarse. A request identical to the last one posted is never posted
again. One with the same revision, focus pin and drag pin is posted only

- after both the scroll offset and the reservoir's leading edge have moved at least one
  viewport since the last post, or
- for a row that the list must not lack and that the last request does not name: after the
  offset has moved at least half a viewport since the last post, or once JS has answered
  that.

The moves of a list that shows none of its rows count for neither: its rows make them.

So travel makes at most one request per half viewport, and one per viewport as long as it
goes one way. Rows that turn out shorter than estimated make at most one more per answer.
Once an answer brings all that the list must not lack, a list that stands still makes none.
A step to and fro makes none, and a stalled JS thread receives only the newest. A request
with a new rows revision, focus pin or drag pin skips this travel rule. Showing the list
again, a viewport change of more than half, a config patch that changes the axis, the extent or
the overscan, a reset of the selection, which drops a request that JS has not read, a
`scroll_list` and the start of a pending Tab traversal clear this history. JS answers with `list_rows` that declares the
range as a run of its own, or not at all if it has exactly those rows mounted, and native
never waits for a reply: a declined or identical request produces no batch, and native posts
again when its need changes. A request computed before a data edit names the old revision and
produces nothing; when native applies the edit's `list_rows`, the new revision
lets it post again without travel.

#### Tab at the mounted edge

When Tab or Shift+Tab would leave the mounted rows of a windowed list while a
logical row follows, focus waits: it stays on the old
target with no blur, the destination row is revealed as placeholder space, and
the next request includes it and posts at once. Tabs while waiting are consumed,
but their key events are still delivered. When an accepted batch mounts the
destination row, focus moves to its first focusable node in pre-order (in both
directions); a row with none continues the traversal from its boundary. One Tab
therefore produces, in order: `key_down` on the old target, then `blur` and
`focus` after the mounting batch, then `key_up` on the old target (key-up goes
to the key-down target, as for every key). A primary pointer press, wheel input,
any other focus change, opening a modal, hiding or destroying the list, or a
count change that removes the destination cancels the wait; pointer motion alone
does not, so hovering never abandons a keyboard traversal. At the last logical
row Tab leaves the list as usual.

A step between two mounted rows whose logical indices are not adjacent (a distant
sticky-header or focus pin beside the mounted window) waits the same way, so Tab
never skips unmounted rows inside the list. The destination is the logical row next
to the mounted row the step leaves, in the direction of travel: the row after it for
Tab, the row before it for Shift+Tab. A step within one row or into the logically
adjacent row does not wait. These rules apply only while focus is inside the list. With
nested windowed lists the innermost list with a row to wait on wins; a list that
Tab leaves at its real edge (no logical row beyond its mounted runs) defers to the
lists enclosing it, which apply the same rules to the rows holding it and the
destination (`Renderer::traversal_at_edge`).

#### Windowed-list accessibility

`size_of_set` is the logical visible count and `position_in_set` the logical
visible rank plus one. The published rows follow the [Accessibility](#accessibility)
list rules in logical rows: rows intersecting the viewport, one neighbour on each
side and the mounted row holding focus wherever it is. A mounted row without layout is
published as in any list, at its own extent. An unmounted published row is a
childless, unnamed `ListItem` marked busy, at its own extent. It advertises only
ScrollIntoView, which scrolls the list to it without moving focus; the next frame
may post a `list_range`. Focus and Click on a placeholder do nothing.

#### JS `List`

`windowed` (default false) opts a `List` into this mode; changing it remounts the
list. The list first mounts `initialNumToRender` rows from index 0 (default 10)
and then mounts exactly what native asks for: `start..end` plus the `focus` and
`drag` pins, in one commit at continuous priority. With the sticky pin (see
[JS List and SectionList](#js-list-and-sectionlist)) the range and pins form at
most four ascending, nonoverlapping runs, each row once, within `MAX_LIST_RUNS`; a
pin that another run already mounts adds no run. It ignores a request
whose revision is not the committed one, whose range or pins lie past the
committed count, or that equals the committed window. A data change that inserts,
removes or reorders rows commits new splices and a new revision, and maps the
mounted window through them. When that mapping would hold fewer rows than
`min(window length, 512, new count)` (a sort, a reload with new keys or a filter
moved or removed mounted rows), the window instead keeps that length and starts
where the native anchor restore above puts the leading edge, given any of its old
rows there and assuming fixed extents: a surviving row keeps its place, a removed one
follows the nearest survivor after its removed run (an outline: the one before,
pinned to the edge), else the one before, and with no survivor the list keeps the
offset, clamped to the new content. A window at row 0 stays there, and the start is
clamped so the window ends within the count. Pins map as before. The edit's one batch thus carries the splices
and the rows native draws next; a misprediction (estimated extents, hidden rows)
costs only native's next request. A range answer may share a commit with other app
updates; each commit still sends at most one batch.

#### Memory

The target is the live JS heap above the app's own data: at most 12 MiB for a
windowed List, whatever its item count. The dekto-js test
`windowed_lists_stay_within_the_live_heap_target_above_app_data` gates it with
the production bundle at 10k and 100k items. It posts native-shaped requests for
full 512-row windows, which the List answers: a mount, then scrolls over the first
10k rows and, at 100k items, the first 30k. At each checkpoint a test-only hook runs a full collection once JS is quiescent and
compares `malloc_size` with the same app holding the same items without a List.
It measured +3.2 MiB after the mount and at most +4.2 MiB while scrolling. The
peak heap before the cycle collector runs is higher, about +18 MiB while
scrolling 100k items, so `Limits::memory_bytes` must leave room for it.
A windowed SectionList adds an O(sections) part on top, gated at 4 MiB for 10k
sections by `windowed_section_lists_million_item_live_heap` (ignored; run it in
release). For 1M items in 10k sections it measured +1.6 MiB, about 167 bytes per
section, in both sizing modes: the sticky row metadata entry, one section
reference and one number.

#### Default

`windowed` is opt-in. Windowed mode
bounds JS memory and commit work by the viewport instead of the item count, but
rows far off-screen unmount and lose local React state such as an expanded toggle
or a half-typed reply unless the app stores it, and rows JS has not mounted yet
show as placeholders while JS is busy.

### Selection

Every list config (fixed or estimated, all-children or windowed) accepts optional
`selection` (v34):

```json
"list": {"axis":"vertical","item_extent":28,
         "selection":{"mode":"multiple","allow_empty":true,"highlight":"native"}}
```

- Exact object. `mode` is required, `"single"` or `"multiple"`. `allow_empty` is a
  boolean, default true. `highlight` is `"native"` (default) or `"none"`. Absence of
  `selection` means the list is not selectable. Null, `{}`, unknown keys, wrong types
  and unknown enums fail decode in both languages.
- A real change sets the `list` flag. Adding or removing `selection`, or changing
  `mode`, clears the live selection and resets its revision to 0. Changing only
  `allow_empty` or `highlight` keeps it.
- Header and decoration rows (`row_metadata`) are never selectable.

Native selection behaviour is described in
[List selection](gpui/components/list-selection.md).

#### Row space of a non-windowed list

A non-windowed list that declares `selection` needs a revisioned row space too, so
`list_rows` is accepted on it (see [Windowed lists](#windowed-lists) for the op).

- On a non-windowed list, `mounted` must be `[]` when count is 0 and exactly
  `[{"start":0,"count":COUNT}]` otherwise. Anything else fails with the op-level
  `list_rows` code. Revision and splice rules are unchanged.
- The batch-end rule (summed run lengths equal the direct child count) applies. A
  surviving non-windowed selectable list whose direct children changed in
  the batch (`NodeChange::children`) and that received no `list_rows` op in that batch
  fails with batch-level `list_rows {id}`. Without it, a move (same count) would shift
  indices without a splice and native and JS would disagree.
- JS keeps both rules when the list's own update is refused in the commit that edits its
  children (a value native would refuse, thrown to an error boundary): React has placed,
  removed and moved the rows before it updates the list, so that commit's batch still
  carries the `list_rows` that counts them, for the list native still holds. It is the
  refused render's rows, or, when that render also dropped `selection`, revision + 1 with
  one splice replacing every row. A refused update in a commit that edits none of the
  list's children sends no `list_rows`. The same holds for a windowed list.
- Making a non-windowed list selectable starts it at revision 0 and count 0, so the
  creating batch (or the patch batch) must also carry `list_rows` with revision 1 and
  one insert splice when it has rows. Removing `selection` from a non-windowed list
  drops its logical declaration. Neither gives the list a `range` channel;
  non-windowed lists never post range requests.

#### Selection requests

```json
{
  "op": "set_list_selection",
  "id": 65536,
  "expected_revision": 4,
  "ranges": [{ "start": 2, "count": 1 }, { "start": 10, "count": 5 }],
  "anchor": 10,
  "cursor": 14
}
```

- Exact object. `id`, `expected_revision` and `ranges` are required; `anchor` and
  `cursor` are optional (absence means none), never null, following the
  [Decode rules](#decode-rules).
- `expected_revision` is an integer in 0..=2^53−1. `ranges` holds 0..4096
  (`MAX_SELECTION_RANGES`) exact `{start, count}` u32 objects with `count > 0`, strictly
  ascending, non-overlapping and non-adjacent (canonical: `start` is greater than the
  previous `start + count`). Decode checks the length cap before allocating and the
  canonical order while reading. `anchor` and `cursor` are u32 below 2^24.
- Check order at op time: target exists (`missing`), View with a selectable list
  (`kind`), second request for that list in the batch (`list_selection`), revision ahead
  of the live revision (`list_selection`).
- At batch end, after `list_rows` checks: the list still declares `selection`, every
  range ends at or below the final logical count, `anchor` and `cursor` are below it,
  and in `single` mode there is at most one range with count 1 (`list_selection {id}`,
  smallest failing ID). Ranges may cover header and decoration rows; those rows stay
  unselected.
- Semantics follow `set_slider_value`: a stale `expected_revision` is a successful no-op
  flagged `Resync`; a current one sets the selection, advances the revision once and
  flags `Ack`; an exact echo of the live value changes nothing and replies nothing.
  Rollback restores selection, revision and flags. The request is applied in the
  batch's final row space: core applies the batch's splices to the live selection
  first, then the request. Requests apply after every other batch-end check,
  including the outline row and table shape checks. Retained selections across all
  lists (attached and
  detached) share a 262,144-range budget (2 MiB of range payload), maintained in
  O(1) per replacement and restored by rollback. A current request exceeding it
  fails atomically with `list_selection {id}`; a native replacement is refused
  with that same typed error.
- Row edits never fail because of selection fragmentation. Normally inserted rows
  stay unselected. If splitting would exceed 4,096 ranges or the remaining
  aggregate budget, extend over insertion gaps within an original selected range
  instead: those inserted rows become selected and every selected survivor stays
  selected. Reserve all surviving canonical ranges first, then bridge the
  rightmost such gaps until the result fits. Removal can only merge or eliminate
  ranges; remaps leave selection revision unchanged.
  Under the aggregate budget the JS mirror (which applies the same rule with
  the per-list cap only) may differ until the next authoritative native snapshot.
- Counts toward the op cap; carries no text bytes.
- Errors use the stable code `list_selection` with payload `{id}` at op or batch level.

#### Selection snapshots

```json
{
  "node": 65536,
  "kind": "selection_change",
  "revision": 5,
  "rows_revision": 12,
  "ranges": [{ "start": 2, "count": 1 }],
  "anchor": 2,
  "cursor": 2,
  "sync": false,
  "priority": "discrete"
}
```

- Targets the list View. All fields required. `anchor` and `cursor` are null or a u32
  below 2^24; null is allowed for them by the [Decode rules](#decode-rules). `ranges`
  has the op's bounds and canonical form. `revision` is the selection revision;
  `rows_revision` is the list's row-space revision when native computed the snapshot.
- After a successful batch, every surviving selectable list whose selection,
  anchor, cursor, selection revision or rows revision changed receives one final
  snapshot. A selection revision reset (adding `selection` or changing mode) always
  receives a snapshot, even when the selection remains empty or multiple mode
  patches return to the original empty declaration. This replaces pre-reset JS
  bookkeeping with revision 0. Controlled replies come first and carry `sync: true`;
  other batch snapshots carry `sync: false`.
- Latest delivery on the `selection` channel of the list node (see
  [Windowed lists](#windowed-lists) for channel ownership and retirement). `ranges`
  is variable payload, charged 8 bytes per range plus the 128-byte entry overhead.
- `SelectionChange::coalesce` keeps the newest payload and ANDs `sync`, as
  `ValueChange` does.

#### Row actions

```json
{
  "node": 65536,
  "kind": "row_action",
  "row": 65601,
  "index": 3,
  "priority": "discrete"
}
```

Ordered and discrete. Posted on a primary double-click on a selectable item row (the
NSTableView `doubleAction`). `row` is the wrapper node; `index` its logical index, which
JS checks against its committed index of that row, as `reorder` does. Missing or extra
fields, wrong types and contradictory priority fail decode.

Enter posts no `row_action`: the focused list gets its `key_down` like any other key, and the JS
`List` calls `onRowAction` for the cursor's row of the latest snapshot on an Enter without a
modifier that is not a repeat. (A popup's list never has the focus; its Enter is the popup's
own.)

#### Selected rows

`selected_style` applies while the node's nearest enclosing list row is
selected and that list is emphasized. Its shape, validation and place in the overlay
merge order are under [Style overlays](#style-overlays); a focus group's selected
cell can also be the nearest row (see [Focus groups](#focus-groups)).
List and OutlineList apps style selected-row text through `selectedStyle`; native
does not flip label colours.

### Reordering

Every fixed/estimated, all-children/windowed list config accepts optional
`reorder:true` (v33). Absence disables it; false, null and wrong types fail decode.
Header and decoration rows cannot be sources. Removing it cancels native drags.
Native drag behaviour is described in [Reorder](gpui/components/reorder-dnd.md).

In a windowed list, `list_range.drag` independently pins the source, beside the
range, focus and sticky pins (see [Windowed lists](#windowed-lists)).

The outcome is one ordered `reorder` event on the list View (exact shape and decode
rules under [Events](#events)). `row` is the source wrapper's node ID. `from` and
`to` are distinct logical indices below 16777216. `to` is the index after the move:
for insertion boundary b, use b when b <= from, otherwise b - 1. `input` is exactly
`pointer` or `keyboard`. Native emits no event for unchanged order and does not
move nodes; JS commits the resulting tree.

### Outlines

Every fixed or estimated list config, windowed or all-children, accepts optional
`outline` (v36), absent or exactly `true`. False, null, explicit undefined, arrays and
other types fail decode. Patches replace the entire list config.
The flag adds no per-logical-row allocation or metadata table.

Outline is valid only on vertical selectable lists. A View create or patch whose
final list config has `outline` together with a horizontal axis, no `selection`,
`reorder`, or any `row_metadata` entry (sticky item, header or decoration) fails
with op-level `conflict {id}`, at the existing `conflict` position of the create
and patch check orders. Decode still accepts these combinations. Because metadata is
the only way to mark header and decoration rows, every direct child of an outline
list is an item row. Outline mode alone does not reset selection beyond the
[Selection](#selection) rules. A real change of the flag is a list config change and is reported
through `NodeChange::list`; an equal config reports nothing.

Native outline behaviour is described in [Outline](gpui/components/outline.md).

#### Outline rows

```json
{ "outline_row": { "level": 2, "expandable": true, "expanded": false } }
```

Exact object, all fields required. `level` is an integer in 1..=4096, a one-based
logical outline depth independent of host-tree depth. `expandable` and `expanded`
are booleans; expanded true with expandable false fails decode. Null, arrays,
extra/missing fields, fractional/unsafe numbers and wrong types fail in both
Rust decoders and TypeScript. Only View creates accept the key. The whole object
supports the usual `keep`, `reset`, or `{"set":OBJECT}` patch. Non-keep patches on
non-Views, Raw or roots fail with `kind`.

Only mounted wrappers carry declarations: storage
is O(mounted rows), never O(logical count). The 65,536-entry row metadata limit
is unchanged. Missing placeholder structure is unknown, not a collapsed leaf.

At batch end, after the list row, selection, metadata and scroll request checks
and before selection requests apply, every live View carrying `outline_row` must
be a direct child of a View whose list has `outline` (hence an item row). Otherwise
the batch fails with batch-level `outline_row {id}`, naming the smallest failing ID,
and rolls back entirely. Only the final state counts: a row may be removed and
reattached, moved to another outline list, removed and reset, or removed and
destroyed in the same batch; a detached declared View, one under a plain View, a
root or a list without `outline`, or one nested below a row, fails. Removing a list's
`outline` flag, by a list set without it or a list reset, requires resetting the
declaration of, or removing, every declared child in the same batch, including
children removed after the flag went away. Rows without a declaration are allowed
in outline lists.

Validation touches only declared Views created or set in the batch, children
detached from an outline list (or from a list whose flag the batch removed), and
the children of lists whose flag the batch removed, each once. Ordinary creates,
attaches and patches, and every edit to lists without the flag, do no outline work.

A real change of a row's `outline_row` (set, replace or reset, net over the batch)
sets the shared change bit that `NodeChange::outline_row()` reads (see
[Split views](#split-views)). Equal re-declarations and
changes reverted within the batch report nothing; created rows report `created`.

#### Disclosure intents

```json
{
  "node": 65536,
  "kind": "disclosure",
  "rows_revision": 12,
  "index": 700000,
  "action": "right",
  "recursive": false,
  "input": "keyboard",
  "priority": "discrete"
}
```

Exact object, every field required. `node` is the list ID (a safe node ID),
`rows_revision` an integer in 0..=2^53−1, `index` a u32 below 2^24,
`action` exactly `right`, `left`, `expand` or `collapse`, `recursive` a boolean,
and `input` exactly `keyboard`, `pointer` or `accessibility`. Priority must be
`discrete`. No wrapper `row` field is accepted: revision plus index establishes
identity even when that row is unmounted. Native producers must additionally
validate the current logical count and active configuration/scope; JS consumers
must check the revision and range against their committed source before reading.

Delivery is ordered FIFO, discrete, never coalesced. It uses the ordered
capacity/refusal rules and zero variable payload bytes; there is no latest channel
for it. Selection snapshots posted before an intent are sealed
before it by the transport (see [Event delivery](#event-delivery)). Right expands or
enters a first child; Left collapses or goes to a parent. Explicit expand/collapse
request idempotent desired states. Recursive directional commands expand/collapse
the subtree rather than navigating.

Expansion/collapse and structural parent/child navigation **may wait for JS**.
Rust continues hover, pressed/focus styles, animation, scrolling, virtualization
and native cursor/selection without waiting; it posts owned disclosure intents
without blocking the main thread. Mounted triangles keep their committed state
until JS commits. An expansion commit changes rows revision: a second queued
intent naming the previous revision must be discarded, so rapid gestures during
JS delay can lose later intents. Do not reinterpret stale indices against the
new row space; sequence numbers alone do not restore row identity. Bounded splice
history or stable full-tree IDs would require another protocol decision.

List rows, mounted wrapper changes, outline declarations and selection adjustment
belong to the single atomic batch for their React commit. Stale intents, duplicate
explicit expansion and leaf/root no-ops emit no batch or manufactured revision.
Callback-only changes emit nothing. The pinned AccessKit macOS adapter maps no
expanded state or level, so VoiceOver announces neither.

#### OutlineList

`OutlineList` is the package component for this wire. It takes immutable nested
`items` (`{key, value, children?}`, keys globally unique and stable), `renderItem`
(`{item, key, level, expandable, expanded, selected}`), a fixed `itemExtent`, a
required `accessibilityLabel`, List's selection props keyed by item key (single by
default) and `onRowAction({item, key})`. It is windowed by default; `windowed` is
fixed at mount. Expansion is uncontrolled (`defaultExpandedKeys`, read at mount)
or controlled (`expandedKeys` with `onExpandedKeysChange(keys, {key, expanded,
recursive})`); passing both is a TypeError and the mode is fixed at mount.
Default keys are copied once at mount, so a one-shot iterable survives a retried
mount render. A controlled or default key that names a deleted or childless item
is ignored, never thrown: the item is shown collapsed, and a controlled key still
present when the item has children again expands it. Development builds warn once
per distinct ignored key per list, for at most 32 keys; production builds carry no
warning. Uncontrolled expansion forgets such keys at its next change.

The component consumes `disclosure` itself and applies it to the committed rows:
an intent whose `rows_revision` or index does not match is dropped before any item
is read. Right expands a collapsed branch and selects the first child of an
expanded one; Left collapses an expanded branch and otherwise selects the parent;
leaf Right, root Left and repeated explicit states change nothing and emit no
batch. Recursive commands expand or clear the whole subtree (recursive Left never
navigates) with one callback and one commit. A controlled list calls the callback
and changes only when the owner passes keys back; a refusal emits nothing. Passing
back the given set keeps a toggle on the recorded splice path, O(log rows + changed
rows); any other set or new `items` array rebuilds in O(items). A collapse that
removes the native cursor selects the collapsed item in the same batch (multiple
mode keeps surviving selected rows). Selection moves an intent makes are reported
through `onSelectionChange` when native acknowledges them.

There is no type-select: native has no list type-select, and searching in JS
would wait on JS and see only mounted rows. `OutlineList` has no lazy children, no
reorder, no sticky rows and no estimated row heights.

## Split views

A split view (v35) is a View declaring `split`; its children may declare
`split_pane` (see [Panes](#panes)). The wire adds the `set_split_pane` command and
the `split_change` event on the `split` latest channel. Native layout, dividers,
drags and accessibility are described in [SplitView](gpui/components/split.md).
Every split object is exact and decodes from an object only: an array in its place,
`null`, an unknown key or a nonfinite number fails decode in both languages.

```json
"split": {"direction": "row", "thickness": 1, "divider_color": [0, 0, 0, 25], "split_change": true, "drag": "last", "divider_inset": 6}
```

| `split` field         | Values                    | Default      |
| --------------------- | ------------------------- | ------------ |
| `direction`           | `"row"`, `"column"`       | `"row"`      |
| `thickness`           | finite points in `0..=64` | 1            |
| `divider_color`       | ColorValue (v69)          | see below    |
| `split_change`        | boolean                   | false        |
| `drag` (v42)          | `"adjacent"`, `"last"`    | `"adjacent"` |
| `divider_inset` (v42) | points in `0..=16777216`  | 0            |

- `direction`: a row split places panes side by side with vertical dividers.
- `thickness` is the divider thickness in points.
- `divider_color` defaults to the pair `[0,0,0,38,255,255,255,38]`, black in Light and white
  in Dark (before v69 to `[0,0,0,38]` in both). JS sends it only for a `dividerColor`.
- `split_change` subscribes to `split_change`.
- `drag` accepts only the two lowercase strings. It chooses which panes a user
  divider drag resizes (see [Dividers](#dividers)).
- `divider_inset` uses the non-negative point type and its errors (negative,
  non-finite, above 2^24, `null` and non-numbers fail). It is removed from both
  cross-axis ends of each painted divider.
- Every field is optional; `{}` is the all-default split. Serialization writes every
  field, so a retained split always reads back in full, with all six.
- View only. Text and the leaf kinds have no `split` key, so naming it there fails
  decode; a Rust-built create on another kind, or a non-keep patch on a non-View, a
  Raw or a root, fails apply with `kind`. Retained and patchable like `focus_group`:
  keep, reset, or set the whole object.
- `split` with `list`, or with a non-none `scroll`, fails with `conflict` at create
  and at the end of each patch (the same check position as list/scroll).
- A split View lays its children along `direction` on one line and overrides its own
  `style.direction`, `gap`, `row_gap`, `column_gap`, `flex_wrap` and `align_content`
  (stored without effect); its other style fields apply as usual.
  A pane's `aspect_ratio` (v56) is stored without effect: native owns its main size.

```json
"split_pane": {"min": 180, "max": 400, "priority": 260, "collapsible": true, "default_size": 240, "default_collapsed": false}
```

- `min`: points in `0..=16777216`, default 0.
- `max`: points in `0..=16777216`; absent means unbounded.
- `priority`: integer in `1..=999`, default 250. Lower values absorb container resizes
  first, and have their own sizes back last (see [Panes](#panes)).
- `collapsible`: default false. It governs user collapse only; commands ignore it.
- `default_size`: points in `0..=16777216`, optional.
- `default_collapsed`: default false.
- Serialization writes `min`, `priority`, `collapsible` and `default_collapsed`
  always, and `max` and `default_size` only when present.
- View only, with the same decode and `kind` rules as `split`.
- `max < min` decodes, then fails apply with `split_range {id}` at create and at the
  end of each patch, and rolls the batch back.
- `default_size` and `default_collapsed` initialize the pane's live state once, when
  the declaration first appears (a create, or a set over none). A set over an
  existing declaration replaces `min`, `max`, `priority` and `collapsible` and keeps
  the retained `default_size` and `default_collapsed`; a reset followed by a set
  takes the new ones.
- The declaration is inert unless the node's parent declares `split`.

`NodeChange::split()` reports a net change of either declaration on that node. An
equal set (including `{}` against `{"drag":"adjacent","divider_inset":0}`), a keep, a
set that differs only in ignored defaults, and a change undone later in the same
batch report nothing. The same bit also reports `outline_row`, `table`,
`table_cell` and `toolbar` (v58) changes: `NodeChange::split()`, `outline_row()` and
`table()` read one bit, and a consumer re-reads `split`, `split_pane`, `outline_row`,
`table`, `table_cell` and `toolbar`, which costs O(1).

### Panes

The panes of a split View are its children that are in flow, in child order: not
`hidden`, not `position: absolute` and not collapsed. Dividers sit between
consecutive panes. A collapsed pane is a pane for events but takes no space and has
no divider. A child without `split_pane`, including a non-View child, is a pane with
the defaults. A split View has at most 256 children (`MAX_SPLIT_PANES`). Core checks
the child count of every touched split at batch end, before the list row checks;
the limit is reported as
`{"code":"limit","resource":"split_panes","limit":256,"value":N}`.

**Own sizes.** A pane has a size of its own and the size it is laid out at. Its own size
comes from `default_size`, `set_split_pane`, a divider drag, or, for a pane with none of
these, the first layout with any room. The split's extent and the own sizes alone
decide the laid-out sizes: when the own sizes do not fill the split exactly, the panes
of the lowest `priority` take the difference in proportion to their own sizes, down to
`min` or up to `max`, then those of the next. So a split that was made narrower and then
as wide as before has the sizes it had, however many steps either took. A divider drag
(or accessibility adjustment) that moves something, and a command that sizes or collapses a
pane, make every other in-flow pane's laid-out size its own. Expanding a pane, hiding a
child and showing it again change no own size.

### Pane commands

```json
{"op":"set_split_pane","id":65540,"collapsed":true}
{"op":"set_split_pane","id":65540,"size":320}
{"op":"set_split_pane","id":65540,"size":320,"collapsed":false}
```

- Exact object. At least one of `size` (points in `0..=16777216`) and `collapsed`
  (boolean) is present; neither is a decode error.
- Check order: target existence (`missing`) → a View carrying `split_pane` at this op
  (`kind`) → a second request for that pane in the batch (`split_request {id}`) →
  record. A later op in the same batch may remove the declaration; the check is
  not repeated at batch end. A failing later op rolls the request back with the rest
  of the batch.
- It is a command, like `scroll_list`: there is no revision, and a JS commit whose
  only content is this op still sends a batch. Application sets the pane's live
  state, and a `size` pins the pane for the next resolution; clamping to `min`/`max`
  happens at layout. `size` is the pane's own size, also where the split has no room for it yet.

### Pane snapshots

```json
{
  "node": 65536,
  "kind": "split_change",
  "panes": [
    { "node": 65537, "size": 240, "collapsed": false },
    { "node": 65538, "size": 760, "collapsed": false }
  ],
  "active": false,
  "priority": "continuous"
}
```

- `node` is the split View. `panes` lists every pane in child order: 1 to 256 exact
  objects `{node, size, collapsed}`, with `node` a safe ID, `size` points in
  `0..=16777216` (the pane's own size within `min`/`max`, whatever it is laid out at; for
  a collapsed pane, the size it returns to) and `collapsed` a boolean.
- `active` is true while a divider drag on this split is in progress. A drag's
  release posts a final snapshot with `active: false`.
- Decoders reject a missing or extra field (in the event or a pane), an array in
  place of a pane, `null`, zero or more than 256 panes, an out-of-range size and a
  priority other than `continuous`.
- Delivery is latest, keyed by (node, `split`); priority is
  `continuous`. The transport charges 24 bytes per pane (one in-memory pane record)
  plus its per-entry overhead.
- Destroying a split View or resetting its `split` declaration retires its pending
  latest channel in the same batch, including a reset followed by a set.
- Native posts only for a subscribed split, when a pane's own size changes by more than
  0.01 pt or its collapsed state changes, or the list of panes changes, after the
  split's first resolution; the first resolution posts nothing, and neither does a
  resize of the split.

### Dividers

Under `drag: "adjacent"` a user drag of a divider trades size between the panes
either side. Under `"last"` it trades between the pane before the divider and the
split's last in-flow pane (not hidden, not absolutely positioned, not collapsed), as
`NSTableView` column resizing does. Panes between them keep their exact sizes. Each
pane of the pair clamps to its own `min`/`max`; when either reaches a limit the
divider stops, and nothing cascades into other panes. A `"last"` drag never
collapses a pane, collapsible or not; a collapsed edge pane's grip still restores
it. When the pane after the divider is the last pane, a `"last"` drag equals an
`"adjacent"` one apart from collapse. The resize cursor's one-way arrows, the
Splitter value range, and accessibility Increment, Decrement and `SetValue` follow
the same pair. `split_change`, `set_split_pane` and container resizes (holding
priority) are the same under both values.

The painted divider fill is shortened by `divider_inset` at both ends of the cross
axis (top and bottom for a row split). When twice the inset is at least the cross
extent, nothing is painted. The 7-point pointer band keeps the full cross extent.
JS `Table` declares `drag: "last"` and `divider_inset: 6` on its header split;
`SplitView` has no public prop for either.

Each visible divider is a synthetic `Splitter`, interleaved with the pane nodes.
Its numeric value is its position in points from the content-box start; numeric
minimum and maximum are the non-collapsed drag clamps of the pair a drag of that
divider resizes. Orientation is vertical
for a row split and horizontal for a column split. `Increment` and `Decrement`
move by 10 points, and `SetValue` requests an absolute position. All three clamp
to the allowed range and never collapse a pane. Dividers are not Tab stops;
collapsed edge grips are not accessibility nodes.

## Tables

A table (v39) is a composition, not a node kind. It adds two View-only declarations,
`table` and `table_cell`, and the batch-level `table {id}` apply error, but no op,
event or channel: column widths are the header split's pane sizes (an app reads and
saves the panes' own, cells are drawn at the laid-out ones), so
`split_change`, `set_split_pane` and the split accessibility apply unchanged (see
[Split views](#split-views)). Native cell geometry, stripes and accessibility, and
the JS `Table` component, are described in [Table](gpui/components/table.md).

```
View  table={alternating}                         container
├─ View  split={direction:"row", …}               header; its panes are the columns
│   └─ View  split_pane={…}                       one per column
└─ View  list={axis:"vertical", item_extent, …}   body
    └─ View                                       row
        └─ View  table_cell={column}              cell under header pane `column`
```

### Table declaration

```json
{ "table": { "alternating": true } }
```

An exact object. `alternating` is an optional boolean, default false: native
paints alternating row backgrounds under the body. `{}` is the all-default table,
and serialization writes every field (`{"alternating":false}`). Null, explicit
undefined, arrays, unknown keys and wrong types fail decode in both Rust decoders
and TypeScript. Only View creates accept the key; Text and leaf shapes have no
`table` key. A Rust-built create of another kind carrying it, or a non-keep patch
on a non-View, a Raw or a root, fails with `kind`. The whole object supports
`keep`, `reset` or `{"set":OBJECT}`, like `split`.

A View whose final props carry `table` together with `list`, a non-none `scroll`
or `split` fails with op-level `conflict {id}`, at the existing `conflict`
position after all fields of a create or patch apply. Replacing one of those with
`table` in a single patch (`{"list":"reset","table":{"set":{}}}`) is no conflict.

**Shape rule.** At batch end, after the outline row check and before selection
requests apply, every live View carrying `table`, attached or detached, must have
among its direct children:

- exactly one View carrying `split`, and that split has direction `row` (the
  _header_); and
- exactly one View carrying `list`, and that list is vertical, has a fixed
  `item_extent` and has no `outline` (the _body_).

Other children are allowed if they carry neither `split` nor `list` (overlays,
an empty-state view, Text). A second split of any direction, a column split, a
second list, or a horizontal, estimated or outline list among the children fails.
So does a table with no header or no body. Failure is batch-level `table {id}`,
naming the smallest failing ID; the whole batch rolls back. Only the final state
counts: a header may be removed and replaced, children may move between tables,
and a table may be reset and set again in one batch. A table destroyed in the
batch is not checked.

The rule visits only tables created or set with the declaration in the batch,
tables whose children changed (append, insert, remove), and the parents of nodes
whose `split` or `list` changed. Each visit reads that table's direct children
once and stops at the first child that makes the shape invalid. Edits to body
rows, cells and every node outside a table do no table work, so a commit to a
20,000-row body costs nothing beyond the affected tables.

### Cells

```json
{ "table_cell": { "column": 2 } }
```

An exact object with one required integer field, `column`, in `0..=255`
(`MAX_TABLE_COLUMN`, one below the 256-pane split limit). Fractional, negative,
larger, string and null values fail decode. View only, with the same `kind` and
patch rules as `table`.

The declaration is inert unless its View is a direct child of a body row: its
parent is a direct child of the body list of a valid table (cell → row → list →
table, three parent steps). Elsewhere (under a plain View, a list that is not a
body, nested below another cell, detached) it is stored without effect. It has no
batch-end check, so cells of a row being detached never fail a batch. `column`
names the header's in-flow pane at that ordinal: not hidden, not absolutely
positioned, collapsed panes included. A column at or beyond the in-flow pane
count, or naming a collapsed pane, lays the cell out with zero width.

### Change reporting and bounds

A real change of `table` or `table_cell` (set, replace or reset, net over the batch)
sets the shared bit read by `NodeChange::table()` (see [Split views](#split-views)).
Equal re-declarations (including `{}` against `{"alternating":false}`) and
changes reverted within the batch report nothing. Created nodes with a final
declaration report the bit, allowing flag-only discovery. A change of a table's
children reports through `children` as before.

| Bound               | Value                                     |
| ------------------- | ----------------------------------------- |
| Columns             | ≤ 256, the existing `split_panes` limit   |
| Rows                | the body list's bounds (`MAX_LIST_COUNT`) |
| `table_cell.column` | `0..=255`                                 |

Neither declaration carries text or a variable payload. Wire cost per row is the
cells JS mounts.

## Toolbars

A View may declare `toolbar` (v58), its role in a toolbar that overflows as
`NSToolbar` does: when the bar is too narrow, native layout hides whole children rather
than squeezing them, an overflow (») button lists the hidden ones, and they return when
there is room. Native decides which children fit after layout, with no commit and no
JS. Version 58 carries the declaration, the concealed set in `dekto-core`, the event
and the `double_right` [chevron](#chevron). dekto-gpui's native pass writes the set
([toolbar](gpui/components/toolbar.md#overflow)). JS's `Toolbar` declares the roles by
default: the bar, each `ToolbarItem` as an `item` (its `visibilityPriority` as
`priority`), a flexible `ToolbarSpacer` as a `space`, and a last `overflow` child, the »
button, whose `toolbar_overflow` opens a `Menu` of the listed items
([toolbar](gpui/components/toolbar.md#js-side)). `<Toolbar overflow={false}>` declares
none of them and emits what the bar emitted before version 58's roles were used.

```json
"toolbar": {"bar": {}}
"toolbar": {"item": {"priority": "low"}}
"toolbar": {"space": {}}
"toolbar": {"overflow": {}}
```

| Role       | Meaning                                                                                                                                                                         |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `bar`      | The toolbar. Native may conceal its `item` and `space` children.                                                                                                                |
| `item`     | A child that leaves the bar in its turn and has a row in the overflow menu. `priority` is `"low"`, `"standard"` (the default, which serialization omits) or `"high"`.           |
| `space`    | A spacer that leaves the bar in its turn, as a standard item does, but has no menu row: the event never lists it, and concealing only spacers keeps the overflow button hidden. |
| `overflow` | The bar's overflow button, shown only while an `item` child is concealed.                                                                                                       |

- **Decode.** The value is an object with exactly one key naming the role, whose value
  is an object; `bar`, `space` and `overflow` take no field and `item` takes only
  `priority`. Anything else fails decode, in create props and in a patch `set`: no key or
  two, an unknown role or field, `null`, a string or an array for the declaration or a
  role's body, and a priority that is not one of the three (`"normal"`, `"Low"`,
  `null`). The patch is `"keep"`, `"reset"` (no role) or `{"set": …}`.
- **Kinds.** View only. Text props have no `toolbar` key, so a Text create naming one
  fails decode; a patch that sets or resets it on any kind but View is an apply `kind`
  error, as for `chevron`. JS throws `Text cannot take part in a toolbar` before
  anything is sent.
- **Conflicts.** A `bar` View may not also declare `split`, `list`, `table`, a `layer`
  or a non-none `scroll`: each would own its children's sizes or never let them
  overflow. Either order, at create or patch, is an apply `conflict` error. The other
  roles conflict with nothing.
- **Shape, at batch end.** Every live bar that a batch created or set, whose children
  changed, or a direct child of which changed its `toolbar`, has at most
  `MAX_TOOLBAR_CHILDREN` (256) children, else `{"code":"limit","resource":"toolbar_children","limit":256,"value":257}`,
  and at most one `overflow` child, else `{"code":"toolbar","id":ID}`. The smallest
  failing bar is named. A bar may pass either bound within the batch. The check reads at
  most 257 children of each such bar, so a wide parent costs no more. The cap bounds the
  event's payload and native's pass over a bar.
- **Inert placements.** An `item`, `space` or `overflow` whose parent is not a bar is an
  ordinary View, and so is a detached one; these are not errors. A bar also conceals
  nothing, and keeps its `overflow` child concealed, while its base style is not a
  single-line row (`direction` other than `row`, or `flex_wrap: "wrap"`), while it has no
  `overflow` child or that child is hidden or absolutely positioned, or while it sits
  inside a list; a hidden or absolutely positioned `item` or `space` is never concealed.
  These follow the bar's base style, not its overlays.
- **Native concealment.** `dekto-core` keeps the concealed set beside split pane state,
  outside the tree revision, and `NodeRef::natively_concealed` answers it for every
  visibility walk: an `item` or `space` child of a bar that native concealed, and the
  bar's `overflow` child while no `item` child is concealed, from its creation on, so a
  bar that fits never shows its button. A concealed node is treated as hidden: no
  layout, paint, hit region, focus or accessibility. Layout re-derives the hidden state of a bar's `item`, `space` and `overflow`
  children whenever the bar's declaration or children change, one of them moves, or
  the native pass writes the set, so layout, paint, focus and accessibility always
  follow core. Native writes the set with
  `Tree::set_toolbar_concealed(bar, children)`, which accepts only live `item` and
  `space` children of a live bar and otherwise fails with `missing`, `kind` or
  `not_child`, changing nothing. JS can neither read nor write the set except through
  the event.
- **Focus and menus.** When a native decision conceals the focus target, or an `item`
  or `space` holding it, focus moves to the bar's `overflow` button with the same
  focus-visible state, one `blur`/`focus` pair; when a decision conceals the button while
  it is focused, focus moves to the bar's last `item` that can take focus. With no such
  destination (an unfocusable button), focus is cleared as for a collapsed split pane.
  A blocking popover that closes because its anchor, the button, concealed returns focus
  the same way when the button was its return target. A popover anchored to the button
  receives one `request_close` each time a native decision changes the bar's concealed
  set while the button stays shown, and one when the button conceals (its anchor becomes
  invalid). What a commit prunes from the set (a hidden item destroyed or re-roled) posts
  nothing; a decision that commit triggers does.
- **Pruning.** Apply unconceals a child when it is removed from its bar or destroyed,
  when its role changes (a new `item` priority keeps it), and every child of a bar that
  stops being one. A failed batch restores what it unconcealed.
- **Order.** Children leave a crowded bar low-priority items first, then standard items
  and spacers, then high items; within one priority the trailing child leaves first
  (desk-15 measured `NSToolbar` doing so). A flexible spacer keeps an 8 pt minimum
  until its turn. The order is native's rule, carried by `priority` and child order.
  While a bar conceals an `item`, native lays its `space` children out without their
  grow (basis and minimum kept), so the width the hidden children freed lies before the
  `overflow` button and the shown children keep their places; `Toolbar`'s » takes that
  width with an auto left margin (`"margin": [0, 0, 0, "auto"]`), which ends it at the bar's trailing padding, as
  desk-16 measured on `NSToolbar` ([toolbar](gpui/components/toolbar.md#overflow)).
  This never changes which children are concealed.
- **Event.** `toolbar_overflow` (v58) is an ordered, discrete event on the overflow
  button, posted in place of `press` when the button is activated while its bar
  conceals an item:

  ```json
  {"node":65541,"kind":"toolbar_overflow","items":[65538,65539],"priority":"discrete"}
  ```

  `items` lists the bar's concealed `item` children in child order, never a spacer:
  1 to `MAX_TOOLBAR_OVERFLOW_ITEMS` (255) node IDs. Decoders in both languages reject an
  empty or longer array, an entry that is not a node ID, a missing or extra field and a
  contradictory priority. `EventKind::payload_bytes` reports 8 bytes per item; like
  every ordered event it is bounded by the queue's count ([host.md](host.md)), and a
  full ordered queue refuses it with `QueueFull` like press. Every native press site posts it: a pointer release, Enter, a Space release, an
  assistive Press and an automatic focus group's move onto the button. A button with no
  concealed `item` to list (its bar ended, or it left its bar) posts `press`.
- **Changes.** A real change of `toolbar` sets the shared `NodeChange::split` bit
  ([Split views](#split-views)); native concealment is not a declaration and reports
  nothing, as pane state does.
- **Shared fixture.** `fixtures/protocol/toolbar.json` holds every role in create and in
  patch `set`, `reset` and `keep`, the conflicts, the second overflow button, the Text
  apply error, every decode reject in create and in patch `set`, and valid and rejected
  `toolbar_overflow` events. Rust serde, QuickJS and the TypeScript schema all run it.

## Layers

```json
"layer": { "modal": { "animation": "fade", "open": true } }
```

`layer` (v20) is a View-only optional prop that makes the View an overlay layer of its
window. It is retained and patchable with `"keep"`, `"reset"` (removes it) or
`{"set":LAYER}`, like `list`.

- The outer object has exactly one key naming the variant. `modal`, `popover` (v24) and
  `sheet` (v37) are the supported variants ([Modal](#modal), [Popover](#popover),
  [Sheet](#sheet)); later variants add keys without reshaping.
- `null`, an empty outer object, an unknown variant key, two variant keys and an array in
  place of the outer object fail decode in both languages. Each variant's own decode
  rules are under its heading.
- Text, TextInput, Image, ActivityIndicator, Slider and Stepper have no `layer` field,
  so decoding one there is an unknown-field error. A Rust-built non-View carrying a
  layer fails create with `kind`, and a non-keep `layer` patch on any non-View (or a
  root or Raw) fails with `kind`.
- A layer View must be a direct child of a root. Attaching it (append or insert)
  under anything else fails with `child_kind {parent, child}`. A patch that leaves a
  layer on a View attached under a non-root fails with `child_kind`, payload
  `{parent: current parent, child: id}`. A detached layer View is legal until it is
  attached. Attached nodes never change parent, so these two O(1) checks are the only
  ones. Every failure rolls back the whole batch.
- A real retained change sets `NodeChange::layer`. That includes a change of one field
  alone (`open` or `animation` of a modal, `open` of a sheet, any popover field) and a
  switch between modal, sheet and popover. Setting an equal value or resetting an absent
  layer does not.
- The events `request_close`, `show` and `dismiss` (see [Events](#events)) belong to
  layers. `show` and `dismiss` belong to modals and sheets only; popovers have no
  animation.
- Paint order: a root's ordinary children paint in child order, then its layers in
  child order, whatever their position among the root's children. Later layers are on
  top.
- A hidden layer paints nothing and occludes nothing.
- The topmost blocking layer is the last layer in paint order that is shown and is an
  open modal, an open sheet, or a valid, undismissed popover whose `navigation` is not
  `"none"`. Invalid and passive popovers never block. The same identity scopes native
  focus (see [Focus and keyboard](#focus-and-keyboard)), the cancel keys and
  accessibility.
- Before a newly committed topmost blocking layer (popover, modal or sheet) has a
  painted hit frame representing that scope, pointer-down and its matching release are
  consumed without Press, pressed state, focus change or `request_close`: inside/outside
  is not yet known. Release also revalidates the current blocking scope, so a press
  begun before opening cannot activate the content it now blocks.
- Cancel keys: a non-repeat Escape key-down with no control, alt, platform or function
  modifier posts `request_close` to the topmost blocking layer only, after the focused
  node's key-down event. A non-repeat `.` key-down with the platform modifier alone also
  cancels. Shift is allowed for either key; repeats and key-up post nothing. This also
  works with no focus. While a blocking layer is up, platform-period takes precedence
  over a JS menu shortcut; it remains available to menus otherwise.
- Window deactivation posts one `request_close` only if the topmost blocking layer is a
  popover; modals and sheets remain open. Passive popovers have their own rule under
  [Popover](#popover).
- Accessibility: while a topmost blocking layer exists, the accessibility root
  publishes only that layer and shown layers after it in paint order. Nothing below it
  is published. Closing (`open: false`) removes the layer immediately; scope changes
  invalidate the accessibility cache. AccessKit focus remains the Dekto focus target
  (the macOS adapter caveat in `docs/gpui/workarounds.md` §13 still applies). Popover
  roles and bounds are under [Accessibility](#accessibility).

### Modal

- `modal` is an exact object. `animation` is `"none"`, `"fade"` or `"slide"`, default
  `"none"`. `open` is a boolean, default `true`; `false` means the modal is closing or
  closed.
- Unknown fields inside `modal`, an array in place of `modal`, an unknown animation and
  non-boolean `open` (including `null`) fail decode in both languages.
- The JS `Modal` never sends either: a `visible` that is not a boolean throws
  `TypeError("visible must be a boolean")` at render (`Sheet` shares the check, for its
  `sheet.open`), and an `animationType` other than the three throws
  `Unknown animationType <value>`. A `null` `visible` or `animationType` takes its
  default, as `undefined` does.
- Native modal layout: a modal layer fills the window, as an absolutely positioned box
  with zero insets against the root. Its own size, min/max sizes, margin and flex-item
  fields are stored without effect; padding, direction, alignment, gap and decorations
  apply.
- The topmost modal is the last modal in paint order that is open and not hidden. It
  occludes the pointer: nothing painted below it receives hover, press or wheel input,
  even where the modal has no interactive content. Content inside it behaves normally.
  A press held when a modal opens stays held, but its release cannot complete below.
- A closing layer continues to paint and block pointer input across the window until
  its exit deadline; after that deadline it paints and occludes nothing. Focus and
  accessibility close at apply.
- Native animation uses the shared executor clock without JS or per-frame layout:
  `fade` multiplies accumulated opacity from 0 to 1 over 200 ms ease-out on enter,
  and from the displayed value to 0 over 200 ms ease-in on exit. `slide` translates
  paint and hit regions downward by window height × (1 − progress): 300 ms ease-out
  in and 250 ms ease-in out. Accessibility bounds retain their unanimated layout.
  The easing curves are the native style transition curves (see
  [Style values](#style-values)).
- Enter starts at the first frame that draws the layer. Native posts `show` when
  enter completes in a drawn frame (the first drawn frame for `none`). Interruptions
  continue from the last displayed value. Reopening cancels a pending dismissal.
- On `open: false`, native stores the exit deadline and arms one surface timer for
  the earliest closing deadline. `dismiss` is posted once at that deadline even
  if no frames are drawn. Destroying or detaching a layer cancels its deadline.
  `none` and reduce motion snap: `show` at first draw, `dismiss` right after apply.
  Mounting closed posts neither event.
- A modal layer has the implicit accessibility role Dialog and the modal flag;
  declared roles still win, including `dialog` and `alertdialog` (on macOS the pinned
  AccessKit adapter publishes both as AXWindow/AXDialog, so assistive tech cannot tell
  them apart there; checked on screen at c56e36d). Its declared label
  is its name, and its bounds are the layer's window-filling box.

### Sheet

```json
"layer": {"sheet": {"open": true}}
```

`sheet` is an exact object with only optional boolean `open`, default true; false
means closing or closed. Null, arrays, unknown fields (including `animation`) and
non-boolean `open` (including null) fail decode in both languages. The View-only and
direct-root-child rules, `kind`/`child_kind` errors and atomic rollback under
[Layers](#layers) apply unchanged. The public JS component is `Sheet`; native behaviour
is in [the sheet component doc](gpui/components/sheet.md).

The layer View is the content-sized, absolutely positioned panel. Its size, min/max
sizes, padding, direction, alignment, gap and decorations apply; its margin, insets and
flex-item fields are stored without effect. The panel caps at window − 2 × 20 pt and
clips overflow; put tall content in a ScrollView. The panel is centred in the window on
both axes from its laid-out size, rounded to device pixels, and recentred in the same
frame on resize. There is no fixed top-edge placement.

Sheets use the modal lifecycle (see [Modal](#modal)) and the native executor clock:
entry is a fade over 250 ms ease-out and closing a fade over 200 ms ease-in, with no
slide and no scale. The wash below fades with the panel. Reduce motion snaps both.
There is no animation choice on the wire and no per-frame JS. Enter starts on first
draw, `show` follows completed entry in a drawn frame, `open: false` arms the exit
deadline, and `dismiss` posts once at the deadline even without drawn frames.
Reopening cancels dismissal; destroying/detaching cancels the deadline; mounting
closed posts neither event. Accessibility bounds use the unanimated panel.

A native full-window wash (Light: #aaaaaa at alpha 0.6; Dark: grey 20 at alpha 0.6) sits
under the panel, over a page that takes its look for a window that is not key
([Inactive-window overlay](#inactive-window-overlay)). The panel's style supplies its
background, padding and radius (the measured reference is approximately 26 pt). No exterior shadow is required.
Sheets inherit modal pointer and wheel occlusion, consumption of the first press before
a scope has a painted hit frame, focus scope/initial focus/return chain, accessibility
scoping and exit-deadline painting. A sheet's initial focus on a TextInput is
focus-visible even when the sheet opened from a pointer press. A press outside the
panel is consumed without `request_close`. Window deactivation keeps sheets open.
Anchors inside closed sheets are invalid. Escape and platform-period use the cancel-key
rules under [Layers](#layers).

Sheets stack by root child order, without native queueing. A sheet has implicit
Dialog role and modal flag; declared roles, including `alertdialog`, win. Its
accessibility bounds are the placed panel. The pinned AccessKit adapter exposes
a dialog, not the native AXSheet role. Return in a sheet presses its
[default button](#default-button), if it has one.

### Popover

```json
"layer": {"popover": {"anchor": {"node": 65540}, "side": "bottom", "align": "start", "offset": 4, "match_width": false, "navigation": "tab"}}
```

`popover` is an exact object. `anchor` is required: an exact one-key object,
either `{"node":ID}` or `{"point":[x,y]}`. Node IDs decode by range only; apply
accepts dangling IDs, including self references. Points have exactly two finite
signed numbers, each of magnitude at most 2^24, in window logical points.

Optional fields (absence selects the default):

- `side`: `top`, `bottom` (default), `left`, `right`.
- `align`: `start` (default), `center`, `end`, on the side's cross axis.
- `offset`: finite nonnegative points, at most 2^24, default 0.
- `match_width`: boolean, default false. With side `top` or `bottom` and a node
  anchor, the box's minimum width is the anchor's latest painted width. It has no
  effect for `left`, `right` or a point anchor.
- `navigation`: `menu`, `tab` (default), or `none` (v44). `menu` and `tab` select the
  focus models under [Focus and keyboard](#focus-and-keyboard); `none` makes the
  popover passive (below).
- `initial_focus` (v25): `first` (default) or `checked`. With `checked`, a
  `navigation: "menu"` popover opens focused on its first focusable, shown node whose
  declared `state.checked` is `true`, after a keyboard or a pointer open, and falls back
  to the `first` rules when there is none; `first` keeps the menu's own open rules.
  With `navigation: "tab"` or `"none"` it decodes and is stored without effect, so the
  decoder has no cross-field rule. Native applies it when the menu becomes the topmost
  blocking layer: the first such node in pre-order inside the layer (hidden and
  unfocusable items are skipped; `mixed` is not `true`) takes focus, with focus-visible
  after a keyboard open and without it after a pointer open, and is revealed in its
  scroll ancestors as Tab reveals; Up/Down then move from it.

Null anywhere, missing anchor, empty/multiple/unknown anchor keys, malformed point
tuples, nonfinite or out-of-range coordinates/offset, negative offset, unknown enum
strings (including `navigation` and `initial_focus`), non-boolean match_width, and
unknown keys all fail decode. The View-only and direct-root-child rules and atomic
rollback under [Layers](#layers) apply to popovers too.

Native places the content-sized box against its anchor, flipping and snapping inside
the window. Missing, detached, foreign-root, root, hidden, self/subtree anchors and
anchors inside a closed (`open: false`) modal or sheet are invalid. Anchors inside the
same or a later popover layer are invalid too; anchors inside an earlier invalid
popover are invalid. A later popover may anchor inside an earlier valid one. Native
checks at most 256 ancestor steps per popover per relevant batch. Invalid anchors paint
and block nothing and request close once per new/valid-to-invalid transition.

Only the topmost blocking popover blocks pointer and wheel input across the window,
including when its valid anchor has never painted and no box can yet be placed.
Any button press-down outside its placed box posts one `request_close` and is
consumed before composition, focus or pressed-state handling; release activates
nothing below, including the trigger. Pressing padding does nothing. Outside hover
clears background hover and uses the arrow cursor; outside wheel reaches no
underlying ScrollView or List. JS owns closing: a popover remains blocking until
removed or made invalid/hidden, and each later outside press, Escape or window
deactivation may request close again.

A passive popover (`navigation: "none"`) never blocks or scopes focus, and Tab skips
its subtree; `initial_focus` is stored without effect, as on `"tab"`. Presses inside
preserve focus and focus-visible, while an outside button press (excluding the anchor
subtree) dismisses it and posts one `request_close` without consuming the press. Window
deactivation also dismisses it and posts one `request_close`. Dismissal suppresses
paint, hits and accessibility across commits until removal from the root; reopening
requires a new node.

#### JS `Menu` and `onContextMenu`

`Menu` (`visible`, default false; `anchor`; `placement`, default `"bottom-start"`;
`offset`; `matchAnchorWidth`; `onRequestClose`; `accessibilityLabel`; `style`) mounts
one popover layer View through the root portal Modal uses, only while visible, with
`navigation: "menu"` and `focusable: true`; it always sends `side`, `align`, `offset`,
`match_width` and `navigation`. Opening is one batch (the layer's creates and its
root append) and closing is one batch (remove and destroy). An element `anchor` is
rendered inside one plain anchor View, an extra flex item of its parent, and the
layer's `anchor` is `{"node":ID}` of that View: the emitter resolves an internal
token at flush, so the ID is right whichever host instance was created first, and a
destroyed anchor keeps naming its old ID (native treats it as lost). A `{x, y}`
anchor sends `{"point":[x,y]}`. `placement` is `"<side>"` (centre aligned) or
`"<side>-<align>"`; an invalid placement, a negative, non-finite or oversize
`offset`, and a non-finite or out-of-range point throw `TypeError` during render,
before any batch. `Menu.Item` (`title` or `children`, `onPress`, `disabled`,
`checked`, `role="menuitemradio"`, `accessibilityLabel`, `style`, `titleStyle`) is a
focusable pressable with role `menuitem`, `menuitemcheckbox` when `checked` is set, or
`menuitemradio`, whose highlight is its `focus_style`; pressing an enabled item calls
its `onPress`, then the menu's `onRequestClose`. A disabled item declares `disabled`
and has neither `press` nor `focusable`. `Menu.Separator` is a non-focusable View with
role `none`. `onContextMenu` on View, Text (spans included) and Pressable sets
`context_menu: true`; removing it sends `"reset"`. A `context_menu` event calls it with
`{ nativeEvent: { pageX: x, pageY: y } }`; render a `Menu` at that point for a context
menu. Any other host kind given `onContextMenu` throws `TypeError` in JS.

#### JS `Picker`

`Picker` is controlled by `selectedValue` (string or finite number); its
`Picker.Item` children declare `label`, unique `value` and optional `enabled`.
Choosing a different enabled item calls `onValueChange(value, index)`; choosing the
checked item only closes. `enabled={false}` removes trigger press, key handling and
focus and declares disabled. `placeholder` is shown in grey when no item matches.
`style` lands on the trigger Pressable itself (also the anchor, with no wrapper);
`itemStyle` styles value and item text. Press, Enter/Space activation and Up/Down
open a bottom-start Menu with a ScrollView of radio items and `matchAnchorWidth`.
While closed and focused, printable key-downs without Control/Alt/platform/function
select the next enabled label matching a case-insensitive prefix, wrapping from the
current selection (or starting at the first item for a placeholder), without opening.
Shift and repeats participate. Keys at most 1 s apart on the host's monotonic
`performance.now()` extend the prefix; a longer gap restarts it. Repeated single
characters cycle; longer prefixes keep the current enabled item if it still matches.
No match or a match of the current selection calls no callback. Space extends a
non-empty, unexpired prefix, otherwise opens as above. Blur or opening clears the
closed prefix. Other closed-trigger keys do nothing. Native Menu handles open-menu
navigation, dismissal and focus restoration; opening always sets true, never toggles.
`accessibilityLabel` (or `aria-label`, which wins) names both the trigger and the
menu. The trigger declares role `combobox`, that plain label, `accessibilityHint`,
disabled and `expanded` (true while open) state, and `value: {text}` holding the
selected item's label, else `placeholder`, else no value. The value text is cut to
4096 UTF-8 bytes on a code-point boundary, as every declared accessibility text is, so a long label never fails a batch; the
visible text is not cut. The trigger's label and chevron are hidden from assistive
technology, so the combobox has no semantic children. The menu's popover carries
`initial_focus: "checked"` (the public `Menu` sends no `initial_focus`), so native
opens it on the selected item. Invalid labels, values, duplicate values, stray
children and Item outside Picker throw TypeError.

## Focus and keyboard

`focusable` (v7; `true`, `false` or, since v69, `"keyboard"`; default false) and
`focus_style` (v7; partial Style, default empty) are retained on View and Text. Both are
patchable and resettable; empty focus overlays equal none. Any other value of `focusable`
fails decode. `"keyboard"` ([HUE-1](decisions/HUE-1.md)) makes a node focusable to
everything but a pointer: Tab, group arrows, focus requests and assistive technology
treat it as `true`, and only the Pointer rule below differs. It means the same on every
kind that has `focusable`; the TypeScript props offer it on View, Text and Pressable. A real change sets `NodeChange::focusable` or
`NodeChange::focus_style`; equal values set neither. Inline Text stores `focusable`
without effect. JS completes focus overlay padding, margin and flex from `style`, just
as for hover. `focus_style` applies to the focus target of an active window while it is
focus-visible, or while it is a focused text field (see the Focus-visible rule below); its
place among the other overlays is under [Style overlays](#style-overlays). Pressable is
focusable by default, with an explicit false opt-out. TextInput, Slider and
Stepper default to true (see their sections); the React emitter applies the same default
on create and update, so removing the prop restores it.

Native focus and keyboard behavior follows these rules.

- **Focus target:** at most one focused node per window: a live, attached,
  non-hidden node with `focusable` that is a View, a non-inline Text or a leaf kind
  (TextInput, Slider and Stepper among them; a disabled Stepper is never a target).
- **Pointer:** primary press-down without Control focuses the innermost focusable node
  containing the hit target, including its nearest focusable ancestor. If that node is
  `"keyboard"` there is no destination: the search ends there, so a button in a focusable
  row does not focus the row. With no eligible
  destination, the press preserves the current focus and focus-visible state, without
  Blur/Focus events. A valid selectable-Text gesture with no eligible hit ancestor, or
  inside a `"keyboard"` node,
  explicitly clears focus to take the responder. A selectable-list row or background
  resolved only by geometry focuses its eligible list when no hit ancestor accepts
  focus and none is `"keyboard"`; an ineligible list keeps the prior focus. Presses still cancel pending Tab
  traversal and focus reveal.
- **Tab order:** Tab and Shift+Tab traverse tree pre-order across the window's
  roots, skip hidden subtrees and wrap. There is no tab-index prop. Traversal
  scrolls the target into view in every scroll ancestor using the minimal offset
  change, clamped to the available range. A [focus group](#focus-groups) is one Tab
  stop.
- **Modal scope:** while a modal is topmost, focus is inside its subtree or absent.
  Tab and Shift+Tab traverse and wrap within that subtree, skipping hidden and
  closed layers. Opening cancels pending background list traversal. Initial focus
  is the first focusable node in pre-order (the layer itself first), or none;
  it inherits focus-visible and reveals the target as Tab does. A composing input
  losing focus commits its marked text through the existing composition-settle path.
  On close, removal, destruction or hiding, restore the saved target if it is live,
  shown, focusable and in the new scope. Otherwise choose the first focusable node
  in the next modal, or clear focus when no modal remains. Closing a lower modal
  splices return targets through its saved target, preserving page restoration.
  Blur precedes focus, after the batch's input replies and slider events.
- **Popover scope and menu navigation:** the topmost blocking layer (open modal, open
  sheet or blocking popover, see [Layers](#layers)) owns focus and the saved return
  chain described above. A `navigation: "tab"` popover uses modal initial focus and Tab
  wrapping exactly. Native records the last input per surface: primary/secondary
  press-down selects Pointer, every key-down selects Keyboard. A newly topmost `"menu"`
  popover opened by keyboard focuses its first focusable descendant with focus-visible.
  Pointer opening focuses the layer itself if focusable, without focus-visible; absent
  an eligible target, focus clears. Up/Down move among focusable descendants in
  pre-order, skipping hidden subtrees and wrapping; from the layer Down goes first
  and Up last. Home/End select first/last. If no item is focusable, these keys keep
  the current focus without Blur. Repeats move too. These keys make focus
  visible and reveal the target through scroll ancestors. Tab/Shift+Tab and
  Left/Right do no menu traversal, while key events still reach the focused node.
  A focused TextInput keeps printable keys, Space and all editing keys, including
  Left/Right and Home/End; a focused Slider keeps Left/Right, Home/End and
  PageUp/PageDown. Neither control participates in type-ahead. Up/Down navigate
  the menu only, without editing the input or adjusting either the old or new
  focused slider. A menu-consumed key runs no control default. Tab popovers and
  windows without popovers retain their ordinary control key behavior.
  Printable key-downs without Control/Alt/platform/function append to a per-popover
  type-ahead buffer, using the platform's typed character when present and falling
  back to the key name; more than 1 s since its previous key on the executor clock
  restarts it (no timer). Repeating a single-character prefix keeps that prefix and
  cycles matches. Single-character search starts after focus and wraps; a longer
  prefix tests the focused item first and keeps it if it still matches, otherwise
  searches forward and wraps, choosing the first focusable item whose declared label,
  else bounded subtree text (512 nodes, 4096 bytes), has the case-insensitive prefix;
  no match preserves focus. Space extends a non-empty, unexpired buffer, otherwise
  activates as below; Enter retains activation below. A pointer move at the last
  stored position does nothing: it recomputes neither hover nor menu focus. Real
  pointer movement inside the placed box changes highlight only when the actual
  topmost hit belongs to that menu's layer: it focuses the innermost focusable hit
  ancestor with focus-visible, or the focusable layer over padding/separators. An
  occluding layer preserves the menu's current highlight, including during modal exit.
  Leaving preserves focus. Layout re-hover does not move focus. One item boundary
  crossing emits at most one blur/focus pair. Closing restores the saved trigger
  through the return chain; a menu above a dialog returns focus scope to that dialog.
  All navigation works while JS is blocked.
- **Activation:** on a focused node with `press`, Enter delivers press
  on a non-repeat key-down, unless a [default button](#default-button) takes the key.
  Space applies pressed state on key-down and delivers press on key-up only if
  focus has not moved. A focused TextInput is never activated by keys: Enter
  submits and Space types a space, with no press and no pressed state. A pointer
  press on a TextInput with `press` is delivered as for any node.
- **Focus-visible:** keyboard focus applies `focus_style`; any key press on a node
  with pointer focus also makes it focus-visible. Pointer focus alone does not, with two exceptions, as in AppKit: an editable, not disabled TextInput shows its `focus_style` (or, when it is single-line and has none, the native text-field ring) whenever it holds focus in an active window, and so does a member of a focus group with the `grid` role that is ringed as a whole, such as a day of a DateCalendar. A multiline TextInput has no native ring, as a text view has none. The exceptions are not keyboard modality:
  a modal or menu opened afterwards still takes its initial focus without
  focus-visible. The sheet initial-focus exception is under [Sheet](#sheet).
- **Focus loss:** hiding the node or an ancestor, detachment, destruction, or loss
  of `focusable` clears focus. The target receives blur if it still lives.
- **Events:** focus and blur fire for every change. Key events go only to the
  focused node; no focused node means no key events. JS cannot prevent native
  defaults because the main thread never waits on JS. A key name exceeding
  `MAX_KEY_BYTES` omits only the JS key event; native focus-visible, navigation
  and activation handling still runs. Focus and key events are ordered and
  follow the refusal rule in [Event delivery](#event-delivery); repeat key-down events
  are also dropped when the event queue is full.
- **Key-up routing:** each initial key-down records its target. Key-up goes to that
  target if it is still live, shown, attached, focusable and in the active modal
  scope, even if focus moved.
  Tab therefore sends both key events to the old focus target. A key-down with no
  focus records no target. Repeat key-down does not replace the recorded target.
- **Combined presses:** pointer and Space are independent sources of pressed state;
  their targets and ancestors receive the overlay until both sources release.
- **Window deactivation:** keeps focus and sends no events. The focus-visible overlay
  is suppressed while inactive and restored on activation, preserving keyboard
  modality. This follows Chromium's `MatchesFocusVisiblePseudoClass`, which
  requires `IsFrameFocused` (focused and active frame), verified in
  `third_party/blink/renderer/core/css/selector_checker.cc`.
- **Off the JS thread:** all focus, navigation, activation and style resolution
  runs on the main thread and keeps working while JS is blocked.
- **Requests from JS:** the `focus` op (v69, see [Ordered operations](#ordered-operations))
  asks native to focus an element, or to blur it if it has focus. Native carries out a
  commit's requests as one focus change per window, after the whole batch
  ([rules](gpui/components/focus.md#focus-requests)). In JS a ref on a host component holds a handle with `focus()`, `blur()` and
  `isFocused()`, and `autoFocus` on View, Text, Pressable, TextInput, SearchField and
  ComboBox puts the request in the batch that creates the element ([CTL-1](decisions/CTL-1.md)). A call's request goes in
  the batch of the next commit, which the call brings about if nothing else does, after
  every other op but `close_window`. Of equal requests for one element only the last is
  sent, and none is for an element that is gone. `isFocused()` repeats the latest `focus` or
  `blur` event.
- **Out of scope:** tab order props, focus scopes beyond blocking layers and declared focus
  groups, and window-level shortcuts.
  Arrow navigation exists in menus and in declared `focus_group`s (below).

`Modifiers` is exactly `{control, alt, shift, platform, function}`, with every field
required and boolean. Key names are native strings such as `a`, `enter`, `tab`,
`space` and `left`, containing 1 through 32 UTF-8 bytes. Key-down carries a required
boolean `repeat`; key-up has no repeat field. All focus and key events are discrete.
The JS API exposes `onFocus`, `onBlur`, `onKeyDown(KeyEvent)` and
`onKeyUp(KeyUpEvent)` on View, Text and Pressable. Dispatch uses the latest
committed handler and discards absent handlers and unmounted targets.

### Default button

`default_action` (v69, [HUE-1](decisions/HUE-1.md)) is a View-only boolean, default false,
retained and patchable like `press`. JS declares it from a Button's `isDefault`, also while the
Button is disabled and so declares no `press`. It makes the View a candidate for Enter, also
while another node has the focus. Native decides, in this order, for each Enter key-down:

1. With any modifier, Shift included, or on a repeat, no default button is pressed.
2. These keep the key while they have the focus:
   - an input that is composing, is multiline or declares `submit`;
   - an open combobox popup with a cursor row;
   - a selectable list with a cursor row, and a date field. Native takes no Enter for these
     two. `List` and `DatePicker` act on the `key_down` in JS, and whether the app asked them to
     is not on the wire, so the key stays theirs in any case;
   - a node with `press` that is in the topmost `"menu"` popover or declares the accessibility
     role `link`. [Activation](#focus-and-keyboard) presses it.
3. Otherwise native posts one ordinary `press` for the first View in tree order that declares
   both `default_action` and `press`, has no hidden ancestor and is not hidden itself. Only the
   topmost blocking layer is searched, or, with none open, the window outside its layers. A
   default button behind that layer is never pressed.
4. With no such View, but with one there that declares `default_action` without `press` and is
   shown, Enter posts no `press` at all. An Enter that made a Button disable itself would
   otherwise press the focused one, such as Cancel, when it is struck again.
5. With no shown View there that declares `default_action`, and in the cases of points 1 and 2,
   the key does what it does in a window without a default button. So Enter then presses a focused
   node with `press`, also with a modifier.

A focused node with `press` that loses the key by point 3 or 4 gets no `press` and no pressed
state. Space presses it as ever.

The focused node has its `key_down` before that press, and the focus does not move. An app's own
`onKeyDown` cannot hold the key back, because native never waits for JS. The View needs no
focus and no `focusable`.

A View that has `default_action` without `press` is never pressed by Enter. On every other kind the
prop fails decode in a create, and anything but `"keep"` in a patch is an apply `kind` error. A
real change sets `NodeChange::focus_group`, which no layout or paint reads. A created View that
declares it reports that flag too.

### Focus groups

```json
{
  "focus_group": {
    "orientation": "both",
    "wrap": false,
    "activation": "automatic",
    "columns": 7
  },
  "focus_entry": 2
}
```

`focus_group` (v32) is a retained, patchable View-only declaration. Its exact object
has optional `orientation` (`horizontal`, `vertical`, `both`; default `both`), `wrap`
(boolean; default true), `activation` (`manual`, `automatic`; default `manual`) and
`columns` (v47). `{}` declares a group with all defaults; absence declares no group.

- `columns` is an optional integer in 1..=1024
  (`MAX_FOCUS_GROUP_COLUMNS`). Its presence makes the group a grid, and the orientation
  must then be `both`. Absent orientation defaults to `both`, so `{"columns":7}` is
  valid. This is the declaration's only cross-field rule. Without `columns` the group is
  not a grid.
- **Decode.** Null, arrays, unknown keys, wrong types and unknown enum values fail
  decode. `columns` with `horizontal` or `vertical`, 0, 1025 and larger, non-integers,
  null and wrong types fail decode in both languages, through the same `focus_group`
  decode path, with no new error code.
- **Kinds.** Non-View create shapes have no such key; Rust-built non-Views carrying a
  declaration fail with `kind`. Non-keep patches on non-Views, roots or Raw also fail
  with `kind`.
- **Patches and equality.** Patches use `keep`, `reset` or `{"set":FOCUS_GROUP}`; reset
  removes the group. A `set` replaces the whole declaration, so `{"set":{}}` removes
  `columns`. Real changes, including one to `columns` alone, set
  `NodeChange::focus_group`, with no layout or paint invalidation; equal values and
  net-zero changes leave it clear. Consumers of orientation must rebuild their
  accessibility snapshot on this flag. Atomic rollback restores the previous
  declaration and flags. Serialized declarations omit `columns` when absent.
- **JS.** `View.focusGroup` (also forwarded by Pressable) accepts the same optional
  fields, and `View.focusGroup.columns` has the same rules. The type allows `columns`
  only with orientation `both` or absent. The runtime check throws `Invalid focusGroup declaration` before any batch. The emitter fills
  orientation, wrap and activation before comparing and sending. It never defaults
  `columns`: it sends `columns` only when declared, and compares it with the other
  fields. Removal sends reset, and an equal canonical declaration sends nothing. Text
  rejects this prop at both the type and runtime boundaries.
- **Shared fixture.** `fixtures/protocol/focus-group-columns.json` holds accept cases
  (`{"columns":7}`, `{"orientation":"both","columns":1}`, 1024, 257) and reject cases (0,
  1025, 65536, -1, 7.5, "7", null, true, and `columns` with `horizontal` or `vertical`).
  Each reject case appears both in a create and in a patch `set`. Rust serde, QuickJS and
  the TypeScript schema all run it.

Native behaviour runs with no JS responder; see
[the focus component doc](gpui/components/focus.md).

- A group is one Tab stop. On entry into a group (Tab, Shift+Tab, a blocking scope that is itself a group, modal initial focus, an arrow onto
  a nested group), native tries the declared `focus_entry` cell first, then the first
  focusable member that declares `checked` or `selected` true in forward order (for
  Shift+Tab too), else the first stop (Shift+Tab: the last).
- Arrow keys along its orientation, Home and End move within the group
  (wrapping when declared). `activation: "automatic"` presses the newly focused member;
  a key that does not move focus presses nothing. Keys the group does not take bubble to
  outer groups.
- A `horizontal` or `vertical` group publishes that orientation to
  accessibility; `both`, and so every grid, publishes none.

#### Grid navigation

The cells are the group's direct children, in order. Hidden cells and cells with no
stop still count as positions. The current cell is the child of the group on the focused
target's ancestor path. Left/Right target the cell ±1 away; Up/Down target the cell
±`columns` away. A cell is eligible when it yields a focus stop: the cell itself, a
nested group's entry, or the first stop in its subtree in forward pre-order (that stop is
focused).

- If the target cell exists and is eligible, it is focused.
- When the target is missing (past either end of the group), the key is consumed with
  no move: the grid's outer edges never move sideways within a row.
- When the target exists but is ineligible, focus moves to the eligible cell nearest
  the target among the cells strictly between the current cell and the target. If
  there is no such cell, the key is consumed with no move.
- Up/Down never wrap. For Left/Right there are no cells between, so a missing or
  ineligible neighbour means no move. **Wrap choice.** When `wrap` is true and the
  current cell is the group's first cell (Left) or last cell (Right), the walk continues
  cell by cell from the opposite end, stopping before the current cell. With at most one
  stop per cell, this reaches the same stop as a non-grid group's wrapping pre-order
  walk.
- Home/End, entry, Tab, bubbling to outer groups and automatic activation are as for
  any group. A grid consumes all four arrows (orientation `both`).
- **Cost.** Every step is a `next_sibling`/`previous_sibling` link: at most `columns`
  steps toward the target and `columns` back. A key therefore costs O(`columns`) visits
  plus the existing ancestor walk, and never scans the group. The exceptions are nested
  stops inside a cell, which cost that cell's subtree, and the edge wrap, which is
  bounded like a non-grid group's walk.

#### Entry cell

- **Shape.** View-only `focus_entry` (v52) is an integer in `0..=4294967295` (a u32):
  the position, among the View's direct children, of the cell where Tab and Shift+Tab
  enter the group the View declares. Hidden children and children with no focus stop
  count as positions, as grid cells do. Without `focus_group` it is inert. Absence keeps
  the checked-or-selected entry rule above.
- **Decode.** Negative, too large, fractional, string, `null`, boolean, array and
  object values fail decode in create props and in a patch `set`, in both languages,
  through the existing decode path. The patch is `"keep"`, `"reset"` (no entry) or
  `{"set": N}`; a bare number, `null` and other strings fail decode.
- **Kinds.** Text and the leaf kinds have no `focus_entry` key, so a create naming it
  fails decode, and a Rust-built non-View carrying one fails with `kind`. A non-keep
  patch on any kind but View, on a root or on Raw is an apply `kind` error.
- **Changes.** A real change sets `NodeChange::focus_group`, which reports both
  declarations and `default_action`; equal values, keep and net-zero changes set
  nothing. It is no layout, paint or accessibility change: nothing is published. Atomic
  rollback restores the previous value.
- **Native rule.** On entry into a group, the cell at the declared position is tried
  first, for both directions alike. Its stop is a grid cell's: the cell itself, a nested
  group's entry, or the first stop inside it in forward pre-order. A nested group's own
  `focus_entry` applies only when that group is entered; positions count the declaring
  View's children only. A position past the last child, or a cell with no stop (hidden,
  unfocusable, closed, passive), yields nothing, and the rest of the entry order under
  [Focus groups](#focus-groups) decides unchanged.
- **Cost.** A group without the declaration costs exactly the undeclared entry walks,
  with no extra visit. A declared one costs one sibling hop per position plus the cell's
  stop, bounded by the number of children whatever the position, and never a scan of
  the group. Nothing runs outside entry.
- **JS.** `View.focusEntry` (also forwarded by Pressable) has the same rules. Text has
  no such prop at the type boundary; at runtime a non-View, or a value that is not a
  u32, throws `Invalid focusEntry on <type>`: in the render phase for a new node, so
  before any batch, and at commit for an update. The emitter sends the
  value when declared, `"reset"` when removed, and nothing when unchanged.
  `DateCalendar` declares it on its grid only while the grid is paged away from the
  value's month: the shown month's first day in range. The value's cell keeps
  `selected` (and its accent from `selected_style`, below) throughout.
- **Shared fixture.** `fixtures/protocol/focus-entry.json` holds the accept cases
  (create with and without a group, set to 4294967295, keep, reset), a Text patch that
  fails with `kind` and rolls back an earlier op, and the reject cases, each in a create
  and in a patch `set`. Rust serde, QuickJS and the TypeScript schema all run it.

#### `selected_style` on a selected cell

`selected_style` keeps its wire shape (see [Style overlays](#style-overlays) for the
overlay and its merge order, and [Selection](#selection) for list rows). A node's
nearest row is the nearest node at or above it whose parent is a list (a list row) or
declares `focus_group` (a cell), whichever is nearer. Ownership stops at nested lists
and nested focus groups. A cell-owned overlay applies while:

- the cell declares accessibility `state.selected: true`, and
- retained focus is on the focus group or a descendant, the window is active, and the
  surface holds GPUI focus.

List-owned rows keep the list rule. Native applies and removes the overlay on focus
moves, window activation and surface focus changes without any batch. This is AppKit's
emphasized versus unemphasized selection, as a calendar's selected day shows it. A grid
that focus never enters, such as a `focusable: false` overlay calendar, always shows the
unemphasized base style.

**Cost.** Native keeps nodes that declare the overlay in a side table, as for list
rows. Before any commit has declared `selected_style`, each commit costs one flag test
per change, plus one props lookup per created node, and no table exists. A commit
rebuilds ownership only for rows it touched: a change of the cell's `accessibility`
(where `selected` lives), its parent, `hidden` or the overlay, or of the group's
`focus_group`, which re-owns the group's children. A rebuilt row invalidates only its
owner's stamp. Per frame, each owning group costs one walk up from the focus target. The
walk compares a stamp, so a frame whose stamps are unchanged visits no row. A stamp
change restyles only the rows of that group whose state flipped, which is O(cells of
that group) at most.

**Nesting.** The nearer owner wins. A `selected_style` node inside a focus group's cell
inside a list row follows the cell, not the row. No shipped component nests these.

## Menu bars and window declarations

```json
{"op":"menu_bar","root":0,"menu":null}
{"op":"menu_bar","root":0,"menu":{"app_items":[],"menus":[{"label":"File","items":[{"item":17,"label":"New","shortcut":{"key":"n","mods":["cmd"]},"checked":true,"disabled":false},{"separator":true},{"role":"close"},{"label":"More","items":[]}]},{"standard":"edit"},{"standard":"window"}]}}
{"op":"window","root":0,"title":"Notes — Draft","edited":true}
{"op":"window","root":0,"title":null,"edited":false}
```

`menu_bar` and `window` (v30) are root-scoped replacement declarations. Both targets
must exist and be roots (`missing` or `kind`, with `id`). The menu bar is the app's, so
`menu_bar` on a window root `open_window` opened fails `kind`, `menu: null` included;
`window` on a window root sets that window's title ([Windows](#windows)).
Declarations replace whole values atomically with host changes; null restores the
native default menu. `title: null` removes the retained window declaration and restores
the native launch title (on a window root, the app's name) and unedited indicator; `edited` is required and must be false
with null. A string title also requires boolean `edited`. An explicitly empty title
`""` declares an empty title. An absent window declaration preserves the native initial
title. Storage is root-scoped; node records do not grow. A change sets
`ChangeSet::menu_bar` or `ChangeSet::window`. Flags compare the final declaration
to its pre-commit value, so equal sets or changes reverted in a batch set no flag.
Rollback restores declarations and their budgets. A declaration-only change sends one
commit batch.

All objects are exact. `app_items` and `menus` are required arrays. Commands require
safe-integer `item` and string `label`; `shortcut`, `checked` and `disabled` are optional
(absence means no binding/false). Roles accept only `about`, `hide`, `hideOthers`,
`showAll`, `quit`, `undo`, `redo`, `cut`, `copy`, `paste`, `selectAll`, `minimize`,
`zoom`, `close`, `services`, with no overrides. The `quit` role posts no event; like
every quit the person asks for, it goes to the app's quit listener first, if it has one
([host.md](host.md#quit-requests-host-interface-10)). Standard names are `edit` or `window`.
If the declaration omits `edit`, native inserts standard Edit first after the App
menu; if it omits `window`, native appends standard Window last. An empty `menus`
array therefore preserves both standard menus. Explicit placements keep their order.
A separator is exactly `{"separator":true}`; submenus have only `label` and `items`.

There are at most 16 top-level menus (`MAX_MENUS`) and 1000 total items
(`MAX_MENU_ITEMS`), including separators and submenus. Top-level menus (including the
App menu) have depth 1; depth is at most 4 (`MAX_MENU_DEPTH`). Labels have 1–256 UTF-8
bytes (`MAX_MENU_LABEL_BYTES`), no C0/C1 controls, and at most 65536 total bytes
(`MAX_TOTAL_MENU_LABEL_BYTES`). Title has 0–1024 bytes (`MAX_WINDOW_TITLE_BYTES`) and
the same control rules. Strings reject lone surrogates.
Decoders check depth before nested traversal; core validation walks iteratively.

Shortcuts have exact `key` and `mods` fields. Keys are lowercase `a`–`z`, `0`–`9`,
`-=[]\\;',./` and backtick, `f1`–`f20`, or `up down left right home end pageup
pagedown escape space backspace delete`. Mods are a unique sorted subset
in `cmd ctrl alt shift` order. Printable keys, including `space`, require cmd or ctrl.
Bindings must be limited to 128 custom shortcuts (`MAX_MENU_SHORTCUTS`) across the
whole declaration (including disabled commands), and unique across the declaration and
the reserved native set: cmd-q, cmd-h, cmd-alt-h, cmd-m, cmd-w, cmd-z, cmd-shift-z, cmd-x, cmd-c,
cmd-v, cmd-a.

Typed op errors are `{"code":"menu_bar","root":ID,"reason":REASON}` where reason is
`count`, `depth`, `label`, `label_budget`, `shortcut`, `shortcut_count`,
`duplicate_shortcut` or `duplicate_item`, and `{"code":"window_title","root":ID}`.
Unknown names, keys and wrong types fail decode. A null title with `edited: true` is
invalid (`window_title`). Bounded decoders may reject budget violations before apply.

Selection is `{"node":0,"kind":"menu_select","item":17,"priority":"discrete"}`:
ordered, targeted at the root, no JS on the native frame path. Tokens are safe integers,
unique within each declaration and never reused during the session by JS. Each new
send assigns fresh tokens; JS discards selections of stale tokens. Core does not
retain a session history of tokens. Native mapping is in
[the menu bar component doc](gpui/components/menu-bar.md).

### Menu bar from JS

`useMenuBar({ appItems?, menus? })` accepts custom commands
`{ id?, label, shortcut?, checked?, disabled?, onSelect }`, native `{ role }`
items, `{ type: "separator" }`, and `{ label, items }` submenus. Top-level
`"edit"` and `"window"` entries position standard native menus. Shortcuts use
strings such as `"cmd+shift+n"`, in any case; modifiers are canonicalized to wire order.
Application IDs are metadata and never cross the wire.

The hook repairs labels, which are app data, so native always takes them: each control
character (C0, DEL, C1, so newline and tab too) becomes one space, a lone surrogate
becomes U+FFFD, the label is cut on a code point to `MAX_MENU_LABEL_BYTES`, a label that
is not a string is converted with `String`, and an empty label becomes one space.
Shortcuts are written by a developer, so the hook throws a `TypeError` at render, naming
the shortcut, for anything native refuses: malformed modifiers, a key outside the closed
set, a printable key or `space` without cmd or ctrl, a reserved binding, a binding used
twice (in any modifier order), or more than `MAX_MENU_SHORTCUTS`. Labels over
`MAX_TOTAL_MENU_LABEL_BYTES` in all also throw at render, with their byte count. So do
the values only untyped code can pass: a command's `checked` or `disabled` that is
neither a boolean nor absent (`null` is absent, so false) throws
`checked must be a boolean` or `disabled must be a boolean`, and a `role` outside the
closed list or a string top-level entry other than `"edit"` and `"window"` throws
`Unknown menu item role <value>` or `Unknown standard menu <value>`. A throw
reaches the nearest error boundary. `fixtures/protocol/menu-shortcuts.json` pins the
hook's key set and reserved bindings against native.

The most recently mounted hook owns the declaration for its root. Updating an
older owner does not promote it. Unmount restores the previous owner, then
`menu: null`. Development builds warn about simultaneous owners. Insertion
effects publish only committed declarations, before the commit's single batch
flush. Equal canonical data sends nothing; callback-only changes install the
latest committed handlers without changing tokens. A changed declaration assigns
fresh session-wide tokens to every command and drops all previous handlers.

`useWindowTitle(title, { edited? })` follows the same ownership and equality
rules, with `edited` defaulting to false (`null` too); any other non-boolean `edited`
throws `TypeError("edited must be a boolean")` at render. The title is repaired as menu labels are
(controls to spaces, lone surrogates to U+FFFD, `String` for a non-string), cut on a
code point to `MAX_WINDOW_TITLE_BYTES`; an empty title stays empty. Before any title
owner mounts, the launch title stays unchanged. Final unmount sends `{ title: null, edited: false }`
to restore the launch title and clear the edited dot.

## Status items

```json
{"op":"status_items","root":0,"items":[]}
{"op":"status_items","root":0,"items":[{"icon":{"symbol":"cloud.fill"},"title":"3","tooltip":"3 files waiting","label":"Sync","menu":[{"item":41,"label":"Sync Now"},{"item":42,"label":"Pause Syncing","checked":true},{"separator":true},{"item":43,"label":"Settings…","activates":true},{"label":"Recent","items":[{"item":44,"label":"a.txt","disabled":true}]},{"role":"open"},{"role":"quit"}]}]}
{"op":"status_items","root":0,"items":[{"icon":{"bundle":"icons/rec.png","template":false},"label":"Recording"}]}
```

`status_items` (v68) is a root-scoped replacement declaration of the app's menu-bar
status items, in order ([TRAY-1](decisions/TRAY-1.md)). Status items are the app's, as
the menu bar is: the target must exist (`missing`) and be a native root (`kind`, with
`id`), so a window root `open_window` opened fails `kind`, `items: []` included. The root
rule is checked before the declaration's own rules.

- `items` is a required array, never `null`. `[]` declares none and is the start state;
  core stores it as no declaration, so declaring none when none is declared changes
  nothing.
- A change sets `ChangeSet::status_items` when the final list differs from its pre-commit
  value; equal sets and changes reverted in a batch set no flag. Rollback restores the
  previous list. Storage is root-scoped; node records do not grow. A declaration-only
  change sends one commit batch.
- All objects are exact and no key may be `null`:
  - an item has the optional keys `icon`, `title`, `tooltip` (hover text), `label`
    (what a screen reader reads) and `menu`;
  - an icon is exactly `{"symbol":S}`, `{"bundle":P}` or `{"bundle":P,"template":B}`:
    an SF Symbols name, or a PNG path relative to the app's assets. `template` exists
    only on a bundle icon and is true when absent: the PNG is drawn in the menu bar's
    own ink;
  - a menu entry is a command `{"item":TOKEN,"label":S}` with optional booleans
    `checked`, `disabled` and `activates` (absent means false; `activates` brings the app
    to the front before the selection is posted), a role `{"role":"open"}` or
    `{"role":"quit"}`, a separator `{"separator":true}`, or a submenu
    `{"label":S,"items":[…]}`. There is no `shortcut` key: status menus have no key
    equivalents. `menu: []` is the same as no `menu`.
- An item needs an `icon` or a `title`, so the person can see it and reach its menu.
- Tokens are the session-wide safe-integer menu tokens the menu bar uses, unique within
  one `status_items` declaration (not across it and `menu_bar`).

Limits, each a dekto-core constant:

- at most 4 items (`MAX_STATUS_ITEMS`);
- at most 256 menu entries over every item and level, separators, roles and submenus
  included (`MAX_STATUS_MENU_ITEMS`);
- depth at most 4, where an item's own menu is level 1 (`MAX_MENU_DEPTH`);
- command and submenu labels of 1–256 UTF-8 bytes (`MAX_MENU_LABEL_BYTES`), at most
  32,768 bytes together (`MAX_TOTAL_STATUS_LABEL_BYTES`);
- `title` of 1–64 bytes (`MAX_STATUS_TITLE_BYTES`); `tooltip` and `label` of 1–256
  bytes each (`MAX_STATUS_TEXT_BYTES`);
- `symbol` of 1–64 bytes (`MAX_STATUS_SYMBOL_BYTES`) of `a`–`z`, `0`–`9` and `.`, with
  no leading, trailing or doubled dot;
- `bundle` of 1–1024 bytes (`MAX_STATUS_ICON_PATH_BYTES`). Containment within the app's
  assets is the asset loader's check, not the wire's.

Labels, titles, tooltips, accessibility labels and icon paths have no C0 or C1
controls, and strings reject lone surrogates.

Typed op errors are `{"code":"status_items","root":ID,"reason":REASON}`, where reason is
`count` (too many items or menu entries), `depth`, `label` (a menu label empty, too long
or with controls), `label_budget`, `text` (a title, tooltip or label empty, too long or
with controls), `symbol`, `path` (an icon path empty, too long or with controls),
`content` (neither icon nor title) or `duplicate_item`. Unknown keys, `null` values,
wrong types and unknown roles fail decode, and so do five items, 257 entries in one
list and a submenu at depth 4. The live decoder and the schema also refuse at decode
every rule apply checks: the live decoder checks each rule as it meets the value, in
the apply check order (see [Check order](#check-order)), so its decode error names the
reason apply would give, at the value that breaks it. It checks a list's length before
it reads an entry, a submenu's depth before it reads its `items`, and every string's
bytes before it copies it.

A command selection is the menu bar's event,
`{"node":0,"kind":"menu_select","item":41,"priority":"discrete"}`, on the main root.
Roles post nothing: `open` activates the app and shows its main window, `quit` quits.
Native shows each item as a macOS `NSStatusItem`, applies changes at most every 100 ms
and shows only the latest declaration then; on other platforms it shows nothing. Native
mapping, icons and lifetime are in
[the status item component doc](gpui/components/status-item.md).

JS (`StatusItem`, [host APIs](host-apis.md#menu-bar-icons)) sends at most one
`status_items` per commit, with the menu bar's and window declarations, and only when
the list differs from the last one it sent; an app that never mounts a `StatusItem`
never sends one. Items are in the order their components first mounted. Each item keeps
its command tokens until its own menu changes (any label, flag, entry or order); then
its commands get fresh tokens from the session-wide allocator the menu bar uses and its
old tokens are stale, which JS ignores. A change of an item's chrome only (icon, title,
tooltip, label) keeps every token. JS omits `checked`, `disabled` and `activates` when
false, `template` when true, and `menu` when it is empty.

## Windows

```json
{"op":"open_window","root":1,"window":{"width":480,"height":360}}
{"op":"open_window","root":2,"window":{"width":800,"height":600,"min_width":400,"min_height":300,"resizable":false,"closable":false,"titlebar":{"transparent":{"height":52}}}}
{"op":"close_window","root":1}
{"node":1,"kind":"request_close","priority":"discrete"}
{"node":1,"kind":"window_key","priority":"discrete"}
```

`open_window` and `close_window` (v65) open and close a native window beside the startup
window, as a root of the one tree ([MW-1](decisions/MW-1.md)). The startup root is the
**main window**: the runner opens it, JS never closes it, and closing it by hand quits
the app. Every window shares the session's one ID space, revision and journal, so a
batch that touches several windows still applies atomically, and events need no window
tag because node IDs are unique across windows.

### Window spec

`window` is an exact object:

| Field                     | Type                                           | Default                    | Rule                                                                                         |
| ------------------------- | ---------------------------------------------- | -------------------------- | -------------------------------------------------------------------------------------------- |
| `width`, `height`         | number                                         | required                   | Content size in points: finite, above 0, at most `MAX_MAGNITUDE` (2^24)                      |
| `min_width`, `min_height` | number                                         | absent: the system minimum | Same bounds; apply refuses one above the size on its axis (equal is accepted)                |
| `resizable`               | boolean                                        | true                       | Whether the person can resize the window                                                     |
| `closable`                | boolean                                        | true                       | False: the close button is off and Close Window does nothing in it while the session runs JS |
| `titlebar`                | `"standard"` or `{"transparent":{"height":H}}` | the standard bar           | H is finite points in 28..=96 (`MIN_TRANSPARENT_TITLEBAR`, `MAX_TRANSPARENT_TITLEBAR`)       |

Decode is exact in every decoder and reports a path: unknown keys, `null` for an
optional field, an array for the spec or the titlebar, `{"standard":null}`,
`{"transparent":{}}`, `{"transparent":[52]}`, extra keys beside `transparent`, a bare
`"transparent"`, and any size or height outside its bounds fail decode and stop the
session. Encoders omit the defaults (`resizable` and `closable` true, the standard
titlebar, absent minimums). The wire has no default bar height; JS sends 52
(`DEFAULT_TRANSPARENT_TITLEBAR`) when an app asks for a transparent titlebar without one.
A window opened with a minimum on one axis only gets no minimum on the other.

### Opening and closing

`open_window` checks, in order:

1. `root` is in 1..=65535 (`MAX_WINDOW_ROOT`), not live, and above the window high-water
   (the last root `open_window` registered in this session), else
   `{"code":"id","id":ROOT,"high_water":WINDOW_HIGH_WATER}`; `high_water` is omitted
   before the first open.
2. One more open root, the startup root included, stays within `MAX_WINDOWS` (16), else
   `{"code":"limit","resource":"windows","limit":16,"value":17}`.
3. The node cap (a root is a node), else `limit` `nodes`.
4. No minimum is above the size on its axis, else
   `{"code":"window","root":ROOT,"reason":"size"}`.

Then core registers the root, appends it to `Tree::roots()`, stores its spec and moves
the window high-water. An open costs O(1).

`close_window` checks, in order: the root exists (`missing`); it is a root (`kind`);
`open_window` opened it, else `{"code":"window","root":ROOT,"reason":"native"}` (the
startup root can never be closed); it has no children, else
`{"code":"window","root":ROOT,"reason":"not_empty"}`. JS removes and destroys a
window's content earlier in the same batch. Then the root leaves `Tree::roots()`, its
spec and its menu and title declarations are dropped, and its ID retires for good, as a
destroyed node's does: every later op that names it fails `missing`, and opening it
again fails `id`. A close costs O(open windows), at most 16, and touches no child.

Other rules:

- `window` on a window root sets its title and edited mark; with no declaration, or
  after `title: null`, the window shows the app's name.
- `menu_bar` on a window root fails `kind` ([Menu bars](#menu-bars-and-window-declarations)).
- Depth is measured from a window root as from any root. A layer View may be a child of
  a window root, as of any root.
- A subtree may move between windows (`remove`, then `append` under another root, or a
  detached subtree attached under another window). It is legal on the wire; React never
  emits it. Native moves its derived state at O(subtree) cost.
- Rejection restores the open roots, their specs and declarations, and the window
  high-water, with the rest of the tree.
- Session root IDs never wrap: after 65,535 opens the next fails `id`, and the app needs
  a fresh runtime, as at node-ID exhaustion. JS throws at render before it sends one.

Core reports opens and closes in `ChangeSet::windows`, in op order: `Opened { root, spec }`
and `Closed { root }`. A root opened and closed in one batch has no entry (the window
high-water still moves). A closed root is never in `destroyed`, and an opened root is
never a `created` change in `live`; it appears there only with `children`, once content
attaches. `ChangeSet::window` compares each touched root's final title declaration.

### One batch per commit

The JS emitter writes a commit that opens or closes windows as
`[open_window…, node ops, declarations and requests, close_window…]`: opens first,
because every later op may name the new root, and closes last, after React's unmount
removed and destroyed the window's content. A commit that opens no window and closes
none sends its ops array unchanged, so an app without windows sends the same bytes as
before v65, and native posts it no `window_key` and no `request_close` on a root.

JS gives a window root its ID at the commit that first names it (React appends a
portal's children before the window's own insertion effect runs), starting one above
the highest startup root and strictly increasing; a render that never commits burns
no ID. Opens go out in root-ID order, which for nested windows (the inner one is named
first) can differ from the order their components mount.

Native opens the platform window after the batch applied, in the same main-thread
turn, with the batch's content in its first frame. A batch that opens and closes the
same root opens no platform window. The command loop yields after every commit that
opened a window, so one main-thread turn opens at most one commit's windows.

### Window events

`request_close` (see [Events](#events)) may name a window root. Native posts it for
the window's close button and Close Window (Cmd-W, the Window menu) while the window is
`closable` and its session runs JS, and once after the platform refused to open it,
`closable` or not. It never names the startup root and is never posted once the
session failed, stopped or was replaced: then the window closes natively. JS calls the
latest committed `onRequestClose`, and the app closes the window by unmounting it.

`window_key` is ordered, discrete and payload-free. Native posts it on the root of the
window that just became key when the session last recorded another of its windows as
key, so it is posted when key status moves from one window of the session to another,
back to the main window included, and for the window that becomes key after the key
window closed. Native records a window it opens as key at its open, as JS does, so that
window becoming key is not announced, and the next window to become key is, even if
the opened window never became key (an app in the background). It is not posted when a
window resigns key, when the app comes back from another app with the same window key,
by a session that never opened a window beside its main one, or once the session
failed. When one commit opens several windows, native records the last one opened as
key; AppKit makes each key in turn, so `window_key` may follow for the earlier ones
before the last one is key again (not verified on screen). A `menu_select` that follows
a click in another window arrives after that window's `window_key`, because both are
ordered.

A platform window that fails to open is not an apply error: the batch has applied.
Native reports `RenderDiagnostic::WindowOpen { root }` once per refused open and then
posts `request_close` on `root`. It never rejects the commit or stops the session. The
root stays open with no window to draw it; later changes under it reach no renderer,
and their replies still reach JS, until the app closes it.

How native maps each window onto GPUI is in
[the window component doc](gpui/components/window.md#several-windows).

## Leaf kinds

Image, ActivityIndicator, Slider, Stepper and TextInput are leaves: Root and View are
their only parents, and none of them takes children. The parent table, and the common
props each leaf shares with View and Text, are in
[Identities and content](#identities-and-content). This section states each leaf's own
fields, native state, requests and events.

### Image

```json
{
  "image": {
    "source": { "request": 1, "value": { "bundle": "logo.png" } },
    "resize_mode": "contain",
    "load_start": true,
    "load": true,
    "error": true,
    "style": { "width": { "points": 128 }, "height": { "points": 64 } }
  }
}
```

Image (v11) is a leaf accepted by Root and View. It accepts no children; Text, Raw and
TextInput cannot parent it. It shares the common props the props table in
[Identities and content](#identities-and-content) marks for Image. All common defaults
match View, including `focusable: false`. Scroll and list are View-only and fail Image
decoding. Any padding field in Image's base style or any of its overlays (even zero
padding) is an apply `kind` error on create and on patch (`validate_image`); JS rejects it
too. Use a wrapper View for padding. A patch changing scroll/list or input-only fields on
an Image is also a `kind` error.
Image-only patches on any other kind are `kind` errors; explicit `keep` is harmless.

`source` is required on creation. Its exact shape is `{request, value}`. Request
is an integer in 0..9007199254740991, independent of the node-ID allocation space.
Value is exactly one of `{bundle: string}`, `{file: string}`, `{data: string}`,
`{"dropped":HANDLE}`; unknown, multiple or missing keys fail decoding. HANDLE (v33) is an
integer in 1..4294967295, the opaque `handle` of a `drop_files` entry
([File drops](#file-drops)); it contains no source-string bytes. Bundle and file paths
are relative to native-configured roots; JS cannot supply roots or grant file authority.
URI syntax, path containment and format checks belong to the asset loader, not tree
application. Source strings use their own byte budgets
([Atomicity and limits](#atomicity-and-limits)). Only a successful commit schedules
loading; failed batches start no I/O.

Patch `source` with `{"set":{"request":2,"value":{"file":"photo.jpg"}}}`
as one unit. Omission or `keep` preserves it; `reset` is an apply `image_source`
error. Requests may never decrease. A changed source must carry a strictly greater
request than the current one, otherwise apply reports `image_request`. An identical
source/request is a no-op. Failed batches consume no request or byte accounting.
The React emitter starts each Image at request 1 and increments only at committed
source changes; equivalent one-key source objects do not emit a patch.

`resize_mode` defaults to `contain`, and accepts exactly:

| Mode    | Pixel geometry in the content box                                     |
| ------- | --------------------------------------------------------------------- |
| contain | Uniform minimum scale to fit both axes, centered; may upscale         |
| cover   | Uniform maximum scale to fill both axes, centered, clipped to the box |
| stretch | Independent horizontal and vertical scaling to fill the box           |
| center  | Centered uniform scale-down-only; never upscale                       |

A ready native bitmap paints between the background and border, inside the
border-inset content box (Image padding is forbidden). Contain and center can leave
transparent letterboxing. Zero-size boxes or bitmaps paint no pixels. Geometry uses
logical points and does not change with the window backing scale.

An Image is a measured replaced box. Its natural size is the decoded pixel size
divided by a density of 1, so one pixel is one logical point at every backing scale;
moving a window between 1x and 2x displays never changes it. The natural size sizes
the content box; border widths are added around it. A declared `aspect_ratio` (v56)
replaces the natural ratio in the rules below and, unlike the natural ratio, measures
the border box: with neither axis resolved, the natural width plus the border is the
box's width and the declared ratio gives its height, scaled into min/max as below.
An Image with a resolved axis and a declared ratio is sized before its bitmap is
ready.

- Both width and height resolved (from style, percentages included, or from flex
  stretching and growth): the style decides; the bitmap is fitted by `resize_mode`.
- One axis resolved: that axis is clamped by its min/max, the other follows the
  natural aspect ratio and is then clamped by its own min/max.
- Neither resolved: the natural size, scaled uniformly into the min/max bounds as
  CSS 2.1 section 10.4 prescribes for replaced elements; only when no uniform scale
  satisfies both axes does each axis clamp on its own. Min takes precedence over a
  smaller max. Flex base sizes and automatic minimum sizes use the same result, so a
  max width also limits the derived height, and a flex item does not shrink below its
  natural size unless its min size or `overflow: "hidden"` allows it.

Before a bitmap is ready, after a load error, and from the commit that replaces the
source until the new bitmap is ready, the natural size is unknown and contributes
zero; explicit style, min and flex constraints still apply. No size is guessed.
Readiness and source replacement relayout only the Image's own leaf and its ancestors
(no new tree revision; siblings keep cached measurements) and request a frame. Inside
a native list row, readiness relayouts that row within its declared extent.

Image pixels obey the recorded rectangular ancestor clips and accumulated ancestor
and own opacity. Each corner's radius is the box's radius at that corner minus the wider
of the two border sides that meet there, clamped to zero and then to half the visible
image's smaller dimension. GPUI rounds the
intersection of the fitted image and content box: contain/center round the visible
image rectangle, including letterboxed images. This is GPUI behaviour, not a general
rounded viewport mask. Rounded ancestors still clip rectangularly.

Without a ready bitmap only the styled box paints. An atlas paint failure is retained
as a typed native error and also paints only the box; that bitmap is not retried on
later frames. Source or bitmap replacement clears the failure, while resize-mode
changes preserve it. Paint does not log; test support can inspect the retained error.

Successful creation or a new committed source/request schedules `dekto-assets` loading
on the GPUI background executor. At most two loads execute and 64 wait in FIFO order;
a newest request beyond that pending bound receives `resource_limit`. A superseded
or destroyed queued request is removed; an executing obsolete request keeps its slot
until it exits. Its result may enter the bounded cache, but only current requests
receive pixels or events. Hidden, detached and culled Images
still load, independent of layout size. Completion installs validated BGRA on the main
thread and requests repaint. No layout or paint path waits on loading.

Native run options supply image roots. The runner grants only `<bundle dir>/assets`:
`{bundle:"logo.png"}` reads `<bundle dir>/assets/logo.png`. Files beside the bundle
outside `assets/` are not granted; parent traversal is denied. A missing `assets/`
directory does not prevent startup: the runner supplies roots with no bundle grant,
and bundle sources emit `image_error` with code `denied`. The runner grants no file
root. Embedders without configured roots also deny bundle and file sources. Data
URIs always use the bounded PNG/JPEG loader, even without any roots or grants.
A dropped handle resolves only through the window's native drop session
([file drop](gpui/components/file-drop.md#handles-and-images)). Unknown or evicted
handles fail loading with the sanitized `not_found` image code; image request
identities and budgets are the same as for the other source variants.
The native surface owns an equality-checked cache keyed by the exact tagged source
value, under its fixed native root grants (no path normalization, timestamp or file
content revalidation). Equal concurrent sources share one decode, including A→B→A
while A still executes. Every new committed request gets its own subscribed start
and terminal states, including hits; latest-value transport may still coalesce them.

Decoded entries charge `width * height * 4` once per shared bitmap, with a 128 MiB
resident cache budget. Every live Image's current request pins its entry, including
hidden, culled and detached nodes. Destruction and source replacement release pins;
detachment and reattachment preserve pixels without a new load. Entries with no
users are evicted least recently used; when live pins prevent admission, the new
image receives `resource_limit` rather than exceeding the decoded byte budget.

Only unused cached results are limited to 1,024 entries and 64 MiB of exact
source-key bytes. Exceeding either bound evicts unused entries in LRU order;
entry count and key bytes never refuse a live request. Live users and source keys
are bounded by core's retained node and source budgets. Deterministic errors
(`not_found`, `denied`, `unsupported_format`, `decode`, `too_large`) are reusable;
the unused negative subset is limited to 256 LRU entries within the unused-cache
bounds. Negative results stay pinned while in use, just like positive results.
Negative hits perform no I/O; `resource_limit` is never cached. Image commit
bookkeeping follows changed Image declarations and destroyed current requests;
structural edits do not traverse subtrees or ancestors for image pinning.

Eviction removes retained node bitmap references and defers
`App::drop_image(image, Some(window))` until the enclosing GPUI update ends, after
any paint it assembled and before a subsequent frame. The call removes all frame
atlas keys in every window; cache bitmaps are private to their surface. Eviction
never removes an atlas entry while its frame is being assembled. Decodes and
bounded retirement batches temporarily retain data outside the resident cache
budget. GPU atlas slack, driver allocations, encoded input and decoder scratch are
not covered by the 128 MiB decoded-cache budget; it is not a total RSS/VRAM limit.

`load_start`, `load`, `error` are independent booleans, default false, patchable and
resettable. Native emits only subscribed lifecycle states, using interests at posting
time. No functions or handler IDs cross the wire. The exact events are:

```json
{"node":65536,"kind":"image_load_start","request":1,"priority":"default"}
{"node":65536,"kind":"image_load","request":1,"width":128,"height":64,"priority":"default"}
{"node":65536,"kind":"image_error","request":1,"code":"decode","priority":"default"}
```

Width and height are integers in 1..4096. The closed error codes are `denied`,
`not_found`, `too_large`, `unsupported_format`, `decode`, `resource_limit`; they
never echo paths or data URIs. Extra fields, missing request/payload fields and
contradictory priorities fail decoding. Events use **default priority**, because
loading is asynchronous work, and **latest-value delivery on one `image` channel
per node**. Start is posted when execution starts, not while pending; success means
decoded/admitted metadata, not physical display acknowledgement. A start or older
terminal state may coalesce away. The newest live state is never refused for ordered
queue capacity; destroyed nodes retire pending image states. Native drops completions
for superseded requests and destroyed nodes before installing pixels or posting events.

JS dispatches to `onLoadStart()`, `onLoad({width,height})`, `onError({code})` only
when the mounted Image's latest committed request matches the event. Destroyed,
hidden, superseded requests and absent handlers are discarded. Handler changes
alone emit nothing when event interest stays the same.

A real change of `source`, `resize_mode`, `load_start`, `load` or `error` sets
`NodeChange::image`.

### ActivityIndicator

`{"activity_indicator":{"animating":true,"style":{"width":{"points":20},"height":{"points":20},"color":[153,153,153,255]}}}`

ActivityIndicator (v14) is a leaf accepted by Root and View only; it cannot contain
children. It accepts common `style`, `hover_style`, `pressed_style`, `focus_style`,
`hidden`, `press`, `focusable` (default false) and `accessibility` props. `scroll` and
`list` fail decode. Rust-built declarations carrying either fail apply with `kind`.

`animating` is boolean, defaults to true, and patches with `"keep"`, `"reset"`
(restores true), or `{"set":BOOLEAN}`. A non-keep `animating` patch on another kind
fails apply with `kind`. Real changes set `NodeChange::indicator`; no-ops and changes
reverted within a batch do not. Failed batches restore the entire declaration.

`style.color` is the arc colour, default `[153,153,153,255]`, never inherited from
ancestors. Like any style's `color` it may be a pair or a name. State overlays can
override it; accumulated opacity applies as usual.
The kind has no intrinsic size; style and flex determine its box. The public JS
`ActivityIndicator` supplies a square of 20 points (`size="small"`, the default),
36 points (`size="large"`), or a numeric diameter. `style` overrides those dimensions;
`color` sets the arc colour. `animating` defaults to true. Accessibility props pass
through, with no default label. There is no `hidesWhenStopped` prop: a stopped native
indicator always hides its arc and retains its layout box, so that prop would have
no effect.

The native arc sweeps 270 degrees, centred in the content box. With diameter D equal
to the smaller content dimension, stroke width is max(2, D/10) and radius is
D/2 minus half the stroke. Background paints before the arc, border after it;
content, ancestor and viewport clips apply. The arc rotates once per second from
a shared native surface epoch, preserving phase across list-window eviction.
Animation never calls JS. Only painted, visible, nontransparent running arcs request
a next frame, coalesced to one request per surface. Stopping paints no arc and
requests no further frames; background and border remain. Hidden nodes have no box.
GPUI reduce motion paints a static arc at angle zero without frame requests;
resuming restores the shared phase. GPUI's reduce-motion flag follows the platform
Reduce motion preference ([appearance](gpui/components/appearance.md#reduce-motion)).

While animating, the implicit accessibility role is ProgressIndicator with no numeric
value (indeterminate). A stopped indicator publishes nothing unless it declares a
role or label; a label alone publishes a named Group, preserving explicit author
intent without announcing ongoing progress. Declared roles always win, including
`none`; accessibility-hidden nodes remain omitted. There is no default label.

### Slider

```json
{
  "slider": {
    "min": 0,
    "max": 100,
    "step": 1,
    "default_value": 50,
    "disabled": false,
    "value_change": true,
    "slide": true,
    "track_color": [200, 200, 200, 255],
    "fill_color": [0, 122, 255, 255],
    "thumb_color": [255, 255, 255, 255]
  }
}
```

Slider (v17) is a leaf accepted by Root and View only, with no children. Its common
props are style, hover/focus/pressed overlays, hidden, press, accessibility and
focusable (default **true**). Scroll and list keys fail decode; Rust declarations
carrying them fail apply with `kind`. A non-keep slider-only patch on another kind
fails apply with `kind`. Native paint, pointer, keyboard and accessibility behaviour
is described after the event shapes below and in [slider](gpui/components/slider.md).

- `min`, `max`, `step`, `default_value`, `value`: finite numbers of magnitude at most
  9007199254740991 (2^53−1), including fractions. `step` must be nonnegative.
  Defaults are min 0, max 1, step 0 (continuous), default_value = min.
- A create or patch with max < min returns `{"code":"slider_range","id":ID}`.
  Equal bounds are legal and pin the value. Rust native calls also reject unsafe
  numbers atomically. Numeric failures from wire data occur during decode.
- Initialization clamps the initial value to the range, then snaps it to the nearest
  step anchored at min, with ties toward the larger value. The largest reachable
  step is the largest step at or below max; an off-step max is unreachable. Step 0
  clamps without snapping. Subnormal steps whose quotient overflows behave continuously
  at f64 precision, keeping every arithmetic result finite.
- `default_value` initializes once. Later set/reset patches validate and ignore it;
  they never change the declaration or live state. The shared patch key accepts a
  number for Slider or a string for TextInput; the wrong type on a target is `kind`.
- `disabled`, `value_change` and `slide` are booleans, default false, patchable and
  resettable. Disabled refuses native edits, including unchanged values. Range
  patches still clamp and snap while disabled.
- `track_color`, `fill_color`, `thumb_color` are optional ColorValues (v69; Colors before),
  resettable to native defaults black at α25 in Light and white at α25 in Dark, `"accent"`,
  `[255,255,255,255]`. The focus ring follows none of them.
- While the window is not key, or the slider is behind an open sheet, native draws the fill as black or white at α36 over the track,
  or #aaaaaa over a declared `track_color`, whatever `fill_color` says, and no focus ring. It is a repaint: no batch, event or layout.
  A disabled slider's fill is black or white at α13 over the track, or the same #aaaaaa over a declared one, in every window
  and behind a sheet too, also without a ring.
- `Tree::slider_state(id)` exposes the native value and its revision (0..=2^53−1),
  including detached sliders. `Tree::set_slider_value(id, f64)` is native-only:
  clamps/snaps, refuses disabled changes and returns whether the value changed.
  It never changes the tree revision. A real change advances the slider revision;
  exhaustion refuses the change with `revision` and leaves state untouched.
- A min/max/step patch re-clamps and re-snaps the live value; a changed value advances
  the slider revision. `NodeChange::slider` flags the net declaration/live-state
  difference. Failed batches restore the declaration, value and revision. Successful
  batches expose final snapshots for subscribed or controlled sliders in `ChangeSet::slider_events`, once per
  surviving changed slider, in first slider-patch order. These are native changes
  (`sync: false`), even when a patch changed the range. Destroyed sliders emit none.

Exact event shapes (all **discrete**):

```json
{"node":65536,"kind":"value_change","value":0.5,"revision":1,"sync":false,"priority":"discrete"}
{"node":65536,"kind":"slide_start","priority":"discrete"}
{"node":65536,"kind":"slide_end","priority":"discrete"}
```

`value_change` uses latest delivery on the `value` channel. Its value has the same
finite magnitude bound; revision is a safe nonnegative integer. `sync` is required.
`ValueChange::coalesce` keeps the newest value/revision and ANDs sync, like TextChange.
`slide_start`/`slide_end` are ordered and payload-free, pointer-only; keyboard and
accessibility changes produce only value snapshots. Missing/extra fields and a
contradictory priority fail decode. Slide events require the `slide` subscription;
value changes require `value_change` or controlled mode; sync replies always post. The transport must deliver the newest value
before a later slide_end, allowing completion callbacks to use that value.
Events reach JS over each slider's `value` channel ([host](host.md)). The renderer paints the track, fill and thumb and handles pointer drags natively (press jumps to the pointer, then drags; `slide_start`, then `value_change` per snapped change, then `slide_end`); a focused slider also steps with the arrow keys (1% of the range when continuous), pages with PageUp and PageDown (10% of the range rounded to whole steps, at least one), and jumps to its ends with Home and End; assistive technology adjusts it through Increment, Decrement and SetValue. Keys and assistive technology post only `value_change` (`sync: false`), never `slide_*`. Controlled requests follow the revision rules below.

While a slider that is not disabled is focus-visible (the rule that applies `focus_style`: Tab, or a key on a pointer-focused slider, never a click alone, and never in an inactive window), the renderer draws the system's [focus ring](#focus-ring) round the thumb, whatever the slider's colours. The ring is paint only: thumb, track, layout and hit area keep their geometry. A slider that declares a non-empty `focus_style` gets no native ring; its overlay is the indicator.

#### Controlled Slider

A numeric `value` on create (v18) fixes controlled mode and initializes the native state
with the same clamp/snap rule as `default_value`. The declaration is historical,
never the live value. `value` together with any explicit `default_value` (including
zero) returns `slider_mode`. Every non-keep `value` patch on a mounted slider, in
either mode, returns `slider_mode`; remount to switch modes. The shared patch key
accepts numeric Slider values and string TextInput values; wrong targets return
`kind` (a string value patch on Slider still returns `slider_mode`).

`{"op":"set_slider_value","id":ID,"expected_revision":N,"value":V}` is an
ordered op in the normal atomic batch. The object is exact; all fields are required,
never null. `value` is a finite number of magnitude at most 2^53−1, including
fractions; `expected_revision` is an integer in 0..=2^53−1. These bounds are checked
by both wire decoders before application.

- Target existence is checked first (`missing`), then Slider kind (`kind`), then
  controlled mode (`slider_mode`). Disabled sliders accept requests: disabled
  governs native edits only.
- At most one request per slider per batch, including stale requests and echoes;
  a second returns `slider_revision`. An expected revision ahead of the live
  revision also returns `slider_revision` and rolls the batch back.
- A stale expected revision is a successful no-op flagged `Resync`. Requests
  during a pointer drag are handled immediately; the current revision makes
  requests computed before the latest native drag change stale.
- For a current revision, clamp/snap the requested value. Exact equality with the
  live value is an echo: no change, no revision advance, no reply. Otherwise set
  the value, advance the revision exactly once, and flag `Ack`. If the revision is
  exhausted, return `slider_revision` without changing state.
- A later failing op restores value, revision and all reply flags. A successful
  batch reports one `NodeChange::slider_reply` (`Ack` or `Resync`) per flagged
  surviving slider, including sliders created in that batch. A slider destroyed
  later in the batch reports no reply. `Ack` also flags `NodeChange::slider`.
- Native posts one current `value_change` snapshot with `sync: true` for each reply,
  regardless of subscription. `ChangeSet::slider_events` contains these replies
  before its native range-change snapshots (`sync: false`). The existing renderer
  posts them after input replies and before the batch's focus events. Controlled
  sliders require every native change snapshot regardless of `value_change` so JS
  can observe every revision. Range changes remain native changes.
- The JS wrapper requests against the last revision reported by native, never a
  predicted revision, and sends at most one request against that revision. A sync
  snapshot updates its observed value/revision and never calls `onValueChange`.

### Stepper

`{"stepper": {"min": 0, "max": 59, "step": 1, "wraps": true, "autorepeat": true}}`

Stepper (v38) is a leaf with no children. Root and View are its only valid parents. A
numeric Stepper is **arrows-only**, with no native numeric readout
([stepper](gpui/components/stepper.md)); a date Stepper is a native date field
([Date mode](#date-mode)). Common fields are `style`, `hover_style`, `pressed_style`,
`focus_style`, `hidden`, `focusable` (default true) and `accessibility`. Press, scroll,
list, layer, container fields and Slider-only fields are forbidden, even when explicitly
set to their defaults.

- `min`, `max`, `step`, `value`, `default_value` are finite numbers with magnitude
  at most 9007199254740991, including fractions. `step` is strictly positive;
  zero and negative zero fail decode. Defaults: min 0, max 59, step 1.
- `wraps` and `autorepeat` default true; `disabled` and `value_change` default false.
  Each is a boolean. All optional fields reject explicit null or undefined;
  unknown fields and wrong types fail decode.
- Equal bounds are legal. Reverse bounds decode but fail apply with
  `stepper_range {id}`. Out-of-range initial/requested values clamp to the range,
  without Slider snapping. Absent value/default_value initializes at min.
- Value presence fixes controlled mode. Explicit value and default_value together,
  a mounted value patch, or a request on an uncontrolled Stepper returns
  `stepper_mode {id}`. Remount to change modes. Later default_value patches validate
  but do not reinitialize the value. Reset restores the declared defaults.
- The flat patch envelope shares min/max/step/value/default_value/disabled/value_change
  with Slider (and string value/default_value with TextInput). Consequently a zero
  step patch can decode for Slider; applying it to Stepper returns `stepper_range`.
  Stepper adds keep/reset/set `wraps` and `autorepeat` fields, and a `date` field
  whose patch rules are under [Date mode](#date-mode). Other target kinds reject
  non-keep Stepper-only flags with `kind`.

`{"op":"set_stepper_value","id":65536,"expected_revision":3,"value":7}`

This exact request requires all four fields, never null. Value has the numeric
bound above; expected_revision is an integer in 0..=9007199254740991. The normal
atomic batch checks existence, kind, controlled mode, duplicate request and revision
in that order. Ahead, duplicate and exhausted requests return `stepper_revision {id}`.
A stale revision resyncs without mutation; a current clamped echo sends nothing;
a current changed request advances once and acknowledges. Disabled affects native
input, not these requests. Later failure rolls back all state and replies.

Stepper reuses `value_change` unchanged: discrete priority, latest delivery on
`value`, with required value/revision/sync. Coalescing keeps the newest value and
revision and ANDs sync. Native changes post sync false for subscribed or controlled
leaves; request replies post sync true regardless of subscription. Destroy retires
the value channel. There are no Stepper press or slide events.

Live state. Core owns the live value and a value revision (0..=9007199254740991,
separate from the tree revision). The initial value is clamp(value, else
default_value, else min) with revision 0. Negative zero is stored as positive zero
everywhere. Exact f64 identity decides whether a value changed; only a change
advances the revision, by one.

- Patches: a min/max patch clamps the live value into the new range (clamping
  never wraps) and advances the revision only if the clamped value differs. A
  step, wraps, autorepeat, disabled or value_change patch alone never changes the
  value. Reset restores min 0, max 59, step 1, wraps true, autorepeat true,
  disabled false, value_change false. Rust validates the complete prospective
  declaration before changing anything.
- Native adjustment (an arrow press or repeat tick, never JS): with equal bounds the
  value never moves. Otherwise increment computes value + step in f64; if that
  exceeds max the value becomes min when wrapping, else max. Decrement mirrors it:
  if value − step is below min the value becomes max when wrapping, else min.
  Otherwise the sum is stored exactly, with no grid snapping and no remainder carry
  across a wrap: with min 0, max 10, step 3, wrapping goes 0 → 3 → 6 → 9 → 0 and
  10 → 0; without wrapping 9 → 10. A step too small to move the f64 value is no
  change, also at an endpoint: max + step that rounds back to max does not exceed
  max, so it neither wraps nor moves. Disabled Steppers refuse native adjustment; an exhausted value revision
  refuses it and keeps the value. Each adjustment also reports whether another one
  in the same direction would change the value now; a held arrow stops repeating
  when it would not. `fixtures/protocol/stepper-adjust.json` holds the shared
  numeric cases.
- Requests: after the checks above, a stale expected_revision (below the live one)
  resyncs; a current one clamps the requested value (never wrapping), and an exact
  echo of the live value sends nothing; exhaustion returns `stepper_revision`;
  otherwise the value is replaced, the revision advances once and one sync
  snapshot follows. At most one request per Stepper per batch, even a stale or
  echoed one. A destroyed Stepper sends no reply.
- Event order within a commit matches Slider: controlled sync snapshots of both
  kinds first, then native range-clamp snapshots in op order, then focus events.

Native input: primary down adjusts immediately. With autorepeat enabled the first
wake is at 500 ms, then every 100 ms from the actual wake (no catch-up). Leaving
the pressed half pauses adjustments while wakes continue; re-entry resumes at the
next wake. Moving into the other half never changes direction. Autorepeat false
adjusts once on down and schedules nothing. Any release ends the hold. The clipped
leaf bounds split at the device-rounded vertical midpoint; the divider belongs to
Down. Focused Up/Down adjust on key-down including OS repeats, with no timer;
Shift adds nothing and Command/Control/Option/Function chords retain routing.
Disabled controls refuse native input and focus. Dekto deliberately makes every
focusable Stepper a Tab stop regardless of macOS Keyboard navigation, as it does
for other controls.

Holds end on deactivation, focus loss, alert ownership, a blocking layer above,
hide/detach/destroy, lost realization, disable, successful range/step/wraps/autorepeat
patches, fatal shutdown and window close. Non-wrapping endpoints and f64 nonprogress
stop scheduling while pressed feedback remains until release. Current controlled
requests preserve an active hold and its cadence; stale requests leave it unchanged.
Native revision exhaustion reports a rendering diagnostic once and ends repetition,
keeping the value.

#### Date mode

```json
{
  "stepper": {
    "min": -719162,
    "max": 2932896,
    "value": 20772,
    "date": { "arrows": true },
    "value_change": true
  }
}
```

A Stepper with `date` (v46) is a Gregorian date field whose value is an epoch day.
Native draws and drives it ([date picker](gpui/components/date-picker.md)).

- `date` is an optional exact object. Its one optional field is `arrows` (boolean, default
  true). `{}` is valid. Null, unknown keys and wrong types fail decode in both languages.
  `date` is Stepper-only: other kinds' create props fail decode on it, and a non-keep
  `date` patch on another kind returns `kind`, like the other Stepper-only flags.
- **Presence fixes the mode at creation**, as TextInput `multiline` does. On a date
  Stepper, `{"set": DATE}` replaces the config. `reset`, or any non-keep `date` patch on
  a numeric Stepper, fails with `stepper_mode`. The React emitter never sends a `date`
  patch: only `DatePicker` declares `date`, and it fixes `arrows` at mount (a changed
  `display` throws; a new `key` remounts).
- **Numbers.** In date mode, min, max, value, default_value and every requested value must
  be integers in **[-719162, 2932896]** (0001-01-01..9999-12-31). Anything else fails apply
  with `stepper_range`. Ignored default values are still validated. Defaults in date mode,
  including for a reset of min or max: min -719162 and max 2932896. Absent value and
  default_value start at clamp(**0**) = 1970-01-01. JS always sends one, so this only fixes
  the wire. `step`, `wraps` and `autorepeat` are stored. Step and wraps remain validated and
  stored for wire compatibility, but date mode never reads `step` or `wraps`; `autorepeat`
  still governs held arrows.
- **Requests** use `set_stepper_value` unchanged, with the same check order and replies, and
  clamp to [min, max]. Stale requests resync before date validation; current requests
  validate date range and integrality before clamping. **Events** use `value_change`
  unchanged: the value is the epoch day and `sync` keeps its meaning.
- **Check order.** The date steps are part of the Stepper create, patch and
  `set_stepper_value` orders under [Check order](#check-order).
- **Shared fixture.** `fixtures/protocol/stepper-date.json` holds the civil-date arithmetic:
  days↔civil conversion at the range ends, leap years, carry and clamp, plus digit-typing
  rows (pending, complete, rejected outcomes) that only Rust checks. Rust and TS (the JS ISO
  helpers) both run the arithmetic.

Typed input validates each append against the current other segments. A
rejected append leaves the previous buffer and asks the renderer to commit it.
Leading zero prefixes are allowed; committing an all-zero prefix leaves the
stored value unchanged (month/day zero is never stored). An empty buffer also
leaves the stored value unchanged. Commit sets a literal year (99 means
0099), truncates the day after a year/month change, then clamps min/max.
Backspace removes a digit, including to an empty buffer. The segment cursor and the
pending digit buffer live on the focused Stepper's state in the renderer, not in core.
Timers and separators are renderer concerns; core contains neither.

### TextInput

`{"text_input": {"default_value":"hello", "placeholder":"Type here", "editable":true, "max_length_utf16":100, "change_text":true, "submit":true}}` creates a single-line leaf (v10). Root and View accept TextInput children; Text and TextInput do not. Inputs share the common props the props table in [Identities and content](#identities-and-content) marks for TextInput. `focusable` defaults to true (explicit false opts out). Scroll/list props are unsupported. The surface paints the live text (or the placeholder while it is empty), the selection and the caret, and edits natively on the main thread with no JS round trip. The field's look is in [text input](gpui/components/text-input.md).

- `default_value`: string, default empty. Initializes the core node's owned `editing::EditState` once, with a caret at EOF and edit revision zero. Later patches are validated but ignored, including reset. The prop is never the live buffer. Remount to reinitialize.
- `value`: string, optional. Present on create, it makes the input **controlled** (v13; see [Controlled TextInput](#controlled-textinput)) and initializes the edit state exactly as `default_value` would: that text, a caret at EOF, edit revision zero. It obeys the same string rules as `default_value` and is retained, like it, as historical declaration data that is never the live buffer.
- `placeholder`: string, default empty; patchable. Initial text (`default_value` or `value`) and placeholder reject CR, U+2028 and U+2029, and also LF in single-line mode, lone surrogates and strings over `MAX_TEXT_BYTES` UTF-8 bytes. The JS `TextInput` never sends one: it normalizes them as native typing does (see the JS contract below) and throws at render for text over `MAX_TEXT_BYTES` once normalized.
- `multiline` (v21): optional exact object `{"enter":"newline","min_lines":1,"max_lines":5}`. Presence selects creation-fixed multiline mode; absence selects single-line. `enter` defaults to `"newline"` and also accepts `"submit"`. `min_lines` defaults to 1; `max_lines` is optional (unbounded when absent). Both counts are integers in 1..=10,000 (`MAX_MULTILINE_LINES`); minimum above maximum is a decode failure. Boolean `multiline` and unknown object keys fail decode. On a mounted multiline input, `{"set":…}` replaces the complete config and invalidates layout without changing live text, selection or edit revision. Reset is `input_mode`; on single-line inputs any non-keep multiline patch is `input_mode`. Remount to switch modes. LF counts as one UTF-16 unit; line count itself has no extra cap beyond the existing byte limit. Controlled revisions, selections, events and byte budgets are the same in both modes.
- `combobox` (v44): optional exact object `{list?: NodeId, button?: NodeId}`. Both IDs decode by range only; dangling and self links and `{}` are legal. Null, arrays, unknown keys and wrong types fail decode. Single-line only: a create with `multiline`, or any non-keep combobox patch on a multiline input, returns `input_mode`. Keep preserves it, reset removes it, set replaces it. A real change sets `NodeChange::input`; equal values set nothing. Rollback restores the declaration. Native behaviour of the links is in [combobox](gpui/components/combobox.md).
- `editable`: boolean, default true; reset restores true. Read-only inputs remain focusable. The JS `TextInput` (and the `SearchField` and `ComboBox` built on it) throws `TypeError("editable must be a boolean")` at render for any other value, `null` included, so it never sends one native would refuse.
- `secure` (v69): boolean, default false; reset restores false. The text is a secret, such as a password. Single-line only: `multiline`, `combobox` and a true `secure` exclude each other. A create that declares two of them, or a patch that would leave two, returns `input_mode`; one patch may trade `combobox` for `secure`. Setting it on a mounted input keeps the text, selection, revision and undo history. The live text stays in the edit state and reaches the app in `change_text`, as for any input. Word moves and deletions become the one-grapheme command in their direction (see single-line native editing). Native paints one bullet per grapheme cluster, marked text included, the character `NSSecureTextField` draws in the same font (U+2022 off macOS), and places the caret, the selection, clicks and scrolling on the bullets; the placeholder is shown as written. Copy and Cut do nothing, from the keys and from the Edit menu, whose two items are off. The platform text handler answers ranges and bounds as for any input and gives no text. A toggle repaints with the same text and selection and ends a composition in progress, whose marked text stays in the value. While such an editable input is the focus of the key window, native holds the system's secure event input and offers Roman input sources only. [Text input](gpui/components/text-input.md#secure-input) has the rules. The JS `TextInput` sends it for a truthy `secureTextEntry` ([password fields](host-apis.md#password-and-key-fields)), throws a TypeError at render when that comes with `multiline`, and sends no `secure` from any other prop; `SearchField` and `ComboBox` never send it. [PWD-1](decisions/PWD-1.md) has the whole feature.
- `frame` (v69): boolean, default false; reset restores false. Native draws the Mac's text-field frame, by filling what the effective style (`style` and its active overlays) leaves unset: `background` (light 255, dark 30), `border_color` (light 243, dark 40), `border_width` 1, `border_radius` 6.375, `padding` 3 above and below and 5 at the sides, and, when no `font_size` is set, `font_size` 13 and `line_height` 16. One line of text then makes the field 24 points tall. A field that is set wins, each of them on its own. While the input declares `accessibility.state.disabled` and no `color`, its value and placeholder are the label ink at 63/255. It goes with `multiline`, `combobox` and `secure`, and a change repaints and lays out again without touching the text. Native does not judge whether the style has a box of its own: the JS `TextInput` sends `frame` when the normalized `style` sets none of `background`, `border_color`, `border_width` and `border_radius`, at any value, and patches it in the commit that changes that. `SearchField` and `ComboBox` draw their own bezel and never send it ([HUE-1](decisions/HUE-1.md)).
- `max_length_utf16`: optional integer in 0..=1,048,576, counted in UTF-16 code units (a surrogate pair is two). Like a browser `maxlength`, it bounds only what the _user_ adds: typing, paste, composition, and an undo or redo that re-inserts text. Text the app sets may be longer. Native accepts it and the field shows it unchanged: initial text (`default_value` or `value`) at creation, and `set_input_state` text, such as an app that formats a typed `1234` as `1,234` under a limit of 4 or uppercases `ß` to `SS`. A patch that lowers the limit below the live text succeeds and keeps that text unchanged (no truncation, no error, no edit revision), because the user may have typed past the new limit before JS saw the edit. Whenever the live text is over the limit, deletions are always allowed, and an edit that inserts text is refused unless its result fits the limit. Reset removes the limit. Only an oversized limit returns `input_text`. The JS `TextInput` throws at render for a `maxLength` that is not an integer in 0..=1,048,576 (`Infinity` included), so it never sends one native would refuse.
- `change_text`, `submit`: boolean subscription flags, default false; patch/reset like press. The public TS handlers are `onChangeText(text, {revision, selection, composing})` and `onSubmit()`. The `change_text` and `submit` event shapes and their delivery are in [Events](#events).
- **Mode is fixed at creation.** A create with `value` and a non-empty `default_value` returns `input_mode`; an empty `default_value` is its default and equals absence, so it never conflicts (serialized declarations always carry `default_value`, possibly empty). On a mounted input any `value` patch other than `"keep"` returns `input_mode`, in either mode, and so does a `default_value` set to a non-empty string on a controlled input. Later controlled values travel only as `set_input_state`. Remount to switch modes.
- Input props use the normal keep/reset/set patch format. Input-only fields on other kinds return `kind`. A malformed later op restores input props, edit constraints, byte accounting and all earlier mutations.
- `Tree::edit_state(id)` borrows the live native buffer for an input or returns None for other/missing nodes, including after destruction. `Tree::edit_input(id, EditCommand)` is the single native edit path (keys, the platform text handler and pointer selection all use it or `Tree::set_selection`); it is not reachable from the protocol and never changes the tree revision.
- **Single-line native editing:** the focused input takes text and input-method composition through the platform text handler. Backspace and Delete remove whole grapheme clusters; Left/Right move by grapheme (Shift extends); Home/End and Cmd+Left/Right go to the line ends; Cmd+A selects all; a primary press places the caret and a drag or Shift+press extends the selection. Enter posts `submit` (when subscribed) and never inserts a newline; Tab traverses focus and never inserts a tab. Cmd+C copies a nonempty selection; Cmd+X copies then deletes it (read-only fields still copy); Cmd+V pastes plain text. Empty selections leave the clipboard unchanged. Option+Left/Right move by Unicode UAX #29 word segments, skipping whitespace and ASCII punctuation-only segments as macOS text fields do (`alpha, beta` stops at 0, 5 and 11; embedded periods, apostrophes and underscores stay inside a word; a colon or `+` splits words); ideographs and emoji keep UAX #29 stops, which differ from AppKit's dictionary-based boundaries; Shift extends from the anchor. Targets snap outward to grapheme boundaries even when a platform selection lies inside a cluster. Option+Backspace/Delete delete the selection, else to the preceding segment start/following segment end; Cmd+Backspace deletes the selection, else to line start. On a `secure` input (v69) Option+Left/Right and Option+Backspace/Delete act as Left/Right and Backspace/Delete, undo grouping included, so no key shows where the words of the hidden text end, and Cmd+C and Cmd+X change neither the clipboard nor the text. Every deletion uses the validated replacement path. Control and Function combinations, Option+printable keys (including dead keys), and other unhandled shortcuts retain platform routing. Handled commands stop GPUI propagation, while the existing JS key-event routing stays unchanged.
- **Multiline native editing:** a multiline input keeps every single-line key above except these, which follow the wrapped rows the user sees. Up/Down move one visual row and keep the horizontal goal position across short rows until the next edit, click or JS acknowledgement; Up on the first row goes to the text start and Down on the last row to the text end. Page Up/Down move the caret by the visible height less one row and scroll the input by the same amount. Home/End and Cmd+Left/Right go to the visual row's edges (End at a soft wrap leaves the caret at the end of the upper row); Cmd+Up/Down go to the text ends; Option+Up/Down go to paragraph starts/ends; Shift extends each. Cmd+Backspace deletes the selection, else back to the visual row start, and does nothing at a row start (including immediately after LF). Enter follows `enter`: `newline` inserts LF on Enter, Shift+Enter and Option+Enter; `submit` posts `submit` on Enter and inserts LF on Shift+Enter and Option+Enter; Cmd+Enter posts `submit` in both modes. LF goes through the validated replacement path, so a read-only input inserts nothing. A click past a wrapped row's end puts the caret on that row; a drag above or below the field selects into the scrolled-away rows at that distance and reveals the selection end on each pointer move; there is no timed autoscroll while the pointer stays still.
- **Undo/redo:** Cmd+Z and Shift+Cmd+Z restore native text and the transaction's before/after selection through the normal validated edit path, advancing the edit revision and posting `change_text` when state changes. Both shortcuts stop propagation even with empty history. Read-only inputs refuse them. A redo that inserts text beyond a since-lowered length limit is refused whole and remains available. New native text edits clear redo; copy, refused edits and selection-only commands add no history.
- **History grouping and bounds:** adjacent typing at an advancing caret, backward deletions and forward deletions group separately, without clocks. Selection changes, caret commands, direction changes, focus changes, paste, cut, word/line deletion and composition boundaries close groups. Composition preedit through commit/unmark is one undo unit; an empty implicit marked replacement or explicit native cancellation restores the original text and selection. History stores replacement deltas, at most 256 entries across undo/redo and 1 MiB of string payload, dropping oldest undo units first (an oversized unit is not retained). A separate reserved 1 MiB composition baseline makes the total history string budget 2 MiB per field; entry metadata is bounded by the entry count. Accepted differing JS text is a history barrier; exact echoes preserve history. Accepted JS selection changes close grouping; batch rollback restores history too.
- **Clipboard limits:** only string entries are pasted, concatenated in clipboard order. Their total raw UTF-8 size must fit `MAX_TEXT_BYTES` before Dekto allocates a concatenated/normalized insertion (platform clipboard acquisition itself is outside that bound). In single-line mode CRLF becomes one space; CR, LF, U+2028 and U+2029 each become one space. In multiline mode CRLF becomes one LF; CR, U+2028 and U+2029 each become LF, and LF stays LF. Typing and IME insertions use the same normalization. The entire paste is refused when the resulting text exceeds the byte, tree or UTF-16 limits, matching typed text; no partial grapheme or surrogate truncation occurs.
- **Commands during composition:** AppKit/IME retains its existing first refusal. Only commands forwarded into GPUI reach the dispatcher. Forwarded movement/selection/copy retains the mark; paste replaces the marked range before the selection and clears the mark; deletion uses the selection or requested movement range and clears the mark, exactly like existing native editing. A forwarded key that submits commits the marked text first, as a lost focus does: `change_text` with `composing: null` is posted before `submit`, and the platform session is discarded. So a `submit` never arrives while the input reports a composition. A forwarded Cmd+Z or Shift+Cmd+Z while marked text exists cancels the current preedit and preserves earlier undo units; AppKit may consume the key first. Headless command tests exercise this forwarded path, not AppKit candidate handling.
- **Rules held on every native route:** `editable: false` refuses every text change (selection and unmarking still work); `MAX_TEXT_BYTES` refuses an over-limit result atomically, and `max_length_utf16` refuses atomically any edit that inserts text (typing, paste, composition) and leaves the text over the limit, while an edit that inserts nothing (Backspace, Delete, an empty replacement or mark) is never refused by it; growth never exceeds the tree's combined text budget.
- **`change_text`** is posted after every native change of the text, selection or mark, and only when it changed and the input subscribes or is controlled.
- **Composition (macOS):** one platform focus serves every input, so whenever the input holding marked text stops being the routed input (focus moves by Tab, pointer or a commit; the input is hidden, detached, destroyed or made non-focusable) or a primary press lands anywhere, its marked text is first committed as plain text in that input (its `change_text` with `composing: null` is posted, after the focus events of a commit that caused it), then the platform input-method session is discarded. Until that discard has run, input-method set/commit/unmark callbacks are dropped, so the old composition never reaches another input. A press then places the caret as usual; if the input method committed the text itself before the press, no discard is needed. Window deactivation leaves composition to the platform. On other platforms the commit happens and there is no session to discard.
- **Platform text geometry:** between an edit and the next paint, range queries use the last painted shaping, map UTF-16 ranges onto that text and clamp the rectangle into its content box. The next focused paint invalidates character coordinates when shaping, scroll, placement or caret geometry changes. Before the first recording, an unknown content box yields no geometry.
- **Marked text** is underlined: one logical pixel in the text colour along the bottom of the line box, exactly under the marked range.
- `NodeChange::input` flags changes to the input declaration independently of common style/focus invalidations. `NodeChange::input_reply` reports a `set_input_state` reply (see below); it is the only flag that marks a change of live edit state made by a batch.

### Controlled TextInput

A controlled input's live text is still native: Rust edits it, echoes keystrokes immediately and never waits for JS. JS's `value` is a _request_ computed against the last native state JS observed, identified by the field's edit revision (the `revision` of `change_text`, never the tree revision).

`{"op":"set_input_state","id":ID,"expected_revision":N,"text":T,"selection":{"anchor":A,"head":H}}` is an ordered op in the normal commit batch, so it is atomic with the rest of the commit.

- **Decode (both languages).** Exact object. `id` and `expected_revision` are required; `expected_revision` is an integer in 0..=2^53−1. `text` (string) and `selection` (exact `{anchor, head}` object of integers in 0..=2^53−1) are optional, absent never null, and at least one is present. `text` obeys the per-string, batch-text and lone-surrogate rules of raw strings.
- **Target.** A live TextInput created with `value`. Missing → `missing`; another kind (root included) → `kind`; an uncontrolled input → `input_mode`.
- **Request rules, checked before the revision comparison**, so whether a batch fails never depends on how far native editing has advanced: `text` rejects CR, U+2028 and U+2029, and also LF in single-line mode (`input_text`), and it rejects text over `MAX_TEXT_BYTES` (`limit`, `text_bytes`). Text over the input's `max_length_utf16` is accepted, whether the limit was set before or lowered below the live text, because that limit bounds only what the user adds (see `max_length_utf16` above). At most one `set_input_state` per input per batch: a second, even an echo or stale one, returns `input_revision`, because its expected revision could only name a state produced inside the batch, which JS has never observed. This also bounds the selection scans of one batch by the retained text budget.
- **`expected_revision` ahead of the input's revision** → `input_revision`; the batch rolls back.
- **Stale (`expected_revision` behind)** → a successful semantic no-op. Nothing changes and the selection is not validated (it was computed against text JS no longer sees). The input is flagged for a **resync** reply. Example: JS saw revision 10 `a`; native typing reached revision 12 `abc`; a request `A` expected 10 cannot erase `bc`; JS learns revision 12 and may request a transformation against it.
- **Current (`expected_revision` equal):**
  - The selection, when present, is validated against the _resulting_ text (`text` when present, else the current text): each endpoint at most its UTF-16 length and not inside a surrogate pair, else `input_text`. `head < anchor` is a valid backward selection. An absent selection with changed text becomes a caret at EOF; with unchanged text the selection is kept.
  - **Exact echo** (resulting text and selection equal the current ones) → no-op: the revision does not advance, the mark is kept, no reply is owed.
  - **Composition active** (marked text present) and the request would change text or selection → no-op flagged for a **resync**, so the preedit is never torn down. JS reasserts against the revision posted when composition ends.
  - Otherwise the text and selection are replaced atomically (there is no mark to clear), live text bytes are charged to `total_text_bytes` (`limit` when exceeded), the edit revision advances exactly once, and the input is flagged for an **acknowledgement** reply. If the revision is already 2^53−1 the request returns `input_revision`. `editable: false` does not refuse requests: it governs native edits only.
- **Atomicity.** Accepted requests are journaled: a later invalid op restores text, selection, revision, mark and byte accounting, and no reply is reported. A stale request does not invalidate sibling ops.
- **Replies.** After an accepted batch each flagged live input has one `NodeChange::input_reply`: `Ack` or `Resync`. It is reported for inputs created in the same batch too (their `created` change carries it), and not for inputs destroyed later in the batch. For each reply native posts one `change_text` snapshot of the input's current state with `sync: true`, whether or not the input subscribes `change_text`. A controlled input also posts every native edit snapshot regardless of `change_text`, because JS needs each revision to compute requests. `Ack` also means the live edit state changed, so derived text layout must be refreshed.
- **JS contract (wrapper).** Normalize the value before comparison or requests, as native normalizes typing and paste: each lone surrogate becomes U+FFFD; in multiline mode CRLF becomes one LF and CR, U+2028 and U+2029 each become LF; in single-line mode CRLF becomes one space and CR, LF, U+2028 and U+2029 each become one space. `default_value` and `placeholder` are normalized the same way. Memoize per distinct string so unchanged values incur no normalization scan; an app that keeps half an emoji or a line break in its state then compares equal to native's text after one request and never loops. A `sync: true` snapshot updates the wrapper's native text and revision and never calls `onChangeText`. After any snapshot and in every commit the wrapper compares its `value` prop with the native text and, if they differ and no composition is reported, sends one `set_input_state` against the last reported revision, unless it already sent one against that revision: every request that changes state is answered by a snapshot with a later revision, so a second request against the same revision could only be stale. It never predicts a revision a snapshot has not reported. The request carries `value` as `text` and a `selection` mapped from the last reported native selection, so a transform or a rejected keystroke does not move the caret to the end: the wrapper finds the common UTF-16 prefix and suffix of native text and `value`, without overlap (their combined length is at most the shorter text length). An endpoint at or after the native suffix boundary keeps its distance from the end; otherwise, an endpoint within the nonempty prefix (including its end boundary) keeps its offset; any endpoint in the changed middle maps to the end of the new middle. The suffix takes precedence at an empty middle, so a rejected deletion restores the caret after the restored text. This also maps an empty native text to the end of `value`. Each mapped endpoint moves back to the start of a surrogate pair it would split. Direction is kept. The request travels in a React commit's batch: when the application's state did not change (the parent ignored the keystroke), the `TextInput` component re-renders itself so the commit exists. Within that batch the request precedes a patch that lowers `max_length_utf16` and follows one that raises or removes it. Native accepts request text over either limit, so this order no longer decides whether the request applies; the reconciler fixture `text-input-controlled` pins it.
- **Replies in post order.** Native posts the replies of a batch right after applying it, before the focus events (a blur of a now hidden input) that batch causes and before any composition commit it forces.

## File drops

Native resolves the drop target, applies its overlay and builds the payload. The
native behaviour is in [file drop](gpui/components/file-drop.md).

- View-only `drop` is exactly `{"files":true}`. Empty objects, false, null,
  arrays and unknown keys fail decode. It uses keep/reset/set patches; reset
  removes interest. A real change sets `NodeChange::press` (hit regions).
  Non-View creates reject the key; non-keep patches on non-Views, Raw or roots fail
  with `kind`. Equal and net-zero updates leave flags clear; failed batches restore
  declarations and flags atomically.
- View-only `drop_style` styles the resolved target (see [Style overlays](#style-overlays)).
- An Image can show a dropped file through its `{"dropped":HANDLE}` source (see [Image](#image)).
- List reordering is the other drag-and-drop outcome (see [Reordering](#reordering)).

A drop posts one ordered, discrete `drop_files` event to the receiving View:

```json
{
  "node": 65536,
  "kind": "drop_files",
  "x": 120,
  "y": 44,
  "files": [{ "name": "photo.jpg", "handle": 7, "path": null }],
  "total": 1,
  "priority": "discrete"
}
```

Coordinates have the context-menu point bounds (finite, magnitude <= 16777216). There
are 0..256 entries (`MAX_DROP_FILES`); each name is 1..1024 UTF-8 bytes
(`MAX_DROP_NAME_BYTES`), without slash or NUL. Handles are integers in 1..4294967295.
Each required `path` is null or an absolute, NUL-free path of at most 4096 UTF-8 bytes
(`MAX_DROP_PATH_BYTES`). The sum of name and non-null path bytes is at most 262144
(`MAX_DROP_BYTES`). `total` is a u32 at least the entry count, including files omitted
by native caps. Native admits entries in pasteboard order until the next would exceed a
cap; empty entries with a positive total are legal. Event payload byte accounting
charges all name and path bytes. Decode and queue rules are under [Events](#events).

The native packager policy (`HostApiPolicy`, see
[Policy, rates and errors](#policy-rates-and-errors)) has `file_drops=true` and
`reveal_dropped_paths=false` by default. The first gates file-drop targets,
styles and events; the second alone permits non-null paths. OTA bundles cannot
change these grants. Only names and opaque handles reach JS by default. A dropped
file's bytes reach JS only when the bundle reads its handle through `Files` (host
interface 9, [DLG-1](decisions/DLG-1.md)), read only, under the same `file_drops` grant;
no size or kind is exposed. A native session holds at most 4096 live file handles
(`MAX_FILE_HANDLES`; `MAX_DROP_HANDLES` is the same number), shared with picked files,
save targets and folder listings, evicting whole groups (a drop, a pick, a save target, a
listing) oldest-first ([Open and save dialogs and files](#open-and-save-dialogs-and-files)).

## Host services

Alert, Clipboard and Linking are imperative host services, independent of Batch, Op,
Event and tree revision, and so are open and save dialogs, file access and notifications
(host interface 9). They emit no commit, batch, revision or node event. Every Alert,
Clipboard and Linking request names the sole native startup root as `root`. Native
rejects such a request with any other root, or when more than one native root exists.
Window roots that `open_window` opened are not native roots: those requests never name
one, and an alert is a sheet on the main window ([Windows](#windows)). A dialog request
names the startup root or a window root, and its panel is a sheet on the window that
draws that root; a file call names a file handle and no root, and a notification call
names neither ([host.md](host.md#notifications-host-interface-9)). Exact-object/key
policy follows batches. Undefined is never a request payload. No request IDs cross JS:
native `AlertRequestId`, `ClipboardRequestId`, `LinkRequestId` and `DialogRequestId`
tokens are monotonic, never wrap, and have distinct identity spaces, separate from each
other and from node IDs. The Alert, Clipboard, Linking and dialog families each have one
outstanding operation, including completion waiting for JS; file access allows
`MAX_FILE_CALLS` (8) calls in flight per session, and notifications have their own
bound. The host functions, admission, slots, Promise scheduling and ordering against
node events are in [host.md](host.md); the app-facing `Alert`, `Clipboard`, `Linking`,
`Dialogs`, `Files` and `Notifications` APIs are in [host-apis.md](host-apis.md).

### Alert

The Alert service is `__dekto.alert`, present since host interface 2. The exact request is
`{root:ID,title:STRING,message?:STRING,buttons:[{text:STRING,style?:"default"|"cancel"|"destructive"}],level:"info"|"warning"|"critical",preferred?:INTEGER}`.
It has 1–3 buttons (at most one cancel). `preferred` is the zero-based index of the button
Return answers; one past the last button, or of a cancel or destructive button, is refused
([HUE-1](decisions/HUE-1.md)). Title/message/label
limits are 4096/16384/256 UTF-8 bytes, and the combined payload is bounded at 21248
bytes before display-string copying. Empty message is absent; title or message must be
nonempty. NUL/lone surrogates and CR/LF in labels are rejected.

A second alert while one is outstanding throws Busy synchronously. Owned AlertResult is
button(index) or dismissed(window_closed/native_cancelled); AlertServiceError is
invalid_button/submission, represented by a rejected JS Error's stable code. Alert
replies occupy a dedicated reliable slot outside EventLog. Fatal/shutdown wins.
Completion runs as a later JS task and can overtake queued input, but it has no ordering
fence against node events: an Event posted after a ready completion may run first
([host.md](host.md), Tasks and ordering). Ordering within EventLog is unchanged.

### Clipboard

Clipboard requests are exactly `{root,op:"get_string"}` or
`{root,op:"set_string",text}`. Get resolves a string and set resolves undefined.

Clipboard text is at most 1048576 UTF-8 bytes, permits NUL/CR/LF and valid Unicode,
and rejects lone surrogates before copying. No coercion, truncation, rich text,
image or synthesized path support. Read remains unavailable even with a native grant:
no bounded AppKit read was established, so a granted get rejects `unavailable`. A future
bounded backend must reject invalid UTF-8 rather than replace it. Native Edit commands
remain independent of these grants.

### Linking

Linking requests are exactly `{root,op:"open_url"|"can_open_url",url}`. Open resolves
undefined and can-open resolves boolean.

URLs are primitive strings of 1..8192 UTF-8 bytes, with no lone surrogates,
NUL, literal whitespace, C0/C1 controls, backslashes, malformed percent escapes or
percent-encoded C0/DEL. No double decoding. Require an absolute scheme; HTTP(S)
requires a nonempty host and forbids credentials. Mailto is address-only, nonempty,
without query or fragment. The core wire validator (`validate_url`) is a lexical
admission check; `check_url` then applies the closed grammar below and the policy.

The closed grammar accepts ASCII DNS labels (1..63 alphanumeric/hyphen
bytes, no edge hyphens, at most 253 bytes excluding an optional trailing dot),
canonical dotted IPv4 or bracketed IPv6 without a zone identifier. Numeric-ending
(including hexadecimal) hosts must parse as canonical IPv4. An explicit port is decimal
in 0..65535 and cannot be empty. HTTP(S) tails use RFC 3986 ASCII
unreserved/sub-delimiter characters, plus `:`, `@`, `/`, `%`, `?` and at most one `#`;
escapes remain encoded. Unicode hosts/paths must be supplied as ASCII IDNA/percent-encoded
URI text. Mailto accepts one ASCII dot-atom local part and a DNS/IPv4 domain, with no
percent escapes, address lists, quoted local parts, headers, query or fragment. The local
part uses ASCII letters, digits and `!$&'*+-/=_~.` only (no `` ` { | } ^ ``) and cannot
start with `//`, so the platform URL parser never rewrites an accepted address. Scheme
matching is ASCII case-insensitive; host case and the exact checked input are preserved.

The macOS adapter parses the exact checked string into the `NSURL` it dispatches, and
rejects it with `invalid_argument` when Foundation reads its string, scheme, host or
port differently, or finds credentials or a base URL.

### Open and save dialogs and files

The dialog service is `__dekto.dialog` and file access is `__dekto.files`, both since
host interface 9 ([DLG-1](decisions/DLG-1.md)). A dialog request is exactly
`{root,op:"open",files,folders,multiple,types,message?,buttonLabel?,writable}` or
`{root,op:"save",defaultName?,types,message?,buttonLabel?}`. Open resolves the picks,
`[{handle,name,kind:"file"|"directory",path}]` in the panel's order, save resolves
`{handle,name,path}`, and both resolve null when the person cancels. A file call is
exactly `{op:"read",handle,text:BOOLEAN}`, `{op:"write",handle,text:STRING}`,
`{op:"write",handle,bytes:Uint8Array}` or `{op:"list",handle}`; a list resolves
`{entries,total}` with entries shaped as picks. Handles are the [file drop](#file-drops)
handles: one table per session, whose entries carry read, write and list rights by origin,
and `path` is null unless native grants `reveal_picked_paths`.

Types are file extensions of 1–32 ASCII bytes (`MAX_DIALOG_TYPE_BYTES`) matching
`[A-Za-z0-9][A-Za-z0-9_+-]*`, at most 64 (`MAX_DIALOG_TYPES`). A message is at most 4096
UTF-8 bytes (`MAX_DIALOG_MESSAGE_BYTES`), a button label 1–256 without CR, LF or NUL
(`MAX_DIALOG_LABEL_BYTES`), a default name 1–255 without `/` or NUL and not starting with
`.` (`MAX_DIALOG_NAME_BYTES`). A result holds at most 256 picks (`MAX_PICKED_FILES`) and
262144 name and path bytes (`MAX_PICK_BYTES`). A read or write is at most 16 MiB
(`MAX_FILE_READ_BYTES`, `MAX_FILE_WRITE_BYTES`), a listing admits at most 1024 entries
(`MAX_LIST_ENTRIES`) while its `total` counts all, and a session has at most
`MAX_FILE_CALLS` (8) file calls in flight and `MAX_FILE_HANDLES` (4096) live handles.
These are `dekto_core::files` constants. The decoders and the runner's file worker are in
[host.md](host.md#dialogs-host-interface-9) and [host.md](host.md#files-host-interface-9);
the panels in [file dialog](gpui/components/file-dialog.md).

### Policy, rates and errors

Native `HostApiPolicy` is launcher configuration, never a commit prop or a JS API. It
defaults to read_clipboard=false, write_clipboard=true and HTTPS only; HTTP/mailto need
explicit native grants. Its `notifications` grant (default true,
[NTF-1](decisions/NTF-1.md)) answers every notification call as outside a `.app` when
false. Its `file_drops` and `reveal_dropped_paths` grants are under
[File drops](#file-drops). `file_dialogs` (default true) permits open and save dialogs;
`reveal_picked_paths` (default false) alone permits non-null paths in picks, save targets
and listings. File/javascript/data/custom schemes are always denied.
Syntactically valid denied can-open resolves false without OS probing; open rejects
denied. Invalid syntax/type/size rejects. A missing backend rejects with unavailable;
OS refusal rejects open_failed. Open success means OS acceptance, never page load.
Clipboard write success means best-effort submission, never persistence.

Stable own Error.code values are invalid_argument, too_large, invalid_utf8, busy,
rate_limited, not_ready, invalid_root, reentrant, stopped, window_closed, unavailable,
permission_denied, submission, open_failed, token_exhausted and denied
(`HostApiError::code`; meanings in [host-apis.md](host-apis.md)). Open and save dialogs
and `Files` (host interface 9, [DLG-1](decisions/DLG-1.md)) add three: not_found (the
file handle is unknown or evicted, or its file or folder is gone), not_a_file (a read or
write of a folder or special file, a write that found a symlink at the file's name, or a
list of a file, or of a folder since replaced by a file or special file) and io_failed
(any other OS error, or a lost native answer; its message names the OS error kind, for
example `host API: io_failed (permission denied)`, never the path). Notifications (host
interface 9, [NTF-1](decisions/NTF-1.md)) add two: not_allowed (a post while the person
has not allowed notifications, or macOS refused this app) and notification_failed (macOS
refused an allowed call for another reason, or native lost the call's reply). Native
module calls
(host interface 5) add no_module, module_failed (whose Error also carries the module's own
code as `reason`) and module_crashed
([host.md](host.md#native-modules-host-interface-5)). Key-value storage adds
storage_full, defined in dekto-js beside the module codes
([host.md](host.md#key-value-storage-host-interface-7)). `fetch` (host interface 7)
rejects with a TypeError whose code is one of `dekto_core::http::HttpError::code`'s:
timeout, connect, tls, certificate, protocol, redirect, too_large, denied, busy,
stopped, reentrant, token_exhausted, unavailable, invalid_argument and crashed;
`blob()` and `formData()` reject with unsupported
([host-apis.md](host-apis.md#errors)). Messages are bounded
and generic and never include URL or clipboard contents. Native completion rejects
stale/duplicate IDs, mismatched result kinds and oversize text with typed reply errors
(`HostApiReplyError`).

Policy and rate checks precede native copies/OS work. Clipboard and can-open each allow
10 admissions/second, burst 2 (`HOST_API_QUERY_RATE`, `HOST_API_QUERY_BURST`); open
allows 1/second, burst 1 (`HOST_API_OPEN_RATE`, `HOST_API_OPEN_BURST`), at most 60
accepted opens/session (`MAX_SESSION_URL_OPENS`). Busy, invalid, denied and lifecycle
failures consume no admission tokens; admitted OS failures do. Native clocks own token
buckets; open session caps are rechecked at execution.

## Ordered operations

A Batch is `{"version":69,"ops":[]}`. Both fields are required.

| Op                 | Exact example                                                                                              | Semantics                                                                                                              |
| ------------------ | ---------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| create             | `{"op":"create","id":65536,"kind":{"text":{}}}`                                                            | Allocate detached content                                                                                              |
| patch              | `{"op":"patch","id":65536,"props":{"press":{"set":true}}}`                                                 | Replace/reset/keep view or text props                                                                                  |
| text               | `{"op":"text","id":65537,"text":"1"}`                                                                      | Replace a raw string (JS repairs and refuses it as at create, see Raw text)                                            |
| append_text        | `{"op":"append_text","id":65537,"text":"1"}`                                                               | Add to the end of a raw string (v69, see Raw text)                                                                     |
| append             | `{"op":"append","parent":0,"child":65536}`                                                                 | Attach detached child at end                                                                                           |
| insert             | `{"op":"insert","parent":0,"child":65536,"before":65538}`                                                  | Attach before a current direct child                                                                                   |
| remove             | `{"op":"remove","parent":0,"child":65536}`                                                                 | Detach a direct child, retaining descendants                                                                           |
| destroy            | `{"op":"destroy","id":65536}`                                                                              | Iteratively retire detached non-root subtree                                                                           |
| menu_bar           | `{"op":"menu_bar","root":0,"menu":null}`                                                                   | Replace a root's menu declaration or restore defaults (see [Menu bars](#menu-bars-and-window-declarations))            |
| status_items       | `{"op":"status_items","root":0,"items":[]}`                                                                | Replace the app's status items (see [Status items](#status-items))                                                     |
| window             | `{"op":"window","root":0,"title":"Notes","edited":false}`                                                  | Replace a root's window declaration (see [Menu bars](#menu-bars-and-window-declarations))                              |
| open_window        | `{"op":"open_window","root":1,"window":{"width":480,"height":360}}`                                        | Open a window root beside the startup window (see [Windows](#windows))                                                 |
| close_window       | `{"op":"close_window","root":1}`                                                                           | Close an empty window root `open_window` opened (see [Windows](#windows))                                              |
| scroll_list        | `{"op":"scroll_list","id":65536,"end":true}`                                                               | Request one native movement of a list or scrolling View (see [Scroll requests](#scroll-requests))                      |
| focus              | `{"op":"focus","id":65536,"focused":true}`                                                                 | Request focus for an element, or drop it if that element has it                                                        |
| list_rows          | `{"op":"list_rows","id":65536,"revision":0,"count":0,"mounted":[]}`                                        | Declare logical rows and mounted indices of a windowed or selectable list (see [Windowed lists](#windowed-lists))      |
| set_list_selection | `{"op":"set_list_selection","id":65536,"expected_revision":0,"ranges":[]}`                                 | Conditionally replace selection in the final logical row space (see [Selection](#selection))                           |
| set_split_pane     | `{"op":"set_split_pane","id":65540,"size":320}`                                                            | Command a pane's live size, collapsed state or both (see [Split views](#split-views))                                  |
| set_stepper_value  | `{"op":"set_stepper_value","id":65536,"expected_revision":3,"value":7}`                                    | Conditionally replace a controlled Stepper value (see [Stepper](#stepper))                                             |
| set_slider_value   | `{"op":"set_slider_value","id":65536,"expected_revision":3,"value":0.5}`                                   | Conditionally replace a controlled slider’s live value (see [Controlled Slider](#controlled-slider))                   |
| set_input_state    | `{"op":"set_input_state","id":65536,"expected_revision":3,"text":"abc","selection":{"anchor":3,"head":0}}` | Conditionally replace a controlled input's live text and selection (see [Controlled TextInput](#controlled-textinput)) |

- Execute in array order; referenced nodes must already exist at that point.
- Moves require remove then append/insert. Already-attached children are errors, even with the same parent.
- Later references to destroyed descendants fail.
- `scroll_list` is a one-shot request, at most one per target per batch. It is validated against the final tree of the batch and reported through `ChangeSet::list_scrolls`, never retained.
- `focus` (v69) is a one-shot request to focus the element `id` (`focused` true) or to blur it if it has focus (false). Both fields are required and `focused` is a boolean; anything else fails decode. The target must exist at the op (`missing`) and be an element with props, not a root or raw text (`kind`). A batch may hold any number, also for one target: accepted requests are reported through `ChangeSet::focuses` in op order, repeats included, for native to fold in that order into at most one focus change per window. A request whose target a later op of the batch destroys is dropped without an error. An element that cannot take focus (not focusable, hidden or detached) is no error either. The request is never retained, and a commit whose only content is one still sends a batch.

Initial mount example:

```json
{
  "version": 69,
  "ops": [
    { "op": "create", "id": 65536, "kind": { "text": {} } },
    { "op": "create", "id": 65537, "kind": { "raw": "0" } },
    { "op": "append", "parent": 65536, "child": 65537 },
    { "op": "append", "parent": 0, "child": 65536 }
  ]
}
```

## Events

| Message     | Exact example                                                                                                                                                                   |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Event       | `{"node":65536,"kind":"press","priority":"discrete"}`                                                                                                                           |
| Submit      | `{"node":65536,"kind":"submit","priority":"discrete"}`                                                                                                                          |
| Close ask   | `{"node":65536,"kind":"request_close","priority":"discrete"}`                                                                                                                   |
| Show        | `{"node":65536,"kind":"show","priority":"discrete"}`                                                                                                                            |
| Dismiss     | `{"node":65536,"kind":"dismiss","priority":"discrete"}`                                                                                                                         |
| Window key  | `{"node":1,"kind":"window_key","priority":"discrete"}`                                                                                                                          |
| Menu ask    | `{"node":65536,"kind":"context_menu","x":120.5,"y":44,"priority":"discrete"}`                                                                                                   |
| Focus       | `{"node":65536,"kind":"focus","priority":"discrete"}`                                                                                                                           |
| Blur        | `{"node":65536,"kind":"blur","priority":"discrete"}`                                                                                                                            |
| Key down    | `{"node":65536,"kind":"key_down","key":"enter","modifiers":{"control":false,"alt":false,"shift":false,"platform":false,"function":false},"repeat":false,"priority":"discrete"}` |
| Key up      | `{"node":65536,"kind":"key_up","key":"enter","modifiers":{"control":false,"alt":false,"shift":false,"platform":false,"function":false},"priority":"discrete"}`                  |
| List range  | `{"node":65536,"kind":"list_range","revision":0,"start":0,"end":512,"focus":null,"drag":null,"priority":"continuous"}`                                                          |
| Layout      | `{"node":65536,"kind":"layout_change","x":0,"y":0,"width":320,"height":48.5,"priority":"continuous"}`                                                                           |
| At end      | `{"node":65536,"kind":"at_end_change","at_end":false,"priority":"continuous"}`                                                                                                  |
| Change text | `{"node":65536,"kind":"change_text","text":"a😀","revision":9,"selection":{"anchor":3,"head":1},"composing":{"start":1,"end":3},"sync":false,"priority":"discrete"}`            |
| Reorder     | `{"node":65536,"kind":"reorder","row":65601,"from":3,"to":7,"input":"pointer","priority":"discrete"}`                                                                           |

Every event is `{node, kind, ...payload, priority}`. The kinds, with the section that
specifies each one:

| Kind                               | Payload fields                                                    | Specified in                                                            |
| ---------------------------------- | ----------------------------------------------------------------- | ----------------------------------------------------------------------- |
| `press`                            | none                                                              | [Events](#events)                                                       |
| `focus`, `blur`                    | none                                                              | [Focus and keyboard](#focus-and-keyboard)                               |
| `key_down`                         | `key`, `modifiers`, `repeat`                                      | [Focus and keyboard](#focus-and-keyboard)                               |
| `key_up`                           | `key`, `modifiers`                                                | [Focus and keyboard](#focus-and-keyboard)                               |
| `submit`                           | none                                                              | [Events](#events), [TextInput](#textinput)                              |
| `change_text`                      | `text`, `revision`, `selection`, `composing`, `sync`              | [Events](#events), [Controlled TextInput](#controlled-textinput)        |
| `request_close`, `show`, `dismiss` | none                                                              | [Events](#events), [Layers](#layers), [Windows](#windows)               |
| `window_key`                       | none                                                              | [Windows](#windows)                                                     |
| `context_menu`                     | `x`, `y`                                                          | [Events](#events)                                                       |
| `menu_select`                      | `item`                                                            | [Menu bars and window declarations](#menu-bars-and-window-declarations) |
| `list_range`                       | `revision`, `start`, `end`, `focus`, `drag`                       | [Windowed lists](#windowed-lists)                                       |
| `selection_change`                 | `revision`, `rows_revision`, `ranges`, `anchor`, `cursor`, `sync` | [Selection](#selection)                                                 |
| `row_action`                       | `row`, `index`                                                    | [Selection](#selection)                                                 |
| `reorder`                          | `row`, `from`, `to`, `input`                                      | [Events](#events), [Reordering](#reordering)                            |
| `disclosure`                       | `rows_revision`, `index`, `action`, `recursive`, `input`          | [Outlines](#outlines)                                                   |
| `split_change`                     | `panes`, `active`                                                 | [Split views](#split-views)                                             |
| `layout_change`                    | `x`, `y`, `width`, `height`                                       | [Events](#events)                                                       |
| `at_end_change`                    | `at_end`                                                          | [Events](#events)                                                       |
| `value_change`                     | `value`, `revision`, `sync`                                       | [Slider](#slider), [Stepper](#stepper)                                  |
| `slide_start`, `slide_end`         | none                                                              | [Slider](#slider)                                                       |
| `image_load_start`                 | `request`                                                         | [Image](#image)                                                         |
| `image_load`                       | `request`, `width`, `height`                                      | [Image](#image)                                                         |
| `image_error`                      | `request`, `code`                                                 | [Image](#image)                                                         |
| `drop_files`                       | `x`, `y`, `files`, `total`                                        | [File drops](#file-drops)                                               |
| `toolbar_overflow`                 | `items`                                                           | [Toolbars](#toolbars)                                                   |

- `EventKind::priority()` is the sole native priority table; Event has no independent priority field.
- Encoding derives priority; decoding rejects a contradictory priority.
- Priority classes are discrete, continuous and default. The [Event delivery](#event-delivery) table gives each kind's class.
- Future event variants own their payload data; press has no payload field.
- `change_text` is a full snapshot of a native editable field after a text, selection or composition change, or a reply to `set_input_state`. All five payload fields are required:
  - `text`: the complete field text, at most `MAX_TEXT_BYTES` (1,048,576) UTF-8 bytes, with no unpaired surrogate.
  - `revision`: the field's edit-state revision, an integer in 0..=2^53−1 (`MAX_EDIT_REVISION`). It is not the tree revision. Snapshots of one node never arrive with a decreasing revision.
  - `selection`: `{anchor, head}` in UTF-16 code units of `text`. `anchor == head` is a caret; `head < anchor` is a backward selection. Each endpoint is an integer no greater than the UTF-16 length of `text` and never falls inside a surrogate pair.
  - `composing`: the marked (input-method composition) range `{start, end}` in UTF-16 code units of `text`, or `null` when no composition is in progress. The field is required even when `null`. `start <= end`, `start == end` is an empty mark, and both ends obey the selection endpoint rules.
  - `sync`: boolean. `true` only for a `set_input_state` reply (acknowledgement or resync) that carries no native edit JS has not already been sent; JS then updates its revision bookkeeping and never calls the user's handler. Every native edit snapshot is `false`. A field is needed because JS cannot tell a reply from an edit by revision alone: a resync re-publishes a revision that may also be an undelivered native edit, and latest-value delivery may merge the two (see [Event delivery](#event-delivery)).
- Decoders in both languages reject a `change_text` with a missing or wrongly typed field (including a non-boolean `sync`), a `null` field other than `composing`, an extra field (including in `selection` or `composing`), an array in place of `selection` or `composing`, a fractional, negative or unsafe revision, oversize text, an unpaired surrogate, an out-of-range or pair-splitting selection endpoint, or a reversed, out-of-range or pair-splitting composing range.
- `change_text` is latest-value (see [Event delivery](#event-delivery)), so a handler may see revision 3 and then revision 7. The skipped states are not recoverable and need not be, because each snapshot is complete.
- Native emits press for a live interested View/Text on keyboard/pointer activation, and for a live interested TextInput on pointer activation only; no native bubbling.
- JS maps priority classes to its pinned reconciler constants and looks up latest committed handlers. TextInput `change_text` calls `onChangeText(text, {revision, selection, composing})` with the received metadata unchanged (the controlled-input wrapper skips the call for `sync: true`; see [Controlled TextInput](#controlled-textinput)); `submit` calls `onSubmit()`. Discrete handlers run with `flushSync` semantics, so their state updates commit before any later discrete handler runs, including when default-priority work is pending.
- JS discards events for destroyed/unmounted targets or absent handlers.
- Hover, pressed/focus style, animations, scrolling and virtualisation execute in Rust from declarative data. Hover and press-down produce no events (see [Hover, pressed and cursor](#hover-pressed-and-cursor)).
- Wheel and trackpad input scrolls on the main thread with no JS involvement: the innermost scroll container under the pointer that can still move along an axis takes the delta on that axis and passes the remainder to the next one out. Axes are independent. Line deltas are converted with GPUI's own `Window::line_height()`. Offsets stop at the edges; there is no rubber-banding. An indicator bar is drawn along each scroll axis whose content overflows; it has no hit region, so it cannot be dragged ([scroll indicators](gpui/components/scroll-indicator.md)).
- Future measure APIs read a published layout snapshot on JS, never synchronously enter the main thread. There is no native frame callback into JS.

Submit is an ordered, discrete, payload-free event. Decoders reject additional payload fields or contradictory priority. Enter on a focused TextInput with `submit: true` emits it, after the key-down for Enter. The delivery ordering rules below require preceding latest text snapshots to arrive before submit.

`request_close`, `show` and `dismiss` (v20) are ordered, discrete, payload-free events whose node is a layer View; `request_close` may also name a window root ([Windows](#windows)). Decoders reject additional payload fields or contradictory priority, as for submit. `request_close` asks the topmost blocking layer to close (the cancel keys under [Layers](#layers)). `show` reports that a modal or sheet finished appearing. `dismiss` reports that a modal or sheet whose `open` became false finished disappearing. Native posts `show` and `dismiss` as described under [Layers](#layers); `request_close` follows the cancel-key rule under [Layers](#layers).

`context_menu` (v24) is an ordered, discrete event whose node is a View or Text (inline spans included) with `context_menu: true`. Its payload is exactly `x` and `y`, the request point in window logical points: finite numbers of magnitude at most 2^24 (16,777,216), integral or fractional. Decoders in both languages reject a missing, `null`, non-numeric, non-finite or out-of-range coordinate, any extra field (including a `point` array in place of `x` and `y`) and a contradictory or missing priority. Native posts it on secondary-button press-down and on Control + primary press-down (the macOS secondary click). The target is the topmost hit region under the pointer with `context_menu`, walking down through regions without it (a pressable or hover-only node included) and stopping at an occluder, such as an open modal or a sticky header; within a paragraph the innermost interested span under the pointer comes before the paragraph itself. A node a commit has destroyed or stripped of `context_menu` since the last frame is passed over. The point is the pointer's window position. Such a press-down marks no press, so its release delivers nothing; it changes no pressed state, focus, caret or selection (a TextInput has no `context_menu` and passes the request to an interested ancestor), and commits no composition. With no interested target nothing is posted. While a popover is the topmost blocking layer its rules run first: a press-down outside its box posts `request_close` only and padding consumes it, while an interested node inside the layer, as inside a modal, gets `context_menu`. The AccessKit ShowContextMenu action is advertised and listened for only on nodes with `context_menu`, revalidated like every action (see [Accessibility](#accessibility)), and posts `context_menu` at the bottom-left corner of the box the latest frame painted the node with; a stale target, or one that frame did not paint, is a no-op.

`reorder` (v33) is an ordered, discrete event on the list View; its fields are specified under [Reordering](#reordering). `drop_files` (v33, see [File drops](#file-drops)) and `reorder` reject missing/extra fields, wrong types, unsafe/fractional numbers and contradictory priority. Neither event coalesces; a full ordered queue rejects it with `QueueFull` like press.

`layout_change` (v69) is a latest, continuous event whose node is a View, Text, TextInput or Image with `layout_change: true`. Its payload is exactly the element's border box relative to its parent's, in logical points: `x`, `y`, `width` and `height`, all required, finite and of magnitude at most 2^24, with `width` and `height` at least zero. `at_end_change` (v69) is a latest, continuous event whose node is a View with `at_end_change: true`. Its payload is exactly `at_end`, a required boolean: whether the View is at the end of its one scroll axis, or of its list's. Decoders in both languages reject a missing or extra field, `null`, a wrong type, an out-of-range number and a contradictory or missing priority. Neither has a `sync` flag: a newer value replaces an undelivered older one. Native posts `layout_change` after a drawn frame in which the element shows and its box, rounded to device pixels, is not the last one it posted; a larger number is posted as 2^24 ([when, and what a list row reports](gpui/components/layout-events.md)). It posts `at_end_change` after a frame that drew the View, when the answer differs from the last one it posted; JS takes a new View to be at its end, so a first answer is posted only when it is false. After a commit that voided the node's pending values, what had been posted counts as lost, and the next value is posted whatever it is ([when](gpui/components/scroll-view.md#telling-js-about-the-end)). JS runs `onLayout` for the one, with the frame as `nativeEvent.layout`, and a ScrollView's or a List's `onAtEndChange` for the other. It runs them also while the element or an ancestor is hidden, because native does not post a value again, and ignores an event whose element no longer declares the interest.

### Event delivery

`EventKind::delivery()` in `dekto-core` is the sole delivery table, next to `priority()`. Each kind has exactly one delivery class; no event chooses its own.

| Kind                                         | Delivery             | Priority   |
| -------------------------------------------- | -------------------- | ---------- |
| press, focus, blur, key_down, key_up, submit | ordered              | discrete   |
| change_text                                  | latest (`text`)      | discrete   |
| menu_select                                  | ordered              | discrete   |
| list_range                                   | latest (`range`)     | continuous |
| value_change                                 | latest (`value`)     | discrete   |
| slide_start, slide_end                       | ordered              | discrete   |
| request_close, show, dismiss                 | ordered              | discrete   |
| window_key                                   | ordered              | discrete   |
| context_menu                                 | ordered              | discrete   |
| image_load_start, image_load, image_error    | latest (`image`)     | default    |
| drop_files, reorder, row_action, disclosure  | ordered              | discrete   |
| toolbar_overflow                             | ordered              | discrete   |
| selection_change                             | latest (`selection`) | discrete   |
| split_change                                 | latest (`split`)     | continuous |
| layout_change                                | latest (`layout`)    | continuous |
| at_end_change                                | latest (`at_end`)    | continuous |

- **Ordered** events form one FIFO in post order, bounded by the transport's queue capacity. An ordered event refused at post is never delivered.
- **Latest** events are keyed by (node, channel). Only the newest value per key must reach JS; older values of the same key may be coalesced away. The newest value of a live key is never refused for capacity.
- **Coalescing `sync`.** When a newer `change_text` replaces an undelivered older one of the same node, the survivor carries the newer payload and `sync` true only if both were (`TextChange::coalesce`). A reply therefore never hides a native edit: a resync merged over an undelivered edit still calls `onChangeText`, with the latest text.

The following rules are normative for every transport between native and JS. Here a key's value is the payload of the latest event posted for that key.

1. Ordered events are delivered in post order. One refused at post is never delivered.
2. For every key K and every delivered ordered event D, the most recent K value JS received before D is the value K had when D was posted. If K had not been posted since its last delivery, JS has already seen that value.
3. After the queue drains, JS has received each live key's newest posted value.
4. Between two consecutive ordered events, latest values for different keys may arrive in any relative order. Intermediate values of one key may be skipped. A key's values arrive in post order, so a stale value never follows a newer one.
5. `change_text` snapshots for live mounted inputs are delivered even when the input or an ancestor is hidden, so a final composition commit clears JS metadata. Hidden interaction events are discarded.
6. Latest values for a node destroyed by an applied batch may still be delivered. JS discards them, as it does for any event whose target is unmounted.

Rule 2 makes text typed before a later ordered event (blur, press, or a later submit) arrive before it, for every field, not only the event's own node, and it does so without sequence numbers on the wire. `change_text` is discrete so that React commits its state before the handler of any later discrete event runs. Delivery semantics are implemented and tested in Rust only; the shared fixtures cover payload decoding, not delivery order.

Ordered events are bounded by the runtime's queue capacity (1,024 by default, `Limits::message_capacity`); a post at the bound returns `QueueFull` and drops that event (see [host.md](host.md)). Latest values are never refused for that capacity; their budgets and refusal reasons are in [host.md](host.md).

## Atomicity and limits

- `Tree::apply(Batch)` takes ownership and records inverse mutations in a journal.
- Rejection restores content, structure/order, high-water mark, bytes, revision and reusable-slot order.
- Untouched nodes/strings are never cloned by application.
- Cost follows operations, ancestor checks and destroyed descendants; there is no whole-tree commit copy.
- An accepted batch, including empty, advances revision once. Root registration also advances it once.
- Revision uses checked addition and never wraps.
- Traversal, destruction, journal rollback and dropping the arena are iterative.
- Allocation failure from process-wide memory exhaustion is outside recoverable protocol errors.

Every `limit` resource (`Resource`):

| Budget name                 | Constant                                       | Limit                     | Includes                                                                                                                                                                                                         |
| --------------------------- | ---------------------------------------------- | ------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| list_metadata_entries       | `MAX_LIST_METADATA_ENTRIES`                    | 65536                     | Entries in one sparse table                                                                                                                                                                                      |
| batch_list_metadata_entries | `MAX_BATCH_LIST_METADATA_ENTRIES`              | 262144                    | Submitted entries across creates and replacements                                                                                                                                                                |
| total_list_metadata_entries | `MAX_TOTAL_LIST_METADATA_ENTRIES`              | 262144                    | Entries retained across all live lists, including detached lists                                                                                                                                                 |
| depth                       | `MAX_DEPTH`                                    | 256                       | Ancestors between a reachable node and its window root                                                                                                                                                           |
| nodes                       | `MAX_NODES`                                    | 100000                    | Roots, attached and detached nodes                                                                                                                                                                               |
| ops                         | `MAX_OPS`                                      | 100000                    | All operations in one batch                                                                                                                                                                                      |
| text_bytes                  | `MAX_TEXT_BYTES`                               | 1048576                   | UTF-8 bytes in one raw string, input initial text or placeholder                                                                                                                                                 |
| total_text_bytes            | `MAX_TOTAL_TEXT_BYTES`                         | 16777216                  | All retained raw strings, live input text, placeholders and accessibility labels, hints, tooltips and value texts                                                                                                |
| image_bytes                 | `MAX_IMAGE_PATH_BYTES`, `MAX_IMAGE_DATA_BYTES` | 4096 paths; 11184835 data | UTF-8 bytes per source, matching dekto-assets path/data URI caps                                                                                                                                                 |
| batch_image_bytes           | `MAX_BATCH_IMAGE_BYTES`                        | 33554432                  | Every source in creates and source Set patches, even repeated/equal values                                                                                                                                       |
| total_image_bytes           | `MAX_TOTAL_IMAGE_BYTES`                        | 67108864                  | Source bytes on all retained Images, including detached and hidden nodes                                                                                                                                         |
| batch_text_bytes            | `MAX_BATCH_TEXT_BYTES`                         | 16777216                  | Each raw create/text string and append_text piece, input default_value, placeholder or value string, set_input_state text, and accessibility label, hint, tooltip and value text in creates/patches, once per op |
| split_panes                 | `MAX_SPLIT_PANES`                              | 256                       | Children of one split View, checked at batch end for each touched split (see [Split views](#split-views))                                                                                                        |
| toolbar_children            | `MAX_TOOLBAR_CHILDREN`                         | 256                       | Children of one toolbar `bar` View, checked at batch end for each touched bar (see [Toolbars](#toolbars))                                                                                                        |
| windows                     | `MAX_WINDOWS`                                  | 16                        | Open windows: native roots, the startup window included, and roots `open_window` opened (MW-1)                                                                                                                   |

- A batch over `MAX_OPS` fails decode (`ops: array entries budget exceeded`) and stops the session. JS still sends it, so native stops itself as for any decode failure. The bundle is told that text, but the stop native reports (the `stopped` line `dekto dev` shows, the runner's `[fatal]` line) says `one commit needs N native operations; native takes 100000. Use a windowed List`, and the renderer logs no line of its own.
- Image strings use dedicated budgets and do not consume text budgets. Live decoding checks source and remaining batch caps before copying a source string. Apply checks batch replacement bytes before mutation and retained bytes at each op; destroy releases source bytes. Rollback restores both accounting and source/request state. Subscription-only patches share immutable source storage so the undo journal does not duplicate large strings.
- A root has depth 0 and its child depth 1. No reachable node may exceed depth 256; detached subtrees have no depth limit until attached under a root.
- Append/insert checks the whole attached subtree when its target parent is rooted. A violation rejects that op with `{"code":"limit","resource":"depth","limit":256,"value":DEEPEST_ATTEMPTED_DEPTH}` and rolls back the batch.
- The depth budget protects the main thread from recursive Taffy layout: measured with the retained renderer, a 256-deep tree needs 2,244 KiB of stack in debug builds and 596 KiB in release (about 8.5 and 2.3 KiB per level); the renderer requires 4 MiB (`REQUIRED_STACK_BYTES`).
- Per-op limits apply in sequence: free before allocating near capacity.
- Batch text budget counts replacements even if they free earlier content.

The other bounds are not `limit` resources. Each is specified in the section named:

| Constant                                                                                                                       | Value                                      | Specified in                                                            |
| ------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------ | ----------------------------------------------------------------------- |
| `MAX_ID`                                                                                                                       | 2^53−1                                     | [Identities and content](#identities-and-content)                       |
| `FIRST_NODE_ID`                                                                                                                | 65536                                      | [Identities and content](#identities-and-content)                       |
| `MAX_ACCESSIBILITY_TEXT_BYTES`                                                                                                 | 4096                                       | [Accessibility](#accessibility)                                         |
| `MAX_MAGNITUDE` (TS `MAX_LAYOUT_POINTS`)                                                                                       | 2^24                                       | [Style values](#style-values)                                           |
| `MAX_TRANSITION_DURATION_MS`                                                                                                   | 10000                                      | [Style values](#style-values)                                           |
| `MAX_LIST_COUNT`                                                                                                               | 2^24                                       | [Lists](#lists)                                                         |
| `MAX_SCROLL_OFFSET`                                                                                                            | 2^50                                       | [Scroll requests](#scroll-requests)                                     |
| `MAX_LIST_RUNS`, `MAX_LIST_SPLICES`, `MAX_REQUEST_ROWS`                                                                        | 16, 256, 512                               | [Windowed lists](#windowed-lists)                                       |
| `MAX_SELECTION_RANGES`                                                                                                         | 4096 per snapshot or request               | [Selection](#selection)                                                 |
| `MAX_TOTAL_SELECTION_RANGES`                                                                                                   | 262144 retained; fails as `list_selection` | [Selection](#selection)                                                 |
| `MAX_OUTLINE_LEVEL`                                                                                                            | 4096                                       | [Outlines](#outlines)                                                   |
| `MAX_SPLIT_THICKNESS`, `MIN_SPLIT_PRIORITY`, `MAX_SPLIT_PRIORITY`                                                              | 64, 1, 999                                 | [Split views](#split-views)                                             |
| `MAX_TABLE_COLUMN`                                                                                                             | 255                                        | [Tables](#tables)                                                       |
| `MAX_KEY_BYTES`                                                                                                                | 32                                         | [Focus and keyboard](#focus-and-keyboard)                               |
| `MAX_FONT_FAMILY_BYTES`, `MAX_FONT_FAMILIES`                                                                                   | 32, 32                                     | [Startup](#startup)                                                     |
| `MAX_FOCUS_GROUP_COLUMNS`                                                                                                      | 1024                                       | [Focus groups](#focus-groups)                                           |
| `MAX_WINDOW_TITLE_BYTES`, `MAX_MENU_LABEL_BYTES`, `MAX_TOTAL_MENU_LABEL_BYTES`                                                 | 1024, 256, 65536                           | [Menu bars and window declarations](#menu-bars-and-window-declarations) |
| `MAX_MENUS`, `MAX_MENU_ITEMS`, `MAX_MENU_DEPTH`, `MAX_MENU_SHORTCUTS`                                                          | 16, 1000, 4, 128                           | [Menu bars and window declarations](#menu-bars-and-window-declarations) |
| `MAX_WINDOW_ROOT`, `MIN_TRANSPARENT_TITLEBAR`, `MAX_TRANSPARENT_TITLEBAR`, `DEFAULT_TRANSPARENT_TITLEBAR`                      | 65535, 28, 96, 52                          | [Windows](#windows)                                                     |
| `MAX_SLIDER_NUMBER`                                                                                                            | 2^53−1                                     | [Slider](#slider)                                                       |
| `MIN_DAY`, `MAX_DAY`                                                                                                           | -719162, 2932896                           | [Stepper](#stepper)                                                     |
| `MAX_MULTILINE_LINES`                                                                                                          | 10000                                      | [TextInput](#textinput)                                                 |
| `MAX_NUMBER_OF_LINES`                                                                                                          | 65535                                      | [Text props](#text-props)                                               |
| `MAX_EDIT_REVISION`                                                                                                            | 2^53−1                                     | [Events](#events)                                                       |
| `MAX_DROP_FILES`, `MAX_DROP_NAME_BYTES`, `MAX_DROP_PATH_BYTES`, `MAX_DROP_BYTES`, `MAX_DROP_HANDLES`                           | 256, 1024, 4096, 262144, 4096              | [File drops](#file-drops)                                               |
| `MAX_ALERT_TITLE_BYTES`, `MAX_ALERT_MESSAGE_BYTES`, `MAX_ALERT_LABEL_BYTES`, `MAX_ALERT_PAYLOAD_BYTES`, `MAX_ALERT_BUTTONS`    | 4096, 16384, 256, 21248, 3                 | [Alert](#alert)                                                         |
| `files::MAX_DIALOG_MESSAGE_BYTES`, `MAX_DIALOG_LABEL_BYTES`, `MAX_DIALOG_NAME_BYTES`, `MAX_DIALOG_TYPES`                       | 4096, 256, 255, 64                         | [Open and save dialogs and files](#open-and-save-dialogs-and-files)     |
| `files::MAX_DIALOG_TYPE_BYTES`, `MAX_PICKED_FILES`, `MAX_PICK_BYTES`, `MAX_FILE_HANDLES`                                       | 32, 256, 262144, 4096                      | [Open and save dialogs and files](#open-and-save-dialogs-and-files)     |
| `files::MAX_FILE_READ_BYTES`, `MAX_FILE_WRITE_BYTES`, `MAX_LIST_ENTRIES`, `MAX_FILE_CALLS`                                     | 16777216, 16777216, 1024, 8                | [Open and save dialogs and files](#open-and-save-dialogs-and-files)     |
| `MAX_CLIPBOARD_BYTES`                                                                                                          | 1048576                                    | [Clipboard](#clipboard)                                                 |
| `MAX_URL_BYTES`                                                                                                                | 8192                                       | [Linking](#linking)                                                     |
| `HOST_API_QUERY_RATE`, `HOST_API_QUERY_BURST`, `HOST_API_OPEN_RATE`, `HOST_API_OPEN_BURST`, `MAX_SESSION_URL_OPENS`            | 10, 2, 1, 1, 60                            | [Policy, rates and errors](#policy-rates-and-errors)                    |
| `MAX_LOCALE_TAG_BYTES`, `MAX_LOCALE_PATTERN_BYTES`, `MAX_LOCALE_DIGIT_BYTES`, `MAX_LOCALE_NAME_BYTES`, `MAX_LOCALE_WIRE_BYTES` | 64, 64, 8, 128, 8192                       | [Environment](#environment)                                             |

The names are `dekto_core::` constants. Where TypeScript mirrors a limit or wire
default, `packages/dekto/src/rust-constants.test.ts` pins the TS constant (or the
literal at a shipped comparison) to the Rust declaration, so a Rust limit that
TypeScript mirrors is a named `pub const`, never an inline literal. The TS mirrors are
package-internal: the `@dekto/core` entry exports no limit.
Event transport budgets (`Limits::message_capacity` and the latest-value budgets) are in
[host.md](host.md).

## Stable application error catalogue

Batch error example: `{"level":"batch","reason":{"code":"version","actual":1,"expected":69}}`.
Op error example: `{"level":"op","op":0,"reason":{"code":"missing","id":65536}}`.
Native root registration returns a Reason directly.

| code             | Level           | Additional reason payload                                                                                                                                                                                                                                          | Trigger                                                                                                                                                                                                                          |
| ---------------- | --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| menu_bar         | op              | root:ID, reason                                                                                                                                                                                                                                                    | Menu declaration violates a bound; reason codes under [Menu bars](#menu-bars-and-window-declarations)                                                                                                                            |
| status_items     | op              | root:ID, reason                                                                                                                                                                                                                                                    | Status item declaration violates a rule; reason codes under [Status items](#status-items)                                                                                                                                        |
| window_title     | op              | root:ID                                                                                                                                                                                                                                                            | Invalid window title (see [Menu bars](#menu-bars-and-window-declarations))                                                                                                                                                       |
| window           | op              | root:ID, reason                                                                                                                                                                                                                                                    | `close_window` on a native root (reason native) or on a window with children (not_empty); `open_window` with a minimum above its size (size). See [Windows](#windows)                                                            |
| scroll_request   | op/batch        | id:ID                                                                                                                                                                                                                                                              | Duplicate request (op); final target destroyed, neither a list nor a View with exactly one scroll axis, index outside the final count, or an index or `animated: true` the target does not take (batch, smallest ID)             |
| list_metadata    | batch           | id:ID                                                                                                                                                                                                                                                              | Metadata index is outside final mounted/logical count; smallest offending list ID                                                                                                                                                |
| list_rows        | op/batch        | id:ID                                                                                                                                                                                                                                                              | Invalid rows revision/splices/runs, duplicate rows op, or final run/child mismatch                                                                                                                                               |
| list_selection   | op/batch        | id:ID                                                                                                                                                                                                                                                              | Duplicate or ahead selection request, invalid final selection binding, or a replacement past the retained selection range budget                                                                                                 |
| split_range      | op              | id:ID                                                                                                                                                                                                                                                              | `split_pane` with `max` below `min` after a create or patch                                                                                                                                                                      |
| outline_row      | batch           | id:ID                                                                                                                                                                                                                                                              | A live `outline_row` View is not a direct child of an outline list at batch end (smallest ID)                                                                                                                                    |
| table            | batch           | id:ID                                                                                                                                                                                                                                                              | A live `table` View lacks exactly one row-split header and one table body at batch end (smallest ID)                                                                                                                             |
| toolbar          | batch           | id:ID                                                                                                                                                                                                                                                              | A live toolbar `bar` View has more than one `overflow` child at batch end (smallest ID)                                                                                                                                          |
| split_request    | op              | id:ID                                                                                                                                                                                                                                                              | Second `set_split_pane` for one pane in a batch                                                                                                                                                                                  |
| image_request    | op              | id:ID                                                                                                                                                                                                                                                              | Request decreased or changed source reused its request                                                                                                                                                                           |
| stepper_mode     | op              | id:ID                                                                                                                                                                                                                                                              | Conflicting create values, mounted value patch, a `date` reset or a `date` set on a numeric Stepper, or request on uncontrolled Stepper                                                                                          |
| stepper_revision | op              | id:ID                                                                                                                                                                                                                                                              | Ahead, duplicate or exhausted controlled Stepper request                                                                                                                                                                         |
| stepper_range    | op/native       | id:ID                                                                                                                                                                                                                                                              | Stepper maximum is below minimum, a step patch is not positive, or a date-mode number is fractional or outside -719162..2932896                                                                                                  |
| slider_mode      | op              | id:ID                                                                                                                                                                                                                                                              | Conflicting create values, mounted value patch, or request on uncontrolled Slider                                                                                                                                                |
| slider_revision  | op              | id:ID                                                                                                                                                                                                                                                              | Ahead, duplicate or exhausted controlled Slider request                                                                                                                                                                          |
| slider_range     | op/native       | id:ID                                                                                                                                                                                                                                                              | Slider maximum is below minimum; native invalid numeric input                                                                                                                                                                    |
| image_source     | op              | id:ID                                                                                                                                                                                                                                                              | Required Image source cannot be reset                                                                                                                                                                                            |
| input_mode       | op              | id:ID                                                                                                                                                                                                                                                              | value with non-empty default_value, more than one of multiline, combobox and secure, mounted mode change, set_input_state on an uncontrolled input                                                                               |
| input_text       | op              | id:ID                                                                                                                                                                                                                                                              | Text or selection violates line-separator or scalar-boundary rules, a selection is past the text, or `max_length_utf16` exceeds 1,048,576                                                                                        |
| input_revision   | op              | id:ID                                                                                                                                                                                                                                                              | set_input_state revision ahead, second request for the input in one batch, or exhausted edit revision                                                                                                                            |
| version          | batch           | actual:u32, expected:u32                                                                                                                                                                                                                                           | Unsupported batch version                                                                                                                                                                                                        |
| limit            | batch/op/native | resource:list_metadata_entries/batch_list_metadata_entries/total_list_metadata_entries/depth/nodes/ops/text_bytes/total_text_bytes/batch_text_bytes/image_bytes/batch_image_bytes/total_image_bytes/split_panes/toolbar_children/windows, limit:usize, value:usize | Named resource exceeds cap (see [Atomicity and limits](#atomicity-and-limits))                                                                                                                                                   |
| revision         | batch/op/native | none                                                                                                                                                                                                                                                               | Revision cannot increment: the tree revision (batch, native), or a Slider or Stepper value revision a range patch would advance (op)                                                                                             |
| id               | op/native       | id:ID, high_water?:ID                                                                                                                                                                                                                                              | Create reserved/not increasing; root registration non-root/duplicate; `open_window` root outside 1..=65535, live or not above the window high-water (`high_water` names the window high-water)                                   |
| missing          | op              | id:ID                                                                                                                                                                                                                                                              | Reference absent, including retired ID                                                                                                                                                                                           |
| kind             | op              | id:ID                                                                                                                                                                                                                                                              | Patch root/raw, scroll/list on Text, a View-only declaration on a non-View, text non-raw, a request op on a target of the wrong kind, destroy root, attach root child, `close_window` on a non-root, `menu_bar` on a window root |
| conflict         | op              | id:ID                                                                                                                                                                                                                                                              | List with non-none scroll, split with list or scroll, table with list, scroll or split, a toolbar bar with any of those or a layer, or a conflicting outline list                                                                |
| attached         | op              | id:ID, parent:ID                                                                                                                                                                                                                                                   | Attach/destroy requires detached target                                                                                                                                                                                          |
| child_kind       | op              | parent:ID, child:ID                                                                                                                                                                                                                                                | Matrix violation, or a layer View attached or patched under a non-root                                                                                                                                                           |
| cycle            | op              | parent:ID, child:ID                                                                                                                                                                                                                                                | Attachment creates cycle                                                                                                                                                                                                         |
| not_child        | op              | parent:ID, child:ID                                                                                                                                                                                                                                                | Wrong removal parent or missing insertion anchor (child is anchor here)                                                                                                                                                          |

Codes/payloads are serialized types, independent of Rust Debug/display formatting.
Per-string/aggregate byte excesses retain the standard `limit` code.

Invalid scalar/style values are decode/construction failures, never ApplyError.

### Check order

- Batch: version → op count → aggregate image-source bytes, list-metadata entries and text bytes, charged op by op in that order → revision → ordered ops → split pane counts (`limit`, `split_panes`) → toolbar bar child counts (`limit`, `toolbar_children`) and overflow buttons (`toolbar`), smallest failing bar → touched windowed-list run/child totals (`list_rows`) → selection requests against the final row space (`list_selection`) → metadata totals → scroll requests → outline row ownership (`outline_row`) → table shape (`table`) → apply selection requests (`list_selection`).
- Create: ID/range/high-water → non-View carrying a layer, `split`, `split_pane`, `outline_row`, `table`, `table_cell`, `toolbar`, `stick_to_end`, `at_end_change` or `default_action` (`kind`) → Slider, Stepper or ActivityIndicator carrying `layout_change` (`kind`) → Text carrying scroll/list (`kind`) → list with non-none scroll, `split` with list or non-none scroll, `table` with list, non-none scroll or `split`, a toolbar `bar` with list, non-none scroll, `split`, `table` or a layer, or an outline list that is horizontal, unselectable, reorderable or has row metadata (`conflict`) → `split_pane` with `max < min` (`split_range`) → node cap → raw string size → retained text cap → accessibility label and hint retained text cap.
- TextInput create: ID → node cap → `value` with non-empty `default_value`, or more than one of `multiline`, `combobox` and `secure` (`input_mode`) → scroll/list (`kind`) → initial text (`value`, else `default_value`) then placeholder byte/line-separator checks → `max_length_utf16` at most 1,048,576 (`input_text`; initial text over the limit is accepted) → retained text budget.
- TextInput patch: target existence → value and multiline mode (`input_mode`) → more than one of `multiline`, `combobox` and `secure` after the patch (`input_mode`) → validate ignored default_value (`input_mode` when non-empty on a controlled input) → validate next placeholder and live UTF-16 limit → retained budget → common props kind validation; any failure rolls back every field.
- Slider create: ID → node cap → numeric/range bounds (`slider_range`) → explicit value/default conflict (`slider_mode`) → scroll/list (`kind`) → initialize clamped/snapped state.
- Slider patch: target existence → common slider kind restrictions → any non-keep value (`slider_mode`) → next numeric/range bounds → ignored default validation → native range re-snap and revision advance.
- set_slider_value: target existence → Slider kind → controlled (`slider_mode`) → one request per slider (`slider_revision`) → ahead (`slider_revision`) → stale (resync, done) → clamp/snap → exact echo (done) → revision exhaustion (`slider_revision`) → replace (ack).
- Stepper create: ID → node cap → numeric bounds, step > 0 and min ≤ max (`stepper_range`) → date mode's integrality and date range (`stepper_range`) → explicit value/default conflict (`stepper_mode`) → press/scroll/list (`kind`) → initialize clamped state.
- Stepper patch: target existence → non-keep press or Slider-only field (`kind`) → string default_value set (`kind`; a default reset is ignored) → string value set or value reset (`stepper_mode`) → any non-keep numeric value (`stepper_mode`) → a `date` reset, or a `date` set on a numeric Stepper (`stepper_mode`) → next numeric bounds, step > 0 and range (`stepper_range`) → date mode's integrality and date range (`stepper_range`) → ignored default validation, date range included (`stepper_range`) → min/max clamp and revision advance (`revision` when exhausted).
- set_stepper_value: target existence → Stepper kind → controlled (`stepper_mode`) → one request per stepper (`stepper_revision`) → ahead (`stepper_revision`) → stale (resync, done) → date mode's integrality and date range (`stepper_range`) → clamp → exact echo (done) → revision exhaustion (`stepper_revision`) → replace (ack).
- scroll_list: target existence → second request for the target in the batch (`scroll_request`) → record. Batch end, after touched list row and metadata totals: live target → list: not animated → index below the final count; other View: exactly one scroll axis → not an index (`scroll_request`, smallest ID).
- text, append_text: target existence (`missing`) → raw text (`kind`) → bytes of the resulting string (`text_bytes`) → retained text budget (`total_text_bytes`). For `append_text` the resulting string is the kept text and the piece, so a text grown by pieces meets the same cap as one sent whole; the batch's text bytes count the piece alone.
- focus: target existence (`missing`) → an element with props (`kind`: a root or raw text is not one) → record. No batch-end check.
- set_split_pane: target existence (`missing`) → a View carrying `split_pane` at this op (`kind`) → second request for that pane in the batch (`split_request`) → record. No batch-end check.
- set_input_state: target existence → TextInput kind → controlled (`input_mode`) → text line-separators per mode and byte size (text over `max_length_utf16` is accepted) → one request per input per batch (`input_revision`) → revision ahead (`input_revision`) → stale (resync, done) → selection against the resulting text (`input_text`) → exact echo (done) → composition (resync, done) → retained text budget → revision exhaustion (`input_revision`) → replace (ack).
- list_rows and set_list_selection: see [Windowed lists](#windowed-lists) and [Selection](#selection). menu_bar and window: see [Menu bars and window declarations](#menu-bars-and-window-declarations).
- status_items: target existence (`missing`) → native root, not a window root (`kind`) → item count (`count`) → each item in order: its icon (`symbol` or `path`), `title`, `tooltip` and `label` (`text`), neither icon nor title (`content`), then that item's menu depth-first in document order: entering a list checks its depth (`depth`) and adds its length to the running entry count (`count`) before any entry; a command's label (`label`, then `label_budget`) before its token (`duplicate_item`); a submenu's label before its entries.
- Patch: target existence → target kind, including a non-keep scroll/list patch on Text or a non-keep layer/focus_group/split/split_pane/outline_row/table/table_cell/toolbar/stick_to_end/at_end_change/default_action patch on a non-View or a non-keep layout_change patch on a Slider, Stepper or ActivityIndicator (values already valid) → apply all fields → list with non-none scroll, `split` with list or non-none scroll, `table` with list, non-none scroll or `split`, a toolbar `bar` with list, non-none scroll, `split`, `table` or a layer, or a conflicting outline list (`conflict`) → `split_pane` with `max < min` (`split_range`) → layer View whose parent is not a root (`child_kind`) → accessibility retained text cap.
- Text: target existence → raw kind → string size → retained text cap.
- Append/insert: parent existence → child existence → root-child kind → attached child → matrix, including a layer View under a non-root → cycle → insertion anchor → depth.
- Remove: child existence → child's parent matches supplied parent.
- Destroy: target existence → root kind → attached target → iterative destruction.
- Native add_root: range/duplicate → node cap → revision.
- open_window: root range, liveness and window high-water (`id`) → open windows (`limit`, `windows`) → node cap (`limit`, `nodes`) → minimum above size (`window`, reason size) → register.
- close_window: target existence (`missing`) → root kind (`kind`) → opened by `open_window` (`window`, reason native) → no children (`window`, reason not_empty) → retire the root.
- Within batch text counting, the first prefix exceeding the cap is reported; arithmetic overflow reports usize::MAX.

## Read API

- Slots are private and reusable; wire identities never reuse.
- `Tree::get(NodeId)` is the explicit identity lookup, including detached content.
- `Tree::roots()` returns borrowed open roots, the native ones and the window roots `open_window` opened, in registration order; `close_window` removes its root. `Tree::window_spec(root)` returns a window root's spec, and `None` for a native root.
- `NodeRef` exposes identity, explicit kind, parent and ordered children via borrowed slot handles.
- `NodeRef::next_sibling()` and `previous_sibling()` navigate within one parent's ordered children in O(1), without scanning the child list or looking up an identity. Roots and detached subtree roots have neither sibling.
- `NodeRef::walk()` performs pre-order DFS confined to that subtree, with constant auxiliary space, no allocation and no identity map lookups.
- `Tree::nodes()` includes detached nodes in storage order for diagnostics; it is not a draw list.
- Handles cannot outlive their immutable borrow; mutation therefore cannot invalidate a live handle.
- Revision allows full cache invalidation. Finer invalidation comes from the `ChangeSet` each applied batch returns, whose `NodeChange` flags say what changed on each node.

## Versions

- Every wire change increments the version and updates both mirrors, schema, spec and the fixtures it affects. The number itself is written by hand in `PROTOCOL_VERSION` (dekto-core's `lib.rs` and `protocol.ts`), in `packages/dekto/package.json` `dektoRunner.protocol`, in this document's title, version table and examples, and in the example manifest of [ota.md](ota.md); the two signed update package fixtures are written again with `DEKTO_UPDATE_GOLDENS=1` ([update fixtures](../fixtures/updates/README.md)). Tests read `PROTOCOL_VERSION`, and protocol fixtures leave the current version out for the loaders to fill in, so a bump edits neither ([Versions](../fixtures/protocol/README.md#versions)). No implicit negotiation/fallback.
- Future data must preserve owned transport, native frame work and atomic commits.
- Both peers compare versions at startup (see [Startup](#startup)), so a bundle and a host of different versions never run together. The **breaking** column therefore marks something narrower: a message that was valid at the previous version and is invalid now, or an existing field whose meaning changed. "No" means the version only added shapes.
- Version 28 requires host interface 2 and version 31 requires host interface 3 ([host.md](host.md)); later versions keep 3, and version 54 runs with host interface 4, which adds the update status and the apply request, then with host interface 5, which adds native module calls, and then with host interface 6, which adds the app's own appearance (setColorScheme); none is a wire change. Versions 55 through 64 run with host interface 6, and version 64 then runs with host interface 7, which adds the app's key-value storage and the web globals, fetch among them; that is no wire change either. Version 65 runs with host interface 7, then with host interface 8, which adds an environment per window root; that is no wire change either. Versions 66 and 67 run with host interface 8, and version 67 then runs with host interface 9, which adds open and save dialogs, file access and notifications; that is no wire change either. Versions 68 and 69 run with host interface 9, and version 69 then runs with host interface 10, which adds the quit listener and the stream globals; that is no wire change either.
- The base wire (ops, View, Text and Raw, Style, press interest and events) predates version 4; no record of versions 1 to 3 was kept.

| version | adds                                                                                                                                                                                                                                                                                                                                                                             | breaking                                                                                      |
| ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| 4       | Retained `hidden` props ([Identities and content](#identities-and-content)); the rooted depth budget of 256 and the numeric style magnitude bound of 2^24 ([Atomicity and limits](#atomicity-and-limits), [Style values](#style-values))                                                                                                                                         | Yes: trees deeper than 256 and style numbers above 2^24 fail                                  |
| 5       | View `scroll` with native scroll offsets, the `overflow` style field, the `scroll` change flag                                                                                                                                                                                                                                                                                   | No                                                                                            |
| 6       | `hover_style` and `pressed_style` on View and Text, the `cursor` style field ([Style overlays](#style-overlays), [Hover, pressed and cursor](#hover-pressed-and-cursor))                                                                                                                                                                                                         | No                                                                                            |
| 7       | `focusable` and `focus_style`, key payloads, `focus`, `blur`, `key_down` and `key_up` events ([Focus and keyboard](#focus-and-keyboard))                                                                                                                                                                                                                                         | No                                                                                            |
| 8       | View `list` with fixed-extent rows, the `conflict` apply error ([Lists](#lists))                                                                                                                                                                                                                                                                                                 | No                                                                                            |
| 9       | The `change_text` event and the ordered and latest delivery classes ([Event delivery](#event-delivery))                                                                                                                                                                                                                                                                          | No                                                                                            |
| 10      | The uncontrolled TextInput leaf, `input_mode` and `input_text` errors, the `submit` event ([TextInput](#textinput))                                                                                                                                                                                                                                                              | No                                                                                            |
| 11      | The Image leaf, image source budgets, image lifecycle events ([Image](#image))                                                                                                                                                                                                                                                                                                   | No                                                                                            |
| 12      | The `accessibility` declaration and its closed role catalogue ([Accessibility](#accessibility))                                                                                                                                                                                                                                                                                  | No                                                                                            |
| 13      | Controlled TextInput: `value`, `set_input_state`, the `input_revision` error, `change_text.sync` ([Controlled TextInput](#controlled-textinput))                                                                                                                                                                                                                                 | Yes: `change_text` requires `sync`                                                            |
| 14      | The ActivityIndicator leaf ([ActivityIndicator](#activityindicator))                                                                                                                                                                                                                                                                                                             | No                                                                                            |
| 15      | `estimated_item_extent` list sizing ([Measured rows](#measured-rows))                                                                                                                                                                                                                                                                                                            | No                                                                                            |
| 16      | `transition_duration` and `transition_easing` ([Style values](#style-values))                                                                                                                                                                                                                                                                                                    | No                                                                                            |
| 17      | The uncontrolled Slider leaf, the `slider_range` error, `value_change`, `slide_start` and `slide_end` events ([Slider](#slider))                                                                                                                                                                                                                                                 | No                                                                                            |
| 18      | Controlled Slider: `set_slider_value`, `slider_mode` and `slider_revision` errors ([Controlled Slider](#controlled-slider))                                                                                                                                                                                                                                                      | No                                                                                            |
| 19      | Windowed lists: `list_rows`, the `list_range` event on the `range` channel ([Windowed lists](#windowed-lists))                                                                                                                                                                                                                                                                   | No                                                                                            |
| 20      | The View `layer` declaration (`modal`), `request_close`, `show` and `dismiss` events, `dialog` and `alertdialog` roles ([Layers](#layers))                                                                                                                                                                                                                                       | No                                                                                            |
| 21      | TextInput `multiline` ([TextInput](#textinput))                                                                                                                                                                                                                                                                                                                                  | No                                                                                            |
| 22      | `position` and `inset` style fields with SignedLength ([Style values](#style-values))                                                                                                                                                                                                                                                                                            | No                                                                                            |
| 23      | List `row_metadata`, the `list_metadata` error ([Row metadata](#row-metadata))                                                                                                                                                                                                                                                                                                   | No                                                                                            |
| 24      | The `popover` layer, the `context_menu` prop and event, `menuitemcheckbox` and `menuitemradio` roles ([Popover](#popover), [Identities and content](#identities-and-content))                                                                                                                                                                                                    | No                                                                                            |
| 25      | `accessibility.tooltip`, the `combobox` role, `accessibility.value` text, popover `initial_focus` ([Accessibility](#accessibility), [Popover](#popover))                                                                                                                                                                                                                         | No                                                                                            |
| 26      | The `progressbar` role and numeric `accessibility.value` ranges ([Accessibility](#accessibility))                                                                                                                                                                                                                                                                                | No                                                                                            |
| 27      | Text `selectable` ([Text props](#text-props))                                                                                                                                                                                                                                                                                                                                    | No                                                                                            |
| 28      | The Alert host service ([Alert](#alert))                                                                                                                                                                                                                                                                                                                                         | Requires host interface 2                                                                     |
| 29      | The `scroll_list` op, the `scroll_request` error ([Scroll requests](#scroll-requests))                                                                                                                                                                                                                                                                                           | No                                                                                            |
| 30      | `menu_bar` and `window` ops, the `menu_select` event ([Menu bars and window declarations](#menu-bars-and-window-declarations))                                                                                                                                                                                                                                                   | No                                                                                            |
| 31      | The startup environment, clipboard and linking requests ([Environment](#environment), [Host services](#host-services))                                                                                                                                                                                                                                                           | Yes: startup requires `environment` and exactly one root; requires host interface 3           |
| 32      | View `focus_group` ([Focus groups](#focus-groups))                                                                                                                                                                                                                                                                                                                               | No                                                                                            |
| 33      | `drop`, `drop_style`, list `reorder`, the Image `dropped` source, `accessibility.live`, `drop_files` and `reorder` events ([File drops](#file-drops), [Reordering](#reordering))                                                                                                                                                                                                 | Yes: `list_range` requires `drag`                                                             |
| 34      | List `selection`, `set_list_selection`, `selection_change` and `row_action` events, `selected_style`, the `tabpanel` role ([Selection](#selection))                                                                                                                                                                                                                              | No                                                                                            |
| 35      | `split` and `split_pane`, `set_split_pane`, the `split_change` event on the `split` channel, `split_range` and `split_request` errors, the `searchbox` role ([Split views](#split-views))                                                                                                                                                                                        | No                                                                                            |
| 36      | `list.outline`, `outline_row`, the `disclosure` event, the `outline_row` error ([Outlines](#outlines))                                                                                                                                                                                                                                                                           | No                                                                                            |
| 37      | The `sheet` layer ([Sheet](#sheet))                                                                                                                                                                                                                                                                                                                                              | No                                                                                            |
| 38      | The arrows-only Stepper leaf ([Stepper](#stepper))                                                                                                                                                                                                                                                                                                                               | No                                                                                            |
| 39      | `table` and `table_cell`, the `table` error ([Tables](#tables))                                                                                                                                                                                                                                                                                                                  | No                                                                                            |
| 40      | `font_weight: "semibold"` ([Style values](#style-values))                                                                                                                                                                                                                                                                                                                        | No                                                                                            |
| 41      | Text `number_of_lines` and `ellipsize_mode` ([Text props](#text-props))                                                                                                                                                                                                                                                                                                          | No                                                                                            |
| 42      | Split `drag` and `divider_inset` ([Split views](#split-views))                                                                                                                                                                                                                                                                                                                   | No                                                                                            |
| 43      | View `window_drag`, the environment `titlebar` ([Window drag regions](#window-drag-regions), [Environment](#environment))                                                                                                                                                                                                                                                        | Yes: the environment requires `titlebar`                                                      |
| 44      | TextInput `combobox` links, popover `navigation: "none"` ([TextInput](#textinput), [Popover](#popover))                                                                                                                                                                                                                                                                          | No                                                                                            |
| 45      | The environment `locale` ([Environment](#environment))                                                                                                                                                                                                                                                                                                                           | Yes: the environment requires `locale`                                                        |
| 46      | Stepper date mode ([Date mode](#date-mode))                                                                                                                                                                                                                                                                                                                                      | No                                                                                            |
| 47      | Focus-group `columns` ([Grid navigation](#grid-navigation))                                                                                                                                                                                                                                                                                                                      | No                                                                                            |
| 48      | The `grid` role ([Accessibility](#accessibility))                                                                                                                                                                                                                                                                                                                                | No                                                                                            |
| 49      | Two locale name arrays; `selected_style` on a focus group's selected cell ([Environment](#environment), [`selected_style` on a selected cell](#selected_style-on-a-selected-cell))                                                                                                                                                                                               | Yes: `locale` requires the two arrays; `selected_style` now also applies to focus-group cells |
| 50      | View `chevron` ([Chevron](#chevron))                                                                                                                                                                                                                                                                                                                                             | No                                                                                            |
| 51      | No wire field: a Text with no `color` draws the system label colour ([Style values](#style-values))                                                                                                                                                                                                                                                                              | Yes: an absent `color` changes what native draws                                              |
| 52      | View `focus_entry` ([Entry cell](#entry-cell))                                                                                                                                                                                                                                                                                                                                   | No                                                                                            |
| 53      | The `inactive_style` overlay ([Style overlays](#style-overlays))                                                                                                                                                                                                                                                                                                                 | No                                                                                            |
| 54      | The `font_family` style field, `"system"` or `"monospace"` ([Style values](#style-values))                                                                                                                                                                                                                                                                                       | No                                                                                            |
| 55      | The `flex_wrap` and `align_self` style fields ([Style values](#style-values))                                                                                                                                                                                                                                                                                                    | No                                                                                            |
| 56      | The `aspect_ratio` style field ([Style values](#style-values))                                                                                                                                                                                                                                                                                                                   | No                                                                                            |
| 57      | The `row_gap`, `column_gap` and `align_content` style fields ([Style values](#style-values))                                                                                                                                                                                                                                                                                     | No                                                                                            |
| 58      | View `toolbar`, the `toolbar_overflow` event, the `toolbar` error and `toolbar_children` limit, and the `double_right` chevron ([Toolbars](#toolbars), [Chevron](#chevron))                                                                                                                                                                                                      | No                                                                                            |
| 59      | The chevron's optional `inactive_color` ([Chevron](#chevron))                                                                                                                                                                                                                                                                                                                    | No                                                                                            |
| 60      | `"auto"` margin edges ([Style values](#style-values))                                                                                                                                                                                                                                                                                                                            | No                                                                                            |
| 61      | The `font_style`, `text_decoration_line` and `text_decoration_color` style fields ([Style values](#style-values))                                                                                                                                                                                                                                                                | No                                                                                            |
| 62      | The `font_numeric_spacing` style field ([Style values](#style-values))                                                                                                                                                                                                                                                                                                           | No                                                                                            |
| 63      | Per-side `border_width` and per-corner `border_radius` tuples beside the bare number, and the `border_style` style field ([Style values](#style-values))                                                                                                                                                                                                                         | No                                                                                            |
| 64      | The `shadow` style field ([Style values](#style-values))                                                                                                                                                                                                                                                                                                                         | No                                                                                            |
| 65      | The `open_window` and `close_window` ops, the `window_key` event, the `window` apply error and the `windows` limit ([Windows](#windows))                                                                                                                                                                                                                                         | No                                                                                            |
| 66      | Startup's `fonts`, the font families the app declares ([Startup](#startup))                                                                                                                                                                                                                                                                                                      | Yes: startup requires `fonts`                                                                 |
| 67      | The `font_family` style field's declared family names, one of Startup's `fonts` ([Style values](#style-values))                                                                                                                                                                                                                                                                  | No                                                                                            |
| 68      | The `status_items` op and the `status_items` apply error ([Status items](#status-items))                                                                                                                                                                                                                                                                                         | No                                                                                            |
| 69      | `secure`, `frame` on [TextInput](#textinput); a `focus` op, `scroll_list` on Views, `animated`, 3 props, one list field, `layout_change`, `at_end_change` events ([CTL-1](decisions/CTL-1.md)); `append_text`; colour pairs, [names](#colour-names), not in shadows ([HUE-1](decisions/HUE-1.md)); `focusable`'s `"keyboard"`, `default_action`, `focus_ring`, `search` chevrons | No                                                                                            |
