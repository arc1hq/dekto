//! One paint pass over the visible tree, reproducing what GPUI's `div` painted: the
//! background quad before children, text or image pixels, then the border quad, with
//! opacity multiplied down the ancestor chain.
//!
//! Draw order follows GPUI's scene rules. A scene gives each primitive an order one
//! above every earlier primitive or layer it overlaps; `Window::paint_layer` gives every
//! primitive inside it the layer's single order instead. Quads that share an order are
//! drawn in insertion order, but sprites are a different primitive kind and draw
//! after all quads of the same order. So a layer is exact only around primitives of one
//! kind: the pass groups each maximal run of consecutive quads, with no sprites between
//! them, into one layer over the run's union bounds. Everything a quad overlapped before
//! the run is also overlapped by the union, and everything painted later that overlaps a
//! quad also overlaps the union, so every visible order relation is preserved.
//!
//! Clipping. A `View` with `overflow: hidden` or a scroll axis clips its descendants to
//! its padding box, intersected with every clip around it. Each primitive carries the
//! clip in effect where it was recorded and is emitted inside a GPUI content mask of
//! exactly that rectangle; GPUI masks are rectangles, so rounded corners do not clip.
//! A scroll container's children are positioned at its offset, and its indicator bars
//! are drawn after its children and before its border, inside its own clip.
//!
//! Culling. Under a clip, a child whose subtree extent (`LayoutTree::extent`) does not
//! touch the clip is skipped with its whole subtree. For long child lists the visible
//! range is found by binary search over a cached in-flow sequence. Absolute children
//! and children declaring non-zero insets (including overlays) form a separate side
//! list. Both sets are merged by tree index, preserving paint and hit order. The split
//! and monotonic geometry check are rebuilt once per layout generation. More than 128
//! side children, or non-monotonic flow extents (negative margins or overflow), use a
//! linear scan. A child's extent includes its absolute descendants.
//!
//! Hover. Recording a frame also records its hit regions. Content can move under a
//! stationary pointer (a scroll, a commit), so before emitting, the frame resolves hover
//! at the pointer against the regions it just recorded; if that changes any drawn style,
//! it lays out again when an overlay touched layout and records once more. That second
//! recording never resolves again, so an overlay that moves its node off the pointer
//! cannot loop; the next pointer event resolves it.
#[path = "selection_paint.rs"]
pub(super) mod selection_paint;

use super::{
    Counters, Renderer,
    hit::{HitIndex, RegionKind, ScrollerIndex},
    layout::{self, Extent, LayoutTree, Origin},
    nodes::{ChildOrder, Content, Decoration, Nodes, OrderedChild, Painted, Slot},
    scroll,
    selection::TextSelection,
};
use gpui::{
    App, BorderStyle, Bounds, ContentMask, Corners, Edges, Hsla, PaintQuad, Pixels, Window,
    WindowTextSystem, px, quad,
};
use std::{num::NonZeroU32, ops::Range};
use tansy_core::Tree;

/// How far the text-field focus ring reaches outside the field box's border box (TI-1).
/// `AppKit` draws the ring from 3 pt outside a field's frame to 0.5 pt inside it, and its
/// bezel line from 1 pt outside the frame to the frame; a Tansy field box's border box
/// is that bezel line's outer edge, so the ring starts 2 pt outside it.
const FIELD_RING_OUTSET: f32 = 2.0;

/// How far the text-field focus ring reaches inside the field box's border box: over
/// the 1 pt bezel line and 0.5 pt beyond it, as the `AppKit` ring tints its bezel line.
const FIELD_RING_INSET: f32 = 1.5;

/// How much larger the text-field focus ring's outer corner radius is than the field
/// box's (CB-FIX-4). Measured, not derived: `AppKit`'s text-field bezel matches a
/// 6.375 pt circular corner and its ring's outer edge a 9.125 pt one (CUA-4 captures
/// of `NSTextField`, `NSSearchField` and `NSComboBox`, all three alike), so the ring is
/// 0.75 pt rounder than a concentric corner 2 pt out would be. `AppKit` has one
/// text-field bezel radius, so whether its ring keeps this offset at other radii is
/// unknown; the offset is the simplest rule that reproduces the one measured pair.
const FIELD_RING_RADIUS_OUTSET: f32 = 2.75;

/// Rounded ends of table stripes: the LS-5 selection fill's radius, as TB-0 measured
/// the inset stripe and selection corners identical on screen.
const ROW_FILL_RADIUS: Pixels = px(6.0);

/// Child lists this short are tested child by child; ordering checks cost more.
const LINEAR_CHILDREN: usize = 16;

/// Caps exception probes; larger sets use one linear scan, never repeated searches.
const MAX_SIDE_CHILDREN: usize = 128;

fn positioned_style(style: &tansy_core::Style) -> bool {
    style.position == Some(tansy_core::Position::Absolute)
        || style.inset.is_some_and(|edges| {
            [edges.top, edges.right, edges.bottom, edges.left]
                .into_iter()
                .any(|edge| match edge {
                    tansy_core::SignedLength::Auto => false,
                    tansy_core::SignedLength::Points(value)
                    | tansy_core::SignedLength::Percent(value) => value.get() != 0.0,
                })
        })
}

/// A clip rectangle recorded in the current frame's `Clips`. Four bytes, so the paint
/// stack stays small: its entries are written once per painted node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClipId(NonZeroU32);

/// Clip rectangles of one frame, in logical points; every `ClipId` indexes this frame's.
#[derive(Default)]
struct Clips(Vec<Bounds<Pixels>>);

impl Clips {
    fn push(&mut self, bounds: Bounds<Pixels>) -> ClipId {
        self.0.push(bounds);
        ClipId(
            u32::try_from(self.0.len())
                .ok()
                .and_then(NonZeroU32::new)
                .unwrap_or_else(|| unreachable!("at most one clip per node, far below u32")),
        )
    }

    // A `ClipId` is issued by `push` for this frame's vector, which is cleared only
    // between frames, and stores its index plus one.
    #[allow(clippy::indexing_slicing)]
    fn get(&self, id: ClipId) -> Bounds<Pixels> {
        let index = id.0.get() as usize - 1;
        debug_assert!(index < self.0.len());
        self.0[index]
    }

    fn bounds(&self, id: Option<ClipId>) -> Option<Bounds<Pixels>> {
        id.map(|id| self.get(id))
    }
}

/// A quad waiting in `Scratch::deferred` until its node's children are painted.
#[derive(Clone, Copy, Debug)]
struct DeferredId(u32);

/// A quad and the clip it is drawn under; `None` is the window's own content mask.
#[derive(Clone)]
struct ClippedQuad {
    quad: PaintQuad,
    clip: Option<ClipId>,
}

impl ClippedQuad {
    /// The part of the quad its clip lets through, for layer bounds.
    // Once per painted quad from `paint_quad_run`; inlined there so that no codegen-unit
    // grouping turns it into a call per quad (PF-1).
    #[inline]
    fn visible(&self, clips: &Clips) -> Bounds<Pixels> {
        clips
            .bounds(self.clip)
            .map_or(self.quad.bounds, |clip| self.quad.bounds.intersect(&clip))
    }

    fn paint(&self, clips: &Clips, window: &mut Window) {
        match clips.bounds(self.clip) {
            None => window.paint_quad(self.quad.clone()),
            Some(bounds) => window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_quad(self.quad.clone());
            }),
        }
    }
}

/// A primitive recorded by the traversal and emitted once run boundaries are known.
enum PaintOp {
    /// The next `count` entries of `Scratch::quads`, consecutive in paint order.
    Quads { count: usize },
    Text {
        slot: Slot,
        bounds: Bounds<Pixels>,
        wrap_width: Pixels,
        opacity: f32,
        clip: Option<ClipId>,
    },
    /// A text input's line, selection and caret, placed when it was recorded.
    Input { slot: Slot },
    /// A text input's text in a reorder preview: `rows` of `Scratch::preview_rows`.
    PreviewInput {
        rows: Range<usize>,
        clip: Bounds<Pixels>,
    },
    Path {
        path: gpui::Path<Pixels>,
        color: Hsla,
        clip: Bounds<Pixels>,
    },
    /// A date field's text: `row` of `Scratch::date_rows`, inside `clip`.
    Date { row: usize, clip: Bounds<Pixels> },
    Image {
        slot: Slot,
        content: Bounds<Pixels>,
        fitted: Bounds<Pixels>,
        opacity: f32,
        radius: Pixels,
        clip: Option<ClipId>,
    },
}

/// Per-frame buffers kept between frames so steady-state painting does not allocate.
#[derive(Default)]
pub(super) struct Scratch {
    ops: Vec<PaintOp>,
    #[cfg(test)]
    selection_growths: usize,
    #[cfg(test)]
    selection_preparations: usize,
    /// Steppers whose chrome any recording visited.
    #[cfg(test)]
    stepper_records: usize,
    adapter: gpui::Interactivity,
    quads: Vec<ClippedQuad>,
    /// Borders and indicators queued on the stack by index, keeping stack entries small.
    deferred: Vec<ClippedQuad>,
    clips: Clips,
    stack: Vec<Visit>,
    /// Text rows of inputs in a reorder preview; always empty in a frame's own buffers.
    preview_rows: Vec<super::input::PreviewRow>,
    /// Date fields' shaped lines and colour runs, one per `PaintOp::Date`.
    date_rows: Vec<super::date_field::DateRow>,
}

impl Scratch {
    /// Empties what one recording fills, keeping every buffer's capacity.
    fn clear_recording(&mut self) {
        self.ops.clear();
        self.quads.clear();
        self.deferred.clear();
        self.clips.0.clear();
        self.preview_rows.clear();
        self.date_rows.clear();
    }

    fn quad(&mut self, quad: ClippedQuad) {
        self.quads.push(quad);
        match self.ops.last_mut() {
            Some(PaintOp::Quads { count }) => *count += 1,
            Some(
                PaintOp::Text { .. }
                | PaintOp::Input { .. }
                | PaintOp::PreviewInput { .. }
                | PaintOp::Image { .. }
                | PaintOp::Path { .. }
                | PaintOp::Date { .. },
            )
            | None => {
                self.ops.push(PaintOp::Quads { count: 1 });
            }
        }
    }

    fn defer(&mut self, quad: ClippedQuad) -> Visit {
        let id = DeferredId(
            u32::try_from(self.deferred.len())
                .unwrap_or_else(|_| unreachable!("at most four quads per node, far below u32")),
        );
        self.deferred.push(quad);
        Visit::Quad(id)
    }

    /// Leaf bounds and wrap width the latest recording placed `slot`'s text at, the
    /// topmost if it was recorded twice. A linear scan, run once per selection press.
    #[cold]
    #[inline(never)]
    pub(super) fn text_leaf(&self, slot: Slot) -> Option<(Bounds<Pixels>, Pixels)> {
        self.ops.iter().rev().find_map(|op| match op {
            PaintOp::Text {
                slot: painted,
                bounds,
                wrap_width,
                ..
            } if *painted == slot => Some((*bounds, *wrap_width)),
            _ => None,
        })
    }

    // Deferred ids are issued by `defer` in this frame and the vector is cleared only
    // between frames.
    #[allow(clippy::indexing_slicing)]
    fn replay(&mut self, id: DeferredId) {
        debug_assert!((id.0 as usize) < self.deferred.len());
        let quad = self.deferred[id.0 as usize].clone();
        self.quad(quad);
    }
}

#[cfg(test)]
impl Scratch {
    /// Every path the latest recording queued, in paint order: its bounds, the clip it
    /// is drawn under and its colour.
    pub(super) fn recorded_paths(&self) -> Vec<(Bounds<Pixels>, Bounds<Pixels>, Hsla)> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Path { path, color, clip } => Some((path.bounds, *clip, *color)),
                _ => None,
            })
            .collect()
    }

    /// Date rows of the latest recording with the clip each paints under.
    #[cfg(test)]
    fn recorded_date_rows(&self) -> Vec<(super::date_field::DateRowProbe, Bounds<Pixels>)> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Date { row, clip } => self
                    .date_rows
                    .get(*row)
                    .map(|recorded| (recorded.probe(), *clip)),
                _ => None,
            })
            .collect()
    }
}

/// What a visited node inherits from the ancestors already painted.
#[derive(Clone, Copy)]
struct Context {
    /// Absolute origin its layout position is relative to, scroll offsets applied.
    parent: Origin,
    /// Only direct list children use the row placement map.
    row_root: bool,
    opacity: f32,
    /// Intersection of every clipping ancestor's padding box.
    clip: Option<ClipId>,
    /// Nearest scroll container around it.
    scroller: Option<ScrollerIndex>,
}

