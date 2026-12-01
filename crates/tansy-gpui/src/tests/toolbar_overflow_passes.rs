//! Toolbar overflow's passes (tb-2): what each frame computes, when a bar decides at
//! all, how the probe and the alone-measured widths keep decisions exact after a
//! commit, the shared `MAX_TOOLBAR_PASSES` budget and its continuation frame, freezing,
//! the inert placements, and the trigger limitation of animated sizes. Bars are built
//! with [`super::toolbar_overflow`]'s harness in GPUI's scale-1 test window.
use super::toolbar_overflow::{
    BAR, CHILD, Child, Window, bar, bar_of, bar_style, bar_with, child_props, declaring, number,
    restyle, rigid,
};
use super::{fixtures::*, *};
use gpui::TestAppContext;
use tansy_core::{
    Direction, FlexWrap, Position, Toolbar, ToolbarPriority, TransitionDuration, TransitionEasing,
};

/// The extra computes toolbar decisions spent since the window opened.
fn computes(window: &mut Window) -> u64 {
    window.counters().toolbar_computes
}

/// Five 50-point items and a 38-point button (see `toolbar_overflow::five`).
fn five() -> Vec<Op> {
    bar(&[
        Child::Item(50.0),
        Child::Item(50.0),
        Child::Item(50.0),
        Child::Item(50.0),
        Child::Item(50.0),
        Child::Button(38.0),
    ])
}

/// An unrelated View appended under the root: a commit with a live change elsewhere.
fn elsewhere(node: u64) -> Vec<Op> {
    vec![view(node, styled(sized(10.0, 10.0))), append(0, node)]
}

#[test]
fn a_bar_that_fits_and_a_resize_that_changes_nothing_cost_no_extra_compute() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 400.0, five())?;
    assert_eq!(computes(&mut window), 0);
    // A commit makes the bar stale; it fits, so it settles on the base compute.
    window.commit(elsewhere(70_000))?;
    assert_eq!(computes(&mut window), 0);
    window.resize(300.0);
    assert_eq!(computes(&mut window), 0);
    // One compute applies each change of the hidden set, none within a step.
    for (width, total) in [(281.0, 1), (280.0, 1), (270.0, 1), (269.0, 2), (268.0, 2)] {
        window.resize(width);
        assert_eq!(computes(&mut window), total, "at {width} points");
    }
    Ok(())
}

#[test]
fn a_commit_on_a_crowded_bar_probes_and_decides_in_its_own_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, five())?;
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    let before = computes(&mut window);
    window.commit(elsewhere(70_000))?;
    // A probe and the final state, which is unchanged.
    assert_eq!(computes(&mut window) - before, 2);
    assert_eq!(window.hidden(), [4]);
    Ok(())
}

/// The Text inside a text item `node` and its raw content, created after the bar.
fn label_nodes(node: u64) -> (u64, u64) {
    let text = 71_000 + 2 * (node - CHILD);
    (text, text + 1)
}

/// A bar of `children`, where `Some(label)` is a standard item showing `label` at
/// 10 points (6 points a glyph in GPUI's test shaper) and `None` is the 38-point
/// button, after an optional rigid leading `fixed` child.
fn labelled(fixed: Option<f64>, children: &[Option<&str>]) -> Vec<Op> {
    let mut props = Vec::new();
    props.extend(fixed.map(|width| child_props(Child::Fixed(width))));
    for child in children {
        props.push(match child {
            Some(_) => declaring(
                Some(Toolbar::Item {
                    priority: ToolbarPriority::Standard,
                }),
                Style {
                    direction: Some(Direction::Row),
                    shrink: Some(number(0.0)),
                    height: Some(points(30.0)),
                    ..Style::default()
                },
            ),
            None => child_props(Child::Button(38.0)),
        });
    }
    let mut ops = bar_of(bar_style(), props);
    let first = CHILD + u64::from(fixed.is_some());
    for (node, child) in (first..).zip(children) {
        if let Some(label) = child {
            let (text_node, content) = label_nodes(node);
            ops.extend([
                text(
                    text_node,
                    styled(Style {
                        font_size: Some(number(10.0)),
                        ..Style::default()
                    }),
                ),
                raw(content, label),
                append(text_node, content),
                append(node, text_node),
            ]);
        }
    }
    ops
}

