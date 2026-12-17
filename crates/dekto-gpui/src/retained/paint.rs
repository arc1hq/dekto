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
//! them, into one layer over the run's union bounds. The union meets everything any quad
//! of the run meets, so every visible order relation holds, except against text ink
//! outside its line's box, which GPUI orders by that box (workarounds §9).
//!
//! Clipping. A `View` with `overflow: hidden` or a scroll axis clips its descendants to
//! its padding box, intersected with every clip around it. Each primitive carries the
//! clip in effect where it was recorded and is emitted inside a GPUI content mask of
//! exactly that rectangle; GPUI masks are rectangles, so rounded corners do not clip.
//! A scroll container's children are positioned at its offset, and its indicator bars
//! are drawn after its children and before its border, inside its own clip.
//!
//! Culling. Under a clip, a child whose subtree extent (`LayoutTree::extent`) does not
//! touch the clip, grown by the largest shadow offset in the tree (`Nodes::shadow_reach`,
//! zero without shadows), is skipped with its whole subtree: GPUI draws a shadow only
//! where its moved box meets the content mask, and that box lies within its node's extent
//! grown by its offset. Growing the clip moves every extent alike, so the order the
//! search below relies on holds. For long child lists the visible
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
mod decoration;
pub(super) mod focus_ring;
mod layers;
mod native;
mod preview;
pub(super) mod replay;
#[path = "selection_paint.rs"]
pub(super) mod selection_paint;
mod shadow;
mod sticky;
mod translucent;

use super::{
    Counters, Renderer,
    hit::{HitIndex, RegionKind, ScrollerIndex},
    layout::{self, Extent, LayoutTree, Origin},
    nodes::{ChildOrder, Content, Decoration, Nodes, OrderedChild, Painted, Slot},
    selection::TextSelection,
};
use dekto_core::Tree;
use gpui::{
    App, Bounds, ContentMask, Corners, Hsla, PaintQuad, Pixels, Window, WindowTextSystem, px,
};
use std::{num::NonZeroU32, ops::Range};

use decoration::{background, image_radii, indicator, record_decoration};
pub(super) use focus_ring::is_calendar_day;
use focus_ring::{Ring, record_focus_ring, ring_box, ring_target};
pub(super) use layers::RootLayer;
use layers::{place_layer, queue_layers, restore_layers};
use native::{paint_date_row, record_disclosure, record_dividers, record_native};
pub(super) use preview::PreviewBuffers;
use preview::{
    dim_source, paint_preview_rows, queue_reorder_line, record_preview_input, undim_source,
};
use shadow::{paint_shadow, paint_thumb_shadows, record_shadow};
use sticky::{queue_sticky, record_sticky, unqueue_row};

/// Child lists this short are tested child by child; ordering checks cost more.
const LINEAR_CHILDREN: usize = 16;

/// Caps exception probes; larger sets use one linear scan, never repeated searches.
const MAX_SIDE_CHILDREN: usize = 128;

