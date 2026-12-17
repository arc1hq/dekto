//! Surface-local native loops and style-field transitions. No clock, allocation or
//! frame demand while idle.
//!
//! A transition runs one animatable style field (`background`, `border_color`,
//! `opacity`, `margin`) from its displayed value towards the effective target. Paint
//! targets live in the decoration; margins are sampled before layout. Its clock starts at the
//! first frame that draws it, so commit latency never shortens it. It lives only while
//! drawn: the end of every painted frame drops each transition its final recording did
//! not draw (hidden, culled, detached, outside a list window), so its node shows the
//! target from then on.
use super::nodes::Decoration;
use crate::system_colors::SystemColors;
use dekto_core::{
    ColorValue, Kind, LayerAnimation, ModalLayer, NodeId, NodeKind, NodeMap, NodeRef, NodeSet,
    TransitionEasing,
};
use gpui::{App, Bounds, Hsla, Path, PathBuilder, Pixels, Rgba, Window, point, px};
use std::time::{Duration, Instant};

enum Running {
    Loop { color: Hsla },
}

/// A colour in straight sRGB with each channel multiplied by alpha, the space CSS
/// interpolates legacy colours in. No colour is transparent black.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Premultiplied {
    red: f32,
    green: f32,
    blue: f32,
    alpha: f32,
}

impl Premultiplied {
    fn of(color: Option<Hsla>) -> Self {
        let Some(color) = color else {
            return Self {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
                alpha: 0.0,
            };
        };
        let rgba = Rgba::from(color);
        Self {
            red: rgba.r * rgba.a,
            green: rgba.g * rgba.a,
            blue: rgba.b * rgba.a,
            alpha: rgba.a,
        }
    }

    /// Un-premultiplies; fully transparent draws nothing, like an absent colour.
    fn color(self) -> Option<Hsla> {
        if self.alpha <= 0.0 {
            return None;
        }
        let straight = |channel: f32| (channel / self.alpha).clamp(0.0, 1.0);
        Some(Hsla::from(Rgba {
            r: straight(self.red),
            g: straight(self.green),
            b: straight(self.blue),
            a: self.alpha.min(1.0),
        }))
    }
}

/// Linear interpolation of a transitioned value.
trait Mix: Copy + PartialEq {
    /// `self` at weight 0, `target` at weight 1.
    fn mix(self, target: Self, weight: f32) -> Self;
}

impl Mix for f32 {
    fn mix(self, target: Self, weight: f32) -> Self {
        self + (target - self) * weight
    }
}

impl Mix for [f32; 4] {
    fn mix(self, target: Self, weight: f32) -> Self {
        let [top, right, bottom, left] = self;
        let [target_top, target_right, target_bottom, target_left] = target;
        [
            top.mix(target_top, weight),
            right.mix(target_right, weight),
            bottom.mix(target_bottom, weight),
            left.mix(target_left, weight),
        ]
    }
}

impl Mix for Premultiplied {
    fn mix(self, target: Self, weight: f32) -> Self {
        Self {
            red: self.red.mix(target.red, weight),
            green: self.green.mix(target.green, weight),
            blue: self.blue.mix(target.blue, weight),
            alpha: self.alpha.mix(target.alpha, weight),
        }
    }
}

/// GPUI's easing curve for a protocol easing (crates/gpui/src/elements/animation.rs:
/// `linear` 490, `quadratic` 495, `ease_in_out` 500, `ease_out_quint` 510).
pub(super) fn ease(easing: TransitionEasing, progress: f32) -> f32 {
    match easing {
        TransitionEasing::Linear => gpui::linear(progress),
        TransitionEasing::EaseIn => gpui::quadratic(progress),
        TransitionEasing::EaseOut => gpui::ease_out_quint()(progress),
        TransitionEasing::EaseInOut => gpui::ease_in_out(progress),
    }
}

/// When a transition runs and how it eases. Every timing has a positive duration.
#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    duration: Duration,
    easing: TransitionEasing,
}

impl Timing {
    /// The timing of a style's declarations; `None` when its duration is zero, which
    /// means changes apply at once.
    pub(super) fn of(style: &dekto_core::Style) -> Option<Self> {
        let milliseconds = style.transition_duration.unwrap_or_default().get();
        (milliseconds > 0).then(|| Self {
            duration: Duration::from_millis(u64::from(milliseconds)),
            easing: style.transition_easing.unwrap_or_default(),
        })
    }
}