fn relabel(node: u64, label: &str) -> Op {
    Op::Text {
        id: id(label_nodes(node).1),
        text: label.into(),
    }
}

#[test]
fn a_concealed_label_that_shrinks_returns_in_the_commit_frame_through_a_probe() -> TestResult {
    let mut app = TestAppContext::single();
    // 30, 30 and 60 points need 136 together and 114 without the last.
    let mut window = Window::new(
        &mut app,
        120.0,
        labelled(
            None,
            &[Some("AAAAA"), Some("AAAAA"), Some("AAAAAAAAAA"), None],
        ),
    )?;
    assert_eq!(window.hidden(), [2]);
    let before = computes(&mut window);
    window.commit(vec![relabel(CHILD + 2, "AA")])?;
    assert_eq!(window.hidden(), [3]);
    assert_eq!(window.bounds(CHILD + 2)?.size.width, gpui::px(12.0));
    assert_eq!(computes(&mut window) - before, 2);
    // Back to its old width it conceals again: the row overflows without a probe.
    window.commit(vec![relabel(CHILD + 2, "AAAAAAAAAA")])?;
    assert_eq!(window.hidden(), [2]);
    Ok(())
}

#[test]
fn a_concealed_member_is_measured_alone_with_the_label_its_commit_gave_it() -> TestResult {
    let mut app = TestAppContext::single();
    // A 50-point title, then 30, 30 and 60 points: 194 for all, 172 without the last.
    let mut window = Window::new(
        &mut app,
        180.0,
        labelled(
            Some(50.0),
            &[Some("AAAAA"), Some("AAAAA"), Some("AAAAAAAAAA"), None],
        ),
    )?;
    assert_eq!(window.hidden(), [3]);
    // The title grows, so the row overflows and M comes from the base compute with no
    // probe; the concealed item's new 12-point label is measured alone. Its old
    // 60 points would hide two items.
    let before = computes(&mut window);
    window.commit(vec![restyle(CHILD, rigid(70.0)), relabel(CHILD + 3, "AA")])?;
    assert_eq!(window.hidden(), [4]);
    assert_eq!(computes(&mut window) - before, 1);
    Ok(())
}

#[test]
fn growing_or_shrinking_a_fixed_child_re_decides_in_its_commit_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        220.0,
        bar(&[
            Child::Fixed(50.0),
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Button(38.0),
        ]),
    )?;
    assert_eq!(window.hidden(), [3]);
    let before = computes(&mut window);
    window.commit(vec![restyle(CHILD, rigid(120.0))])?;
    assert_eq!(window.hidden(), [1, 2, 3]);
    assert_eq!(computes(&mut window) - before, 1);
    let before = computes(&mut window);
    window.commit(vec![restyle(CHILD, rigid(50.0))])?;
    assert_eq!(window.hidden(), [3]);
    assert_eq!(computes(&mut window) - before, 2);
    Ok(())
}

