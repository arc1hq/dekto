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
        // NSToolbar's overflow mark as desk-15 measured its ink on screen.
        (ChevronDirection::DoubleRight, 15.5, 14.0),
        // NSSearchField's magnifier, drawn off screen at 8x (hue-11c).
        (ChevronDirection::Search, 12.5, 12.5),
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
    // (inner apex, inner end, outer end); the edges are parallel 45 degree lines. The
    // overflow mark keeps the combo-box stroke at its longer reach.
    for direction in [ChevronDirection::Down, ChevronDirection::DoubleRight] {
        let vertices = &template(direction).vertices;
        let (Some(inner_apex), Some(inner_end), Some(outer_end)) =
            (vertices.first(), vertices.get(1), vertices.get(2))
        else {
            unreachable!("a chevron has triangles");
        };
        let edge = *inner_end - *inner_apex;
        let length = edge.x.hypot(edge.y);
        let across = cross(*inner_apex, *inner_end, *outer_end).abs() / length;
        assert!(near(across, 1.5), "{direction:?} {across}");
        assert!(
            near(edge.x.abs(), edge.y.abs()),
            "{direction:?}: 45 degree arm"
        );
    }
    assert!(near(2.0 * MARK.radius, 1.5));
    assert!(near(OVERFLOW_MARK.radius, MARK.radius));
}

#[test]
fn triangles_tile_without_overlap() {
    // Overlapping triangles would double a translucent ink. No grid sample lies
    // strictly inside two triangles, and the union's area, estimated on the grid
    // (which misses samples on edges, so slightly under-counts), equals the sum of
    // the triangles' areas.
    for direction in [
        ChevronDirection::Down,
        ChevronDirection::UpDown,
        ChevronDirection::DoubleRight,
        ChevronDirection::Search,
    ] {
        let template = template(direction);
        let (triangles, rest) = template.vertices.as_chunks::<3>();
        assert!(rest.is_empty());
        let summed: f32 = triangles
            .iter()
            .map(|[a, b, c]| cross(*a, *b, *c).abs() / 2.0)
            .sum();
        let step = 0.01;
        // `f64`, as adding 1e-4 some 400,000 times to an `f32` loses half a percent.
        let mut covered = 0.0_f64;
        let mut doubled = 0usize;
        // Sample centres on a 0.01 pt grid; the boxes are at most 15.5 x 14 pt.
        for row in 0..1600_u16 {
            let y = (f32::from(row) + 0.5) * step;
            if y >= template.size().height {
                break;
            }
            for column in 0..1600_u16 {
                let x = (f32::from(column) + 0.5) * step;
                if x >= template.size().width {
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
                    covered += f64::from(step * step);
                }
                doubled += usize::from(hits > 1);
            }
        }
        assert_eq!(doubled, 0, "{direction:?}");
        assert!(
            (covered - f64::from(summed)).abs() < 0.005 * f64::from(summed),
            "{covered} vs {summed}"
        );
        // The stroked area: two 1.5 pt arms, caps and join, as fitted to AppKit's
        // 2x coverage (about 14 pt² a combo-box chevron). An overflow chevron's arms
        // reach 6.25 pt: 2 x 6.25 x √2 x 1.5 pt of arm, plus one cap circle and the join,
        // about 28 pt², where desk-15's 2x capture inks about 31 with its fringe. The
        // magnifier is 2π x 4.45 x 1.1 pt of lens, 4.7 x 1.4 of handle and half a cap.
        let (chevrons, area) = match direction {
            ChevronDirection::Down => (1.0, 12.5..14.5),
            ChevronDirection::UpDown => (2.0, 12.5..14.5),
            ChevronDirection::DoubleRight => (2.0, 27.0..30.0),
            ChevronDirection::Search => (1.0, 37.0..39.0),
        };
        let per_chevron = summed / chevrons;
        assert!(area.contains(&per_chevron), "{direction:?} {per_chevron}");
    }
}

