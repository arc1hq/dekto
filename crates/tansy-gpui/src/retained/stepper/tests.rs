use super::super::chevron::{CAP, CHEVRON_APEX, CHEVRON_DROP, CHEVRON_RADIUS, CHEVRON_REACH};
use super::*;
use gpui::PathVertex;

#[test]
fn cached_chevrons_preserve_vertices_and_scaled_coverage() {
    let ink = gpui::black();
    let dim = ink.opacity(0.4);
    for scale in [1.0, 2.0] {
        for (up, down) in [
            (point(px(13.0), px(19.0)), point(px(13.0), px(32.0))),
            (point(px(-7.5), px(3.5)), point(px(-7.5), px(16.5))),
            (point(px(1001.0), px(999.5)), point(px(1001.0), px(1012.5))),
        ] {
            for down_ink in [ink, dim] {
                let (actual, actual_down) =
                    chevron_paths(up, down, ink, down_ink, Chevrons::Numeric);
                let mut expected = Path::new(chevron_tip(up, -1.0));
                chevron(&mut expected, up, -1.0);
                if ink == down_ink {
                    chevron(&mut expected, down, 1.0);
                    assert!(actual_down.is_none());
                } else {
                    let mut expected_down = Path::new(chevron_tip(down, 1.0));
                    chevron(&mut expected_down, down, 1.0);
                    let Some((actual_down, color)) = actual_down else {
                        unreachable!("different inks split the paths");
                    };
                    assert_eq!(color, down_ink);
                    assert_path(&actual_down, &expected_down, scale);
                }
                assert_eq!(actual.1, ink);
                assert_path(&actual.0, &expected, scale);
            }
        }
    }
}

/// Metal's standard sample positions in a device pixel of a 4x multisampled target,
/// where GPUI rasterises paths.
const SAMPLES: [(f32, f32); 4] = [
    (0.375, 0.125),
    (0.875, 0.375),
    (0.125, 0.625),
    (0.625, 0.875),
];

/// `path`'s ink in square points as GPUI's 4x MSAA raster leaves it at `scale` device
/// pixels a point, and as the capture scripts integrate it: each sample inside any
/// triangle, edges included, covers a quarter of its pixel. The CUA-5 captures read
/// this exactly for the numeric Stepper (26.875) and within one sample for the old
/// date chevrons (10.125 against 10.1875).
fn msaa_coverage(path: &Path<Pixels>, scale: f32) -> f32 {
    let device = |vertex: &PathVertex<Pixels>| {
        point(
            f32::from(vertex.xy_position.x) * scale,
            f32::from(vertex.xy_position.y) * scale,
        )
    };
    let (triangles, rest) = path.vertices.as_chunks::<3>();
    assert!(rest.is_empty());
    let triangles: Vec<[Point<f32>; 3]> = triangles
        .iter()
        .map(|triangle| triangle.each_ref().map(device))
        .collect();
    let cross = |a: Point<f32>, b: Point<f32>, at: Point<f32>| {
        (b.x - a.x) * (at.y - a.y) - (b.y - a.y) * (at.x - a.x)
    };
    let covers = |at: Point<f32>| {
        triangles.iter().any(|[a, b, c]| {
            let signs = [cross(*a, *b, at), cross(*b, *c, at), cross(*c, *a, at)];
            signs.iter().all(|sign| *sign >= 0.0) || signs.iter().all(|sign| *sign <= 0.0)
        })
    };
    let bounds = path.bounds;
    let left = (f32::from(bounds.origin.x) * scale).floor() - 1.0;
    let right = (f32::from(bounds.right()) * scale).ceil() + 1.0;
    let top = (f32::from(bounds.origin.y) * scale).floor() - 1.0;
    let bottom = (f32::from(bounds.bottom()) * scale).ceil() + 1.0;
    let mut covered = 0.0;
    let mut row = top;
    while row < bottom {
        let mut column = left;
        while column < right {
            for (x, y) in SAMPLES {
                if covers(point(column + x, row + y)) {
                    covered += 0.25;
                }
            }
            column += 1.0;
        }
        row += 1.0;
    }
    covered / (scale * scale)
}

/// Each chevron on its own path: different inks split them.
fn split_paths(up: Point<Pixels>, down: Point<Pixels>, chevrons: Chevrons) -> [Path<Pixels>; 2] {
    let ink = gpui::black();
    let (upper, lower) = chevron_paths(up, down, ink, ink.opacity(0.4), chevrons);
    let Some((lower, _)) = lower else {
        unreachable!("different inks split the paths");
    };
    [upper.0, lower]
}

