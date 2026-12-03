//! Where the slack goes in a bar that conceals (tb-7): while a bar conceals an item its
//! `space` children do not grow, so the width the hidden items freed lies before the »,
//! whose auto left margin takes it, and every shown item keeps its place, as `AppKit`'s
//! `NSToolbar` does (desk-16). The bar is the gallery's shape, built with
//! [`super::toolbar_overflow`]'s harness in GPUI's scale-1 test window unless a test
//! says otherwise: 8 points of padding at each end, a title and a label that never
//! leave, a flexible space (grow 1, 8-point minimum), the items Count, Pin and Share,
//! and a 30-point » with an auto left margin, as `toolbar.ts` declares it. The widths
//! put its boundaries where desk-16 measured `AppKit`'s: every item fits from 428 points,
//! Pin from 413 and Count from 369; the space leaves below 301.
use super::toolbar_overflow::{
    BAR, CHILD, Child, Window, bar_declaration, bar_of, bar_style, child_props, declaring, number,
    restyle, rigid,
};
use super::{fixtures::*, *};
use dekto_core::{
    Color, Direction, DividerDrag, Patch, PropsPatch, Split, SplitPane, SplitThickness, Toolbar,
    ViewDeclarations,
};
use gpui::{TestAppContext, px, size};

const TITLE: u64 = CHILD;
const LABEL: u64 = CHILD + 1;
const SPACE: u64 = CHILD + 2;
const COUNT: u64 = CHILD + 3;
const PIN: u64 = CHILD + 4;
const SHARE: u64 = CHILD + 5;
const BUTTON: u64 = CHILD + 6;

/// How many children the gallery bar has.
const CHILDREN: u64 = 7;

/// The x every shown child holds at 428 points, where every item fits with the space at
/// its minimum, and keeps while the bar conceals.
const PLACES: [(u64, f32); 6] = [
    (TITLE, 8.0),
    (LABEL, 76.0),
    (SPACE, 247.0),
    (COUNT, 263.0),
    (PIN, 331.0),
    (SHARE, 375.0),
];

/// `ToolbarSpacer flexible`'s style, with a height so it paints.
fn space_style() -> Style {
    Style {
        grow: Some(number(1.0)),
        min_width: Some(points(8.0)),
        height: Some(points(30.0)),
        ..Style::default()
    }
}

/// The bar: `bar_style` with 8 points of padding at each end.
fn gallery_bar_style() -> Style {
    Style {
        padding: Some([0.0, 8.0, 0.0, 8.0].map(number).into()),
        ..bar_style()
    }
}

/// The gallery bar's children with `space` third.
fn children_with(space: Props) -> Vec<Props> {
    vec![
        child_props(Child::Fixed(60.0)),
        child_props(Child::Fixed(163.0)),
        space,
        child_props(Child::Item(60.0)),
        child_props(Child::Item(36.0)),
        child_props(Child::Item(45.0)),
        declaring(
            Some(Toolbar::Overflow),
            Style {
                margin: Some(auto_margin([Some(0.0), Some(0.0), Some(0.0), AUTO])),
                ..rigid(30.0)
            },
        ),
    ]
}

/// The gallery-shaped bar, under the root.
fn gallery() -> Vec<Op> {
    bar_of(
        gallery_bar_style(),
        children_with(declaring(Some(Toolbar::Space), space_style())),
    )
}

/// The children a `width`-point gallery bar conceals, from the decision's closed form:
/// with the » paid once an item hides, every item needs 412 points of content, all but
/// Share 397, Count alone 353, the space alone 285; the title and label never leave.
fn expected(width: u32) -> Vec<u64> {
    match width {
        428.. => vec![6],
        413..=427 => vec![5],
        369..=412 => vec![4, 5],
        301..=368 => vec![3, 4, 5],
        _ => vec![2, 3, 4, 5],
    }
}

