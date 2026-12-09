# FONTS-1: Dekto checks app fonts and renames them in memory before CoreText reads them

## Context

Apps want their own fonts. An app ships each family as a folder of face files under
`assets/fonts/<Family>/`, and `fontFamily` names the folder. The bytes come with the
app's bundle or update package, so AGENTS.md invariant 6 applies: a malformed or hostile
file must produce a reported error, never a panic, a hang or memory unsafety.

On macOS, GPUI hands font bytes to CoreGraphics and CoreText. Those are C and
Objective-C parsers that Dekto cannot make memory-safe. GPUI's own loader also has
traps:

- font-kit's collection and data-fork unpackers (pinned rev `94b0f28`,
  `loaders/core_text.rs`) index without bounds checks, so a hostile collection header
  panics.
- GPUI drops a face with no glyph for `m`, or with odd traits, with only a log line, and
  the family then draws in Helvetica.
- GPUI matches a family by the names inside the file. A file can claim `.SFNS`,
  `.AppleSystemUIFont` or `Helvetica` (measured in the cf-d probe), so a face could take
  over system text or clash with an installed font's PostScript name. GPUI also caches
  each family name it has resolved and never clears that cache, so a changed file under
  an old name would not show until restart.

## Decision

- **Dekto's own checks run first**, in `dekto_assets::fonts::check`, on a loading
  thread, never on the main thread. In order:
  1. **Size:** at most `MAX_FONT_BYTES` (8 MiB, the update package asset cap).
  2. **Magic:** exactly `00 01 00 00` or `OTTO`. WOFF, WOFF2, `ttcf` collections, `true`
     and `typ1` are refused, so font-kit's unpackers are never reached.
  3. **Table directory:** Dekto walks it itself. Every table must lie inside the file and
     after the directory, and no tag may repeat. ttf-parser alone would skip an optional
     table that points outside the file, and CoreText would still read it.
  4. **Banned tables:** no colour, bitmap or SVG glyph tables (`SVG `, `sbix`, `CBDT`,
     `CBLC`, `EBDT`, `EBLC`, `EBSC`, `bdat`, `bloc`, `COLR`, `CPAL`). AAT layout tables are
     accepted.
  5. **Parser:** ttf-parser 0.25.1 must parse the face, and `cmap`, `name` and `OS/2` must
     parse. ttf-parser is safe Rust and is already linked through GPUI.
  6. **Names:** the family name (ID 16, else 1) and the PostScript name (ID 6) must be
     readable from a Windows Unicode or Mac Roman record. Each must be non-empty, have no
     control characters, and be at most `MAX_FONT_NAME_BYTES` (256). They are used only
     in warnings.
  7. **Glyph for `m`:** `m` must map to a real glyph.
  8. **Weight:** `usWeightClass` must be from 1 to 1000.
- **Each refusal is a typed `FontError`.** Its message names the check and never the
  file's bytes or its internal names. Only that face is skipped: the session runs on,
  and the family falls back to the system font.
- **Variable fonts are accepted** and drawn at their default instance only.
- **Every accepted face is renamed in memory.** Its name becomes `DektoFace-` followed by
  the first 20 hex digits of SHA-256 over the original bytes. `dekto_assets::fonts::renamed`
  writes a copy of the face:
  - It appends a new `name` table with only the face name and `Regular`.
  - It points the directory's `name` record at the new table.
  - It recomputes `head.checkSumAdjustment`.
  - Every other table stays byte-identical, and the copy is never written to disk.
  - Only the renamed copy reaches GPUI, and GPUI is only ever asked for `DektoFace-…`
    names and the two generic families.

