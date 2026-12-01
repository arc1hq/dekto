//! Toolbar overflow activation and accessibility (tb-3): activating a bar's » while it
//! conceals an item posts one `toolbar_overflow` listing the concealed items in child
//! order, never a space, in place of `press`, through each of the five press sites
//! (pointer click, Enter, Space release, assistive Press and an automatic focus group);
//! a » with nothing to list posts `press` as before. Concealed members are absent from
//! the accessibility tree, and the » publishes while shown with the role, label and
//! `expanded` state JS declares. Bars are built with [`super::toolbar_overflow`]'s
//! harness in GPUI's scale-1 test window.
use super::toolbar_overflow::{
    BAR, CHILD, Child, Window, bar, bar_declaration, bar_of, child_props, grouped,
};
use super::*;
use crate::retained::a11y::AccessibilityAction;
use gpui::{TestAppContext, accesskit};
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityState, AccessibilityText, FocusGroupActivation,
    Patch, PropsPatch,
};

/// High, standard, an 8-point space, standard, low, then a 38-point button, in a focus
/// group with `activation`. Members leave low first, then trailing standard ones (the
/// space among them), then high: at 160 points the low item, the trailing standard item
/// and the space are concealed (need 154), so the order they left in (4, 3, 2) differs
/// from child order and the space has no row.
fn mixed(activation: FocusGroupActivation) -> Vec<Op> {
    grouped(
        bar(&[
            Child::High(50.0),
            Child::Item(50.0),
            Child::Space(8.0),
            Child::Item(50.0),
            Child::Low(50.0),
            Child::Button(38.0),
        ]),
        activation,
    )
}

/// The one event every activation of `mixed`'s button posts at 160 points.
fn listing() -> [(u64, Option<Vec<u64>>); 1] {
    [(CHILD + 5, Some(vec![CHILD + 3, CHILD + 4]))]
}

/// Presses and overflow activations since the last take, as `(node, items)` with
/// `None` for a press; other events are dropped.
fn activations(window: &Window) -> Vec<(u64, Option<Vec<u64>>)> {
    window
        .take_events()
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Press => Some((event.node.get(), None)),
            EventKind::ToolbarOverflow(overflow) => Some((
                event.node.get(),
                Some(overflow.items().iter().map(|item| item.get()).collect()),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_click_enter_space_and_assistive_press_on_the_button_each_post_one_overflow_event() -> TestResult
{
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, mixed(FocusGroupActivation::Manual))?;
    window.resize(160.0);
    assert_eq!(window.hidden(), [2, 3, 4]);
    window.take_events();
    // The button sits after the high item and the first standard one, at 116 to 154.
    window.click((135.0, 15.0));
    assert_eq!(activations(&window), listing(), "pointer click");
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    window.key("enter");
    assert_eq!(activations(&window), listing(), "Enter");
    window.key("space");
    assert_eq!(activations(&window), listing(), "Space release");
    window.act(CHILD + 5, AccessibilityAction::Click);
    window.cx.run_until_parked();
    assert_eq!(activations(&window), listing(), "assistive Press");
    // Items keep their press.
    window.click((80.0, 15.0));
    assert_eq!(activations(&window), [(CHILD + 1, None)]);
    window.key("enter");
    assert_eq!(activations(&window), [(CHILD + 1, None)]);
    Ok(())
}

#[test]
fn an_automatic_group_that_moves_to_the_button_posts_one_overflow_event() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, mixed(FocusGroupActivation::Automatic))?;
    window.resize(160.0);
    assert_eq!(window.hidden(), [2, 3, 4]);
    window.click((80.0, 15.0));
    assert_eq!(activations(&window), [(CHILD + 1, None)]);
    window.key("right");
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    assert_eq!(activations(&window), listing());
    window.key("left");
    assert_eq!(activations(&window), [(CHILD + 1, None)]);
    Ok(())
}

#[test]
fn a_button_whose_bar_no_longer_conceals_anything_posts_a_plain_press() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, mixed(FocusGroupActivation::Manual))?;
    window.resize(160.0);
    window.click((135.0, 15.0));
    assert_eq!(activations(&window), listing());
    // Ending the bar prunes core's whole set; the button is an ordinary child that
    // keeps its focus, and the hidden items it listed are shown.
    window.commit(vec![bar_declaration(Patch::Reset)])?;
    window.resize(400.0);
    assert_eq!(window.hidden(), [0_u64; 0]);
    assert_eq!(window.focus_target(), Some(id(CHILD + 5)));
    window.key("enter");
    assert_eq!(activations(&window), [(CHILD + 5, None)]);
    window.act(CHILD + 5, AccessibilityAction::Click);
    window.cx.run_until_parked();
    assert_eq!(activations(&window), [(CHILD + 5, None)]);
    // 50 + 8 + 50 + 8 + 8 + 8 + 50 + 8 + 50 + 8 = 248: the button follows every item.
    window.click((260.0, 15.0));
    assert_eq!(activations(&window), [(CHILD + 5, None)]);
    Ok(())
}