/// Asserts the layout of a bar `width` points wide that conceals an item: every shown
/// child at its place in `PLACES`, a shown space at its 8-point minimum, and the »
/// ending at the bar's 8-point trailing padding with the slack before it.
fn assert_held(window: &mut Window, width: f32) -> TestResult {
    let hidden = window.hidden();
    assert!(!hidden.contains(&6), "the » shows at {width} points");
    assert!(hidden.contains(&5), "Share is concealed at {width} points");
    for (node, x) in PLACES {
        if !hidden.contains(&(node - CHILD)) {
            assert_eq!(
                window.bounds(node)?.origin.x,
                px(x),
                "child {} at {width} points",
                node - CHILD
            );
        }
    }
    if !hidden.contains(&2) {
        assert_eq!(
            window.bounds(SPACE)?.size.width,
            px(8.0),
            "at {width} points"
        );
    }
    assert_eq!(
        window.bounds(BUTTON)?.right(),
        px(width - 8.0),
        "» at {width} points"
    );
    Ok(())
}

/// Asserts that every item shows and the » is concealed, with the space grown to take
/// the slack: `slack` points past its minimum.
fn assert_released(window: &mut Window, slack: f32) -> TestResult {
    assert_eq!(window.hidden(), [6]);
    assert_eq!(window.bounds(SPACE)?.size.width, px(8.0 + slack));
    assert_eq!(window.bounds(COUNT)?.origin.x, px(263.0 + slack));
    Ok(())
}

#[test]
fn the_first_hides_keep_every_shown_item_in_place_and_end_the_button_at_the_padding() -> TestResult
{
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 428.0, gallery())?;
    // Every item fits with the space at its minimum: the places the items keep.
    assert_released(&mut window, 0.0)?;
    for (node, x) in PLACES {
        assert_eq!(
            window.bounds(node)?.origin.x,
            px(x),
            "child {}",
            node - CHILD
        );
    }
    assert_eq!(window.bounds(SHARE)?.right(), px(420.0));
    // desk-16's rows (427/428, 412/413, 368/369 points), the space's own turn and back.
    for width in [
        427, 420, 413, 412, 369, 368, 301, 300, 290, 300, 301, 368, 369, 412, 413, 427,
    ] {
        window.resize(f32::from(u16::try_from(width)?));
        assert_eq!(window.hidden(), expected(width), "at {width} points");
        assert_held(&mut window, f32::from(u16::try_from(width)?))?;
    }
    Ok(())
}

#[test]
fn widening_until_nothing_conceals_gives_the_space_its_grow_back_and_conceals_the_button()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 400.0, gallery())?;
    assert_held(&mut window, 400.0)?;
    window.resize(428.0);
    assert_released(&mut window, 0.0)?;
    window.resize(440.0);
    assert_released(&mut window, 12.0)?;
    window.resize(427.0);
    assert_held(&mut window, 427.0)?;
    // One step across two thresholds.
    window.resize(300.0);
    assert_held(&mut window, 300.0)?;
    window.resize(440.0);
    assert_released(&mut window, 12.0)?;
    Ok(())
}

/// The space never changes what conceals: at every point from 440 down to 260 and back,
/// the set is the closed form's, which the decision gave before spaces were held (this
/// test passes on the base commit too).
#[test]
fn every_concealed_set_across_desk_16s_boundaries_is_the_closed_form_one() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 440.0, gallery())?;
    for width in (260..=440).rev().chain(260..=440) {
        window.resize(f32::from(u16::try_from(width)?));
        assert_eq!(window.hidden(), expected(width), "at {width} points");
    }
    Ok(())
}

#[test]
fn without_a_flexible_space_the_auto_margin_alone_puts_the_slack_before_the_button() -> TestResult {
    let mut app = TestAppContext::single();
    // A fixed 8-point spacer, which is no member and never leaves.
    let ops = bar_of(
        gallery_bar_style(),
        children_with(child_props(Child::Fixed(8.0))),
    );
    let mut window = Window::new(&mut app, 440.0, ops)?;
    // Every item fits: the slack lies after Share, and the » is concealed.
    assert_eq!(window.hidden(), [6]);
    assert_eq!(window.bounds(SHARE)?.right(), px(420.0));
    // 301 points hold the title, label, spacer and » exactly.
    for width in [427, 412, 368, 301] {
        window.resize(f32::from(u16::try_from(width)?));
        assert_eq!(window.hidden(), expected(width), "at {width} points");
        assert_held(&mut window, f32::from(u16::try_from(width)?))?;
    }
    Ok(())
}

