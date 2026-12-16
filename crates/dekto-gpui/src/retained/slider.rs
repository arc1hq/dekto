//! Native Slider geometry and pointer drag, on the main thread with no JS involvement.
//!
//! Core owns the live value (`Tree::slider_state`); this module draws it and changes it
//! only through `Tree::set_slider_value`, which clamps, snaps and refuses changes to a
//! disabled slider. Nothing here is retained per frame: paint reads the value and the
//! colours from the tree for each painted slider, so a value change needs a frame but
//! no layout and no restyle.
//!
//! Geometry, all inside the content box: the thumb diameter D is the content height
//! clamped to the content width; the track is 4 points thick (clamped to D), centred
//! vertically and inset by D/2 at both ends, so the thumb never leaves the box; the
//! fill runs from the track start to the thumb centre.
//!
//! Focus ring: while a slider that is not disabled is the keyboard-visible focus
//! target of an active window (the rule that applies `focus_style`: Tab, or a key on a
//! pointer-focused node, never a click alone), paint draws a ring in the fill colour
//! around the thumb, outside it, as the platform does around a knob. It is paint only:
//! the thumb, track and hit area keep their geometry. Checkbox and Switch draw theirs
//! as a JS `focus_style` border in their accent colour; a slider has no border to
//! recolour, because a border would shrink the content box and so the thumb. A slider
//! that declares its own `focus_style` owns its indicator and gets no native ring,
//! exactly as a JS default overlay would be replaced.
//!
//! Window that is not key: the fill is grey (`inactive_fill`) whatever colour was declared,
//! as `NSSlider` greys its own and an app's `trackFillColor`. The track and thumb stay.
//!
//! Pointer: a primary press-down on a slider that is not disabled starts a drag, posts
//! `slide_start` when subscribed, then jumps the value to the pointer. Each move while
//! the button is held maps the pointer's x onto the track, clamped to its ends, so a
//! pointer outside the slider keeps dragging. Every change posts `value_change` when
//! subscribed. Any release ends the drag and posts `slide_end` exactly when the drag
//! posted `slide_start`, so JS always sees balanced pairs. A slider destroyed, detached
//! or hidden mid-drag ends the drag silently: JS removed it and expects nothing more.
//!
//! Keys and assistive technology adjust the value too (`Adjustment`): one step (1% of
//! the range when continuous), one page (10% of the range rounded to whole steps, at
//! least one), either end, or an exact value. They compute a target in value space,
//! clamp it into the range and let core snap it. They post `value_change` only, never
//! `slide_*`, which stay pointer-only. Every native value change marks the published
//! accessibility values stale, because it moves neither the tree revision nor the
//! layout generation that otherwise invalidate the cached snapshot.
use super::{Renderer, layout::LayoutTree, nodes::Slot};
use crate::system_colors::SystemColors;
use dekto_core::{Event, EventKind, Modifiers, NodeId, SliderProps, Tree, ValueChange};
use gpui::{BorderStyle, Bounds, Corners, Edges, Hsla, PaintQuad, Pixels, Point, px, quad};

/// Track thickness in logical points, before clamping to the thumb diameter.
const TRACK_THICKNESS: f32 = 4.0;

/// Width of the thumb's outline, drawn in the track colour so a thumb whose colour
/// matches the background (a white thumb on a white window) still shows its edge. Over the
/// white thumb the default one is 230 in Light, where `NSSlider`'s shadow reads 238 to 249
/// beside its knob (hue-10's probe), and cannot be seen in Dark, where the knob needs none.
const THUMB_OUTLINE: f32 = 1.0;

/// Width of the focus ring around the thumb: the width of the ring border Checkbox
/// and Switch draw.
const FOCUS_RING: f32 = 2.0;

/// The fill over the default track in a window that is not key: `NSSlider`'s, black or white
/// at 36/255 (hue-5d's offscreen probe, macOS 27.2), which lands on 197 on white and on 81
/// on the dark window's 30.
const INACTIVE_FILL: dekto_core::ColorValue = dekto_core::ColorValue::Pair {
    light: dekto_core::Color {
        r: 0,
        g: 0,
        b: 0,
        a: 36,
    },
    dark: dekto_core::Color {
        r: 255,
        g: 255,
        b: 255,
        a: 36,
    },
};

