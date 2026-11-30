//! The retained renderer against the legacy element renderer (see `oracle`).
use super::{oracle::Oracle, *};
use proptest::prelude::*;
use tansy_core::{
    Align, AlignContent, AlignSelf, AspectRatio, Direction, Edges, Finite, FlexWrap, FontWeight,
    Justify, Opacity, Patch, PropsPatch, TextAlign,
};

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
        style: Option<tansy_core::StyleStorage>,
        press: Option<bool>,
        hidden: Option<bool>,
    },
    Text {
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

fn color() -> impl Strategy<Value = tansy_core::Color> {
    any::<[u8; 4]>().prop_map(tansy_core::Color::from)
}

fn maybe<T: std::fmt::Debug>(
    strategy: impl Strategy<Value = T>,
) -> impl Strategy<Value = Option<T>> {
    prop::option::weighted(0.25, strategy)
}

fn font_weight() -> impl Strategy<Value = FontWeight> {
    prop_oneof![
        Just(FontWeight::Normal),
        Just(FontWeight::Medium),
        Just(FontWeight::Semibold),
        Just(FontWeight::Bold),
    ]
}

fn flex() -> impl Strategy<Value = (Option<FlexWrap>, Option<AlignSelf>, Option<AspectRatio>)> {
    (
        maybe(prop_oneof![Just(FlexWrap::NoWrap), Just(FlexWrap::Wrap)]),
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
        maybe(
            prop::array::uniform4(quarter(-48..48).prop_map(|value| Finite::new(value).unwrap()))
                .prop_map(Edges::from),
        ),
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
    let paint = (
        maybe(color()),
        maybe(nonnegative(0..24)),
        maybe(color()),
        maybe(nonnegative(0..80)),
        maybe((0..=4_i32).prop_map(|step| Opacity::new(f64::from(step) / 4.0).unwrap())),
    );
    let text = (
        maybe(color()),
        maybe(nonnegative(0..160)),
        maybe(font_weight()),
        maybe(prop_oneof![
            Just(tansy_core::FontFamily::System),
            Just(tansy_core::FontFamily::Monospace),
        ]),
        maybe(nonnegative(0..192)),
        maybe(prop_oneof![
            Just(TextAlign::Start),
            Just(TextAlign::Center),
            Just(TextAlign::End),
        ]),
    );
    (layout, flex(), sizes, paint, text).prop_map(
        |(
            (direction, justify, align, gap, padding, margin),
            (flex_wrap, align_self, aspect_ratio),
            (width, height, min_width, min_height, max_width, max_height, grow, shrink, basis),
            (background, border_width, border_color, border_radius, opacity),
            (color, font_size, font_weight, font_family, line_height, text_align),
        )| Style {
            direction,
            justify,
            align,
            flex_wrap,
            align_self,
            aspect_ratio,
            gap,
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
            background,
            border_width,
            border_color,
            border_radius,
            opacity,
            color,
            font_size,
            font_weight,
            font_family,
            line_height,
            text_align,
            // The element renderer predates clipping, so it is no oracle for overflow,
            // and it predates cursors.
            overflow: None,
            cursor: None,
            transition_duration: None,
            transition_easing: None,
            // The element renderer predates position and inset, so it is no oracle for
            // them; the retained renderer maps both (`retained::layout::container_style`).
            position: None,
            inset: None,
            // `lined_style` draws these, so this strategy's draws, and the cases of every
            // property built on it alone, stay those of protocol v56.
            align_content: None,
            row_gap: None,
            column_gap: None,
        },
    )
}

/// `style()` with lines drawn more often than it draws them: wrapping half the time,
/// then a declared `align_content` and specific gaps.
fn lined_style() -> impl Strategy<Value = Style> {
    (
        style(),
        prop::option::weighted(0.5, Just(FlexWrap::Wrap)),
        prop::option::weighted(
            0.6,
            prop_oneof![
                Just(AlignContent::Start),
                Just(AlignContent::Center),
                Just(AlignContent::End),
                Just(AlignContent::Stretch),
                Just(AlignContent::SpaceBetween),
                Just(AlignContent::SpaceAround),
                Just(AlignContent::SpaceEvenly),
            ],
        ),
        prop::option::weighted(0.5, nonnegative(0..96)),
        prop::option::weighted(0.5, nonnegative(0..96)),
    )
        .prop_map(|(style, wrap, align_content, row_gap, column_gap)| Style {
            flex_wrap: wrap.or(style.flex_wrap),
            align_content,
            row_gap,
            column_gap,
            ..style
        })
}

fn props(style: impl Strategy<Value = Style>) -> impl Strategy<Value = Props> {
    (style, prop::bool::weighted(0.3), prop::bool::weighted(0.15)).prop_map(
        |(style, press, hidden)| Props {
            style: style.into(),
            press,
            hidden,
            ..Props::default()
        },
    )
}

/// One random action whose styles `style` draws.
fn action<S: Strategy<Value = Style> + 'static>(style: fn() -> S) -> impl Strategy<Value = Action> {
    let pick = || 0_usize..512;
    prop_oneof![
        6 => (0_u8..3, props(style()), prop::sample::select(&TEXTS[..]), prop::option::weighted(0.85, pick()))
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
    let mut next_id = tansy_core::FIRST_NODE_ID;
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

/// Runs `cases` random trees and batches whose styles `style` draws, from `seed`.
fn random_property<S: Strategy<Value = Style> + 'static>(
    style: fn() -> S,
    cases: u32,
    seed: u64,
) -> TestResult {
    // Debug builds of proptest's deeply nested style strategy need more than the default
    // 2 MiB test-thread stack while generating and shrinking values.
    let worker = std::thread::Builder::new()
        .stack_size(4 * REQUIRED_STACK_BYTES)
        .spawn(move || {
            let config = ProptestConfig {
                cases,
                rng_seed: proptest::test_runner::RngSeed::Fixed(seed),
                failure_persistence: None,
                ..ProptestConfig::default()
            };
            proptest::test_runner::TestRunner::new(config)
                .run(
                    &(
                        prop::collection::vec(action(style), 8..160),
                        prop::collection::vec(prop::collection::vec(action(style), 1..12), 1..8),
                    ),
                    |(mount, updates)| random_trees(&mount, &updates),
                )
                .map_err(|error| error.to_string())
        })?;
    worker.join().map_err(|_| "property worker panicked")??;
    Ok(())
}

#[::core::prelude::v1::test]
fn random_trees_and_batches_match_the_element_renderer() -> TestResult {
    random_property(style, 192, 0x7461_6e73_7967)
}

/// The same property with wrapping lines, `align_content` and specific gaps drawn often,
/// from its own seed, so the cases above stay those of protocol v56.
#[::core::prelude::v1::test]
fn random_trees_with_line_fields_match_the_element_renderer() -> TestResult {
    random_property(lined_style, 96, 0x6c69_6e65_7335)
}