#[test]
fn date_chevrons_carry_nsdatepickers_ink_through_gpuis_msaa() {
    // DP-FIX-7: `NSDatePicker`'s chevrons ink 13.05 pt² each at 2x, offscreen at
    // both sizes and on screen (CUA-5: 13.03 to 13.10). The Stepper shape scaled to
    // 7.5 pt read 10.19 here, 10.12 on screen. Centres land on device pixels, as
    // `Chrome::new` snaps them; both anchor sizes draw 7.5 pt chevrons.
    for (up, down) in [
        (point(px(13.0), px(19.0)), point(px(13.0), px(32.0))),
        (point(px(200.5), px(23.5)), point(px(200.5), px(33.5))),
        (point(px(-7.5), px(3.0)), point(px(-7.5), px(14.5))),
    ] {
        for path in split_paths(up, down, Chevrons::Date { width: 7.5 }) {
            let ink = msaa_coverage(&path, 2.0);
            assert!(
                (ink / 13.05 - 1.0).abs() <= 0.05,
                "{ink} pt² at {:?}",
                path.bounds
            );
        }
    }
    // At 1x `NSDatePicker` inks 13.0 to 13.03 pt² (CHEV-ALIGN offscreen probe).
    for (up, down) in [
        (point(px(13.0), px(19.0)), point(px(13.0), px(32.0))),
        (point(px(-8.0), px(3.0)), point(px(-8.0), px(14.0))),
    ] {
        for path in split_paths(up, down, Chevrons::Date { width: 7.5 }) {
            let ink = msaa_coverage(&path, 1.0);
            assert!(
                (ink / 13.03 - 1.0).abs() <= 0.05,
                "{ink} pt² at {:?}",
                path.bounds
            );
        }
    }
}

#[test]
fn date_chevron_boxes_lie_on_device_pixels_as_nsdatepickers_do() {
    // CHEV-ALIGN: `AppKit`'s 7.5 x 4.5 pt boxes start 0.25 pt up and to the left of
    // each half's centre at both sizes, 1x and 2x: whole device pixels at 2x, the
    // pixel left of centre and half a pixel up at 1x. `Chrome::new` snaps the centres
    // to device pixels; the box is the Up chevron's bounds down from its top and the
    // Down chevron's up from its bottom.
    let boxes = |up: Point<Pixels>, down: Point<Pixels>| {
        let [upper, lower] = split_paths(up, down, Chevrons::Date { width: 7.5 });
        [
            point(upper.bounds.origin.x, upper.bounds.top()),
            point(lower.bounds.origin.x, lower.bounds.bottom() - px(4.5)),
        ]
    };
    for (scale, fraction_y) in [(2.0_f32, 0.0_f32), (1.0, 0.5)] {
        for (up, down) in [
            (point(px(97.0), px(18.0)), point(px(97.0), px(28.0))),
            (point(px(-7.5), px(-3.0)), point(px(-7.5), px(8.5))),
            (point(px(200.5), px(23.5)), point(px(200.5), px(33.5))),
        ] {
            // Snap as `Chrome::new` does.
            let snap =
                |at: Point<Pixels>| at.map(|value| px((f32::from(value) * scale).round() / scale));
            let (up, down) = (snap(up), snap(down));
            for (origin, centre) in boxes(up, down).into_iter().zip([up, down]) {
                let device = origin.map(|value| f32::from(value) * scale);
                assert!((device.x - device.x.round()).abs() < 1e-3, "{origin:?}");
                let fraction = device.y - device.y.floor();
                assert!(
                    (fraction - fraction_y).abs() < 1e-3,
                    "{origin:?} at {scale}"
                );
                let shift = centre - origin;
                assert!((f32::from(shift.x) - 4.0).abs() < 1e-4, "{shift:?}");
                assert!((f32::from(shift.y) - 2.5).abs() < 1e-4, "{shift:?}");
            }
            // Both boxes sit alike in their halves, so the pair is as far apart as the
            // half centres (AppKit's regular field: 20 px top to top at 2x, where the
            // old centring gave 19).
            let [upper, lower] = boxes(up, down);
            assert!((f32::from(lower.y - upper.y) - f32::from(down.y - up.y)).abs() < 1e-4);
        }
    }
}

#[test]
fn numeric_chevrons_keep_their_ink_within_nsteppers() {
    // `NSStepper`'s chevrons ink 25.6 to 25.7 pt² at 2x (CUA-5 captures and the
    // DP-FIX-7 offscreen probe); the numeric Stepper's read 26.875, 5% more, inside
    // the 6% bar, so its shape stays as ST-7 fitted it.
    for path in split_paths(
        point(px(25.0), px(16.0)),
        point(px(25.0), px(29.0)),
        Chevrons::Numeric,
    ) {
        let ink = msaa_coverage(&path, 2.0);
        assert!((ink - 26.875).abs() < 1e-3, "{ink}");
        assert!((ink / 25.65 - 1.0).abs() <= 0.06, "{ink}");
    }
}