#[test]
fn a_percentage_minimum_learned_at_another_width_is_corrected_by_the_verify_pass() -> TestResult {
    let mut app = TestAppContext::single();
    // The title is a quarter of the bar at least; four items and the button.
    let title = Props {
        style: Style {
            min_width: Some(Length::Percent(number(25.0))),
            height: Some(points(30.0)),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    let item = || child_props(Child::Item(50.0));
    let ops = bar_of(
        bar_style(),
        vec![
            title,
            item(),
            item(),
            item(),
            item(),
            child_props(Child::Button(38.0)),
        ],
    );
    let mut window = Window::new(&mut app, 200.0, ops)?;
    assert_eq!(window.hidden(), [2, 3, 4]);
    // M was learned with a 50-point title. At 300 points it is 75: every item seems to
    // fit, the verify pass finds the row overflowing, learns M again and hides one.
    let before = computes(&mut window);
    window.resize(300.0);
    assert_eq!(window.hidden(), [4]);
    assert_eq!(computes(&mut window) - before, 2);
    Ok(())
}

#[test]
fn a_hover_overlay_that_widens_an_item_never_decides_and_never_loops() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = five();
    for op in &mut ops {
        if let Op::Create {
            id: node,
            kind: Kind::View(props),
        } = op
            && node.get() == CHILD + 4
        {
            props.hover_style = Style {
                width: Some(points(80.0)),
                ..Style::default()
            }
            .into();
        }
    }
    let mut window = Window::new(&mut app, 282.0, ops)?;
    let before = computes(&mut window);
    window.hover((257.0, 15.0));
    // The row overflows with the hovered item, but hover is no trigger.
    assert_eq!(window.bounds(CHILD + 4)?.size.width, gpui::px(80.0));
    assert_eq!(window.hidden(), [5]);
    for _ in 0..3 {
        assert_eq!(window.step(16), 0);
    }
    assert_eq!(computes(&mut window), before);
    // A resize decides with the hovered width; the button then lies under the pointer.
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    let after = computes(&mut window);
    for _ in 0..3 {
        assert_eq!(window.step(16), 0);
    }
    assert_eq!(computes(&mut window), after);
    assert_eq!(window.hidden(), [4]);
    Ok(())
}

/// A nested bar that takes what its parent bar leaves it.
fn nested() -> Style {
    Style {
        height: Some(points(30.0)),
        grow: Some(number(1.0)),
        basis: Some(points(0.0)),
        ..bar_style()
    }
}

const NESTED_B: u64 = 65_538;
const NESTED_C: u64 = 65_541;
const NESTED_D: u64 = 65_544;
const ITEM_A: u64 = 65_537;
const ITEM_B: u64 = 65_540;
const ITEM_C: u64 = 65_543;
const ITEM_D: u64 = 65_546;
const BUTTON_D: u64 = 65_547;

/// Bars A in B in C in D, each holding one item, the next bar and a button; each bar's
/// decision changes the next one's width.
fn chain() -> Vec<Op> {
    let item = |width| child_props(Child::Item(width));
    let button = || child_props(Child::Button(38.0));
    let inner = || declaring(Some(Toolbar::Bar), nested());
    let mut ops = vec![view(BAR, declaring(Some(Toolbar::Bar), bar_style()))];
    let nodes = [
        (BAR, ITEM_A, item(400.0)),
        (BAR, NESTED_B, inner()),
        (BAR, 65_539, button()),
        (NESTED_B, ITEM_B, item(100.0)),
        (NESTED_B, NESTED_C, inner()),
        (NESTED_B, 65_542, button()),
        (NESTED_C, ITEM_C, item(150.0)),
        (NESTED_C, NESTED_D, inner()),
        (NESTED_C, 65_545, button()),
        (NESTED_D, ITEM_D, item(100.0)),
        (NESTED_D, BUTTON_D, button()),
    ];
    for (parent, node, props) in nodes {
        ops.extend([view(node, props), append(parent, node)]);
    }
    ops.push(append(0, BAR));
    ops
}

#[test]
fn a_chain_past_the_budget_paints_its_last_computed_state_and_settles_next_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 1_000.0, chain())?;
    for node in [ITEM_A, ITEM_B, ITEM_C, ITEM_D] {
        assert!(window.painted(node).is_some());
    }
    let before = computes(&mut window);
    // Every bar hides its item at once; A's frees B, B shows its item, which squeezes
    // C, which hides its item and frees D: a fourth pass the budget does not have.
    window.resize(300.0);
    assert_eq!(computes(&mut window) - before, 3);
    assert_eq!(window.painted(ITEM_A), None);
    assert!(window.painted(ITEM_B).is_some());
    assert_eq!(window.painted(ITEM_C), None);
    // D paints the state its third pass applied and computed: item hidden, button shown.
    assert_eq!(window.painted(ITEM_D), None);
    assert!(window.painted(BUTTON_D).is_some());
    let requested = window.step(16);
    assert!(requested <= 1);
    assert!(window.painted(ITEM_D).is_some());
    assert_eq!(window.painted(BUTTON_D), None);
    assert_eq!(computes(&mut window) - before, 4);
    assert_eq!(window.step(16), 0);
    assert_eq!(computes(&mut window) - before, 4);
    Ok(())
}

