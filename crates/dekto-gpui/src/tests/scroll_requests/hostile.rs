//! What a bundle can make the renderer do with scroll requests: every target and state core
//! accepts, as many at once as a batch holds, and no more work than there are requests.
use super::super::random::Random;
use super::*;
use dekto_core::{ItemExtent, ListConfig, ListExtent};

#[gpui::test]
fn thousands_of_requests_below_a_long_chain_cost_the_chain_once(app: &mut TestAppContext) {
    const DEPTH: u64 = 200;
    const VIEWS: u64 = 5_000;
    const FIRST: u64 = MORE + DEPTH;
    let mut ops = Vec::new();
    let mut parent = 0;
    for node in MORE..FIRST {
        ops.extend([view(node, Props::default()), append(parent, node)]);
        parent = node;
    }
    for node in FIRST..FIRST + VIEWS {
        ops.extend([view(node, scroller(Scroll::Vertical)), append(parent, node)]);
    }
    let mut window = TestWindow::new(app, ops).unwrap();
    let requests = |animated| (FIRST..FIRST + VIEWS).map(move |node| to_end(node, animated));
    let bound = 2 * VIEWS + DEPTH + 1;
    for animated in [false, true] {
        // None has content, so none starts to travel.
        let before = window.counters();
        window.commit(requests(animated).collect()).unwrap();
        let work = (window.counters() - before).scroll_requests;
        assert_eq!(work, bound);
        assert_at_rest(&mut window);
    }

    // Hidden, they wait, and a frame that something else asks for stays as cheap. They
    // stay one request each however often a bundle repeats them.
    window.commit(vec![hide(MORE, true)]).unwrap();
    for _ in 0..3 {
        window.commit(requests(true).collect()).unwrap();
    }
    let (before, frames) = (window.counters(), window.frames());
    window.draw();
    let frames = window.frames() - frames;
    let work = (window.counters() - before).scroll_requests;
    assert_eq!(work, frames * (bound - 1));
    assert_eq!(window.step(16), 0, "waiting asks for no frame");
}

/// Scrollers in a scroller, in a row of a list and in a layer, and what random commits did
/// to them.
pub(in crate::tests) struct Scene {
    /// Views that can scroll, with how they scroll now.
    views: Vec<(u64, Scrolling)>,
    /// Everything that can be hidden, detached or resized, with its parent.
    pub(in crate::tests) nodes: Vec<(u64, u64)>,
    detached: std::collections::HashSet<u64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Scrolling {
    Along(Scroll),
    List,
}

impl Scrolling {
    /// Whether core accepts a request, and whether an animated one.
    fn accepts(self) -> (bool, bool) {
        let one_axis = matches!(self, Self::Along(Scroll::Vertical | Scroll::Horizontal));
        (one_axis || self == Self::List, one_axis)
    }
}

const ROWS_LIST: u64 = 65_601;

fn rows_extent() -> ListExtent {
    ListExtent::Fixed(ItemExtent::new(50.0).unwrap())
}

/// Declares list `node` again, with or without `stick_to_end`.
fn list_declaration(node: u64, stick_to_end: bool, extent: ListExtent) -> Op {
    let config = ListConfig {
        extent,
        stick_to_end,
        ..list()
    };
    patch(
        node,
        PropsPatch {
            list: Some(Box::new(Patch::Set(config))),
            ..PropsPatch::default()
        },
    )
}

impl Scene {
    pub(in crate::tests) fn new() -> (Self, Vec<Op>) {
        const OUTER: u64 = 65_600;
        const MODAL: u64 = 65_602;
        const FIRST_ROW: u64 = 65_610;
        const ROWS: u64 = 30;
        let config = ListConfig {
            extent: rows_extent(),
            ..list()
        };
        let mut ops = vec![
            view(OUTER, scroller(Scroll::Vertical)),
            append(0, OUTER),
            view(
                ROWS_LIST,
                Props {
                    list: Some(Box::new(config)),
                    ..styled(fixed(100.0, 100.0))
                },
            ),
            append(0, ROWS_LIST),
            view(MODAL, modal(true)),
            append(0, MODAL),
        ];
        let mut nodes = vec![(0, OUTER), (0, ROWS_LIST), (0, MODAL)];
        for row in FIRST_ROW..FIRST_ROW + ROWS {
            ops.extend([
                view(row, styled(fixed(100.0, 50.0))),
                append(ROWS_LIST, row),
            ]);
            nodes.push((ROWS_LIST, row));
        }
        let mut views = vec![(OUTER, Scrolling::Along(Scroll::Vertical))];
        let mut next = FIRST_ROW + ROWS;
        for parent in [OUTER, OUTER, FIRST_ROW, FIRST_ROW + 20, MODAL, 0] {
            ops.extend(scrolled(parent, next, next + 1));
            ops.extend([view(next + 2, control()), append(next + 1, next + 2)]);
            views.push((next, Scrolling::Along(Scroll::Vertical)));
            nodes.extend([(parent, next), (next, next + 1), (next + 1, next + 2)]);
            next += 3;
        }
        let scene = Self {
            views,
            nodes,
            detached: std::collections::HashSet::new(),
        };
        (scene, ops)
    }