/// One field in flight towards the decoration's value.
#[derive(Clone, Copy, Debug)]
struct Tween<T> {
    /// Displayed when the change was observed.
    from: T,
    /// Drawn by the latest recording; an interruption continues from here.
    shown: T,
    timing: Timing,
    /// The first frame that drew it; `None` until a recording reaches it.
    start: Option<Instant>,
}

impl<T: Mix> Tween<T> {
    fn new(from: T, timing: Timing) -> Self {
        Self {
            from,
            shown: from,
            timing,
            start: None,
        }
    }
}

/// Advances `slot` to `now` and returns the value to draw while it is in flight. An
/// ended (or, under reduce motion, every) tween is removed and draws `target`.
fn step<T: Mix>(slot: &mut Option<Tween<T>>, target: T, now: Instant, snap: bool) -> Option<T> {
    let tween = slot.as_mut()?;
    let start = *tween.start.get_or_insert(now);
    let elapsed = now.saturating_duration_since(start);
    if snap || elapsed >= tween.timing.duration {
        *slot = None;
        return None;
    }
    let progress = elapsed.as_secs_f32() / tween.timing.duration.as_secs_f32();
    tween.shown = tween.from.mix(target, ease(tween.timing.easing, progress));
    Some(tween.shown)
}

/// Starts `slot` towards `target`, from what it last drew if it is in flight. A tween
/// that would start at its target is not kept.
fn retarget<T: Mix>(slot: &mut Option<Tween<T>>, previous: T, target: T, timing: Timing) {
    let from = slot.as_ref().map_or(previous, |tween| tween.shown);
    *slot = (from != target).then(|| Tween::new(from, timing));
}

/// A margin restyle that changed: each edge's points before and after, `None` for auto.
#[derive(Clone, Copy)]
pub(super) struct MarginMotion {
    previous: [Option<f32>; 4],
    target: [Option<f32>; 4],
}

/// Every paint field of one node in flight. At least one field is always present.
#[derive(Default)]
struct Transition {
    background: Option<Tween<Premultiplied>>,
    border_color: Option<Tween<Premultiplied>>,
    opacity: Option<Tween<f32>>,
    margin: Option<Tween<[f32; 4]>>,
    /// Points per edge, `None` for an auto edge, which never animates.
    margin_target: [Option<f32>; 4],
    /// The recording that last drew it.
    drawn: u64,
}

impl Transition {
    fn is_empty(&self) -> bool {
        self.background.is_none()
            && self.border_color.is_none()
            && self.opacity.is_none()
            && self.margin.is_none()
    }
}

/// Whether two decorations draw the same animatable paint fields.
pub(super) fn same_paint(previous: &Decoration, next: &Decoration) -> bool {
    previous.background == next.background
        && previous.border_color == next.border_color
        && previous.opacity.to_bits() == next.opacity.to_bits()
}

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of the current frame"
)]
pub(super) struct Animations {
    modals: NodeMap<ModalMotion>,
    commit_time: Option<Instant>,
    running: NodeMap<Running>,
    transitions: NodeMap<Transition>,
    #[cfg(test)]
    margin_queries: std::cell::Cell<usize>,
    epoch: Option<Instant>,
    frame_time: Option<Instant>,
    painted: bool,
    /// The latest recording drew a sheet on its way in or out.
    sheet_fades: bool,
    reduce_motion: bool,
    /// Recordings begun so far; identifies the latest one.
    recording: u64,
    /// A recording of the frame being painted has run, so paint stamps already name it.
    recorded: bool,
    /// The frame that just ended dropped a margin's motion, so the geometry it drew is
    /// replaced by that of the target in the next one.
    dropped_margin: bool,
    /// A transitioning reorder source and the factor its displayed opacity is scaled
    /// by, for one recording (see `dim_transitioning`).
    dimmed: Option<(NodeId, f32)>,
    /// Overlay scroll indicators that are not hidden; empty at rest.
    indicators: super::indicator::Indicators,
    /// Scroll requests of Views that wait or travel; empty at rest.
    pub(super) motions: super::scroll_motion::Motions,
    /// Views that stay at their end; empty without `stick_to_end`.
    pub(super) followers: super::stick_to_end::Followers,
    /// Views that declare `at_end_change`, whatever axes they scroll.
    pub(super) end_watchers: NodeSet,
}

impl Animations {
    /// Whether this frame draws native loops; read once per recording.
    pub(super) fn looping(&self) -> bool {
        self.frame_time.is_some() && !self.running.is_empty()
    }

