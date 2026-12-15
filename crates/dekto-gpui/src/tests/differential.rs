//! The retained renderer against the legacy element renderer (see `oracle`).
use super::{oracle::Oracle, *};
use dekto_core::{
    Align, AlignContent, AlignSelf, AspectRatio, Direction, Edges, Finite, FlexWrap, FontWeight,
    Justify, MarginEdge, Opacity, Patch, PropsPatch, TextAlign,
};
use proptest::prelude::*;

fn run_fixture(name: &str, fixture: &[Vec<Op>]) {
    let mut oracle = Oracle::new();
    for (step, ops) in fixture.iter().enumerate() {
        // Rejections are part of some fixtures; `commit` asserts both renderers agree.
        let _ = oracle.commit(ops);
        oracle.compare(&format!("{name} step {step}"));
    }
    oracle.refresh();
    oracle.compare(&format!("{name} refreshed"));
}

#[::core::prelude::v1::test]
fn every_fixture_matches_the_element_renderer() -> TestResult {
    // The legacy renderer recurses through GPUI elements; give the depth fixtures the
    // stack the runner guarantees.
    std::thread::Builder::new()
        .stack_size(REQUIRED_STACK_BYTES)
        .spawn(|| {
            for (name, fixture) in fixtures::all() {
                run_fixture(name, &fixture);
            }
        })?
        .join()
        .map_err(|_| "fixture comparison failed")?;
    Ok(())
}

#[::core::prelude::v1::test]
fn benchmark_shapes_and_their_updates_match_the_element_renderer() -> TestResult {
    use crate::shapes::{self, Shape};
    for shape in [Shape::Siblings, Shape::App, Shape::Reflow] {
        let mounted = shapes::mount(shape, 600, id(0))?;
        let mut oracle = Oracle::new();
        oracle.commit(&mounted.batch.ops)?;
        oracle.compare(&format!("{} mount", shape.name()));
        for (step, text) in [shapes::LONG_LABEL, shapes::SHORT_LABEL, ""]
            .iter()
            .enumerate()
        {
            oracle.commit(&shapes::relabel(mounted.label, text).ops)?;
            oracle.compare(&format!("{} relabel {step}", shape.name()));
        }
        oracle.commit(&shapes::recolour(&mounted, 7).ops)?;
        oracle.compare(&format!("{} recolour", shape.name()));
    }
    Ok(())
}

/// A row sized by an item whose `basis: 0%` cannot resolve measures that item's paragraph
/// at max-content, unwrapped (protocol "A Text's min-content width is its unwrapped
/// line"), although the item's own 0pt width measured the paragraph wrapped at 0pt
/// first in the same layout. The start-aligned box around the row takes that width: one
/// 8.4pt headless glyph rounds up to 9pt, two to 17pt.
#[::core::prelude::v1::test]
fn a_percent_basis_row_measures_its_text_unwrapped_after_a_narrower_probe() {
    run_fixture("percent_basis_text", &fixtures::percent_basis_text());
    for (node, width) in [(65536, 9.0), (65541, 17.0)] {
        let bounds = super::bounds::legacy(id(node)).expect("the start-aligned box is painted");
        assert_eq!(bounds.size.width, px(width), "width of box {node}");
    }
}

