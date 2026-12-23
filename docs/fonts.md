# App fonts

An app ships its own font families as files under `assets/fonts/`, and Text and TextInput
name them in `fontFamily`. This file is how that works: the folder rule, which face a
style draws, the formats and checks, the limits, where the runner reads fonts and when it
registers them, the warnings it prints, and the risk that remains. Why Dekto checks and
renames every face is in [FONTS-1](decisions/FONTS-1.md).

## The folder rule

Each family is a folder `assets/fonts/<Family>/` that holds at least one face file. The
folder's name is the family's name in `fontFamily`:

```
assets/fonts/Inter/Inter-Regular.ttf
assets/fonts/Inter/Inter-SemiBold.ttf
assets/fonts/Inter/Inter-Italic.ttf
assets/fonts/Inter/OFL.txt
assets/fonts/Lora/Lora-Regular.otf
```

```tsx
<Text style={{ fontFamily: "Inter", fontWeight: "semibold" }}>Invoices</Text>
<TextInput style={{ fontFamily: "Inter", fontVariant: ["tabular-nums"] }} />
```

There is no API call, `package.json` key or manifest field: `assets/` already travels with
every bundle, in `dekto dev`, in update packages and in packaged apps.

- **Face files.** A face file is a regular file whose name ends in `.ttf` or `.otf`, in any
  ASCII case. Each file is one face. The app never states a face's weight or slant: the
  runner reads them from the font, its OS/2 weight class and its italic or oblique flag.
- **Other entries are ignored.** Licence files, `.DS_Store`, images and folders below a
  family folder ship with the app and are not fonts. A Google Fonts download's `static/`
  folder therefore ships but is not loaded: put the faces you want directly in the family
  folder. Files directly in `assets/fonts/` are not fonts either; `dekto build` refuses a
  face-like one there.
- **Family names.** An ASCII letter, then ASCII letters, digits, `-` or `_`, at most
  `MAX_FONT_FAMILY_BYTES` (32) bytes: `^[A-Za-z][A-Za-z0-9_-]{0,31}$`. There are no spaces,
  because update package paths cannot hold them: write `IBM-Plex-Sans` or `IBMPlexSans`.
  `system` and `monospace` in any ASCII case are reserved. A folder whose name breaks the
  rule is not a family; the runner skips it with a warning and `dekto build` refuses it.
- **A folder with no face file** is not a family, and the runner says so in a warning.
- **Order.** Folders and files are taken in byte order of their names, so the same tree
  always gives the same families and faces. Two faces of one family with the same weight
  and slant: the first file wins and the others are skipped with a warning.
- **Symlinks are never followed**, not for `fonts/`, a family folder or a face file, even
  when the link stays inside the assets directory. This is stricter than images, which
  follow a link that stays inside the root.
- **A face file whose name is not UTF-8** is skipped with a warning, since no update
  package can hold one.

## Naming a family in a style

`fontFamily` takes `"system"` (the default), `"monospace"` or the name of a family the app
declares, compared exactly, case included: `"inter"` is refused when the folder is `Inter`.

