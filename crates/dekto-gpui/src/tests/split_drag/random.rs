//! Splits by three ways to the same widths (spl-4): the sizes a split ends with depend on
//! the width it has, never on those it had before.
use super::super::commit_requests::list;
use super::super::random::Random;
use super::*;
use dekto_core::{ItemExtent, Length, ListConfig, ListExtent, Overscan, PaneState, SplitPriority};

const HOLDER: u64 = 65_900;

const LIST: u64 = 65_901;

const ROUNDS: u32 = 6;

/// How the window gets from one width to the next.
#[derive(Clone, Copy, Debug)]
enum Way {
    Jump,
    Steps,
    /// Through this other width.
    Through(f32),
}

/// One split of a scene, with its panes in child order.
struct Declared {
    split: u64,
    row: bool,
    panes: Vec<(u64, SplitPane)>,
}

struct Scene {
    ops: Vec<Op>,
    splits: Vec<Declared>,
}

fn filling(props: Props, height: f64) -> Props {
    let mut props = props;
    props.style = Style {
        width: Some(Length::Percent(number(100.0))),
        ..sized(0.0, height)
    }
    .into();
    props
}

fn points(random: &mut Random, bound: u32) -> f64 {
    f64::from(random.below(bound))
}

fn declaration(random: &mut Random) -> SplitPane {
    let min = points(random, 4) * 20.0;
    let max = (random.below(3) == 0).then(|| number(min + points(random, 200)));
    SplitPane {
        min: number(min),
        max,
        priority: SplitPriority::new(248 + u16::try_from(random.below(5)).expect("small"))
            .expect("a priority"),
        collapsible: random.below(3) == 0,
        default_size: (random.below(5) > 0).then(|| number(20.0 + points(random, 250))),
        default_collapsed: random.below(8) == 0,
    }
}

impl Scene {
    /// A split across the window with others in it, and a list of rows that are splits.
    fn new(random: &mut Random) -> Self {
        let root = filling(Props::default(), 600.0);
        let config = ListConfig {
            extent: ListExtent::Fixed(ItemExtent::new(60.0).expect("extent")),
            overscan: Some(Overscan::new(0.0).expect("overscan")),
            ..list()
        };
        let rows = Props {
            list: Some(Box::new(config)),
            ..filling(Props::default(), 200.0)
        };
        let mut scene = Self {
            ops: vec![
                view(HOLDER, root),
                append(0, HOLDER),
                view(LIST, rows),
                append(HOLDER, LIST),
            ],
            splits: Vec::new(),
        };
        let mut next = 70_000;
        scene.split(random, HOLDER, &mut next, 2);
        for _ in 0..2 {
            scene.split(random, LIST, &mut next, 1);
        }
        scene.ops = creates_first(scene.ops);
        scene
    }

    /// Adds a split to `parent`, with up to `depth` more in one of its panes.
    fn split(&mut self, random: &mut Random, parent: u64, next: &mut u64, depth: u32) {
        let split = *next;
        let count = 2 + u64::from(random.below(4));
        *next += 1 + count;
        self.ops.push(view(
            split,
            filling(super::split(Direction::Row, 0.0, 0.0), 60.0),
        ));
        self.ops.push(append(parent, split));
        let mut declared = Declared {
            split,
            row: true,
            panes: Vec::new(),
        };
        let holds = split + 1 + u64::from(random.below(4));
        for node in split + 1..=split + count {
            let declaration = declaration(random);
            let mut props = pane(0.0, 0.0, OPEN, false, false);
            props.hidden = random.below(8) == 0;
            let nested = node == holds && depth > 0;
            props.view = ViewDeclarations {
                split_pane: Some(declaration),
                ..ViewDeclarations::default()
            }
            .into();
            self.ops.extend([view(node, props), append(split, node)]);
            declared.panes.push((node, declaration));
            if nested {
                self.split(random, node, next, depth - 1);
            }
        }
        self.splits.push(declared);
    }
}

