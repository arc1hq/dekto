//! Seeded random commits that focus, blur, hide, resize and scroll at once (CTL-1). JS
//! names any element it likes as the target, also one that layout has never placed: a row
//! far down a list, in a list inside a row, or in a popover that is not drawn. Every
//! commit and frame must come through, with at most one focus change per commit.
use super::super::commit_requests::{list, scroll};
use super::super::random::Random;
use super::*;
use dekto_core::{
    EstimatedItemExtent, IndexTarget, ListConfig, ListExtent, ScrollOffset, ScrollTarget,
};

const ROWS: u64 = 40;

/// The tree of the test, as the ops that build it and the elements to pick from.
#[derive(Default)]
struct Scene {
    next: u64,
    ops: Vec<Op>,
    /// Every element, focusable or not.
    nodes: Vec<u64>,
    lists: Vec<u64>,
    anchor: u64,
    blocking: u64,
    modal: u64,
}

impl Scene {
    fn add(&mut self, parent: u64, props: Props) -> u64 {
        let node = self.next;
        self.next += 1;
        self.ops.extend([view(node, props), append(parent, node)]);
        self.nodes.push(node);
        node
    }

    /// A 60-point list of [`ROWS`] focusable rows: 20 points high each, or `row` points if
    /// the list measures them.
    fn list(&mut self, parent: u64, measured: bool, row: f64) -> Vec<u64> {
        let extent = if measured {
            ListExtent::Estimated(EstimatedItemExtent::new(20.0).unwrap())
        } else {
            list().extent
        };
        let config = ListConfig { extent, ..list() };
        let props = Props {
            list: Some(Box::new(config)),
            focusable: true.into(),
            ..styled(sized(200.0, 60.0))
        };
        let node = self.add(parent, props);
        self.lists.push(node);
        let height = if measured { row } else { 20.0 };
        (0..ROWS)
            .map(|_| {
                self.add(
                    node,
                    Props {
                        focusable: true.into(),
                        ..styled(sized(200.0, height))
                    },
                )
            })
            .collect()
    }
}

fn scene() -> Scene {
    let mut scene = Scene {
        next: 65_536,
        ..Scene::default()
    };
    let anchor = scene.add(0, control());
    scene.anchor = anchor;
    for measured in [false, true] {
        let rows = scene.list(0, measured, 35.0);
        // Lists in a row that the outer list has not laid out.
        scene.list(rows[25], false, 20.0);
        scene.list(rows[26], true, 30.0);
        let scroller = scene.add(
            rows[27],
            Props {
                scroll: Scroll::Vertical,
                ..styled(sized(100.0, 15.0))
            },
        );
        scene.add(scroller, styled(sized(50.0, 200.0)));
        scene.add(scroller, control());
    }
    for navigation in [PopoverNavigation::None, PopoverNavigation::Tab] {
        let layer = Props {
            hidden: navigation == PopoverNavigation::Tab,
            ..popover(anchor, navigation)
        };
        let layer = scene.add(0, layer);
        scene.list(layer, false, 20.0);
        scene.list(layer, true, 30.0);
        scene.blocking = layer;
    }
    scene.modal = scene.add(0, modal(false));
    let modal = scene.modal;
    scene.list(modal, false, 20.0);
    scene.list(modal, true, 30.0);
    scene
}

fn resize(node: u64, height: f64) -> Op {
    patch(
        node,
        PropsPatch {
            style: Patch::Set(sized(200.0, height).into()),
            ..PropsPatch::default()
        },
    )
}

#[gpui::test]
fn random_requests_for_any_element_come_through_every_frame(app: &mut TestAppContext) {
    for seed in 0..4 {
        let mut random = Random(0x666f_6375 + seed);
        let mut scene = scene();
        let mut window = TestWindow::new(app, std::mem::take(&mut scene.ops)).unwrap();
        let pick = |random: &mut Random, from: &[u64]| {
            from[usize::try_from(random.below(u32::try_from(from.len()).unwrap())).unwrap()]
        };
        let mut focused = 0;
        for step in 0..300 {
            let mut ops = Vec::new();
            let mut scrolled = std::collections::HashSet::new();
            for _ in 0..=random.below(5) {
                let node = pick(&mut random, &scene.nodes);
                let target = pick(&mut random, &scene.lists);
                let kind = random.below(10);
                // Core takes one scroll request per list and batch.
                if kind >= 8 && !scrolled.insert(target) {
                    continue;
                }
                ops.push(match kind {
                    0..4 => focus(node, true),
                    4 => focus(node, false),
                    // Mostly shown, so most targets stay eligible.
                    5 => hide(node, random.below(5) == 0),
                    6 => resize(target, [0.0, 60.0, 90.0][random.below(3) as usize]),
                    7 => match random.below(3) {
                        0 => open_modal(scene.modal, random.below(3) == 0),
                        1 => hide(scene.blocking, random.below(3) != 0),
                        // Without its anchor the popover is not drawn.
                        _ => hide(scene.anchor, random.below(2) == 0),
                    },
                    8 => scroll(target, ScrollTarget::End, false),
                    _ if random.below(2) == 0 => {
                        let row = IndexTarget::new(random.below(40), 0.5, 0.0).unwrap();
                        scroll(target, ScrollTarget::Index(row), false)
                    }
                    _ => {
                        let offset = ScrollOffset::new(f64::from(random.below(900))).unwrap();
                        scroll(target, ScrollTarget::Offset(offset), false)
                    }
                });
            }
            let shown = format!("seed {seed}, step {step}: {ops:?}");
            window.commit(ops).unwrap();
            let events = window.focus_and_closes();
            let count = |kind: &str| {
                events
                    .iter()
                    .filter(|event| event.starts_with(kind))
                    .count()
            };
            assert!(
                count("blur") <= 1 && count("focus") <= 1,
                "{shown}: {events:?}"
            );
            focused += count("focus");
            // Half the time measured rows get another frame before the next commit.
            if random.below(2) == 0 {
                window.draw();
            }
        }
        assert!(focused > 100, "seed {seed}: only {focused} focus changes");
    }
}
