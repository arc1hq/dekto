//! Split resolution against real pinned Taffy in a GPUI headless executor window.
use super::*;
use crate::tests::fixtures::number;
use crate::tests::{OpenActive, batch, id};
use dekto_core::{
    Direction, Length, Op, Patch, PropsPatch, Split, SplitPane, SplitPaneRequest, SplitPriority,
};
use gpui::{IntoElement, TestAppContext, point, px, size};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn points(value: f64) -> Length {
    Length::Points(number(value))
}
fn create_view(value: u64, parent: u64, props: Props) -> Vec<Op> {
    vec![
        Op::Create {
            id: id(value),
            kind: Kind::View(props),
        },
        Op::Append {
            parent: id(parent),
            child: id(value),
        },
    ]
}
fn declaration(size: Option<f64>, priority: u16, min: f64, max: Option<f64>) -> Props {
    Props {
        view: dekto_core::ViewDeclarations {
            split_pane: Some(SplitPane {
                default_size: size.map(number),
                priority: SplitPriority::new(priority).unwrap(),
                min: number(min),
                max: max.map(number),
                ..SplitPane::default()
            }),
            ..dekto_core::ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}
#[derive(Default)]
struct Blank(std::rc::Rc<std::cell::RefCell<Option<Harness>>>);
impl gpui::Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let state = self.0.clone();
        gpui::canvas(
            move |_, window, _| {
                if let Some(harness) = state.borrow_mut().as_mut() {
                    harness.renderer.layout(
                        &mut harness.tree,
                        Bounds {
                            origin: point(px(0.0), px(0.0)),
                            size: size(px(1000.0), px(1000.0)),
                        },
                        window,
                    );
                }
            },
            |_, (), _, _| {},
        )
    }
}
struct Harness {
    tree: Tree,
    renderer: Renderer,
}
impl Harness {
    fn new(panes: Vec<Props>, direction: Direction, main: f64) -> Self {
        let mut tree = Tree::default();
        tree.add_root(id(0)).unwrap();
        let mut renderer = Renderer::new(&tree, id(0));
        let mut container = Props {
            view: dekto_core::ViewDeclarations {
                split: Some(Split {
                    direction,
                    ..Split::default()
                }),
                ..dekto_core::ViewDeclarations::default()
            }
            .into(),
            ..Props::default()
        };
        container.style.width = Some(points(if direction == Direction::Row {
            main
        } else {
            100.0
        }));
        container.style.height = Some(points(if direction == Direction::Row {
            100.0
        } else {
            main
        }));
        let mut ops = create_view(65536, 0, container);
        for (index, props) in panes.into_iter().enumerate() {
            ops.extend(create_view(
                65537 + u64::try_from(index).unwrap(),
                65536,
                props,
            ));
        }
        let changes = tree.apply(batch(ops)).unwrap();
        renderer.apply(&tree, &changes);
        Self { tree, renderer }
    }
    fn apply(&mut self, ops: Vec<Op>) {
        let changes = self.tree.apply(batch(ops)).unwrap();
        self.renderer.apply(&self.tree, &changes);
    }
    fn frame(&mut self, cx: &mut gpui::VisualTestContext, view: &gpui::Entity<Blank>) {
        let placeholder = Harness::new(Vec::new(), Direction::Row, 0.0);
        let harness = std::mem::replace(self, placeholder);
        let shared = cx.update(|_, cx| view.read(cx).0.clone());
        *shared.borrow_mut() = Some(harness);
        cx.update(|window, cx| {
            view.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        *self = shared.borrow_mut().take().unwrap();
    }
    fn size(&self, value: u64) -> f64 {
        self.tree.pane_state(id(value)).unwrap().size.unwrap().get()
    }
    fn resize(&mut self, main: f64) {
        self.apply(vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                style: Patch::Set(
                    Style {
                        width: Some(points(main)),
                        height: Some(points(100.0)),
                        ..Style::default()
                    }
                    .into(),
                ),
                ..PropsPatch::default()
            },
        }]);
    }
}
fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 0.02, "{actual} != {expected}");
}

#[test]
fn unresolved_shares_and_defaults_with_both_axes() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    for direction in [Direction::Row, Direction::Column] {
        let mut harness = Harness::new(
            vec![
                declaration(Some(100.0), 250, 0.0, None),
                Props::default(),
                Props::default(),
            ],
            direction,
            502.0,
        );
        harness.frame(cx, &view);
        close(harness.size(65537), 100.0);
        close(harness.size(65538), 200.0);
        close(harness.size(65539), 200.0);
        assert_eq!(harness.renderer.counters.split_computes, 0);
    }
}

