//! `stick_to_end`, `at_end_change` and scroll requests at random against a model that is
//! small enough to be read beside the table in `scroll-view.md`.
use super::super::random::Random;
use super::at_end::{answers, watch};
use super::stick::{grow, stick, wheel};
use super::*;

/// An animated request on its way.
struct Travel {
    from: f64,
    /// `None` for the end.
    to: Option<f64>,
    milliseconds: u32,
}

/// One View, as the rules say it must be after each frame. Distances are in points.
struct Model {
    content: f64,
    viewport: f64,
    offset: f64,
    declares: bool,
    following: bool,
    travel: Option<Travel>,
    /// What JS last heard, or takes to be so; `None` without `at_end_change`.
    told: Option<bool>,
    news: Vec<bool>,
}

impl Model {
    fn end(&self) -> f64 {
        (self.content - self.viewport).max(0.0)
    }

    fn near_end(&self) -> bool {
        self.end() - self.offset <= 1.0
    }

    /// The person moves the View by `by` points, towards the end if that is positive.
    fn wheel(&mut self, by: f64) {
        let before = self.offset;
        self.offset = (before + by).clamp(0.0, self.end());
        if self.offset < before {
            self.following = false;
        } else if self.offset > before {
            self.following = self.near_end();
        } else {
            return;
        }
        self.travel = None;
    }

    /// Starts a request, after the frame's layout.
    fn request(&mut self, to: Option<f64>, animated: bool) {
        self.travel = None;
        let destination = to.unwrap_or(f64::INFINITY).min(self.end());
        let there = (destination - self.offset).abs() <= 0.0;
        if animated && !there {
            self.travel = Some(Travel {
                from: self.offset,
                to,
                milliseconds: 0,
            });
        } else {
            self.offset = destination;
            self.following = self.near_end();
        }
    }

    fn pass(&mut self, milliseconds: u32) {
        if let Some(travel) = &mut self.travel {
            travel.milliseconds += milliseconds;
        }
    }

    /// Lays the View out: a travel goes on, and a View that follows is at its end.
    fn layout(&mut self) {
        self.offset = self.offset.min(self.end());
        if let Some(travel) = &self.travel {
            let destination = travel.to.unwrap_or(f64::INFINITY).min(self.end());
            let left = (1.0 - f64::from(travel.milliseconds) / 250.0).max(0.0);
            let on_the_way = travel.from + (destination - travel.from) * (1.0 - left.powi(5));
            // It may have started beyond the end there is now.
            self.offset = on_the_way.min(self.end());
            if travel.milliseconds >= 250 {
                self.offset = destination;
                self.following = self.near_end();
                self.travel = None;
            }
        }
        self.follow();
    }

    fn follow(&mut self) {
        if self.declares && self.following && self.travel.is_none() {
            self.offset = self.end();
        }
    }

    /// Tells JS, once the frame is drawn.
    fn judge(&mut self) {
        let at_end = self.near_end();
        if self.told.is_some_and(|told| told != at_end) {
            self.told = Some(at_end);
            self.news.push(at_end);
        }
    }
}

/// Quarters of a point up to `points`, which both sides add without rounding.
fn quarters(random: &mut Random, points: u32) -> f64 {
    f64::from(random.below(points * 4)) / 4.0
}

/// A size below `points`. Layout rounds sizes to pixels, so each is whole.
fn whole(random: &mut Random, points: u32) -> f64 {
    f64::from(random.below(points))
}

/// One thing that happens to the View and its model. Each draws one frame.
fn act(window: &mut TestWindow, model: &mut Model, random: &mut Random) -> String {
    let choice = random.below(16);
    match choice {
        0..5 => {
            let reach = [1, 4, 60, 900][random.below(4) as usize];
            let mut by = quarters(random, reach);
            if random.below(2) == 0 {
                by = -by;
            }
            wheel(window, -crate::style::number(by));
            model.wheel(by);
            model.layout();
            model.judge();
            return format!("wheel {by}");
        }
        5..8 => {
            model.content = (model.content + whole(random, 300) - 120.0).max(0.0);
            grow(window, model.content);
        }
        8 => {
            model.viewport = 40.0 + whole(random, 120);
            window
                .commit(vec![resize(VIEW, 100.0, model.viewport)])
                .unwrap();
        }
        9..12 => {
            let target = match random.below(4) {
                0 => Some(quarters(random, 1_200)),
                // Around the last point.
                1 => Some((model.end() - quarters(random, 2)).max(0.0)),
                _ => None,
            };
            let animated = random.below(2) == 0;
            let request = match target {
                Some(offset) => to(VIEW, offset, animated),
                None => to_end(VIEW, animated),
            };
            model.content += whole(random, 40);
            window
                .commit(vec![resize(CONTENT, 100.0, model.content), request])
                .unwrap();
            // The layout comes first: a View that follows is at its new end already.
            model.layout();
            model.request(target, animated);
            model.follow();
            model.judge();
            return format!("request {target:?} {animated}, content {}", model.content);
        }
        12 => {
            let declares = random.below(3) != 0;
            if declares && !model.declares {
                model.following = model.near_end();
            }
            model.declares = declares;
            window.commit(vec![stick(VIEW, declares)]).unwrap();
        }
        13 => {
            let watches = random.below(4) != 0;
            model.told = watches.then(|| model.told.unwrap_or(true));
            window.commit(vec![watch(VIEW, watches)]).unwrap();
        }
        _ => {
            let milliseconds = random.below(130);
            window.wake(u64::from(milliseconds));
            window.draw();
            model.pass(milliseconds);
        }
    }
    model.layout();
    model.judge();
    format!("choice {choice}, content {}", model.content)
}

#[gpui::test]
fn random_moves_changes_and_requests_do_what_the_rules_say(app: &mut TestAppContext) {
    for seed in 0..6 {
        let mut random = Random(0x7374_6963 + seed);
        let mut model = Model {
            content: 1_000.0,
            viewport: 100.0,
            offset: 900.0,
            declares: true,
            following: true,
            travel: None,
            told: Some(true),
            news: Vec::new(),
        };
        let mut ops = scrolled(0, VIEW, CONTENT);
        ops.extend([stick(VIEW, true), watch(VIEW, true)]);
        let mut window = TestWindow::new(app, ops).unwrap();
        let (mut followed, mut free, mut posted) = (0, 0, 0);
        for step in 0..700 {
            let action = act(&mut window, &mut model, &mut random);
            let (_, offset) = offsets(&mut window, VIEW).unwrap();
            assert!(
                (f64::from(offset) - model.offset).abs() < 0.01,
                "seed {seed}, step {step}, {action}: at {offset}, not {}",
                model.offset
            );
            let told: Vec<_> = answers(&window).into_iter().map(|(_, at)| at).collect();
            let news = std::mem::take(&mut model.news);
            assert_eq!(told, news, "seed {seed}, step {step}, {action}");
            posted += news.len();
            if model.declares && model.end() > 0.0 {
                followed += usize::from(model.following);
                free += usize::from(!model.following);
            }
        }
        assert!(
            followed > 80 && free > 80 && posted > 40,
            "seed {seed}: {followed} followed, {free} free, {posted} posted"
        );
    }
}
