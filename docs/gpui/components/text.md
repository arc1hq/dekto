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
  20.5 pt. A fresh one-line cut gives the same cut at those widths (it fits, and the next
  longer cut did not fit the wider width). The memo keeps its wider key, so such a label
  asks again on every frame; a shaping without wrap boundaries answers from its lines'
  widths, without walking glyphs. `kerned_truncation` pins it with a kerning test
  shaper.
- Single-row modes start from the retained max-content shape: candidate prefix and
  suffix advances come from `x_for_index` at source grapheme boundaries. Ellipsis
  advances are shaped once per adjacent font and cached in the `Truncation` box.
- The advances only choose where to start. A single-row cut fits by its shaped width
  (`shape_text` wraps at glyph positions, which carry kerning). Kerning across the cut
  makes that differ from the advances either way (CoreText sets "D…" in 20.52 pt where
  its advances sum to 21.14), so once the advances' cut fits, the next longer cuts are
  shaped while they fit, at most three (`CUT_STEPS`), and the longest that fits is kept
  (tz-6). A label laid out from scratch at a width so shows what one cut wider and
  dragged down to it shows; before tz-6 the advances' cut was kept, and a room from
  20.52 pt up to 21.14 pt showed a bare "…" fresh but "D…" when dragged. A font whose
  kerning against "…" spans more than three graphemes can still leave a fresh cut short
  of the exact one (`kerned_truncation` pins the bound with thin glyphs).
- A changed truncating width shapes the advances' cut and the next longer one (one
  probe that does not fit), plus each longer cut that fits, plus an ellipsis on a font's
  first use. Those shapings run where `ParagraphState::shaped` misses its memo, in
  measure when layout offers a new width and in paint when the leaf's own width is one
  the memo does not answer, and in paint when a span colour changes, since recolouring
  reshapes the cut at its width (a selected segment's label turning white, a colour
  hover). Text colour does not animate; a `margin` transition that changes a cut
  label's room cuts it afresh on each frame it runs, as before tz-6, now with the probe.
  An unchanged frame shapes nothing, nor does a narrower width the cut still fits.
  Width changes recompute on the GPUI thread; quiet frames reuse the retained shape.
- If the advances' cut does not fit by its shaped width (kerning or a ligature across
  the cut widens it), the backstop steps down at most three graphemes, then runs a
  binary search that shapes each candidate at the width. Multi-row caps use that search
  directly.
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