/// GPUI paints each line inside a layer over the line's box, so ink outside that box
/// takes the box's draw order, and a later sibling's background that meets the ink but
/// not the box has no order against it: the element renderer ties them (an order's
/// underlines draw after its quads, so the text is on top), while the retained renderer's
/// quad run, the paragraph's border and the sibling's background in one layer, meets the
/// box and draws the background on top. The oracle leaves that pair out of its stacking
/// comparison, and still compares the same ink against the window's background, which
/// meets the line's box, and the sibling's own paragraph's ink, which stays in its box
/// over that background.
#[::core::prelude::v1::test]
fn ink_outside_its_line_box_is_left_out_of_the_stacking_comparison() {
    use super::fixtures::{LATER_BACKGROUND, TIGHT_BORDER, TIGHT_INK};
    use super::oracle::{quad_key, underline_key};
    let mut oracle = Oracle::new();
    for ops in fixtures::ink_below_line_box() {
        oracle.commit(&ops).expect("the fixture is valid");
    }
    oracle.compare("ink_below_line_box");
    let frames = oracle.frames();
    let mut orders = Vec::new();
    for frame in [&frames.retained, &frames.legacy] {
        let quad = |keep: &dyn Fn(&gpui::Quad) -> bool| {
            frame
                .quads
                .iter()
                .find(|quad| keep(quad))
                .expect("the quad is painted")
        };
        let border = quad(&|quad| quad.border_color == style::color(TIGHT_BORDER.into()));
        let background =
            quad(&|quad| quad.background == style::color(LATER_BACKGROUND.into()).into());
        let window =
            quad(&|quad| quad.background == style::color([255, 255, 255, 255].into()).into());
        let tight = style::color(TIGHT_INK.into());
        let underline = |tight_ink: bool| {
            frame
                .underlines
                .iter()
                .find(|underline| (underline.color == tight) == tight_ink)
                .expect("each paragraph's run is underlined")
        };
        let (ink, inside) = (underline(true), underline(false));
        assert!(oracle.escapes(&ink.bounds), "the tight row leaves its box");
        assert!(
            !oracle.compares(&quad_key(background), &underline_key(ink)),
            "the escaped ink is left out against the later background"
        );
        assert!(
            oracle.compares(&quad_key(window), &underline_key(ink)),
            "the escaped ink is compared against the window's background"
        );
        assert!(
            oracle.compares(&quad_key(background), &underline_key(inside)),
            "ink in its box is compared"
        );
        assert!(
            inside.bounds.intersects(&background.bounds),
            "the compared ink meets the later background"
        );
        assert!(
            ink.bounds.origin.y >= border.bounds.bottom(),
            "the ink lies below the tight paragraph's box"
        );
        assert!(
            ink.bounds.intersects(&background.bounds),
            "the ink meets the later background"
        );
        orders.push((ink.order, background.order));
    }
    let (retained, legacy) = (orders[0], orders[1]);
    assert!(
        retained.1 > retained.0,
        "the retained renderer draws the background on top"
    );
    assert_eq!(
        legacy.0, legacy.1,
        "the element renderer ties them, so the text is on top"
    );
}

/// A 10pt paragraph at its default line height ends its probe underline within the
/// device pixel of slack `escaped_ink` allows at its row's bottom, so the row counts as
/// leaving its box. Its parent's background under it and a later sibling's background
/// over it both meet the line's box, which GPUI orders by tree order against everything
/// the line paints, so the oracle compares both against the underline.
#[::core::prelude::v1::test]
fn ink_is_compared_against_quads_that_meet_its_line_box() {
    use super::fixtures::{OVER_BACKGROUND, SMALL_INK, UNDER_BACKGROUND};
    use super::oracle::{quad_key, underline_key};
    let mut oracle = Oracle::new();
    for ops in fixtures::small_text_between_quads() {
        oracle.commit(&ops).expect("the fixture is valid");
    }
    oracle.compare("small_text_between_quads");
    let frames = oracle.frames();
    for frame in [&frames.retained, &frames.legacy] {
        let quad = |colour: [u8; 4]| {
            frame
                .quads
                .iter()
                .find(|quad| quad.background == style::color(colour.into()).into())
                .expect("the quad is painted")
        };
        let (under, over) = (quad(UNDER_BACKGROUND), quad(OVER_BACKGROUND));
        let ink = frame
            .underlines
            .iter()
            .find(|underline| underline.color == style::color(SMALL_INK.into()))
            .expect("the run is underlined");
        assert!(
            oracle.escapes(&ink.bounds),
            "the row counts as leaving its box"
        );
        assert!(
            ink.bounds.intersects(&under.bounds) && ink.bounds.intersects(&over.bounds),
            "both backgrounds meet the ink"
        );
        assert!(
            under.order <= ink.order && over.order > ink.order,
            "tree order: the parent's background, the ink, the later background"
        );
        assert!(
            oracle.compares(&quad_key(under), &underline_key(ink)),
            "the ink is compared against the background under it"
        );
        assert!(
            oracle.compares(&quad_key(over), &underline_key(ink)),
            "the ink is compared against the background over it"
        );
    }
}