/// Seven 50-point items and a 38-point button, which a 300-point bar cannot hold.
fn seven(button: Props) -> Vec<Props> {
    let mut children = vec![child_props(Child::Item(50.0)); 7];
    children.push(button);
    children
}

/// Whether core conceals no child of the bar.
fn conceals_nothing(window: &mut Window, children: u64) -> bool {
    let mut nothing = true;
    window.update(|_, tree| {
        nothing = (CHILD..CHILD + children).all(|node| !tree.toolbar_concealed(id(node)));
    });
    nothing
}

#[test]
fn inert_bars_hide_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let button = child_props(Child::Button(38.0));
    let hidden_button = Props {
        hidden: true,
        ..button.clone()
    };
    let absolute_button = declaring(
        Some(Toolbar::Overflow),
        Style {
            position: Some(Position::Absolute),
            ..rigid(38.0)
        },
    );
    let column = Style {
        direction: Some(Direction::Column),
        ..bar_style()
    };
    let wrapping = Style {
        flex_wrap: Some(FlexWrap::Wrap),
        ..bar_style()
    };
    let cases = [
        ("a hidden button", bar_style(), seven(hidden_button)),
        ("an absolute button", bar_style(), seven(absolute_button)),
        (
            "no button",
            bar_style(),
            vec![child_props(Child::Item(50.0)); 7],
        ),
        ("a column bar", column, seven(button.clone())),
        ("a wrapping bar", wrapping, seven(button.clone())),
    ];
    for (case, style, children) in cases {
        let mut window = Window::new(&mut app, 300.0, bar_of(style, children))?;
        window.resize(100.0);
        assert!(conceals_nothing(&mut window, 8), "{case}");
        for node in CHILD..CHILD + 7 {
            assert!(window.painted(node).is_some(), "{case}: {node}");
        }
    }
    Ok(())
}

const LIST: u64 = 70_000;

const ROW: u64 = 70_001;

#[test]
fn a_bar_in_a_list_row_hides_nothing() -> TestResult {
    let mut app = TestAppContext::single();
    let mut ops = bar_of(bar_style(), seven(child_props(Child::Button(38.0))));
    let rooted = ops.pop();
    assert!(matches!(rooted, Some(Op::Append { .. })));
    ops.extend([
        view(
            LIST,
            Props {
                list: Some(super::list::config(
                    tansy_core::ListAxis::Vertical,
                    40.0,
                    None,
                )?),
                style: sized(300.0, 100.0).into(),
                ..Props::default()
            },
        ),
        view(ROW, Props::default()),
        append(ROW, BAR),
        append(LIST, ROW),
        append(0, LIST),
    ]);
    let mut window = Window::new(&mut app, 300.0, ops)?;
    window.draw();
    assert!(conceals_nothing(&mut window, 8));
    // The row clips what overflows it; every item inside it paints.
    for node in CHILD..CHILD + 5 {
        assert!(window.painted(node).is_some(), "{node}");
    }
    Ok(())
}

#[test]
fn a_hidden_or_absolute_item_is_no_member() -> TestResult {
    let mut app = TestAppContext::single();
    let hidden = Props {
        hidden: true,
        ..child_props(Child::Item(50.0))
    };
    let absolute = declaring(
        Some(Toolbar::Item {
            priority: ToolbarPriority::Low,
        }),
        Style {
            position: Some(Position::Absolute),
            ..rigid(50.0)
        },
    );
    let item = || child_props(Child::Item(50.0));
    let ops = bar_of(
        bar_style(),
        vec![
            item(),
            item(),
            item(),
            item(),
            item(),
            hidden,
            absolute,
            child_props(Child::Button(38.0)),
        ],
    );
    let mut window = Window::new(&mut app, 300.0, ops)?;
    // The five in-flow items keep `five`'s thresholds; the low absolute item would
    // otherwise leave first.
    window.resize(282.0);
    assert!(conceals_nothing(&mut window, 8));
    window.resize(281.0);
    assert_eq!(window.concealed(), [CHILD + 4]);
    assert!(window.painted(CHILD + 6).is_some());
    window.resize(60.0);
    assert_eq!(window.concealed(), (CHILD..CHILD + 5).collect::<Vec<_>>());
    assert!(window.painted(CHILD + 6).is_some());
    Ok(())
}

