//! Differential oracle: the same batches drive the retained renderer and the legacy
//! element renderer in two identical headless windows, then the frames GPUI drew after
//! each commit are compared.
//!
//! Compared exactly (epsilon 0): every node's painted bounds (absent in both when hidden,
//! detached or inline); every painted quad's bounds, clip, fill, border colour, border
//! widths and corner radii, as a multiset because the retained renderer batches quads
//! into layers and so assigns different draw-order numbers; every paragraph's text-leaf
//! bounds, line height and wrapped line layouts; and, with the underline probe, every
//! visible text run's painted origin, width and colour. Glyph sprites are not comparable:
//! GPUI's headless text system rasterizes nothing, so the scene records no glyphs. Which
//! of two overlapping primitives is on top is compared too, except for run ink that
//! leaves its line's box, which GPUI does not order (`escaped_ink`).
use super::{legacy::LegacySurface, *};
use gpui::{Entity, VisualTestContext};
use tansy_core::ApplyError;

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
}

/// The strips holding the probe underlines of every painted row whose underline leaves
/// the row's box.
///
/// GPUI paints each line inside `Window::paint_layer` over the line's box
/// (`crates/gpui/src/text_system/line.rs:556`), so the line's glyphs and underlines
/// take that box's draw order wherever they land. A line height below the font's ascent
/// and descent puts the underline below its row, and a quad that meets the underline
/// but not the box has no order against it: which is on top depends on which other
/// primitives each renderer's layers happen to meet (the retained renderer's quad runs
/// share one layer). Underlines in these strips are left out of the stacking
/// comparison. Every other underline lies within its own row's height, and the line's
/// box spans from the paragraph's left edge past every row's end, so a quad that meets
/// the underline meets the box and is ordered by tree order in both renderers. One
/// device pixel of slack on each side covers GPUI's rounding of the underline, so a row
/// whose underline comes that close to its edge counts as leaving it.
fn escaped_ink(paragraphs: &[Paragraph], scale: f32) -> Vec<Band> {
    let thickness = probe::underline()
        .expect("the oracle enables the probe")
        .thickness;
    let slack = px(1.0 / scale);
    let mut bands = Vec::new();
    for paragraph in paragraphs {
        let line_height = paragraph.line_height;
        let mut row_top = paragraph.bounds.origin.y;
        for line in &paragraph.lines {
            let layout = &line.unwrapped_layout;
            let offset = gpui::underline_y_offset(line_height, layout.ascent, layout.descent);
            let inside = offset >= slack && offset + thickness <= line_height - slack;
            for _ in 0..=line.wrap_boundaries.len() {
                if !inside {
                    bands.push(Band {
                        top: (row_top + offset - slack).scale(scale),
                        bottom: (row_top + offset + thickness + slack).scale(scale),
                    });
                }
                row_top += line_height;
            }
        }
    }
    bands
}

/// For every pair of overlapping primitives, which is drawn on top, keyed by content so
/// the two renderers' scenes can be compared although their order numbers differ.
/// Underlines meeting `escaped` are left out (`escaped_ink`).
///
/// GPUI sorts each primitive kind by order, keeping insertion order among equals, and
/// draws an order's quads before its underlines (glyph sprites follow underlines). So a
/// quad's position in the sorted list is its draw position among quads, and an underline
/// covers a quad exactly when its order is not lower.
fn stacking(cx: &mut VisualTestContext, escaped: &[Band]) -> Vec<(String, String, bool)> {
    let (quads, underlines) =
        cx.update(|window, _| (window.painted_quads(), window.painted_underlines()));
    let quads: Vec<(String, gpui::Bounds<gpui::ScaledPixels>, u32)> = quads
        .iter()
        .map(|quad| {
            (
                key(&(
                    quad.bounds,
                    quad.background,
                    quad.border_color,
                    quad.border_widths,
                )),
                quad.bounds,
                quad.order,
            )
        })
        .collect();
    let mut keys: Vec<&String> = quads.iter().map(|(key, ..)| key).collect();
    keys.sort_unstable();
    let unique = |key: &String| keys.iter().filter(|other| **other == key).count() == 1;
    let mut relations = Vec::new();
    for (index, (first, first_bounds, _)) in quads.iter().enumerate() {
        for (second, second_bounds, _) in quads.iter().skip(index + 1) {
            if unique(first) && unique(second) && first_bounds.intersects(second_bounds) {
                // Later in the sorted list is drawn later, on top.
                relations.push(ordered(first, second, true));
            }
        }
    }
    for underline in underlines.iter().filter(|underline| {
        underline.color.a > 0.0 && !escaped.iter().any(|band| band.meets(&underline.bounds))
    }) {
        let line = key(&(underline.bounds, underline.color));
        for (quad, bounds, order) in &quads {
            if unique(quad) && bounds.intersects(&underline.bounds) {
                relations.push(ordered(quad, &line, underline.order >= *order));
            }
        }
    }
    relations.sort_unstable();
    relations.dedup();
    relations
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
        let ids: Vec<NodeId> = {
            let (cx, view) = &mut self.retained;
            cx.update(|_, cx| view.read(cx).tree.nodes().map(NodeRef::id).collect())
        };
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

    /// Whether the stacking comparison of the latest frames takes in an underline at
    /// `bounds`, which it leaves out when `escaped_ink` finds it outside its row's box.
    pub(super) fn stacks_underline(&mut self, bounds: &gpui::Bounds<gpui::ScaledPixels>) -> bool {
        let ids: Vec<NodeId> = {
            let (cx, view) = &mut self.retained;
            cx.update(|_, cx| view.read(cx).tree.nodes().map(NodeRef::id).collect())
        };
        !self.escaped_ink(&ids).iter().any(|band| band.meets(bounds))
    }

    /// `escaped_ink` of the paragraphs the retained renderer painted, which
    /// `compare_node` has asserted the element renderer painted alike.
    fn escaped_ink(&mut self, ids: &[NodeId]) -> Vec<Band> {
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
        cx.update(|_, cx| read(&view.read(cx).tree))
    }
}
