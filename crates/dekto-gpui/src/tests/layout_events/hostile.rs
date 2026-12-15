//! Random commits to nested scrollers, lists and layers: whatever they do, an element is
//! told only what it asked for, nothing twice, and in the end where it is.
use super::super::random::Random;
use super::super::scroll_requests::hostile::Scene;
use super::*;
use gpui::{point, px};
use std::collections::{HashMap, HashSet};

/// What a JS side that applies every event in order knows.
#[derive(Default)]
struct Listener {
    asking: HashSet<u64>,
    told: HashMap<u64, LayoutChange>,
}

impl Listener {
    fn hear(&mut self, events: &[Event], context: &str) {
        for event in events {
            let EventKind::LayoutChange(frame) = event.kind else {
                continue;
            };
            let node = event.node.get();
            assert!(self.asking.contains(&node), "{node} never asked: {context}");
            let last = self.told.insert(node, frame);
            assert_ne!(last, Some(frame), "{node} knows that: {context}");
        }
    }

    /// Asserts that every element that is painted and asks was told where it is.
    fn check(&self, window: &mut TestWindow, nodes: &[(u64, u64)], context: &str) -> usize {
        let mut seen = 0;
        for &(parent, node) in nodes {
            if !self.asking.contains(&node) {
                continue;
            }
            let (Some(bounds), true) = (window.painted(node), parent != 0) else {
                continue;
            };
            let Some(around) = window.painted(parent) else {
                continue;
            };
            seen += 1;
            let told = numbers(self.told.get(&node).copied().expect(context));
            let offset = window
                .read(|surface| surface.renderer.scroll_offset(id(parent)))
                .unwrap_or_default();
            let in_list = window.read_with(|surface, cx| {
                surface.tree(cx).get(id(parent)).is_some_and(|parent| {
                    crate::retained::props(parent).is_some_and(|props| props.list.is_some())
                })
            });
            let place = bounds.origin - around.origin + offset;
            let place = if in_list {
                point(px(0.0), px(0.0))
            } else {
                place
            };
            let drawn = [place.x, place.y, bounds.size.width, bounds.size.height];
            // Paint rounds the edges on screen, so it can be a device pixel off.
            let near = told
                .iter()
                .zip(drawn)
                .all(|(told, drawn)| (told - f64::from(f32::from(drawn))).abs() <= 1.0);
            assert!(near, "{node} is told {told:?} at {drawn:?}: {context}");
        }
        seen
    }
}

#[gpui::test]
fn random_commits_tell_each_element_what_it_lacks_and_nothing_twice(app: &mut TestAppContext) {
    for seed in 0..4 {
        let mut random = Random(0x6c61_796f + seed);
        let (mut scene, ops) = Scene::new();
        let mut window = TestWindow::new(app, ops).unwrap();
        let retired = Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = retired.clone();
        window.cx.update(|_, cx| {
            let core = window.entity.read(cx).core.clone();
            core.update(cx, |core, _| {
                core.retired = Box::new(move |nodes| record.borrow_mut().extend(nodes.to_vec()));
            });
        });
        let mut listener = Listener::default();
        let mut checked = 0;
        for step in 0..400 {
            let mut ops = scene.batch(&mut random);
            let mut toggled = HashSet::new();
            for _ in 0..random.below(4) {
                let index = random.below(u32::try_from(scene.nodes.len()).unwrap()) as usize;
                let (_, node) = scene.nodes[index];
                if toggled.insert(node) {
                    let asks = random.below(4) != 0;
                    ops.push(observe(node, asks));
                    if asks {
                        listener.asking.insert(node);
                    } else {
                        listener.asking.remove(&node);
                        listener.told.remove(&node);
                    }
                }
            }
            let context = format!("seed {seed}, step {step}: {ops:?}");
            window.commit(ops).expect(&context);
            for node in retired.take() {
                listener.told.remove(&node.get());
            }
            listener.hear(&window.take_events(), &context);
            if random.below(4) == 0 {
                let delta = [-20.0, 15.0][random.below(2) as usize];
                window.wheel((20.0, 30.0), delta);
            }
            for _ in 0..random.below(3) {
                window.step(u64::from(random.below(120)));
            }
            listener.hear(&window.take_events(), &context);
            if step % 20 == 19 {
                // Until the layers have moved in and the rows are measured.
                for _ in 0..4 {
                    window.step(300);
                }
                listener.hear(&window.take_events(), &context);
                checked += listener.check(&mut window, &scene.nodes, &context);
                let before = window.counters();
                window.draw();
                assert_eq!((window.counters() - before).layout_events, 0, "{context}");
            }
        }
        assert!(checked > 50, "seed {seed}: only {checked} frames checked");
    }
}