#[test]
fn date_chevrons_fill_the_7_5_by_4_5_box_with_a_1_32_point_stroke() {
    let centre = point(px(40.0), px(12.0));
    let [up, down] = &TEMPLATES.date;
    for (template, pointing) in [(up, -1.0), (down, 1.0)] {
        let bounds = template.bounds(centre, 1.0);
        // As wide as before and the arrow column expects; reach plus two half
        // strokes tall, within a device pixel of 4.5 pt at 2x.
        assert!(
            (f32::from(bounds.size.width) - 7.5).abs() < 1e-5,
            "{bounds:?}"
        );
        assert!(
            (f32::from(bounds.size.height) - 4.41).abs() < 1e-5,
            "{bounds:?}"
        );
        // `DATE_BOX` sits 0.25 pt up and to the left of the centre, and the apex
        // touches its edge: the Up chevron's top, the Down chevron's bottom.
        assert!(
            (f32::from(bounds.origin.x) - 36.0).abs() < 1e-5,
            "{bounds:?}"
        );
        let apex_edge = if pointing < 0.0 {
            f32::from(bounds.top()) - 9.5
        } else {
            f32::from(bounds.bottom()) - 14.0
        };
        assert!(apex_edge.abs() < 1e-5, "{bounds:?}");
        // The first triangle is the arm's (inner apex, inner end, outer end): its
        // inner and outer edges are 1.32 pt apart at 45 degrees.
        let (Some(inner_apex), Some(inner_end), Some(outer_end)) = (
            template.vertices.first(),
            template.vertices.get(1),
            template.vertices.get(2),
        ) else {
            unreachable!("a chevron has triangles");
        };
        let edge = (*inner_end - *inner_apex).map(px);
        let to_outer = (*outer_end - *inner_apex).map(px);
        let length = f32::from(edge.x).hypot(f32::from(edge.y));
        let across = (f32::from(edge.x) * f32::from(to_outer.y)
            - f32::from(edge.y) * f32::from(to_outer.x))
        .abs()
            / length;
        assert!((across - 1.32).abs() < 1e-4, "{across}");
        assert!((f32::from(edge.x).abs() - f32::from(edge.y).abs()).abs() < 1e-4);
    }
    // Another font size scales the shape about each centre to its width.
    let [path, _] = split_paths(centre, centre, Chevrons::Date { width: 9.0 });
    assert!((f32::from(path.bounds.size.width) - 9.0).abs() < 1e-4);
    assert!((f32::from(path.bounds.size.height) - 4.41 * 1.2).abs() < 1e-4);
}

fn assert_path(actual: &Path<Pixels>, expected: &Path<Pixels>, scale: f32) {
    assert_eq!(actual.bounds, expected.bounds);
    assert_eq!(actual.vertices.len(), expected.vertices.len());
    assert_eq!(actual.vertices.capacity(), actual.vertices.len());
    for (actual, expected) in actual
        .scale(scale)
        .vertices
        .iter()
        .zip(expected.scale(scale).vertices.iter())
    {
        assert_eq!(actual.xy_position, expected.xy_position);
        assert_eq!(actual.st_position, expected.st_position);
        assert_eq!(actual.content_mask, expected.content_mask);
    }
}
/// The outer point of a chevron's mitre: where both arms' outer edges meet on the centre
/// line. `pointing` is -1 for an Up chevron and 1 for a Down one.
fn chevron_tip(centre: Point<Pixels>, pointing: f32) -> Point<Pixels> {
    let mitre = CHEVRON_RADIUS * CHEVRON_REACH.hypot(CHEVRON_DROP) / CHEVRON_REACH;
    point(centre.x, centre.y + px(pointing * (CHEVRON_APEX + mitre)))
}

/// Appends one chevron centred on `centre` that points up (`pointing` -1) or down (1):
/// two arms of constant width that meet in a mitre on the centre line, each ending in a
/// round cap. Twelve triangles that never overlap, so a translucent ink stays even.
fn chevron(path: &mut Path<Pixels>, centre: Point<Pixels>, pointing: f32) {
    let length = CHEVRON_REACH.hypot(CHEVRON_DROP);
    let mitre = CHEVRON_RADIUS * length / CHEVRON_REACH;
    let at = |x: f32, y: f32| point(centre.x + px(x), centre.y + px(y));
    let apex = pointing * CHEVRON_APEX;
    let outer_tip = chevron_tip(centre, pointing);
    let inner_tip = at(0.0, apex - pointing * mitre);
    let solid = (point(0.0, 1.0), point(0.0, 1.0), point(0.0, 1.0));
    for side in [-1.0, 1.0] {
        let end = (side * CHEVRON_REACH, apex - pointing * CHEVRON_DROP);
        // Unit direction from the apex to the end, and the normal on the pointing side.
        let along = (end.0 / length, -pointing * CHEVRON_DROP / length);
        let normal = (
            side * CHEVRON_DROP / length,
            pointing * CHEVRON_REACH / length,
        );
        let offset = |(normal_weight, along_weight): (f32, f32)| {
            at(
                end.0 + CHEVRON_RADIUS * (normal_weight * normal.0 + along_weight * along.0),
                end.1 + CHEVRON_RADIUS * (normal_weight * normal.1 + along_weight * along.1),
            )
        };
        let end_outer = offset((1.0, 0.0));
        let end_inner = offset((-1.0, 0.0));
        path.push_triangle((outer_tip, end_outer, end_inner), solid);
        path.push_triangle((outer_tip, end_inner, inner_tip), solid);
        let centre_of_cap = at(end.0, end.1);
        for (from, to) in CAP.iter().zip(CAP.iter().skip(1)) {
            path.push_triangle((centre_of_cap, offset(*from), offset(*to)), solid);
        }
    }
}