    /// Whether the frame being painted has recorded: a node it drew carries this
    /// frame's stamp, and the frame before is the one on screen.
    pub(super) fn recorded(&self) -> bool {
        self.recorded
    }

    pub(super) fn refresh(&mut self, node: NodeRef<'_>, system: &SystemColors) {
        if let NodeKind::Element(Kind::ActivityIndicator(indicator)) = node.kind() {
            if indicator.animating {
                self.running
                    .entry(node.id())
                    .or_insert_with(|| Running::Loop {
                        color: crate::style::resolve(indicator.color(), system),
                    });
            } else {
                self.remove(node.id());
            }
        }
    }

    /// Forgets everything animating `id`, which was destroyed.
    pub(super) fn remove(&mut self, id: NodeId) {
        self.modals.remove(&id);
        self.running.remove(&id);
        self.transitions.remove(&id);
        self.indicators.remove(id);
        self.motions.remove(id);
        self.followers.remove(id);
        self.end_watchers.remove(&id);
    }

    /// Follows the system scroller style: `true` hides scroll indicators at rest.
    /// Returns whether it changed.
    pub(super) fn set_overlay_scrollers(&mut self, overlay: bool) -> bool {
        self.indicators.set_overlay(overlay)
    }

    /// Content of scroll area `id` moved through scrolling (wheel, keys, a reveal, a
    /// programmatic scroll or autoscroll), never through layout anchoring or a clamp:
    /// its overlay indicator shows and its hold restarts.
    pub(super) fn indicator_scrolled(&mut self, id: NodeId) {
        self.indicators.scrolled(id);
    }

    /// The alpha this recording draws `area`'s indicators with, from the frame's
    /// clock; marks the frame as needing a successor while it moves.
    // Called once per drawn scroll area with overflow; see `Indicators::sample`.
    #[inline]
    pub(super) fn indicator(&mut self, area: &super::indicator::Area) -> f32 {
        let sample = self.indicators.sample(
            area,
            super::indicator::Frame {
                now: self.frame_time,
                recording: self.recording,
                snap: self.reduce_motion,
            },
        );
        self.painted |= sample.animating;
        sample.alpha
    }

    /// Re-resolves which shown indicator the pointer holds; `None` once it left the
    /// window. Returns whether the frame must be drawn again.
    pub(super) fn hover_indicators(&mut self, pointer: Option<gpui::Point<Pixels>>) -> bool {
        self.indicators.hover(pointer)
    }

    /// Whether no indicator has state and the frame read no clock: a window at rest.
    #[cfg(test)]
    pub(super) fn indicators_idle(&self) -> bool {
        self.indicators.is_empty() && self.frame_time.is_none()
    }

    /// When the surface timer must wake to start an indicator's fade.
    pub(super) fn indicator_deadline(&self) -> Option<Instant> {
        self.indicators.deadline()
    }

    /// Starts every animatable field that differs between `previous`, the decoration
    /// on screen, and `next`, the node's new decoration, with `timing`. A field already
    /// in flight continues from the value it last drew; others keep running.
    pub(super) fn start(
        &mut self,
        id: NodeId,
        previous: &Decoration,
        next: &Decoration,
        timing: Timing,
    ) {
        let transition = self.transitions.entry(id).or_default();
        if previous.background != next.background {
            retarget(
                &mut transition.background,
                Premultiplied::of(previous.background),
                Premultiplied::of(next.background),
                timing,
            );
        }
        if previous.border_color != next.border_color {
            retarget(
                &mut transition.border_color,
                Premultiplied::of(previous.border_color),
                Premultiplied::of(next.border_color),
                timing,
            );
        }
        if previous.opacity.to_bits() != next.opacity.to_bits() {
            retarget(
                &mut transition.opacity,
                previous.opacity,
                next.opacity,
                timing,
            );
        }
        if transition.is_empty() {
            self.transitions.remove(&id);
        }
    }