/// GPUI draws a quad without a fill as its edge strips, each masked to its strip, and
/// orders each strip by the area it draws; the retained renderer's quad run orders the
/// run's whole boxes. A View the window clips to its top strip and a later sibling that
/// overlaps its box but not that strip draw no pixel in common, and the two renderers
/// order them differently, whether the clipped View's quad is an invisible background or
/// a visible border: the oracle compares only primitives whose drawn areas meet. Once the
/// later sibling covers the strip, both renderers order it by tree order and the oracle
/// compares it, and once all four strips are drawn it compares each strip on its own.
#[::core::prelude::v1::test]
fn quads_are_stacked_only_where_they_are_drawn() {
    use super::fixtures::OVERLAPPING_FILL;
    use super::oracle::quad_key;
    let mut oracle = Oracle::new();
    for (step, ops) in fixtures::clipped_to_one_strip().into_iter().enumerate() {
        oracle.commit(&ops).expect("the fixture is valid");
        oracle.compare(&format!("clipped_to_one_strip step {step}"));
        let frames = oracle.frames();
        let mut orders = Vec::new();
        for frame in [&frames.retained, &frames.legacy] {
            let window = style::color([255, 255, 255, 255].into()).into();
            let fill = style::color(OVERLAPPING_FILL.into()).into();
            let later = frame
                .quads
                .iter()
                .find(|quad| quad.background == fill)
                .expect("the later sibling is painted");
            // Every other quad but the window's background is one of the View's strips.
            let strips: Vec<&gpui::Quad> = frame
                .quads
                .iter()
                .filter(|quad| quad.background != fill && quad.background != window)
                .collect();
            assert_eq!(
                strips.len(),
                [1, 1, 1, 4][step],
                "step {step}: strips drawn"
            );
            let drawn = |quad: &gpui::Quad| quad.bounds.intersect(&quad.content_mask.bounds);
            let mut meeting = 0;
            for strip in &strips {
                assert!(
                    strip.bounds.intersects(&later.bounds),
                    "step {step}: the boxes overlap"
                );
                let meet = drawn(strip).intersects(&drawn(later));
                meeting += usize::from(meet);
                assert_eq!(
                    oracle.compares(&quad_key(strip), &quad_key(later)),
                    meet,
                    "step {step}: a strip is compared exactly when the drawn areas meet"
                );
            }
            assert_eq!(
                meeting,
                [0, 0, 1, 3][step],
                "step {step}: strips under the later sibling"
            );
            orders.push((strips[0].order, later.order));
        }
        let (retained, legacy) = (orders[0], orders[1]);
        if step < 2 {
            assert_eq!(
                retained.0, retained.1,
                "step {step}: the retained renderer's quad run orders both alike, the strip first"
            );
            assert!(
                legacy.0 > legacy.1,
                "step {step}: the element renderer orders the strip after the later sibling"
            );
        }
    }
}

/// One generated intention, resolved against the tree it is applied to.
#[derive(Clone, Debug)]
enum Action {
    Create {
        kind: u8,
        props: Props,
        text: &'static str,
        parent: Option<usize>,
    },
    Attach {
        child: usize,
        parent: usize,
        before: Option<usize>,
    },
    Detach {
        node: usize,
    },
    Move {
        node: usize,
        parent: usize,
    },
    Destroy {
        node: usize,
    },
    Patch {
        node: usize,
        style: Option<dekto_core::StyleStorage>,
        press: Option<bool>,
        hidden: Option<bool>,
    },
    Text {
        node: usize,
        text: &'static str,
    },
    /// Adds `text` to the end of a raw text.
    AppendText {
        node: usize,
        text: &'static str,
    },
    /// Flips `hidden` on a View or Text and changes nothing else.
    Toggle {
        node: usize,
    },
}

