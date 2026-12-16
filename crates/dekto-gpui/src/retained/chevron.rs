//! `AppKit`'s chevrons as cached triangle templates: the `chevron` View declaration's
//! mark (protocol v50), and the numeric Stepper's and date field's arrows. Paint only
//! translates or scales a template, so no frame tessellates anything.
//!
//! The mark's geometry is fitted to `NSComboBox` and `NSPopUpButton` rendered offscreen
//! at 2x (CHEV-1 probe): each chevron's ink box is 7.5 x 4.5 pt, its arms leave the apex
//! at 45 degrees, the stroke is 1.5 pt across with round caps and a round join, and the
//! pop-up pair's chevrons sit 6 pt apart, centre to centre. `NSToolbar`'s overflow (»)
//! button draws two right chevrons with the same 45 degree arms in about 15.5 x 14 pt of
//! ink (desk-15, on screen at 2x), which the `DoubleRight` mark keeps with the same stroke.
//!
//! The `Search` mark is `NSSearchField`'s magnifier, fitted to the field drawn off screen at
//! 8x (hue-11c): a ring and a handle instead of chevrons, in the same kind of template.
use crate::system_colors::SystemColors;
use dekto_core::ChevronDirection;
use gpui::{Bounds, ContentMask, Path, PathVertex, Pixels, Point, Size, point, px, size};
use std::cmp;
use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::LazyLock;

/// A 45 degree chevron with round caps, as `AppKit` strokes its combo-box, pop-up and
/// date-picker chevrons with a round join and `NSStepper` its arrows with a mitre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stroke {
    /// Horizontal reach, and equal drop, of each arm's centre line from the apex.
    pub(super) reach: f32,
    /// Half the stroke width, measured across an arm, and the radius of caps and join.
    pub(super) radius: f32,
}

impl Stroke {
    /// The ink box of a round join: both arms' reach plus their caps across, the drop
    /// plus the cap above and the join below down.
    pub(super) const fn size(self) -> Size<f32> {
        Size {
            width: 2.0 * (self.reach + self.radius),
            height: self.reach + 2.0 * self.radius,
        }
    }
}

/// How a chevron's two arms meet, which also sets the frame its vertices come in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Join {
    /// A round join. Vertices lie in the ink box (`Stroke::size`), its top-left at the
    /// origin.
    Round,
    /// A mitre on the axis. Vertices are relative to the point `apex` points behind the
    /// centre line's apex, and each arm's centre line drops `drop` over the stroke's
    /// reach.
    Mitre { apex: f32, drop: f32 },
}

/// `NSComboBox`'s and `NSPopUpButton`'s chevron: a 1.5 pt stroke in a 7.5 x 4.5 pt box.
const MARK: Stroke = Stroke {
    reach: 3.0,
    radius: 0.75,
};

/// Distance between the two chevrons' centres in the `UpDown` mark.
const PAIR_PITCH: f32 = 6.0;

/// One chevron of `NSToolbar`'s overflow mark: the combo-box stroke (1.5 pt, round caps
/// and join, 45 degree arms) reaching far enough that a chevron turned to point right is
/// 14 pt tall, the height desk-15 measured. Each is then 7.75 pt across.
const OVERFLOW_MARK: Stroke = Stroke {
    reach: 6.25,
    radius: 0.75,
};

/// Distance between the overflow mark's two chevrons, left edge to left edge: one
/// chevron's width, so the pair spans desk-15's 15.5 pt (it read about 7 pt at 2x, with
/// a slightly heavier stroke).
const OVERFLOW_PITCH: f32 = OVERFLOW_MARK.size().height;

/// The `Search` mark's square ink box (hue-11c): `AppKit`'s magnifier inks 12.5 x 12.5 pt
/// from (7.5, 6.0) in a 24 pt `NSSearchField`'s frame.
const MAGNIFIER: f32 = 12.5;

/// The lens's outer radius. Its circle touches the ink box's top and left edges.
const LENS_RADIUS: f32 = 5.0;

/// The lens's stroke, inside `LENS_RADIUS`. The probe's fit is 1.1 pt.
const LENS_STROKE: f32 = 1.1;

/// Half the handle's stroke, and its round end's radius.
const HANDLE_RADIUS: f32 = 0.7;

/// Corners of the lens's polygon: a multiple of 8, so that some lie on the ink box's edges
/// and one on the handle's axis. A chord strays 0.02 pt from the circle.
const LENS_CORNERS: u8 = 32;