    /// The next random batch: changes first, then at most one request per element.
    pub(in crate::tests) fn batch(&mut self, random: &mut Random) -> Vec<Op> {
        let mut ops = Vec::new();
        let mut asked = std::collections::BTreeSet::new();
        for _ in 0..=random.below(4) {
            let chosen = below(random, self.views.len());
            let (parent, node) = self.nodes[below(random, self.nodes.len())];
            match random.below(12) {
                0..5 => drop(asked.insert(chosen)),
                5 => ops.extend(self.turn(random, chosen)),
                6 => ops.push(hide(node, random.below(3) == 0)),
                7 => {
                    let height = f64::from(random.below(3)) * 400.0;
                    ops.push(resize(node, 100.0, height));
                }
                8 => {
                    if self.detached.remove(&node) {
                        ops.push(append(parent, node));
                    } else if random.below(3) == 0 {
                        self.detached.insert(node);
                        ops.push(remove(parent, node));
                    }
                }
                9 => ops.push(self.toggle_list(random, chosen)),
                10 => ops.push(focus(node, random.below(4) != 0)),
                _ => {
                    // Core takes both on a list and on a View of no or two axes.
                    let (view, scrolling) = self.views[chosen];
                    ops.push(super::stick::stick(view, random.below(4) != 0));
                    if scrolling == Scrolling::List {
                        ops.push(list_declaration(view, random.below(4) != 0, list().extent));
                    }
                    ops.push(list_declaration(
                        ROWS_LIST,
                        random.below(2) == 0,
                        rows_extent(),
                    ));
                    ops.push(super::at_end::watch(view, random.below(4) != 0));
                }
            }
        }
        for view in asked {
            let (node, scrolling) = self.views[view];
            let (accepted, may_travel) = scrolling.accepts();
            if accepted {
                let animated = random.below(2) == 0 && may_travel;
                ops.push(match random.below(3) {
                    0 => to_end(node, animated),
                    1 => to(node, 1_125_899_906_842_624.0, animated),
                    _ => to(node, f64::from(random.below(900)), animated),
                });
            }
        }
        // Rows with scrollers come and go.
        if random.below(8) == 0 {
            ops.push(to(ROWS_LIST, 1_000.0 * f64::from(random.below(2)), false));
        }
        ops
    }

    /// Gives a View that is no list other axes, mostly the vertical one.
    fn turn(&mut self, random: &mut Random, chosen: usize) -> Option<Op> {
        let (node, scrolling) = &mut self.views[chosen];
        let axis = [
            Scroll::None,
            Scroll::Horizontal,
            Scroll::Both,
            Scroll::Vertical,
            Scroll::Vertical,
            Scroll::Vertical,
        ][below(random, 6)];
        (*scrolling != Scrolling::List).then(|| {
            *scrolling = Scrolling::Along(axis);
            scroll_along(*node, axis)
        })
    }

    /// Turns a View into a list with its child as the only row, or back.
    fn toggle_list(&mut self, random: &mut Random, chosen: usize) -> Op {
        let (node, scrolling) = &mut self.views[chosen];
        let (config, axis) = if *scrolling == Scrolling::List {
            *scrolling = Scrolling::Along(Scroll::Vertical);
            (Patch::Reset, Patch::Set(Scroll::Vertical))
        } else {
            *scrolling = Scrolling::List;
            let config = ListConfig {
                stick_to_end: random.below(2) == 0,
                ..list()
            };
            (Patch::Set(config), Patch::Reset)
        };
        patch(
            *node,
            PropsPatch {
                list: Some(Box::new(config)),
                scroll: axis,
                ..PropsPatch::default()
            },
        )
    }

    fn offsets(&self, window: &mut TestWindow) -> Vec<Option<(f32, f32)>> {
        self.views
            .iter()
            .map(|&(node, _)| offsets(window, node))
            .collect()
    }
}

/// A random index into `length` items.
fn below(random: &mut Random, length: usize) -> usize {
    random.below(u32::try_from(length).unwrap()) as usize
}

#[gpui::test]
fn random_requests_come_through_every_frame_and_all_travel_ends(app: &mut TestAppContext) {
    for seed in 0..4 {
        let mut random = Random(0x7363_726f + seed);
        let (mut scene, ops) = Scene::new();
        let mut window = TestWindow::new(app, ops).unwrap();
        let mut moves = 0;
        for step in 0..600 {
            let ops = scene.batch(&mut random);
            let shown = format!("seed {seed}, step {step}: {ops:?}");
            let before = scene.offsets(&mut window);
            window.commit(ops).expect(&shown);
            for _ in 0..random.below(3) {
                window.step(u64::from(random.below(120)));
            }
            if random.below(4) == 0 {
                let delta = [-20.0, 15.0][below(&mut random, 2)];
                window.wheel(point(px(20.0), px(30.0)), delta);
            }
            let after = scene.offsets(&mut window);
            let on_content = |&(x, y): &(f32, f32)| x >= 0.0 && y >= 0.0;
            assert!(after.iter().flatten().all(on_content), "{shown}");
            moves += usize::from(before != after);
        }
        // What is left can only wait.
        window.step(250);
        window.step(250);
        assert_eq!(window.step(250), 0, "seed {seed}");
        assert!(moves > 50, "seed {seed}: only {moves} steps moved a View");
    }
}
