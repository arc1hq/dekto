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
//! GPUI's headless text system rasterizes nothing, so the scene records no glyphs.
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

/// For every pair of overlapping primitives, which is drawn on top, keyed by content so
/// the two renderers' scenes can be compared although their order numbers differ.
///
/// GPUI sorts each primitive kind by order, keeping insertion order among equals, and
/// draws an order's quads before its underlines (glyph sprites follow underlines). So a
/// quad's position in the sorted list is its draw position among quads, and an underline
/// covers a quad exactly when its order is not lower.
fn stacking(cx: &mut VisualTestContext) -> Vec<(String, String, bool)> {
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
    for underline in underlines
        .iter()
        .filter(|underline| underline.color.a > 0.0)
    {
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
        for node in ids {
            self.compare_node(context, node);
        }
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
            stacking(&mut self.retained.0),
            stacking(&mut self.legacy.0),
            "{context}: which of two overlapping primitives is drawn on top"
        );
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

    pub(super) fn tree<R>(&mut self, read: impl FnOnce(&Tree) -> R) -> R {
        let (cx, view) = &mut self.retained;
        cx.update(|_, cx| read(&view.read(cx).tree))
    }
}
