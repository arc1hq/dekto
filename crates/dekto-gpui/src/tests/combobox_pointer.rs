//! Native combobox policy without a JS responder.
use super::super::Renderer;
use crate::tests::{
    batch,
    fixtures::{append, view},
    id,
};
use dekto_core::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn config(windowed: bool) -> ListConfig {
    ListConfig {
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(
            ItemExtent::new(20.0).unwrap_or_else(|error| unreachable!("extent: {error}")),
        ),
        windowed,
        outline: false,
        reorder: false,
        overscan: None,
        row_metadata: ListMetadata::default(),
        selection: Some(SelectionConfig {
            mode: SelectionMode::Single,
            allow_empty: true,
            highlight: SelectionHighlight::Native,
        }),
        stick_to_end: false,
    }
}

fn ops(windowed: bool) -> Vec<Op> {
    let mut ops = vec![
        Op::Create {
            id: id(65536),
            kind: Kind::TextInput(Box::new(TextInputProps {
                combobox: Some(Box::new(Combobox {
                    list: Some(id(65539)),
                    button: Some(id(65537)),
                })),
                submit: true,
                value: Some(String::new()),
                ..TextInputProps::default()
            })),
        },
        append(0, 65536),
        view(
            65537,
            Props {
                focusable: true.into(),
                press: true,
                ..Props::default()
            },
        ),
        append(0, 65537),
        view(
            65538,
            Props {
                view: Layer::Popover(PopoverLayer {
                    anchor: PopoverAnchor::Node(id(65536)),
                    navigation: PopoverNavigation::None,
                    side: PopoverSide::Bottom,
                    align: PopoverAlign::Start,
                    offset: NonNegative::ZERO,
                    match_width: false,
                    initial_focus: PopoverInitialFocus::First,
                })
                .into(),
                ..Props::default()
            },
        ),
        append(0, 65538),
        view(
            65539,
            Props {
                list: Some(Box::new(config(windowed))),
                ..Props::default()
            },
        ),
        append(65538, 65539),
    ];
    if windowed {
        ops.push(Op::ListRows(Box::new(
            ListRowsRequest::new(
                id(65539),
                1,
                100_000,
                Box::new([]),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 100_000,
                }]
                .into(),
            )
            .unwrap_or_else(|error| unreachable!("rows: {error}")),
        )));
    } else {
        for row in 65540..65543 {
            ops.extend([view(row, Props::default()), append(65539, row)]);
        }
        ops.push(Op::ListRows(Box::new(
            ListRowsRequest::new(
                id(65539),
                1,
                3,
                vec![ListRun { start: 0, count: 3 }].into(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 3,
                }]
                .into(),
            )
            .unwrap_or_else(|error| unreachable!("rows: {error}")),
        )));
    }
    ops
}

fn native(windowed: bool) -> Result<crate::headless::Headless, Box<dyn std::error::Error>> {
    native_with(windowed, false)
}

/// An input laid out right under the input, so the popup's first row lies over it.
const UNDER: u64 = 65_560;

/// `native`, with `under` adding a `TextInput` beneath the popup's first row.
fn native_with(
    windowed: bool,
    under: bool,
) -> Result<crate::headless::Headless, Box<dyn std::error::Error>> {
    let mut native = crate::headless::Headless::new()?;
    native.handle().submit(batch(sized_ops(windowed, under)?))?;
    native.apply_next()?;
    native.key("tab", Modifiers::default(), true, false);
    native.take_events();
    Ok(native)
}