/// What a person or the app does between two widths.
#[derive(Debug)]
enum Act {
    Nothing,
    Size(u64, f64),
    Collapse(u64, bool),
    Hide(u64, bool),
    /// Presses the divider after this pane and moves it by these points.
    Drag(u64, f32),
}

fn act(random: &mut Random, splits: &[Declared]) -> Act {
    let split = &splits[random.below(u32::try_from(splits.len()).expect("few")) as usize];
    let pane = random.below(u32::try_from(split.panes.len()).expect("few")) as usize;
    let (pane, _) = split.panes[pane];
    let flag = random.below(2) == 0;
    match random.below(6) {
        0 => Act::Nothing,
        1 => Act::Size(pane, points(random, 300)),
        2 => Act::Collapse(pane, flag),
        3 => Act::Hide(pane, flag),
        _ => Act::Drag(
            pane,
            f32::from(u8::try_from(random.below(160)).expect("small")) - 80.0,
        ),
    }
}

impl Window {
    /// Draws the frames native asks for until it asks for none.
    fn rest(&mut self) {
        assert!((0..20).any(|_| self.step(0) == 0), "layout comes to rest");
    }

    fn widen(&mut self, from: f32, to: f32, way: Way) {
        let mut widths = Vec::new();
        match way {
            Way::Jump => {}
            Way::Steps => {
                let mut width = from;
                while (to - width).abs() > 1.0 {
                    width += (to - width).signum();
                    widths.push(width);
                }
            }
            Way::Through(other) => widths.push(other),
        }
        widths.push(to);
        for width in widths {
            self.cx.simulate_resize(size(px(width), px(600.0)));
            self.cx.run_until_parked();
        }
        self.rest();
    }

    fn perform(&mut self, act: &Act) -> TestResult {
        match *act {
            Act::Nothing => {}
            Act::Size(node, size) => self.commit(vec![request(node, Some(size), None)?])?,
            Act::Collapse(node, collapsed) => {
                self.commit(vec![request(node, None, Some(collapsed))?])?;
            }
            Act::Hide(node, hidden) => self.commit(vec![hide(node, hidden)])?,
            Act::Drag(node, distance) => {
                // A pane that shows nothing has no divider to press; the press then does
                // what it does anywhere else.
                if let Some(bounds) = self.painted(node) {
                    let at = (f32::from(bounds.right()), f32::from(bounds.top()) + 5.0);
                    self.press(at);
                    self.drag((at.0 + distance / 2.0, at.1));
                    self.drag((at.0 + distance, at.1));
                    self.release((at.0 + distance, at.1));
                }
            }
        }
        self.rest();
        Ok(())
    }

    /// Own and laid-out size and collapse of every pane of `splits`.
    fn states(&mut self, splits: &[Declared]) -> Vec<(u64, PaneState)> {
        self.read_with(|surface, cx| {
            let tree = surface.tree(cx);
            splits
                .iter()
                .flat_map(|split| &split.panes)
                .filter_map(|&(node, _)| Some((node, *tree.pane_state(id(node))?)))
                .collect()
        })
    }