    /// Where `id`'s margin moves after a restyle to `margin` at `scale`, or `None` when no
    /// edge changes kind and no point edge changes in device pixels. The before value is
    /// the target of motion already in flight, else what `laid_out` reads back from the
    /// layout (Taffy still holds the before-change margin, even when this commit first
    /// adds transition timing).
    pub(super) fn margin_motion(
        &self,
        id: NodeId,
        margin: Option<dekto_core::Edges<dekto_core::MarginEdge>>,
        scale: f32,
        laid_out: impl FnOnce() -> [Option<f32>; 4],
    ) -> Option<MarginMotion> {
        let previous = self.margin_target(id).unwrap_or_else(laid_out);
        let target = margin.map_or([Some(0.0); 4], |edges| {
            <[dekto_core::MarginEdge; 4]>::from(edges).map(|edge| match edge {
                dekto_core::MarginEdge::Points(points) => Some(crate::style::number(points.get())),
                dekto_core::MarginEdge::Auto => None,
            })
        });
        // Taffy stores rounded device pixels; compare in that same space to avoid
        // treating an unchanged fractional margin as a new target on a paint restyle.
        let device = |edges: [Option<f32>; 4]| {
            edges.map(|edge| edge.map(|edge| super::layout::device(edge, scale).to_bits()))
        };
        (device(previous) != device(target)).then_some(MarginMotion { previous, target })
    }

    /// The target of layout motion already in flight, so unrelated restyles do not
    /// restart it merely because the current layout still shows an intermediate value.
    fn margin_target(&self, id: NodeId) -> Option<[Option<f32>; 4]> {
        test_count!(self.margin_queries);
        if self.transitions.is_empty() {
            return None;
        }
        let transition = self.transitions.get(&id)?;
        transition.margin.as_ref().map(|_| transition.margin_target)
    }

    /// Number of margin queries, including queries while the map is empty.
    #[cfg(test)]
    pub(crate) fn margin_queries(&self) -> usize {
        self.margin_queries.get()
    }

    /// Retargets the margin per edge: an edge that is points both before and after moves
    /// from the value last laid out and drawn; every other edge changes at once, as CSS
    /// never interpolates auto. Nothing is kept when no edge moves.
    pub(super) fn start_margin(&mut self, id: NodeId, motion: MarginMotion, timing: Timing) {
        let MarginMotion { previous, target } = motion;
        let transition = self.transitions.entry(id).or_default();
        let shown = transition
            .margin
            .as_ref()
            .map_or(previous.map(|edge| edge.unwrap_or(0.0)), |tween| {
                tween.shown
            });
        let to = target.map(|edge| edge.unwrap_or(0.0));
        let mut from = to;
        for (start, (shown_edge, (before, after))) in from
            .iter_mut()
            .zip(shown.into_iter().zip(previous.into_iter().zip(target)))
        {
            if before.is_some() && after.is_some() {
                *start = shown_edge;
            }
        }
        transition.margin_target = target;
        transition.margin =
            (from.map(f32::to_bits) != to.map(f32::to_bits)).then(|| Tween::new(from, timing));
    }

    /// Samples only margins in flight before style conversion, including the final
    /// target frame. The caller restyles exactly these nodes, never their siblings.
    pub(super) fn sample_margins(&mut self) -> Vec<NodeId> {
        let Some(now) = self.frame_time else {
            return Vec::new();
        };
        let mut changed = Vec::new();
        for (&id, transition) in &mut self.transitions {
            if transition.margin.is_some() {
                step(
                    &mut transition.margin,
                    transition.margin_target.map(|edge| edge.unwrap_or(0.0)),
                    now,
                    self.reduce_motion,
                );
                changed.push(id);
            }
        }
        changed
    }

    /// Snaps only layout motion when a running node enters measured-row ancestry.
    pub(super) fn cancel_margin(&mut self, id: NodeId) {
        if let Some(transition) = self.transitions.get_mut(&id) {
            transition.margin = None;
        }
    }

    /// The sampled point edges, if layout must override the effective target.
    pub(super) fn margin(&self, id: NodeId) -> Option<[f32; 4]> {
        test_count!(self.margin_queries);
        if self.transitions.is_empty() {
            return None;
        }
        self.transitions
            .get(&id)?
            .margin
            .as_ref()
            .map(|tween| tween.shown)
    }

    /// Snaps `id` to its decoration: drops every transition it has.
    pub(super) fn cancel(&mut self, id: NodeId) -> bool {
        // Restyles of every node pass through here; skip hashing while nothing runs.
        if !self.transitions.is_empty() {
            return self
                .transitions
                .remove(&id)
                .is_some_and(|transition| transition.margin.is_some());
        }
        false
    }

    /// Drops the paint motion of `id` whose target a change of appearance (HUE-1) or of the
    /// window's key status (hue-10) moved from `previous` to `next`: the change snaps, and
    /// the node draws the new look from the next frame on. A field the change left alone
    /// and a margin keep running.
    pub(super) fn snap_changed(&mut self, id: NodeId, previous: &Decoration, next: &Decoration) {
        let Some(transition) = self.transitions.get_mut(&id) else {
            return;
        };
        if previous.background != next.background {
            transition.background = None;
        }
        if previous.border_color != next.border_color {
            transition.border_color = None;
        }
        if previous.opacity.to_bits() != next.opacity.to_bits() {
            transition.opacity = None;
        }
        if transition.is_empty() {
            self.transitions.remove(&id);
        }
    }