/// One root layer in the root's paint order, derived at commit
/// (`Renderer::order_root_layers`) so a frame does no per-root-child work.
#[derive(Clone, Copy, Debug)]
pub(super) struct RootLayer {
    slot: Slot,
    /// A popover or sheet, which native places before entering (`Visit::Layer`); a modal
    /// fills the root and enters like an ordinary child.
    placed: bool,
}

impl RootLayer {
    /// A layer at `slot`, a child of the root, placed by `place_layer` when `placed`.
    pub(super) fn new(slot: Slot, placed: bool) -> Self {
        Self { slot, placed }
    }

    /// The layer's slot, which the root's child slot list ends with.
    pub(super) fn slot(self) -> Slot {
        self.slot
    }
}

enum Visit {
    /// A root layer native places before entering it as pinned: a popover at its
    /// anchor, or a sheet centred in the window above its backdrop (`place_layer`).
    Layer {
        slot: Slot,
        context: Context,
    },
    Enter {
        slot: Slot,
        context: Context,
    },
    /// Enters one header with `context.parent` holding its absolute origin.
    Pinned {
        slot: Slot,
        context: Context,
    },
    Sticky {
        slot: Slot,
        context: Context,
    },
    /// A split's dividers after its panes: the split's absolute origin, its accumulated
    /// opacity and the clip in effect at it.
    Dividers {
        slot: Slot,
        origin: Origin,
        opacity: f32,
        clip: Option<ClipId>,
    },
    /// An expandable outline row's disclosure triangle and hit slot after its subtree:
    /// the row's accumulated opacity and the clip in effect at it.
    Disclosure {
        slot: Slot,
        opacity: f32,
        clip: Option<ClipId>,
    },
    /// A border after the node's children, as GPUI's `div` did, or a scroll indicator.
    Quad(DeferredId),
}

fn background(decoration: &Decoration, bounds: Bounds<Pixels>, opacity: f32) -> Option<PaintQuad> {
    let color = decoration
        .background
        .filter(|color| !color.is_transparent())?;
    let mut clear = color;
    clear.a = 0.0;
    Some(quad(
        bounds,
        radii(decoration, bounds),
        color.opacity(opacity),
        Edges::default(),
        clear.opacity(opacity),
        BorderStyle::default(),
    ))
}

fn border(decoration: &Decoration, bounds: Bounds<Pixels>, opacity: f32) -> Option<PaintQuad> {
    let color = decoration
        .border_color
        .filter(|color| !color.is_transparent())?;
    if decoration.border_width <= Pixels::ZERO {
        return None;
    }
    let mut clear = color;
    clear.a = 0.0;
    Some(quad(
        bounds,
        radii(decoration, bounds),
        clear.opacity(opacity),
        Edges::all(decoration.border_width),
        color.opacity(opacity),
        BorderStyle::default(),
    ))
}

fn indicator(bounds: Bounds<Pixels>, opacity: f32) -> PaintQuad {
    let color = scroll::indicator_color();
    let mut clear = color;
    clear.a = 0.0;
    quad(
        bounds,
        Corners::all(px(scroll::INDICATOR_THICKNESS / 2.0)),
        color.opacity(opacity),
        Edges::default(),
        clear,
        BorderStyle::default(),
    )
}

fn radii(decoration: &Decoration, bounds: Bounds<Pixels>) -> Corners<Pixels> {
    Corners::all(decoration.corner_radius).clamp_radii_for_quad_size(bounds.size)
}

/// The padding box of a node painted at `bounds` with device-pixel `border` widths.
pub(super) fn padding_box(
    bounds: Bounds<Pixels>,
    border: taffy::Rect<f32>,
    scale: f32,
) -> Bounds<Pixels> {
    let left = px(border.left / scale);
    let top = px(border.top / scale);
    let right = px(border.right / scale);
    let bottom = px(border.bottom / scale);
    Bounds {
        origin: bounds.origin + gpui::point(left, top),
        size: gpui::size(
            (bounds.size.width - left - right).max(Pixels::ZERO),
            (bounds.size.height - top - bottom).max(Pixels::ZERO),
        ),
    }
}

impl Renderer {
    /// The colour the window fill paints: `explicit` when the options set one, which no
    /// appearance changes, else the system window background of the cached palette, so
    /// it flips in the same refresh as the text inks.
    pub(crate) fn window_fill(&self, explicit: Option<tansy_core::Color>) -> Hsla {
        explicit.map_or(
            self.selection_look.colors.window_background,
            crate::style::color,
        )
    }

    /// Paints the tree laid out by `layout` into `bounds`, filling it with `fill` first.
    /// Visits every visible node that no clip culls once, records the frame's press,
    /// hover and scroll regions, and resolves hover at a stationary pointer against them
    /// (see the module documentation); a change there costs one more layout, when an
    /// overlay touched it, and one more recording.
    pub(crate) fn paint(
        &mut self,
        tree: &mut Tree,
        fill: Hsla,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.frame += 1;
        let text = window.text_system().clone();
        // A recording that meets anything animating needs this frame's clock, and
        // prepaint reads it only when something animated before layout ran.
        self.animation.ensure_clock(cx);
        self.record_frame(tree, fill, bounds, window, &text);
        let effect = self.rehover(tree);
        // Against the strips just recorded, at the still pointer: a bar shown under it
        // is held, and one whose area moved away from it is released. Free at rest.
        let held = self.animation.hover_indicators(self.interaction.pointer);
        if effect.relayout {
            self.animation.ensure_clock(cx);
            self.layout(tree, bounds, window);
        }
        if effect.repaint || effect.relayout || held {
            // Rehover can start a transition in a frame that had nothing animating.
            self.animation.ensure_clock(cx);
            self.record_frame(tree, fill, bounds, window, &text);
        }
        if self.reorder.is_some() {
            self.refresh_reorder_frame(tree, fill, bounds, window, &text);
        }
        let color = self.text_selection_color();
        let caret = self.caret_frame(tree);
        let Self {
            nodes,
            paint,
            counters,
            text_selection,
            ..
        } = self;
        // One lookup per frame, and only while a selection exists.
        let selected = text_selection.as_deref_mut().and_then(|selection| {
            Some(Selected {
                slot: nodes.slot(selection.owner)?,
                selection,
                color,
            })
        });
        emit(
            nodes,
            counters,
            paint,
            Marks {
                selection: selected,
                caret,
            },
            window.scale_factor(),
            window,
            cx,
        );
        // Not a paint op, so `emit` stays the same code for every frame (see
        // `tooltip.rs`); after it, so the box covers every root child and layer.
        self.paint_tooltip(tree, bounds, &text, window, cx);
        if self.reorder.is_some() {
            // Last, above every layer and the tooltip.
            self.paint_reorder_preview(tree, &text, window, cx);
        }
        #[cfg(test)]
        self.record_painted_selection();
        for id in self.animation.end_frame() {
            if let Some(slot) = self.nodes.slot(id) {
                self.queue_restyle(slot);
            }
        }
        self.animation.request_frame(window, cx);
        let retry_width = self.popovers.values().any(|state| {
            state.valid
                && state.width.to_bits()
                    != super::popover::anchor_width(state.declaration, &self.nodes).to_bits()
        });
        // Always taken, so a stale validation never outlives the paint it was for.
        let published_behind = self.a11y_popover_moved();
        if retry_width || published_behind {
            window.request_animation_frame();
        }
    }

    /// Resolve against this recording's placements, including a rehover relayout. If
    /// feedback changed, replace the recording before emitting any primitives, keeping
    /// the line in the list's clip and paint order without another per-node hook.
    #[cold]
    #[inline(never)]
    fn refresh_reorder_frame(
        &mut self,
        tree: &Tree,
        fill: Hsla,
        bounds: Bounds<Pixels>,
        window: &Window,
        text: &WindowTextSystem,
    ) {
        let previous = self.reorder_paint();
        self.reorder_frame(tree);
        if self.reorder_paint() != previous {
            self.record_frame(tree, fill, bounds, window, text);
        }
    }

    /// Whether no scroll indicator has state and the frame read no clock for one.
    #[cfg(test)]
    pub(crate) fn indicators_idle(&self) -> bool {
        self.animation.indicators_idle()
    }

    /// Tests recorded order before GPUI splits disjoint border strips into scene quads.
    #[cfg(test)]
    pub(crate) fn image_between_quad_runs(&self, id: tansy_core::NodeId) -> bool {
        self.paint.ops.windows(3).any(|ops| {
            matches!(
                ops,
                [PaintOp::Quads { .. }, PaintOp::Image { slot, .. }, PaintOp::Quads { .. }]
                    if self.nodes.get(*slot).id == id
            )
        })
    }

    /// Prepares what the per-list hook records: selection fills and table stripes,
    /// each only while its registry is not empty.
    fn prepare_list_paint(&mut self, tree: &Tree) {
        if self.pointer_selection.is_some() {
            self.prepare_selection_highlights(tree);
        }
        if !self.tables.is_empty() {
            self.prepare_table_stripes(tree);
        }
    }

    /// Records the frame's primitives and regions without emitting anything.
    fn record_frame(
        &mut self,
        tree: &Tree,
        fill: Hsla,
        bounds: Bounds<Pixels>,
        window: &Window,
        text: &WindowTextSystem,
    ) {
        let scale = window.scale_factor();
        let reorder = if self.reorder.is_some() {
            self.reorder_paint()
        } else {
            None
        };
        self.prepare_list_paint(tree);
        let (emphasized, stepper_pressed) = (self.emphasized_input(), self.stepper_pressed());
        let Self {
            nodes,
            layout,
            root,
            frame,
            hits,
            paint,
            counters,
            focus,
            animation,
            list_indices,
            selection_look,
            split_layouts,
            date_fields,
            ..
        } = self;
        animation.begin_recording();
        hits.begin(window.content_mask().bounds);
        // A frame's own preview rows are always empty, so this clears what it records.
        paint.clear_recording();
        let window_fill = Decoration {
            background: Some(fill),
            ..Decoration::NONE
        };
        if let Some(quad) = background(&window_fill, bounds, 1.0) {
            paint.quad(ClippedQuad { quad, clip: None });
        }
        // The dragged source paints dimmed with its subtree; restored right after, so no
        // restyle ever reads the dimmed factor.
        let dimmed = reorder
            .as_ref()
            .and_then(|reorder| reorder.source)
            .map(|slot| dim_source(nodes, animation, slot));
        let field_ring = field_ring(nodes, tree, focus);
        record(
            &mut Traversal {
                nodes,
                popovers: &self.popovers,
                sheets: &self.sheets,
                topmost_blocking: self.topmost_blocking,
                root_layers: &self.root_layers,
                animation,
                list_indices: &ListPaint {
                    indices: list_indices,
                    selection: self
                        .pointer_selection
                        .as_deref()
                        .and_then(|state| state.paint.as_deref()),
                    stripes: self.tables.stripes(),
                },
                layout,
                hits,
                splits: split_layouts,
                counters,
                text,
                date_fields,
                tree,
                focus_target: focus.target,
                focused: focus.target.filter(|_| !focus.inactive),
                inactive: focus.inactive,
                ring: focus.target.filter(|&id| focus.shows_ring_on(id)),
                field_ring,
                stepper_pressed,
                emphasized,
                selection_colors: selection_look.colors,
                frame: *frame,
                scale,
                reorder_line: reorder.and_then(|reorder| reorder.line),
                preview: false,
            },
            paint,
            *root,
            Origin {
                x: f32::from(bounds.origin.x) * scale,
                y: f32::from(bounds.origin.y) * scale,
            },
        );
        if let Some(dimmed) = dimmed {
            undim_source(nodes, animation, dimmed);
        }
        self.post_shown();
    }

    /// Posts `show` for each pending modal this frame drew and whose entry finished,
    /// and keeps the rest pending.
    fn post_shown(&mut self) {
        self.pending_show.retain(|id| {
            let drawn = self.nodes.slot(*id).is_some_and(|slot| {
                self.nodes
                    .get(slot)
                    .painted
                    .is_some_and(|painted| painted.frame == self.frame)
            });
            let drawn = drawn && self.animation.modal_entered(*id);
            if drawn {
                self.focus.post(tansy_core::Event {
                    node: *id,
                    kind: tansy_core::EventKind::Show,
                });
            }
            !drawn
        });
    }
}

/// What a reorder drag's preview records into, kept for the whole drag so its frames
/// do not allocate once the buffers have grown.
#[derive(Default)]
pub(super) struct PreviewBuffers {
    scratch: Scratch,
    /// Takes the regions the preview's subtree would record; never queried, so the
    /// preview takes no press, hover, scroll or tooltip.
    hits: HitIndex,
    /// The subtree's frame stamps, put back after the recording.
    saved: Vec<Saved>,
}

/// One preview node's state that recording it again would overwrite.
struct Saved {
    slot: Slot,
    painted: Option<Painted>,
}