/// [`ops`] with sizes: rows of 20 points, the button beside the input.
fn sized_ops(windowed: bool, under: bool) -> Result<Vec<Op>, Box<dyn std::error::Error>> {
    let mut operations = ops(windowed);
    if under {
        operations.extend([
            Op::Create {
                id: id(UNDER),
                kind: Kind::TextInput(Box::new(TextInputProps {
                    value: Some(String::new()),
                    ..TextInputProps::default()
                })),
            },
            append(0, UNDER),
        ]);
    }
    for operation in &mut operations {
        if let Op::Create { id: node, kind, .. } = operation {
            let properties = match kind {
                Kind::View(properties) => properties,
                Kind::TextInput(input) => &mut input.props,
                _ => continue,
            };
            let height = if *node == id(65536) || *node == id(65537) || *node == id(UNDER) {
                24.0
            } else {
                40.0
            };
            properties.style.width = Some(Length::Points(NonNegative::new(200.0)?));
            properties.style.height = Some(Length::Points(NonNegative::new(height)?));
            if *node == id(65537) {
                properties.style.position = Some(Position::Absolute);
                properties.style.inset = Some(Edges {
                    top: SignedLength::Points(Finite::new(0.0)?),
                    left: SignedLength::Points(Finite::new(220.0)?),
                    right: SignedLength::Auto,
                    bottom: SignedLength::Auto,
                });
            }
        }
    }
    Ok(operations)
}

fn row(
    native: &mut crate::headless::Headless,
    index: u16,
) -> Result<(f32, f32), Box<dyn std::error::Error>> {
    let bounds = native.painted_bounds(id(65539)).ok_or("list bounds")?;
    Ok((bounds.x + 10.0, bounds.y + f32::from(index) * 20.0 + 10.0))
}

#[test]
fn press_selects_release_commits_once_in_order_without_moving_focus() -> TestResult {
    let mut native = native(false)?;
    let position = row(&mut native, 1)?;
    native.press_down_with(position, 2, false);
    let events = native.take_events();
    assert!(
        matches!(events.as_slice(), [Event { kind: EventKind::SelectionChange(selection), .. }] if selection.cursor == Some(1) && selection.anchor == Some(1))
    );
    assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    native.release(position);
    let events = native.take_events();
    assert_eq!(
        events,
        vec![
            Event {
                node: id(65539),
                kind: EventKind::RowAction(RowAction {
                    row: id(65541),
                    index: 1
                })
            },
            Event {
                node: id(65538),
                kind: EventKind::RequestClose
            },
        ]
    );
    assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    assert!(native.painted_bounds(id(65538)).is_none());
    native.release(position);
    assert!(native.take_events().is_empty());
    Ok(())
}

/// CB-FIX-5's probe for CUA-5 C5-1: a row lying over another input highlights and
/// commits exactly as a row over empty page does, and the input beneath gets nothing.
#[test]
fn a_row_over_another_input_tracks_and_commits_like_any_row() -> TestResult {
    for (under, index) in [(false, 0_u16), (true, 0), (true, 1)] {
        let mut native = native_with(false, under)?;
        let position = row(&mut native, index)?;
        let beneath = native.painted_bounds(id(UNDER));
        assert_eq!(under, beneath.is_some());
        if let Some(beneath) = beneath.filter(|_| index == 0) {
            assert!(position.1 >= beneath.y && position.1 < beneath.y + beneath.height);
        }
        native.move_pointer(position);
        let events = native.take_events();
        assert!(
            matches!(events.as_slice(), [Event { kind: EventKind::SelectionChange(selection), .. }] if selection.cursor == Some(u32::from(index))),
            "under={under} row {index}: {events:?}"
        );
        native.press_down(position);
        assert!(native.take_events().is_empty());
        assert_eq!(native.blocking_test_focus(), Some(id(65536)));
        native.release(position);
        assert_eq!(
            native.take_events(),
            vec![
                Event {
                    node: id(65539),
                    kind: EventKind::RowAction(RowAction {
                        row: id(65540 + u64::from(index)),
                        index: u32::from(index),
                    })
                },
                Event {
                    node: id(65538),
                    kind: EventKind::RequestClose
                },
            ],
            "under={under} row {index}"
        );
        assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    }
    Ok(())
}