    /// The decoration to draw `id` with in this recording: `target` with each field in
    /// flight at its eased value. Marks it drawn and, while any field is in flight,
    /// the frame as needing a successor; a node whose fields all ended is forgotten.
    /// Costs one emptiness test per painted node while nothing transitions.
    // The test inlines into the paint loop in whatever codegen unit it lands in; the
    // rest stays out of line so it cannot change how that loop compiles.
    #[inline]
    pub(super) fn displayed(&mut self, id: NodeId, target: &Decoration) -> Decoration {
        if self.transitions.is_empty() {
            return *target;
        }
        self.transitioning(id, target)
    }

    /// `displayed` while some node transitions.
    #[cold]
    #[inline(never)]
    fn transitioning(&mut self, id: NodeId, target: &Decoration) -> Decoration {
        let Some(transition) = self.transitions.get_mut(&id) else {
            return *target;
        };
        let Some(now) = self.frame_time else {
            unreachable!("paint initializes the clock before recording transitions");
        };
        transition.drawn = self.recording;
        let snap = self.reduce_motion;
        let mut shown = *target;
        if let Some(value) = step(
            &mut transition.background,
            Premultiplied::of(target.background),
            now,
            snap,
        ) {
            shown.background = value.color();
        }
        if let Some(value) = step(
            &mut transition.border_color,
            Premultiplied::of(target.border_color),
            now,
            snap,
        ) {
            shown.border_color = value.color();
        }
        if let Some(value) = step(&mut transition.opacity, target.opacity, now, snap) {
            shown.opacity = value;
        }
        if transition.is_empty() {
            self.transitions.remove(&id);
        } else {
            self.painted = true;
        }
        if let Some((dimmed, factor)) = self.dimmed
            && dimmed == id
        {
            shown.opacity *= factor;
        }
        shown
    }

    /// Scales `id`'s displayed opacity by `factor` until `undim`, when it transitions,
    /// and returns whether it does. Its tween keeps stepping towards the undimmed
    /// target and keeps its undimmed shown value, so the dim multiplies onto the
    /// animated opacity rather than retargeting the tween. A node without a transition
    /// is dimmed by its caller scaling its target instead, which costs `displayed`
    /// nothing; this check runs only in the transitioning path, per transitioning node.
    pub(super) fn dim_transitioning(&mut self, id: NodeId, factor: f32) -> bool {
        if !self.transitions.contains_key(&id) {
            return false;
        }
        self.dimmed = Some((id, factor));
        true
    }

    /// Ends `dim_transitioning`'s dim.
    pub(super) fn undim(&mut self) {
        self.dimmed = None;
    }

    pub(super) fn set_color(&mut self, id: NodeId, color: ColorValue, system: &SystemColors) {
        // Restyles of every node pass through here; skip hashing while nothing runs.
        if self.running.is_empty() {
            return;
        }
        if let Some(Running::Loop { color: current }) = self.running.get_mut(&id) {
            *current = crate::style::resolve(color, system);
        }
    }

    /// Called immediately before layout, once even if rehover lays out a second time.
    pub(super) fn begin_frame(&mut self, cx: &App) {
        if self.running.is_empty()
            && self.transitions.is_empty()
            && self.indicators.is_empty()
            && self.motions.is_idle()
            && !self.modals.values().any(|motion| motion.tween.is_some())
        {
            self.frame_time = None;
            return;
        }
        let now = cx.background_executor().now();
        self.epoch.get_or_insert(now);
        self.frame_time = Some(now);
        self.reduce_motion = cx.reduce_motion();
    }

    /// Reads the clock for a frame whose prepaint found nothing animating, when its
    /// layout or rehover has started something since; a no-op otherwise.
    pub(super) fn ensure_clock(&mut self, cx: &App) {
        if self.frame_time.is_none() {
            self.begin_frame(cx);
        }
    }

    /// This frame's clock; `None` when nothing needed one as the frame began.
    pub(super) fn frame_time(&self) -> Option<Instant> {
        self.frame_time
    }

    /// Reduce Motion as this frame's clock was read.
    pub(super) fn reduces_motion(&self) -> bool {
        self.reduce_motion
    }