impl Renderer {
    /// Records and emits the preview of a reorder drag's source, above everything the
    /// frame painted: the source's subtree at the pointer minus the grab offset, at
    /// `REORDER_PREVIEW_OPACITY` of its accumulated opacity, clipped to the window only.
    /// A source without layout to paint previews as a placeholder of its last painted
    /// size. The recording leaves the frame as it found it: its regions go to a
    /// throwaway index and its stamps are restored. A text input keeps one placement for
    /// painting and IME geometry, so the preview draws the text that input shows in place
    /// from the input's state without recording it (`record_preview_input`).
    // One line per `Traversal` field: the literal grew past the limit with the date one.
    #[allow(clippy::too_many_lines)]
    #[cold]
    #[inline(never)]
    fn paint_reorder_preview(
        &mut self,
        tree: &Tree,
        text: &WindowTextSystem,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Self {
            reorder,
            nodes,
            layout,
            list_indices,
            animation,
            counters,
            root,
            frame,
            selection_look,
            split_layouts,
            date_fields,
            ..
        } = self;
        let Some(preview) = super::drag::preview_frame(reorder.as_deref_mut()) else {
            return;
        };
        let scale = window.scale_factor();
        let buffers = preview.buffers;
        let scratch = &mut buffers.scratch;
        scratch.clear_recording();
        let Some(list) = nodes.slot(preview.list) else {
            return;
        };
        let Some(inherited) = inherited_opacity(nodes, animation, list, *root) else {
            // The layer holding the list is not drawn.
            return;
        };
        let opacity = super::drag::REORDER_PREVIEW_OPACITY * inherited;
        let row = nodes.slot(preview.row);
        if let Some(painted) = row.and_then(|row| nodes.get(row).painted) {
            *preview.size = painted.bounds.size;
        }
        if let Some(row) =
            row.filter(|&row| preview_ready(nodes, layout, list_indices, preview.list, row))
        {
            buffers.saved.clear();
            save_subtree(nodes, row, &mut buffers.saved);
            buffers.hits.begin(window.content_mask().bounds);
            let none = std::collections::HashMap::new();
            let sheets = super::sheet::Sheets::default();
            let context = Context {
                parent: Origin {
                    x: f32::from(preview.origin.x) * scale,
                    y: f32::from(preview.origin.y) * scale,
                },
                row_root: true,
                opacity,
                clip: None,
                scroller: None,
            };
            record_preview(
                &mut Traversal {
                    nodes,
                    popovers: &none,
                    sheets: &sheets,
                    topmost_blocking: None,
                    root_layers: &[],
                    animation,
                    list_indices: &ListPaint {
                        indices: list_indices,
                        selection: None,
                        stripes: None,
                    },
                    layout,
                    hits: &mut buffers.hits,
                    splits: split_layouts,
                    counters,
                    text,
                    date_fields,
                    tree,
                    focus_target: None,
                    focused: None,
                    inactive: false,
                    ring: None,
                    field_ring: None,
                    stepper_pressed: None,
                    emphasized: None,
                    selection_colors: selection_look.colors,
                    frame: *frame,
                    scale,
                    reorder_line: None,
                    preview: true,
                },
                scratch,
                row,
                context,
            );
            for saved in buffers.saved.drain(..) {
                nodes.get_mut(saved.slot).painted = saved.painted;
            }
        } else {
            // The active selection colour, at the preview's opacity, marks a row native
            // has no layout for.
            let placeholder = Decoration {
                background: Some(selection_look.colors.active),
                ..Decoration::NONE
            };
            let bounds = Bounds {
                origin: preview.origin,
                size: *preview.size,
            };
            if let Some(quad) = background(&placeholder, bounds, opacity) {
                scratch.quad(ClippedQuad { quad, clip: None });
            }
        }
        emit(
            nodes,
            counters,
            scratch,
            Marks {
                selection: None,
                caret: super::input_caret::Caret::NONE,
            },
            scale,
            window,
            cx,
        );
    }

    /// The input text rows the latest reorder preview drew: text, window origin and
    /// run colour, opacity applied. Empty without a drag.
    #[cfg(test)]
    pub(crate) fn preview_input_rows(
        &self,
    ) -> Vec<(gpui::SharedString, gpui::Point<Pixels>, Hsla)> {
        match self.reorder.as_deref() {
            Some(super::drag::ReorderSession::Dragging { preview, .. }) => preview
                .buffers
                .scratch
                .preview_rows
                .iter()
                .map(super::input::PreviewRow::painted)
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Paint ops the latest frame recorded, outside any reorder preview.
    #[cfg(test)]
    pub(crate) fn paint_op_count(&self) -> (usize, usize) {
        (self.paint.ops.len(), self.paint.quads.len())
    }

    /// Steppers whose chrome frames have recorded since this renderer began.
    #[cfg(test)]
    pub(crate) fn stepper_records(&self) -> usize {
        self.paint.stepper_records
    }

    /// Every path the latest frame recorded: its bounds, clip and colour.
    #[cfg(test)]
    pub(crate) fn recorded_paths(&self) -> Vec<(Bounds<Pixels>, Bounds<Pixels>, Hsla)> {
        self.paint.recorded_paths()
    }

    /// Date rows of the latest frame's recording and the clip each paints under.
    #[cfg(test)]
    pub(crate) fn recorded_date_rows(
        &self,
    ) -> Vec<(super::date_field::DateRowProbe, Bounds<Pixels>)> {
        self.paint.recorded_date_rows()
    }
}

/// The opacity `list`'s rows inherit: every ancestor's displayed factor, from the list
/// up, and the modal motion of the layer holding it, as the frame's recording
/// multiplied them down. `None` when that layer is not drawn. O(depth).
fn inherited_opacity(
    nodes: &Nodes,
    animation: &mut super::animation::Animations,
    list: Slot,
    root: Slot,
) -> Option<f32> {
    let mut opacity = 1.0;
    let mut cursor = Some(list);
    while let Some(slot) = cursor {
        let state = nodes.get(slot);
        let modal = animation.modal_sample(state, root)?;
        if !matches!(state.content, Content::Root) {
            opacity *= animation.displayed(state.id, &state.decoration).opacity * modal.opacity;
        }
        cursor = state.parent;
    }
    Some(opacity)
}

/// Whether the realized source `row` of `list` has layout to paint: painted before,
/// laid out since its last change and, in an estimated list, measured.
fn preview_ready(
    nodes: &Nodes,
    layout: &LayoutTree,
    list_indices: &tansy_core::NodeMap<super::list::RowIndex>,
    list: tansy_core::NodeId,
    row: Slot,
) -> bool {
    let state = nodes.get(row);
    if state.painted.is_none() || layout.dirty(state.layout) {
        return false;
    }
    list_indices
        .get(&list)
        .is_some_and(|index| match index.mode {
            super::list_index::ExtentMode::Fixed(_) => true,
            super::list_index::ExtentMode::Estimated(_) => {
                index.core_position(state.id).is_some() && index.measured(state.id)
            }
        })
}

/// Saves the frame stamp of `row` and of every node below it, breadth first, using
/// `saved` itself as the queue.
fn save_subtree(nodes: &Nodes, row: Slot, saved: &mut Vec<Saved>) {
    let save = |slot: Slot| Saved {
        slot,
        painted: nodes.get(slot).painted,
    };
    saved.push(save(row));
    let mut next = 0;
    while let Some(entry) = saved.get(next) {
        let parent = entry.slot;
        next += 1;
        saved.extend(nodes.get(parent).children.iter().map(|&child| save(child)));
    }
}

struct ListPaint<'a> {
    indices: &'a tansy_core::NodeMap<super::list::RowIndex>,
    selection: Option<&'a selection_paint::Buffers>,
    /// Table body stripes; `None` unless some body paints them.
    stripes: Option<&'a super::table::Stripes>,
}

impl std::ops::Deref for ListPaint<'_> {
    type Target = tansy_core::NodeMap<super::list::RowIndex>;

    fn deref(&self) -> &Self::Target {
        self.indices
    }
}

struct Traversal<'a> {
    topmost_blocking: Option<tansy_core::NodeId>,
    popovers: &'a std::collections::HashMap<tansy_core::NodeId, super::popover::State>,
    /// Rooted sheet layers; empty unless a root child declares one.
    sheets: &'a super::sheet::Sheets,
    /// The root's layers in paint order, the tail of its child slot list; empty when it
    /// has none, and in a reorder preview.
    root_layers: &'a [RootLayer],
    list_indices: &'a ListPaint<'a>,
    animation: &'a mut super::animation::Animations,
    nodes: &'a mut Nodes,
    layout: &'a LayoutTree,
    hits: &'a mut HitIndex,
    /// Registered split containers and their divider bands; empty without splits.
    splits: &'a std::collections::HashMap<Slot, super::split::SplitLayout>,
    counters: &'a mut Counters,
    /// Shapes paragraphs whose hit geometry is recorded before the frame is emitted.
    text: &'a WindowTextSystem,
    /// Date Stepper fields; only `record_stepper`'s date branch reads it.
    date_fields: &'a mut super::date_field::DateFields,
    /// Live edit text of inputs, read while recording; never mutated by a frame.
    tree: &'a Tree,
    /// Retained focus target, including while its window is inactive.
    focus_target: Option<tansy_core::NodeId>,
    /// The input that draws a caret: the focus target of an active window.
    focused: Option<tansy_core::NodeId>,
    /// The window is inactive: Stepper and date arrows draw their chevrons grey
    /// (CUA-3 C3-3). Activation notifies the surface, so the next frame repaints them
    /// with no JS batch.
    inactive: bool,
    /// The node that shows its focus style: the focus target of an active window while
    /// it is keyboard-visible or a text field (`Focus::shows_ring_on`). A slider draws
    /// its native focus ring only then.
    ring: Option<tansy_core::NodeId>,
    /// The box the text-field focus ring surrounds (`field_ring`), if any this frame.
    field_ring: Option<Slot>,
    /// The held Stepper and the half it shows pressed.
    stepper_pressed: Option<(tansy_core::NodeId, tansy_core::StepperDirection)>,
    /// The input whose selection shows the active colour; every other input's shows
    /// the inactive one.
    emphasized: Option<tansy_core::NodeId>,
    selection_colors: crate::selection_colors::SelectionColors,
    frame: u64,
    scale: f32,
    /// The list a reorder drag marks a gap in, and the gap.
    reorder_line: Option<(Slot, super::list::ReorderGap)>,
    /// This recording is a reorder preview: text inputs draw what they show in place
    /// and record nothing into their own state.
    preview: bool,
}

/// Multiplies the dragged row's own displayed opacity factor, which the painter
/// carries down its subtree, and returns the slot and the target factor to restore, if
/// it scaled the target. A row whose opacity transitions keeps its target, so its tween
/// is not retargeted, and the animation scales what it displays instead.
#[cold]
#[inline(never)]
fn dim_source(
    nodes: &mut Nodes,
    animation: &mut super::animation::Animations,
    slot: Slot,
) -> Option<(Slot, f32)> {
    let state = nodes.get_mut(slot);
    if animation.dim_transitioning(state.id, super::drag::REORDER_SOURCE_OPACITY) {
        return None;
    }
    let decoration = &mut state.decoration;
    let opacity = decoration.opacity;
    decoration.opacity = opacity * super::drag::REORDER_SOURCE_OPACITY;
    Some((slot, opacity))
}

/// Undoes `dim_source` after the recording, so no restyle and no reorder preview reads
/// the dimmed factor.
#[cold]
#[inline(never)]
fn undim_source(
    nodes: &mut Nodes,
    animation: &mut super::animation::Animations,
    dimmed: Option<(Slot, f32)>,
) {
    animation.undim();
    if let Some((slot, opacity)) = dimmed {
        nodes.get_mut(slot).decoration.opacity = opacity;
    }
}

/// Queues the reorder indicator of `gap` above a list's rows and sticky header,
/// inside the list's clip: a line in the accent colour across the content box.
#[cold]
#[inline(never)]
fn queue_reorder_line(
    stack: &mut Vec<Visit>,
    scratch: &mut Scratch,
    padding: Bounds<Pixels>,
    gap: super::list::ReorderGap,
    accent: Hsla,
    opacity: f32,
    clip: ClipId,
) {
    let (cross_start, cross_length) = gap.cross;
    // Logical offsets inside one list's viewport; f32 is what GPUI's points hold.
    #[allow(clippy::cast_possible_truncation)]
    let (line, cross_start, cross_length, thickness) = (
        gap.line as f32,
        cross_start as f32,
        cross_length as f32,
        px(super::list::REORDER_LINE as f32),
    );
    let bounds = if gap.horizontal {
        Bounds {
            origin: padding.origin + gpui::point(px(line), px(cross_start)),
            size: gpui::size(thickness, px(cross_length)),
        }
    } else {
        Bounds {
            origin: padding.origin + gpui::point(px(cross_start), px(line)),
            size: gpui::size(px(cross_length), thickness),
        }
    };
    // The active selection colour, opaque: a 2-point line at a translucent selection
    // alpha is too faint.
    let mut color = accent;
    color.a = opacity;
    let mut clear = color;
    clear.a = 0.0;
    stack.push(scratch.defer(ClippedQuad {
        quad: quad(
            bounds,
            Corners::default(),
            color,
            Edges::default(),
            clear,
            BorderStyle::default(),
        ),
        clip: Some(clip),
    }));
}

