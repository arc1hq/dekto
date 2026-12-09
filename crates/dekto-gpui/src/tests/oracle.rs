//! Differential oracle: the same batches drive the retained renderer and the legacy
//! element renderer in two identical headless windows, then the frames GPUI drew after
//! each commit are compared.
//!
//! Compared exactly (epsilon 0): every node's painted bounds (absent in both when hidden,
//! detached or inline); every painted quad's bounds, clip, fill, border colour, border
//! widths and corner radii, as a multiset because the retained renderer batches quads
//! into layers and so assigns different draw-order numbers; every paragraph's text-leaf
//! bounds, line height and wrapped line layouts; every painted drop shadow's bounds,
//! clip, colour, blur and corner radii, from the rendered scene; and, with the underline
//! probe, every visible text run's painted origin, width and colour. Glyph sprites are
//! not comparable: GPUI's headless text system rasterizes nothing, so the scene records
//! no glyphs. Which of two primitives whose drawn areas overlap is on top is compared
//! too, except for run ink that leaves its line's box against a quad that misses the box,
//! which GPUI does not order (`escaped_ink`).
use super::{legacy::LegacySurface, *};
use dekto_core::ApplyError;
use gpui::{Entity, VisualTestContext};

/// Debug text of a primitive with signed zeros unified: `-0.0 == 0.0` draws the same
/// pixel, and the two renderers reach some zero coordinates by different arithmetic.
fn key(value: &impl std::fmt::Debug) -> String {
    format!("{value:?}").replace("-0px", "0px")
}

/// Length, unwrapped width and wrap points of each line.
fn describe<'a>(
    lines: impl IntoIterator<Item = &'a gpui::WrappedLineLayout>,
) -> Vec<(usize, gpui::Pixels, Vec<gpui::WrapBoundary>)> {
    lines
        .into_iter()
        .map(|line| {
            (
                line.len(),
                line.unwrapped_layout.width,
                line.wrap_boundaries.to_vec(),
            )
        })
        .collect()
}

/// Every painted quad as a sorted multiset: layers change draw-order numbers only.
fn painted_quads(cx: &mut VisualTestContext) -> Vec<String> {
    let mut quads: Vec<String> = cx
        .update(|window, _| window.painted_quads())
        .iter()
        .map(|quad| {
            key(&(
                quad.bounds,
                quad.content_mask.bounds,
                quad.background,
                quad.border_color,
                quad.corner_radii,
                quad.border_widths,
                quad.border_style,
            ))
        })
        .collect();
    quads.sort_unstable();
    quads
}

/// Every painted drop shadow as a sorted multiset, keyed as in `stacking`.
fn painted_shadows(cx: &mut VisualTestContext) -> Vec<String> {
    let mut shadows: Vec<String> = cx.update(|window, _| {
        window
            .rendered_scene()
            .shadows
            .iter()
            .map(shadow_key)
            .collect()
    });
    shadows.sort_unstable();
    shadows
}

/// Every visible probe underline, one per painted text run segment, as a sorted multiset.
fn painted_runs(cx: &mut VisualTestContext) -> Vec<String> {
    let mut runs: Vec<String> = cx
        .update(|window, _| window.painted_underlines())
        .iter()
        // Under a fully transparent ancestor the retained renderer's baked opacity makes
        // runs that differ only in alpha identical, and GPUI merges them; the element
        // renderer kept them apart. Neither draws a visible pixel.
        .filter(|underline| underline.color.a > 0.0)
        .map(|underline| {
            key(&(
                underline.bounds,
                underline.content_mask.bounds,
                underline.color,
                underline.thickness,
                underline.wavy,
            ))
        })
        .collect();
    runs.sort_unstable();
    runs
}

/// A horizontal strip of the frame, in device pixels.
struct Band {
    top: gpui::ScaledPixels,
    bottom: gpui::ScaledPixels,
}

impl Band {
    fn meets(&self, bounds: &gpui::Bounds<gpui::ScaledPixels>) -> bool {
        bounds.top() < self.bottom && bounds.bottom() > self.top
    }
}