const TEXTS: [&str; 9] = [
    "",
    " ",
    "a",
    "Short label",
    "é猫!",
    "two words",
    "several words that wrap in a narrow container when its width is small enough",
    "line\nbreak",
    "  spaced  ",
];

fn quarter(range: std::ops::Range<i32>) -> impl Strategy<Value = f64> {
    range.prop_map(|value| f64::from(value) / 4.0)
}

/// A margin edge in quarters of a point in -12..12, auto where the drawn quarter is 1
/// modulo 8 (about one edge in eight), so the draws match a points-only margin.
fn margin_edge() -> impl Strategy<Value = MarginEdge> {
    (-48..48).prop_map(|quarter: i32| {
        if quarter.rem_euclid(8) == 1 {
            MarginEdge::Auto
        } else {
            MarginEdge::Points(Finite::new(f64::from(quarter) / 4.0).unwrap())
        }
    })
}

fn nonnegative(range: std::ops::Range<i32>) -> impl Strategy<Value = NonNegative> {
    quarter(range).prop_map(|value| NonNegative::new(value).unwrap())
}

fn length() -> impl Strategy<Value = Length> {
    prop_oneof![
        Just(Length::Auto),
        nonnegative(0..1200).prop_map(Length::Points),
        nonnegative(0..480).prop_map(Length::Percent),
    ]
}

fn color() -> impl Strategy<Value = dekto_core::Color> {
    any::<[u8; 4]>().prop_map(dekto_core::Color::from)
}

/// A drop shadow about one style in eight: any colour, transparent ones included,
/// offsets of up to 20 points either way and blurs up to 24, in quarter points.
fn shadow() -> impl Strategy<Value = Option<dekto_core::Shadow>> {
    let offset =
        || quarter(-80..81).prop_map(|value| dekto_core::ShadowOffset::new(value).unwrap());
    prop::option::weighted(
        0.125,
        (color(), offset(), offset(), quarter(0..97)).prop_map(
            |(color, offset_x, offset_y, blur)| dekto_core::Shadow {
                color,
                offset_x,
                offset_y,
                blur: dekto_core::ShadowBlur::new(blur).unwrap(),
            },
        ),
    )
}

fn maybe<T: std::fmt::Debug>(
    strategy: impl Strategy<Value = T>,
) -> impl Strategy<Value = Option<T>> {
    prop::option::weighted(0.25, strategy)
}

/// Italic and declared strokes, each about one style in eight. The probe replaces every
/// declared stroke with its own underline, so strokes reach both renderers' runs but
/// never their scenes; `text_emphasis` checks the strokes themselves.
fn emphasis() -> impl Strategy<
    Value = (
        Option<dekto_core::FontStyle>,
        Option<dekto_core::FontNumericSpacing>,
        Option<dekto_core::TextDecorationLine>,
        Option<dekto_core::Color>,
    ),
> {
    use dekto_core::{FontNumericSpacing, FontStyle, TextDecorationLine};
    (
        prop::option::weighted(
            0.125,
            prop_oneof![Just(FontStyle::Normal), Just(FontStyle::Italic)],
        ),
        prop::option::weighted(
            0.125,
            prop_oneof![
                Just(FontNumericSpacing::Proportional),
                Just(FontNumericSpacing::Tabular)
            ],
        ),
        prop::option::weighted(
            0.125,
            prop_oneof![
                Just(TextDecorationLine::None),
                Just(TextDecorationLine::Underline),
                Just(TextDecorationLine::LineThrough),
                Just(TextDecorationLine::UnderlineLineThrough),
            ],
        ),
        prop::option::weighted(0.125, color()),
    )
}

fn font_weight() -> impl Strategy<Value = FontWeight> {
    prop_oneof![
        Just(FontWeight::Normal),
        Just(FontWeight::Medium),
        Just(FontWeight::Semibold),
        Just(FontWeight::Bold),
    ]
}