/// A device-pixel rectangle in absolute coordinates.
#[derive(Clone, Copy)]
struct Area {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Area {
    /// `clip` in device pixels, grown by one device pixel so snapping never culls a node
    /// that paints a sliver inside it.
    fn of_clip(clip: Bounds<Pixels>, scale: f32) -> Self {
        Self {
            left: f32::from(clip.left()) * scale - 1.0,
            top: f32::from(clip.top()) * scale - 1.0,
            right: f32::from(clip.right()) * scale + 1.0,
            bottom: f32::from(clip.bottom()) * scale + 1.0,
        }
    }

    fn touches(self, other: Self) -> bool {
        self.left <= other.right
            && other.left <= self.right
            && self.top <= other.bottom
            && other.top <= self.bottom
    }

    /// The area's interval along a container's main axis.
    fn span(self, horizontal: bool) -> Span {
        if horizontal {
            Span {
                start: self.left,
                end: self.right,
            }
        } else {
            Span {
                start: self.top,
                end: self.bottom,
            }
        }
    }
}

/// An interval along one axis, in device pixels.
#[derive(Clone, Copy)]
struct Span {
    start: f32,
    end: f32,
}

impl Traversal<'_> {
    /// Absolute device-pixel extent of `child`'s subtree when its parent's children are
    /// positioned from `origin`.
    fn child_area(&mut self, child: Slot, origin: Origin, row_root: bool) -> Area {
        self.counters.extent_reads += 1;
        let state = self.nodes.get(child);
        let placement = self.layout.placed(state.layout, row_root);
        let Extent {
            left,
            top,
            right,
            bottom,
        } = self.layout.extent(state.layout, state.clips);
        let x = origin.x + placement.x;
        let y = origin.y + placement.y;
        Area {
            left: x + left,
            top: y + top,
            right: x + right,
            bottom: y + bottom,
        }
    }

    /// Reuses a generation-stamped split; scroll-only frames never inspect styles.
    // The box is taken from and returned to the node, preserving its allocation each frame.
    #[allow(clippy::unnecessary_box_returns)]
    fn child_order(&mut self, parent: Slot, children: &[Slot], row_root: bool) -> Box<ChildOrder> {
        let generation = self.layout.generation();
        let mut order = self.nodes.get_mut(parent).order.take().unwrap_or_else(|| {
            Box::new(ChildOrder {
                generation: generation.wrapping_sub(1),
                monotonic: false,
                flow: Vec::new(),
                side: Vec::new(),
            })
        });
        if order.generation != generation {
            order.generation = generation;
            order.flow.clear();
            order.side.clear();
            for (index, &slot) in children.iter().enumerate() {
                let node = self
                    .tree
                    .get(self.nodes.get(slot).id)
                    .unwrap_or_else(|| unreachable!("derived child names a live tree node"));
                let positioned = !row_root
                    && super::props(node).is_some_and(|props| {
                        // Include inactive overlays conservatively: activating one cannot
                        // leave a moved child in the searchable flow list.
                        std::iter::once(&*props.style)
                            .chain(
                                [
                                    props.hover_style.style(),
                                    props.pressed_style.style(),
                                    props.focus_style.style(),
                                    props.drop_style.style(),
                                    props.selected_style.style(),
                                ]
                                .into_iter()
                                .flatten(),
                            )
                            .any(positioned_style)
                    });
                let child = OrderedChild { index, slot };
                if positioned {
                    order.side.push(child);
                } else {
                    order.flow.push(child);
                }
            }
            let horizontal = self.layout.is_row(self.nodes.get(parent).layout);
            order.monotonic = order.side.len() <= MAX_SIDE_CHILDREN
                && self.monotonic(&order.flow, horizontal, row_root);
        }
        order
    }

    /// Binary search only the checked flow sequence, independent of positioned boxes.
    fn candidates(
        &mut self,
        children: &[OrderedChild],
        origin: Origin,
        clip: Area,
        horizontal: bool,
        row_root: bool,
    ) -> Range<usize> {
        let visible = clip.span(horizontal);
        let first = children.partition_point(|child| {
            self.child_area(child.slot, origin, row_root)
                .span(horizontal)
                .end
                < visible.start
        });
        let last = children.partition_point(|child| {
            self.child_area(child.slot, origin, row_root)
                .span(horizontal)
                .start
                <= visible.end
        });
        first..last.max(first)
    }

    /// Overflow and negative margins still require a geometry-based fallback.
    fn monotonic(&mut self, children: &[OrderedChild], horizontal: bool, row_root: bool) -> bool {
        let origin = Origin { x: 0.0, y: 0.0 };
        let mut previous: Option<Span> = None;
        for child in children {
            let span = self
                .child_area(child.slot, origin, row_root)
                .span(horizontal);
            if previous.is_some_and(|before| span.start < before.start || span.end < before.end) {
                return false;
            }
            previous = Some(span);
        }
        true
    }
}

/// Pre-order walk with an explicit stack; untrusted nesting never recurses natively.
fn begin_stack(scratch: &mut Scratch, root: Slot, origin: Origin) -> Vec<Visit> {
    let mut stack = std::mem::take(&mut scratch.stack);
    stack.clear();
    stack.push(Visit::Enter {
        slot: root,
        context: Context {
            parent: origin,
            row_root: false,
            opacity: 1.0,
            clip: None,
            scroller: None,
        },
    });
    stack
}

/// Values every visit of one recording reads, computed once per frame.
#[derive(Clone, Copy)]
struct Pass {
    root: Slot,
    scale: f32,
    viewport: Bounds<Pixels>,
    looping: bool,
}

fn record(traversal: &mut Traversal<'_>, scratch: &mut Scratch, root: Slot, origin: Origin) {
    let mut stack = begin_stack(scratch, root, origin);
    let layered = !traversal.root_layers.is_empty();
    if layered {
        queue_layers(traversal, &mut stack, root, origin);
    }
    let stack = drain(traversal, scratch, stack, root);
    if layered {
        restore_layers(traversal, root);
    }
    scratch.stack = stack;
}

/// Records a reorder preview: `row`'s subtree with `context`, which pins its origin.
#[cold]
#[inline(never)]
fn record_preview(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    row: Slot,
    context: Context,
) {
    let mut stack = std::mem::take(&mut scratch.stack);
    stack.clear();
    stack.push(Visit::Pinned { slot: row, context });
    scratch.stack = drain(traversal, scratch, stack, row);
}

/// Records the native content a node's `Interest::native` flag stands for: a slider's
/// or a stepper's parts, and a split container's dividers or an expandable outline
/// row's disclosure triangle queued to record after its subtree, so they paint and take
/// the pointer above it and below anything painted later.
///
/// One flag test in the per-node loop covers both, and the work is out of line. It
/// takes the few values it reads by value rather than `&Visited`: handing the loop's
/// `Visited` to an out-of-line call, or keeping its fields alive for a test placed
/// later in the loop, made every node about 20% slower even without splits.
///
/// The bounds arrive as a corner and a size, not one `Bounds`: the Rust ABI passes
/// each of those two-float pairs in registers but a whole `Bounds` behind a pointer.
/// LLVM may point that argument straight into the loop's `Visited`, and then every
/// node stores all of `Visited` to the stack: an unrelated change elsewhere once made
/// quiet sibling frames about 10% slower that way.
// The loop passes register-sized values it already holds, so none has to be stored.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn record_native(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    slot: Slot,
    corner: gpui::Point<Pixels>,
    size: gpui::Size<Pixels>,
    origin: Origin,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let interest = state.interest;
    let container = !state.children.is_empty()
        && matches!(
            state.content,
            Content::Root | Content::View | Content::Image(_)
        );
    if interest.slider() {
        let bounds = Bounds {
            origin: corner,
            size,
        };
        record_slider(traversal, scratch, slot, bounds, opacity, clip);
    }
    if interest.stepper() {
        record_stepper(traversal, scratch, slot, corner, size, opacity, clip);
    }
    if interest.chevron() {
        let bounds = Bounds {
            origin: corner,
            size,
        };
        record_chevron(traversal, scratch, slot, bounds, opacity, clip);
    }
    // Pushed before the children, so it pops after the panes.
    if interest.split() && container && traversal.splits.contains_key(&slot) {
        stack.push(Visit::Dividers {
            slot,
            origin,
            opacity,
            clip,
        });
    }
    // Likewise after the row's content, so the slot is topmost within the row.
    if interest.outline() {
        stack.push(Visit::Disclosure {
            slot,
            opacity,
            clip,
        });
    }
}

/// Records the disclosure triangle of the expandable outline row at `slot`, stamped by
/// `record_node` earlier in this recording, and its hit slot, under `clip`. The slot is
/// the gutter's marker column (`outline::disclosure_slot`); the triangle shows the
/// committed declaration, never a predicted one.
#[inline(never)]
fn record_disclosure(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let id = state.id;
    let Some(painted) = state.painted else {
        unreachable!("record_node stamps a row before its disclosure visit pops");
    };
    let Some(row) = traversal.tree.get(id) else {
        unreachable!("outline interest is derived from a live row's props");
    };
    let Some(declaration) = super::props(row).and_then(|props| props.outline_row) else {
        unreachable!("outline interest is set only for a declared expandable row");
    };
    let Some(rows_revision) = row
        .parent()
        .and_then(|list| traversal.tree.list_rows(list.id()))
        .map(tansy_core::ListRowsState::revision)
    else {
        unreachable!("core keeps outline rows direct children of an outline list");
    };
    let border = traversal.layout.border(state.layout).left / traversal.scale;
    let bounds = super::outline::disclosure_slot(
        painted.bounds,
        border,
        declaration.level(),
        traversal.scale,
    );
    let viewport = traversal.hits.viewport();
    let clipped = scratch
        .clips
        .bounds(clip)
        .unwrap_or(viewport)
        .intersect(&viewport);
    if !traversal.preview {
        traversal.hits.push_disclosure(
            super::hit::PaintedDisclosure {
                row: id,
                rows_revision,
                expanded: declaration.expanded(),
            },
            bounds,
            clipped,
        );
    }
    if opacity <= 0.0 || clipped.intersect(&bounds).is_empty() {
        return;
    }
    let path = super::outline::chevron(bounds, declaration.expanded(), traversal.scale);
    scratch.ops.push(PaintOp::Path {
        path,
        color: selection_paint::disclosure_color(traversal, row).opacity(opacity),
        clip: clipped,
    });
}

/// Fills each drawn divider and records each band of the split at `slot`, whose border
/// box starts at `origin` (see `split::dividers`), under `clip`.
#[inline(never)]
fn record_dividers(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    origin: Origin,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let id = traversal.nodes.get(slot).id;
    let clipped = scratch
        .clips
        .bounds(clip)
        .unwrap_or(traversal.hits.viewport());
    let hits = &mut *traversal.hits;
    super::split::dividers(
        traversal.splits,
        traversal.nodes,
        traversal.layout,
        slot,
        origin,
        traversal.scale,
        |divider| {
            if let Some((bounds, color)) = divider.fill {
                let mut clear = color;
                clear.a = 0.0;
                scratch.quad(ClippedQuad {
                    quad: quad(
                        bounds,
                        Corners::default(),
                        color.opacity(opacity),
                        Edges::default(),
                        clear,
                        BorderStyle::default(),
                    ),
                    clip,
                });
            }
            hits.push_divider(id, divider.band, clipped, divider.index);
        },
    );
}

/// Records every visit queued on `stack` and returns it empty. The only caller of
/// `record_node`, and never inlined, so the frame and the reorder preview share one
/// copy of the per-node loop (see `record_node`). The stack moves in and out by value
/// so the loop owns it as a local, as it did before the preview shared the loop.
#[inline(never)]
fn drain(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    mut stack: Vec<Visit>,
    root: Slot,
) -> Vec<Visit> {
    let pass = Pass {
        root,
        scale: traversal.scale,
        viewport: traversal.hits.viewport(),
        looping: traversal.animation.looping(),
    };
    while let Some(visit) = stack.pop() {
        let (slot, context, pinned) = match visit {
            Visit::Layer { slot, context } => {
                let Some(context) = place_layer(traversal, scratch, slot, context) else {
                    continue;
                };
                (slot, context, true)
            }
            Visit::Quad(deferred) => {
                scratch.replay(deferred);
                continue;
            }
            Visit::Enter { slot, context } => (slot, context, false),
            Visit::Sticky { slot, context } => {
                record_sticky(traversal, scratch, &mut stack, slot, context);
                continue;
            }
            Visit::Pinned { slot, context } => (slot, context, true),
            Visit::Dividers {
                slot,
                origin,
                opacity,
                clip,
            } => {
                record_dividers(traversal, scratch, slot, origin, opacity, clip);
                continue;
            }
            Visit::Disclosure {
                slot,
                opacity,
                clip,
            } => {
                record_disclosure(traversal, scratch, slot, opacity, clip);
                continue;
            }
        };
        record_node(traversal, scratch, &mut stack, pass, slot, context, pinned);
    }
    stack
}