/// What the retained renderer painted for one paragraph, which `compare_node` asserts the
/// element renderer painted too.
struct Paragraph {
    bounds: gpui::Bounds<gpui::Pixels>,
    line_height: gpui::Pixels,
    lines: Vec<std::sync::Arc<gpui::WrappedLineLayout>>,
    align: gpui::TextAlign,
}

/// A painted row whose probe underline leaves the row's box: the strip the underline can
/// occupy, and the box of the row's line rounded outward to device pixels.
struct EscapedRow {
    strip: Band,
    line_box: gpui::Bounds<gpui::ScaledPixels>,
}

impl EscapedRow {
    /// Whether GPUI orders a quad drawn at `quad` against this row's ink by tree order.
    /// The line's layer is its box within the line's content mask, rounded outward to
    /// device pixels. `mask` is that content mask as the underline carries it, already
    /// rounded outward, so one device pixel in from each of its sides lies within the
    /// mask itself, and the rounded box within that lies within the layer. A quad that
    /// meets it meets the layer, and is ordered against the line like any two
    /// overlapping primitives.
    fn orders(
        &self,
        quad: &gpui::Bounds<gpui::ScaledPixels>,
        mask: &gpui::Bounds<gpui::ScaledPixels>,
    ) -> bool {
        let inset = gpui::point(gpui::ScaledPixels(1.0), gpui::ScaledPixels(1.0));
        let within_mask =
            gpui::Bounds::from_corners(mask.origin + inset, mask.bottom_right() - inset);
        let layer = self.line_box.intersect(&within_mask);
        !layer.is_empty() && quad.intersects(&layer)
    }
}

/// GPUI's private `Window::cover_bounds`: `bounds` in device pixels, rounded outward.
fn cover(bounds: gpui::Bounds<gpui::Pixels>, scale: f32) -> gpui::Bounds<gpui::ScaledPixels> {
    let left = (f32::from(bounds.left()) * scale).floor();
    let top = (f32::from(bounds.top()) * scale).floor();
    let right = (f32::from(bounds.right()) * scale).ceil().max(left);
    let bottom = (f32::from(bounds.bottom()) * scale).ceil().max(top);
    gpui::Bounds::from_corners(
        gpui::point(gpui::ScaledPixels(left), gpui::ScaledPixels(top)),
        gpui::point(gpui::ScaledPixels(right), gpui::ScaledPixels(bottom)),
    )
}

/// GPUI's private `line_paint_bounds` (`crates/gpui/src/text_system/line.rs`): the box
/// `paint_line` layers a line's glyphs and underlines over, from `origin`, with each row
/// aligned in `align_width`.
fn line_box(
    origin: gpui::Point<gpui::Pixels>,
    line: &gpui::WrappedLineLayout,
    line_height: gpui::Pixels,
    align: gpui::TextAlign,
    align_width: gpui::Pixels,
) -> gpui::Bounds<gpui::Pixels> {
    let layout = &line.unwrapped_layout;
    let rows = line.wrap_boundaries.len() + 1;
    let mut bounds = gpui::Bounds::new(origin, size(layout.width, line_height * rows));
    if align == gpui::TextAlign::Left || layout.len == 0 {
        return bounds;
    }
    let row_ends = line
        .wrap_boundaries
        .iter()
        .map(|wrap| layout.runs[wrap.run_ix].glyphs[wrap.glyph_ix].position.x)
        .chain([layout.width]);
    let mut row_start = gpui::Pixels::ZERO;
    for (row, row_end) in row_ends.enumerate() {
        let width = row_end - row_start;
        let offset = match align {
            gpui::TextAlign::Left => gpui::Pixels::ZERO,
            gpui::TextAlign::Center => (align_width - width) / 2.,
            gpui::TextAlign::Right => align_width - width,
        };
        bounds = bounds.union(&gpui::Bounds::new(
            gpui::point(origin.x + offset, origin.y + line_height * row),
            size(width, line_height),
        ));
        row_start = row_end;
    }
    bounds
}