/// A click with Command alone held opens the popup and leaves the window behind, as macOS
/// does. The popup's rows then follow the pointer and take a click, as `AppKit`'s popup, a
/// window of its own, does, whether the click brings the window forward or not.
#[test]
fn the_rows_of_a_popup_opened_in_a_window_behind_track_and_commit() -> TestResult {
    let command = gpui::Modifiers::command();
    let action = |index: u16| {
        vec![
            Event {
                node: id(65539),
                kind: EventKind::RowAction(RowAction {
                    row: id(65540 + u64::from(index)),
                    index: u32::from(index),
                }),
            },
            Event {
                node: id(65538),
                kind: EventKind::RequestClose,
            },
        ]
    };
    for modifiers in [command, gpui::Modifiers::default()] {
        let mut window = open_behind()?;
        let first = window.bounds(65539)?.origin + gpui::point(gpui::px(10.0), gpui::px(10.0));
        let second = first + gpui::point(gpui::px(0.0), gpui::px(20.0));
        window.hover(first);
        assert_eq!(cursor(&window.take_events()), Some(0));
        window.hover(second);
        assert_eq!(cursor(&window.take_events()), Some(1));
        window.press_behind(second, modifiers);
        assert_eq!(window.take_events(), []);
        window.release(second);
        assert_eq!(window.take_events(), action(1), "{modifiers:?}");
        assert_eq!(window.focus_target(), Some(id(65536)));
    }
    // A popup that a window going behind closed takes no click that began before.
    let mut window = open_behind()?;
    let row = window.bounds(65539)?.origin + gpui::point(gpui::px(10.0), gpui::px(10.0));
    window.press_behind(row, gpui::Modifiers::default());
    window.activate();
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    window.take_events();
    window.release(row);
    assert_eq!(window.take_events(), []);
    Ok(())
}