/// The same over a track of the app's own, which `NSSlider` has no twin of: the opaque grey
/// 170 `NSProgressIndicator` fills its bar with there. A track may have any colour in either
/// appearance, and the ink above would be lost on one that is already light in Dark.
const INACTIVE_FILL_ON_APP_TRACK: dekto_core::ColorValue =
    dekto_core::ColorValue::Rgba(dekto_core::Color {
        r: 170,
        g: 170,
        b: 170,
        a: 255,
    });

/// The grey fill of `slider` in a window that is not key.
fn inactive_fill(slider: &SliderProps) -> dekto_core::ColorValue {
    if slider.track_color.is_some() {
        INACTIVE_FILL_ON_APP_TRACK
    } else {
        INACTIVE_FILL
    }
}

/// What a slider shows of the keyboard focus and of its window. An inactive window shows no
/// focus ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Emphasis {
    /// Neither of the others.
    Plain,
    /// A focus ring around the thumb.
    FocusRing,
    /// The window is not key: the fill is grey.
    Inactive,
}

/// Share of the range one continuous step moves.
const CONTINUOUS_STEP: f64 = 0.01;

/// Share of the range one page moves, before rounding to whole steps.
const PAGE: f64 = 0.1;

/// Which way an adjustment moves the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Increase,
    Decrease,
}

/// A keyboard or assistive-technology change of a slider's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Adjustment {
    /// One step: `step`, or 1% of the range when continuous.
    Step(Direction),
    /// One page: see `page_step`.
    Page(Direction),
    Minimum,
    Maximum,
    /// An exact value from assistive technology, clamped into the range; a value that
    /// is not finite changes nothing.
    To(f64),
}

impl Adjustment {
    /// The adjustment a key named `name` makes on a focused slider. Shortcuts that hold
    /// Control, Option, Command or Function are left alone; Shift is ignored. GPUI
    /// reports no Function modifier for arrows and page keys on macOS.
    fn of_key(name: &str, modifiers: Modifiers) -> Option<Self> {
        if !super::focus::plain(modifiers) {
            return None;
        }
        Some(match name {
            "right" | "up" => Self::Step(Direction::Increase),
            "left" | "down" => Self::Step(Direction::Decrease),
            "pageup" => Self::Page(Direction::Increase),
            "pagedown" => Self::Page(Direction::Decrease),
            "home" => Self::Minimum,
            "end" => Self::Maximum,
            _ => return None,
        })
    }

    /// The unsnapped value this adjustment asks of `slider`, clamped into its range so
    /// `set_slider_value` accepts it; `None` for a value that is not finite.
    fn target(self, slider: &SliderProps) -> Option<f64> {
        let value = slider.state.value();
        let moved = |delta: f64, direction| match direction {
            Direction::Increase => value + delta,
            Direction::Decrease => value - delta,
        };
        let target = match self {
            Self::Step(direction) => moved(small_step(slider), direction),
            Self::Page(direction) => moved(page_step(slider), direction),
            Self::Minimum => slider.min,
            Self::Maximum => slider.max,
            Self::To(value) => value,
        };
        // Bounded inputs keep every sum finite; only `To` can carry a non-finite value.
        target
            .is_finite()
            .then(|| target.clamp(slider.min, slider.max))
    }
}

/// What one arrow key or `Increment` moves: the step, or 1% of the range when the
/// slider is continuous.
pub(super) fn small_step(slider: &SliderProps) -> f64 {
    if slider.step > 0.0 {
        slider.step
    } else {
        (slider.max - slider.min) * CONTINUOUS_STEP
    }
}

/// What one page key moves, published as the jump: 10% of the range rounded to whole
/// steps but at least one step, or exactly 10% of the range when continuous.
pub(super) fn page_step(slider: &SliderProps) -> f64 {
    let range = slider.max - slider.min;
    if slider.step > 0.0 {
        (range * PAGE / slider.step).round().max(1.0) * slider.step
    } else {
        range * PAGE
    }
}