    /// Starts one recording of the frame; only the final one decides demand.
    pub(super) fn begin_recording(&mut self) {
        self.painted = false;
        self.sheet_fades = false;
        self.recording += 1;
        self.recorded = true;
    }

    /// Ends the painted frame: drops each transition its final recording did not draw.
    pub(super) fn end_frame(&mut self) -> Vec<NodeId> {
        let mut restore = Vec::new();
        self.recorded = false;
        self.indicators.end_frame(self.recording);
        if !self.transitions.is_empty() {
            let latest = self.recording;
            self.transitions.retain(|&id, transition| {
                let drawn = transition.drawn == latest;
                if !drawn && transition.margin.is_some() {
                    restore.push(id);
                }
                drawn
            });
        }
        self.dropped_margin = !restore.is_empty();
        restore
    }

    /// Whether the frame that just ended dropped a margin's motion, so that the next one
    /// lays out its target.
    pub(super) fn dropped_margin(&self) -> bool {
        self.dropped_margin
    }

    /// Whether the geometry of the frame that just ended is one on the way to another: a
    /// margin moves, or its motion was dropped.
    pub(super) fn moves_layout(&self) -> bool {
        self.dropped_margin
            || self
                .transitions
                .values()
                .any(|transition| transition.margin.is_some())
    }

    pub(super) fn request_frame(&self, window: &Window, cx: &App) {
        // The surface asks for the next frame of a sheet's fade, whose wash the title bar
        // shares (`TitlebarWash::next_frame`).
        if (self.painted || self.motions.is_travelling())
            && !self.sheet_fades
            && !cx.reduce_motion()
        {
            window.request_animation_frame();
        }
    }

    /// Whether the frame that just ended drew a sheet on its way in or out, whose next
    /// frame is due.
    pub(super) fn sheet_fades(&self, cx: &App) -> bool {
        self.sheet_fades && !cx.reduce_motion()
    }

    /// How far sheet layer `id` was shown when it was last drawn or snapped, from 0 to 1.
    pub(super) fn sheet_shown(&self, id: NodeId) -> f32 {
        self.modals.get(&id).map_or(0.0, |motion| motion.shown)
    }

    // Reached from the paint loop only while a native loop runs. Never inlined: left to
    // LLVM, whether it inlined depended on the codegen unit rustc put this module in,
    // and the loop's per-node speed moved with it. Not `#[cold]`, which made the loop
    // slower (see `paint::record_node`).
    #[inline(never)]
    pub(super) fn path(
        &mut self,
        id: NodeId,
        content: Bounds<Pixels>,
        opacity: f32,
    ) -> Option<(Path<Pixels>, Hsla)> {
        let Running::Loop { color } = self.running.get(&id)?;
        let diameter = f32::from(content.size.width.min(content.size.height));
        let stroke = (diameter / 10.0).max(2.0);
        let radius = (diameter - stroke) / 2.0;
        if radius <= 0.0 || opacity <= 0.0 || color.is_transparent() {
            return None;
        }
        let angle = if self.reduce_motion {
            0.0
        } else {
            let (Some(now), Some(epoch)) = (self.frame_time, self.epoch) else {
                unreachable!("prepaint initializes the clock before recording active loops");
            };
            let phase = crate::style::number(now.duration_since(epoch).as_secs_f64().fract());
            phase * std::f32::consts::TAU
        };
        let center = content.center();
        let at = |angle: f32| center + point(px(radius * angle.cos()), px(radius * angle.sin()));
        let mut builder = PathBuilder::stroke(px(stroke));
        builder.move_to(at(angle));
        builder.arc_to(
            point(px(radius), px(radius)),
            px(0.0),
            true,
            true,
            at(angle + 1.5 * std::f32::consts::PI),
        );
        // All geometry is finite and bounded by the validated layout. A tessellation
        // failure draws nothing and must not keep a window spinning without a path.
        let path = match builder.build() {
            Ok(path) => path,
            Err(error) => {
                eprintln!("ActivityIndicator path tessellation failed: {error}");
                return None;
            }
        };
        self.painted = true;
        Some((path, color.opacity(opacity)))
    }
}

/// Paint-only transform; occlusion covers the stationary window even while sliding.
pub(super) struct ModalSample {
    pub(super) opacity: f32,
    pub(super) offset: f32,
    /// Backdrop alpha multiplier of a sheet, which its cold placement path paints.
    pub(super) backdrop: f32,
    /// Whether the per-node loop records a full-window occluder at the layer. A sheet
    /// records its own from its placement path instead (`HitIndex::sheet_backdrop`),
    /// because outside its panel hover resolves to nothing rather than to the panel.
    pub(super) occludes: bool,
}