/// `AppKit` takes Escape for the list of an `NSComboBox` in a window behind out of its own
/// app's event queue, so the window in front does not get it (prs-2). It leaves that window
/// every other key.
#[test]
fn escape_in_another_window_closes_a_popup_behind_and_goes_no_further() -> TestResult {
    const ROOT: u64 = 1;
    const FRONT: u64 = 65_601;
    let front_window = || -> Result<Vec<Op>, Box<dyn std::error::Error>> {
        Ok(vec![
            Op::OpenWindow {
                root: id(ROOT),
                window: WindowSpec::new(WindowExtent::new(300.0)?, WindowExtent::new(200.0)?),
            },
            view(
                FRONT,
                Props {
                    focusable: true.into(),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(100.0)?)),
                        height: Some(Length::Points(NonNegative::new(40.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(ROOT, FRONT),
        ])
    };
    let keys = |events: &[Event]| -> Vec<String> {
        let front = events.iter().filter(|event| event.node == id(FRONT));
        front
            .filter_map(|event| match &event.kind {
                EventKind::KeyDown { key, .. } => Some(key.as_str().to_owned()),
                _ => None,
            })
            .collect()
    };
    let close = Event {
        node: id(65538),
        kind: EventKind::RequestClose,
    };
    let mut behind = open_behind()?;
    behind.commit(front_window()?)?;
    let mut front = behind.beside(ROOT);
    front.activate();
    let control = front.bounds(FRONT)?.center();
    front.click(control);
    front.take_events();
    assert!(behind.painted(65538).is_some());
    for key in ["down", "enter", "a"] {
        front.key(key);
    }
    front.key_with("escape", gpui::Modifiers::command());
    let events = front.take_events();
    assert_eq!(keys(&events), ["down", "enter", "a", "escape"]);
    assert!(!events.contains(&close), "{events:?}");
    assert!(behind.painted(65538).is_some());

    front.key("escape");
    assert_eq!(
        front.take_events(),
        std::slice::from_ref(&close),
        "the front window hears nothing"
    );
    assert!(behind.painted(65538).is_none());
    assert_eq!(behind.focus_target(), Some(id(65536)));

    // The popup is gone, so the next one is the front window's.
    front.key("escape");
    let events = front.take_events();
    assert_eq!(keys(&events), ["escape"]);
    assert!(!events.contains(&close), "{events:?}");
    Ok(())
}

/// The last row a selection change put the highlight on.
fn cursor(events: &[Event]) -> Option<u32> {
    events.iter().rev().find_map(|event| match &event.kind {
        EventKind::SelectionChange(selection) => selection.cursor,
        _ => None,
    })
}

/// A window behind whose `ComboBox` a Command-click focused and then opened.
fn open_behind() -> Result<crate::tests::support::TestWindow, Box<dyn std::error::Error>> {
    let (mut popup, page): (Vec<_>, Vec<_>) = sized_ops(false, false)?
        .into_iter()
        .partition(|op| matches!(op, Op::Append { child, .. } if *child == id(65538)));
    let mut window = crate::tests::support::TestWindow::committed(page)?;
    window.cx.deactivate_window();
    window.cx.run_until_parked();
    let button = window.bounds(65537)?.center();
    window.press_behind(button, gpui::Modifiers::command());
    window.release(button);
    assert_eq!(window.focus_target(), Some(id(65536)));
    window.commit(std::mem::take(&mut popup))?;
    window.take_events();
    Ok(window)
}

#[test]
fn releasing_on_another_row_commits_nothing_and_keeps_the_popup() -> TestResult {
    let mut native = native(false)?;
    let pressed = row(&mut native, 0)?;
    let released = row(&mut native, 1)?;
    native.press_down(pressed);
    native.take_events();
    native.release(released);
    assert!(native.take_events().is_empty());
    assert!(native.painted_bounds(id(65538)).is_some());
    // The press still ended: a second release there commits nothing either.
    native.release(released);
    assert!(native.take_events().is_empty());
    Ok(())
}

#[test]
fn releasing_outside_the_popup_closes_it_without_a_commit() -> TestResult {
    // Outside everything, and on the anchored input itself (AppKit: N12).
    for released in [(600.0, 400.0), (100.0, 12.0)] {
        let mut native = native(false)?;
        let pressed = row(&mut native, 0)?;
        native.press_down(pressed);
        native.take_events();
        native.release(released);
        assert_eq!(
            native.take_events(),
            vec![Event {
                node: id(65538),
                kind: EventKind::RequestClose
            }]
        );
        assert!(native.painted_bounds(id(65538)).is_none());
        assert_eq!(native.blocking_test_focus(), Some(id(65536)));
        // The popup is gone: Down no longer moves a highlight natively.
        native.key("down", Modifiers::default(), false, false);
        assert!(
            !native
                .take_events()
                .iter()
                .any(|event| matches!(event.kind, EventKind::SelectionChange(_)))
        );
    }
    Ok(())
}

/// HUE-1: a press on a keyboard-only button outside the popup closes it, as any press
/// outside does, and the input keeps the focus.
#[test]
fn pressing_a_keyboard_only_button_outside_closes_the_popup_and_keeps_the_inputs_focus()
-> TestResult {
    const OUTSIDE: u64 = 65_561;
    let mut native = native(false)?;
    native.handle().submit(batch(vec![
        view(
            OUTSIDE,
            Props {
                focusable: Focusable::Keyboard,
                press: true,
                style: Style {
                    width: Some(Length::Points(NonNegative::new(50.0)?)),
                    height: Some(Length::Points(NonNegative::new(20.0)?)),
                    position: Some(Position::Absolute),
                    inset: Some(Edges {
                        top: SignedLength::Points(Finite::new(300.0)?),
                        left: SignedLength::Points(Finite::new(400.0)?),
                        right: SignedLength::Auto,
                        bottom: SignedLength::Auto,
                    }),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
        ),
        append(0, OUTSIDE),
    ]))?;
    native.apply_next()?;
    native.render_pass();
    native.take_events();
    let position = native
        .painted_bounds(id(OUTSIDE))
        .ok_or("button not painted")?
        .center();
    native.press_down(position);
    native.release(position);
    let events = native.take_events();
    assert_eq!(
        events
            .iter()
            .map(|event| (event.node, event.kind.clone()))
            .collect::<Vec<_>>(),
        [
            (id(65538), EventKind::RequestClose),
            (id(OUTSIDE), EventKind::Press),
        ]
    );
    assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    Ok(())
}

#[test]
fn placeholder_press_and_release_never_commit() -> TestResult {
    let mut native = native(true)?;
    let position = row(&mut native, 1)?;
    native.press_down(position);
    native.take_events();
    native.release(position);
    assert!(native.take_events().is_empty());
    assert!(native.painted_bounds(id(65538)).is_some());
    Ok(())
}

#[test]
fn real_moves_track_but_commit_rehover_and_leaving_preserve_highlight() -> TestResult {
    let mut native = native(false)?;
    let first = row(&mut native, 0)?;
    native.move_pointer(first);
    assert!(native.take_events().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(selection) if selection.cursor == Some(0))));
    native.key("down", Modifiers::default(), true, false);
    native.take_events();
    native.handle().submit(batch(Vec::new()))?;
    native.apply_next()?;
    native.next_frame();
    assert!(native.take_events().is_empty());
    // An unchanged coordinate is not a new pointer move.
    native.move_pointer(first);
    assert!(native.take_events().is_empty());
    native.move_pointer((first.0 + 1.0, first.1));
    assert!(native.take_events().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(selection) if selection.cursor == Some(0))));
    native.exit_pointer();
    assert!(native.take_events().is_empty());
    assert_eq!(
        native.scroll_offset(id(65539)).map(|offset| offset.y),
        Some(0.0)
    );
    assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    Ok(())
}

#[test]
fn button_focuses_input_and_still_delivers_press() -> TestResult {
    let mut native = native(false)?;
    native.key("tab", Modifiers::default(), true, false);
    assert_eq!(native.blocking_test_focus(), Some(id(65537)));
    let position = native.painted_bounds(id(65537)).ok_or("button")?.center();
    native.take_events();
    native.press_down(position);
    assert_eq!(native.blocking_test_focus(), Some(id(65536)));
    native.take_events();
    native.release(position);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| event.node == id(65537) && event.kind == EventKind::Press)
    );
    Ok(())
}