/// The pointer claim of a press on a slider, which moves its value until the release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Drag {
    slider: NodeId,
    /// `slide_start` was posted, so the release owes a `slide_end`.
    announced: bool,
}

/// The track of a slider drawn in a content box.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Track {
    content: Bounds<Pixels>,
    /// Thumb diameter: content height clamped to content width.
    diameter: Pixels,
}

/// The three rectangles a slider draws, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Parts {
    pub(crate) track: Bounds<Pixels>,
    /// Zero width at the minimum.
    pub(crate) fill: Bounds<Pixels>,
    pub(crate) thumb: Bounds<Pixels>,
}

impl Track {
    fn new(content: Bounds<Pixels>) -> Self {
        let width = content.size.width.max(Pixels::ZERO);
        let height = content.size.height.max(Pixels::ZERO);
        Self {
            content,
            diameter: height.min(width),
        }
    }

    /// X of the thumb centre at the minimum.
    fn start(self) -> Pixels {
        self.content.origin.x + self.diameter / 2.0
    }

    /// Distance the thumb centre travels from minimum to maximum.
    fn length(self) -> Pixels {
        (self.content.size.width - self.diameter).max(Pixels::ZERO)
    }

    /// Position along the track of window x `x`, in 0..=1 with positions beyond either
    /// end clamped to it; `None` for a track with no length, where every position is
    /// both ends.
    fn fraction_at(self, x: Pixels) -> Option<f64> {
        let length = f64::from(f32::from(self.length()));
        (length > 0.0).then(|| (f64::from(f32::from(x - self.start())) / length).clamp(0.0, 1.0))
    }

    /// The parts drawn with the thumb at `fraction` (0..=1) of the track.
    fn parts(self, fraction: f32) -> Parts {
        let diameter = self.diameter;
        let thickness = px(TRACK_THICKNESS).min(diameter);
        let middle = self.content.origin.y + self.content.size.height / 2.0;
        let start = self.start();
        let centre = start + self.length() * fraction;
        let track_top = middle - thickness / 2.0;
        Parts {
            track: Bounds::new(
                gpui::point(start, track_top),
                gpui::size(self.length(), thickness),
            ),
            fill: Bounds::new(
                gpui::point(start, track_top),
                gpui::size(centre - start, thickness),
            ),
            thumb: Bounds::new(
                gpui::point(centre - diameter / 2.0, middle - diameter / 2.0),
                gpui::size(diameter, diameter),
            ),
        }
    }
}

/// Where `value` lies in `slider`'s range, in 0..=1; the start for an empty range.
fn fraction(slider: &SliderProps, value: f64) -> f32 {
    let range = slider.max - slider.min;
    if range > 0.0 {
        crate::style::number(((value - slider.min) / range).clamp(0.0, 1.0))
    } else {
        0.0
    }
}

/// The unsnapped value at `fraction` of `slider`'s range. Clamped, because the sum can
/// round one unit past `max`, which `set_slider_value` would reject as out of bounds.
fn value_at(slider: &SliderProps, fraction: f64) -> f64 {
    (slider.min + fraction * (slider.max - slider.min)).clamp(slider.min, slider.max)
}

/// The content box of a node painted at `bounds`: inside its border and padding.
pub(super) fn content_box(
    layout: &LayoutTree,
    node: super::layout::LayoutNode,
    bounds: Bounds<Pixels>,
    scale: f32,
) -> Bounds<Pixels> {
    let border = layout.border(node);
    let padding = layout.padding(node);
    let inset = taffy::Rect {
        left: border.left + padding.left,
        right: border.right + padding.right,
        top: border.top + padding.top,
        bottom: border.bottom + padding.bottom,
    };
    super::paint::padding_box(bounds, inset, scale)
}

/// A solid rounded quad; colours are premultiplied by the accumulated `opacity`.
fn solid(bounds: Bounds<Pixels>, color: Hsla, opacity: f32) -> PaintQuad {
    let mut clear = color;
    clear.a = 0.0;
    quad(
        bounds,
        Corners::all(bounds.size.height / 2.0).clamp_radii_for_quad_size(bounds.size),
        color.opacity(opacity),
        Edges::default(),
        clear.opacity(opacity),
        BorderStyle::default(),
    )
}