/// Queues the root's layers, in paint order, to record after its ordinary children,
/// and splits them off the end of the root's child slot list so the root's own visit
/// enters only the ordinary children. O(layers): the order was derived at commit, so
/// no root child is read here. `restore_layers` puts the tail back after the walk.
/// Only a surface with layers takes this path; the ordinary node loop is unchanged.
#[cold]
fn queue_layers(traversal: &mut Traversal<'_>, stack: &mut Vec<Visit>, root: Slot, origin: Origin) {
    let Some(root_visit) = stack.pop() else {
        unreachable!("begin_stack queued the root before its layers");
    };
    let layers = traversal.root_layers;
    let children = &mut traversal.nodes.get_mut(root).children;
    let Some(ordinary) = children.len().checked_sub(layers.len()) else {
        unreachable!("the root's layers are the tail of its child slot list");
    };
    debug_assert!(children.get(ordinary..).is_some_and(|tail| {
        tail.iter()
            .copied()
            .eq(layers.iter().map(|layer| layer.slot))
    }));
    // Slots are `Copy`, so this only shortens the list; its capacity stays for the
    // restore, which therefore never reallocates.
    children.truncate(ordinary);
    let context = Context {
        parent: origin,
        row_root: false,
        opacity: 1.0,
        clip: None,
        scroller: None,
    };
    for layer in layers.iter().rev() {
        let slot = layer.slot;
        stack.push(if layer.placed {
            Visit::Layer { slot, context }
        } else {
            Visit::Enter { slot, context }
        });
    }
    stack.push(root_visit);
}

/// Appends the layers `queue_layers` split off back onto the root's child slot list.
#[cold]
fn restore_layers(traversal: &mut Traversal<'_>, root: Slot) {
    let layers = traversal.root_layers;
    traversal
        .nodes
        .get_mut(root)
        .children
        .extend(layers.iter().map(|layer| layer.slot));
}

/// The pinned context a `Visit::Layer` enters with, or `None` when it draws nothing.
/// Takes the loop's scratch by reference and nothing by value larger than a register
/// pair, so the loop keeps the shape `drain` documents.
#[cold]
#[inline(never)]
fn place_layer(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    context: Context,
) -> Option<Context> {
    // Sheets first: the set is empty on popover-only surfaces and an empty set answers
    // without hashing, so popovers keep the single lookup `place_popover` does.
    if traversal.sheets.contains(traversal.nodes.get(slot).id) {
        place_sheet(traversal, scratch, slot, context)
    } else {
        place_popover(traversal, slot, context)
    }
}

/// Records a drawn sheet's full-window backdrop quad and input barrier, above
/// everything painted before it, and returns its panel's pinned context: centred
/// (`sheet::place`) and clipped to the window minus the margins. The origin moves
/// descendants too, so painted bounds, hits and their geometry share the placement.
/// Every value it reads is this frame's, so a resize re-places in that frame.
fn place_sheet(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    mut context: Context,
) -> Option<Context> {
    let state = traversal.nodes.get(slot);
    debug_assert!(traversal.sheets.contains(state.id));
    let id = state.id;
    let placement = traversal.layout.placed(state.layout, false);
    let backdrop = traversal.animation.sheet_backdrop(id)?;
    let viewport = traversal.hits.viewport();
    if let Some(color) = super::sheet::backdrop(traversal.selection_colors.sheet_backdrop, backdrop)
    {
        let mut clear = color;
        clear.a = 0.0;
        scratch.quad(ClippedQuad {
            quad: quad(
                viewport,
                Corners::default(),
                color,
                Edges::default(),
                clear,
                BorderStyle::default(),
            ),
            clip: None,
        });
    }
    traversal.hits.sheet_backdrop(id);
    let scale = traversal.scale;
    let window = traversal.sheets.window();
    // The content area layout capped the panel to, in points: the root's own box.
    let area = Bounds {
        origin: gpui::point(px(context.parent.x / scale), px(context.parent.y / scale)),
        size: gpui::size(px(window.width / scale), px(window.height / scale)),
    };
    let offset = super::sheet::place(gpui::size(placement.width, placement.height), window, scale);
    context.parent.x += offset.x;
    context.parent.y += offset.y;
    context.clip = Some(scratch.clips.push(super::sheet::clip(area)));
    Some(context)
}

fn place_popover(
    traversal: &mut Traversal<'_>,
    slot: Slot,
    mut context: Context,
) -> Option<Context> {
    let state = traversal.nodes.get(slot);
    let popover = traversal.popovers.get(&state.id).unwrap_or_else(|| {
        unreachable!("popover visits are queued from the immutable popover map")
    });
    if !super::popover::drawn(popover, state) {
        return None;
    }
    let blocks = traversal.topmost_blocking == Some(state.id);
    if blocks {
        // Even an anchor that has never painted must block the whole window.
        traversal.hits.dismiss_popover(state.id);
    }
    // The accessibility snapshot publishes this same placement; one helper keeps the
    // two boxes from drifting apart.
    let placed = super::popover::placement(
        popover,
        traversal.nodes,
        traversal.layout,
        slot,
        context.parent,
        traversal.hits.viewport(),
        traversal.scale,
    )?;
    context.parent = placed.origin;
    let placement = placed.layout;
    let passive = popover.passive();
    if blocks || passive {
        let snapped = layout::snapped(
            context.parent.x + placement.x,
            context.parent.y + placement.y,
            placement,
            traversal.scale,
        );
        if blocks {
            traversal.hits.popover_box(state.id, snapped);
        } else {
            // A passive popup is opaque to the pointer without blocking the window.
            traversal.hits.passive_popover_box(state.id, snapped);
        }
    }
    // Pinned enters take an absolute origin; descendants inherit the translation.
    context.parent.x += placement.x;
    context.parent.y += placement.y;
    Some(context)
}

/// Records one node and queues its descendants. A `pinned` header takes
/// `context.parent` as its absolute origin instead of placing itself relative to it.
/// Keep this the only call site: a second one (such as a pinned copy) stops its
/// single-caller helpers inlining into the loop, which every node then pays for.
///
/// Forced inline: left to LLVM's cost model, whether this inlined depended on which
/// codegen unit rustc grouped the module into, and an unrelated new module once made
/// every frame about 30% slower by turning it into a call per node. Moving the rare
/// per-kind branches out of line as well made the loop slower still, so they stay.
///
/// Its callees in other modules carry explicit attributes for the same reason, so no
/// codegen-unit grouping decides their inlining: the small node accessors are
/// `#[inline]`, while `slider::quads`, `Animations::path`, the `HitIndex` pushes and
/// `InputState::record` are `#[inline(never)]`. None is `#[cold]`: marking the rare
/// ones cold made the loop 13–17% slower per node.
///
/// The slider and split branches share one out-of-line `record_native` behind one flag
/// test, called with scalars (see there). A split test of its own here, or a call taking
/// `&Visited`, cost every node 5–25% whether or not the window had a split.
// The single call site is `record`'s per-node loop; the doc comment above says why.
#[allow(clippy::inline_always)]
#[inline(always)]
fn record_node(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    pass: Pass,
    slot: Slot,
    context: Context,
    pinned: bool,
) {
    let Pass {
        root,
        scale,
        viewport,
        looping,
    } = pass;
    traversal.counters.painted += 1;
    let state = traversal.nodes.get_mut(slot);
    let placement = traversal.layout.placed(state.layout, context.row_root);
    let Some(modal) = traversal.animation.modal_sample(state, root) else {
        return;
    };
    let (absolute, bounds) = if pinned {
        (
            context.parent,
            layout::snapped(context.parent.x, context.parent.y, placement, scale),
        )
    } else {
        let mut parent = context.parent;
        parent.y += modal.offset * f32::from(viewport.size.height) * scale;
        parent.place(placement, scale)
    };
    stamp(&mut state.painted, traversal.frame, bounds);
    let decoration = traversal.animation.displayed(state.id, &state.decoration);
    let opacity = match state.content {
        Content::Root => context.opacity,
        Content::View | Content::Image(_) | Content::Paragraph(_) | Content::Input(_) => {
            context.opacity * decoration.opacity * modal.opacity
        }
    };
    if modal.occludes {
        traversal.hits.occlude(
            state.id,
            viewport,
            scratch.clips.bounds(context.clip).unwrap_or(viewport),
        );
    }
    // Pushed before the border, so it pops after the node's content and its border.
    if traversal.field_ring == Some(slot) {
        record_field_ring(
            traversal,
            scratch,
            stack,
            &decoration,
            bounds,
            opacity,
            context.clip,
        );
    }
    record_decoration(scratch, stack, &decoration, bounds, opacity, context.clip);
    let visited = Visited {
        slot,
        bounds,
        absolute,
        opacity,
        context,
    };
    record_native_leaf(traversal, scratch, stack, &visited, looping);
    let state = traversal.nodes.get_mut(slot);
    match &state.content {
        Content::Root | Content::View | Content::Image(_) => {
            // One mask test and one call for the region and the disabled box, so nodes
            // with neither pay one branch and nodes with either one call (PF-1). The box
            // follows the node's own region; its descendants' regions lie above the box
            // and their claim walk meets the disabled node itself
            // (`window_drag::press_interactive`).
            if state.interest.recorded()
                && matches!(state.content, Content::View | Content::Image(_))
            {
                let clip = scratch.clips.bounds(context.clip).unwrap_or(viewport);
                traversal
                    .hits
                    .push_view(state.id, bounds, clip, state.interest);
            }
            if state.clips {
                visit_clipping(traversal, stack, scratch, &visited);
            } else if let Some(clip) = context.clip {
                let list = std::mem::take(&mut state.children);
                let children = Context {
                    parent: absolute,
                    row_root: false,
                    opacity,
                    ..context
                };
                let clip = scratch.clips.get(clip);
                push_children(traversal, stack, slot, &list, children, clip);
                traversal.nodes.get_mut(slot).children = list;
            } else {
                // Outside every clip nothing is culled: the pre-clipping fast path.
                let children = Context {
                    parent: absolute,
                    row_root: false,
                    opacity,
                    ..context
                };
                stack.extend(state.children.iter().rev().map(|&slot| Visit::Enter {
                    slot,
                    context: children,
                }));
            }
        }
        Content::Paragraph(_) => record_paragraph(traversal, scratch, &visited, viewport),
        Content::Input(_) => record_input(traversal, scratch, &visited, viewport),
    }
}

/// Records that `frame` paints a node at `bounds`, and whether the frame before
/// painted it too: a second recording of one frame keeps the first one's answer.
fn stamp(painted: &mut Option<Painted>, frame: u64, bounds: Bounds<Pixels>) {
    let shown_before = painted.is_some_and(|previous| {
        previous.frame.wrapping_add(1) == frame
            || (previous.frame == frame && previous.shown_before)
    });
    *painted = Some(Painted {
        frame,
        bounds,
        shown_before,
    });
}

/// The box whose border box the text-field focus ring surrounds this frame: `None`
/// unless the focus target is a text field (`focus::is_text_field`) showing its focus
/// style, and declares no focus style of its own, which is then its indicator, as for
/// Slider and Stepper. The box is the field's own when it paints a border or a fill;
/// otherwise its parent's when that paints a border, the bezel a `SearchField` or a
/// `ComboBox` draws around a borderless input and its glyphs or chevron; otherwise its
/// own again. Two slot reads a frame, and nothing at all without a focused field.
fn field_ring(nodes: &Nodes, tree: &Tree, focus: &super::focus::Focus) -> Option<Slot> {
    let id = focus
        .target
        .filter(|&id| focus.text_field && focus.shows_ring_on(id))?;
    let Some(props) = tree.get(id).and_then(super::props) else {
        unreachable!("a focus target is a live element");
    };
    if !props.focus_style.is_empty() {
        return None;
    }
    // A live focus target can lack derived state: the outline headless fixture's row
    // input has none when it paints. Nothing paints such a node, so there is no box.
    let slot = nodes.slot(id)?;
    let field = nodes.get(slot);
    let paints_border = |decoration: &Decoration| {
        decoration.border_width > Pixels::ZERO
            && decoration
                .border_color
                .is_some_and(|color| !color.is_transparent())
    };
    let paints_fill = |decoration: &Decoration| {
        decoration
            .background
            .is_some_and(|color| !color.is_transparent())
    };
    if paints_border(&field.decoration) || paints_fill(&field.decoration) {
        return Some(slot);
    }
    Some(
        field
            .parent
            .filter(|&parent| paints_border(&nodes.get(parent).decoration))
            .unwrap_or(slot),
    )
}