/// Every painted row whose probe underline leaves the row's box.
///
/// GPUI paints each line inside `Window::paint_layer` over the line's box
/// (`crates/gpui/src/text_system/line.rs:556`), so the line's glyphs and underlines
/// take that box's draw order wherever they land. A line height below the font's ascent
/// and descent puts the underline outside its row, and a quad that meets the underline
/// but not the box has no order against it: which is on top depends on which other
/// primitives each renderer's layers happen to meet (the retained renderer's quad runs
/// share one layer). Such pairs are left out of the stacking comparison; a quad that
/// meets the box is ordered against the line's ink by tree order in both renderers,
/// wherever the ink lies (`EscapedRow::orders`). Every other underline lies within its
/// own row's height, and the line's box spans from the paragraph's left edge past every
/// row's end, so a quad that meets such an underline meets the box. One device pixel of
/// slack on each side covers GPUI's rounding of the underline, so a row whose underline
/// comes that close to its edge counts as leaving it. A line whose box has no area paints
/// without a layer, so its ink is ordered by its own bounds, and its rows are not listed.
/// Line tops advance as both renderers advance them, so each box is GPUI's to the bit.
fn escaped_ink(paragraphs: &[Paragraph], scale: f32) -> Vec<EscapedRow> {
    let thickness = probe::strokes(None, None)
        .0
        .expect("the oracle enables the probe")
        .thickness;
    let slack = px(1.0 / scale);
    let mut escaped = Vec::new();
    for paragraph in paragraphs {
        let line_height = paragraph.line_height;
        let mut line_top = paragraph.bounds.origin.y;
        for line in &paragraph.lines {
            let layout = &line.unwrapped_layout;
            let offset = gpui::underline_y_offset(line_height, layout.ascent, layout.descent);
            let inside = offset >= slack && offset + thickness <= line_height - slack;
            let rows = line.wrap_boundaries.len() + 1;
            let paint_box = line_box(
                gpui::point(paragraph.bounds.origin.x, line_top),
                line,
                line_height,
                paragraph.align,
                paragraph.bounds.size.width,
            );
            if !inside && !paint_box.is_empty() {
                let line_box = cover(paint_box, scale);
                for row in 0..rows {
                    let row_top = line_top + line_height * row;
                    escaped.push(EscapedRow {
                        strip: Band {
                            top: (row_top + offset - slack).scale(scale),
                            bottom: (row_top + offset + thickness + slack).scale(scale),
                        },
                        line_box,
                    });
                }
            }
            line_top += line_height * rows;
        }
    }
    escaped
}

/// The part of a primitive its content mask lets through, which GPUI orders it by
/// (`Scene::insert_primitive`).
fn drawn(
    bounds: &gpui::Bounds<gpui::ScaledPixels>,
    mask: &gpui::ContentMask<gpui::ScaledPixels>,
) -> gpui::Bounds<gpui::ScaledPixels> {
    bounds.intersect(&mask.bounds)
}