- **An undeclared name throws** when the element is created or updated, as any invalid
  style value does:
  `Text style.fontFamily: invalid value Intr`. A development build goes on with what it
  would take: `; it takes "system", "monospace" or a family in assets/fonts: Inter, Lora`,
  and the error's stack goes on to the element in the app that named it, which is where
  `dekto dev` shows the code. A bundle that bypasses that check and sends
  the name anyway has its whole batch refused by native with `unknown variant`
  ([protocol.md](protocol.md#style-values)). There is no silent fallback for a name the app
  never declared.
- **A bundle run without its assets declares nothing.** Running `dist/app.js` with no
  `assets/` beside it, for example, declares no family, so every named family throws.
- **TypeScript.** The type is `"system" | "monospace" | (string & {})`: editors still
  complete the two generic names, and any declared name type-checks. Membership is checked
  at run time, not by the compiler.
- **Where it applies.** Text and TextInput (value, placeholder and multiline rows), every
  overlay (`hoverStyle`, `pressedStyle`, `focusStyle`, `selectedStyle`, `inactiveStyle` and
  the drop overlays), and nested Text, which inherits it span by span. View refuses it.
  A family change is a layout change: the paragraph or input is reshaped and remeasured,
  and a hover that switches family reflows the line
  ([text.md](gpui/components/text.md#custom-families),
  [text-input.md](gpui/components/text-input.md#custom-families)).
- **What JS sees.** The declared families reach the bundle as `__dekto.startup.fonts`, a
  frozen array sorted by bytes ([protocol.md](protocol.md#startup)). No public `@dekto/core`
  export reads it in v1. It lists every family folder that holds a face file, whether or
  not its faces later loaded, so a font that fails at runtime never turns a valid style
  into an error.

## Which face draws

`fontWeight` and `fontStyle` pick one face of the family by the CSS font-matching rule
(CSS Fonts 4 §5.2), among the faces that loaded and that the text system verified:

1. **Slant first.** `italic` takes the family's italic faces if it has any, else its
   upright ones; `normal` takes upright faces if any, else italic ones. So an italic request
   in a family with only upright faces draws upright, and the reverse.
2. **Then weight.** `normal`, `medium`, `semibold` and `bold` ask for 400, 500, 600 and
   700. An exact weight wins. For 400 or 500, heavier faces up to 500 come first, then
   lighter ones from the nearest down, then those above 500 from the nearest up. For 600
   and 700, heavier faces from the nearest up, then lighter ones from the nearest down.

There is no synthetic bold or italic, unlike a browser: a family with only a Regular face
draws `semibold` and `italic` in that Regular face. A family none of whose faces loaded
draws as `"system"` at the requested weight and slant, so its text still shows.

`fontVariant: ["tabular-nums"]` turns on the face's `tnum` feature, as it does for the
system font; a face without one keeps its own digit widths.

## Formats

| Input                                                                                                                 | Result                                                                        |
| --------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- |
| One TrueType-outline font (`.ttf`, starts `00 01 00 00`)                                                              | Loaded                                                                        |
| One CFF or CFF2 font (`.otf`, starts `OTTO`)                                                                          | Loaded                                                                        |
| A variable font (has `fvar`)                                                                                          | Loaded at its default instance only, with a warning                           |
| AAT layout tables (`morx`, `kerx`, `feat`, …)                                                                         | Accepted                                                                      |
| WOFF or WOFF2                                                                                                         | Refused: convert the font to `.ttf` or `.otf`                                 |
| A `.ttc` or `.otc` collection                                                                                         | Refused: use one `.ttf` or `.otf` file per face                               |
| `true`, `typ1` or data-fork fonts                                                                                     | Refused: not a single TrueType or OpenType font                               |
| Colour, bitmap or SVG glyphs (`SVG `, `sbix`, `CBDT`, `CBLC`, `EBDT`, `EBLC`, `EBSC`, `bdat`, `bloc`, `COLR`, `CPAL`) | Refused: only text fonts are supported in v1, so emoji and icon fonts are out |

Each face passes these checks, in this order, on the thread that reads the bundle, before
any of its bytes reach the text system ([FONTS-1](decisions/FONTS-1.md#decision)):

1. size, at most `MAX_FONT_BYTES` (8 MiB), refused before the file is read;
2. the first four bytes, exactly `00 01 00 00` or `OTTO`;
3. the table directory: every table inside the file and after the directory, no tag twice;
4. no colour, bitmap or SVG glyph table;
5. ttf-parser parses the face, with usable `cmap`, `name` and `OS/2` tables;
6. a readable family name and PostScript name, each at most `MAX_FONT_NAME_BYTES` (256)
   bytes, used only in warnings;
7. a glyph for `m`, without which the text system would drop the face silently;
8. an OS/2 weight class from 1 to 1000.

A face that passes is renamed in memory to `DektoFace-<20 hex digits of its SHA-256>`, and
only that name is ever handed to the text system. The file's own names never are, so a font
cannot take over `system`, `monospace`, an installed font or another folder's family, and
a changed file takes effect without a restart because its name changes too.

`dekto build`, `dekto package` and `dekto dev` check less, by name, before anything ships
([ota.md](ota.md#building-and-publishing), [dev.md](dev.md#configuration)): a face-like file
directly in `assets/fonts/`, a family folder whose name breaks the rule, a `.ttc`, `.otc`,
`.woff`, `.woff2` or `.dfont` in a family folder, a `.ttf` or `.otf` that does not start as
one, and the face, family and byte caps below. `build` and `package` refuse the first
problem; `dev` prints each as a warning after every build. Everything after the first four
bytes is left to the runner, which runs the same code in `dekto dev` as in a shipped app, so
a font that loads in `dekto dev` loads in production.

## Limits

| Limit                        | Value   | What it bounds                                                               |
| ---------------------------- | ------- | ---------------------------------------------------------------------------- |
| `MAX_FONT_BYTES`             | 8 MiB   | One face file; equal to the update package asset cap                         |
| `MAX_FONT_FACES`             | 64      | Face files per session, across all families                                  |
| `MAX_FONT_FAMILIES`          | 32      | Declared families per session                                                |
| `MAX_FONT_TOTAL_BYTES`       | 32 MiB  | Font bytes read per session                                                  |
| `MAX_FONT_FAMILY_BYTES`      | 32      | A family name                                                                |
| `MAX_FONT_NAME_BYTES`        | 256     | A font's own family or PostScript name, as quoted in warnings                |
| `MAX_FONT_DIRECTORY_ENTRIES` | 4096    | Entries examined per folder listing; equal to an update package's file cap   |
| `MAX_REGISTERED_FONT_BYTES`  | 128 MiB | Font bytes registered with the text system per process, across every session |

How the runner applies them, in this order:

- Each folder listing, `fonts/` and each family folder, examines at most 4096 entries, the
  first in byte order; the rest get one warning.
- Families are the first 32 folders, in byte order, whose names follow the rule and that
  hold a face file; the rest get one warning.
- The 64-face cap counts every `.ttf` and `.otf` file reached, family by family and file by
  file, whether or not it then loads.
- The 32 MiB cap counts every byte read, refused files included. A file that would pass it
  is skipped unread, and a later, smaller file can still load.
- GPUI never unregisters a font, so faces stay registered until the process exits. Past
  128 MiB in one process, which takes many `dekto dev` reloads that change fonts or many
  updates applied in one run, a session's new faces are not registered and draw in the
  system font, with a warning that asks for a restart.

## Where the runner finds fonts

The runner reads a session's fonts on the thread that reads its bundle, never on the main
thread:

| How the runner starts                                                     | Where its fonts come from                                                                                                                                        |
| ------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `dekto dev`                                                               | `<assets>/fonts/` in the `assets` directory each `load` line names ([dev.md](dev.md#line-protocol-1)); a load without `assets` declares no family                |
| A plain bundle (`dekto-runner app.js`), or a packaged app without updates | `fonts/` in the `assets` directory beside the bundle                                                                                                             |
| An update package: stored, trial, embedded, applied now or a rollback     | Only the face files its signed manifest lists as `assets/fonts/<Family>/<file>`; a file the manifest does not list is never read ([ota.md](ota.md#the-manifest)) |

Every face is read through the asset root's confined opens, as images are, so a bundle
cannot name a path. Fonts are ordinary assets in an update package, so the manifest format
does not change; a package that names a family is built for the protocol version that
supports it, and an older runner drops it by the version rule like any other package.

## When fonts load

A session's faces are registered with the text system on the main thread when the session
is installed, before its JS starts, so its first frame already draws in them, in the main
window and in every window it opens later. Registration costs about a millisecond for a few
faces; a face this process registered before (same bytes) is reused, not registered again.
Text laid out before the renderer has the session's fonts is remeasured once it does,
measured list rows and multiline inputs' wrapped height included, with no JS round trip.

A `dekto dev` reload and an update applied now register the new session's own set. Adding,
changing or removing a font in `dekto dev` is a change in `assets`, so it starts a build
and a reload, and the new session shows it without a restart.

With `--timings`, a plain bundle's launch marks `bundle read` and `fonts read` on the
launch path, and the first session marks `fonts registered` on the main thread, always
before `window ready`. A run with update settings has no `bundle read` or `fonts read`
mark, and a replaced session has no timings. Measured on a debug build with the macOS
text system and the eight fixture files in six families: reading and checking took about
65 ms, registering about 0.7 ms, and registering the same set again about 0.03 ms.

## Warnings

A font problem never fails the session. Every folder or face that did not load, and every
face the text system did not take, is reported in each session as a warning that starts
`fonts: `. The runner prints it as `[warn] fonts: …`; under `dekto dev` it arrives as a
`diagnostic` line with that text, which `dekto dev` prints as `[runner] fonts: …`. Loading warnings come first, in scan order, then the
registration ones. For example, a family whose only face is broken gives:

```
[warn] fonts: Broken/Broken.ttf: font is malformed
[warn] fonts: Broken: no face loaded, so its text uses the system font
```

| Warning                                                                                                     | Means                                                       |
| ----------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `<Family>/<file>: <check>`, such as `not a single TrueType or OpenType font` or `font has no glyph for 'm'` | The face failed a check and is skipped                      |
| `<Family>/<file>: variable font; only its default instance is drawn`                                        | The face loaded, at its default instance                    |
| `<Family>/<file>: same weight and style as <file>, which is used instead`                                   | A duplicate face, skipped                                   |
| `<Family>: no face loaded, so its text uses the system font`                                                | The family stays declared and draws as `"system"`           |
| `<Family>: no .ttf or .otf file, so the folder is not a font family`                                        | Not declared                                                |
| `<folder>: <reason>, so it is not a font family`                                                            | The folder's name breaks the rule; not declared             |
| `<Family>/<file>: the text system refused the font`, `… does not resolve the font`                          | The text system did not take a face that passed every check |
| `<Family>/<file>: fonts registered in this process reached 128 MiB; restart to load changed fonts`          | The process cap                                             |

A family that loses every face stays declared, so `__dekto.startup.fonts` still lists it
and its styles still commit; it draws in the system font. A face that failed in an earlier
session of the same process warns again in every later session that declares it.

## What remains a risk

Dekto's checks narrow what reaches the text system, but on macOS CoreGraphics and CoreText
still parse every accepted face: when it is registered, and when glyphs are shaped and
drawn during layout and paint on the main thread. Their outline, hinting, GSUB, GPOS and
`morx` parsers stay reachable. A hostile face that crashes them is not prevented, and a
hostile layout table could make shaping slow, bounded only by CoreText's own limits. This
is a stated deviation from invariant 6, of the same class as QuickJS-NG parsing the app's
JavaScript ([FONTS-1](decisions/FONTS-1.md#deviation-coretext-still-parses-app-fonts)).
Fonts come only from the app's own assets, under the same signature as its bundle.

## Not in v1

- A runtime or async font API, fonts from the network or from outside the bundle's assets.
- Declaring weights or slants in code, synthetic bold or italic, and variable-font axes
  beyond the default instance.
- WOFF, WOFF2 and collections.
- Emoji and icon fonts.
- A public API that lists the declared families, or a typed registry of family names.
- Registering fonts with macOS for other apps.
