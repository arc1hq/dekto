//! Toolbar overflow's native pass (tb-2): a `toolbar.bar` row conceals whole `item` and
//! `space` children, in priority order and trailing first within a priority, when its
//! content box cannot hold them at their natural widths, and shows its `overflow` child
//! (the » button) while an item is concealed. Bars are hand-built batches in GPUI's
//! scale-1 test window unless a test says otherwise, so logical points are device
//! pixels. Every child but the bar has `flexShrink: 0` unless a test says otherwise, as
//! tb-4's `ToolbarItem` and » will. With items `w` wide, gap `g`, a » `b` wide and `M`
//! for what the other children need, `k` hidden members need
//! `M + Σ shown (w + g) + (an item hidden ? b + g : 0) − g`, and a bar hides the fewest
//! members whose need fits.
use super::support::{TestWindow, test_window_harness};
use super::{fixtures::*, *};
use gpui::{TestAppContext, px, size};
use tansy_core::{
    Direction, Layer, Patch, PopoverAlign, PopoverAnchor, PopoverInitialFocus, PopoverLayer,
    PopoverNavigation, PopoverSide, PropsPatch, Toolbar, ToolbarPriority, ViewDeclarations,
    ViewPatch,
};

pub(super) const BAR: u64 = 65_536;

/// The first child; child `index` is `CHILD + index`.
pub(super) const CHILD: u64 = 65_537;

/// Height of every test window.
const HEIGHT: f32 = 200.0;

/// One child of a test bar, by role and width in points.
#[derive(Clone, Copy, Debug)]
pub(super) enum Child {
    /// A standard-priority item.
    Item(f64),
    Low(f64),
    High(f64),
    /// A `space` member of fixed width.
    Space(f64),
    /// A non-member that never conceals (a title or an app's own view).
    Fixed(f64),
    /// The » button.
    Button(f64),
}

pub(super) fn number(value: f64) -> NonNegative {
    NonNegative::new(value).unwrap()
}

/// A rigid `width` × 30 box: it neither grows nor shrinks.
pub(super) fn rigid(width: f64) -> Style {
    Style {
        shrink: Some(number(0.0)),
        ..sized(width, 30.0)
    }
}

