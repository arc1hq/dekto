//! Selection paint through the production surface: fragments drawn behind the owner's
//! glyphs agree with SEL-S2 geometry, the hit geometry, clips and opacity, and are
//! computed once per change of their inputs.
use super::{fixtures::*, *};
use gpui::{Hsla, MouseDownEvent, Pixels, ScrollDelta, ScrollEvent, VisualTestContext};
use std::{ops::Range, time::Duration};
use tansy_core::{
    Color, Edges, ItemExtent, Layer, LayerAnimation, ListAxis, ListConfig, ListExtent,
    ListMetadata, ListRowKind, ListRowMetadata, ModalLayer, Overscan, Scroll,
};

// Containers take the lower IDs: a batch must create IDs in increasing order.
const BOX: u64 = 65_536;
const VIEWPORT: u64 = 65_537;
const CONTENT: u64 = 65_538;
const FIRST_ROW: u64 = 65_539;
const OWNER: u64 = 65_600;
const RAW: u64 = 65_601;

/// Alpha of the shared selection colour before any ancestor opacity.
const SELECTION_ALPHA: f32 = 0.35;

/// What one frame painted for the owner, read through the test hooks.
struct Frame {
    leaf: Bounds<Pixels>,
    /// Selection quads in window coordinates, in paint order.
    drawn: Vec<Bounds<Pixels>>,
    color: Hsla,
    /// SEL-S2 fragments of the current range at the painted origin, unculled.
    expected: Vec<Bounds<Pixels>>,
    range: Range<usize>,
    /// The snapped line height the lines were painted with.
    line_height: Pixels,
    /// `x_for_index` of every byte boundary of the first hard line.
    first_line: Vec<Pixels>,
    computes: usize,
}

struct Harness {
    entity: gpui::Entity<Surface>,
    cx: VisualTestContext,
}

impl Harness {
    fn new(scale: Option<f32>, ops: Vec<Op>) -> Result<Self, Box<dyn Error>> {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut harness = Self {
            entity,
            cx: cx.clone(),
        };
        if let Some(scale) = scale {
            harness
                .cx
                .update(|window, _| window.set_scale_factor(scale));
        }
        commit(&mut harness.cx, &harness.entity, ops)?;
        Ok(harness)
    }

    fn painted(&mut self, node: u64) -> Result<Bounds<Pixels>, Box<dyn Error>> {
        painted(&mut self.cx, &self.entity, id(node))
            .ok_or_else(|| format!("node {node} was not painted").into())
    }

    fn down(&mut self, position: gpui::Point<Pixels>) {
        self.cx.simulate_event(MouseDownEvent {
            position,
            click_count: 1,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            first_mouse: false,
        });
    }

    fn drag(&mut self, position: gpui::Point<Pixels>) {
        self.cx
            .simulate_mouse_move(position, Some(MouseButton::Left), Modifiers::default());
    }

    /// Drags from the owner's first boundary to far below it, selecting everything.
    fn select_all(&mut self) -> Result<(), Box<dyn Error>> {
        let leaf = self.frame()?.leaf;
        self.down(point(leaf.left() + px(0.5), leaf.top() + px(2.0)));
        self.drag(point(leaf.left() + px(0.5), px(1.0e6)));
        Ok(())
    }

    fn refresh(&mut self) {
        self.cx.update(|window, _| window.refresh());
        self.cx.run_until_parked();
    }

    fn frame(&mut self) -> Result<Frame, Box<dyn Error>> {
        let (lines, selection, computes) = self.cx.update(|_, cx| {
            let renderer = &self.entity.read(cx).renderer;
            (
                renderer.painted_lines(id(OWNER)),
                renderer.selected_text(),
                renderer.selection_rect_computes(),
            )
        });
        let lines = lines.ok_or("owner was not painted")?;
        let range = selection.map_or(0..0, |(_, range, _)| range);
        let painted = lines.selection.clone();
        let first_line = lines
            .lines
            .first()
            .map(|line| {
                (0..=line.len())
                    .map(|index| line.unwrapped_layout.x_for_index(index))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Frame {
            leaf: lines.bounds,
            drawn: painted
                .as_ref()
                .map(|painted| painted.rects.clone())
                .unwrap_or_default(),
            color: painted.map_or(gpui::transparent_black(), |painted| painted.color),
            expected: lines.expected_selection(range.clone()),
            line_height: lines.line_height,
            range,
            first_line,
            computes: computes.unwrap_or_default(),
        })
    }
}

/// The owner attached directly under the root.
fn rooted(content: &str, style: Style) -> Vec<Op> {
    let mut ops = selectable(content, style).to_vec();
    ops.push(append(0, OWNER));
    ops
}

fn selectable(content: &str, style: Style) -> [Op; 3] {
    [
        text(
            OWNER,
            Props {
                selectable: true,
                style: style.into(),
                ..Props::default()
            },
        ),
        raw(RAW, content),
        append(OWNER, RAW),
    ]
}

fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap_or_else(|error| unreachable!("test number: {error}"))
}