/// Defers the text-field focus ring around a box painted at `bounds` with
/// `decoration`, to pop after the box's content and border: from `FIELD_RING_OUTSET`
/// outside its border box to `FIELD_RING_INSET` inside, its outer corners the box's
/// radius plus `FIELD_RING_RADIUS_OUTSET`, clamped to half the ring's shorter side as
/// the box's own are, in the platform's keyboard focus colour. Out of line, as only
/// the one ringed box per frame reaches it.
#[cold]
#[inline(never)]
fn record_field_ring(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    decoration: &Decoration,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let color = traversal.selection_colors.stepper.ring.opacity(opacity);
    let mut clear = color;
    clear.a = 0.0;
    let ring_bounds = bounds.dilate(px(FIELD_RING_OUTSET));
    // A pill-shaped box would otherwise ask for more than half the ring's height;
    // `Window::paint_quad` hands radii to the shader unclamped.
    let radius = radii(decoration, bounds).top_left + px(FIELD_RING_RADIUS_OUTSET);
    let ring = quad(
        ring_bounds,
        Corners::all(radius).clamp_radii_for_quad_size(ring_bounds.size),
        clear,
        Edges::all(px(FIELD_RING_OUTSET + FIELD_RING_INSET)),
        color,
        BorderStyle::default(),
    );
    stack.push(scratch.defer(ClippedQuad { quad: ring, clip }));
}

/// Queues a node's background now and its border after its content, so an image or
/// children paint between them.
#[inline]
fn record_decoration(
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    decoration: &Decoration,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    if let Some(background) = background(decoration, bounds, opacity) {
        scratch.quad(ClippedQuad {
            quad: background,
            clip,
        });
    }
    if let Some(border) = border(decoration, bounds, opacity) {
        stack.push(scratch.defer(ClippedQuad { quad: border, clip }));
    }
}

fn record_native_leaf(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    visited: &Visited,
    looping: bool,
) {
    if matches!(traversal.nodes.get(visited.slot).content, Content::Image(_)) {
        record_image(traversal, scratch, visited);
    }
    if traversal.nodes.get(visited.slot).interest.native() {
        record_native(
            traversal,
            scratch,
            stack,
            visited.slot,
            visited.bounds.origin,
            visited.bounds.size,
            visited.absolute,
            visited.opacity,
            visited.context.clip,
        );
    }
    if looping {
        record_indicator(traversal, scratch, visited);
    }
}

/// Queues a slider's track, fill, thumb and focus ring between its background and its
/// border, at the live value core holds, under the clip in effect at the node. The ring
/// shows while the slider shows its focus style, unless it is disabled or declares a
/// focus style of its own, which then is the indicator.
fn record_slider(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let Some(tansy_core::NodeKind::Element(tansy_core::Kind::Slider(slider))) =
        traversal.tree.get(state.id).map(tansy_core::NodeRef::kind)
    else {
        unreachable!("slider interest is set only for live sliders");
    };
    let content =
        super::slider::content_box(traversal.layout, state.layout, bounds, traversal.scale);
    let ring =
        traversal.ring == Some(state.id) && !slider.disabled && slider.props.focus_style.is_empty();
    for quad in super::slider::quads(slider, content, opacity, ring) {
        scratch.quad(ClippedQuad { quad, clip });
    }
}

/// Queues a Stepper's face, dimmed half, pressed half or divider, chevrons and focus ring
/// between its background and its border, under the clip in effect at the node, in the
/// colours the appearance lane cached. The ring shows while the Stepper shows its focus
/// style, unless it is disabled or declares a focus style of its own. Arrows dim from
/// the live value each frame, so no input path needs to invalidate them. A date
/// Stepper branches once, to `record_date`.
///
/// Out of line and not `#[cold]` (see `record_node`), taking scalars as `record_native`
/// does.
#[inline(never)]
fn record_stepper(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    corner: gpui::Point<Pixels>,
    size: gpui::Size<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    #[cfg(test)]
    {
        scratch.stepper_records += 1;
    }
    let id = traversal.nodes.get(slot).id;
    let tree = traversal.tree;
    let Some(tansy_core::NodeKind::Element(tansy_core::Kind::Stepper(stepper))) =
        tree.get(id).map(tansy_core::NodeRef::kind)
    else {
        unreachable!("stepper interest is set only for live steppers");
    };
    let viewport = traversal.hits.viewport();
    let visible = scratch
        .clips
        .bounds(clip)
        .unwrap_or(viewport)
        .intersect(&viewport);
    let look = super::stepper::Look {
        pressed: traversal
            .stepper_pressed
            .filter(|(held, _)| *held == id)
            .map(|(_, direction)| direction),
        disabled: stepper.disabled,
        unavailable: super::stepper::Unavailable::of(stepper),
        // A date field's focus indicator is its selected segment (A7).
        ring: traversal.ring == Some(id)
            && !stepper.disabled
            && stepper.props.focus_style.is_empty()
            && stepper.date.is_none(),
        colors: traversal.selection_colors.stepper,
        opacity,
        chevrons: super::stepper::Chevrons::Numeric,
        inactive: traversal.inactive,
    };
    let bounds = Bounds {
        origin: corner,
        size,
    };
    if stepper.date.is_some() {
        record_date(traversal, scratch, id, stepper, bounds, visible, look, clip);
        return;
    }
    record_chrome(scratch, bounds, visible, look, traversal.scale, clip);
}

/// Queues a `chevron` View's mark, centred in its content box, after its background
/// and before its children and border, in the declared ink times `opacity`, under the
/// clip in effect. The template is cached; recording only translates it.
#[inline(never)]
fn record_chevron(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    slot: Slot,
    bounds: Bounds<Pixels>,
    opacity: f32,
    clip: Option<ClipId>,
) {
    let state = traversal.nodes.get(slot);
    let Some(chevron) = traversal
        .tree
        .get(state.id)
        .and_then(super::props)
        .and_then(|props| props.chevron)
    else {
        unreachable!("chevron interest is set only for live Views declaring one");
    };
    if opacity <= 0.0 {
        return;
    }
    let content =
        super::slider::content_box(traversal.layout, state.layout, bounds, traversal.scale);
    let viewport = traversal.hits.viewport();
    let visible = scratch
        .clips
        .bounds(clip)
        .unwrap_or(viewport)
        .intersect(&viewport);
    scratch.ops.push(PaintOp::Path {
        path: super::chevron::path(chevron.direction, content, traversal.scale),
        color: crate::style::color(chevron.color).opacity(opacity),
        clip: visible,
    });
}

/// Queues the arrow chrome of a Stepper face laid out at `bounds`.
fn record_chrome(
    scratch: &mut Scratch,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    look: super::stepper::Look,
    scale: f32,
    clip: Option<ClipId>,
) {
    let Some(chrome) = super::stepper::Chrome::new(bounds, visible, look, scale) else {
        return;
    };
    for quad in std::iter::once(chrome.face).chain(chrome.fills.into_iter().flatten()) {
        scratch.quad(ClippedQuad { quad, clip });
    }
    for (path, color) in std::iter::once(chrome.chevrons).chain(chrome.down) {
        scratch.ops.push(PaintOp::Path {
            path,
            color,
            clip: visible,
        });
    }
    if let Some(quad) = chrome.ring {
        scratch.quad(ClippedQuad { quad, clip });
    }
}

/// Queues a date Stepper laid out at `bounds`: the text area's bezel, the arrow face
/// (Stepper chrome on its own rectangle with smaller chevrons, never a ring), then the
/// selected segment's fill, then the field text, the fill and text clipped to the leaf
/// inside the clip in effect.
/// The fill shows only while the leaf is the emphasized focus target (A7).
// Each argument is a value `record_stepper` already holds.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn record_date(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    id: tansy_core::NodeId,
    stepper: &tansy_core::StepperProps,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    look: super::stepper::Look,
    clip: Option<ClipId>,
) {
    let shown = bounds.intersect(&visible);
    if look.opacity <= 0.0 || shown.size.width <= Pixels::ZERO || shown.size.height <= Pixels::ZERO
    {
        return;
    }
    let frame = super::date_field::Frame {
        bounds,
        scale: traversal.scale,
        emphasized: traversal.emphasized == Some(id),
        colors: &traversal.selection_colors,
        opacity: look.opacity,
        preview: traversal.preview,
    };
    let recorded =
        traversal
            .date_fields
            .record(id, stepper, &frame, traversal.text, traversal.counters);
    let bezel = recorded.bezel;
    scratch.quad(ClippedQuad {
        quad: quad(
            bezel.bounds,
            Corners::all(bezel.radius),
            bezel.colors.fill,
            Edges::all(super::date_field::BEZEL_BORDER),
            bezel.colors.border,
            BorderStyle::default(),
        ),
        clip,
    });
    if let Some(arrows) = recorded.arrows {
        let look = super::stepper::Look {
            chevrons: super::stepper::Chevrons::Date {
                width: arrows.chevron_width,
            },
            ..look
        };
        record_chrome(scratch, arrows.face, visible, look, traversal.scale, clip);
    }
    if let Some((fill, color)) = recorded.fill {
        let leaf = scratch.clips.push(shown);
        scratch.quad(ClippedQuad {
            quad: quad(
                fill,
                Corners::all(super::date_field::SEGMENT_RADIUS),
                color,
                Edges::default(),
                Hsla::transparent_black(),
                BorderStyle::default(),
            ),
            clip: Some(leaf),
        });
    }
    scratch.ops.push(PaintOp::Date {
        row: scratch.date_rows.len(),
        clip: shown,
    });
    scratch.date_rows.push(recorded.row);
}

/// Records only positive ready images reached by the visible traversal.
fn record_image(traversal: &Traversal<'_>, scratch: &mut Scratch, visited: &Visited) {
    let state = traversal.nodes.get(visited.slot);
    if let Some(image) = state.image_ref()
        && image.error.is_none()
        && let Some(ready) = &image.ready
    {
        let content = padding_box(
            visited.bounds,
            traversal.layout.border(state.layout),
            traversal.scale,
        );
        if let Some(fitted) = super::image::geometry(content, ready.pixels, image.mode) {
            scratch.ops.push(PaintOp::Image {
                slot: visited.slot,
                content,
                fitted,
                opacity: visited.opacity,
                radius: (state.decoration.corner_radius - state.decoration.border_width)
                    .max(Pixels::ZERO),
                clip: visited.context.clip,
            });
        }
    }
}

/// Records a paragraph's text op and, when it takes presses or hover, its region.
fn record_paragraph(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    visited: &Visited,
    viewport: Bounds<Pixels>,
) {
    let scale = traversal.scale;
    let state = traversal.nodes.get_mut(visited.slot);
    let (id, hoverable) = (state.id, state.interest.hover() || state.interest.tooltip());
    let Content::Paragraph(paragraph) = &mut state.content else {
        unreachable!("only paragraphs are recorded as text");
    };
    let leaf = traversal.layout.placement(paragraph.leaf);
    let leaf_bounds = layout::snapped(
        visited.absolute.x + leaf.x,
        visited.absolute.y + leaf.y,
        leaf,
        scale,
    );
    let wrap_width = gpui::px(leaf.width / scale);
    let clip = visited.context.clip;
    if hoverable || paragraph.interactive() || paragraph.selectable() {
        let text = paragraph.hit(wrap_width, scale, traversal.text, traversal.counters);
        let press = paragraph.pressable();
        traversal.hits.push(
            id,
            visited.bounds,
            scratch.clips.bounds(clip).unwrap_or(viewport),
            RegionKind::Paragraph {
                leaf: leaf_bounds,
                text,
            },
            press,
        );
    }
    scratch.ops.push(PaintOp::Text {
        slot: visited.slot,
        bounds: leaf_bounds,
        wrap_width,
        opacity: visited.opacity,
        clip,
    });
}