/// For every pair of primitives whose drawn areas overlap, which is drawn on top, keyed
/// by content so the two renderers' scenes can be compared although their order numbers
/// differ. An underline in an `escaped` row is compared only against quads its line
/// orders (`escaped_ink`).
///
/// GPUI orders each primitive by its bounds within its content mask, and draws a quad
/// without a fill as its edge strips, each masked to its strip (`Window::paint_quad`).
/// Two primitives whose drawn areas do not meet share no pixel, and no order holds
/// between them: the retained renderer's quad runs order whole boxes, the element
/// renderer orders each strip alone. GPUI sorts each primitive kind by order, keeping
/// insertion order among equals, and draws an order's quads before its underlines (glyph
/// sprites follow underlines). So a quad's position in the sorted list is its draw
/// position among quads, and an underline covers a quad exactly when its order is not
/// lower. Shadows sort before quads of the same order, so a shadow covers a quad only
/// when its order is higher, and are ordered by their moved box, without the blur GPUI
/// draws around it (`Scene::insert_primitive`): only overlaps of those boxes are compared.
fn stacking(cx: &mut VisualTestContext, escaped: &[EscapedRow]) -> Vec<(String, String, bool)> {
    let (quads, underlines, shadows) = cx.update(|window, _| {
        (
            window.painted_quads(),
            window.painted_underlines(),
            window.rendered_scene().shadows.clone(),
        )
    });
    let quads: Vec<(String, gpui::Bounds<gpui::ScaledPixels>, u32)> = quads
        .iter()
        .map(|quad| {
            (
                quad_key(quad),
                drawn(&quad.bounds, &quad.content_mask),
                quad.order,
            )
        })
        .collect();
    let mut keys: Vec<&String> = quads.iter().map(|(key, ..)| key).collect();
    keys.sort_unstable();
    let unique = |key: &String| keys.iter().filter(|other| **other == key).count() == 1;
    let shadows: Vec<(String, gpui::Bounds<gpui::ScaledPixels>, u32)> = shadows
        .iter()
        .map(|shadow| {
            (
                shadow_key(shadow),
                drawn(&shadow.bounds, &shadow.content_mask),
                shadow.order,
            )
        })
        .collect();
    let mut shadow_keys: Vec<&String> = shadows.iter().map(|(key, ..)| key).collect();
    shadow_keys.sort_unstable();
    let single_shadow =
        |key: &String| shadow_keys.iter().filter(|other| **other == key).count() == 1;
    let mut relations = Vec::new();
    for (index, (shadow, shadow_bounds, shadow_order)) in shadows.iter().enumerate() {
        if !single_shadow(shadow) {
            continue;
        }
        for (other, other_bounds, _) in shadows.iter().skip(index + 1) {
            if single_shadow(other) && shadow_bounds.intersects(other_bounds) {
                relations.push(ordered(shadow, other, true));
            }
        }
        for (quad, bounds, order) in &quads {
            if unique(quad) && bounds.intersects(shadow_bounds) {
                relations.push(ordered(quad, shadow, shadow_order > order));
            }
        }
    }
    for (index, (first, first_bounds, _)) in quads.iter().enumerate() {
        for (second, second_bounds, _) in quads.iter().skip(index + 1) {
            if unique(first) && unique(second) && first_bounds.intersects(second_bounds) {
                // Later in the sorted list is drawn later, on top.
                relations.push(ordered(first, second, true));
            }
        }
    }
    for underline in underlines
        .iter()
        .filter(|underline| underline.color.a > 0.0)
    {
        let line = underline_key(underline);
        let ink = drawn(&underline.bounds, &underline.content_mask);
        let rows: Vec<&EscapedRow> = escaped
            .iter()
            .filter(|row| row.strip.meets(&underline.bounds))
            .collect();
        for (quad, bounds, order) in &quads {
            if unique(quad)
                && bounds.intersects(&ink)
                && rows
                    .iter()
                    .all(|row| row.orders(bounds, &underline.content_mask.bounds))
            {
                relations.push(ordered(quad, &line, underline.order >= *order));
            }
        }
        for (shadow, bounds, order) in &shadows {
            if single_shadow(shadow)
                && bounds.intersects(&ink)
                && rows
                    .iter()
                    .all(|row| row.orders(bounds, &underline.content_mask.bounds))
            {
                relations.push(ordered(shadow, &line, underline.order >= *order));
            }
        }
    }
    relations.sort_unstable();
    relations.dedup();
    relations
}

/// The stacking comparison's key of a quad. The content mask tells apart the edge strips
/// GPUI draws for one quad without a fill.
pub(super) fn quad_key(quad: &gpui::Quad) -> String {
    key(&(
        quad.bounds,
        quad.content_mask.bounds,
        quad.background,
        quad.border_color,
        quad.border_widths,
    ))
}