#[test]
fn the_box_origin_lands_on_device_pixels_at_one_and_two_x() {
    for scale in [1.0_f32, 2.0] {
        for direction in [
            ChevronDirection::Down,
            ChevronDirection::UpDown,
            ChevronDirection::DoubleRight,
            ChevronDirection::Search,
        ] {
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
    let lowest = |part: &[Point<f32>]| part.iter().map(|vertex| vertex.y).fold(f32::MIN, f32::max);
    let highest = |part: &[Point<f32>]| part.iter().map(|vertex| vertex.y).fold(f32::MAX, f32::min);
    // The up chevron's apex is its top, on the axis; the down chevron's its bottom.
    let apex = |part: &[Point<f32>], y: f32| {
        part.iter()
            .any(|vertex| near(vertex.x, 3.75) && near(vertex.y, y))
    };
    assert!(apex(up, highest(up)));
    assert!(apex(down, lowest(down)));
    assert!(near(highest(down) - highest(up), PAIR_PITCH));
}

#[test]
fn the_double_mark_points_right_twice() {
    let vertices = &template(ChevronDirection::DoubleRight).vertices;
    let half = vertices.len() / 2;
    let (first, second) = vertices.split_at(half);
    let rightmost =
        |part: &[Point<f32>]| part.iter().map(|vertex| vertex.x).fold(f32::MIN, f32::max);
    let leftmost =
        |part: &[Point<f32>]| part.iter().map(|vertex| vertex.x).fold(f32::MAX, f32::min);
    // Each chevron's apex is its rightmost point, on the horizontal axis of the 14 pt
    // box, and the second starts where the first ends: 7.75 pt apart.
    let apex = |part: &[Point<f32>], x: f32| {
        part.iter()
            .any(|vertex| near(vertex.y, 7.0) && near(vertex.x, x))
    };
    assert!(apex(first, rightmost(first)));
    assert!(apex(second, rightmost(second)));
    assert!(near(leftmost(second) - leftmost(first), OVERFLOW_PITCH));
    assert!(near(OVERFLOW_PITCH, 7.75));
    assert!(near(rightmost(first) - leftmost(first), OVERFLOW_PITCH));
}

#[test]
fn the_magnifier_is_a_ring_with_its_handle_to_the_lower_right() {
    let template = template(ChevronDirection::Search);
    let (triangles, _) = template.vertices.as_chunks::<3>();
    let inked = |x: f32, y: f32| {
        triangles.iter().any(|[a, b, c]| {
            let sample = point(x, y);
            let sides = [
                cross(*a, *b, sample),
                cross(*b, *c, sample),
                cross(*c, *a, sample),
            ];
            sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0)
        })
    };
    // Through the lens's centre at (5, 5): 1.1 pt of stroke, the glass, 1.1 pt again.
    for (x, ink) in [
        (0.05, true),
        (1.0, true),
        (1.2, false),
        (5.0, false),
        (8.8, false),
        (9.0, true),
        (9.95, true),
        (10.05, false),
    ] {
        assert_eq!(inked(x, 5.0), ink, "({x}, 5)");
        assert_eq!(inked(5.0, x), ink, "(5, {x})");
    }
    // Along the handle's axis from the lens to the round end, with no gap where they meet,
    // and 0.7 pt to either side of it.
    for step in 0..=30_u8 {
        let at = 8.0 + f32::from(step) * 0.14;
        assert!(inked(at, at), "({at}, {at})");
    }
    for (off, ink) in [(0.65, true), (0.75, false)] {
        let off = off * FRAC_1_SQRT_2;
        assert_eq!(inked(10.0 + off, 10.0 - off), ink);
        assert_eq!(inked(10.0 - off, 10.0 + off), ink);
    }
    // The other three corners of the box are empty.
    for (x, y) in [(0.7, 0.7), (11.8, 0.7), (0.7, 11.8)] {
        assert!(!inked(x, y), "({x}, {y})");
    }
}

#[test]
fn a_search_fields_magnifier_lands_where_appkit_draws_it() {
    // NSSearchField's ink box is 12.5 pt square from (7.5, 6.0) in its 24 pt frame. The
    // mark centred over that height would start at 5.75; at 2x and at 1x it rounds to 6.
    let row = Bounds::new(point(px(7.5), px(0.0)), size(px(12.5), px(24.0)));
    let drawn = |scale| path(ChevronDirection::Search, row, scale).bounds.origin;
    assert_eq!(drawn(2.0), point(px(7.5), px(6.0)));
    assert_eq!(drawn(1.0), point(px(8.0), px(6.0)));
}
