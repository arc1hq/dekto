//! The `chevron` View declaration's mark (protocol v50): `AppKit`'s combo-box and pop-up
//! chevrons as cached triangle templates. Paint only translates a template, so no frame
//! tessellates anything.
//!
//! The geometry is fitted to `NSComboBox` and `NSPopUpButton` rendered offscreen at 2x
//! (CHEV-1 probe): each chevron's ink box is 7.5 x 4.5 pt, its arms leave the apex at
//! 45 degrees, the stroke is 1.5 pt across with round caps and a round join, and the
//! pop-up pair's chevrons sit 6 pt apart, centre to centre.
use gpui::{Bounds, ContentMask, Path, PathVertex, Pixels, Point, Size, point, px, size};
use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::LazyLock;
use tansy_core::ChevronDirection;

/// A 45 degree chevron with round caps and a round join, as `AppKit` strokes its
/// combo-box, pop-up and date-picker chevrons.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stroke {
    /// Horizontal reach, and equal drop, of each arm's centre line from the apex.
    pub(super) reach: f32,
    /// Half the stroke width, measured across an arm, and the radius of caps and join.
    pub(super) radius: f32,
}

impl Stroke {
    /// The ink box: both arms' reach plus their caps across, the drop plus the cap
    /// above and the join below down.
    pub(super) const fn size(self) -> Size<f32> {
        Size {
            width: 2.0 * (self.reach + self.radius),
            height: self.reach + 2.0 * self.radius,
        }
    }
}

/// `NSComboBox`'s and `NSPopUpButton`'s chevron: a 1.5 pt stroke in a 7.5 x 4.5 pt box.
const MARK: Stroke = Stroke {
    reach: 3.0,
    radius: 0.75,
};

/// Distance between the two chevrons' centres in the `UpDown` mark.
const PAIR_PITCH: f32 = 6.0;

/// One mark chevron's ink box (7.5 x 4.5 pt).
const SINGLE: Size<f32> = MARK.size();

/// `cos` and `sin` of 22.5 degrees: the join's middle vertex halves the 45 degree
/// turn between an arm's outer normal and straight down.
const COS_EIGHTH_PI: f32 = 0.923_879_5;

/// See `COS_EIGHTH_PI`.
const SIN_EIGHTH_PI: f32 = 0.382_683_43;

/// A round cap's vertices as weights of the arm's outer normal and its direction away
/// from the apex: a semicircle from the inner edge round the end to the outer edge, in
/// four triangles. With 45 degree arms the middle three land on the cap's outermost and
/// topmost points, so the template's bounds are the true shape's.
const CAP: [(f32, f32); 5] = [
    (-1.0, 0.0),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.0, 1.0),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (1.0, 0.0),
];

/// The ink box of `direction`'s mark in points: a declared `chevron` View's intrinsic
/// size on each axis its style leaves auto.
pub(super) fn intrinsic(direction: ChevronDirection) -> gpui::Size<Pixels> {
    let template = template(direction);
    size(px(template.size.width), px(template.size.height))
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
    let snap = |value: f32| (value * scale).round() / scale;
    let centre = content.center();
    let origin = point(
        px(snap(f32::from(centre.x) - template.size.width / 2.0)),
        px(snap(f32::from(centre.y) - template.size.height / 2.0)),
    );
    let mut path = Path::new(origin);
    path.vertices = template
        .vertices
        .iter()
        .map(|offset| PathVertex {
            xy_position: origin + point(px(offset.x), px(offset.y)),
            st_position: point(0.0, 1.0),
            content_mask: ContentMask::default(),
        })
        .collect();
    path.bounds = Bounds::new(
        origin,
        size(px(template.size.width), px(template.size.height)),
    );
    path
}

fn template(direction: ChevronDirection) -> &'static Template {
    static TEMPLATES: LazyLock<[Template; 2]> = LazyLock::new(|| {
        let down = chevron(MARK, 1.0);
        let up = chevron(MARK, -1.0);
        [
            Template::new(down.iter().copied(), SINGLE),
            // The up chevron's box above the down chevron's, `PAIR_PITCH` apart.
            Template::new(
                up.iter()
                    .copied()
                    .chain(down.iter().map(|vertex| *vertex + point(0.0, PAIR_PITCH))),
                Size {
                    width: SINGLE.width,
                    height: SINGLE.height + PAIR_PITCH,
                },
            ),
        ]
    });
    let [down, up_down] = &*TEMPLATES;
    match direction {
        ChevronDirection::Down => down,
        ChevronDirection::UpDown => up_down,
    }
}