impl ModalSample {
    /// No modal motion: what every node that is not a layer paints with.
    pub(super) const NONE: Self = Self {
        opacity: 1.0,
        offset: 0.0,
        backdrop: 0.0,
        occludes: false,
    };
}

/// Only layer sampling dispatches sheet-specific motion.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionKind {
    Modal(LayerAnimation),
    Sheet,
}

/// Visual lifetime is separate from committed focus and accessibility visibility.
struct ModalMotion {
    kind: MotionKind,
    open: bool,
    generation: u64,
    deadline: Option<(Instant, u64)>,
    tween: Option<Tween<f32>>,
    shown: f32,
}

impl Animations {
    /// Exit starts at apply; enter waits until recording first reaches the layer.
    pub(super) fn prepare_modal_commit(&mut self, cx: &App) {
        self.commit_time = (!self.modals.is_empty()).then(|| cx.background_executor().now());
        self.reduce_motion = cx.reduce_motion();
    }

    /// Retargets a net open change and reports only an immediately completed exit.
    pub(super) fn refresh_modal(&mut self, id: NodeId, modal: ModalLayer) -> bool {
        self.refresh_motion(id, MotionKind::Modal(modal.animation), modal.open)
    }

    /// Sheets share the modal lifecycle, with fixed fade timing.
    pub(super) fn refresh_sheet(&mut self, id: NodeId, open: bool) -> bool {
        self.refresh_motion(id, MotionKind::Sheet, open)
    }

    fn refresh_motion(&mut self, id: NodeId, kind: MotionKind, open: bool) -> bool {
        let motion = self.modals.entry(id).or_insert(ModalMotion {
            kind,
            open: false,
            generation: 0,
            deadline: None,
            tween: None,
            shown: 0.0,
        });
        let changed = motion.open != open;
        motion.kind = kind;
        if !changed {
            return false;
        }
        motion.open = open;
        motion.generation = motion.generation.wrapping_add(1);
        motion.deadline = None;
        let duration = match (kind, open) {
            (MotionKind::Modal(LayerAnimation::None), _) => 0,
            (MotionKind::Modal(LayerAnimation::Fade), _) | (MotionKind::Sheet, false) => 200,
            (MotionKind::Modal(LayerAnimation::Slide), true) => 300,
            (MotionKind::Modal(LayerAnimation::Slide), false) | (MotionKind::Sheet, true) => 250,
        };
        if self.reduce_motion || duration == 0 {
            motion.shown = if open { 1.0 } else { 0.0 };
            motion.tween = None;
            return !open;
        }
        let timing = Timing {
            duration: Duration::from_millis(duration),
            easing: if open {
                TransitionEasing::EaseOut
            } else {
                TransitionEasing::EaseIn
            },
        };
        let mut tween = Tween::new(motion.shown, timing);
        if !open {
            let now = self
                .commit_time
                .unwrap_or_else(|| unreachable!("surface sets the exit clock before apply"));
            tween.start = Some(now);
            motion.deadline = Some((now + timing.duration, motion.generation));
        }
        motion.tween = Some(tween);
        false
    }

    /// Detached layers have no visual lifetime or pending dismissal.
    pub(super) fn retain_modals(&mut self, layers: &NodeMap<bool>) {
        self.modals.retain(|id, _| layers.contains_key(id));
    }

    /// Whether a committed closed layer must remain in the paint tree.
    pub(super) fn closing(&self, id: NodeId) -> bool {
        self.modals
            .get(&id)
            .is_some_and(|motion| !motion.open && motion.deadline.is_some())
    }

    /// The one deadline the surface timer must currently await.
    pub(super) fn modal_deadline(&self) -> Option<Instant> {
        self.modals
            .values()
            .filter_map(|motion| motion.deadline.map(|(deadline, _)| deadline))
            .min()
    }

    /// Completes current generations independently of recording or window visibility.
    pub(super) fn expire_modals(&mut self, now: Instant, snap: bool) -> Vec<NodeId> {
        let mut dismissed = Vec::new();
        for (&id, motion) in &mut self.modals {
            if motion.deadline.is_some_and(|(deadline, generation)| {
                generation == motion.generation && (snap || deadline <= now)
            }) {
                motion.deadline = None;
                motion.tween = None;
                motion.shown = 0.0;
                dismissed.push(id);
            }
        }
        dismissed.sort_unstable();
        dismissed
    }