/// An accessibility declaration of `role` with `label` and an `expanded` state.
fn described(role: AccessibilityRole, label: &str, expanded: Option<bool>) -> Accessibility {
    Accessibility {
        role: Some(role),
        label: AccessibilityText::new(label.to_owned()).unwrap(),
        state: AccessibilityState {
            expanded,
            ..AccessibilityState::default()
        },
        ..Accessibility::default()
    }
}

/// `mixed`'s children as tb-4 declares them: a labelled toolbar of labelled buttons,
/// whose button reads "More toolbar items", collapsed.
fn labelled() -> Vec<Op> {
    let children = [
        Child::High(50.0),
        Child::Item(50.0),
        Child::Space(8.0),
        Child::Item(50.0),
        Child::Low(50.0),
        Child::Button(38.0),
    ];
    let mut ops = bar_of(
        super::toolbar_overflow::bar_style(),
        children
            .into_iter()
            .enumerate()
            .map(|(index, child)| {
                let mut props = child_props(child);
                props.accessibility = match child {
                    Child::Space(_) => None,
                    Child::Button(_) => Some(Box::new(described(
                        AccessibilityRole::Button,
                        "More toolbar items",
                        Some(false),
                    ))),
                    _ => Some(Box::new(described(
                        AccessibilityRole::Button,
                        &format!("Item {index}"),
                        None,
                    ))),
                };
                props
            })
            .collect(),
    );
    let Some(Op::Create {
        kind: Kind::View(props),
        ..
    }) = ops.first_mut()
    else {
        panic!("the bar is created first");
    };
    props.accessibility = Some(Box::new(described(
        AccessibilityRole::Toolbar,
        "Tools",
        None,
    )));
    ops
}

/// The published children of the bar, by node.
fn published_children(window: &mut Window) -> Vec<u64> {
    let update = window.accessibility();
    let (_, bar) = update
        .nodes
        .iter()
        .find(|(node, _)| *node == accesskit::NodeId(BAR))
        .expect("the bar publishes");
    bar.children().iter().map(|child| child.0).collect()
}

#[test]
fn concealed_members_leave_the_accessibility_tree_and_the_button_publishes_while_shown()
-> TestResult {
    let mut app = TestAppContext::single();
    let mut window = Window::new(&mut app, 300.0, labelled())?;
    assert_eq!(
        published_children(&mut window),
        [CHILD, CHILD + 1, CHILD + 3, CHILD + 4]
    );
    assert!(window.accessibility_node(CHILD + 5).is_none());
    window.resize(160.0);
    assert_eq!(window.hidden(), [2, 3, 4]);
    assert_eq!(
        published_children(&mut window),
        [CHILD, CHILD + 1, CHILD + 5]
    );
    assert!(window.accessibility_node(CHILD + 3).is_none());
    assert!(window.accessibility_node(CHILD + 4).is_none());
    let button = window
        .accessibility_node(CHILD + 5)
        .expect("the button publishes");
    assert_eq!(button.role(), accesskit::Role::Button);
    assert_eq!(button.label(), Some("More toolbar items"));
    assert_eq!(button.is_expanded(), Some(false));
    assert!(button.supports_action(accesskit::Action::Click));
    // While its menu is open JS declares it expanded.
    window.commit(vec![Op::Patch {
        id: id(CHILD + 5),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(described(
                AccessibilityRole::Button,
                "More toolbar items",
                Some(true),
            )))),
            ..PropsPatch::default()
        },
    }])?;
    let button = window
        .accessibility_node(CHILD + 5)
        .expect("the button publishes");
    assert_eq!(button.is_expanded(), Some(true));
    window.resize(300.0);
    assert_eq!(
        published_children(&mut window),
        [CHILD, CHILD + 1, CHILD + 3, CHILD + 4]
    );
    assert!(window.accessibility_node(CHILD + 5).is_none());
    Ok(())
}