#[test]
fn button_subtree_focus_has_no_focus_visible_and_map_tracks_patches() -> TestResult {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let mut operations = ops(false);
    operations.extend([view(65550, Props::default()), append(65537, 65550)]);
    let changes = tree.apply(batch(operations))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(65537)), true);
    renderer.pointer_focus(&tree, Some(id(65550)));
    assert_eq!(renderer.focus.target, Some(id(65536)));
    assert!(!renderer.focus.visible);
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65536),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                combobox: Patch::Reset,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert!(renderer.comboboxes.buttons.owners.is_empty());
    renderer.pointer_focus(&tree, Some(id(65550)));
    assert_eq!(renderer.focus.target, Some(id(65537)));
    Ok(())
}

#[test]
fn unlinked_passive_list_keeps_double_click_activation() -> TestResult {
    let mut native = native(false)?;
    native.handle().submit(batch(vec![Op::Patch {
        id: id(65536),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                combobox: Patch::Reset,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    native.apply_next()?;
    native.take_events();
    let position = row(&mut native, 1)?;
    native.press_down(position);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::SelectionChange(_)))
    );
    native.release(position);
    assert!(native.take_events().is_empty());
    native.press_down_with(position, 2, false);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::RowAction(_)))
    );
    native.release(position);
    assert!(
        native
            .take_events()
            .iter()
            .all(|event| event.kind != EventKind::RequestClose)
    );
    assert!(native.painted_bounds(id(65538)).is_some());
    Ok(())
}