/// The stacking comparison's key of a drop shadow.
fn shadow_key(shadow: &gpui::Shadow) -> String {
    key(&(
        "shadow",
        shadow.bounds,
        shadow.content_mask.bounds,
        shadow.color,
        shadow.blur_radius,
        shadow.corner_radii,
    ))
}

/// The stacking comparison's key of an underline.
pub(super) fn underline_key(underline: &gpui::Underline) -> String {
    key(&(underline.bounds, underline.color))
}

/// `(a, b, b_on_top)` with `a` and `b` in a canonical order.
fn ordered(first: &str, second: &str, second_on_top: bool) -> (String, String, bool) {
    if first <= second {
        (first.to_owned(), second.to_owned(), second_on_top)
    } else {
        (second.to_owned(), first.to_owned(), !second_on_top)
    }
}

/// The quads and underlines of one renderer's latest frame.
pub(super) struct Primitives {
    pub(super) quads: Vec<gpui::Quad>,
    pub(super) underlines: Vec<gpui::Underline>,
}

/// Both renderers' latest frames.
pub(super) struct Frames {
    pub(super) retained: Primitives,
    pub(super) legacy: Primitives,
}

fn primitives(cx: &mut VisualTestContext) -> Primitives {
    let (quads, underlines) =
        cx.update(|window, _| (window.painted_quads(), window.painted_underlines()));
    Primitives { quads, underlines }
}

pub(super) struct Oracle {
    retained: (VisualTestContext, Entity<Surface>),
    legacy: (VisualTestContext, Entity<LegacySurface>),
    _probe: probe::Guard,
}

fn window<V: 'static + gpui::Render>(
    build: impl FnOnce(&mut gpui::Window, &mut gpui::Context<V>) -> V + 'static,
) -> (VisualTestContext, Entity<V>) {
    let mut app = TestAppContext::single();
    let window = app.open_active_window(size(px(640.0), px(480.0)), move |window, cx| {
        build(window, cx)
    });
    let view = window.root(&mut app).expect("test window root");
    (VisualTestContext::from_window(window.into(), &app), view)
}

impl Oracle {
    pub(super) fn new() -> Self {
        let probe = probe::enable();
        Self {
            retained: window(|window, cx| surface(Rc::new(|_| {}), window, cx)),
            legacy: window(|_, _| LegacySurface {
                tree: rooted_tree(),
                root: id(0),
                // The retained surface's unset background under the test window's
                // fallback palette, which is the Light window colour.
                background: [255, 255, 255, 255].into(),
                failed: false,
                event: Rc::new(|_| {}),
            }),
            _probe: probe,
        }
    }

    /// Applies `ops` to both renderers; both must accept or reject it identically.
    pub(super) fn commit(&mut self, ops: &[Op]) -> Result<(), ApplyError> {
        let (cx, view) = &mut self.retained;
        let retained =
            cx.update(|_, cx| view.update(cx, |view, cx| view.apply(batch(ops.to_vec()), cx)));
        let (cx, view) = &mut self.legacy;
        let legacy = cx.update(|_, cx| {
            view.update(cx, |view, cx| {
                if view.failed {
                    return Ok(());
                }
                let result = view.tree.apply(batch(ops.to_vec())).map(|_| ());
                view.failed = result.is_err();
                cx.notify();
                result
            })
        });
        assert_eq!(retained, legacy, "both renderers decide each batch alike");
        retained
    }

    /// Redraws both windows without a tree change.
    pub(super) fn refresh(&mut self) {
        for cx in [&mut self.retained.0, &mut self.legacy.0] {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
        }
    }

    /// Asserts that the latest frames agree; `context` names the step in failures.
    pub(super) fn compare(&mut self, context: &str) {
        let ids = self.ids();
        for &node in &ids {
            self.compare_node(context, node);
        }
        let escaped = self.escaped_ink(&ids);
        assert_eq!(
            painted_quads(&mut self.retained.0),
            painted_quads(&mut self.legacy.0),
            "{context}: painted quads"
        );
        assert_eq!(
            painted_shadows(&mut self.retained.0),
            painted_shadows(&mut self.legacy.0),
            "{context}: painted shadows"
        );
        assert_eq!(
            painted_runs(&mut self.retained.0),
            painted_runs(&mut self.legacy.0),
            "{context}: painted text runs"
        );
        assert_eq!(
            stacking(&mut self.retained.0, &escaped),
            stacking(&mut self.legacy.0, &escaped),
            "{context}: which of two overlapping primitives is drawn on top"
        );
    }

