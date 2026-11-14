//! `initial_focus: "checked"` on menu popovers (PICK-P3b). Nothing here answers a
//! queued event, so every assertion holds while the JS thread is blocked.
use super::super::{Renderer, focus::LastInput};
use crate::headless::Headless;
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityState, Batch, Checked, Color, EventKind, Finite,
    Kind, Layer, Length, Modifiers, NodeId, NonNegative, Op, PopoverAlign, PopoverAnchor,
    PopoverInitialFocus, PopoverLayer, PopoverNavigation, PopoverSide, Props, Scroll, Style, Tree,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const LAYER: u64 = 70000;

const RING: [u8; 4] = [0, 180, 0, 255];

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("fixture ID: {error}"))
}

fn sized(width: f64, height: f64) -> Style {
    let points = |value: f64| {
        Length::Points(
            NonNegative::new(value).unwrap_or_else(|error| unreachable!("fixture length: {error}")),
        )
    };
    Style {
        width: Some(points(width)),
        height: Some(points(height)),
        shrink: Some(NonNegative::ZERO),
        ..Style::default()
    }
}

fn view(value: u64, props: Props) -> Op {
    Op::Create {
        id: id(value),
        kind: Kind::View(props),
    }
}

fn append(parent: u64, child: u64) -> Op {
    Op::Append {
        parent: id(parent),
        child: id(child),
    }
}

fn layer(navigation: PopoverNavigation, initial_focus: PopoverInitialFocus) -> Op {
    let declaration = PopoverLayer {
        anchor: PopoverAnchor::Point(
            [Finite::new(0.0).unwrap_or_else(|error| unreachable!("fixture point: {error}")); 2],
        ),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation,
        initial_focus,
    };
    view(
        LAYER,
        Props {
            view: Layer::Popover(declaration).into(),
            focusable: true,
            ..Props::default()
        },
    )
}

/// One menu item: what decides whether the open may land on it.
#[derive(Clone, Copy)]
struct Item {
    id: u64,
    focusable: bool,
    hidden: bool,
    checked: Option<Checked>,
    role: Option<AccessibilityRole>,
}

impl Item {
    fn plain(id: u64) -> Self {
        Self {
            id,
            focusable: true,
            hidden: false,
            checked: None,
            role: None,
        }
    }

    fn checked(id: u64) -> Self {
        Self {
            checked: Some(Checked::True),
            role: Some(AccessibilityRole::MenuItemRadio),
            ..Self::plain(id)
        }
    }