/// Props declaring `toolbar` with `style`; items and the button take presses and focus.
pub(super) fn declaring(toolbar: Option<Toolbar>, style: Style) -> Props {
    let interactive = matches!(toolbar, Some(Toolbar::Item { .. } | Toolbar::Overflow));
    Props {
        press: interactive,
        focusable: interactive,
        style: style.into(),
        view: ViewDeclarations {
            toolbar,
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

/// The props of `child`.
pub(super) fn child_props(child: Child) -> Props {
    let item = |priority| Some(Toolbar::Item { priority });
    match child {
        Child::Item(width) => declaring(item(ToolbarPriority::Standard), rigid(width)),
        Child::Low(width) => declaring(item(ToolbarPriority::Low), rigid(width)),
        Child::High(width) => declaring(item(ToolbarPriority::High), rigid(width)),
        Child::Space(width) => declaring(Some(Toolbar::Space), rigid(width)),
        Child::Fixed(width) => declaring(None, rigid(width)),
        Child::Button(width) => declaring(Some(Toolbar::Overflow), rigid(width)),
    }
}

/// The bar's style: a 40-point row with an 8-point gap whose width never derives from
/// its children, stretched across the root column.
pub(super) fn bar_style() -> Style {
    Style {
        direction: Some(Direction::Row),
        gap: Some(number(8.0)),
        height: Some(points(40.0)),
        min_width: Some(points(0.0)),
        ..Style::default()
    }
}

/// A bar of `style` whose children have `children` props, in order, under the root.
pub(super) fn bar_of(style: Style, children: Vec<Props>) -> Vec<Op> {
    let mut ops = vec![view(BAR, declaring(Some(Toolbar::Bar), style))];
    for (node, props) in (CHILD..).zip(children) {
        ops.extend([view(node, props), append(BAR, node)]);
    }
    ops.push(append(0, BAR));
    ops
}

/// A bar of `style` holding `children` in order, under the root.
pub(super) fn bar_with(style: Style, children: &[Child]) -> Vec<Op> {
    bar_of(style, children.iter().copied().map(child_props).collect())
}

pub(super) fn bar(children: &[Child]) -> Vec<Op> {
    bar_with(bar_style(), children)
}

/// The window, sized so the bar's content box is the window's width.
pub(super) struct Window {
    base: TestWindow,
    /// How many children the bar was built with.
    children: u64,
}

test_window_harness!(Window);

impl Window {
    /// Wraps a test window already holding a bar of `children` children.
    pub(super) fn from_parts(base: TestWindow, children: u64) -> Self {
        Self { base, children }
    }

    /// A `width`-point window holding `ops`, drawn once.
    pub(super) fn new(
        app: &mut TestAppContext,
        width: f32,
        ops: Vec<Op>,
    ) -> Result<Self, Box<dyn Error>> {
        let mut base = TestWindow::open_sized(app, size(px(width), px(HEIGHT)));
        let children = ops
            .iter()
            .filter(|op| matches!(op, Op::Append { parent, .. } if parent.get() == BAR))
            .count();
        base.commit(ops)?;
        base.draw();
        Ok(Self {
            base,
            children: u64::try_from(children)?,
        })
    }

    /// Resizes the window to `width` points, which draws one frame.
    pub(super) fn resize(&mut self, width: f32) {
        self.cx.simulate_resize(size(px(width), px(HEIGHT)));
        self.cx.run_until_parked();
    }

    /// The bar's children core conceals, in child order.
    pub(super) fn concealed(&mut self) -> Vec<u64> {
        let children = self.children;
        let mut concealed = Vec::new();
        self.update(|_, tree| {
            concealed = (CHILD..CHILD + children)
                .filter(|&node| tree.get(id(node)).is_some_and(NodeRef::natively_concealed))
                .collect();
        });
        concealed
    }

    /// The bar's children the latest frame did not paint, in child order.
    pub(super) fn unpainted(&mut self) -> Vec<u64> {
        (CHILD..CHILD + self.children)
            .filter(|&node| self.painted(node).is_none())
            .collect()
    }

    /// The child indices concealed, which must be exactly the ones not painted.
    pub(super) fn hidden(&mut self) -> Vec<u64> {
        let concealed = self.concealed();
        assert_eq!(concealed, self.unpainted(), "core and paint disagree");
        concealed.into_iter().map(|node| node - CHILD).collect()
    }
}

/// Five 50-point items and a 38-point button: the need for 0 to 5 hidden items is 282,
/// 270, 212, 154, 96 and 38 points.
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

/// How many of `five`'s items a `width`-point bar hides.
fn five_hidden(width: u32) -> u64 {
    match width {
        282.. => 0,
        270..=281 => 1,
        212..=269 => 2,
        154..=211 => 3,
        96..=153 => 4,
        _ => 5,
    }
}

/// `five`'s concealed children with `count` hidden items: the trailing items, or the
/// button (child 5) while no item is hidden.
fn five_expected(count: u64) -> Vec<u64> {
    if count == 0 {
        vec![5]
    } else {
        (5 - count..5).collect()
    }
}

#[test]
fn a_bar_that_fits_hides_nothing_and_keeps_its_button_concealed() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 400.0, five())?;
    // The button is concealed (and so unpainted) while nothing else is.
    assert_eq!(window.hidden(), [5]);
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    Ok(())
}

#[test]
fn narrowing_and_widening_by_one_point_hide_trailing_items_at_fixed_widths() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, five())?;
    let sweep: Vec<u32> = (60..=300).rev().chain(60..=300).collect();
    for width in sweep {
        window.resize(f32::from(u16::try_from(width)?));
        assert_eq!(
            window.hidden(),
            five_expected(five_hidden(width)),
            "at {width} points"
        );
    }
    Ok(())
}

#[test]
fn the_first_item_hides_exactly_where_its_need_with_the_button_stops_fitting() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, five())?;
    // 282 points hold every item; the button and one gap are paid only once an item
    // hides, so 281.5 points hide one, which leaves 270.
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    window.resize(281.5);
    // The content box is not snapped to whole pixels.
    assert_eq!(window.bounds(BAR)?.size.width, px(281.5));
    assert_eq!(window.hidden(), [4]);
    // The button follows the last shown item.
    assert_eq!(window.bounds(CHILD + 5)?.origin.x, px(232.0));
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    Ok(())
}

#[test]
fn the_boundary_is_in_device_pixels_at_scale_two() -> TestResult {
    let mut app = TestAppContext::single();
    let mut base = TestWindow::open_scaled(&mut app, 2.0);
    base.cx.simulate_resize(size(px(300.0), px(HEIGHT)));
    base.commit(five())?;
    base.draw();
    let mut window = Window::from_parts(base, 6);
    // 564 device pixels are 282 points; one device pixel less hides an item. GPUI's
    // test window keeps whole device pixels at this scale.
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    window.resize(281.5);
    assert_eq!(window.bounds(BAR)?.size.width, px(281.5));
    assert_eq!(window.hidden(), [4]);
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    Ok(())
}