/// One mark chevron's ink box (7.5 x 4.5 pt).
const SINGLE: Size<f32> = MARK.size();

/// Offset of a numeric Stepper chevron's centre-line apex from its half's centre,
/// towards where it points. This and the three constants below are fitted to the 2x
/// ST-7 focus captures, where the arms leave the apex at 45 degrees and end in round
/// caps.
pub(super) const CHEVRON_APEX: f32 = 2.25;

/// Horizontal reach of each arm's centre line from the apex.
pub(super) const CHEVRON_REACH: f32 = 5.0;

/// Vertical drop of each arm's centre line from the apex.
pub(super) const CHEVRON_DROP: f32 = 5.0;

/// Half the stroke width, measured perpendicular to an arm, and the end caps' radius.
pub(super) const CHEVRON_RADIUS: f32 = 0.8;

/// A date field's chevron (DP-FIX-7). `NSDatePicker` strokes its arrows' chevrons as
/// `NSComboBox` does, at 45 degrees with round caps and a round join, in the same
/// 7.5 x 4.5 pt box but thinner: its offscreen 2x probe inks 13.05 pt² a chevron at both
/// sizes, where the Stepper shape scaled to 7.5 pt inked 10.2. Holding the 7.5 pt width,
/// this half stroke read 12.75 pt² through GPUI's 4x MSAA with the box centred on the
/// snapped centre (12.67 pt² of exact area; the DP-FIX-7 plateau was swept at that
/// anchor). Placed as `DATE_BOX` lays it, it reads 12.81 at 2x and 13.25 to 13.5 at 1x
/// (CHEV-ALIGN), within 5% of `AppKit`'s 13.05 and 13.03.
pub(super) const DATE_STROKE: Stroke = Stroke {
    reach: 3.09,
    radius: 0.66,
};

/// `NSDatePicker`'s chevron box, 7.5 x 4.5 pt, laid `DATE_BOX_SHIFT` up and to the left
/// of its half's centre (CHEV-ALIGN). The chevron's apex touches the box edge it points
/// at, its 4.41 pt stroke leaving the 0.09 pt spare on its open side.
const DATE_BOX: Size<f32> = Size {
    width: 7.5,
    height: 4.5,
};

/// How far `DATE_BOX` sits up and to the left of its half's centre. `AppKit`'s boxes do so
/// at both control sizes and at 1x and 2x (offscreen probe): at 2x, where
/// `stepper::Chrome::new` snaps the centres to device pixels, the 15 x 9 px box then lies
/// on whole pixels; at 1x it starts on the pixel left of centre and half a pixel above
/// it, which matches `AppKit`'s 1x coverage about ten times better than either whole
/// pixel. The same box position in both halves keeps the pair as far apart as their
/// centres, 20 px at 2x.
const DATE_BOX_SHIFT: f32 = 0.25;

/// `cos` and `sin` of 22.5 degrees: the round join's middle vertex halves the 45 degree
/// turn between an arm's outer normal and straight down.
const COS_EIGHTH_PI: f32 = 0.923_879_5;

/// See `COS_EIGHTH_PI`.
const SIN_EIGHTH_PI: f32 = 0.382_683_43;

/// A round cap's vertices as weights of the arm's normal and its direction away from
/// the apex: a semicircle from the normal's side round the end to the other side, in
/// four triangles. A mitre's arm walks it forwards from its outer edge, a round join's
/// backwards from its inner edge. With 45 degree arms the middle three land on the
/// cap's extreme points, so a template's bounds are the true shape's.
pub(super) const CAP: [(f32, f32); 5] = [
    (1.0, 0.0),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.0, 1.0),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-1.0, 0.0),
];

/// The ink box of `direction`'s mark in points: a declared `chevron` View's intrinsic
/// size on each axis its style leaves auto.
pub(super) fn intrinsic(direction: ChevronDirection) -> gpui::Size<Pixels> {
    let ink = template(direction).size();
    size(px(ink.width), px(ink.height))
}

