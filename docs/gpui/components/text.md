# Text

This file covers three parts of Text's native rendering: line limits (`number_of_lines`,
`ellipsize_mode`, protocol v41), the default ink of text that declares no colour
(protocol v51), the monospace family (`font_family`, protocol v54), italic, underline
and strikethrough (`font_style`, `text_decoration_line`, `text_decoration_color`, protocol
v61), tabular digits (`font_numeric_spacing`, protocol v62) and the app's own font
families (`font_family`, protocol v67). Paragraph building is `dekto_gpui::paragraph` (`styled`). Shaping, the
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

- `font_family` is `"system"` (the default), `"monospace"`, or a family the app declares
  ([custom families](#custom-families)). It inherits through nested Text like `font_weight`: `paragraph::styled` carries it on each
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
- Tests shape through `tests::support::faces::FamilyAdvances`, a text system whose
  monospace face has one advance for every glyph and whose system face does not,
  because GPUI's test shaper advances every glyph alike in every font.

## Italic, underline and strikethrough

- `font_style: "italic"` sets the run's `gpui::Font::style` to `FontStyle::Italic` in
  `style::font`, beside the family and weight, so measurement, wrapping, truncation and
  paint shape the italic face, and the ellipsis advance cache (keyed by `Font`) keeps its
  own italic entry. GPUI's macOS text system picks the face with font-kit's
  `find_best_match` on style and weight from the family's CoreText collection, which
  holds an italic at every weight of both `.AppleSystemUIFont` and
  `.AppleSystemUIFontMonospaced` (st-d's CoreText listing). That the platform renders the
  selected italic face was not run: the tests shape through a fake text system.
  A `font_style` change changes a run's `Font`, so it remeasures like a family change.
- `text_decoration_line` and `text_decoration_color` become the run's
  `TextRun::underline` and `strikethrough` (`style::decorations`), 1 logical point thick
  (`style::DECORATION_THICKNESS`), solid. GPUI draws both while painting the line
  (`WrappedLine::paint`): an underline at the line's top padding plus ascent plus 0.618 of
  its descent, a strikethrough a quarter of the ascent below the midpoint between the
  line's top and its baseline. Its
  painter extends a stroke into the next run only while the next run's stroke style
  equals the one it resolved, which carries `Some(colour)`. So a declared colour (times
  the span's nested opacity, applied in `push_run`) merges adjacent runs into one stroke,
  and a line without a colour, which GPUI resolves to each run's own text colour, is
  stroked once per run. A wrapped run is stroked on each row, and the ellipsis copies the
  run it replaces, line included. Ancestor opacity reaches the strokes through GPUI's
  element opacity, as it reaches glyphs.
- Spans carry the line whole and the colour on their own (`paragraph::Span`), so a
  nested `"none"` cancels the parent's line for its runs and their descendants unless one
  declares a line again.
- Decorations are paint-only: `Style::same_layout` ignores them and `ParagraphState`
  compares only each run's length and `Font` for shaping, so a change or a hover overlay
  is `Rebuild::Repaint`. The repaint reshapes the cached line once with the new runs (as
  for a colour change) and keeps the measured size: no Taffy measure runs
  (`tests::text_emphasis`).
- While the oracle's underline probe is on (`tests::probe::strokes`), every run carries
  the probe underline and no declared stroke, so the differential compares exactly one
  underline per run; `tests::text_emphasis` checks the declared strokes with the probe off.
- TextInput applies `font_style` only. Its one underline is the marked-text underline.
- Accessibility: a paragraph publishes as a label with its text as the value, with no
  text-range nodes, and accesskit_macos reports italic, underline and strikethrough only
  from text-range nodes. VoiceOver announces none of them, as it does not announce bold.
  A strikethrough that carries meaning needs an `accessibilityLabel` or state from the
  app.
- Measured against AppKit on screen (desk-19, 14 pt, 2x): the 1 pt thickness, the italic
  face and slant, the decoration colours and tabular digit pitch (8.667 pt) match an
  `NSTextField`; GPUI places the underline and the strikethrough one device pixel (0.5 pt)
  lower than `NSUnderlineStyleSingle` and AppKit's strikethrough, an accepted divergence that
  comes from GPUI's placement rule.

## Tabular digits

- `font_numeric_spacing: "tabular"` sets the run's `gpui::Font::features` to OpenType
  `tnum` on, in `style::font` beside the family, weight and face; `"proportional"` and no
  value take GPUI's default (empty) features. GPUI's macOS text system applies a font's
  features as CoreText feature settings when it loads the family
  (`gpui_apple::open_type::apply_features_and_fallbacks`), once per family and feature
  list, and caches the resolved face per `Font`.
- `Font` is cloned into every run, so the tabular list is built once (`style::TABULAR`, a
  `LazyLock`) and each run copies its `Arc`; the default list is GPUI's own shared one.
  Building a paragraph's fonts allocates nothing (`tests::tabular_numbers` checks the
  pointers).
- Measurement, wrapping, truncation and paint shape the same runs, so a spacing change
  changes a run's `Font` and remeasures like a family or face change (`Rebuild::Remeasure`;
  `Style::same_layout` counts the field as layout). An overlay that sets it remeasures the
  paragraph or input (`overlay::reach` counts it as text) and invalidates measured list
  rows (`restyle_overlay`), as `font_style` does. Spans inherit it like `font_style`, so a
  span declaring `"proportional"` cancels an enclosing `"tabular"`.
- TextInput applies it through its one `Look` font, so caret, selection and hit testing
  use the tabular advances paint uses.
- Tests shape through `tests::support::faces::FamilyAdvances`, whose system faces give
  `1` a narrower advance than other digits and whose tabular variants (a font whose
  features hold `tnum` 1) give every digit the `0` advance.
- Not run: that SF and SF Mono draw tabular figures through CoreText on screen (the
  manager's desk check). The headless tests prove the feature list reaches GPUI's text
  system, not what CoreText does with it.

## Custom families

- A `font_family` other than the two generic names is a family the app ships in
  `assets/fonts/<Family>/` and the session declares in Startup's `fonts`; the folder
  rule, matching, formats, limits and warnings are in [fonts](../../fonts.md). JS
  refuses an undeclared name when it creates or updates the element, and decode refuses
  it with `unknown variant`, so a `FontFamily::Named` that reaches the renderer is
  always declared.
- `style::font` maps it through the session's `fonts::SessionFonts`: the face the CSS
  matcher (`fonts::matching::choose`) picked at registration for the run's weight and
  slant, as a `gpui::Font` whose family is the face's `DektoFace-…` name and whose weight
  and style are the face's own, so GPUI's match among the one face it knows under that
  name is exact. The declared `font_numeric_spacing` replaces the face font's features.
  A declared family with no verified face draws as `"system"` at the requested weight
  and slant; a name GPUI has not verified never reaches it. No bold or italic is
  synthesized: a family with only a Regular face draws every weight and `italic` in it.
- Every other rule of the monospace family holds unchanged: the family inherits span by
  span, a named span shapes only its own runs, a family change (a patch or an overlay
  that sets it) is a layout change that remeasures, and measured list rows carry it into
  their metrics. Each face font is built once at registration and cloned into runs, so
  building a paragraph's fonts allocates nothing new.
- The retained renderer holds the session's `SessionFonts` (`Renderer::use_fonts`, called
  from prepaint with `SessionCore.fonts`). When a session's fonts differ from the ones
  text was built with, every paragraph and input is re-read once, so text laid out before
  the session's fonts arrived remeasures in its face; the same fonts, or two empty sets,
  change nothing.
- Tests: `tests::font_matching` (the matcher table), `tests::custom_fonts` (registration,
  dedup by face name, the process byte cap, a per-app registry),
  `tests::declared_fonts` (named runs, overlays, TextInput, measured rows, a family with
  no verified face), `tests::session_fonts` (a session's fonts reach its secondary
  windows) and the `dekto-gpui-platform-fonts` binary, which checks renamed faces on the
  real macOS text system ([README](../README.md#test-layout)).
- Not run: the test bench's Fonts card on screen (the manager's desk check).