/// Records an input's hit region, places its line inside the content box and queues
/// its paint op.
fn record_input(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    visited: &Visited,
    viewport: Bounds<Pixels>,
) {
    let scale = traversal.scale;
    let ticket = traversal.nodes.ticket(visited.slot);
    let state = traversal.nodes.get_mut(visited.slot);
    let id = state.id;
    let outer = scratch.clips.bounds(visited.context.clip);
    // A multiline input scrolls its own rows and takes wheel input like a container.
    let mut indicators = [None, None];
    let mut indicator_alpha = 0.0;
    let mut offset = Pixels::ZERO;
    // Borrowed, not copied: this is inlined into `drain`, where a copy cost about 30
    // more stack reloads and 5% on a focus frame of plain Views (PF-2,
    // `docs/decisions/PF-2.md`).
    if let Some(scroll) = state.scroll.as_deref() {
        let clip = outer.unwrap_or_else(|| traversal.hits.viewport());
        traversal
            .hits
            .push_scroller(ticket, visited.bounds, clip, visited.context.scroller);
        let own = padding_box(visited.bounds, traversal.layout.border(state.layout), scale);
        indicators = scroll.indicators(own);
        indicator_alpha = shown_indicators(traversal.animation, id, indicators, own, clip);
        offset = px(scroll.drawing_offset().y);
    }
    if state.interest.any() {
        traversal.hits.push(
            id,
            visited.bounds,
            outer.unwrap_or(viewport),
            RegionKind::View,
            state.interest.press(),
        );
    }
    let border = traversal.layout.border(state.layout);
    let padding = traversal.layout.padding(state.layout);
    let inset = taffy::Rect {
        left: border.left + padding.left,
        right: border.right + padding.right,
        top: border.top + padding.top,
        bottom: border.bottom + padding.bottom,
    };
    let painted_content = padding_box(visited.bounds, inset, scale);
    let clip = outer.map_or(painted_content, |outer| painted_content.intersect(&outer));
    let outer_width = traversal
        .layout
        .placed(state.layout, visited.context.row_root)
        .width;
    let edit = traversal
        .tree
        .edit_state(id)
        .unwrap_or_else(|| unreachable!("a TextInput owns edit state"));
    let Some(input) = state.input_mut() else {
        unreachable!("only inputs are recorded as inputs");
    };
    let content = input.content_box(visited.bounds, inset, outer_width, scale);
    if traversal.preview {
        record_preview_input(
            input,
            scratch,
            visited.opacity,
            scale,
            traversal.text,
            content,
            clip,
        );
    } else {
        input.record(
            edit,
            &super::input::Frame {
                number: traversal.frame,
                content,
                clip,
                opacity: visited.opacity,
                focused: traversal.focused == Some(id),
                focus_target: traversal.focus_target == Some(id),
                selection: if traversal.emphasized == Some(id) {
                    traversal.selection_colors.active
                } else {
                    traversal.selection_colors.inactive
                },
                scale,
                scroll: offset,
            },
            traversal.text,
            traversal.counters,
        );
        scratch.ops.push(PaintOp::Input { slot: visited.slot });
    }
    if indicator_alpha > 0.0 {
        for bar in indicators.into_iter().flatten() {
            scratch.quad(ClippedQuad {
                quad: indicator(bar, visited.opacity * indicator_alpha),
                clip: visited.context.clip,
            });
        }
    }
}

/// The alpha `id`'s overflowing indicator `bars` draw with in this recording: always
/// one without overlay scrollers, otherwise per `indicator.rs`, where an area that
/// has not scrolled is hidden from the first frame that draws it.
fn shown_indicators(
    animation: &mut super::animation::Animations,
    id: tansy_core::NodeId,
    bars: [Option<Bounds<Pixels>>; 2],
    viewport: Bounds<Pixels>,
    clip: Bounds<Pixels>,
) -> f32 {
    if bars.iter().all(Option::is_none) {
        return 0.0;
    }
    animation.indicator(&super::indicator::Area {
        id,
        bars,
        viewport,
        clip,
    })
}

/// Queues the text an input shows in place, moved to a reorder preview's `content` box
/// at the preview's opacity, inside `clip`. Neither the input's placement nor its
/// shaping changes, so the in-place input and its input-method geometry stay as the
/// frame recorded them; the preview draws no caret, selection or composition.
#[cold]
#[inline(never)]
fn record_preview_input(
    input: &super::input::InputState,
    scratch: &mut Scratch,
    opacity: f32,
    scale: f32,
    text: &WindowTextSystem,
    content: Bounds<Pixels>,
    clip: Bounds<Pixels>,
) {
    let start = scratch.preview_rows.len();
    input.preview_rows(content, opacity, scale, text, &mut scratch.preview_rows);
    scratch.ops.push(PaintOp::PreviewInput {
        rows: start..scratch.preview_rows.len(),
        clip,
    });
}

/// A container whose box was just painted, with what its children inherit.
struct Visited {
    slot: Slot,
    bounds: Bounds<Pixels>,
    absolute: Origin,
    opacity: f32,
    context: Context,
}

/// A `View` that clips, after its background and press region: its clip, its scroll
/// region and indicators, then its children.
fn visit_clipping(
    traversal: &mut Traversal<'_>,
    stack: &mut Vec<Visit>,
    scratch: &mut Scratch,
    visited: &Visited,
) {
    let Visited {
        slot,
        bounds,
        absolute,
        opacity,
        context,
    } = *visited;
    let scale = traversal.scale;
    let outer = scratch.clips.bounds(context.clip);
    let ticket = traversal.nodes.ticket(slot);
    let state = traversal.nodes.get_mut(slot);
    debug_assert!(state.clips);
    let own = padding_box(bounds, traversal.layout.border(state.layout), scale);
    let inner = outer.map_or(own, |outer| own.intersect(&outer));
    let inner_id = scratch.clips.push(inner);
    let mut children = Context {
        parent: absolute,
        row_root: false,
        opacity,
        clip: Some(inner_id),
        scroller: context.scroller,
    };
    if let Some(&scroll) = state.scroll.as_deref() {
        children.scroller = Some(traversal.hits.push_scroller(
            ticket,
            bounds,
            outer.unwrap_or_else(|| traversal.hits.viewport()),
            context.scroller,
        ));
        // List rows already carry the precise viewport-relative translation.
        children.row_root = matches!(scroll, super::scroll::ScrollState::List { .. });
        if !children.row_root {
            children.parent = children.parent.scrolled(scroll.drawing_offset(), scale);
        }
        let bars = scroll.indicators(own);
        let alpha = shown_indicators(traversal.animation, state.id, bars, own, inner);
        if alpha > 0.0 {
            for bar in bars.into_iter().flatten() {
                stack.push(scratch.defer(ClippedQuad {
                    quad: indicator(bar, opacity * alpha),
                    clip: Some(inner_id),
                }));
            }
        }
    }
    let header = if children.row_root {
        if let Some((list, gap)) = traversal.reorder_line
            && list == slot
        {
            queue_reorder_line(
                stack,
                scratch,
                own,
                gap,
                traversal.selection_colors.active,
                opacity,
                inner_id,
            );
        }
        queue_sticky(traversal, stack, scratch, slot, children)
    } else {
        None
    };
    let queued = stack.len();
    let list = std::mem::take(&mut traversal.nodes.get_mut(slot).children);
    push_children(traversal, stack, slot, &list, children, inner);
    traversal.nodes.get_mut(slot).children = list;
    if let Some(header) = header {
        unqueue_row(stack, queued, header);
    }
}

/// Queues the sticky pass of a list with a placement, beneath its rows so it runs
/// after them, and returns the realized header those rows must not paint again.
#[cold]
#[inline(never)]
fn queue_sticky(
    traversal: &Traversal<'_>,
    stack: &mut Vec<Visit>,
    scratch: &mut Scratch,
    slot: Slot,
    children: Context,
) -> Option<Slot> {
    // Stripes first: selection fills paint over them.
    if let Some(stripes) = traversal.list_indices.stripes {
        record_stripes(traversal, scratch, stripes, slot, children);
    }
    if traversal.list_indices.selection.is_some() {
        selection_paint::record(traversal, scratch, slot, children);
    }
    let placement = traversal
        .list_indices
        .get(&traversal.nodes.get(slot).id)
        .and_then(super::list::RowIndex::sticky_placement)?;
    stack.push(Visit::Sticky {
        slot,
        context: children,
    });
    placement.node.and_then(|node| traversal.nodes.slot(node))
}

/// A table body's prepared stripes, beneath its rows in its content clip. Each
/// colour converts once per list recording; each row clamps its own radius.
#[inline(never)]
fn record_stripes(
    traversal: &Traversal<'_>,
    scratch: &mut Scratch,
    stripes: &super::table::Stripes,
    slot: Slot,
    context: Context,
) {
    let Some((colors, boxes)) = stripes.get(traversal.nodes.get(slot).id) else {
        return;
    };
    let template = |color| {
        let decoration = Decoration {
            background: Some(color),
            corner_radius: ROW_FILL_RADIUS,
            ..Decoration::NONE
        };
        background(&decoration, Bounds::default(), context.opacity)
    };
    let (even, odd) = (template(colors.even), template(colors.odd));
    for stripe in boxes {
        // A transparent colour has no quad to paint.
        let Some(template) = (if stripe.odd { &odd } else { &even }) else {
            continue;
        };
        let (_, bounds) = context.parent.place(stripe.placement, traversal.scale);
        let mut quad = template.clone();
        quad.bounds = bounds;
        quad.corner_radii = Corners::all(ROW_FILL_RADIUS).clamp_radii_for_quad_size(bounds.size);
        scratch.quad(ClippedQuad {
            quad,
            clip: context.clip,
        });
    }
}

/// Drops the header's ordinary enter among the rows queued from `queued` on, so the
/// shared child queue carries no per-child check; O(rows queued), once per list.
#[cold]
#[inline(never)]
fn unqueue_row(stack: &mut Vec<Visit>, queued: usize, header: Slot) {
    // `queued` is the stack length taken just before this list's rows were pushed.
    debug_assert!(queued <= stack.len(), "rows are queued after `queued`");
    let rows = stack.get(queued..).unwrap_or_default();
    if let Some(position) = rows
        .iter()
        .position(|visit| matches!(visit, Visit::Enter { slot, .. } if *slot == header))
    {
        stack.remove(queued + position);
    }
}

/// Runs after ordinary rows, before indicators and the list border. The translated
/// enter uses the ordinary traversal, so text, input frames, focus rings and hits
/// all consume the same absolute origin and effective clip.
#[cold]
#[inline(never)]
fn record_sticky(
    traversal: &mut Traversal<'_>,
    scratch: &mut Scratch,
    stack: &mut Vec<Visit>,
    slot: Slot,
    mut context: Context,
) {
    let state = traversal.nodes.get(slot);
    let placement = traversal
        .list_indices
        .get(&state.id)
        .and_then(super::list::RowIndex::sticky_placement)
        .unwrap_or_else(|| unreachable!("sticky visits require a placement"));
    let scale = traversal.scale;
    let border = traversal.layout.border(state.layout);
    let padding = traversal.layout.padding(state.layout);
    let leading = gpui::point(
        px((context.parent.x + border.left + padding.left) / scale),
        px((context.parent.y + border.top + padding.top) / scale),
    );
    let occupied = placement.occupied;
    let bounds = Bounds {
        origin: leading
            + gpui::point(
                px(crate::style::number(occupied.x)),
                px(crate::style::number(occupied.y)),
            ),
        size: gpui::size(
            px(crate::style::number(occupied.width)),
            px(crate::style::number(occupied.height)),
        ),
    };
    let clip = scratch
        .clips
        .bounds(context.clip)
        .unwrap_or_else(|| traversal.hits.viewport())
        .intersect(&bounds);
    if clip.is_empty() {
        return;
    }
    let owner = context
        .scroller
        .unwrap_or_else(|| unreachable!("sticky list has a scroll region"));
    traversal.hits.sticky_scroller(owner, bounds, clip);
    traversal.hits.occlude_sticky(state.id, bounds, clip);
    context.clip = Some(scratch.clips.push(clip));
    if !placement.ready {
        let decoration = traversal.animation.displayed(state.id, &state.decoration);
        let placeholder = Decoration {
            background: decoration.background,
            ..Decoration::NONE
        };
        if let Some(quad) = background(&placeholder, bounds, context.opacity) {
            scratch.quad(ClippedQuad {
                quad,
                clip: context.clip,
            });
        }
        return;
    }
    let header = placement
        .node
        .and_then(|node| traversal.nodes.slot(node))
        .unwrap_or_else(|| unreachable!("ready sticky placement has a realized header"));
    let natural = traversal
        .layout
        .placed(traversal.nodes.get(header).layout, true);
    let horizontal = super::props(
        traversal
            .tree
            .get(state.id)
            .unwrap_or_else(|| unreachable!("realized list is live")),
    )
    .and_then(|props| props.list.as_ref())
    .unwrap_or_else(|| unreachable!("sticky placement belongs to a list"))
    .axis
        == tansy_core::ListAxis::Horizontal;
    let mut absolute = Origin {
        x: context.parent.x + natural.x,
        y: context.parent.y + natural.y,
    };
    if horizontal {
        absolute.x = f32::from(leading.x) * scale + crate::style::number(placement.origin) * scale;
    } else {
        absolute.y = f32::from(leading.y) * scale + crate::style::number(placement.origin) * scale;
    }
    context.parent = absolute;
    stack.push(Visit::Pinned {
        slot: header,
        context,
    });
}