/// The ink a declared mark draws in the window whose colours `system` holds:
/// `inactive_color` while that window is not key, when declared (v59), else `color`.
/// Activation notifies the surface, so the next frame repaints the mark with no commit and
/// no JS, as it does the Stepper's arrows.
pub(super) fn ink(
    chevron: dekto_core::Chevron,
    inactive: bool,
    system: &SystemColors,
) -> gpui::Hsla {
    crate::style::resolve(
        chevron
            .inactive_color
            .filter(|_| inactive)
            .unwrap_or(chevron.color),
        system,
    )
}

/// `direction`'s mark centred in `content`, its box origin snapped to the device pixel
/// grid so that at 2x the 15 x 9 px chevron box lies on whole pixels, as `AppKit`'s
/// does. The path's bounds are exactly the ink box.
pub(super) fn path(
    direction: ChevronDirection,
    content: Bounds<Pixels>,
    scale: f32,
) -> Path<Pixels> {
    let template = template(direction);
    let ink = template.size();
    let snap = |value: f32| (value * scale).round() / scale;
    let centre = content.center();
    let origin = point(
        px(snap(f32::from(centre.x) - ink.width / 2.0)),
        px(snap(f32::from(centre.y) - ink.height / 2.0)),
    );
    template.translated(origin)
}

fn template(direction: ChevronDirection) -> &'static Template {
    match direction {
        ChevronDirection::Down => &TEMPLATES.down,
        ChevronDirection::UpDown => &TEMPLATES.up_down,
        ChevronDirection::DoubleRight => &TEMPLATES.double_right,
        ChevronDirection::Search => &TEMPLATES.search,
    }
}

/// Every chevron template, built on first use. Each keeps its triangles in tessellation
/// order. Snapping happens to the anchors, so the same templates serve every device
/// scale.
pub(super) static TEMPLATES: LazyLock<Templates> = LazyLock::new(|| {
    let down = chevron(MARK, 1.0, Join::Round);
    let up = chevron(MARK, -1.0, Join::Round);
    let overflow = chevron(OVERFLOW_MARK, 1.0, Join::Round);
    let overflow_single = OVERFLOW_MARK.size();
    Templates {
        down: Template::boxed(down.iter().copied(), SINGLE),
        // The up chevron's box above the down chevron's, `PAIR_PITCH` apart.
        up_down: Template::boxed(
            up.iter()
                .copied()
                .chain(down.iter().map(|vertex| *vertex + point(0.0, PAIR_PITCH))),
            Size {
                width: SINGLE.width,
                height: SINGLE.height + PAIR_PITCH,
            },
        ),
        // The overflow chevron turned to point right (x and y swapped), twice,
        // `OVERFLOW_PITCH` apart: a 15.5 x 14 pt box.
        double_right: Template::boxed(
            overflow
                .iter()
                .map(|vertex| point(vertex.y, vertex.x))
                .chain(
                    overflow
                        .iter()
                        .map(|vertex| point(vertex.y + OVERFLOW_PITCH, vertex.x)),
                ),
            Size {
                width: overflow_single.height + OVERFLOW_PITCH,
                height: overflow_single.width,
            },
        ),
        search: Template::boxed(
            magnifier().into_iter(),
            Size {
                width: MAGNIFIER,
                height: MAGNIFIER,
            },
        ),
        numeric: [-1.0, 1.0].map(numeric),
        date: [-1.0, 1.0].map(date),
    }
});

/// The cached templates: the mark's, anchored at their ink box's top-left, and the
/// Stepper arrows', anchored at their halves' centres.
pub(super) struct Templates {
    /// The `Down` mark.
    down: Template,
    /// The `UpDown` mark: an up chevron above a down one.
    up_down: Template,
    /// The `DoubleRight` mark (v58): `NSToolbar`'s overflow button's two right chevrons.
    double_right: Template,
    /// The `Search` mark (v69): `NSSearchField`'s magnifier.
    search: Template,
    /// The numeric Stepper's Up and Down chevrons.
    pub(super) numeric: [Template; 2],
    /// A date field's Up and Down chevrons, drawn `DATE_STROKE.size().width` across.
    pub(super) date: [Template; 2],
}

/// The numeric Stepper's chevron pointing up (`pointing` -1) or down (1): arms that meet
/// in a mitre, with round caps.
fn numeric(pointing: f32) -> Template {
    let stroke = Stroke {
        reach: CHEVRON_REACH,
        radius: CHEVRON_RADIUS,
    };
    let join = Join::Mitre {
        apex: CHEVRON_APEX,
        drop: CHEVRON_DROP,
    };
    Template::fitted(chevron(stroke, pointing, join))
}