    /// Checks that the panes of every split that shows have their own sizes, but for the
    /// lowest tiers, of which every one below the highest that gives way is at its limits.
    fn follows_the_rule(&mut self, splits: &[Declared], context: &str) {
        for split in splits {
            let Some(bounds) = self.painted(split.split) else {
                continue;
            };
            let mut shown = Vec::new();
            for &(node, declared) in &split.panes {
                let in_flow = self.read_with(|surface, cx| {
                    let tree = surface.tree(cx);
                    tree.get(id(node)).is_some_and(|node| {
                        !node.natively_concealed()
                            && !crate::retained::props(node).is_some_and(|props| props.hidden)
                    })
                });
                let state =
                    self.read_with(|surface, cx| surface.tree(cx).pane_state(id(node)).copied());
                if let (true, Some(state)) = (in_flow, state) {
                    let (min, max) = (
                        declared.min.get(),
                        declared.max.map_or(OPEN, dekto_core::NonNegative::get),
                    );
                    let size = state.size.expect("laid out").get();
                    let own = state.own.map_or(size, |own| own.get().max(min).min(max));
                    shown.push((declared.priority.get(), min, max, own, size));
                }
            }
            if shown.is_empty() || bounds.size.width <= px(0.0) {
                continue;
            }
            assert!(split.row);
            let gaps = f64::from(u32::try_from(shown.len() - 1).expect("few"));
            let room = f64::from(f32::from(bounds.size.width)) - gaps;
            let total: f64 = shown.iter().map(|pane| pane.4).sum();
            let own: f64 = shown.iter().map(|pane| pane.3).sum();
            let grows = room > own;
            let at_limit = |pane: &(u16, f64, f64, f64, f64)| {
                let limit = if grows { pane.2 } else { pane.1 };
                (pane.4 - limit).abs() < 0.05
            };
            let context = format!("{context}, split {}: {shown:?} in {room}", split.split);
            // The painted bounds are on whole pixels.
            assert!(
                (total - room).abs() < 0.55 || shown.iter().all(at_limit),
                "the panes fill the room: {context}"
            );
            let moved = shown
                .iter()
                .filter(|pane| (pane.4 - pane.3).abs() > 0.55)
                .map(|pane| pane.0)
                .max();
            for pane in shown.iter().filter(|pane| Some(pane.0) < moved) {
                assert!(at_limit(pane), "a lower tier gives way first: {context}");
            }
        }
    }
}

/// Three windows with the same splits go through the same widths, each in a way of its own,
/// and the same things are done in each between. They agree at every width.
fn same_sizes_by_every_way(seed: u64) -> TestResult {
    let mut random = Random(seed);
    let scene = Scene::new(&mut random);
    let mut apps = [(); 3].map(|()| TestAppContext::single());
    let mut windows = Vec::new();
    for app in &mut apps {
        windows.push(Window::new(app, scene.ops.clone())?);
    }
    let mut width = 800.0;
    for window in &mut windows {
        window.widen(width, width, Way::Jump);
    }
    for round in 0..ROUNDS {
        let to = 60.0 + f32::from(u16::try_from(random.below(900))?);
        let other = 1.0 + f32::from(u16::try_from(random.below(1600))?);
        let act = act(&mut random, &scene.splits);
        let mut first: Option<Vec<(u64, PaneState)>> = None;
        for (window, way) in windows
            .iter_mut()
            .zip([Way::Jump, Way::Steps, Way::Through(other)])
        {
            let context = format!("seed {seed}, round {round}, {width} to {to}, {way:?}");
            window.take_events();
            window.widen(width, to, way);
            assert!(window.snapshots().is_empty(), "a resize is told: {context}");
            window.follows_the_rule(&scene.splits, &context);
            let states = window.states(&scene.splits);
            if let Some(first) = &first {
                agree(first, &states, &context);
            }
            let context = format!("{context}, then {act:?}");
            window.perform(&act)?;
            window.follows_the_rule(&scene.splits, &context);
            first.get_or_insert(states);
        }
        width = to;
    }
    Ok(())
}

fn agree(first: &[(u64, PaneState)], other: &[(u64, PaneState)], context: &str) {
    assert_eq!(first.len(), other.len(), "{context}");
    for ((node, first), (_, other)) in first.iter().zip(other) {
        let close = |first: Option<dekto_core::NonNegative>,
                     other: Option<dekto_core::NonNegative>| {
            match (first, other) {
                (Some(first), Some(other)) => (first.get() - other.get()).abs() < 0.03,
                (first, other) => first == other,
            }
        };
        assert!(
            first.collapsed == other.collapsed
                && close(first.own, other.own)
                && close(first.size, other.size),
            "pane {node}: {first:?} against {other:?}: {context}"
        );
    }
}

#[test]
fn a_split_has_the_same_sizes_by_every_way_to_a_width() -> TestResult {
    for seed in 0..12 {
        same_sizes_by_every_way(seed)?;
    }
    Ok(())
}