- **Each new face is registered once per process and verified** (`dekto_gpui::fonts`), on
  the main thread when its session is installed, before the session's JS starts. GPUI gets
  the renamed bytes as `Cow::Borrowed`, one face per `add_fonts` call, so one refusal
  cannot drop the others. The face counts only if `resolve_font` of its `DektoFace-…`
  name then gives an id whose `get_font_for_id(id).family` is that name: GPUI resolves a
  family it dropped to a fallback, whose font names the fallback's family. Measured on
  macOS 27.2 (cf-3): every renamed fixture face resolves under its own name and shapes
  with its own `hmtx` advances (Inter, Fira Mono 500, the variable Noto Sans Hebrew at
  its default instance, the CFF EB Garamond italic), and an unknown `DektoFace-…` name
  resolves to Helvetica, so it fails verification.
- **A failed face fails for the process.** A face the text system refused, or does not
  resolve, is remembered as failed and not tried again; every later session that declares
  it gets its warning again. A face refused by the process cap of 128 MiB is not
  remembered, so a later session gets the same refusal and warning. (The cf-d design said
  each warning is reported once.)

How an app uses fonts, the limits and the warnings are in [fonts.md](../fonts.md).

## Why

- **The checks narrow what reaches CoreText.**
  - The magic check keeps font-kit's panicking code out of reach.
  - Banning colour, bitmap and SVG tables keeps CoreText's PNG and SVG decoders and its
    colour paint graphs away from app bytes.
  - The directory walk means ttf-parser and CoreText read the same tables.
  - Refusing a face without `m` turns GPUI's silent fallback to Helvetica into a clear
    warning.
- **The rename settles naming.**
  - No registered face can claim a system name, because none starts with `.`.
  - No PostScript name can clash with an installed font's.
  - Each face is its own one-face family, so Dekto's matcher alone picks faces.
  - Changed bytes get a new name, so GPUI's never-cleared caches cannot serve stale
    results.
  - Equal bytes get the same name, so a face is registered once per process.
- **Why ttf-parser.** GPUI already locks 0.25.1, so the binary does not grow. The
  workspace pin reuses that exact version.

## Cost of the face name

The face name hashes every byte of the face, at about 1.8 ms per MiB (the figure
[ota.md](../ota.md) uses for SHA-256).

- In dev, the hash runs on the loading thread, off the main thread.
- A packaged app without updates hashes on the launch path, before the first window:
  - a typical app with a few faces pays 1 to 3 ms;
  - at the 32 MiB per-session font cap it pays about 58 ms (an estimate, not measured).
- An update package can skip the hash, because its signed manifest already states each
  file's SHA-256.
- The renamed copy is a few hundred bytes longer than the file, so it can exceed
  `MAX_FONT_BYTES`. The limit applies to the file the app ships.

## Deviation: CoreText still parses app fonts

These checks do not make CoreText safe on a hostile font. After Dekto's checks,
CoreGraphics and CoreText still parse the renamed bytes: on registration, and when they
shape and rasterize glyphs during layout and paint on the main thread. Their outline,
hinting, GSUB, GPOS and `morx` parsers stay reachable. A hostile face that crashes them is
not prevented, and a hostile layout table could make shaping slow, bounded only by
CoreText's own limits. This is a stated deviation from invariant 6. It is the same class
of risk as QuickJS-NG, the C engine that already parses the app's JavaScript.

What limits the risk:

- the checks above;
- the byte caps;
- fonts come only from the app's own assets, under the same signature as its bundle.

Dekto does not walk every glyph outline before registration. A walk would cost
milliseconds per face, and it would still leave hinting and layout tables unchecked.

## What the code must keep doing

- Never pass font bytes to GPUI that have not passed `check` and been renamed by
  `renamed`. Never use GPUI's Owned font path for app fonts: it routes to font-kit's
  unpackers.
- Never name a face to GPUI by a name read from the file.
- Keep `MAX_FONT_BYTES` equal to the image and update asset cap (pinned by a test in
  `dekto-assets`).
- Keep the hostile-input tests: truncation at every 997th prefix, corrupt directory
  bytes, each refusal, and the rename's byte-identity and checksum checks.