/// The date chevron in `DATE_BOX`, its apex on the box edge it points at.
fn date(pointing: f32) -> Template {
    let size = DATE_STROKE.size();
    debug_assert!((size.width - DATE_BOX.width).abs() < 1e-5);
    let left = -DATE_BOX.width / 2.0 - DATE_BOX_SHIFT;
    let box_top = -DATE_BOX.height / 2.0 - DATE_BOX_SHIFT;
    let top = if pointing < 0.0 {
        box_top
    } else {
        box_top + DATE_BOX.height - size.height
    };
    Template::fitted(
        chevron(DATE_STROKE, pointing, Join::Round)
            .into_iter()
            .map(|vertex| point(left + vertex.x, top + vertex.y))
            .collect(),
    )
}

/// Triangles in points, as offsets from an anchor, and the box they ink.
pub(super) struct Template {
    /// Each three consecutive vertices are one triangle.
    pub(super) vertices: Vec<Point<f32>>,
    /// The ink box's top-left corner, as an offset from the anchor.
    minimum: Point<f32>,
    /// The ink box's bottom-right corner, as an offset from the anchor.
    maximum: Point<f32>,
}

impl Template {
    /// `vertices` anchored at the top-left of an ink box `size` across.
    fn boxed(vertices: impl Iterator<Item = Point<f32>>, size: Size<f32>) -> Self {
        let vertices = vertices.collect::<Vec<_>>();
        debug_assert!(vertices.len().is_multiple_of(3));
        Self {
            vertices,
            minimum: point(0.0, 0.0),
            maximum: point(size.width, size.height),
        }
    }

    /// `vertices` whose ink box is their bounds.
    fn fitted(vertices: Vec<Point<f32>>) -> Self {
        debug_assert!(!vertices.is_empty() && vertices.len().is_multiple_of(3));
        let mut minimum = point(f32::MAX, f32::MAX);
        let mut maximum = point(f32::MIN, f32::MIN);
        for vertex in &vertices {
            minimum.x = cmp::min_by(minimum.x, vertex.x, f32::total_cmp);
            minimum.y = cmp::min_by(minimum.y, vertex.y, f32::total_cmp);
            maximum.x = cmp::max_by(maximum.x, vertex.x, f32::total_cmp);
            maximum.y = cmp::max_by(maximum.y, vertex.y, f32::total_cmp);
        }
        Self {
            vertices,
            minimum,
            maximum,
        }
    }

    /// The ink box's size; exact for a boxed template.
    fn size(&self) -> Size<f32> {
        Size {
            width: self.maximum.x - self.minimum.x,
            height: self.maximum.y - self.minimum.y,
        }
    }

    /// A boxed template unscaled, its anchor (the ink box's top-left) at `origin`. The
    /// path's bounds are exactly the ink box.
    fn translated(&self, origin: Point<Pixels>) -> Path<Pixels> {
        debug_assert!(self.minimum == point(0.0, 0.0), "a boxed template");
        let ink = self.size();
        let mut path = Path::new(origin);
        path.vertices = self
            .vertices
            .iter()
            .map(|offset| PathVertex {
                xy_position: origin + point(px(offset.x), px(offset.y)),
                st_position: point(0.0, 1.0),
                content_mask: ContentMask::default(),
            })
            .collect();
        path.bounds = Bounds::new(origin, size(px(ink.width), px(ink.height)));
        path
    }

    /// The template at `centre`, `scale` times its size (1 keeps every vertex exact),
    /// with room for `count` templates.
    pub(super) fn path(&self, centre: Point<Pixels>, count: usize, scale: f32) -> Path<Pixels> {
        let mut path = Path::new(centre);
        path.vertices = Vec::with_capacity(self.vertices.len() * count);
        path.bounds = self.bounds(centre, scale);
        self.append_vertices(&mut path, centre, scale);
        path
    }

    /// The ink box at `centre`, `scale` times its size.
    pub(super) fn bounds(&self, centre: Point<Pixels>, scale: f32) -> Bounds<Pixels> {
        let minimum = centre + scaled(self.minimum, scale);
        let maximum = centre + scaled(self.maximum, scale);
        Bounds::new(minimum, size(maximum.x - minimum.x, maximum.y - minimum.y))
    }