    fn props(self) -> Props {
        let declared = Accessibility {
            role: self.role,
            state: AccessibilityState {
                checked: self.checked,
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        };
        Props {
            focusable: self.focusable,
            hidden: self.hidden,
            press: true,
            accessibility: Some(Box::new(declared)),
            focus_style: Style {
                background: Some(Color::from(RING)),
                ..Style::default()
            }
            .into(),
            style: sized(100.0, 20.0).into(),
            ..Props::default()
        }
    }
}

fn menu_ops(
    navigation: PopoverNavigation,
    initial_focus: PopoverInitialFocus,
    items: &[Item],
) -> Vec<Op> {
    let mut ops = vec![layer(navigation, initial_focus), append(0, LAYER)];
    for item in items {
        ops.extend([view(item.id, item.props()), append(LAYER, item.id)]);
    }
    ops
}

/// Opens `ops` after a key-down or a pointer press, the two modalities MENU-S4 records.
fn open(ops: Vec<Op>, keyboard: bool) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    if keyboard {
        renderer.key(&mut tree, "enter", Modifiers::default(), true, false);
    }
    assert_eq!(renderer.focus.last_input == LastInput::Keyboard, keyboard);
    let changes = tree.apply(Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    Ok((tree, renderer))
}

/// Skipped candidates come first: unchecked, disabled, hidden, a focusable child of a
/// hidden item, and `mixed`. Two items are checked; the earlier one, 70006, wins.
fn decoys() -> Vec<Item> {
    vec![
        Item {
            checked: Some(Checked::False),
            ..Item::plain(70001)
        },
        Item {
            focusable: false,
            ..Item::checked(70002)
        },
        Item {
            hidden: true,
            ..Item::checked(70003)
        },
        Item {
            checked: Some(Checked::Mixed),
            ..Item::plain(70004)
        },
        Item::plain(70005),
        Item::checked(70006),
        Item::checked(70007),
        Item::plain(70008),
    ]
}

fn decoy_ops(navigation: PopoverNavigation, initial_focus: PopoverInitialFocus) -> Vec<Op> {
    let mut ops = menu_ops(navigation, initial_focus, &decoys());
    let mut nested = Item::checked(70009);
    nested.role = None;
    ops.extend([view(nested.id, nested.props()), append(70003, nested.id)]);
    ops
}

#[test]
fn both_open_modalities_focus_the_first_eligible_checked_item() -> TestResult {
    for keyboard in [false, true] {
        let (mut tree, mut renderer) = open(
            decoy_ops(PopoverNavigation::Menu, PopoverInitialFocus::Checked),
            keyboard,
        )?;
        assert_eq!(
            renderer.focus.target,
            Some(id(70006)),
            "keyboard {keyboard}"
        );
        assert_eq!(renderer.focus.visible, keyboard);
        assert_eq!(renderer.focus.reveal, Some(id(70006)));
        let focused: Vec<_> = renderer
            .focus_events()
            .into_iter()
            .filter(|event| matches!(event.kind, EventKind::Focus | EventKind::Blur))
            .collect();
        assert_eq!(focused.len(), 1);
        assert_eq!(focused.first().map(|event| event.node), Some(id(70006)));
        for (name, expected) in [("down", 70007), ("down", 70008), ("down", 70001)] {
            renderer.key(&mut tree, name, Modifiers::default(), true, false);
            assert_eq!(renderer.focus.target, Some(id(expected)), "{name}");
            assert!(renderer.focus.visible);
        }
    }
    Ok(())
}

#[test]
fn down_from_a_checked_last_item_wraps_to_the_first() -> TestResult {
    let mut last = Item::checked(70003);
    last.role = None;
    let items = [Item::plain(70001), Item::plain(70002), last];
    for keyboard in [false, true] {
        let (mut tree, mut renderer) = open(
            menu_ops(
                PopoverNavigation::Menu,
                PopoverInitialFocus::Checked,
                &items,
            ),
            keyboard,
        )?;
        assert_eq!(renderer.focus.target, Some(id(70003)));
        assert_eq!(renderer.focus.visible, keyboard);
        renderer.key(&mut tree, "down", Modifiers::default(), true, false);
        assert_eq!(renderer.focus.target, Some(id(70001)));
        assert!(renderer.focus.visible);
    }
    Ok(())
}

#[test]
fn without_an_eligible_checked_item_the_first_rules_apply() -> TestResult {
    let mut unchecked = decoys();
    for item in &mut unchecked {
        if item.id == 70006 || item.id == 70007 {
            item.checked = Some(Checked::False);
        }
    }
    for keyboard in [false, true] {
        let expected = Some(id(if keyboard { 70001 } else { LAYER }));
        for ops in [
            menu_ops(
                PopoverNavigation::Menu,
                PopoverInitialFocus::Checked,
                &unchecked,
            ),
            decoy_ops(PopoverNavigation::Menu, PopoverInitialFocus::First),
        ] {
            let (_, renderer) = open(ops, keyboard)?;
            assert_eq!(renderer.focus.target, expected, "keyboard {keyboard}");
            assert_eq!(renderer.focus.visible, keyboard);
            assert_eq!(renderer.focus.reveal, expected);
        }
    }
    Ok(())
}

#[test]
fn tab_navigation_ignores_initial_focus_checked() -> TestResult {
    for keyboard in [false, true] {
        let (mut tree, mut renderer) = open(
            decoy_ops(PopoverNavigation::Tab, PopoverInitialFocus::Checked),
            keyboard,
        )?;
        // Modal initial focus: the layer itself is first in pre-order.
        assert_eq!(renderer.focus.target, Some(id(LAYER)));
        renderer.key(&mut tree, "down", Modifiers::default(), true, false);
        assert_eq!(renderer.focus.target, Some(id(LAYER)));
    }
    Ok(())
}

#[test]
fn a_checked_item_far_down_a_scroll_view_is_revealed_and_ringed_by_keyboard() -> TestResult {
    const SCROLL: u64 = 70001;
    const FIRST: u64 = 70002;
    const CHECKED: u64 = FIRST + 90;
    for keyboard in [false, true] {
        let mut native = Headless::new()?;
        if keyboard {
            native.key("enter", Modifiers::default(), true, false);
        }
        let mut ops = vec![
            layer(PopoverNavigation::Menu, PopoverInitialFocus::Checked),
            append(0, LAYER),
            view(
                SCROLL,
                Props {
                    scroll: Scroll::Vertical,
                    style: sized(100.0, 60.0).into(),
                    ..Props::default()
                },
            ),
            append(LAYER, SCROLL),
        ];
        for item in FIRST..FIRST + 100 {
            let declared = if item == CHECKED {
                Item::checked(item)
            } else {
                Item::plain(item)
            };
            ops.extend([view(item, declared.props()), append(SCROLL, item)]);
        }
        native.handle().submit(Batch {
            version: tansy_core::PROTOCOL_VERSION,
            ops,
        })?;
        native.apply_next()?;
        assert!(
            native
                .take_events()
                .iter()
                .any(|event| event.node == id(CHECKED) && event.kind == EventKind::Focus)
        );
        let checked = native
            .painted_bounds(id(CHECKED))
            .ok_or("checked item not revealed")?;
        let viewport = native
            .painted_bounds(id(SCROLL))
            .ok_or("viewport not painted")?;
        assert!(
            checked.y >= viewport.y && checked.y + checked.height <= viewport.y + viewport.height
        );
        assert_eq!(
            native.painted_background(id(CHECKED)) == Some(Color::from(RING)),
            keyboard
        );
        native.key("down", Modifiers::default(), true, false);
        assert!(
            native
                .take_events()
                .iter()
                .any(|event| event.node == id(CHECKED + 1) && event.kind == EventKind::Focus)
        );
        assert_eq!(
            native.painted_background(id(CHECKED + 1)),
            Some(Color::from(RING))
        );
    }
    Ok(())
}