#[test]
fn lowest_tier_resizes_proportionally_and_steady_frames_write_nothing() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut harness = Harness::new(
        vec![
            declaration(Some(100.0), 100, 0.0, None),
            declaration(Some(200.0), 100, 0.0, None),
            declaration(Some(100.0), 300, 0.0, None),
        ],
        Direction::Row,
        402.0,
    );
    harness.frame(cx, &view);
    harness.resize(702.0);
    harness.frame(cx, &view);
    close(harness.size(65537), 200.0);
    close(harness.size(65538), 400.0);
    close(harness.size(65539), 100.0);
    harness.resize(252.0);
    harness.frame(cx, &view);
    close(harness.size(65537), 50.0);
    close(harness.size(65538), 100.0);
    close(harness.size(65539), 100.0);
    let counters = harness.renderer.counters;
    let generation = harness.renderer.layout.generation();
    harness.frame(cx, &view);
    let delta = harness.renderer.counters - counters;
    assert_eq!(delta.styled, 0);
    assert_eq!(delta.layout_writes, 0);
    assert_eq!(delta.split_computes, 0);
    assert_eq!(harness.renderer.layout.generation(), generation);
}

/// desk-22: the chat's sidebar went 220, 160, 274.5 as its window was narrowed and widened.
/// With `NSSplitViewItem`'s sidebar priority, 260 against the other pane's 250, it keeps its
/// width, as an `NSSplitViewController`'s does (hue-10's offscreen probe).
#[test]
fn a_sidebar_that_holds_keeps_its_width_as_the_window_narrows_and_widens() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut widths = |priority: u16| {
        let mut harness = Harness::new(
            vec![
                declaration(Some(220.0), priority, 160.0, Some(360.0)),
                declaration(None, 250, 320.0, None),
            ],
            Direction::Row,
            960.0,
        );
        harness.frame(cx, &view);
        [560.0, 960.0, 700.0, 1100.0].map(|window| {
            harness.resize(window);
            harness.frame(cx, &view);
            harness.size(65537)
        })
    };
    let mut check = |priority, expected: [f64; 4]| {
        let widths = widths(priority);
        let near = |(actual, expected): (f64, f64)| (actual - expected).abs() < 0.25;
        assert!(widths.into_iter().zip(expected).all(near), "{widths:?}");
    };
    check(260, [220.0; 4]);
    // Equal priorities share each change in proportion to the panes' own sizes, 220 and 739,
    // as NSSplitView does (spl-4's offscreen probe): 960 points give it 220 again.
    check(250, [160.0, 220.0, 160.4, 252.1]);
}

#[test]
fn promotion_at_minimum_uses_one_extra_compute() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut harness = Harness::new(
        vec![
            declaration(Some(200.0), 100, 150.0, None),
            declaration(Some(200.0), 300, 0.0, None),
        ],
        Direction::Row,
        401.0,
    );
    harness.frame(cx, &view);
    let before = harness.renderer.counters.split_computes;
    harness.resize(251.0);
    harness.frame(cx, &view);
    close(harness.size(65537), 150.0);
    close(harness.size(65538), 100.0);
    assert_eq!(harness.renderer.counters.split_computes - before, 1);
}

#[test]
fn every_tier_at_its_limit_resolves_in_one_extra_compute() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut harness = Harness::new(
        (1..=8)
            .map(|priority| declaration(Some(100.0), priority, 10.0, Some(110.0)))
            .collect(),
        Direction::Row,
        807.0,
    );
    harness.frame(cx, &view);
    for (room, computes, expected) in [
        (880.0, 1, [110.0; 8]),
        // The last tier gives way here too.
        (80.0, 0, [10.0; 8]),
        // Five points more than tiers 6 to 8 and the limits of the others take.
        (
            355.0,
            1,
            [10.0, 10.0, 10.0, 10.0, 15.0, 100.0, 100.0, 100.0],
        ),
    ] {
        harness.resize(room + 7.0);
        let before = harness.renderer.counters.split_computes;
        harness.frame(cx, &view);
        let sizes = (65537..65545).map(|value| harness.size(value));
        for (size, expected) in sizes.zip(expected) {
            close(size, expected);
        }
        assert_eq!(harness.renderer.counters.split_computes - before, computes);
    }
}

/// How many splits `chain` nests.
const DEPTH: u64 = 8;