/// `flex_wrap`, `align_content`, `align_self` and `aspect_ratio`.
type Flex = (
    Option<FlexWrap>,
    Option<AlignContent>,
    Option<AlignSelf>,
    Option<AspectRatio>,
);

fn flex() -> impl Strategy<Value = Flex> {
    (
        maybe(prop_oneof![Just(FlexWrap::NoWrap), Just(FlexWrap::Wrap)]),
        maybe(prop_oneof![
            Just(AlignContent::Start),
            Just(AlignContent::Center),
            Just(AlignContent::End),
            Just(AlignContent::Stretch),
            Just(AlignContent::SpaceBetween),
            Just(AlignContent::SpaceAround),
            Just(AlignContent::SpaceEvenly),
        ]),
        maybe(prop_oneof![
            Just(AlignSelf::Auto),
            Just(AlignSelf::Start),
            Just(AlignSelf::Center),
            Just(AlignSelf::End),
            Just(AlignSelf::Stretch),
        ]),
        maybe(
            prop::sample::select(&[0.25, 0.5, 1.0, 4.0 / 3.0, 16.0 / 9.0, 2.0, 4.0][..])
                .prop_map(|ratio| AspectRatio::new(ratio).unwrap()),
        ),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one literal names every Style field, so a new field cannot be left out"
)]
fn style() -> impl Strategy<Value = Style> {
    let layout = (
        maybe(prop_oneof![Just(Direction::Row), Just(Direction::Column)]),
        maybe(prop_oneof![
            Just(Justify::Start),
            Just(Justify::Center),
            Just(Justify::End),
            Just(Justify::SpaceBetween),
            Just(Justify::SpaceAround),
            Just(Justify::SpaceEvenly),
        ]),
        maybe(prop_oneof![
            Just(Align::Start),
            Just(Align::Center),
            Just(Align::End),
            Just(Align::Stretch),
        ]),
        maybe(nonnegative(0..96)),
        maybe(prop::array::uniform4(nonnegative(0..64)).prop_map(Edges::from)),
        maybe(prop::array::uniform4(margin_edge()).prop_map(Edges::from)),
    );
    let sizes = (
        maybe(length()),
        maybe(length()),
        maybe(length()),
        maybe(length()),
        maybe(length()),
        maybe(length()),
        maybe(nonnegative(0..12)),
        maybe(nonnegative(0..12)),
        maybe(length()),
    );
    // Unequal sides, unequal corners and dashed strokes each about one time in eight.
    let paint = (
        maybe(color()),
        maybe(prop_oneof![
            7 => nonnegative(0..24).prop_map(Edges::all),
            1 => prop::array::uniform4(nonnegative(0..24)).prop_map(Edges::from),
        ]),
        maybe(color()),
        maybe(prop_oneof![
            7 => nonnegative(0..80).prop_map(dekto_core::Corners::all),
            1 => prop::array::uniform4(nonnegative(0..80)).prop_map(dekto_core::Corners::from),
        ]),
        maybe(prop_oneof![
            7 => Just(dekto_core::BorderStyle::Solid),
            1 => Just(dekto_core::BorderStyle::Dashed),
        ]),
        maybe((0..=4_i32).prop_map(|step| Opacity::new(f64::from(step) / 4.0).unwrap())),
        shadow(),
    );
    let text = (
        maybe(color()),
        maybe(nonnegative(0..160)),
        maybe(font_weight()),
        maybe(prop_oneof![
            Just(dekto_core::FontFamily::SYSTEM),
            Just(dekto_core::FontFamily::MONOSPACE),
        ]),
        maybe(nonnegative(0..192)),
        maybe(prop_oneof![
            Just(TextAlign::Start),
            Just(TextAlign::Center),
            Just(TextAlign::End),
        ]),
    );
    // `row_gap` and `column_gap`, each winning over `gap` on its own axis.
    let gaps = (maybe(nonnegative(0..96)), maybe(nonnegative(0..96)));
    (layout, flex(), gaps, sizes, paint, text, emphasis()).prop_map(
        |(
            (direction, justify, align, gap, padding, margin),
            (flex_wrap, align_content, align_self, aspect_ratio),
            (row_gap, column_gap),
            (width, height, min_width, min_height, max_width, max_height, grow, shrink, basis),
            (background, border_width, border_color, border_radius, border_style, opacity, shadow),
            (color, font_size, font_weight, font_family, line_height, text_align),
            (font_style, font_numeric_spacing, text_decoration_line, text_decoration_color),
        )| Style {
            direction,
            justify,
            align,
            flex_wrap,
            align_content,
            align_self,
            aspect_ratio,
            gap,
            row_gap,
            column_gap,
            padding,
            margin,
            width,
            height,
            min_width,
            min_height,
            max_width,
            max_height,
            grow,
            shrink,
            basis,
            background: background.map(Into::into),
            border_width,
            border_color: border_color.map(Into::into),
            border_radius,
            border_style,
            opacity,
            color: color.map(Into::into),
            font_size,
            font_weight,
            font_family,
            font_style,
            font_numeric_spacing,
            line_height,
            text_align,
            text_decoration_line,
            text_decoration_color: text_decoration_color.map(Into::into),
            // The element renderer predates clipping, so it is no oracle for overflow,
            // and it predates cursors.
            overflow: None,
            cursor: None,
            shadow,
            transition_duration: None,
            transition_easing: None,
            // The element renderer predates position and inset, so it is no oracle for
            // them; the retained renderer maps both (`retained::layout::container_style`).
            position: None,
            inset: None,
        },
    )
}