/// The space with a hover style that reaches layout: a hover restyles it with no
/// commit and no decision.
fn hoverable_space() -> Props {
    Props {
        hover_style: Style {
            height: Some(points(31.0)),
            ..Style::default()
        }
        .into(),
        ..declaring(Some(Toolbar::Space), space_style())
    }
}

#[test]
fn a_restyle_of_a_held_space_or_its_bar_draws_it_held_in_its_first_frame() -> TestResult {
    let mut app = TestAppContext::single();
    let ops = bar_of(gallery_bar_style(), children_with(hoverable_space()));
    let mut window = Window::new(&mut app, 427.0, ops)?;
    assert_held(&mut window, 427.0)?;
    // A commit re-converts the space's style from its declaration, grow and all.
    let tinted = |style: Style| Style {
        background: Some(Color::from([10, 20, 30, 255])),
        ..style
    };
    window.commit(vec![restyle(SPACE, tinted(space_style()))])?;
    assert_held(&mut window, 427.0)?;
    window.commit(vec![restyle(BAR, tinted(gallery_bar_style()))])?;
    assert_held(&mut window, 427.0)?;
    // Hover re-converts it in a frame that decides nothing.
    window.hover((251.0, 20.0));
    assert_eq!(window.bounds(SPACE)?.size.height, px(31.0));
    assert_held(&mut window, 427.0)?;
    Ok(())
}

/// Removes `child` from the bar and destroys it.
fn destroyed(child: u64) -> Vec<Op> {
    vec![
        Op::Remove {
            parent: id(BAR),
            child: id(child),
        },
        Op::Destroy { id: id(child) },
    ]
}

/// Moves `child` from the bar to the end of the root.
fn moved_to_root(child: u64) -> Vec<Op> {
    vec![
        Op::Remove {
            parent: id(BAR),
            child: id(child),
        },
        append(0, child),
    ]
}

#[test]
fn a_commit_that_takes_the_last_concealed_item_away_releases_the_space_in_its_frame() -> TestResult
{
    for ops in [destroyed(SHARE), moved_to_root(SHARE)] {
        let mut app = TestAppContext::single();
        let mut window = Window::new(&mut app, 427.0, gallery())?;
        assert_held(&mut window, 427.0)?;
        let before = window.counters().toolbar_computes;
        // Core unconceals Share as it leaves; the rest fits with 52 points to spare.
        window.commit(ops)?;
        assert_eq!(window.concealed(), [BUTTON]);
        assert_eq!(window.bounds(SPACE)?.size.width, px(60.0));
        assert_eq!(window.bounds(COUNT)?.origin.x, px(315.0));
        assert_eq!(window.counters().toolbar_computes, before);
    }
    Ok(())
}

/// A patch of `node`'s `hidden`, as an Activity that hides or shows it makes.
fn hide(node: u64, hidden: bool) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            hidden: Patch::Set(hidden),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn hiding_a_concealed_item_releases_the_space_and_showing_it_again_holds_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 427.0, gallery())?;
    assert_held(&mut window, 427.0)?;
    window.commit(vec![hide(SHARE, true)])?;
    // Hidden, Share is no member: the rest fits and nothing conceals.
    assert_eq!(window.concealed(), [BUTTON]);
    assert_eq!(window.painted(SHARE), None);
    assert_eq!(window.bounds(SPACE)?.size.width, px(60.0));
    window.commit(vec![hide(SHARE, false)])?;
    assert_eq!(window.hidden(), [5]);
    assert_held(&mut window, 427.0)?;
    Ok(())
}

#[test]
fn a_held_space_stays_held_at_scale_two_and_across_a_scale_change() -> TestResult {
    let mut app = TestAppContext::single();
    let mut base = super::support::TestWindow::open_scaled(&mut app, 2.0);
    base.cx.simulate_resize(size(px(427.5), px(200.0)));
    base.commit(gallery())?;
    base.draw();
    let mut window = Window::from_parts(base, CHILDREN);
    // Half a point (one device pixel) short of every item.
    assert_eq!(window.bounds(BAR)?.size.width, px(427.5));
    assert_held(&mut window, 427.5)?;
    // At scale 1 the same bar still conceals Share and holds its space; the » rounds
    // to a whole pixel there, so the window then takes a whole width.
    window.cx.simulate_scale_factor_change(1.0);
    window.cx.run_until_parked();
    window.draw();
    assert_eq!(window.hidden(), [5]);
    assert_eq!(window.bounds(SPACE)?.size.width, px(8.0));
    assert_eq!(window.bounds(COUNT)?.origin.x, px(263.0));
    window.resize(427.0);
    assert_held(&mut window, 427.0)?;
    window.resize(428.0);
    assert_released(&mut window, 0.0)?;
    Ok(())
}

