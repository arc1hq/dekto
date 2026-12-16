//! The v58 `toolbar` declaration's derived state (tb-1b, tb-2): a bar, an item and an
//! overflow button built by hand go through create, attach, a `bar` patch both ways,
//! native concealment of the item, the button moving out of its bar and back, and
//! pointer and keyboard input; after each step layout and paint agree with core's
//! visibility rule (which conceals the button while nothing is concealed) and
//! accessibility's focus is published.
use super::{fixtures::*, support::TestWindow, toolbar_overflow::restyle, *};
use dekto_core::{
    Chevron, ChevronDirection, Color, Patch, PropsPatch, Toolbar, ToolbarPriority,
    ViewDeclarations, ViewPatch,
};

const BAR: u64 = 65_536;

const ITEM: u64 = 65_537;

const BUTTON: u64 = 65_538;

fn declaring(toolbar: Toolbar, chevron: Option<Chevron>, style: Style) -> Props {
    Props {
        press: !matches!(toolbar, Toolbar::Bar),
        focusable: (!matches!(toolbar, Toolbar::Bar)).into(),
        style: style.into(),
        view: ViewDeclarations {
            toolbar: Some(toolbar),
            chevron,
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

fn bar_patch(update: Patch<Toolbar>) -> Op {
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

fn concealed(window: &mut TestWindow, node: u64) -> bool {
    let mut result = false;
    window.update(|_, tree| {
        result = tree.get(id(node)).is_some_and(NodeRef::natively_concealed);
    });
    result
}

/// The bar, its low-priority item and its overflow button drawing the `double_right`
/// mark, attached under the root and drawn once.
fn mounted(app: &mut TestAppContext) -> Result<TestWindow, Box<dyn Error>> {
    let mark = Chevron {
        direction: ChevronDirection::DoubleRight,
        color: Color {
            r: 60,
            g: 60,
            b: 67,
            a: 255,
        }
        .into(),
        inactive_color: None,
    };
    let mut window = TestWindow::new(
        app,
        vec![
            view(
                BAR,
                declaring(
                    Toolbar::Bar,
                    None,
                    Style {
                        direction: Some(dekto_core::Direction::Row),
                        ..sized(300.0, 40.0)
                    },
                ),
            ),
            view(
                ITEM,
                declaring(
                    Toolbar::Item {
                        priority: ToolbarPriority::Low,
                    },
                    None,
                    sized(50.0, 30.0),
                ),
            ),
            view(
                BUTTON,
                declaring(Toolbar::Overflow, Some(mark), sized(38.0, 30.0)),
            ),
            append(BAR, ITEM),
            append(BAR, BUTTON),
            append(0, BAR),
        ],
    )?;
    window.draw();
    Ok(window)
}

#[test]
fn a_declared_button_is_concealed_and_input_reaches_only_the_item() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(&mut app)?;
    // Core conceals a declared button under a bar from creation, and layout agrees.
    assert!(concealed(&mut window, BUTTON));
    assert!(!concealed(&mut window, ITEM));
    assert_eq!(window.painted(BUTTON), None);
    assert!(window.painted(ITEM).is_some());
    // The item is an ordinary pressable; the button's box takes no press.
    window.click((25.0, 15.0));
    window.click((69.0, 15.0));
    assert_eq!(
        window
            .take_events()
            .into_iter()
            .map(|event| (event.node, event.kind))
            .collect::<Vec<_>>(),
        [(id(ITEM), EventKind::Focus), (id(ITEM), EventKind::Press)]
    );
    // Tab passes over the concealed button; Enter and Space press the item only.
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(ITEM)));
    window.key("enter");
    window.key("space");
    assert!(window.take_events().iter().all(
        |event| event.node == id(ITEM) && !matches!(event.kind, EventKind::ToolbarOverflow(_))
    ));
    Ok(())
}

#[test]
fn patches_moves_and_native_concealment_keep_layout_in_step_with_core() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(&mut app)?;
    // A reset bar's button is an ordinary child: painted and reachable by Tab.
    window.commit(vec![bar_patch(Patch::Reset)])?;
    window.draw();
    assert!(!concealed(&mut window, BUTTON));
    assert!(window.painted(BUTTON).is_some());
    window.key("tab");
    window.key("tab");
    assert_eq!(window.focus_target(), Some(id(BUTTON)));
    assert_published_focus(&mut window);
    // A bar again: the button conceals at once and gives up focus.
    window.commit(vec![bar_patch(Patch::Set(Toolbar::Bar))])?;
    window.draw();
    assert!(concealed(&mut window, BUTTON));
    assert_eq!(window.painted(BUTTON), None);
    assert_ne!(window.focus_target(), Some(id(BUTTON)));
    assert_published_focus(&mut window);
    // Moved out while concealed, the button is an ordinary child of the root at once;
    // moved back, it conceals again.
    window.commit(vec![
        Op::Remove {
            parent: id(BAR),
            child: id(BUTTON),
        },
        append(0, BUTTON),
    ])?;
    assert!(!concealed(&mut window, BUTTON));
    assert!(window.painted(BUTTON).is_some());
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(BUTTON),
        },
        append(BAR, BUTTON),
    ])?;
    assert!(concealed(&mut window, BUTTON));
    assert_eq!(window.painted(BUTTON), None);
    // Too narrow for the item, which no longer shrinks, the bar conceals it natively
    // and shows the button.
    window.commit(vec![
        restyle(
            BAR,
            Style {
                direction: Some(dekto_core::Direction::Row),
                ..sized(40.0, 40.0)
            },
        ),
        restyle(
            ITEM,
            Style {
                shrink: Some(NonNegative::ZERO),
                ..sized(50.0, 30.0)
            },
        ),
    ])?;
    assert!(concealed(&mut window, ITEM));
    assert!(!concealed(&mut window, BUTTON));
    assert_eq!(window.painted(ITEM), None);
    assert!(window.painted(BUTTON).is_some());
    window.take_events();
    window.click((25.0, 15.0));
    assert!(
        window
            .take_events()
            .iter()
            .all(|event| event.node == id(BUTTON))
    );
    assert_published_focus(&mut window);
    // Moved out, the button is an ordinary child of the root, and the bar, which has
    // no button, conceals nothing.
    window.commit(vec![
        Op::Remove {
            parent: id(BAR),
            child: id(BUTTON),
        },
        append(0, BUTTON),
    ])?;
    assert!(!concealed(&mut window, ITEM));
    assert!(window.painted(ITEM).is_some());
    assert!(window.painted(BUTTON).is_some());
    window.key("tab");
    assert_published_focus(&mut window);
    // Moved back, both conceal as before.
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(BUTTON),
        },
        append(BAR, BUTTON),
    ])?;
    assert!(concealed(&mut window, ITEM));
    assert_eq!(window.painted(ITEM), None);
    assert!(window.painted(BUTTON).is_some());
    window.key("tab");
    assert_published_focus(&mut window);
    Ok(())
}

/// Asserts that a full accessibility update's focus is one of its nodes, even while
/// core and layout disagree about the button.
fn assert_published_focus(window: &mut TestWindow) {
    let update = window.accessibility();
    assert!(
        update.nodes.iter().any(|(node, _)| *node == update.focus),
        "focus {:?} is not published",
        update.focus
    );
}
