//! The v58 `toolbar` declaration before native overflow exists (tb-1b): a bar, an item
//! and an overflow button built by hand go through create, attach, a `bar` patch both
//! ways, the button moving out of its bar and back, pointer and keyboard input and a
//! native write of the concealed set without a panic and with accessibility's focus
//! always published, and core's visibility rule conceals the button while nothing is
//! concealed.
use super::{fixtures::*, support::TestWindow, *};
use tansy_core::{
    Chevron, ChevronDirection, Color, Patch, PropsPatch, Toolbar, ToolbarPriority,
    ViewDeclarations, ViewPatch,
};

const BAR: u64 = 65_536;

const ITEM: u64 = 65_537;

const BUTTON: u64 = 65_538;

fn declaring(toolbar: Toolbar, chevron: Option<Chevron>, style: Style) -> Props {
    Props {
        press: !matches!(toolbar, Toolbar::Bar),
        focusable: !matches!(toolbar, Toolbar::Bar),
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
        },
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
                        direction: Some(tansy_core::Direction::Row),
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
fn patches_moves_and_a_native_write_keep_accessibility_focus_published() -> TestResult {
    let mut app = TestAppContext::single();
    let mut window = mounted(&mut app)?;
    // Without native overflow, nothing re-derives the button's or the items' hidden
    // bits when a commit or a native write changes what core conceals (tb-2 adds
    // that). Until then these steps must stay panic-free and keep accessibility's
    // focus on a published node: core answers, and input, paint and the snapshot carry
    // on.
    window.commit(vec![bar_patch(Patch::Reset)])?;
    window.draw();
    assert!(!concealed(&mut window, BUTTON));
    window.key("tab");
    assert_published_focus(&mut window);
    window.commit(vec![bar_patch(Patch::Set(Toolbar::Bar))])?;
    window.draw();
    assert!(concealed(&mut window, BUTTON));
    assert_published_focus(&mut window);
    window.update(|_, tree| {
        tree.set_toolbar_concealed(id(BAR), &[id(ITEM)])
            .expect("a live item of a live bar");
    });
    window.draw();
    assert!(concealed(&mut window, ITEM));
    assert!(!concealed(&mut window, BUTTON));
    window.click((25.0, 15.0));
    window.key("tab");
    window.key("enter");
    window.draw();
    assert_published_focus(&mut window);
    // Moving the button out of its bar and back in, as JS may.
    window.commit(vec![
        Op::Remove {
            parent: id(BAR),
            child: id(BUTTON),
        },
        append(0, BUTTON),
    ])?;
    window.draw();
    window.key("tab");
    assert_published_focus(&mut window);
    window.commit(vec![
        Op::Remove {
            parent: id(0),
            child: id(BUTTON),
        },
        append(BAR, BUTTON),
    ])?;
    window.draw();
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