#[test]
fn button_registry_remaps_and_removes_destroyed_inputs() -> TestResult {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    assert!(renderer.comboboxes.buttons.owners.is_empty());
    let changes = tree.apply(batch(ops(false)))?;
    renderer.apply(&tree, &changes);
    assert_eq!(
        renderer.combobox_button_input(&tree, Some(id(65537))),
        Some(id(65536))
    );
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65536),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                combobox: Patch::Set(Box::new(Combobox {
                    list: None,
                    button: Some(id(65540)),
                })),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.combobox_button_input(&tree, Some(id(65537))), None);
    assert_eq!(
        renderer.combobox_button_input(&tree, Some(id(65540))),
        Some(id(65536))
    );
    let changes = tree.apply(batch(vec![
        Op::Remove {
            parent: id(0),
            child: id(65536),
        },
        Op::Destroy { id: id(65536) },
    ]))?;
    renderer.apply(&tree, &changes);
    assert!(renderer.comboboxes.buttons.owners.is_empty());
    Ok(())
}

#[test]
fn scroll_rehover_does_not_track_until_a_real_move_and_hover_never_reveals() -> TestResult {
    let mut native = native(false)?;
    let position = row(&mut native, 0)?;
    native.move_pointer(position);
    native.take_events();
    native.scroll_at(position, 0.0, -20.0);
    native.next_frame();
    assert!(native.take_events().is_empty());
    assert_eq!(
        native.scroll_offset(id(65539)).map(|offset| offset.y),
        Some(20.0)
    );
    native.move_pointer((position.0 + 1.0, position.1));
    assert!(native.take_events().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(selection) if selection.cursor == Some(1))));
    assert_eq!(
        native.scroll_offset(id(65539)).map(|offset| offset.y),
        Some(20.0)
    );
    native.scroll_at(position, 0.0, 10.0);
    native.take_events();
    native.move_pointer((position.0 + 2.0, position.1 - 5.0));
    assert!(native.take_events().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(selection) if selection.cursor == Some(0))));
    assert_eq!(
        native.scroll_offset(id(65539)).map(|offset| offset.y),
        Some(10.0)
    );
    Ok(())
}

/// The `ComboBox`'s 20 pt input (`combo-box.ts`), 0.5 pt below centre by a relative
/// `top` inset.
fn combo_box_input(node: u64) -> Result<Op, Box<dyn std::error::Error>> {
    Ok(Op::Create {
        id: id(node),
        kind: Kind::TextInput(Box::new(TextInputProps {
            props: Props {
                focusable: true.into(),
                style: Style {
                    grow: Some(NonNegative::new(1.0)?),
                    height: Some(Length::Points(NonNegative::new(20.0)?)),
                    inset: Some(Edges {
                        top: SignedLength::Points(Finite::new(0.5)?),
                        right: SignedLength::Auto,
                        bottom: SignedLength::Auto,
                        left: SignedLength::Auto,
                    }),
                    ..Style::default()
                }
                .into(),
                ..Props::default()
            },
            ..TextInputProps::default()
        })),
    })
}

