# Text

This file covers three parts of Text's native rendering: line limits (`number_of_lines`,
`ellipsize_mode`, protocol v41), the default ink of text that declares no colour
(protocol v51) and the monospace family (`font_family`, protocol v54). Paragraph building is `tansy_gpui::paragraph` (`styled`). Shaping, the
wrapped memo and truncation are `retained::text` (`ParagraphState`, `Truncation`, `Cap`).
Selection over a Text is in [selectable text](selectable-text.md). The wire rules are in
[protocol](../../protocol.md#text-props).

## Line limits

- `number_of_lines` caps the paragraph's rows. `ellipsize_mode` is `tail` (default),
  `middle`, `head` or `clip`.
- Tail and clip work for any row count. Head and middle apply only to a single-row,
  non-selectable paragraph; with more rows or `selectable` they fold to tail when the
  paragraph builds its `Cap`.
- Paragraph source content stays full. Accessibility, word, paragraph and keyboard
  selection and copying all use the full source; only the visible geometry paints. A
  pointer hit on a generated ellipsis maps to the source cut.
- Retained ranges keep all run attributes, and the ellipsis inherits the adjacent
  retained run.

### Shaping and caching

- Capped shapes are cached by available width, separately from the full max-content
  shape. The max-content source is shaped once per content, font or metric change, never
  per width.
- A capped shape also answers every narrower width its rows still fit in (tz-3). Layout
  sizes a cut paragraph to the cut's shaped width rounded up to a whole point, and
  kerning across the cut can make that narrower than the advance estimate that chose the
  cut, so cutting again at the leaf's own width painted one grapheme fewer than layout
  measured: desk-9's 21.5 pt "Draft" tab drew a bare "…" where CoreText sets "D…" in
  20.5 pt. An exact search gives the same cut at those widths (it fits, and the next
  longer cut did not fit the wider width). The memo keeps its wider key, so such a label
  asks again on every frame; a shaping without wrap boundaries answers from its lines'
  widths, without walking glyphs. `kerned_truncation` pins it with a kerning test
  shaper.
- Single-row modes cut from the retained max-content shape: candidate prefix and suffix
  advances come from `x_for_index` at source grapheme boundaries. Ellipsis advances are
  shaped once per adjacent font and cached in the `Truncation` box.
- A changed truncating width normally shapes only the final display (plus an ellipsis on
  a font's first use). An unchanged frame shapes nothing. Width changes recompute on the
  GPUI thread; quiet frames reuse the retained shape.
- A cut that fits after reshaping is kept even when kerning across the cut changes the
  joined advance, so at the width it is cut for it may keep one grapheme fewer than an
  exact search would; the narrower widths above reuse it. Only an
  overshoot uses the backstop: at most three shorter grapheme cuts, then a binary search
  that shapes each candidate. Multi-row caps use that search directly.
- The pinned APIs are `WindowTextSystem::shape_text`, which takes a wrap width and line
  clamp (Zed `crates/gpui/src/text_system.rs:716`), and `LineWrapper::truncate_line`,
  which keeps runs while estimating width with one font
  (`crates/gpui/src/text_system/line_wrapper.rs:348`).

### Storage

Everything a capped paragraph needs beyond an uncapped one (the `Cap`, the wrapped memo's
truncated display and the ellipsis advance cache) lives in one `Truncation` box that exists
exactly while `number_of_lines` is set. An uncapped paragraph carries one null pointer and
keeps the plain shape and paint path. Each memo entry stores its wrap width as a bare
width plus a flag in existing padding. `ParagraphState` is 184 bytes in production and
`TextHit` 88 (compile-time assertions in `retained::text`): a truncated display replaces
the content in the same slot instead of adding a pointer. Inline cap fields made every
`ParagraphState` 200 bytes and slowed quiet frames over thousands of paragraphs. A larger
`text.rs` also shifted rustc's codegen-unit merge and slowed `paint::drain` in a scene with
no Text at all; that sensitivity is described in [paint loop](paint-loop.md).

## Default text ink

Text with no colour on itself or any ancestor span follows `NSColor.labelColor` of the
window's appearance, as AppKit labels do. Core keeps `color: Option<Color>`; nothing turns
an absent colour into black before the renderer.

- `paragraph::styled` seeds the root span with the window's `TextInks::label`. A span with
  no colour takes its parent span's, so an explicit ancestor colour, black included,
  always wins and only the root of an unset chain takes the label ink.
- The ink comes from the window's palette ([appearance](appearance.md#default-text-inks)).
- ActivityIndicator, the date field, Stepper, chevrons, selections and every component
  that declares a colour read no default ink. TextInput's are in
  [text input](text-input.md#value-and-placeholder-inks).

When the inks change, the palette push rebuilds every paragraph (`rebuild_paragraph`).
Run colours change and shaping does not, so the rebuild returns `Repaint` and marks both
memoised shapings `colours_current = false`; the next paint reshapes the painted one for
its colours and keeps the measured size. Truncated and hidden paragraphs pick up the ink
too.

Stage IDs: TX-1, TX-2, TX-3, DARK-TEXT-1

## Monospace family

- `font_family` is `"system"` (the default) or `"monospace"`, never a font name. It
  inherits through nested Text like `font_weight`: `paragraph::styled` carries it on each
  span and builds every run's `gpui::Font` with `style::font`, so a monospace span inside
  a system paragraph shapes only its own runs. Size and line height stay the
  paragraph root's.
- `"monospace"` is the family `NSFont.monospacedSystemFont` reports,
  `.AppleSystemUIFontMonospaced` (SF Mono), in `style::MONOSPACE_FAMILY`. GPUI's
  `AppleTextSystem::load_family` passes the name through `font_name_with_fallbacks`
  unchanged and font-kit's `SystemSource::select_family_by_name` loads it, with Regular,
  Medium, Semibold and Bold faces among others. GPUI's weight matching picks the same
  face for `normal` and `medium` in this family as in the system family; `semibold` and
  `bold` each get their own. The public name "SF Mono" is not installed system-wide
  (GPUI's `font_id` reports no font found), and Menlo is not used. Checked on macOS
  26.5.1 with a scratch program on the main thread at the pinned GPUI: the platform text
  system resolves the family directly (no fallback) in all four weights, and at 14 pt
  "iiii", "WWWW" and "mmmm" each shape 34.62 pt wide, against 13.23, 53.59 and 48.13 pt
  in the system font.
- Measurement, wrapping, truncation and paint all shape the paragraph's runs, so they use
  one font. A family change changes a run's `Font`, which `ParagraphState` treats as a
  shaping change (`Rebuild::Remeasure`); a hover, pressed, focus or inactive overlay that
  sets it remeasures the same way (`overlay::reach` counts it as text, and
  `restyle_overlay` invalidates list rows as for `font_weight`).
- The run's font is built when the paragraph is rebuilt, never per frame; the family is a
  static string, and GPUI caches the face it resolves per `Font`.
- Tests shape through `tests::font_family::FamilyAdvances`, a text system whose
  monospace face has one advance for every glyph and whose system face does not,
  because GPUI's test shaper advances every glyph alike in every font.