/// A vertical `ScrollView` `height` points tall holding the owner.
fn scrolled(content: &str, height: f64) -> Vec<Op> {
    scrolled_with(content, height, Style::default())
}

/// Tall content after the owner, so the `ScrollView` can move by a fraction of a point.
fn filler() -> [Op; 2] {
    [
        view(OWNER + 10, styled(sized(10.0, 400.0))),
        append(CONTENT, OWNER + 10),
    ]
}

fn scrolled_with(content: &str, height: f64, style: Style) -> Vec<Op> {
    let mut ops = vec![
        view(
            VIEWPORT,
            Props {
                scroll: Scroll::Vertical,
                style: Style {
                    width: Some(points(200.0)),
                    height: Some(points(height)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        view(
            CONTENT,
            styled(Style {
                shrink: Some(number(0.0)),
                ..Style::default()
            }),
        ),
    ];
    ops.extend(selectable(content, style));
    ops.extend([
        append(CONTENT, OWNER),
        append(VIEWPORT, CONTENT),
        append(0, VIEWPORT),
    ]);
    ops
}

fn wheel(harness: &mut Harness, at: u64, distance: f32) -> Result<(), Box<dyn Error>> {
    let bounds = harness.painted(at)?;
    harness.cx.simulate_event(ScrollEvent {
        position: bounds.origin + point(px(5.0), px(5.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-distance))),
        ..Default::default()
    });
    Ok(())
}

fn meets(rect: &Bounds<Pixels>, clip: &Bounds<Pixels>) -> bool {
    rect.bottom() > clip.top() && rect.top() < clip.bottom()
}

/// The nearest byte boundary of a left-aligned single ASCII row; ties take the earlier.
fn nearest(xs: &[Pixels], x: Pixels) -> Option<usize> {
    (0..xs.len()).min_by(|&left, &right| {
        let distance = |index: usize| xs.get(index).map(|&at| (at - x).abs());
        distance(left)
            .partial_cmp(&distance(right))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.cmp(&right))
    })
}

#[test]
fn fragments_equal_s2_output_and_hit_boundaries_at_a_half_pixel_origin() -> TestResult {
    // At 2x, a 0.25pt scroll puts the Text at -0.5 device pixels and its 0.5pt top
    // padding puts the leaf at round(0.5) = 0. Rebuilding the leaf from the snapped
    // border box, round(-0.5) + 1 = 1, would place it one device pixel lower.
    let content = "alpha beta gamma\nsecond line\nthird line";
    let mut ops = scrolled_with(
        content,
        100.0,
        Style {
            padding: Some(Edges {
                top: number(0.5),
                right: number(0.0),
                bottom: number(0.0),
                left: number(0.0),
            }),
            ..Style::default()
        },
    );
    ops.extend(filler());
    let mut harness = Harness::new(Some(2.0), ops)?;
    wheel(&mut harness, VIEWPORT, 0.25)?;
    let node = harness.painted(OWNER)?;
    let frame = harness.frame()?;
    let leaf = frame.leaf;
    let rebuilt = (f32::from(node.top()) * 2.0 + 1.0).round() / 2.0;
    assert!(
        (f32::from(leaf.top()) - rebuilt).abs() > 0.25,
        "the origin must straddle a half pixel"
    );
    let line_height = frame.line_height;
    // Rows: a press just right of the left edge resolves to the start of its row.
    let starts = [0, 17, 29];
    let mut y = leaf.top() + px(0.5);
    while y < leaf.top() + line_height * 3.0 - px(0.5) {
        harness.down(point(leaf.left() + px(0.1), y));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Within 3 rows.
        let row = ((y - leaf.top()) / line_height) as usize;
        assert_eq!(
            Some(harness.frame()?.range.start),
            starts.get(row).copied(),
            "y {y:?}"
        );
        y += px(0.25);
    }
    // Columns of the first row resolve to the nearest painted glyph edge.
    let xs: Vec<Pixels> = frame.first_line.iter().map(|&x| leaf.left() + x).collect();
    let end = xs.last().copied().ok_or("no boundaries")?;
    let mut x = leaf.left() - px(1.0);
    let mut probes = 0;
    while x < end + px(2.0) {
        harness.down(point(x, leaf.top() + px(4.0)));
        let range = harness.frame()?.range;
        assert_eq!(Some(range.start), nearest(&xs, x), "press at {x:?}");
        assert!(range.is_empty());
        x += px(0.25);
        probes += 1;
    }
    assert!(probes > 100);
    // A boundary picked by hit paints exactly at that boundary's glyph edge.
    let (from, to) = (xs.get(2).copied(), xs.get(9).copied());
    harness.down(point(from.ok_or("short")?, leaf.top() + px(4.0)));
    harness.drag(point(to.ok_or("short")?, leaf.top() + px(4.0)));
    let frame = harness.frame()?;
    assert_eq!(frame.range, 2..9);
    assert_eq!(frame.drawn, frame.expected);
    let [rect] = frame.drawn.as_slice() else {
        return Err("one row expected".into());
    };
    assert_eq!(Some(rect.left()), from);
    assert_eq!(Some(rect.right()), to);
    assert_eq!(rect.top(), leaf.top());
    Ok(())
}

#[test]
fn fragments_are_culled_to_a_scroll_view_and_follow_its_offset() -> TestResult {
    let content = (0..50)
        .map(|index| format!("line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut harness = Harness::new(None, scrolled(&content, 60.0))?;
    harness.select_all()?;
    let viewport = harness.painted(VIEWPORT)?;
    let frame = harness.frame()?;
    assert_eq!(frame.range, 0..content.len());
    assert_eq!(frame.expected.len(), 50);
    let visible: Vec<_> = frame
        .expected
        .iter()
        .copied()
        .filter(|rect| meets(rect, &viewport))
        .collect();
    assert!(!visible.is_empty() && visible.len() < 10);
    assert_eq!(frame.drawn, visible);
    let computes = frame.computes;
    wheel(&mut harness, VIEWPORT, 100.0)?;
    let scrolled = harness.frame()?;
    assert_eq!(scrolled.leaf.top(), frame.leaf.top() - px(100.0));
    let visible: Vec<_> = scrolled
        .expected
        .iter()
        .copied()
        .filter(|rect| meets(rect, &viewport))
        .collect();
    assert_eq!(scrolled.drawn, visible);
    assert_ne!(scrolled.drawn, frame.drawn);
    // Leaf-local fragments survive scrolling.
    assert_eq!(scrolled.computes, computes);
    Ok(())
}

#[test]
fn fragments_follow_a_pinned_sticky_header() -> TestResult {
    let list = ListConfig {
        outline: false,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
        overscan: Some(Overscan::new(0.0)?),
        reorder: false,
        selection: None,
        windowed: false,
        row_metadata: ListMetadata::new(&[ListRowMetadata::new(0, ListRowKind::Header, true)?])?,
    };
    let mut ops = vec![
        view(
            VIEWPORT,
            Props {
                list: Some(Box::new(list)),
                style: Style {
                    width: Some(points(100.0)),
                    height: Some(points(60.0)),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, VIEWPORT),
    ];
    for row in 0..20 {
        ops.extend([
            view(FIRST_ROW + row, Props::default()),
            append(VIEWPORT, FIRST_ROW + row),
        ]);
    }
    ops.extend(selectable("header", Style::default()));
    ops.push(append(FIRST_ROW, OWNER));
    let mut harness = Harness::new(None, ops)?;
    harness.select_all()?;
    let before = harness.frame()?;
    assert_eq!(before.range, 0.."header".len());
    assert_eq!(before.drawn, before.expected);
    for distance in [10.0, 25.0] {
        wheel(&mut harness, VIEWPORT, distance)?;
        let pinned = harness.frame()?;
        // The pin keeps the header at the list top, not at its scrolled position.
        assert_eq!(pinned.leaf.top(), before.leaf.top());
        assert_eq!(pinned.drawn, pinned.expected);
        assert_eq!(pinned.computes, before.computes);
    }
    // A press on the pinned header resolves against the geometry it painted at.
    let leaf = harness.frame()?.leaf;
    harness.down(point(leaf.left() + px(0.5), leaf.top() + px(2.0)));
    harness.drag(point(leaf.right() + px(50.0), leaf.top() + px(2.0)));
    let frame = harness.frame()?;
    assert_eq!(frame.range, 0.."header".len());
    assert_eq!(frame.drawn, frame.expected);
    Ok(())
}

#[test]
fn selection_alpha_multiplies_modal_fade_and_ancestor_opacity() -> TestResult {
    let mut ops = vec![view(
        BOX,
        Props {
            view: Layer::Modal(ModalLayer {
                animation: LayerAnimation::Fade,
                open: true,
            })
            .into(),
            style: Style {
                background: Some(Color::from([255, 255, 255, 255])),
                ..Style::default()
            }
            .into(),
            ..Props::default()
        },
    )];
    ops.extend(selectable("modal words", Style::default()));
    ops.extend([append(BOX, OWNER), append(0, BOX)]);
    let mut harness = Harness::new(None, ops)?;
    let advance = |harness: &mut Harness, milliseconds| {
        harness
            .cx
            .background_executor
            .advance_clock(Duration::from_millis(milliseconds));
        while harness.cx.background_executor.tick() {}
        harness.refresh();
    };
    advance(&mut harness, 100);
    harness.select_all()?;
    advance(&mut harness, 0);
    let fading = harness.frame()?;
    assert!(!fading.drawn.is_empty());
    let expected = SELECTION_ALPHA * gpui::ease_out_quint()(0.5);
    assert!(
        (fading.color.a - expected).abs() < 0.001,
        "{}",
        fading.color.a
    );
    advance(&mut harness, 200);
    let opaque = harness.frame()?;
    assert!((opaque.color.a - SELECTION_ALPHA).abs() < f32::EPSILON);
    // A static ancestor opacity multiplies the same way.
    commit(
        &mut harness.cx,
        &harness.entity,
        vec![Op::Patch {
            id: id(BOX),
            props: tansy_core::PropsPatch {
                style: tansy_core::Patch::Set(
                    Style {
                        opacity: Some(tansy_core::Opacity::new(0.5)?),
                        background: Some(Color::from([255, 255, 255, 255])),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..tansy_core::PropsPatch::default()
            },
        }],
    )?;
    let half = harness.frame()?;
    assert!((half.color.a - SELECTION_ALPHA * 0.5).abs() < f32::EPSILON);
    assert_eq!(half.drawn, half.expected);
    Ok(())
}

#[test]
fn unchanged_selection_computes_once_and_recomputes_on_resize_and_scale() -> TestResult {
    let mut harness = Harness::new(
        Some(2.0),
        rooted(
            "a paragraph long enough to wrap across rows in a narrow window",
            Style::default(),
        ),
    )?;
    harness.cx.simulate_resize(size(px(200.0), px(300.0)));
    harness.select_all()?;
    let first = harness.frame()?;
    assert!(first.drawn.len() > 1, "wrapped rows expected");
    for _ in 0..100 {
        harness.refresh();
        let frame = harness.frame()?;
        assert_eq!(frame.drawn, first.drawn);
        assert_eq!(frame.computes, first.computes);
    }
    harness.cx.simulate_resize(size(px(160.0), px(300.0)));
    harness.refresh();
    let resized = harness.frame()?;
    assert_ne!(resized.leaf.size.width, first.leaf.size.width);
    assert_eq!(resized.computes, first.computes + 1);
    assert_eq!(resized.drawn, resized.expected);
    harness.cx.update(|window, _| window.set_scale_factor(1.25));
    harness.refresh();
    let rescaled = harness.frame()?;
    assert_eq!(rescaled.computes, resized.computes + 1);
    assert_eq!(rescaled.drawn, rescaled.expected);
    assert_eq!(rescaled.range, resized.range);
    Ok(())
}

#[test]
fn select_all_of_twenty_thousand_rows_draws_only_visible_rows() -> TestResult {
    let content = vec!["row"; 20_000].join("\n");
    let mut harness = Harness::new(None, scrolled(&content, 100.0))?;
    harness.select_all()?;
    let viewport = harness.painted(VIEWPORT)?;
    let frame = harness.frame()?;
    assert_eq!(frame.range, 0..content.len());
    assert_eq!(frame.expected.len(), 20_000);
    let line_height = frame.line_height;
    let rows = (f32::from(viewport.size.height) / f32::from(line_height)).ceil();
    #[allow(clippy::cast_precision_loss)] // At most a few dozen visible rows.
    let drawn = frame.drawn.len() as f32;
    assert!(drawn >= 1.0 && drawn <= rows + 1.0, "{drawn} of {rows}");
    assert!(frame.drawn.iter().all(|rect| meets(rect, &viewport)));
    let visible: Vec<_> = frame
        .expected
        .iter()
        .copied()
        .filter(|rect| meets(rect, &viewport))
        .collect();
    assert_eq!(frame.drawn, visible);
    Ok(())
}

#[test]
fn right_to_left_selection_paints_without_panicking() -> TestResult {
    let content = "שלום עולם and abc";
    let mut harness = Harness::new(None, rooted(content, Style::default()))?;
    harness.select_all()?;
    let frame = harness.frame()?;
    assert_eq!(frame.range, 0..content.len());
    assert_eq!(frame.drawn, frame.expected);
    // Logical byte ranges map through `x_for_index`; record what that draws.
    println!(
        "RTL selection fragments: {:?} in leaf {:?}",
        frame.drawn, frame.leaf
    );
    assert!(!frame.drawn.is_empty());
    assert!(frame.drawn.iter().all(|rect| {
        rect.left() >= frame.leaf.left() - px(0.01) && rect.right() <= frame.leaf.right() + px(0.01)
    }));
    // A partial range inside the right-to-left run.
    harness.down(point(
        frame.leaf.left() + px(10.0),
        frame.leaf.top() + px(2.0),
    ));
    harness.drag(point(
        frame.leaf.left() + px(30.0),
        frame.leaf.top() + px(2.0),
    ));
    let partial = harness.frame()?;
    println!("RTL partial {:?}: {:?}", partial.range, partial.drawn);
    assert_eq!(partial.drawn, partial.expected);
    Ok(())
}

#[test]
fn ordinary_wrapped_text_selects_at_fractional_scale() -> TestResult {
    let mut harness = Harness::new(
        Some(1.25),
        rooted(
            "abcdef\ng",
            Style {
                width: Some(points(1.0)),
                ..Style::default()
            },
        ),
    )?;
    harness.select_all()?;
    let frame = harness.frame()?;
    assert_eq!(frame.range, 0..8);
    assert_eq!(frame.drawn, frame.expected);
    Ok(())
}

/// Whole selections of wrapped and hard-broken text at every common display scale,
/// several leaf widths and fractional line heights paint, draw what SEL-S2 computes and
/// draw rows that never overlap.
#[test]
fn whole_selections_tile_rows_at_every_scale_and_width() -> TestResult {
    for scale in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
        for width in [1.0, 7.3, 33.0, 61.7] {
            for line_height in [None, Some(16.8), Some(13.3)] {
                let content = "alpha beta gamma\nd\n\nepsilon zeta";
                let mut harness = Harness::new(
                    Some(scale),
                    rooted(
                        content,
                        Style {
                            width: Some(points(width)),
                            line_height: line_height.map(number),
                            ..Style::default()
                        },
                    ),
                )?;
                harness.select_all()?;
                let frame = harness.frame()?;
                let case = format!("scale {scale} width {width} line height {line_height:?}");
                assert_eq!(frame.range, 0..content.len(), "{case}");
                assert_eq!(frame.drawn, frame.expected, "{case}");
                assert!(frame.drawn.len() > 4, "{case}");
                assert!(
                    frame
                        .drawn
                        .windows(2)
                        .all(|pair| matches!(pair, [above, below] if above.top() < below.top())),
                    "{case}: {:?}",
                    frame.drawn
                );
            }
        }
    }
    Ok(())
}
