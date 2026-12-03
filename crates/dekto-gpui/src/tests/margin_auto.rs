//! `"auto"` margin edges (v60) where the element-renderer oracle cannot see them: per-edge
//! margin animation, list rows and popovers that place their boxes natively, and the
//! toolbar's concealment decision with an auto margin on its » button.
use super::animation::{
    GREEN, RED, advance, assert_rgba, background, fading, next, origin, restyle,
};
use super::fixtures::auto_margin as margin;
use super::list::{FIRST, LIST, config};
use super::toolbar_overflow::{
    BAR, CHILD, Child, Window, bar_of, bar_style, child_props, declaring, rigid,
};
use super::{fixtures::*, *};
use crate::headless::Headless;
use dekto_core::{
    Edges, EstimatedItemExtent, Finite, Layer, ListAxis, ListExtent, MarginEdge, PopoverAlign,
    PopoverAnchor, PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, SignedLength,
    Toolbar, TransitionEasing,
};

const CONTAINER: u64 = 65_536;
const NODE: u64 = 65_537;

/// A 40-point square with `edges`, transitioning over 150 ms linearly.
fn timed(edges: [Option<f64>; 4]) -> Style {
    Style {
        margin: Some(margin(edges)),
        ..fading(RED, 150.0, TransitionEasing::Linear)
    }
}

/// A 200-point column holding one timed square with `edges`, drawn once. An auto left
/// edge pushes the square to x 160.
fn column(
    app: &mut TestAppContext,
    edges: [Option<f64>; 4],
) -> Result<(gpui::Entity<Surface>, &mut gpui::VisualTestContext), Box<dyn Error>> {
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            view(CONTAINER, styled(sized(200.0, 200.0))),
            view(NODE, styled(timed(edges))),
            append(CONTAINER, NODE),
            append(0, CONTAINER),
        ],
    )?;
    Ok((entity, cx))
}

#[test]
fn a_permanent_auto_edge_keeps_its_place_while_the_point_edges_animate() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = column(&mut app, [Some(0.0), Some(0.0), Some(0.0), AUTO])?;
    assert_eq!(origin(cx, &entity, NODE), (160.0, 0.0));
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(40.0), Some(0.0), Some(0.0), AUTO]),
        )],
    )?;
    assert_eq!(origin(cx, &entity, NODE), (160.0, 0.0));
    for top in [20.0, 40.0] {
        advance(cx, 75);
        assert_eq!(next(cx), 1);
        assert_eq!(origin(cx, &entity, NODE), (160.0, top));
    }
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn an_edge_that_becomes_auto_changes_at_once_while_the_others_keep_animating() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = column(&mut app, [Some(0.0); 4])?;
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(40.0), Some(0.0), Some(0.0), Some(40.0)]),
        )],
    )?;
    advance(cx, 75);
    assert_eq!(next(cx), 1);
    assert_eq!(origin(cx, &entity, NODE), (20.0, 20.0));
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(40.0), Some(0.0), Some(0.0), AUTO]),
        )],
    )?;
    assert_eq!(origin(cx, &entity, NODE), (160.0, 20.0));
    // The top edge restarts from what it showed, over the whole duration.
    for top in [30.0, 40.0] {
        advance(cx, 75);
        next(cx);
        assert_eq!(origin(cx, &entity, NODE), (160.0, top));
    }
    assert_eq!(next(cx), 0);
    Ok(())
}

#[test]
fn an_edge_that_stops_being_auto_changes_at_once() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = column(&mut app, [Some(0.0), Some(0.0), Some(0.0), AUTO])?;
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(0.0), Some(0.0), Some(0.0), Some(40.0)]),
        )],
    )?;
    assert_eq!(origin(cx, &entity, NODE), (40.0, 0.0));
    assert_eq!(next(cx), 0, "nothing animates");
    Ok(())
}