/// A split 601 points wide with another in its second pane, and so on. Each looks at its own
/// size while the one around it has yet to give it more, so they settle one after another,
/// each with its first pane at the most it may have. Returns the sizes the panes end with,
/// first and second, from the outermost split on.
fn chain() -> (Harness, Vec<[f64; 2]>) {
    let nested = |size: f64| {
        let mut pane = declaration(Some(size), 200, 0.0, None);
        pane.split = Some(Split::default());
        pane
    };
    // The second pane of each split is as long as the next one's panes and divider together.
    let second = |depth: u64| 10.0 + 21.0 * f64::from(u32::try_from(DEPTH - 1 - depth).unwrap());
    let first = || declaration(Some(20.0), 100, 0.0, Some(25.0));
    let mut harness = Harness::new(vec![first(), nested(second(0))], Direction::Row, 601.0);
    let mut room = 600.0;
    let mut expected = Vec::new();
    for depth in 0..DEPTH {
        expected.push([25.0, room - 25.0]);
        room -= 26.0;
        if depth > 0 {
            let parent = 65536 + 2 * depth;
            let inner = [first(), nested(second(depth))];
            harness.apply(
                (parent + 1..)
                    .zip(inner)
                    .flat_map(|(value, props)| create_view(value, parent, props))
                    .collect(),
            );
        }
    }
    (harness, expected)
}

impl Harness {
    /// The sizes of the two panes of each split that `chain` nests.
    fn chained(&self) -> Vec<[f64; 2]> {
        (0..DEPTH)
            .map(|depth| [65537, 65538].map(|value| self.size(value + 2 * depth)))
            .collect()
    }
}

fn all_close(actual: &[[f64; 2]], expected: &[[f64; 2]]) {
    assert_eq!(actual.len(), expected.len());
    for (&actual, &expected) in actual.iter().flatten().zip(expected.iter().flatten()) {
        close(actual, expected);
    }
}

#[test]
fn nested_splits_obey_a_global_budget_and_continue_next_frame() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let (mut harness, expected) = chain();
    for computes in [3, 3, 2, 0] {
        let before = harness.renderer.counters.split_computes;
        harness.frame(cx, &view);
        assert_eq!(harness.renderer.counters.split_computes - before, computes);
    }
    all_close(&harness.chained(), &expected);
}

#[test]
fn a_command_holds_in_a_split_that_continues_next_frame() -> TestResult {
    for restyled in [false, true] {
        let mut app = TestAppContext::single();
        let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
        let (mut harness, mut expected) = chain();
        // The innermost split settles in the third frame. Its first pane, which gives way
        // before the second, has the size it was given all the same.
        let innermost = 65535 + 2 * DEPTH;
        harness.apply(vec![Op::SetSplitPane(SplitPaneRequest::new(
            id(innermost),
            Some(number(5.0)),
            None,
        )?)]);
        for red in 1..4 {
            harness.frame(cx, &view);
            if restyled {
                // Any commit that restyles has every split look at its panes again.
                harness.apply(vec![recolor(red)]);
            }
        }
        for _ in 0..6 {
            harness.frame(cx, &view);
        }
        let last = expected.last_mut().unwrap();
        *last = [5.0, last[0] + last[1] - 5.0];
        let last = *last;
        all_close(&harness.chained(), &expected);
        // Both keep what they have now, not what they had while the splits around theirs
        // were still to give it more room.
        for (pane, size) in (innermost..).zip(last) {
            let own = harness.tree.pane_state(id(pane)).unwrap().own.unwrap();
            close(own.get(), size);
        }
    }
    Ok(())
}

/// Fills the outermost split with another colour, which moves nothing.
fn recolor(red: u8) -> Op {
    let fill = dekto_core::Color {
        r: red,
        g: 0,
        b: 0,
        a: 255,
    };
    Op::Patch {
        id: id(65536),
        props: PropsPatch {
            style: Patch::Set(
                Style {
                    width: Some(points(601.0)),
                    height: Some(points(100.0)),
                    background: Some(fill.into()),
                    ..Style::default()
                }
                .into(),
            ),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn command_pins_size_and_concealment_preserves_return_size_and_focus() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut harness = Harness::new(
        vec![
            declaration(Some(200.0), 250, 0.0, None),
            declaration(Some(200.0), 250, 0.0, None),
        ],
        Direction::Row,
        401.0,
    );
    harness.frame(cx, &view);
    harness.apply(vec![Op::SetSplitPane(SplitPaneRequest::new(
        id(65537),
        Some(number(100.0)),
        None,
    )?)]);
    harness.frame(cx, &view);
    close(harness.size(65537), 100.0);
    close(harness.size(65538), 300.0);
    harness.apply(create_view(
        65539,
        65537,
        Props {
            focusable: true.into(),
            ..Props::default()
        },
    ));
    harness
        .renderer
        .change_focus(&harness.tree, Some(id(65539)), true);
    assert_eq!(harness.renderer.focus.target, Some(id(65539)));
    harness.apply(vec![Op::SetSplitPane(SplitPaneRequest::new(
        id(65537),
        None,
        Some(true),
    )?)]);
    harness.frame(cx, &view);
    close(harness.size(65537), 100.0);
    close(harness.size(65538), 401.0);
    assert!(harness.renderer.focus.target.is_none());
    assert!(!harness.renderer.shown(&harness.tree, id(65537)));
    let parent = harness.renderer.nodes.slot(id(65536)).unwrap();
    assert_eq!(harness.renderer.nodes.get(parent).children.len(), 1);
    harness.apply(vec![Op::SetSplitPane(SplitPaneRequest::new(
        id(65537),
        None,
        Some(false),
    )?)]);
    harness.frame(cx, &view);
    close(harness.size(65537), 100.0);
    close(harness.size(65538), 300.0);
    for hidden in [true, false] {
        harness.apply(vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                hidden: Patch::Set(hidden),
                ..PropsPatch::default()
            },
        }]);
        harness.frame(cx, &view);
        close(harness.size(65537), 100.0);
        close(harness.size(65538), if hidden { 401.0 } else { 300.0 });
    }
    Ok(())
}