#[test]
fn jitter_toggles_once_per_crossing_and_never_on_one_side() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, five())?;
    let mut toggles = 0;
    let mut previous = window.hidden();
    for width in [282.0, 281.0, 282.0, 281.0, 282.0, 281.0] {
        window.resize(width);
        let hidden = window.hidden();
        toggles += usize::from(hidden != previous);
        previous = hidden;
    }
    assert_eq!(toggles, 5);
    // Below the threshold, staying below it changes nothing.
    for width in [280.0, 281.0, 279.0, 281.0, 270.0] {
        window.resize(width);
        assert_eq!(window.hidden(), [4], "at {width} points");
    }
    Ok(())
}

#[test]
fn low_items_hide_first_then_trailing_standard_ones_and_high_ones_last() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(
        &mut app,
        300.0,
        bar(&[
            Child::Item(50.0),
            Child::Low(50.0),
            Child::Item(50.0),
            Child::High(50.0),
            Child::Item(50.0),
            Child::Button(38.0),
        ]),
    )?;
    for (width, hidden) in [
        (281.0, vec![1]),
        (269.0, vec![1, 4]),
        (211.0, vec![1, 2, 4]),
        // The trailing high item outlives the leading standard one.
        (153.0, vec![0, 1, 2, 4]),
        (95.0, vec![0, 1, 2, 3, 4]),
    ] {
        window.resize(width);
        assert_eq!(window.hidden(), hidden, "at {width} points");
    }
    Ok(())
}

#[test]
fn fixed_children_never_conceal_and_count_at_their_width_with_a_gap_each() -> TestResult {
    let mut app = TestAppContext::single();
    // A 60-point title and an 8-point plain spacer need 84 points with their gaps.
    let mut window = Window::new(
        &mut app,
        300.0,
        bar(&[
            Child::Fixed(60.0),
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Fixed(8.0),
            Child::Item(50.0),
            Child::Button(38.0),
        ]),
    )?;
    window.resize(250.0);
    assert_eq!(window.hidden(), [5]);
    window.resize(249.0);
    assert_eq!(window.hidden(), [4]);
    window.resize(40.0);
    assert_eq!(window.hidden(), [1, 2, 4]);
    Ok(())
}

#[test]
fn a_plain_flexible_spacer_shrinks_to_nothing_before_an_item_hides() -> TestResult {
    let mut app = TestAppContext::single();
    let spacer = Props {
        style: Style {
            grow: Some(number(1.0)),
            basis: Some(points(0.0)),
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
            item(),
            spacer,
            item(),
            item(),
            child_props(Child::Button(38.0)),
        ],
    );
    let mut window = Window::new(&mut app, 300.0, ops)?;
    window.resize(175.0);
    assert_eq!(window.bounds(CHILD + 1)?.size.width, px(1.0));
    window.resize(174.0);
    assert_eq!(window.hidden(), [4]);
    window.resize(173.0);
    assert_eq!(window.hidden(), [3]);
    Ok(())
}

#[test]
fn a_button_wider_than_the_first_item_to_hide_skips_to_two() -> TestResult {
    let mut app = TestAppContext::single();
    // Three 30-point items need 106; one hidden needs 136 with the 60-point button,
    // two hidden need 98.
    let mut window = Window::new(
        &mut app,
        300.0,
        bar(&[
            Child::Item(30.0),
            Child::Item(30.0),
            Child::Item(30.0),
            Child::Button(60.0),
        ]),
    )?;
    window.resize(106.0);
    assert_eq!(window.hidden(), [3]);
    window.resize(105.0);
    assert_eq!(window.hidden(), [1, 2]);
    window.resize(98.0);
    assert_eq!(window.hidden(), [1, 2]);
    window.resize(97.0);
    assert_eq!(window.hidden(), [0, 1, 2]);
    window.resize(106.0);
    assert_eq!(window.hidden(), [3]);
    Ok(())
}

#[test]
fn a_space_leaves_in_its_turn_and_alone_keeps_the_button_concealed() -> TestResult {
    let mut app = TestAppContext::single();
    // The space leaves first among standard members, being the trailing one before
    // the high item; without the button it needs 166.
    let mut window = Window::new(
        &mut app,
        300.0,
        bar(&[
            Child::Item(50.0),
            Child::Item(50.0),
            Child::Space(8.0),
            Child::High(50.0),
            Child::Button(38.0),
        ]),
    )?;
    window.resize(182.0);
    assert_eq!(window.hidden(), [4]);
    window.resize(181.0);
    assert_eq!(window.hidden(), [2, 4]);
    window.resize(166.0);
    assert_eq!(window.hidden(), [2, 4]);
    window.resize(165.0);
    assert_eq!(window.hidden(), [1, 2]);
    window.resize(154.0);
    assert_eq!(window.hidden(), [1, 2]);
    window.resize(153.0);
    assert_eq!(window.hidden(), [0, 1, 2]);
    Ok(())
}