#[test]
fn an_edge_in_flight_that_goes_auto_and_back_to_points_does_not_animate_from_its_old_value()
-> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = column(&mut app, [Some(0.0); 4])?;
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(40.0), Some(0.0), Some(0.0), Some(40.0)]),
        )],
    )?;
    advance(cx, 75);
    next(cx);
    assert_eq!(origin(cx, &entity, NODE), (20.0, 20.0));
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(40.0), Some(0.0), Some(0.0), AUTO]),
        )],
    )?;
    assert_eq!(origin(cx, &entity, NODE), (160.0, 20.0));
    // The top edge is still in flight when the left edge returns to points: the left
    // edge takes its new value at once instead of moving from the 20 it last showed.
    commit(
        cx,
        &entity,
        vec![restyle(
            NODE,
            timed([Some(40.0), Some(0.0), Some(0.0), Some(100.0)]),
        )],
    )?;
    assert_eq!(origin(cx, &entity, NODE), (100.0, 20.0));
    for top in [30.0, 40.0] {
        advance(cx, 75);
        next(cx);
        assert_eq!(origin(cx, &entity, NODE), (100.0, top));
    }
    assert_eq!(next(cx), 0);
    Ok(())
}

/// Invariant 6: a paint restyle of a node with transition timing reads its laid-out
/// margin back, and an auto edge there must not panic.
#[test]
fn a_timed_node_with_an_auto_edge_recolours_without_panicking() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) = column(&mut app, [AUTO, Some(0.0), Some(0.0), AUTO])?;
    let mut recoloured = timed([AUTO, Some(0.0), Some(0.0), AUTO]);
    recoloured.background = Some(dekto_core::Color::from(GREEN));
    commit(cx, &entity, vec![restyle(NODE, recoloured)])?;
    advance(cx, 75);
    assert_eq!(next(cx), 1);
    assert_rgba(background(cx, &entity, NODE), [0.5, 0.5, 0.0, 1.0]);
    // Both auto edges hold: the cross edge pushes the square right, the main one down.
    assert_eq!(origin(cx, &entity, NODE), (160.0, 160.0));
    advance(cx, 75);
    next(cx);
    assert_eq!(next(cx), 0);
    Ok(())
}

/// A row's painted left edge and width in a 200 by 100 vertical list whose one row has
/// a left margin of `left` points, or auto.
fn row_in_list(measured: bool, left: Option<f64>) -> Result<(f32, f32), Box<dyn Error>> {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let mut list = config(ListAxis::Vertical, 20.0, None)?;
    if measured {
        list.extent = ListExtent::Estimated(EstimatedItemExtent::new(20.0)?);
    }
    let ops = vec![
        view(
            LIST,
            Props {
                list: Some(list),
                style: sized(200.0, 100.0).into(),
                ..Props::default()
            },
        ),
        append(0, LIST),
        view(
            FIRST,
            styled(Style {
                height: Some(points(20.0)),
                margin: Some(margin([Some(0.0), Some(0.0), Some(0.0), left])),
                ..Style::default()
            }),
        ),
        append(LIST, FIRST),
    ];
    if measured {
        super::list::estimated_commit(cx, &entity, ops, 20.0)?;
    } else {
        commit(cx, &entity, ops)?;
    }
    let bounds = painted(cx, &entity, id(FIRST)).ok_or("row not painted")?;
    Ok((bounds.origin.x.into(), bounds.size.width.into()))
}

#[test]
fn a_list_row_with_an_auto_cross_margin_still_spans_the_list() -> TestResult {
    for measured in [false, true] {
        // A point margin insets the row; an auto one counts as zero, so the row still
        // stretches across the list instead of shrinking to its content.
        assert_eq!(
            row_in_list(measured, Some(10.0))?,
            (10.0, 190.0),
            "{measured}"
        );
        assert_eq!(row_in_list(measured, AUTO)?, (0.0, 200.0), "{measured}");
    }
    Ok(())
}