fn props() -> impl Strategy<Value = Props> {
    (
        style(),
        prop::bool::weighted(0.3),
        prop::bool::weighted(0.15),
    )
        .prop_map(|(style, press, hidden)| Props {
            style: style.into(),
            press,
            hidden,
            ..Props::default()
        })
}

fn action() -> impl Strategy<Value = Action> {
    let pick = || 0_usize..512;
    prop_oneof![
        6 => (0_u8..3, props(), prop::sample::select(&TEXTS[..]), prop::option::weighted(0.85, pick()))
            .prop_map(|(kind, props, text, parent)| Action::Create { kind, props, text, parent }),
        4 => (pick(), pick(), maybe(pick()))
            .prop_map(|(child, parent, before)| Action::Attach { child, parent, before }),
        1 => pick().prop_map(|node| Action::Detach { node }),
        2 => (pick(), pick()).prop_map(|(node, parent)| Action::Move { node, parent }),
        1 => pick().prop_map(|node| Action::Destroy { node }),
        3 => (pick(), maybe(style()), maybe(any::<bool>()), maybe(any::<bool>()))
            .prop_map(|(node, style, press, hidden)| Action::Patch { node, style: style.map(Into::into), press, hidden }),
        2 => (pick(), prop::sample::select(&TEXTS[..]))
            .prop_map(|(node, text)| Action::Text { node, text }),
        2 => (pick(), prop::sample::select(&TEXTS[..]))
            .prop_map(|(node, text)| Action::AppendText { node, text }),
        2 => pick().prop_map(|node| Action::Toggle { node }),
    ]
}

/// Parents the protocol's matrix allows for `child`, excluding `child`'s own subtree.
fn parents_for(tree: &Tree, child: NodeId) -> Vec<NodeId> {
    let Some(node) = tree.get(child) else {
        return Vec::new();
    };
    let inline = matches!(node.kind(), NodeKind::Element(Kind::Raw(_)));
    let text = matches!(node.kind(), NodeKind::Element(Kind::Text(_)));
    let subtree: Vec<NodeId> = node.walk().map(NodeRef::id).collect();
    tree.nodes()
        .filter(|parent| !subtree.contains(&parent.id()))
        .filter(|parent| match parent.kind() {
            NodeKind::Root | NodeKind::Element(Kind::View(_)) => !inline,
            NodeKind::Element(Kind::Text(_)) => inline || text,
            NodeKind::Element(
                Kind::Raw(_)
                | Kind::TextInput(_)
                | Kind::Image(_)
                | Kind::ActivityIndicator(_)
                | Kind::Slider(_)
                | Kind::Stepper(_),
            ) => false,
        })
        .map(NodeRef::id)
        .collect()
}