/// Triangles in points relative to the ink box's top-left corner.
struct Template {
    vertices: Vec<Point<f32>>,
    size: Size<f32>,
}

impl Template {
    fn new(vertices: impl Iterator<Item = Point<f32>>, size: Size<f32>) -> Self {
        let vertices = vertices.collect::<Vec<_>>();
        debug_assert!(vertices.len().is_multiple_of(3));
        Self { vertices, size }
    }
}

/// One `stroke` chevron's triangles in its own ink box (`Stroke::size`, top-left at the
/// origin), pointing down for `pointing` 1 and up for -1. Each half is the arm, its end
/// cap and its half of the round join, tiled without overlap: the arm runs from the
/// point where the two inner edges meet on the axis to the end, and the join fills
/// between that point, the arm's outer corner and the bottom of the join on the axis.
/// Overlap would composite a translucent ink twice, as GPUI blends each triangle over
/// the last.
pub(super) fn chevron(stroke: Stroke, pointing: f32) -> Vec<Point<f32>> {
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
        let end_centre = at(end.0, end.1);
        for (from, to) in CAP.iter().zip(CAP.iter().skip(1)) {
            vertices.extend([end_centre, offset(end, *from), offset(end, *to)]);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(path: &Path<Pixels>) -> Bounds<Pixels> {
        let mut minimum = point(px(f32::MAX), px(f32::MAX));
        let mut maximum = point(px(f32::MIN), px(f32::MIN));
        for vertex in &path.vertices {
            minimum.x = minimum.x.min(vertex.xy_position.x);
            minimum.y = minimum.y.min(vertex.xy_position.y);
            maximum.x = maximum.x.max(vertex.xy_position.x);
            maximum.y = maximum.y.max(vertex.xy_position.y);
        }
        Bounds::new(minimum, size(maximum.x - minimum.x, maximum.y - minimum.y))
    }

    fn near(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < 1e-4
    }

    /// Twice the signed area of a triangle.
    fn cross(a: Point<f32>, b: Point<f32>, c: Point<f32>) -> f32 {
        (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
    }

    #[test]
    fn marks_measure_appkit_ink_boxes_and_vertices_reach_every_edge() {
        for (direction, width, height) in [
            (ChevronDirection::Down, 7.5, 4.5),
            (ChevronDirection::UpDown, 7.5, 10.5),
        ] {
            let natural = intrinsic(direction);
            assert_eq!(natural, size(px(width), px(height)));
            let content = Bounds::new(point(px(0.0), px(0.0)), natural);
            let path = path(direction, content, 2.0);
            // The declared bounds are the true extent of the triangles, not a pad.
            assert_eq!(extent(&path), path.bounds, "{direction:?}");
            assert_eq!(path.bounds, content);
        }
    }

    #[test]
    fn stroke_is_one_and_a_half_points_across_each_arm() {
        // The arm's inner and outer edges: each half's first triangle is
        // (inner apex, inner end, outer end); the edges are parallel 45 degree lines.
        let vertices = &template(ChevronDirection::Down).vertices;
        let (Some(inner_apex), Some(inner_end), Some(outer_end)) =
            (vertices.first(), vertices.get(1), vertices.get(2))
        else {
            unreachable!("a chevron has triangles");
        };
        let edge = *inner_end - *inner_apex;
        let length = edge.x.hypot(edge.y);
        let across = cross(*inner_apex, *inner_end, *outer_end).abs() / length;
        assert!(near(across, 2.0 * MARK.radius), "{across}");
        assert!(near(2.0 * MARK.radius, 1.5));
        assert!(near(edge.x.abs(), edge.y.abs()), "45 degree arm");
    }

    #[test]
    fn triangles_tile_without_overlap() {
        // Overlapping triangles would double a translucent ink. No grid sample lies
        // strictly inside two triangles, and the union's area, estimated on the grid
        // (which misses samples on edges, so slightly under-counts), equals the sum of
        // the triangles' areas.
        for direction in [ChevronDirection::Down, ChevronDirection::UpDown] {
            let template = template(direction);
            let (triangles, rest) = template.vertices.as_chunks::<3>();
            assert!(rest.is_empty());
            let summed: f32 = triangles
                .iter()
                .map(|[a, b, c]| cross(*a, *b, *c).abs() / 2.0)
                .sum();
            let step = 0.01;
            let mut covered = 0.0;
            let mut doubled = 0usize;
            // Sample centres on a 0.01 pt grid; the boxes are at most 7.5 x 10.5 pt.
            for row in 0..1100_u16 {
                let y = (f32::from(row) + 0.5) * step;
                if y >= template.size.height {
                    break;
                }
                for column in 0..800_u16 {
                    let x = (f32::from(column) + 0.5) * step;
                    if x >= template.size.width {
                        break;
                    }
                    let sample = point(x, y);
                    let hits = triangles
                        .iter()
                        .filter(|[a, b, c]| {
                            let (first, second, third) = (
                                cross(*a, *b, sample),
                                cross(*b, *c, sample),
                                cross(*c, *a, sample),
                            );
                            // Strictly inside, so shared edges count once.
                            (first > 1e-6 && second > 1e-6 && third > 1e-6)
                                || (first < -1e-6 && second < -1e-6 && third < -1e-6)
                        })
                        .count();
                    if hits > 0 {
                        covered += step * step;
                    }
                    doubled += usize::from(hits > 1);
                }
            }
            assert_eq!(doubled, 0, "{direction:?}");
            assert!(
                (covered - summed).abs() < 0.005 * summed,
                "{covered} vs {summed}"
            );
            // The stroked area: two 1.5 pt arms, caps and join, as fitted to AppKit's
            // 2x coverage (about 14 pt² a chevron).
            let per_chevron = summed
                / match direction {
                    ChevronDirection::Down => 1.0,
                    ChevronDirection::UpDown => 2.0,
                };
            assert!((12.5..14.5).contains(&per_chevron), "{per_chevron}");
        }
    }

    #[test]
    fn the_box_origin_lands_on_device_pixels_at_one_and_two_x() {
        for scale in [1.0_f32, 2.0] {
            for direction in [ChevronDirection::Down, ChevronDirection::UpDown] {
                for (x, y, width, height) in [
                    (0.0, 0.0, 23.5, 17.5),
                    (100.25, 40.75, 7.5, 4.5),
                    (-3.3, 7.1, 30.0, 30.0),
                ] {
                    let content = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
                    let path = path(direction, content, scale);
                    for value in [path.bounds.origin.x, path.bounds.origin.y] {
                        let device = f32::from(value) * scale;
                        assert!(near(device, device.round()), "{value:?} at {scale}");
                    }
                    // Centred to within half a device pixel on each axis.
                    let drift = path.bounds.center() - content.center();
                    assert!(f32::from(drift.x).abs() <= 0.5 / scale + 1e-4);
                    assert!(f32::from(drift.y).abs() <= 0.5 / scale + 1e-4);
                }
            }
        }
        // As in AppKit's 2x ComboBox capture, the 15 x 9 px chevron box is centred in
        // its button with whole-pixel edges: here 16 and 13 px inside a 23.5 x 17.5 pt
        // button's left and top edges.
        let button = Bounds::new(point(px(0.0), px(0.0)), size(px(23.5), px(17.5)));
        let path = path(ChevronDirection::Down, button, 2.0);
        assert_eq!(path.bounds.origin, point(px(8.0), px(6.5)));
    }

    #[test]
    fn the_pair_points_up_then_down() {
        let vertices = &template(ChevronDirection::UpDown).vertices;
        let half = vertices.len() / 2;
        let (up, down) = vertices.split_at(half);
        let lowest =
            |part: &[Point<f32>]| part.iter().map(|vertex| vertex.y).fold(f32::MIN, f32::max);
        let highest =
            |part: &[Point<f32>]| part.iter().map(|vertex| vertex.y).fold(f32::MAX, f32::min);
        // The up chevron's apex is its top, on the axis; the down chevron's its bottom.
        let apex = |part: &[Point<f32>], y: f32| {
            part.iter()
                .any(|vertex| near(vertex.x, 3.75) && near(vertex.y, y))
        };
        assert!(apex(up, highest(up)));
        assert!(apex(down, lowest(down)));
        assert!(near(highest(down) - highest(up), PAIR_PITCH));
    }
}