#[test]
fn nested_splits_converge_in_the_same_compute() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut nested = declaration(Some(200.0), 250, 0.0, None);
    nested.split = Some(Split::default());
    let mut harness = Harness::new(
        vec![nested, declaration(Some(200.0), 250, 0.0, None)],
        Direction::Row,
        401.0,
    );
    harness.apply(
        [
            create_view(65539, 65537, Props::default()),
            create_view(65540, 65537, Props::default()),
        ]
        .concat(),
    );
    harness.frame(cx, &view);
    close(harness.size(65539), 99.5);
    harness.resize(801.0);
    harness.frame(cx, &view);
    close(harness.size(65537), 400.0);
    close(harness.size(65539), 199.5);
    close(harness.size(65540), 199.5);
    assert_eq!(harness.renderer.counters.split_computes, 0);
}

#[test]
fn overrides_main_styles_but_preserves_cross_axis_and_ignores_absolute_overlays() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut pane = declaration(Some(100.0), 250, 0.0, None);
    pane.style.width = Some(points(999.0));
    pane.style.height = Some(points(30.0));
    pane.style.margin = Some(crate::tests::support::margins(
        [dekto_core::Finite::new(10.0).unwrap(); 4],
    ));
    let mut overlay = Props::default();
    overlay.style.position = Some(dekto_core::Position::Absolute);
    overlay.style.width = Some(points(50.0));
    let mut harness = Harness::new(
        vec![pane, declaration(Some(100.0), 250, 0.0, None), overlay],
        Direction::Row,
        201.0,
    );
    harness.frame(cx, &view);
    close(harness.size(65537), 100.0);
    close(harness.size(65538), 100.0);
    assert!(harness.tree.pane_state(id(65539)).is_none());
    let pane = harness.renderer.nodes.slot(id(65537)).unwrap();
    let box_ = harness
        .renderer
        .layout
        .placement(harness.renderer.nodes.get(pane).layout);
    close(f64::from(box_.x / 2.0), 0.0);
    close(f64::from(box_.height / 2.0), 30.0);
    close(f64::from(box_.y / 2.0), 10.0);
}

#[test]
fn request_clamps_and_reset_restores_ordinary_children_without_losing_state() -> TestResult {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let mut harness = Harness::new(
        vec![
            declaration(Some(100.0), 250, 50.0, Some(150.0)),
            declaration(Some(100.0), 250, 0.0, None),
        ],
        Direction::Row,
        201.0,
    );
    harness.frame(cx, &view);
    harness.apply(vec![Op::SetSplitPane(SplitPaneRequest::new(
        id(65537),
        Some(number(1000.0)),
        None,
    )?)]);
    harness.frame(cx, &view);
    close(harness.size(65537), 150.0);
    close(harness.size(65538), 50.0);
    harness.apply(vec![Op::SetSplitPane(SplitPaneRequest::new(
        id(65537),
        None,
        Some(true),
    )?)]);
    harness.frame(cx, &view);
    let patch = PropsPatch {
        view: dekto_core::ViewPatch {
            split: Patch::Reset,
            ..dekto_core::ViewPatch::default()
        }
        .into(),
        ..PropsPatch::default()
    };
    harness.apply(vec![Op::Patch {
        id: id(65536),
        props: patch,
    }]);
    harness.frame(cx, &view);
    assert!(harness.renderer.splits.containers.is_empty());
    assert!(harness.renderer.splits.split_layouts.is_empty());
    assert!(harness.renderer.shown(&harness.tree, id(65537)));
    assert!(harness.tree.pane_state(id(65537)).unwrap().collapsed);
    close(harness.size(65537), 150.0);
    Ok(())
}

#[test]
fn the_compute_budget_is_shared_with_paint_time_layout_retries() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_active_window_view(|_, _| Blank::default());
    let (mut harness, _) = chain();
    harness.frame(cx, &view);
    harness.renderer.queue_measurement_retry();
    harness.frame(cx, &view);
    assert_eq!(harness.renderer.counters.split_computes, 3);
    harness.frame(cx, &view);
    assert_eq!(harness.renderer.counters.split_computes, 6);
}
