//! A Text directly in the View a press goes to is pressed with it (HUE-1), so a borderless
//! button darkens its title while it is held, wherever on the button the press is, with no
//! batch from JS and no layout.
use super::color_pairs::underline;
use super::support::{TestWindow, hsla};
use super::{fixtures::*, *};
use dekto_core::{Color, Focusable, Overlay, Patch, PropsPatch};

const BUTTON: u64 = 65_536;
const TITLE: u64 = 65_537;
/// A Text of the button that has a press of its own.
const LINK: u64 = 65_539;
/// A Text in a View in the button.
const INNER: u64 = 65_541;
const INNER_BOX: u64 = 65_543;
/// A Text beside the button.
const BESIDE: u64 = 65_544;
/// A Text that a test adds to the button.
const LATER: u64 = 65_546;

const REST: Color = Color {
    r: 120,
    g: 120,
    b: 120,
    a: 255,
};
const HELD: Color = Color {
    r: 10,
    g: 20,
    b: 30,
    a: 255,
};

fn ink(color: Color) -> Style {
    Style {
        color: Some(color.into()),
        ..Style::default()
    }
}

fn label() -> Props {
    Props {
        pressed_style: Overlay::new(ink(HELD)),
        ..styled(ink(REST))
    }
}

/// A Text of one letter, with its content in the node after it.
fn lettered(node: u64, props: Props) -> [Op; 3] {
    [
        text(node, props),
        raw(node + 1, "x"),
        append(node, node + 1),
    ]
}

/// A 200 x 100 button whose labels sit at its top left, and a Text beside it.
fn open(app: &mut TestAppContext) -> Result<TestWindow, Box<dyn Error>> {
    let mut link = label();
    link.press = true;
    let mut ops = vec![
        view(
            BUTTON,
            Props {
                focusable: Focusable::Keyboard,
                ..pressable(sized(200.0, 100.0))
            },
        ),
        append(0, BUTTON),
    ];
    ops.extend(lettered(TITLE, label()));
    ops.extend(lettered(LINK, link));
    ops.extend(lettered(INNER, label()));
    ops.push(view(INNER_BOX, Props::default()));
    ops.extend(lettered(BESIDE, label()));
    ops.extend([
        append(BUTTON, TITLE),
        append(BUTTON, LINK),
        append(BUTTON, INNER_BOX),
        append(INNER_BOX, INNER),
        append(0, BESIDE),
    ]);
    let mut window = TestWindow::open(app);
    window.commit(ops)?;
    Ok(window)
}

/// A point of the button away from everything in it.
const PADDING: (f32, f32) = (190.0, 90.0);

fn assert_inks(window: &mut TestWindow, expected: [(u64, Color); 4]) {
    for (node, color) in expected {
        assert_eq!(underline(window, node), Some(hsla(color)), "{node}");
    }
}

const AT_REST: [(u64, Color); 4] = [(TITLE, REST), (LINK, REST), (INNER, REST), (BESIDE, REST)];
const PRESSED: [(u64, Color); 4] = [(TITLE, HELD), (LINK, REST), (INNER, REST), (BESIDE, REST)];

#[::core::prelude::v1::test]
fn a_press_beside_the_title_darkens_it_until_release_with_no_event_and_no_layout() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let mut window = open(&mut app)?;
    assert_inks(&mut window, AT_REST);
    window.hover(PADDING);
    window.take_events();
    let before = window.counters();
    window.press(PADDING);
    assert_inks(&mut window, PRESSED);
    let work = window.counters() - before;
    assert_eq!((work.styled, work.layout_writes), (0, 0));
    assert!(window.take_events().is_empty(), "JS is told nothing");
    // The press holds while the pointer is elsewhere, and so does the ink.
    window.drag((400.0, 300.0));
    assert_inks(&mut window, PRESSED);
    window.release((400.0, 300.0));
    assert_inks(&mut window, AT_REST);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_held_space_darkens_the_title_too() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let mut window = open(&mut app)?;
    window.commit(vec![focus(BUTTON, true)])?;
    let space = gpui::Keystroke {
        key: "space".into(),
        ..gpui::Keystroke::default()
    };
    window.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    assert_inks(&mut window, PRESSED);
    window
        .cx
        .simulate_event(gpui::KeyUpEvent { keystroke: space });
    assert_inks(&mut window, AT_REST);
    Ok(())
}

#[::core::prelude::v1::test]
fn a_commit_during_the_hold_presses_a_new_title_and_releases_one_that_left() -> TestResult {
    let _probe = probe::enable();
    let mut app = TestAppContext::single();
    let mut window = open(&mut app)?;
    window.hover(PADDING);
    window.press(PADDING);
    let mut ops = Vec::from(lettered(LATER, label()));
    ops.push(append(BUTTON, LATER));
    window.commit(ops)?;
    assert_inks(&mut window, PRESSED);
    assert_eq!(underline(&mut window, LATER), Some(hsla(HELD)));
    // It moves out of the button.
    window.commit(vec![remove(BUTTON, LATER), append(0, LATER)])?;
    assert_eq!(underline(&mut window, LATER), Some(hsla(REST)));
    // The title takes a press of its own, so it is no longer the button's label.
    window.commit(one_patch(
        TITLE,
        PropsPatch {
            press: Patch::Set(true),
            ..PropsPatch::default()
        },
    ))?;
    assert_inks(&mut window, AT_REST);
    window.commit(one_patch(
        TITLE,
        PropsPatch {
            press: Patch::Set(false),
            ..PropsPatch::default()
        },
    ))?;
    assert_inks(&mut window, PRESSED);
    window.release(PADDING);
    assert_inks(&mut window, AT_REST);
    Ok(())
}