fn positioned_style(style: &dekto_core::Style) -> bool {
    style.position == Some(dekto_core::Position::Absolute)
        || style.inset.is_some_and(|edges| {
            [edges.top, edges.right, edges.bottom, edges.left]
                .into_iter()
                .any(|edge| match edge {
                    dekto_core::SignedLength::Auto => false,
                    dekto_core::SignedLength::Points(value)
                    | dekto_core::SignedLength::Percent(value) => value.get() != 0.0,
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

    #[expect(
        clippy::indexing_slicing,
        reason = "a `ClipId` is issued by `push` for this frame's vector, cleared only between frames, and stores its index plus one"
    )]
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
    /// `slot`'s drop shadow around `bounds` (`shadow::paint_shadow`).
    Shadow {
        slot: Slot,
        bounds: Bounds<Pixels>,
        opacity: f32,
        clip: Option<ClipId>,
    },
    /// The shadows of a slider's thumb at `bounds` (`shadow::paint_thumb_shadows`).
    ThumbShadows {
        bounds: Bounds<Pixels>,
        opacity: f32,
        clip: Option<ClipId>,
    },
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
        radii: Corners<Pixels>,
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
    /// What the sheets this recording drew lay over the page together (`sheet::stack`);
    /// `None` without a wash.
    wash: Option<Hsla>,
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
        self.wash = None;
    }

    fn quad(&mut self, quad: ClippedQuad) {
        self.quads.push(quad);
        match self.ops.last_mut() {
            Some(PaintOp::Quads { count }) => *count += 1,
            Some(
                PaintOp::Text { .. }
                | PaintOp::Input { .. }
                | PaintOp::Shadow { .. }
                | PaintOp::ThumbShadows { .. }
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

    /// What `clip` leaves of `viewport`.
    fn visible(&self, clip: Option<ClipId>, viewport: Bounds<Pixels>) -> Bounds<Pixels> {
        self.clips
            .bounds(clip)
            .unwrap_or(viewport)
            .intersect(&viewport)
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

    #[expect(
        clippy::indexing_slicing,
        reason = "deferred ids are issued by `defer` in this frame and the vector is cleared only between frames"
    )]
    fn replay(&mut self, id: DeferredId) {
        debug_assert!((id.0 as usize) < self.deferred.len());
        let quad = self.deferred[id.0 as usize].clone();
        self.quad(quad);
    }
}

#[cfg(test)]
impl Scratch {
    /// Every path the latest recording queued, in paint order.
    pub(super) fn recorded_paths(&self) -> Vec<super::debug_tests::RecordedPath> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Path { path, color, clip } => Some(super::debug_tests::RecordedPath {
                    bounds: path.bounds,
                    clip: *clip,
                    color: *color,
                }),
                _ => None,
            })
            .collect()
    }

    /// Date rows of the latest recording with the clip each paints under.
    fn recorded_date_rows(&self) -> Vec<super::debug_tests::ClippedDateRow> {
        self.ops
            .iter()
            .filter_map(|op| match op {
                PaintOp::Date { row, clip } => self
                    .date_rows
                    .get(*row)
                    .map(|recorded| recorded.probe_under(*clip)),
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
    pub(crate) fn window_fill(&self, explicit: Option<dekto_core::Color>) -> Hsla {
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
        if self.reordering() {
            self.refresh_reorder_frame(tree, fill, bounds, window, &text);
        }
        let color = self.text_selection_color(tree);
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
        if self.reordering() {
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
        let retry_width = self.layers.popovers.values().any(|state| {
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
    pub(crate) fn image_between_quad_runs(&self, id: dekto_core::NodeId) -> bool {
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
        let reorder = if self.reordering() {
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
            system_colors,
            splits: super::split::Splits { split_layouts, .. },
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
        let ring = ring_target(tree, focus);
        let (ring_box, ring_shape) = ring
            .and_then(|target| ring_box(nodes, tree, target))
            .map_or((None, Ring::CONTROL), |(slot, shape)| (Some(slot), shape));
        let shadow_reach = nodes.shadow_reach() * scale;
        record(
            &mut Traversal {
                nodes,
                popovers: &self.layers.popovers,
                sheets: &self.layers.sheets,
                topmost_blocking: self.layers.topmost_blocking,
                root_layers: &self.layers.root,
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
                inactive: focus.inactive || self.layers.front_sheet.is_some(),
                front_sheet: self
                    .layers
                    .front_sheet
                    .as_ref()
                    .filter(|_| !focus.inactive)
                    .map(|front| front.sheet),
                ring,
                ring_box,
                ring_shape,
                stepper_pressed,
                emphasized,
                selection_colors: selection_look.colors,
                system_colors,
                frame: *frame,
                scale,
                reorder_line: reorder.and_then(|reorder| reorder.line),
                preview: false,
                shadow_reach,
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
        self.layers.pending_show.retain(|id| {
            let drawn = self.nodes.slot(*id).is_some_and(|slot| {
                self.nodes
                    .get(slot)
                    .painted
                    .is_some_and(|painted| painted.frame == self.frame)
            });
            let drawn = drawn && self.animation.modal_entered(*id);
            if drawn {
                self.focus.post(dekto_core::Event {
                    node: *id,
                    kind: dekto_core::EventKind::Show,
                });
            }
            !drawn
        });
    }
}

impl Renderer {
    /// Paint ops the latest frame recorded, outside any reorder preview.
    #[cfg(test)]
    pub(crate) fn paint_op_count(&self) -> super::debug_tests::PaintOps {
        super::debug_tests::PaintOps {
            ops: self.paint.ops.len(),
            quads: self.paint.quads.len(),
        }
    }

    /// Steppers whose chrome frames have recorded since this renderer began.
    #[cfg(test)]
    pub(crate) fn stepper_records(&self) -> usize {
        self.paint.stepper_records
    }

    /// Date rows of the latest frame's recording and the clip each paints under.
    #[cfg(test)]
    pub(crate) fn recorded_date_rows(&self) -> Vec<super::debug_tests::ClippedDateRow> {
        self.paint.recorded_date_rows()
    }
}

struct ListPaint<'a> {
    indices: &'a dekto_core::NodeMap<super::list::RowIndex>,
    selection: Option<&'a selection_paint::Buffers>,
    /// Table body stripes; `None` unless some body paints them.
    stripes: Option<&'a super::table::Stripes>,
}

impl std::ops::Deref for ListPaint<'_> {
    type Target = dekto_core::NodeMap<super::list::RowIndex>;

    fn deref(&self) -> &Self::Target {
        self.indices
    }
}

struct Traversal<'a> {
    topmost_blocking: Option<dekto_core::NodeId>,
    popovers: &'a dekto_core::NodeMap<super::popover::State>,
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
    focus_target: Option<dekto_core::NodeId>,
    /// The input that draws a caret: the focus target of an active window.
    focused: Option<dekto_core::NodeId>,
    /// The window is inactive: Stepper and date arrows draw their chevrons grey (CUA-3
    /// C3-3), a `chevron` View draws its `inactive_color` (v59) and a slider a grey fill
    /// (HUE-1). Activation notifies the surface, so the next frame repaints them with no JS
    /// batch. Also set while the walk is behind `front_sheet`.
    inactive: bool,
    /// The open sheet of a key window, at which the walk clears `inactive`.
    front_sheet: Option<dekto_core::NodeId>,
    /// The node whose focus a ring shows (`ring_target`). A Slider and a Stepper draw
    /// their own ring only then.
    ring: Option<dekto_core::NodeId>,
    /// The box that ring surrounds (`ring_box`), if any this frame.
    ring_box: Option<Slot>,
    /// The shape of the ring around `ring_box`; nothing reads it without one.
    ring_shape: Ring,
    /// The held Stepper and the half it shows pressed.
    stepper_pressed: Option<(dekto_core::NodeId, dekto_core::StepperDirection)>,
    /// The input whose selection shows the active colour; every other input's shows
    /// the inactive one.
    emphasized: Option<dekto_core::NodeId>,
    selection_colors: crate::selection_colors::SelectionColors,
    /// Resolves the colours the native recorders draw themselves (HUE-1) and the scroll
    /// indicators' (hue-5b); the loop over the nodes reads it only where a bar is recorded.
    /// Not `selection_colors.secondary_label`: its fallback is one opaque grey for both
    /// appearances, and this one's follows the window's.
    system_colors: &'a crate::system_colors::SystemColors,
    frame: u64,
    scale: f32,
    /// The list a reorder drag marks a gap in, and the gap.
    reorder_line: Option<(Slot, super::list::ReorderGap)>,
    /// This recording is a reorder preview: text inputs draw what they show in place
    /// and record nothing into their own state.
    preview: bool,
    /// Device pixels every culling clip grows by: the largest shadow offset, scaled.
    shadow_reach: f32,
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
    /// that paints a sliver inside it, and by `reach` device pixels so no node whose
    /// shadow's moved box meets it is culled.
    fn of_clip(clip: Bounds<Pixels>, scale: f32, reach: f32) -> Self {
        let slack = 1.0 + reach;
        Self {
            left: f32::from(clip.left()) * scale - slack,
            top: f32::from(clip.top()) * scale - slack,
            right: f32::from(clip.right()) * scale + slack,
            bottom: f32::from(clip.bottom()) * scale + slack,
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
    #[expect(clippy::unnecessary_box_returns, reason = "the node's box is reused")]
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
#[expect(clippy::inline_always, reason = "only `record`'s node loop calls it")]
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
    if traversal.ring_box == Some(slot) {
        record_focus_ring(
            traversal,
            scratch,
            stack,
            &decoration,
            bounds,
            opacity,
            context.clip,
        );
    }
    if decoration.shadow {
        record_shadow(scratch, slot, bounds, opacity, context.clip);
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
                radii: image_radii(&state.decoration),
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
    let disabled = state.interest.disabled();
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
    if disabled || paragraph.partly_disabled() {
        // After the region, as a View's box is. The hit is the one the region has.
        let spans = (!disabled).then(|| RegionKind::Paragraph {
            leaf: leaf_bounds,
            text: paragraph.hit(wrap_width, scale, traversal.text, traversal.counters),
        });
        let clip = scratch.clips.bounds(clip).unwrap_or(viewport);
        traversal
            .hits
            .push_disabled_text(visited.bounds, clip, spans);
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
                quad: indicator(
                    bar,
                    traversal.system_colors,
                    visited.opacity * indicator_alpha,
                ),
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
    id: dekto_core::NodeId,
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
                    quad: indicator(bar, traversal.system_colors, opacity * alpha),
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
    let area = Area::of_clip(clip, traversal.scale, traversal.shadow_reach);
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
#[expect(clippy::too_many_lines, reason = "one arm per op kind in one loop")]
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
                    let text = translucent::Text {
                        bounds: *bounds,
                        wrap_width: *wrap_width,
                        scale,
                        opacity: *opacity,
                    };
                    translucent::paint(&mut scratch.adapter, paragraph, text, window, cx, counters);
                });
            }
            PaintOp::Image {
                slot,
                content,
                fitted,
                opacity,
                radii,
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
                                radii: *radii,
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
            PaintOp::Shadow {
                slot,
                bounds,
                opacity,
                clip,
            } => {
                paint_shadow(
                    nodes,
                    &scratch.clips,
                    *slot,
                    *bounds,
                    *opacity,
                    *clip,
                    window,
                );
            }
            PaintOp::ThumbShadows {
                bounds,
                opacity,
                clip,
            } => {
                paint_thumb_shadows(&scratch.clips, *bounds, *opacity, *clip, window);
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
    // A shadow op (slot, bounds, opacity, clip) is smaller than an image's, so v64 left
    // the op the size it was.
    assert_eq!(size_of::<PaintOp>(), 200);
    assert_eq!(size_of::<super::NodeState>(), 232);
    assert_eq!(size_of::<dekto_core::Op>(), 128);
    assert_eq!(size_of::<dekto_core::Props>(), 64);
    assert_eq!(size_of::<dekto_core::PropsPatch>(), 120);
    assert_eq!(size_of::<dekto_core::NodeChange>(), 32);
    assert_eq!(size_of::<dekto_core::ListRowMetadata>(), 8);
}

#[cfg(all(test, feature = "test-support"))]
#[path = "../tests/popover.rs"]
mod popover_tests;