    /// Adds the template at `centre`, `scale` times its size, to `path`.
    pub(super) fn append(&self, path: &mut Path<Pixels>, centre: Point<Pixels>, scale: f32) {
        path.bounds = path.bounds.union(&self.bounds(centre, scale));
        self.append_vertices(path, centre, scale);
    }

    fn append_vertices(&self, path: &mut Path<Pixels>, centre: Point<Pixels>, scale: f32) {
        path.vertices
            .extend(self.vertices.iter().map(|offset| PathVertex {
                xy_position: centre + scaled(*offset, scale),
                st_position: point(0.0, 1.0),
                content_mask: ContentMask::default(),
            }));
    }
}

/// `offset` points, `scale` times, in pixels.
fn scaled(offset: Point<f32>, scale: f32) -> Point<Pixels> {
    point(px(offset.x * scale), px(offset.y * scale))
}

/// One `stroke` chevron's triangles pointing down for `pointing` 1 and up for -1, in the
/// frame `join` sets. No two triangles overlap: overlap would composite a translucent
/// ink twice, as GPUI blends each triangle over the last.
fn chevron(stroke: Stroke, pointing: f32, join: Join) -> Vec<Point<f32>> {
    match join {
        Join::Round => round(stroke, pointing),
        Join::Mitre { apex, drop } => mitre(stroke, apex, drop, pointing),
    }
}

/// `chevron` with a round join, in its own ink box (`Stroke::size`, top-left at the
/// origin). Each half is the arm, its end cap and its half of the round join, tiled
/// without overlap: the arm runs from the point where the two inner edges meet on the
/// axis to the end, and the join fills between that point, the arm's outer corner and
/// the bottom of the join on the axis.
fn round(stroke: Stroke, pointing: f32) -> Vec<Point<f32>> {
    let Stroke { reach, radius } = stroke;
    let size = stroke.size();
    // Box centre, then the centre line's apex and ends, `pointing` mirroring y.
    let centre = point(size.width / 2.0, size.height / 2.0);
    let at = |x: f32, y: f32| point(centre.x + x, centre.y + pointing * y);
    let apex_y = size.height / 2.0 - radius;
    let mut vertices = Vec::with_capacity(54);
    for side in [-1.0, 1.0] {
        // Unit vectors in unmirrored space: along the arm away from the apex, and the
        // arm's outer normal (away from the chevron's inside).
        let along = (side * FRAC_1_SQRT_2, -FRAC_1_SQRT_2);
        let normal = (side * FRAC_1_SQRT_2, FRAC_1_SQRT_2);
        let offset = |base: (f32, f32), (normal_weight, along_weight): (f32, f32)| {
            at(
                base.0 + radius * (normal_weight * normal.0 + along_weight * along.0),
                base.1 + radius * (normal_weight * normal.1 + along_weight * along.1),
            )
        };
        let apex = (0.0, apex_y);
        let end = (side * reach, apex_y - reach);
        // Where both inner edges cross the axis.
        let inner_apex = offset(apex, (-1.0, 1.0));
        let outer_apex = offset(apex, (1.0, 0.0));
        let inner_end = offset(end, (-1.0, 0.0));
        let outer_end = offset(end, (1.0, 0.0));
        vertices.extend([inner_apex, inner_end, outer_end]);
        vertices.extend([inner_apex, outer_end, outer_apex]);
        cap(
            &mut vertices,
            at(end.0, end.1),
            CAP.iter().rev().copied(),
            |weights| offset(end, weights),
        );
        let join = at(
            side * radius * SIN_EIGHTH_PI,
            apex_y + radius * COS_EIGHTH_PI,
        );
        let bottom = at(0.0, apex_y + radius);
        let apex = at(apex.0, apex.1);
        vertices.extend([inner_apex, outer_apex, apex]);
        vertices.extend([apex, outer_apex, join]);
        vertices.extend([apex, join, bottom]);
    }
    vertices
}