fn choose<T: Copy>(items: &[T], index: usize) -> Option<T> {
    items.get(index % items.len().max(1)).copied()
}

/// Nodes of `model` that satisfy `keep`, in storage order.
fn select(model: &Tree, keep: impl Fn(NodeRef<'_>) -> bool) -> Vec<NodeId> {
    model
        .nodes()
        .filter(|node| keep(*node))
        .map(NodeRef::id)
        .collect()
}

fn detached(model: &Tree) -> Vec<NodeId> {
    select(model, |node| {
        node.parent().is_none() && !matches!(node.kind(), NodeKind::Root)
    })
}

fn parent_of(model: &Tree, node: NodeId) -> Option<NodeId> {
    model.get(node).and_then(NodeRef::parent).map(NodeRef::id)
}

/// Appends or inserts detached `child` under an allowed parent chosen by `parent`.
fn attach(model: &Tree, child: NodeId, parent: usize, before: Option<usize>) -> Option<Op> {
    let parent = choose(&parents_for(model, child), parent)?;
    let anchor = before.and_then(|before| {
        let siblings: Vec<NodeId> = model.get(parent)?.children().map(NodeRef::id).collect();
        choose(&siblings, before)
    });
    Some(match anchor {
        Some(before) => Op::Insert {
            parent,
            child,
            before,
        },
        None => Op::Append { parent, child },
    })
}

fn create(model: &Tree, action: Action, next_id: &mut u64) -> Option<Vec<Op>> {
    let Action::Create {
        kind,
        props,
        text,
        parent,
    } = action
    else {
        return None;
    };
    *next_id += 1;
    let node = id(*next_id);
    let create = Op::Create {
        id: node,
        kind: match kind {
            0 => Kind::View(props),
            1 => Kind::Text(props),
            _ => Kind::Raw(text.into()),
        },
    };
    let mut staged = model.clone();
    staged.apply(batch(vec![create.clone()])).ok()?;
    let mut ops = vec![create];
    ops.extend(parent.and_then(|parent| attach(&staged, node, parent, None)));
    Some(ops)
}

fn relocate(model: &Tree, node: usize, parent: usize) -> Option<Vec<Op>> {
    let node = choose(&select(model, |_| true), node)?;
    let remove = Op::Remove {
        parent: parent_of(model, node)?,
        child: node,
    };
    let mut staged = model.clone();
    staged.apply(batch(vec![remove.clone()])).ok()?;
    Some(vec![remove, attach(&staged, node, parent, None)?])
}

fn toggle(model: &Tree, node: usize) -> Option<Vec<Op>> {
    let containers: Vec<(NodeId, bool)> = model
        .nodes()
        .filter_map(|node| match node.kind() {
            NodeKind::Element(Kind::View(props) | Kind::Text(props)) => {
                Some((node.id(), props.hidden))
            }
            NodeKind::Root
            | NodeKind::Element(
                Kind::Raw(_)
                | Kind::TextInput(_)
                | Kind::Image(_)
                | Kind::ActivityIndicator(_)
                | Kind::Slider(_)
                | Kind::Stepper(_),
            ) => None,
        })
        .collect();
    let (node, hidden) = choose(&containers, node)?;
    Some(vec![Op::Patch {
        id: node,
        props: PropsPatch {
            hidden: Patch::Set(!hidden),
            ..Default::default()
        },
    }])
}

/// The ops one action intends against `model`, if it names anything applicable.
fn intend(model: &Tree, action: &Action, next_id: &mut u64) -> Option<Vec<Op>> {
    let nodes = || select(model, |_| true);
    match action.clone() {
        create_action @ Action::Create { .. } => create(model, create_action, next_id),
        Action::Attach {
            child,
            parent,
            before,
        } => Some(vec![attach(
            model,
            choose(&detached(model), child)?,
            parent,
            before,
        )?]),
        Action::Detach { node } => {
            let node = choose(&nodes(), node)?;
            Some(vec![Op::Remove {
                parent: parent_of(model, node)?,
                child: node,
            }])
        }
        Action::Move { node, parent } => relocate(model, node, parent),
        Action::Destroy { node } => Some(vec![Op::Destroy {
            id: choose(&detached(model), node)?,
        }]),
        Action::Patch {
            node,
            style,
            press,
            hidden,
        } => Some(vec![Op::Patch {
            id: choose(&nodes(), node)?,
            props: PropsPatch {
                style: style.map_or(Patch::Keep, Patch::Set),
                // The element renderer predates overlays.
                hover_style: Patch::Keep,
                focus_style: Patch::Keep,
                focusable: Patch::Keep,
                pressed_style: Patch::Keep,
                press: press.map_or(Patch::Keep, Patch::Set),
                hidden: hidden.map_or(Patch::Keep, Patch::Set),
                scroll: Patch::Keep,
                list: None,
                ..PropsPatch::default()
            },
        }]),
        Action::Toggle { node } => toggle(model, node),
        Action::Text { node, text } => {
            let raws = select(model, |node| {
                matches!(node.kind(), NodeKind::Element(Kind::Raw(_)))
            });
            Some(vec![Op::Text {
                id: choose(&raws, node)?,
                text: text.into(),
            }])
        }
        Action::AppendText { node, text } => {
            let raws = select(model, |node| {
                matches!(node.kind(), NodeKind::Element(Kind::Raw(_)))
            });
            Some(vec![Op::AppendText {
                id: choose(&raws, node)?,
                text: text.into(),
            }])
        }
    }
}

/// Resolves actions into one valid batch. Picks are drawn from nodes the protocol allows
/// for the action, and each candidate is checked against a copy of the tree by core
/// itself, so only ops the real commit will accept are kept. Multi-op intentions (create
/// and attach, move) are kept whole or not at all.
fn resolve(tree: &Tree, actions: &[Action], next_id: &mut u64) -> Vec<Op> {
    let mut model = tree.clone();
    let mut ops = Vec::new();
    for action in actions {
        if let Some(candidates) = intend(&model, action, next_id)
            && model.apply(batch(candidates.clone())).is_ok()
        {
            ops.extend(candidates);
        }
    }
    ops
}

fn random_trees(mount: &[Action], updates: &[Vec<Action>]) -> Result<(), TestCaseError> {
    let mut oracle = Oracle::new();
    let mut next_id = dekto_core::FIRST_NODE_ID;
    let mut steps = vec![mount.to_vec()];
    steps.extend(updates.iter().cloned());
    for (step, actions) in steps.iter().enumerate() {
        let ops = oracle.tree(|tree| resolve(tree, actions, &mut next_id));
        prop_assert!(oracle.commit(&ops).is_ok(), "resolved ops are valid");
        oracle.compare(&format!("random step {step}: {ops:?}"));
    }
    oracle.refresh();
    oracle.compare("random refreshed");
    Ok(())
}

#[::core::prelude::v1::test]
fn random_trees_and_batches_match_the_element_renderer() -> TestResult {
    // Debug builds of proptest's deeply nested style strategy need more than the default
    // 2 MiB test-thread stack while generating and shrinking values.
    let worker = std::thread::Builder::new()
        .stack_size(4 * REQUIRED_STACK_BYTES)
        .spawn(|| {
            let config = ProptestConfig {
                cases: 192,
                rng_seed: proptest::test_runner::RngSeed::Fixed(0x7461_6e73_7967),
                failure_persistence: None,
                ..ProptestConfig::default()
            };
            proptest::test_runner::TestRunner::new(config)
                .run(
                    &(
                        prop::collection::vec(action(), 8..160),
                        prop::collection::vec(prop::collection::vec(action(), 1..12), 1..8),
                    ),
                    |(mount, updates)| random_trees(&mount, &updates),
                )
                .map_err(|error| error.to_string())
        })?;
    worker.join().map_err(|_| "property worker panicked")??;
    Ok(())
}