/// The `ComboBox`'s JS boxes (`combo-box.ts`: frame, anchor, drawn bezel and input)
/// in a 390 pt column that stretches its children, with the popup anchored on the
/// anchor box, at `top` in the window.
fn combo_box_layout(top: f64) -> Result<Vec<Op>, Box<dyn std::error::Error>> {
    let points = |value: f64| -> Result<Length, Box<dyn std::error::Error>> {
        Ok(Length::Points(NonNegative::new(value)?))
    };
    let edges = |top: f64,
                 right: f64,
                 bottom: f64,
                 left: f64|
     -> Result<Edges<dekto_core::MarginEdge>, Box<dyn std::error::Error>> {
        Ok(crate::tests::support::margins([
            Finite::new(top)?,
            Finite::new(right)?,
            Finite::new(bottom)?,
            Finite::new(left)?,
        ]))
    };
    let styled = |node: u64, style: Style| {
        view(
            node,
            Props {
                style: style.into(),
                ..Props::default()
            },
        )
    };
    let popover = Props {
        view: Layer::Popover(PopoverLayer {
            anchor: PopoverAnchor::Node(id(70002)),
            navigation: PopoverNavigation::None,
            side: PopoverSide::Bottom,
            align: PopoverAlign::Start,
            offset: NonNegative::ZERO,
            match_width: true,
            initial_focus: PopoverInitialFocus::First,
        })
        .into(),
        style: Style {
            height: Some(points(100.0)?),
            ..Style::default()
        }
        .into(),
        ..Props::default()
    };
    Ok(vec![
        styled(
            70000,
            Style {
                width: Some(points(390.0)?),
                margin: Some(edges(top, 0.0, 0.0, 20.0)?),
                ..Style::default()
            },
        ),
        append(0, 70000),
        styled(
            70001,
            Style {
                width: Some(points(200.0)?),
                ..Style::default()
            },
        ),
        append(70000, 70001),
        styled(
            70002,
            Style {
                margin: Some(edges(1.0, 2.0, 1.0, -10.0)?),
                padding: Some(Edges {
                    top: NonNegative::ZERO,
                    right: NonNegative::ZERO,
                    bottom: NonNegative::ZERO,
                    left: NonNegative::new(9.0)?,
                }),
                ..Style::default()
            },
        ),
        append(70001, 70002),
        styled(
            70003,
            Style {
                direction: Some(Direction::Row),
                align: Some(Align::Center),
                height: Some(points(26.0)?),
                margin: Some(edges(-2.0, -3.0, -2.0, 0.0)?),
                border_width: Some(dekto_core::Edges::all(NonNegative::new(1.0)?)),
                ..Style::default()
            },
        ),
        append(70002, 70003),
        combo_box_input(70004)?,
        append(70003, 70004),
        view(70005, popover),
        append(0, 70005),
    ])
}

#[test]
fn the_popup_is_the_frame_width_plus_8_and_overlaps_the_drawn_bezel_by_2() -> TestResult {
    // NSComboBox (CUA-3, CUA-4): a 200 x 24 frame drawn as a 202 x 26 bezel, 1 pt
    // outside it on every side; its popup sits 10 pt left of the frame, 8 pt wider, and
    // overlaps the drawn bezel by 2 pt below it or, flipped, above it.
    for flipped in [false, true] {
        let mut native = crate::headless::Headless::new()?;
        native.resize(800.0, 600.0);
        native
            .handle()
            .submit(batch(combo_box_layout(if flipped { 560.0 } else { 40.0 })?))?;
        native.apply_next()?;
        // Width matching reads the anchor's last painted width, so a frame follows.
        native.next_frame();
        let frame = native.painted_bounds(id(70001)).ok_or("frame")?;
        let bezel = native.painted_bounds(id(70003)).ok_or("bezel")?;
        let text = native.painted_bounds(id(70004)).ok_or("text")?;
        let popup = native.painted_bounds(id(70005)).ok_or("popup")?;
        // The stretching column is 390 pt wide; the popup follows the 200 pt frame.
        let near = |actual: f32, expected: f32| (actual - expected).abs() < 0.01;
        assert!(
            near(frame.x, 20.0) && near(frame.width, 200.0) && near(frame.height, 24.0),
            "{frame:?}"
        );
        assert!(
            near(bezel.x, frame.x - 1.0)
                && near(bezel.y, frame.y - 1.0)
                && near(bezel.width, frame.width + 2.0)
                && near(bezel.height, frame.height + 2.0),
            "{bezel:?} against {frame:?}"
        );
        // The 20 pt input centred inside the 1 pt line, then 0.5 pt lower by its
        // relative `top` inset, where AppKit's text sits (CUA-4).
        assert!(
            near(text.y, bezel.y + 1.0 + 2.0 + 0.5) && near(text.height, 20.0),
            "{text:?} against {bezel:?}"
        );
        assert!(
            near(popup.x, frame.x - 10.0) && near(popup.width, frame.width + 8.0),
            "{popup:?} against {frame:?}"
        );
        let overlap = if flipped {
            popup.y + popup.height - bezel.y
        } else {
            bezel.y + bezel.height - popup.y
        };
        assert!(
            near(overlap, 2.0),
            "flipped {flipped}: {popup:?} against {bezel:?}"
        );
    }
    Ok(())
}