const ROW_PARENT: u64 = 70_000;
const SIBLING: u64 = 70_001;

#[test]
fn a_bar_whose_width_follows_its_decision_freezes_until_a_resize() -> TestResult {
    let mut app = TestAppContext::single();
    // A content-sized bar (it shrinks, never grows) beside a rigid 150-point view that
    // hover widens to 250.
    let content_sized = Style {
        height: Some(points(40.0)),
        ..bar_style()
    };
    let mut ops = bar_with(
        content_sized,
        &[
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Button(38.0),
        ],
    );
    let rooted = ops.pop();
    assert!(matches!(rooted, Some(Op::Append { .. })));
    let sibling = Props {
        hover_style: Style {
            width: Some(points(250.0)),
            ..Style::default()
        }
        .into(),
        ..styled(rigid(150.0))
    };
    ops.extend([
        view(
            ROW_PARENT,
            styled(Style {
                direction: Some(Direction::Row),
                height: Some(points(40.0)),
                ..Style::default()
            }),
        ),
        view(SIBLING, sibling),
        append(ROW_PARENT, BAR),
        append(ROW_PARENT, SIBLING),
        append(0, ROW_PARENT),
    ]);
    let mut window = Window::new(&mut app, 300.0, ops)?;
    // 150 points hide two items; the bar then shrinks to its 96 points.
    assert_eq!(window.hidden(), [1, 2]);
    assert_eq!(window.bounds(BAR)?.size.width, gpui::px(96.0));
    let before = computes(&mut window);
    window.hover((171.0, 20.0));
    // The wider sibling leaves the frozen bar 50 points, and it decides nothing.
    assert_eq!(window.bounds(BAR)?.size.width, gpui::px(50.0));
    assert_eq!(window.hidden(), [1, 2]);
    assert_eq!(window.step(16), 0);
    assert_eq!(computes(&mut window), before);
    // A resize lifts the freeze: 51 points hide all three.
    window.resize(301.0);
    assert_eq!(window.hidden(), [0, 1, 2]);
    assert_eq!(window.step(16), 0);
    assert_eq!(window.hidden(), [0, 1, 2]);
    Ok(())
}

#[test]
fn fifty_items_cost_one_compute_and_one_child_read_each_per_change() -> TestResult {
    let mut app = TestAppContext::single();
    let mut children = vec![Child::Item(10.0); 50];
    children.push(Child::Button(38.0));
    // 892 points hold all fifty; from 884 points, each 18 points less hides one more.
    let mut window = Window::new(&mut app, 900.0, bar(&children))?;
    // The button makes one and two hidden need more than none, so the first step
    // hides three.
    for hidden in 3..=48_u16 {
        let width = 938.0 - 18.0 * f32::from(hidden);
        let before = window.counters();
        window.resize(width);
        let work = window.counters() - before;
        assert_eq!(window.concealed().len(), usize::from(hidden), "at {width}");
        assert_eq!(work.toolbar_computes, 1, "at {width}");
        assert_eq!(work.child_reads, 51, "at {width}");
    }
    Ok(())
}

#[test]
fn a_margin_transition_that_widens_an_item_is_seen_at_the_next_trigger() -> TestResult {
    let mut app = TestAppContext::single();
    let timed = |left: f64| Style {
        margin: Some(super::support::margins(
            [0.0, 0.0, 0.0, left].map(|value| tansy_core::Finite::new(value).unwrap()),
        )),
        transition_duration: Some(TransitionDuration::new(200.0).unwrap()),
        transition_easing: Some(TransitionEasing::Linear),
        ..rigid(50.0)
    };
    let mut children: Vec<Props> = vec![child_props(Child::Item(50.0)); 4];
    children.push(declaring(
        Some(Toolbar::Item {
            priority: ToolbarPriority::Standard,
        }),
        timed(0.0),
    ));
    children.push(child_props(Child::Button(38.0)));
    let mut window = Window::new(&mut app, 282.0, bar_of(bar_style(), children))?;
    window.commit(vec![restyle(CHILD + 4, timed(30.0))])?;
    // The commit frame decides with the margin where the transition starts.
    assert_eq!(window.hidden(), [5]);
    window.step(100);
    window.step(100);
    window.step(16);
    // The row overflows by the 30-point margin, yet nothing decided.
    assert_eq!(window.bounds(CHILD + 4)?.origin.x, gpui::px(262.0));
    assert_eq!(window.hidden(), [5]);
    window.resize(283.0);
    assert_eq!(window.hidden(), [4]);
    Ok(())
}