/// Whether `bounds` covers any area. Shared with the Stepper's chrome; `#[inline]` keeps
/// a local copy in each caller's codegen unit, as both callers are on the paint path (PF-4).
#[inline]
pub(super) fn has_area(bounds: Bounds<Pixels>) -> bool {
    bounds.size.width > Pixels::ZERO && bounds.size.height > Pixels::ZERO
}

/// The track, fill and thumb quads, in paint order, of `slider` at its live value drawn
/// in `content` with accumulated `opacity`, then the focus ring when `emphasis` has one. A
/// part with no area is left out, so a slider at its minimum draws no fill and a box
/// with no area draws nothing, not even a ring. Its colours are resolved out of `system`,
/// but for the fill of an inactive window.
// Called from the paint loop for sliders only. Never inlined: inlined into that loop, as
// some codegen-unit groupings did, it made every node about 6% slower. Not `#[cold]`
// (see `paint::record_node`).
#[inline(never)]
pub(super) fn quads(
    slider: &SliderProps,
    content: Bounds<Pixels>,
    opacity: f32,
    emphasis: Emphasis,
    system: &SystemColors,
) -> impl Iterator<Item = PaintQuad> {
    let parts = Track::new(content).parts(fraction(slider, slider.state.value()));
    let color = |declared: Option<dekto_core::ColorValue>, default| {
        crate::style::resolve(declared.unwrap_or(default), system)
    };
    let track = color(slider.track_color, SliderProps::DEFAULT_TRACK_COLOR);
    let declared_fill = match emphasis {
        Emphasis::Inactive => Some(inactive_fill(slider)),
        Emphasis::Plain | Emphasis::FocusRing => slider.fill_color,
    };
    let fill = color(declared_fill, SliderProps::DEFAULT_FILL_COLOR);
    let thumb = color(slider.thumb_color, SliderProps::DEFAULT_THUMB_COLOR);
    let outline = px(THUMB_OUTLINE).min(parts.thumb.size.width / 2.0);
    let ring = (emphasis == Emphasis::FocusRing && has_area(parts.thumb)).then(|| {
        let bounds = parts.thumb.dilate(px(FOCUS_RING));
        let mut clear = fill;
        clear.a = 0.0;
        quad(
            bounds,
            Corners::all(bounds.size.width / 2.0),
            clear,
            Edges::all(px(FOCUS_RING)),
            fill.opacity(opacity),
            BorderStyle::default(),
        )
    });
    let thumb = quad(
        parts.thumb,
        Corners::all(parts.thumb.size.width / 2.0),
        thumb.opacity(opacity),
        Edges::all(outline),
        track.opacity(opacity),
        BorderStyle::default(),
    );
    [
        solid(parts.track, track, opacity),
        solid(parts.fill, fill, opacity),
        thumb,
    ]
    .into_iter()
    .filter(|part| has_area(part.bounds))
    .chain(ring)
}

/// The slider declaration of live node `id`, if it is a slider.
fn declaration(tree: &Tree, id: NodeId) -> Option<&SliderProps> {
    super::nodes::native_leaf(tree.get(id)?)?.slider()
}

impl Renderer {
    /// The track slider `slot` was last painted with; `None` before its first paint.
    fn painted_track(&self, slot: Slot) -> Option<Track> {
        let state = self.nodes.get(slot);
        let bounds = state.painted?.bounds;
        let scale = self.scale?;
        Some(Track::new(content_box(
            &self.layout,
            state.layout,
            bounds,
            scale,
        )))
    }

    /// A primary press at `position`, after focus moved: when it lands on a slider that
    /// is not disabled, starts a drag and jumps the value to the pointer. Returns
    /// whether the value changed, which needs a frame. Events it posts follow the focus
    /// events of the same press.
    pub(crate) fn press_slider(&mut self, tree: &mut Tree, position: Point<Pixels>) -> bool {
        self.end_slider_drag(tree);
        let Some(id) = self.hits.hover_target(position) else {
            return false;
        };
        let Some(slider) = declaration(tree, id) else {
            return false;
        };
        if slider.disabled {
            return false;
        }
        let announced = slider.slide;
        if announced {
            self.focus.post(Event {
                node: id,
                kind: EventKind::SlideStart,
            });
        }
        self.start_claim(
            tree,
            Drag {
                slider: id,
                announced,
            },
        );
        self.drag_slider(tree, position)
    }