    /// Returns opacity and downward translation fraction, or no visible lifetime.
    /// Layers are root children only, so a node whose parent is not `root` skips the
    /// motion lookup.
    // Called once per painted node: inlined for the reason on `displayed`.
    #[inline]
    pub(super) fn modal_sample(
        &mut self,
        state: &super::nodes::NodeState,
        root: super::nodes::Slot,
    ) -> Option<ModalSample> {
        if state.parent != Some(root) || self.modals.is_empty() {
            return Some(ModalSample::NONE);
        }
        self.layer_sample(state.id)
    }

    /// `modal_sample` for a root child while some layer has motion state.
    #[cold]
    #[inline(never)]
    fn layer_sample(&mut self, id: NodeId) -> Option<ModalSample> {
        let Some(motion) = self.modals.get_mut(&id) else {
            return Some(ModalSample::NONE);
        };
        if !motion.open && motion.deadline.is_none() {
            return None;
        }
        if motion.tween.is_some() {
            let now = self
                .frame_time
                .unwrap_or_else(|| unreachable!("modal recordings share the animation clock"));
            if motion.deadline.is_some_and(|(deadline, _)| deadline <= now) {
                return None;
            }
            let target = if motion.open { 1.0 } else { 0.0 };
            motion.shown =
                step(&mut motion.tween, target, now, self.reduce_motion).unwrap_or(target);
        }
        self.painted |= motion.tween.is_some();
        self.sheet_fades |= motion.tween.is_some() && motion.kind == MotionKind::Sheet;
        Some(ModalSample {
            opacity: if matches!(
                motion.kind,
                MotionKind::Modal(LayerAnimation::Fade) | MotionKind::Sheet
            ) {
                motion.shown
            } else {
                1.0
            },
            offset: if motion.kind == MotionKind::Modal(LayerAnimation::Slide) {
                1.0 - motion.shown
            } else {
                0.0
            },
            backdrop: if motion.kind == MotionKind::Sheet {
                motion.shown
            } else {
                0.0
            },
            occludes: motion.kind != MotionKind::Sheet,
        })
    }

    /// The backdrop multiplier of sheet layer `id` in this recording, or `None` when
    /// the layer is not drawn. Samples the same clock as the layer's own visit, so the
    /// two agree within one recording.
    pub(super) fn sheet_backdrop(&mut self, id: NodeId) -> Option<f32> {
        self.layer_sample(id).map(|sample| sample.backdrop)
    }

    /// A show event requires both a completed enter and a drawn frame.
    pub(super) fn modal_entered(&self, id: NodeId) -> bool {
        self.modals
            .get(&id)
            .is_some_and(|motion| motion.open && motion.tween.is_none())
    }
}

#[cfg(test)]
mod sheet_tests {
    use super::*;

    #[test]
    fn sheet_sample_fades_and_dims_without_translation_or_layer_occluder()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut animation = Animations::default();
        let node = NodeId::new(65536)?;
        let start = Instant::now();
        animation.refresh_sheet(node, true);
        for (elapsed, shown) in [(0, 0.0), (125, gpui::ease_out_quint()(0.5)), (250, 1.0)] {
            animation.frame_time = Some(start + Duration::from_millis(elapsed));
            let sample = animation.layer_sample(node).ok_or("sheet sample missing")?;
            assert!((sample.opacity - shown).abs() < 0.0001);
            assert!((sample.backdrop - shown).abs() < 0.0001);
            assert_eq!(sample.offset.to_bits(), 0.0_f32.to_bits());
            assert!(!sample.occludes);
            assert_eq!(animation.modal_entered(node), elapsed == 250);
        }
        animation.commit_time = Some(start + Duration::from_millis(250));
        animation.refresh_sheet(node, false);
        for (elapsed, shown) in [(250, 1.0), (350, 0.75)] {
            animation.frame_time = Some(start + Duration::from_millis(elapsed));
            let sample = animation.layer_sample(node).ok_or("sheet sample missing")?;
            assert!((sample.opacity - shown).abs() < 0.0001);
            assert!((sample.backdrop - shown).abs() < 0.0001);
        }
        let deadline = start + Duration::from_millis(450);
        assert_eq!(animation.modal_deadline(), Some(deadline));
        assert_eq!(animation.expire_modals(deadline, false), vec![node]);
        assert!(animation.layer_sample(node).is_none());
        assert!(animation.expire_modals(deadline, false).is_empty());
        Ok(())
    }
}