/// Queues the `children` of `parent` in paint order with `context`, skipping those
/// whose subtree extent does not touch `clip`.
fn push_children(
    traversal: &mut Traversal<'_>,
    stack: &mut Vec<Visit>,
    parent: Slot,
    children: &[Slot],
    context: Context,
    clip: Bounds<Pixels>,
) {
    let area = Area::of_clip(clip, traversal.scale);
    if children.len() <= LINEAR_CHILDREN {
        for &slot in children.iter().rev() {
            push_visible(traversal, stack, slot, context, area);
        }
        return;
    }
    let order = traversal.child_order(parent, children, context.row_root);
    if order.monotonic {
        let horizontal = traversal.layout.is_row(traversal.nodes.get(parent).layout);
        let range = traversal.candidates(
            &order.flow,
            context.parent,
            area,
            horizontal,
            context.row_root,
        );
        let Some(flow) = order.flow.get(range) else {
            unreachable!("partition points lie within the flow list");
        };
        let mut flow = flow.iter().rev().peekable();
        let mut side = order.side.iter().rev().peekable();
        // Both sequences retain tree order. Merge backwards for the traversal stack;
        // no sort, duplicate visits or per-frame allocation is needed.
        while flow.peek().is_some() || side.peek().is_some() {
            let take_flow = match (flow.peek(), side.peek()) {
                (Some(flow), Some(side)) => flow.index > side.index,
                (Some(_), None) => true,
                (None, _) => false,
            };
            let child = if take_flow { flow.next() } else { side.next() };
            let Some(child) = child else {
                unreachable!("the selected merge sequence is nonempty");
            };
            push_visible(traversal, stack, child.slot, context, area);
        }
    } else {
        for &slot in children.iter().rev() {
            push_visible(traversal, stack, slot, context, area);
        }
    }
    traversal.nodes.get_mut(parent).order = Some(order);
}

fn push_visible(
    traversal: &mut Traversal<'_>,
    stack: &mut Vec<Visit>,
    slot: Slot,
    context: Context,
    area: Area,
) {
    if traversal
        .child_area(slot, context.parent, context.row_root)
        .touches(area)
    {
        stack.push(Visit::Enter { slot, context });
    }
}

/// Animation demand follows emitted geometry, including the window and node's own clip.
fn record_indicator(traversal: &mut Traversal<'_>, scratch: &mut Scratch, visited: &Visited) {
    let state = traversal.nodes.get(visited.slot);
    let border = traversal.layout.border(state.layout);
    let padding = traversal.layout.padding(state.layout);
    let inset = taffy::Rect {
        left: border.left + padding.left,
        right: border.right + padding.right,
        top: border.top + padding.top,
        bottom: border.bottom + padding.bottom,
    };
    let content = padding_box(visited.bounds, inset, traversal.scale);
    let clip = scratch
        .clips
        .bounds(visited.context.clip)
        .unwrap_or_else(|| traversal.hits.viewport())
        .intersect(&traversal.hits.viewport())
        .intersect(&content);
    if clip.size.width <= Pixels::ZERO || clip.size.height <= Pixels::ZERO {
        return;
    }
    if let Some((path, color)) = traversal.animation.path(state.id, content, visited.opacity) {
        scratch.ops.push(PaintOp::Path { path, color, clip });
    }
}

/// The window's text selection and its owner's slot, for one frame's emission.
struct Selected<'a> {
    slot: Slot,
    selection: &'a mut TextSelection,
    /// The palette colour for the selection's emphasis, before ancestor opacity.
    color: Hsla,
}

/// What one emission draws over the recorded ops: the text selection and the caret.
struct Marks<'a> {
    selection: Option<Selected<'a>>,
    caret: super::input_caret::Caret,
}

/// Emits recorded primitives, wrapping each run of two or more consecutive quads in one
/// layer (see the module documentation for why that preserves GPUI's draw order). The
/// selection owner's text op draws its selection first; other text ops pay one slot
/// compare while a selection exists.
// One arm per op kind keeps replay a single loop; the selection arm added the last lines.
#[allow(clippy::too_many_lines)]
// Two callers, the frame and the reorder preview; one copy of the emit loop.
#[inline(never)]
fn emit(
    nodes: &mut Nodes,
    counters: &mut Counters,
    scratch: &mut Scratch,
    mut marks: Marks<'_>,
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let mut quads = scratch.quads.iter();
    for op in &scratch.ops {
        match op {
            PaintOp::Quads { count: 1 } => {
                let Some(quad) = quads.next() else {
                    unreachable!("runs count quads recorded in the same frame");
                };
                // A lone quad keeps its own scene order; a layer would only add a node.
                quad.paint(&scratch.clips, window);
            }
            PaintOp::Quads { count } => {
                let run = quads
                    .as_slice()
                    .get(..*count)
                    .unwrap_or_else(|| unreachable!("runs count quads recorded in the same frame"));
                quads.nth(count - 1);
                paint_quad_run(run, &scratch.clips, window);
            }
            PaintOp::Text {
                slot,
                bounds,
                wrap_width,
                opacity,
                clip,
            } => {
                let Some(paragraph) = nodes.get_mut(*slot).paragraph_mut() else {
                    unreachable!("text ops are recorded for paragraphs");
                };
                let mask = scratch
                    .clips
                    .bounds(*clip)
                    .map(|bounds| ContentMask { bounds });
                let mut owner = marks
                    .selection
                    .as_mut()
                    .filter(|selected| selected.slot == *slot);
                window.with_content_mask(mask, |window| {
                    if let Some(owner) = &mut owner {
                        // Behind the glyphs, in the same mask, alpha times ancestor
                        // opacity.
                        let mut color = owner.color;
                        color.a *= *opacity;
                        let selection = &mut *owner.selection;
                        selection.paint(paragraph, *bounds, *wrap_width, color, window, counters);
                    }
                    if *opacity >= 1.0 {
                        paragraph.paint(*bounds, *wrap_width, scale, window, cx, counters);
                        return;
                    }
                    #[cfg(test)]
                    crate::tests::probe::record_text_opacity_scope();
                    // Reuse the image scope only when text needs ancestor alpha.
                    let adapter = &mut scratch.adapter;
                    adapter.base_style.opacity = Some(*opacity);
                    adapter.paint(None, None, *bounds, None, window, cx, |_, window, cx| {
                        paragraph.paint(*bounds, *wrap_width, scale, window, cx, counters);
                    });
                });
            }
            PaintOp::Image {
                slot,
                content,
                fitted,
                opacity,
                radius,
                clip,
            } => {
                let image = nodes
                    .get_mut(*slot)
                    .image_mut()
                    .unwrap_or_else(|| unreachable!("image ops name Image state"));
                let mask = scratch
                    .clips
                    .bounds(*clip)
                    .map(|bounds| ContentMask { bounds });
                image.paint_once(|ready| {
                    window.with_content_mask(mask, |window| {
                        super::image::paint(
                            ready,
                            &mut scratch.adapter,
                            &super::image::Paint {
                                content: *content,
                                fitted: *fitted,
                                radius: *radius,
                                opacity: *opacity,
                            },
                            window,
                            cx,
                        )
                    })
                });
            }
            PaintOp::Path { path, color, clip } => {
                window.with_content_mask(Some(ContentMask { bounds: *clip }), |window| {
                    window.paint_path(path.clone(), *color);
                });
            }
            PaintOp::Input { slot } => {
                let Some(input) = nodes.get_mut(*slot).input_mut() else {
                    unreachable!("input ops are recorded for inputs");
                };
                input.paint(marks.caret.of(*slot), window, cx);
            }
            PaintOp::PreviewInput { rows, clip } => {
                paint_preview_rows(&scratch.preview_rows, rows.clone(), *clip, window, cx);
            }
            PaintOp::Date { row, clip } => {
                paint_date_row(&scratch.date_rows, *row, *clip, window);
            }
        }
    }
    debug_assert!(quads.next().is_none(), "every recorded quad is emitted");
}

/// Paints the `rows` of `preview_rows` one `PaintOp::PreviewInput` names, inside
/// `clip`. Out of line, like `record_preview_input`, so `emit`'s loop for a frame
/// carries only a call for an op only a reorder preview records.
#[cold]
#[inline(never)]
fn paint_preview_rows(
    preview_rows: &[super::input::PreviewRow],
    rows: Range<usize>,
    clip: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let rows = preview_rows
        .get(rows)
        .unwrap_or_else(|| unreachable!("preview input ops name rows recorded with them"));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        for row in rows {
            row.paint(window, cx);
        }
    });
}

/// Paints date row `row` inside `clip`. Out of line, so `emit`'s loop carries only a
/// call for an op that only date Steppers record.
#[inline(never)]
fn paint_date_row(
    rows: &[super::date_field::DateRow],
    row: usize,
    clip: Bounds<Pixels>,
    window: &mut Window,
) {
    let row = rows
        .get(row)
        .unwrap_or_else(|| unreachable!("date ops name rows recorded with them"));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        row.paint(window);
    });
}

/// A layer shares scene order only among consecutive primitives of the same kind.
fn paint_quad_run(run: &[ClippedQuad], clips: &Clips, window: &mut Window) {
    let layer = run
        .iter()
        .map(|quad| quad.visible(clips))
        .reduce(union)
        .unwrap_or_default();
    window.paint_layer(layer, |window| {
        for quad in run {
            quad.paint(clips, window);
        }
    });
}

/// `Bounds::union` for pixels, the same smallest box holding both. `Pixels` compares by
/// `f32::total_cmp`, where equal means identical, so `Ord::min` and `Ord::max` pick
/// exactly the corners GPUI's `<=` and `>` tests pick, NaN and empty boxes included.
///
/// Written here because GPUI's generic method has no `#[inline]`: its one instance sits
/// in whichever codegen unit rustc chooses, and when that is not `emit`'s unit, every
/// painted quad pays a call (PF-1: about 9% of a quiet frame of 1,000 rounded Views).
#[inline]
fn union(first: Bounds<Pixels>, second: Bounds<Pixels>) -> Bounds<Pixels> {
    let left = first.origin.x.min(second.origin.x);
    let top = first.origin.y.min(second.origin.y);
    let right = (first.origin.x + first.size.width).max(second.origin.x + second.size.width);
    let bottom = (first.origin.y + first.size.height).max(second.origin.y + second.size.height);
    Bounds {
        origin: gpui::point(left, top),
        size: gpui::size(right - left, bottom - top),
    }
}

/// The local `union` must give GPUI's corners bit for bit, signed zeros, NaN and
/// negative sizes included, so replacing the call changes no painted layer.
#[test]
fn union_matches_gpui_bounds_union() {
    let bounds = |x: f32, y: f32, width: f32, height: f32| Bounds {
        origin: gpui::point(px(x), px(y)),
        size: gpui::size(px(width), px(height)),
    };
    let boxes = [
        bounds(0.0, 0.0, 10.0, 10.0),
        bounds(-5.5, 3.25, 2.0, 40.0),
        bounds(0.0, -0.0, 0.0, 0.0),
        bounds(-0.0, 0.0, -0.0, 7.0),
        bounds(f32::NAN, 1.0, 3.0, f32::NAN),
        bounds(2.0, -f32::NAN, -1.0, 4.0),
        bounds(100.0, 100.0, -20.0, -30.0),
    ];
    let bits = |value: Bounds<Pixels>| {
        [
            value.origin.x,
            value.origin.y,
            value.size.width,
            value.size.height,
        ]
        .map(|pixels| f32::from(pixels).to_bits())
    };
    for first in boxes {
        for second in boxes {
            assert_eq!(bits(union(first, second)), bits(first.union(&second)));
        }
    }
}

#[cfg(test)]
#[path = "../tests/sticky_paint.rs"]
mod sticky_paint;

#[test]
fn sticky_optimization_preserves_hot_record_sizes() {
    assert_eq!(size_of::<Context>(), 28);
    assert_eq!(size_of::<Visit>(), 40);
    assert_eq!(size_of::<super::NodeState>(), 200);
    assert_eq!(size_of::<tansy_core::Op>(), 128);
    assert_eq!(size_of::<tansy_core::Props>(), 64);
    assert_eq!(size_of::<tansy_core::PropsPatch>(), 120);
    assert_eq!(size_of::<tansy_core::NodeChange>(), 32);
    assert_eq!(size_of::<tansy_core::ListRowMetadata>(), 8);
}

#[cfg(all(test, feature = "test-support"))]
#[path = "../tests/popover.rs"]
mod popover_tests;