const SPLIT: u64 = 70_000;
const LEADING: u64 = 70_001;
const TRAILING: u64 = 70_002;

/// A pane of a row split, `size` points wide by default.
fn pane(size: f64) -> Props {
    Props {
        view: ViewDeclarations {
            split_pane: Some(SplitPane {
                default_size: Some(number(size)),
                ..SplitPane::default()
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

#[test]
fn a_bar_in_a_split_pane_holds_its_space_while_a_divider_drag_narrows_the_pane() -> TestResult {
    let mut app = TestAppContext::single();
    let mut base = super::support::TestWindow::open_sized(&mut app, size(px(900.0), px(200.0)));
    // A 900-point row split: the bar fills its 440-point leading pane.
    let split = Props {
        view: ViewDeclarations {
            split: Some(Split {
                direction: Direction::Row,
                thickness: SplitThickness::new(1.0).expect("a one-point divider"),
                divider_color: Color::from([0, 0, 0, 255]),
                split_change: false,
                drag: DividerDrag::Adjacent,
                divider_inset: number(0.0),
            }),
            ..ViewDeclarations::default()
        }
        .into(),
        style: sized(900.0, 200.0).into(),
        ..Props::default()
    };
    let mut ops = gallery();
    let rooted = ops.pop();
    assert!(matches!(rooted, Some(Op::Append { .. })));
    ops.extend([
        view(SPLIT, split),
        view(LEADING, pane(440.0)),
        view(TRAILING, pane(459.0)),
        append(SPLIT, LEADING),
        append(SPLIT, TRAILING),
        append(LEADING, BAR),
        append(0, SPLIT),
    ]);
    base.commit(ops)?;
    base.draw();
    let mut window = Window::from_parts(base, CHILDREN);
    assert_released(&mut window, 12.0)?;
    // Below the bar, on the divider's band.
    window.press((440.0, 150.0));
    for width in [427.0, 412.0, 368.0] {
        window.drag((width, 150.0));
        assert_eq!(window.bounds(BAR)?.size.width, px(width));
        assert_held(&mut window, width)?;
    }
    window.drag((440.0, 150.0));
    assert_released(&mut window, 12.0)?;
    window.release((440.0, 150.0));
    Ok(())
}

#[test]
fn resizing_within_one_concealed_set_costs_no_compute_restyle_or_layout_write() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 428.0, gallery())?;
    // Holding and releasing ride the compute that applies the decision, restyling only
    // the space; a change of set that keeps the bar concealing restyles nothing.
    for (width, computes, styled) in [(427.0, 1, 1), (412.0, 1, 0), (428.0, 1, 1)] {
        let before = window.counters();
        window.resize(width);
        let work = window.counters() - before;
        assert_eq!(work.toolbar_computes, computes, "at {width} points");
        assert_eq!(work.styled, styled, "at {width} points");
    }
    window.resize(427.0);
    for width in [420.0, 414.0, 413.0] {
        let before = window.counters();
        window.resize(width);
        let work = window.counters() - before;
        assert_eq!(work.toolbar_computes, 0, "at {width} points");
        assert_eq!(work.styled, 0, "at {width} points");
        assert_eq!(work.layout_writes, 0, "at {width} points");
    }
    Ok(())
}

const ROW_PARENT: u64 = 70_000;
const SIBLING: u64 = 70_001;

/// A content-sized bar has no free space for a space to grow into, so holding it moves
/// nothing, and a bar whose width follows its decision still freezes until a resize.
#[test]
fn a_content_sized_bar_with_a_flexible_space_still_freezes_until_a_resize() -> TestResult {
    let mut app = TestAppContext::single();
    // A space and three 50-point items in a bar that shrinks (never grows) beside a
    // rigid 150-point view that hover widens to 250.
    let content_sized = Style {
        height: Some(points(40.0)),
        ..bar_style()
    };
    let mut children = vec![declaring(Some(Toolbar::Space), space_style())];
    children.extend(vec![child_props(Child::Item(50.0)); 3]);
    children.push(child_props(Child::Button(38.0)));
    let mut ops = bar_of(content_sized, children);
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
    let mut base = super::support::TestWindow::open_sized(&mut app, size(px(300.0), px(200.0)));
    base.commit(ops)?;
    base.draw();
    let mut window = Window::from_parts(base, 5);
    // 150 points hide two items (the space counts 8, the » 38); the bar then shrinks to
    // the 112 points its shown children need, the space at its minimum.
    assert_eq!(window.hidden(), [2, 3]);
    assert_eq!(window.bounds(BAR)?.size.width, px(112.0));
    assert_eq!(window.bounds(CHILD)?.size.width, px(8.0));
    assert_eq!(window.bounds(CHILD + 4)?.right(), px(112.0));
    let before = window.counters().toolbar_computes;
    window.hover((171.0, 20.0));
    // The wider sibling leaves the frozen bar 50 points, and it decides nothing.
    assert_eq!(window.bounds(BAR)?.size.width, px(50.0));
    assert_eq!(window.hidden(), [2, 3]);
    assert_eq!(window.step(16), 0);
    assert_eq!(window.counters().toolbar_computes, before);
    // A resize lifts the freeze: 51 points keep only the » (the space leaves last).
    window.resize(301.0);
    assert_eq!(window.hidden(), [0, 1, 2, 3]);
    assert_eq!(window.step(16), 0);
    assert_eq!(window.hidden(), [0, 1, 2, 3]);
    Ok(())
}

/// A 200-point row outside the bar.
const OTHER: u64 = 70_002;

#[test]
fn a_space_moved_out_of_a_holding_bar_grows_where_it_lands() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 427.0, gallery())?;
    assert_held(&mut window, 427.0)?;
    window.commit(vec![
        view(
            OTHER,
            styled(Style {
                direction: Some(Direction::Row),
                ..sized(200.0, 40.0)
            }),
        ),
        append(0, OTHER),
        Op::Remove {
            parent: id(BAR),
            child: id(SPACE),
        },
        append(OTHER, SPACE),
    ])?;
    assert_eq!(window.bounds(SPACE)?.size.width, px(200.0));
    // Without the space every item fits.
    assert_eq!(window.concealed(), [BUTTON]);
    // Moved back, it is held again.
    window.commit(vec![
        Op::Remove {
            parent: id(OTHER),
            child: id(SPACE),
        },
        Op::Insert {
            parent: id(BAR),
            child: id(SPACE),
            before: id(COUNT),
        },
    ])?;
    assert_held(&mut window, 427.0)?;
    // A bar that stops being one releases its spaces: with Share and the » hidden, the
    // rest leaves 52 points for the space to grow into.
    window.commit(vec![
        bar_declaration(Patch::Reset),
        hide(SHARE, true),
        hide(BUTTON, true),
    ])?;
    assert_eq!(window.concealed(), [0_u64; 0]);
    assert_eq!(window.bounds(SPACE)?.size.width, px(60.0));
    Ok(())
}

/// The first of the spaces appended past a list's row window.
const LATE_SPACE: u64 = 70_010;

/// A held bar that stops being one and becomes a list in the same commit releases its
/// spaces, including spaces outside the list's row window, which have no derived state
/// yet: they are converted unheld whenever they are realized. Nothing panics.
#[test]
fn a_held_bar_that_becomes_a_list_releases_spaces_outside_its_row_window() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 427.0, gallery())?;
    assert_held(&mut window, 427.0)?;
    let list = super::list::config(dekto_core::ListAxis::Vertical, 20.0, None)?;
    let mut ops = vec![
        bar_declaration(Patch::Reset),
        Op::Patch {
            id: id(BAR),
            props: PropsPatch {
                list: Some(Box::new(Patch::Set(*list))),
                ..PropsPatch::default()
            },
        },
    ];
    for node in LATE_SPACE..LATE_SPACE + 20 {
        ops.extend([
            view(node, declaring(Some(Toolbar::Space), space_style())),
            append(BAR, node),
        ]);
    }
    window.commit(ops)?;
    assert_eq!(window.concealed(), [0_u64; 0]);
    assert_eq!(window.painted(LATE_SPACE + 19), None);
    Ok(())
}