    /// Whether the stacking comparison of the latest frames orders the primitives keyed
    /// `first` and `second` (`quad_key`, `underline_key`) against each other.
    pub(super) fn compares(&mut self, first: &str, second: &str) -> bool {
        let ids = self.ids();
        let escaped = self.escaped_ink(&ids);
        stacking(&mut self.retained.0, &escaped)
            .iter()
            .any(|(one, other, _)| {
                (one == first && other == second) || (one == second && other == first)
            })
    }

    /// Whether `escaped_ink` counts the row of the underline at `bounds` as leaving its box.
    pub(super) fn escapes(&mut self, bounds: &gpui::Bounds<gpui::ScaledPixels>) -> bool {
        let ids = self.ids();
        self.escaped_ink(&ids)
            .iter()
            .any(|row| row.strip.meets(bounds))
    }

    /// Every node of the retained renderer's tree.
    fn ids(&mut self) -> Vec<NodeId> {
        let (cx, view) = &mut self.retained;
        cx.update(|_, cx| view.read(cx).tree(cx).nodes().map(NodeRef::id).collect())
    }

    /// `escaped_ink` of the paragraphs the retained renderer painted, which
    /// `compare_node` has asserted the element renderer painted alike.
    fn escaped_ink(&mut self, ids: &[NodeId]) -> Vec<EscapedRow> {
        let (cx, view) = &mut self.retained;
        let (paragraphs, scale) = cx.update(|window, cx| {
            let renderer = &view.read(cx).renderer;
            let paragraphs: Vec<Paragraph> = ids
                .iter()
                .filter_map(|&node| renderer.painted_lines(node))
                .map(|painted| Paragraph {
                    bounds: painted.bounds,
                    line_height: painted.line_height,
                    lines: painted.lines,
                    align: painted.align,
                })
                .collect();
            (paragraphs, window.scale_factor())
        });
        escaped_ink(&paragraphs, scale)
    }

    fn compare_node(&mut self, context: &str, node: NodeId) {
        let (cx, view) = &mut self.retained;
        let bounds = painted(cx, view, node);
        let text = cx.update(|_, cx| view.read(cx).renderer.painted_lines(node));
        let number = node.get();
        assert_eq!(
            bounds,
            bounds::legacy(node),
            "{context}: bounds of node {number}"
        );
        let legacy = legacy::text_layout(node);
        assert_eq!(
            text.is_some(),
            legacy.is_some(),
            "{context}: node {number} painted text in one renderer only"
        );
        let (Some(text), Some(legacy)) = (text, legacy) else {
            return;
        };
        assert_eq!(
            text.bounds,
            legacy.bounds(),
            "{context}: text bounds of {number}"
        );
        assert_eq!(
            text.line_height,
            legacy.line_height(),
            "{context}: line height of {number}"
        );
        assert_eq!(
            describe(text.lines.iter().map(AsRef::as_ref)),
            legacy.with_lines(|lines| {
                describe(
                    lines
                        .iter()
                        .map(|line| -> &gpui::WrappedLineLayout { line }),
                )
            }),
            "{context}: wrapped lines of {number}"
        );
    }

    /// The primitives each renderer drew in its latest frame.
    pub(super) fn frames(&mut self) -> Frames {
        Frames {
            retained: primitives(&mut self.retained.0),
            legacy: primitives(&mut self.legacy.0),
        }
    }

    pub(super) fn tree<R>(&mut self, read: impl FnOnce(&Tree) -> R) -> R {
        let (cx, view) = &mut self.retained;
        cx.update(|_, cx| read(view.read(cx).tree(cx)))
    }
}