/// Makes the bar `ops` creates first a horizontal focus group without wrap, with
/// `activation`, as `Toolbar` declares one.
pub(super) fn grouped(mut ops: Vec<Op>, activation: tansy_core::FocusGroupActivation) -> Vec<Op> {
    let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    else {
        panic!("a bar's ops create the bar first");
    };
    props.focus_group = Some(tansy_core::FocusGroup::new(
        tansy_core::FocusGroupOrientation::Horizontal,
        false,
        activation,
    ));
    ops
}

/// A focus group bar of five items where 281 points hide the last.
pub(super) fn crowded() -> Vec<Op> {
    grouped(five(), tansy_core::FocusGroupActivation::Manual)
}

#[test]
fn a_concealed_item_takes_no_press_and_arrows_pass_over_it() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    window.take_events();
    // Past the button, where the item was.
    window.click((276.0, 15.0));
    assert!(
        window
            .take_events()
            .iter()
            .all(|event| event.node != id(CHILD + 4)),
    );
    window.click((200.0, 15.0));
    assert_eq!(window.focus_target(), Some(id(CHILD + 3)));
    window.key("right");
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    window.key("left");
    assert_eq!(window.focus_target(), Some(id(CHILD + 3)));
    Ok(())
}

/// A passive 50 × 20 popover below `anchor`, at the root.
pub(super) fn anchored(popover: u64, anchor: u64) -> Vec<Op> {
    let layer = Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(anchor)),
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: false,
            navigation: PopoverNavigation::None,
            initial_focus: PopoverInitialFocus::Checked,
        })
        .into(),
        style: sized(50.0, 20.0).into(),
        ..Props::default()
    };
    vec![view(popover, layer), append(0, popover)]
}

/// Focus events and close requests since the last take, as `kind:node`.
pub(super) fn focus_and_closes(window: &mut Window) -> Vec<String> {
    window
        .take_events()
        .into_iter()
        .filter_map(|event| {
            let kind = match event.kind {
                EventKind::Focus => "focus",
                EventKind::Blur => "blur",
                EventKind::RequestClose => "close",
                _ => return None,
            };
            Some(format!("{kind}:{}", event.node.get()))
        })
        .collect()
}

#[test]
fn concealing_an_item_closes_its_popovers_and_hands_its_focus_to_the_button_in_the_same_frame()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, crowded())?;
    window.click((257.0, 15.0));
    assert_eq!(window.focus_target(), Some(id(CHILD + 4)));
    let mut popovers = anchored(70_000, CHILD + 4);
    popovers.extend(anchored(70_001, CHILD + 3));
    window.commit(popovers)?;
    assert!(window.painted(70_000).is_some());
    focus_and_closes(&mut window);
    window.resize(281.0);
    assert_eq!(window.hidden(), [4]);
    // Focus moves on before the popovers are revalidated, so it is never cleared.
    assert_eq!(
        focus_and_closes(&mut window),
        [
            format!("blur:{}", CHILD + 4).as_str(),
            format!("focus:{}", CHILD + 5).as_str(),
            "close:70000"
        ]
    );
    assert_eq!(window.painted(70_000), None);
    assert!(window.painted(70_001).is_some());
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    // Shown again before JS closed it, the popover re-arms and draws, and focus
    // returns from the concealed button to the last item.
    window.resize(282.0);
    assert_eq!(window.hidden(), [5]);
    assert_eq!(
        focus_and_closes(&mut window),
        [
            format!("blur:{}", CHILD + 5).as_str(),
            format!("focus:{}", CHILD + 4).as_str()
        ]
    );
    window.draw();
    assert!(window.painted(70_000).is_some());
    Ok(())
}

/// Replaces `node`'s style.
pub(super) fn restyle(node: u64, style: Style) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            style: Patch::Set(style.into()),
            ..PropsPatch::default()
        },
    }
}

/// A patch of the bar's `toolbar` declaration.
pub(super) fn bar_declaration(update: Patch<Toolbar>) -> Op {
    Op::Patch {
        id: id(BAR),
        props: PropsPatch {
            view: ViewPatch {
                toolbar: update,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn a_bar_that_stops_being_one_shows_every_item_and_hides_its_button() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, five())?;
    window.resize(200.0);
    assert_eq!(window.hidden(), [2, 3, 4]);
    window.commit(vec![bar_declaration(Patch::Reset)])?;
    // Outside a bar, a declared button is an ordinary child.
    assert_eq!(window.hidden(), [0_u64; 0]);
    window.commit(vec![bar_declaration(Patch::Set(Toolbar::Bar))])?;
    assert_eq!(window.hidden(), [2, 3, 4]);
    Ok(())
}