#[test]
fn a_flexible_space_counts_at_its_minimum_until_its_turn() -> TestResult {
    let mut app = TestAppContext::single();
    // tb-4's flexible spacer: it grows from nothing but keeps 8 points.
    let space = declaring(
        Some(Toolbar::Space),
        Style {
            grow: Some(number(1.0)),
            basis: Some(points(0.0)),
            min_width: Some(points(8.0)),
            height: Some(points(30.0)),
            ..Style::default()
        },
    );
    let item = |width| child_props(Child::Item(width));
    let ops = bar_of(
        bar_style(),
        vec![
            item(50.0),
            space,
            item(50.0),
            child_props(Child::High(50.0)),
            child_props(Child::Button(38.0)),
        ],
    );
    let mut window = Window::new(&mut app, 300.0, ops)?;
    // The button is concealed, so four children and three gaps share 300 points.
    assert_eq!(window.bounds(CHILD + 1)?.size.width, gpui::px(126.0));
    // The space is 8 points of the need for every set that keeps it, never its grown
    // width and never part of M: 182, then 170 without item 2, 154 without the space.
    // At 181 points the bar conceals item 2, so the space is held at its 8 points
    // (tb-7) and the 11 points of slack lie after the button, which declares no auto
    // margin here; returning item 2 at 182 counts it at 8.
    for (width, hidden) in [
        (182.0, vec![4]),
        (181.0, vec![2]),
        (182.0, vec![4]),
        (181.0, vec![2]),
        (170.0, vec![2]),
        (169.0, vec![1, 2]),
        (154.0, vec![1, 2]),
        (153.0, vec![0, 1, 2]),
        (300.0, vec![4]),
        (160.0, vec![1, 2]),
    ] {
        window.resize(width);
        assert_eq!(window.hidden(), hidden, "at {width} points");
    }
    // A commit forgets every width. The row overflows, so the concealed space is
    // measured alone at its 8-point minimum: with item 0 at 60 points the space returns
    // at 180 points, where 0 points would bring it back at 172.
    window.commit(vec![restyle(CHILD, rigid(60.0))])?;
    assert_eq!(window.hidden(), [0, 1, 2]);
    window.resize(179.0);
    assert_eq!(window.hidden(), [1, 2]);
    window.resize(180.0);
    assert_eq!(window.hidden(), [2]);
    Ok(())
}

const ICON: u64 = 70_000;

#[test]
fn an_image_that_grows_inside_an_item_makes_its_bar_decide() -> TestResult {
    let mut app = TestAppContext::single();
    // Item 4 is as wide as its Image, which has no size until its bitmap loads.
    let mut children: Vec<Props> = vec![child_props(Child::Item(50.0)); 4];
    children.push(declaring(
        Some(Toolbar::Item {
            priority: ToolbarPriority::Standard,
        }),
        Style {
            direction: Some(Direction::Row),
            shrink: Some(number(0.0)),
            height: Some(points(30.0)),
            ..Style::default()
        },
    ));
    children.push(child_props(Child::Button(38.0)));
    let mut ops = bar_of(bar_style(), children);
    ops.extend([
        Op::Create {
            id: id(ICON),
            kind: Kind::Image(Box::new(tansy_core::ImageProps {
                props: Props::default(),
                source: std::sync::Arc::new(tansy_core::ImageRequest {
                    request: tansy_core::ImageRequestId::new(1)?,
                    value: tansy_core::ImageSource::Bundle("icon.png".into()),
                }),
                resize_mode: tansy_core::ResizeMode::default(),
                load_start: false,
                load: false,
                error: false,
            })),
        },
        append(CHILD + 4, ICON),
    ]);
    let mut window = Window::new(&mut app, 300.0, ops)?;
    assert_eq!(window.hidden(), [5]);
    // A 100-pixel bitmap makes the row 332 points: no commit, no resize, but the bar
    // around the Image decides in the frame that lays it out.
    let ready = crate::retained::image::ReadyImage::from_bgra(100, 10, vec![255; 4_000])?;
    window.update(|renderer, _| {
        assert!(renderer.set_ready_image(id(ICON), ready));
    });
    window.draw();
    assert_eq!(window.hidden(), [4]);
    Ok(())
}