#[test]
fn a_popover_ignores_auto_margins_like_point_ones() -> TestResult {
    let mut native = Headless::new()?;
    let declaration = PopoverLayer {
        anchor: PopoverAnchor::Point([Finite::new(10.0)?, Finite::new(20.0)?]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: dekto_core::NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Tab,
        initial_focus: PopoverInitialFocus::First,
    };
    let props = Props {
        view: Layer::Popover(declaration).into(),
        style: Style {
            margin: Some(margin([AUTO, Some(20.0), AUTO, AUTO])),
            ..sized(100.0, 80.0)
        }
        .into(),
        ..Props::default()
    };
    native
        .handle()
        .submit(batch(vec![view(NODE, props), append(0, NODE)]))?;
    native.apply_next()?;
    let bounds = native.painted_bounds(id(NODE)).ok_or("popover absent")?;
    assert_eq!(
        (bounds.x, bounds.y, bounds.width, bounds.height),
        (10.0, 20.0, 100.0, 80.0)
    );
    Ok(())
}

/// Five 50-point items and a 38-point » in a bar with 8 points of trailing padding; the
/// » takes `button_margin`.
fn bar_with_button(button_margin: Option<Edges<MarginEdge>>) -> Vec<Op> {
    let mut children = vec![child_props(Child::Item(50.0)); 5];
    children.push(declaring(
        Some(Toolbar::Overflow),
        Style {
            margin: button_margin,
            ..rigid(38.0)
        },
    ));
    bar_of(
        Style {
            padding: Some(
                [0.0, 8.0, 0.0, 0.0]
                    .map(|edge| NonNegative::new(edge).unwrap())
                    .into(),
            ),
            ..bar_style()
        },
        children,
    )
}

/// tb-7 builds on this: an auto left margin on the » changes no concealment decision,
/// since a row short of space gives auto margins nothing and a row that fits does not
/// count the slack they take, and with no spacer shown the » ends at the trailing padding.
#[test]
fn an_auto_margin_on_the_button_keeps_every_decision_and_ends_it_at_the_trailing_padding()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut plain = Window::new(&mut app, 300.0, bar_with_button(None))?;
    let mut pushed = Window::new(
        &mut app,
        300.0,
        bar_with_button(Some(margin([Some(0.0), Some(0.0), Some(0.0), AUTO]))),
    )?;
    let button = CHILD + 5;
    let mut shown_with_items_hidden = 0;
    for width in (60..=300).rev().chain(60..=300) {
        let points = f32::from(u16::try_from(width)?);
        plain.resize(points);
        pushed.resize(points);
        let hidden = plain.hidden();
        assert_eq!(pushed.hidden(), hidden, "at {width} points");
        for item in (0..5).filter(|item| !hidden.contains(item)) {
            assert_eq!(
                pushed.bounds(CHILD + item)?,
                plain.bounds(CHILD + item)?,
                "item {item} at {width} points"
            );
        }
        if !hidden.contains(&5) {
            shown_with_items_hidden += 1;
            assert_eq!(
                pushed.bounds(button)?.right(),
                gpui::px(points - 8.0),
                "» at {width} points"
            );
            assert_eq!(pushed.bounds(button)?.size, plain.bounds(button)?.size);
        }
    }
    assert!(shown_with_items_hidden > 0);
    assert_eq!(pushed.bounds(BAR)?, plain.bounds(BAR)?);
    Ok(())
}

/// The element renderer predates position and inset, so absolute boxes are checked
/// here: with both insets of an axis set, auto margins share the free space between
/// them (both centre the box); with an auto inset they are zero.
#[test]
fn auto_margins_centre_an_absolute_box_between_two_set_insets() -> TestResult {
    let inset = |value: Option<f64>| {
        value.map_or(SignedLength::Auto, |points| {
            SignedLength::Points(Finite::new(points).unwrap())
        })
    };
    let absolute = |insets: [Option<f64>; 4]| Style {
        position: Some(dekto_core::Position::Absolute),
        inset: Some(Edges::from(insets.map(inset))),
        margin: Some(margin([AUTO; 4])),
        ..sized(100.0, 40.0)
    };
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            view(CONTAINER, styled(sized(200.0, 100.0))),
            view(NODE, styled(absolute([Some(0.0); 4]))),
            view(
                NODE + 1,
                styled(absolute([Some(0.0), AUTO, Some(0.0), Some(10.0)])),
            ),
            append(CONTAINER, NODE),
            append(CONTAINER, NODE + 1),
            append(0, CONTAINER),
        ],
    )?;
    assert_eq!(origin(cx, &entity, NODE), (50.0, 30.0));
    assert_eq!(origin(cx, &entity, NODE + 1), (10.0, 30.0));
    Ok(())
}