/// `chevron` with a mitre, relative to the point `behind` points short of the centre
/// line's apex: two arms of constant width that meet on the axis, each ending in a
/// round cap, in twelve triangles.
fn mitre(stroke: Stroke, behind: f32, drop: f32, pointing: f32) -> Vec<Point<f32>> {
    let Stroke { reach, radius } = stroke;
    let length = reach.hypot(drop);
    let mitre = radius * length / reach;
    let apex = pointing * behind;
    let outer_tip = point(0.0, pointing * (behind + mitre));
    let inner_tip = point(0.0, apex - pointing * mitre);
    let mut vertices = Vec::with_capacity(36);
    for side in [-1.0, 1.0] {
        let end = (side * reach, apex - pointing * drop);
        // Unit direction from the apex to the end, and the normal on the pointing side.
        let along = (end.0 / length, -pointing * drop / length);
        let normal = (side * drop / length, pointing * reach / length);
        let offset = |(normal_weight, along_weight): (f32, f32)| {
            point(
                end.0 + radius * (normal_weight * normal.0 + along_weight * along.0),
                end.1 + radius * (normal_weight * normal.1 + along_weight * along.1),
            )
        };
        let end_outer = offset((1.0, 0.0));
        let end_inner = offset((-1.0, 0.0));
        vertices.extend([
            outer_tip, end_outer, end_inner, outer_tip, end_inner, inner_tip,
        ]);
        cap(
            &mut vertices,
            point(end.0, end.1),
            CAP.iter().copied(),
            offset,
        );
    }
    vertices
}

/// `NSSearchField`'s magnifier in its own ink box (`MAGNIFIER` square, top-left at the
/// origin): the lens as a ring of triangles, then a handle at 45 degrees with a round end.
/// No two triangles overlap, as in `chevron`: the handle starts on the lens's outer edge,
/// not at its centre line.
fn magnifier() -> Vec<Point<f32>> {
    let centre = point(LENS_RADIUS, LENS_RADIUS);
    let turn = std::f32::consts::TAU / f32::from(LENS_CORNERS);
    let on_lens = |corner: u8, radius: f32| {
        let (sin, cos) = (f32::from(corner) * turn).sin_cos();
        point(centre.x + radius * cos, centre.y + radius * sin)
    };
    let mut vertices = Vec::with_capacity(216);
    for corner in 0..LENS_CORNERS {
        let next = (corner + 1) % LENS_CORNERS;
        let outer = on_lens(corner, LENS_RADIUS);
        let inner = on_lens(corner, LENS_RADIUS - LENS_STROKE);
        let next_outer = on_lens(next, LENS_RADIUS);
        let next_inner = on_lens(next, LENS_RADIUS - LENS_STROKE);
        vertices.extend([outer, inner, next_inner, outer, next_inner, next_outer]);
    }
    // The axis leaves the lens at the corner an eighth of a turn round, and each side of the
    // handle on the polygon's edge next to it: so far along the axis and so far off it.
    let tip = on_lens(LENS_CORNERS / 8, LENS_RADIUS);
    let (edge_sin, edge_cos) = turn.sin_cos();
    let start = LENS_RADIUS - HANDLE_RADIUS * (1.0 - edge_cos) / edge_sin;
    let end = point(MAGNIFIER - HANDLE_RADIUS, MAGNIFIER - HANDLE_RADIUS);
    // `across` points off the axis to the upper right, `along` down it to the end.
    let offset = |base: Point<f32>, across: f32, along: f32| {
        point(
            base.x + FRAC_1_SQRT_2 * (across + along),
            base.y + FRAC_1_SQRT_2 * (along - across),
        )
    };
    let upper_start = offset(centre, HANDLE_RADIUS, start);
    let lower_start = offset(centre, -HANDLE_RADIUS, start);
    let upper_end = offset(end, HANDLE_RADIUS, 0.0);
    let lower_end = offset(end, -HANDLE_RADIUS, 0.0);
    vertices.extend([tip, upper_start, upper_end, tip, upper_end, end]);
    vertices.extend([tip, end, lower_end, tip, lower_end, lower_start]);
    cap(
        &mut vertices,
        end,
        CAP.iter().copied(),
        |(across, along)| offset(end, HANDLE_RADIUS * across, HANDLE_RADIUS * along),
    );
    vertices
}

/// Appends a round cap about `centre`: one triangle per neighbouring pair of `weights`
/// (`CAP` in either direction), each placed by `offset`.
fn cap(
    vertices: &mut Vec<Point<f32>>,
    centre: Point<f32>,
    weights: impl Iterator<Item = (f32, f32)> + Clone,
    offset: impl Fn((f32, f32)) -> Point<f32>,
) {
    for (from, to) in weights.clone().zip(weights.skip(1)) {
        vertices.extend([centre, offset(from), offset(to)]);
    }
}

#[cfg(test)]
mod tests;