#[test]
fn a_scale_change_forgets_widths_measured_in_the_old_device_pixels() -> TestResult {
    let mut app = TestAppContext::single();
    let mut base = super::support::TestWindow::open_scaled(&mut app, 2.0);
    base.cx
        .simulate_resize(gpui::size(gpui::px(250.0), gpui::px(200.0)));
    base.commit(five())?;
    base.draw();
    let mut window = Window::from_parts(base, 6);
    assert_eq!(window.hidden(), [3, 4]);
    window.cx.simulate_scale_factor_change(1.0);
    window.cx.run_until_parked();
    window.draw();
    assert_eq!(window.hidden(), [3, 4]);
    // 275 points hold four items. Item 3's width remembered at scale 2 would be 100
    // device pixels and keep it hidden.
    window.resize(275.0);
    assert_eq!(window.hidden(), [4]);
    Ok(())
}

const OUTER_ITEM: u64 = 65_537;
const INNER_BAR: u64 = 65_538;
const INNER_FIRST: u64 = 65_539;
const INNER_SECOND: u64 = 65_540;

#[test]
fn a_nested_bar_revealed_by_its_parents_decision_re_reads_its_members_first() -> TestResult {
    let mut app = TestAppContext::single();
    // A's low item takes what A leaves (at least 80 points) and holds bar B, as wide as
    // it; B holds two 30-point items and a button.
    let outer_item = declaring(
        Some(Toolbar::Item {
            priority: ToolbarPriority::Low,
        }),
        Style {
            grow: Some(number(1.0)),
            basis: Some(points(0.0)),
            min_width: Some(points(80.0)),
            shrink: Some(number(0.0)),
            height: Some(points(30.0)),
            ..Style::default()
        },
    );
    let inner = declaring(
        Some(Toolbar::Bar),
        Style {
            width: Some(Length::Percent(number(100.0))),
            height: Some(points(30.0)),
            ..bar_style()
        },
    );
    let mut ops = vec![view(BAR, declaring(Some(Toolbar::Bar), bar_style()))];
    for (parent, node, props) in [
        (BAR, OUTER_ITEM, outer_item),
        (OUTER_ITEM, INNER_BAR, inner),
        (INNER_BAR, INNER_FIRST, child_props(Child::Item(30.0))),
        (INNER_BAR, INNER_SECOND, child_props(Child::Item(30.0))),
        (INNER_BAR, 65_541, child_props(Child::Button(38.0))),
        (BAR, 65_542, child_props(Child::Item(50.0))),
        (BAR, 65_543, child_props(Child::Button(38.0))),
    ] {
        ops.extend([view(node, props), append(parent, node)]);
    }
    ops.push(append(0, BAR));
    let mut window = Window::new(&mut app, 300.0, ops)?;
    assert!(window.painted(INNER_SECOND).is_some());
    // 100 points hide A's low item, and B with it, after B decided at 80.
    window.resize(100.0);
    assert_eq!(window.painted(OUTER_ITEM), None);
    // While B is hidden, a commit destroys one of its members.
    window.commit(vec![
        Op::Remove {
            parent: id(INNER_BAR),
            child: id(INNER_SECOND),
        },
        Op::Destroy {
            id: id(INNER_SECOND),
        },
    ])?;
    // 200 points bring the item back; B, wider now, decides in the same frame from
    // its live members.
    window.resize(200.0);
    assert!(window.painted(OUTER_ITEM).is_some());
    assert!(window.painted(INNER_FIRST).is_some());
    Ok(())
}