    /// A pointer move to `position` with the primary button held: moves a dragged
    /// slider's value to the pointer, clamped to the track's ends. Returns whether the
    /// value changed, which needs a frame and no layout.
    pub(crate) fn drag_slider(&mut self, tree: &mut Tree, position: Point<Pixels>) -> bool {
        let Some(&Drag { slider: id, .. }) = self.pointer.get::<Drag>() else {
            return false;
        };
        // Commits end a drag whose slider is destroyed, and only commits change the tree.
        let Some(slider) = declaration(tree, id) else {
            unreachable!("a dragged slider is live");
        };
        // A list can evict the row of a shown slider while the drag is held; the value
        // then stays until the row is laid out again or the button is released.
        let Some(fraction) = self
            .nodes
            .slot(id)
            .and_then(|slot| self.painted_track(slot))
            .and_then(|track| track.fraction_at(position.x))
        else {
            return false;
        };
        let value = value_at(slider, fraction);
        self.set_slider_value(tree, id, value)
    }

    /// Applies `adjustment` to the focused slider when `name` is one of its keys, after
    /// the key's own events were queued. Returns whether the value changed, which needs
    /// a frame and no layout. Call on key-down only, repeats included.
    pub(super) fn slider_key(&mut self, tree: &mut Tree, name: &str, modifiers: Modifiers) -> bool {
        match (self.focus.target, Adjustment::of_key(name, modifiers)) {
            (Some(id), Some(adjustment)) => self.adjust_slider(tree, id, adjustment),
            _ => false,
        }
    }

    /// Moves slider `id`'s value as `adjustment` asks. Not a slider (a key on another
    /// focused node, or a stale target): no-op. Returns whether the value changed.
    pub(super) fn adjust_slider(
        &mut self,
        tree: &mut Tree,
        id: NodeId,
        adjustment: Adjustment,
    ) -> bool {
        let Some(value) = declaration(tree, id).and_then(|slider| adjustment.target(slider)) else {
            return false;
        };
        self.set_slider_value(tree, id, value)
    }

    /// Sets live slider `id` to `value`, which lies in its range, through core, which
    /// snaps it and refuses a disabled slider. A change marks the published value
    /// stale and posts `value_change` (`sync: false`) when subscribed. Returns whether
    /// the value changed.
    fn set_slider_value(&mut self, tree: &mut Tree, id: NodeId, value: f64) -> bool {
        let changed = match tree.set_slider_value(id, value) {
            Ok(changed) => changed,
            Err(reason) => {
                // The node is a live slider and the value is clamped into its validated
                // range, so only an exhausted revision refuses it; the value stays.
                debug_assert_eq!(reason, dekto_core::Reason::Revision);
                false
            }
        };
        if changed {
            self.a11y_values_changed();
            // A controlled slider posts every native change: JS needs each revision.
            if let Some(slider) =
                declaration(tree, id).filter(|slider| slider.value_change || slider.value.is_some())
            {
                self.post_value_change(id, slider.state.value(), slider.state.revision());
            }
        }
        changed
    }

    /// Posts `value_change` for numeric leaf `id` (a Slider or Stepper) at core's
    /// `value` and `revision` after a native change.
    pub(super) fn post_value_change(&mut self, id: NodeId, value: f64, revision: u64) {
        let Ok(change) = ValueChange::new(value, revision) else {
            unreachable!("core keeps numeric values and revisions within wire bounds");
        };
        self.focus.post(Event {
            node: id,
            kind: EventKind::ValueChange(change),
        });
    }

    /// Ends a drag on release, posting `slide_end` when the drag posted `slide_start`.
    pub(super) fn end_slider_drag(&mut self, tree: &Tree) {
        if let Some(drag) = self.pointer.take::<Drag>() {
            self.finish_slider_drag(tree, drag);
        }
    }

    /// Ends `drag`, already out of the pointer claim, as a release does.
    pub(super) fn finish_slider_drag(&mut self, tree: &Tree, drag: Drag) {
        if let Drag {
            slider,
            announced: true,
        } = drag
        {
            debug_assert!(tree.get(slider).is_some(), "commits end a drag first");
            self.focus.post(Event {
                node: slider,
                kind: EventKind::SlideEnd,
            });
        }
    }

    /// Ends, without posting, a drag whose slider a commit destroyed, detached or
    /// hid. O(depth) per commit while a drag is held, free otherwise.
    pub(super) fn commit_slider_drag(&mut self, tree: &Tree) {
        if let Some(drag) = self.pointer.get::<Drag>()
            && !self.shown(tree, drag.slider)
        {
            self.pointer.take::<Drag>();
        }
    }

    /// The parts slider `id` draws at its current value in the latest frame's
    /// geometry, if it was painted then.
    #[cfg(test)]
    pub(crate) fn slider_parts(&self, tree: &Tree, id: NodeId) -> Option<Parts> {
        let slot = self.nodes.slot(id)?;
        let slider = declaration(tree, id)?;
        self.painted_bounds(id)?;
        Some(
            self.painted_track(slot)?
                .parts(fraction(slider, slider.state.value())),
        )
    }

    /// The slider a held press is dragging.
    #[cfg(test)]
    pub(crate) fn dragged_slider(&self) -> Option<NodeId> {
        self.pointer.get::<Drag>().map(|drag| drag.slider)
    }
}

#[cfg(test)]
mod tests {
    use super::{Track, fraction, value_at};
    use dekto_core::SliderProps;
    use gpui::{Bounds, point, px, size};

    fn track(width: f32, height: f32) -> Track {
        Track::new(Bounds::new(
            point(px(10.0), px(20.0)),
            size(px(width), px(height)),
        ))
    }

    #[test]
    fn the_thumb_is_the_content_height_clamped_to_the_width() {
        assert_eq!(track(100.0, 20.0).diameter, px(20.0));
        assert_eq!(track(12.0, 20.0).diameter, px(12.0));
        // A square box has no travel: every pointer position is both ends.
        assert_eq!(track(20.0, 20.0).length(), px(0.0));
        assert_eq!(track(20.0, 20.0).fraction_at(px(25.0)), None);
        // A box with no area draws a thumb of no size.
        assert_eq!(track(-4.0, 20.0).diameter, px(0.0));
    }

    #[test]
    fn pointer_positions_clamp_to_the_track_ends() {
        let track = track(120.0, 20.0);
        // Travel runs from x 20 to x 120.
        assert_eq!(track.fraction_at(px(20.0)), Some(0.0));
        assert_eq!(track.fraction_at(px(70.0)), Some(0.5));
        assert_eq!(track.fraction_at(px(-500.0)), Some(0.0));
        assert_eq!(track.fraction_at(px(9_000.0)), Some(1.0));
    }

    #[test]
    fn values_map_to_and_from_the_range() {
        let slider = SliderProps {
            min: -50.0,
            max: 50.0,
            ..SliderProps::default()
        };
        assert!((fraction(&slider, 25.0) - 0.75).abs() < f32::EPSILON);
        assert!((value_at(&slider, 0.75) - 25.0).abs() < f64::EPSILON);
        let pinned = SliderProps {
            min: 3.0,
            max: 3.0,
            ..SliderProps::default()
        };
        assert!(fraction(&pinned, 3.0).abs() < f32::EPSILON);
        // The widest legal range stays within the bounds `set_slider_value` accepts.
        let widest = SliderProps {
            min: -dekto_core::slider::MAX_SLIDER_NUMBER,
            max: dekto_core::slider::MAX_SLIDER_NUMBER,
            ..SliderProps::default()
        };
        for step in 0..=1000_u32 {
            let value = value_at(&widest, f64::from(step) / 1000.0);
            assert!(
                dekto_core::slider::validate_number(value).is_ok(),
                "{value}"
            );
        }
    }
}
