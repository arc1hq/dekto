//! Native combobox policy without a JS responder.
use super::{Renderer, combobox::RESOLUTIONS};
use crate::tests::{
    batch,
    fixtures::{append, focus, view},
    id,
};
use dekto_core::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn config(windowed: bool) -> ListConfig {
    ListConfig {
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(20.0).expect("extent")),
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
                    button: None,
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
            .expect("rows"),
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
            .expect("rows"),
        )));
    }
    ops
}

fn fixture(windowed: bool) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let changes = tree.apply(batch(ops(windowed)))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(65536)), true);
    renderer.focus_events();
    Ok((tree, renderer))
}

fn key(tree: &mut Tree, renderer: &mut Renderer, name: &str, repeat: bool) -> bool {
    renderer.key(tree, name, Modifiers::default(), true, repeat)
}

fn cursor(tree: &Tree) -> Option<u32> {
    tree.list_selection(id(65539))
        .expect("fixture selection")
        .cursor()
}

#[test]
fn arrows_enter_at_each_end_repeat_without_wrap_and_keep_input_text() -> TestResult {
    for (name, expected) in [("down", vec![0, 1, 2, 2]), ("up", vec![2, 1, 0, 0])] {
        let (mut tree, mut renderer) = fixture(false)?;
        for index in expected {
            renderer.focus_events();
            let previous = cursor(&tree);
            assert!(key(&mut tree, &mut renderer, name, true));
            assert_eq!(cursor(&tree), Some(index));
            let events = renderer.focus_events();
            assert!(matches!(
                events.first().map(|event| &event.kind),
                Some(EventKind::KeyDown { .. })
            ));
            if previous != Some(index) {
                assert!(matches!(
                    events.get(1).map(|event| &event.kind),
                    Some(EventKind::SelectionChange(_))
                ));
            }
            assert_eq!(renderer.focus.target, Some(id(65536)));
            assert_eq!(
                tree.edit_state(id(65536)).expect("fixture input").text(),
                ""
            );
        }
    }
    let (mut tree, mut renderer) = fixture(false)?;
    assert!(renderer.key(
        &mut tree,
        "down",
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        true,
        false
    ));
    assert_eq!(cursor(&tree), Some(0));
    assert!(renderer.key(
        &mut tree,
        "down",
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        true,
        false
    ));
    assert_eq!(
        tree.list_selection(id(65539)).ok_or("selection")?.ranges(),
        &[SelectionRange { start: 1, count: 1 }]
    );
    Ok(())
}

#[test]
fn enter_and_escape_order_and_repeat() -> TestResult {
    for selected in [false, true] {
        let (mut tree, mut renderer) = fixture(false)?;
        if selected {
            key(&mut tree, &mut renderer, "down", false);
        }
        renderer.focus_events();
        assert!(!key(&mut tree, &mut renderer, "enter", true));
        assert!(renderer.combobox_shown().is_some());
        renderer.focus_events();
        assert_eq!(key(&mut tree, &mut renderer, "enter", false), selected);
        let events = renderer.focus_events();
        assert!(matches!(
            events.first().map(|event| &event.kind),
            Some(EventKind::KeyDown { .. })
        ));
        if selected {
            assert!(
                matches!(events.get(1).map(|event| &event.kind),Some(EventKind::RowAction(RowAction { row, index: 0 })) if *row == id(65540))
            );
        }
        assert_eq!(
            events.last().map(|event| &event.kind),
            Some(&EventKind::RequestClose)
        );
        assert!(renderer.combobox_shown().is_none());
    }
    let (mut tree, mut renderer) = fixture(false)?;
    assert!(key(&mut tree, &mut renderer, "escape", false));
    assert!(!key(&mut tree, &mut renderer, "down", false));
    Ok(())
}

#[test]
fn editing_keys_modifiers_and_composition_fall_through() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    for name in [
        "pageup",
        "pagedown",
        "home",
        "end",
        "left",
        "right",
        "backspace",
        "a",
    ] {
        assert!(!key(&mut tree, &mut renderer, name, false), "{name}");
    }
    for modifiers in [
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
        Modifiers {
            function: true,
            ..Modifiers::default()
        },
    ] {
        assert!(!renderer.key(&mut tree, "down", modifiers, true, false));
    }
    tree.edit_input(
        id(65536),
        editing::EditCommand::ReplaceAndMark {
            range: None,
            text: "a",
            selected: None,
        },
    )?;
    for name in ["down", "up", "enter", "escape"] {
        assert!(!key(&mut tree, &mut renderer, name, false));
    }
    assert!(renderer.combobox_shown().is_some());
    assert_eq!(cursor(&tree), None);
    Ok(())
}

#[test]
fn clear_only_after_native_text_change_and_emphasis_follows_responder() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    key(&mut tree, &mut renderer, "down", false);
    renderer.selection_look.surface_focused = true;
    assert!(renderer.list_emphasized(&tree, id(65539)));
    renderer.post_text_change(&mut tree, id(65536), false);
    assert_eq!(cursor(&tree), Some(0));
    renderer.post_text_change(&mut tree, id(65536), true);
    assert_eq!(cursor(&tree), None);
    assert!(renderer.focus_events().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(selection) if selection.cursor.is_none())));
    renderer.change_focus(&tree, Some(id(65537)), true);
    let events = renderer.focus_events();
    assert_eq!(
        events.first().map(|event| &event.kind),
        Some(&EventKind::Blur)
    );
    assert_eq!(
        events.get(1).map(|event| &event.kind),
        Some(&EventKind::RequestClose)
    );
    assert!(!renderer.list_emphasized(&tree, id(65539)));
    Ok(())
}

#[test]
fn placeholder_enter_waits_for_mount_and_resolution_is_not_per_key() -> TestResult {
    let (mut tree, mut renderer) = fixture(true)?;
    let resolutions = RESOLUTIONS.with(std::cell::Cell::get);
    assert!(key(&mut tree, &mut renderer, "up", false));
    assert_eq!(cursor(&tree), Some(99_999));
    renderer.focus_events();
    assert!(key(&mut tree, &mut renderer, "enter", false));
    assert!(renderer.combobox_shown().is_some());
    assert!(
        renderer
            .focus_events()
            .iter()
            .all(|event| matches!(event.kind, EventKind::KeyDown { .. }))
    );
    for _ in 0..100 {
        key(&mut tree, &mut renderer, "up", false);
    }
    assert_eq!(RESOLUTIONS.with(std::cell::Cell::get), resolutions);
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65539),
        props: PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert!(RESOLUTIONS.with(std::cell::Cell::get) > resolutions);
    assert!(renderer.comboboxes.link.is_none());
    Ok(())
}

#[test]
fn invalid_links_never_capture_keys() -> TestResult {
    for case in ["multiple", "tab", "hidden", "dangling", "dismissed"] {
        let (mut tree, mut renderer) = fixture(false)?;
        let mut changed = ops(false);
        match case {
            "multiple" => {
                if let Op::Create {
                    kind: Kind::View(props),
                    ..
                } = changed.get_mut(6).expect("fixture operation")
                {
                    props
                        .list
                        .as_mut()
                        .expect("fixture list")
                        .selection
                        .as_mut()
                        .expect("fixture selection")
                        .mode = SelectionMode::Multiple;
                }
            }
            "tab" => {
                if let Op::Create {
                    kind: Kind::View(props),
                    ..
                } = changed.get_mut(4).expect("fixture operation")
                    && let Some(Layer::Popover(layer)) = props.layer.as_deref_mut()
                {
                    layer.navigation = PopoverNavigation::Tab;
                }
            }
            "hidden" => {
                if let Op::Create {
                    kind: Kind::View(props),
                    ..
                } = changed.get_mut(6).expect("fixture operation")
                {
                    props.hidden = true;
                }
            }
            "dangling" => {
                if let Op::Create {
                    kind: Kind::TextInput(input),
                    ..
                } = changed.get_mut(0).expect("fixture operation")
                {
                    input.combobox.as_mut().expect("fixture link").list = Some(id(90000));
                }
            }
            "dismissed" => {
                renderer.dismiss_passive(id(65538));
            }
            _ => unreachable!("case"),
        }
        if case != "dismissed" {
            tree = Tree::default();
            tree.add_root(id(0))?;
            renderer = Renderer::new(&tree, id(0));
            let applied = tree.apply(batch(changed))?;
            renderer.apply(&tree, &applied);
            renderer.change_focus(&tree, Some(id(65536)), true);
        }
        assert!(!key(&mut tree, &mut renderer, "down", false), "{case}");
    }
    Ok(())
}

/// Focus that leaves the input by a `focus` op closes its popup after the blur, as Tab
/// does, and focus that comes by one gives the popup its keys. The popup's own rows take
/// no focus, though they declare that they can.
#[test]
fn focus_requests_enter_and_leave_a_combobox_as_tab_does() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    let focusable = (65540..65543).map(|row| Op::Patch {
        id: id(row),
        props: PropsPatch {
            focusable: Patch::Set(true.into()),
            ..PropsPatch::default()
        },
    });
    let refused = focusable.chain([focus(65540, true), focus(65542, true)]);
    let changes = tree.apply(batch(refused.collect()))?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.focus.target, Some(id(65536)));
    assert_eq!(renderer.focus_events(), []);

    let changes = tree.apply(batch(vec![focus(65537, true)]))?;
    renderer.apply(&tree, &changes);
    let event = |node, kind| Event {
        node: id(node),
        kind,
    };
    assert_eq!(
        renderer.focus_events(),
        [
            event(65536, EventKind::Blur),
            event(65538, EventKind::RequestClose),
            event(65537, EventKind::Focus),
        ]
    );

    // `autoFocus` on an input whose popup the same commit opens.
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let mut created = ops(false);
    created.push(focus(65536, true));
    let changes = tree.apply(batch(created))?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.focus_events(), [event(65536, EventKind::Focus)]);
    assert!(key(&mut tree, &mut renderer, "down", false));
    assert_eq!(cursor(&tree), Some(0));
    Ok(())
}

fn native(windowed: bool) -> Result<crate::headless::Headless, Box<dyn std::error::Error>> {
    let mut native = crate::headless::Headless::new()?;
    let mut changes = ops(windowed);
    for change in &mut changes {
        if let Op::Create { kind, .. } = change {
            let props = match kind {
                Kind::View(props) => props,
                Kind::TextInput(input) => &mut input.props,
                _ => continue,
            };
            props.style.width = Some(Length::Points(NonNegative::new(200.0)?));
            props.style.height = Some(Length::Points(NonNegative::new(80.0)?));
        }
    }
    native.handle().submit(batch(changes))?;
    native.apply_next()?;
    native.key("tab", Modifiers::default(), true, false);
    native.take_events();
    Ok(native)
}

#[test]
fn production_enter_submits_only_without_cursor_and_tab_blurs_before_close() -> TestResult {
    for selected in [false, true] {
        let mut native = native(false)?;
        if selected {
            native.key("down", Modifiers::default(), true, false);
        }
        native.take_events();
        native.key("enter", Modifiers::default(), true, false);
        let events = native.take_events();
        assert_eq!(
            events
                .iter()
                .any(|event| matches!(event.kind, EventKind::Submit)),
            !selected
        );
        assert_eq!(
            events
                .iter()
                .any(|event| matches!(event.kind, EventKind::RowAction(_))),
            selected
        );
        let close = events
            .iter()
            .position(|event| event.kind == EventKind::RequestClose)
            .expect("fixture close");
        if !selected {
            assert!(
                events
                    .iter()
                    .position(|event| matches!(event.kind, EventKind::Submit))
                    .expect("fixture submit")
                    > close
            );
        }
        assert!(native.painted_bounds(id(65538)).is_none());
    }
    let mut native = native(false)?;
    native.key("tab", Modifiers::default(), true, false);
    let events = native.take_events();
    assert!(
        events
            .iter()
            .position(|event| event.kind == EventKind::Blur)
            .expect("fixture blur")
            < events
                .iter()
                .position(|event| event.kind == EventKind::RequestClose)
                .expect("fixture close")
    );
    Ok(())
}

#[test]
fn hide_and_new_modal_dismiss_after_blur_and_escape_reserves_only_popup() -> TestResult {
    for modal in [false, true] {
        let (mut tree, mut renderer) = fixture(false)?;
        let changes = if modal {
            vec![
                view(
                    70000,
                    Props {
                        view: Layer::Modal(ModalLayer::default()).into(),
                        ..Props::default()
                    },
                ),
                append(0, 70000),
            ]
        } else {
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            }]
        };
        let changes = tree.apply(batch(changes))?;
        renderer.apply(&tree, &changes);
        let events = renderer.focus_events();
        assert!(
            events
                .iter()
                .position(|event| event.kind == EventKind::Blur)
                .expect("fixture blur")
                < events
                    .iter()
                    .position(
                        |event| event.kind == EventKind::RequestClose && event.node == id(65538)
                    )
                    .expect("fixture close")
        );
    }
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let mut changes = ops(false);
    changes.extend([
        view(
            70000,
            Props {
                view: Layer::Modal(ModalLayer::default()).into(),
                ..Props::default()
            },
        ),
        append(0, 70000),
        Op::Remove {
            parent: id(0),
            child: id(65536),
        },
        append(70000, 65536),
        Op::Remove {
            parent: id(0),
            child: id(65538),
        },
        append(0, 65538),
    ]);
    let changes = tree.apply(batch(changes))?;
    renderer.apply(&tree, &changes);
    renderer.change_focus(&tree, Some(id(65536)), true);
    renderer.focus_events();
    assert!(key(&mut tree, &mut renderer, "escape", false));
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.kind == EventKind::RequestClose)
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        vec![id(65538)]
    );
    Ok(())
}

#[test]
fn production_placeholder_reveal_and_frames_do_not_resolve_again() -> TestResult {
    let mut native = native(true)?;
    let resolutions = RESOLUTIONS.with(std::cell::Cell::get);
    native.key("up", Modifiers::default(), true, false);
    assert!(
        native
            .scroll_offset(id(65539))
            .expect("fixture list scroll")
            .y
            > 1_000_000.0
    );
    let events = native.take_events();
    assert!(events.iter().any(|event| matches!(&event.kind,EventKind::SelectionChange(selection) if selection.cursor==Some(99_999))));
    for _ in 0..5 {
        native.next_frame();
    }
    assert_eq!(RESOLUTIONS.with(std::cell::Cell::get), resolutions);
    native.key("enter", Modifiers::default(), true, false);
    assert!(native.take_events().iter().all(|event| !matches!(
        event.kind,
        EventKind::RowAction(_) | EventKind::RequestClose | EventKind::Submit
    )));
    assert!(native.painted_bounds(id(65538)).is_some());
    native.key("escape", Modifiers::default(), true, false);
    assert!(native.painted_bounds(id(65538)).is_none());
    Ok(())
}

#[test]
fn accepted_input_state_preserves_highlight_and_unrelated_commits_keep_resolution() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    key(&mut tree, &mut renderer, "down", false);
    let before = RESOLUTIONS.with(std::cell::Cell::get);
    let changes = tree.apply(batch(vec![Op::SetInputState(InputStateRequest::new(
        id(65536),
        0,
        Some("completion".into()),
        None,
    )?)]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(cursor(&tree), Some(0));
    let after = RESOLUTIONS.with(std::cell::Cell::get);
    assert_eq!(after, before);
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65537),
        props: PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(RESOLUTIONS.with(std::cell::Cell::get), after);
    Ok(())
}

#[test]
fn production_text_edit_clears_but_caret_move_does_not() -> TestResult {
    let mut native = native(false)?;
    native
        .handle()
        .submit(batch(vec![Op::SetInputState(InputStateRequest::new(
            id(65536),
            0,
            Some("typed".into()),
            Some(TextSelection {
                anchor: editing::Utf16Offset(5),
                head: editing::Utf16Offset(5),
            }),
        )?)]))?;
    native.apply_next()?;
    native.key("down", Modifiers::default(), true, false);
    native.take_events();
    native.key("left", Modifiers::default(), true, false);
    assert!(
        !native
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::SelectionChange(_)))
    );
    native.key("backspace", Modifiers::default(), true, false);
    let events = native.take_events();
    assert!(events.iter().any(|event|matches!(&event.kind,EventKind::SelectionChange(selection) if selection.cursor.is_none() && selection.ranges.is_empty())));
    native.key("enter", Modifiers::default(), true, false);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Submit))
    );
    Ok(())
}

#[test]
fn pointer_focus_leave_and_inactive_window_guard() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    renderer.focus.inactive = true;
    assert!(!key(&mut tree, &mut renderer, "down", false));
    assert_eq!(cursor(&tree), None);
    renderer.focus.inactive = false;
    renderer.focus_events();
    renderer.pointer_focus(&tree, Some(id(65537)));
    let events = renderer.focus_events();
    assert_eq!(
        events.first().map(|event| &event.kind),
        Some(&EventKind::Blur)
    );
    assert_eq!(
        events.get(1).map(|event| &event.kind),
        Some(&EventKind::RequestClose)
    );
    Ok(())
}

#[test]
fn declaration_removal_invalidates_and_clear_without_cursor_does_no_selection_work() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    let clears = super::combobox::NATIVE_CLEARS.with(std::cell::Cell::get);
    renderer.post_text_change(&mut tree, id(65536), true);
    assert_eq!(
        super::combobox::NATIVE_CLEARS.with(std::cell::Cell::get),
        clears
    );
    key(&mut tree, &mut renderer, "down", false);
    renderer.post_text_change(&mut tree, id(65536), true);
    assert_eq!(
        super::combobox::NATIVE_CLEARS.with(std::cell::Cell::get),
        clears + 1
    );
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
    assert!(!key(&mut tree, &mut renderer, "down", false));
    Ok(())
}

#[test]
fn destroying_input_requests_close_once_without_a_dead_node_blur() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    let changes = tree.apply(batch(vec![
        Op::Remove {
            parent: id(0),
            child: id(65536),
        },
        Op::Destroy { id: id(65536) },
    ]))?;
    renderer.apply(&tree, &changes);
    let events = renderer.focus_events();
    assert_eq!(
        events
            .iter()
            .filter(|event| event.node == id(65538) && event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    assert!(renderer.combobox_shown().is_none());
    Ok(())
}

#[test]
fn invalid_anchor_resolution_recovers_when_its_dependency_is_shown() -> TestResult {
    let (mut tree, mut renderer) = fixture(false)?;
    let NodeKind::Element(Kind::View(properties)) = tree.get(id(65538)).ok_or("popover")?.kind()
    else {
        return Err("popover fixture kind".into());
    };
    let Some(Layer::Popover(mut layer)) = properties.layer.as_deref().copied() else {
        return Err("popover fixture layer".into());
    };
    layer.anchor = PopoverAnchor::Node(id(65537));
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65538),
        props: PropsPatch {
            view: Patch::Set(Layer::Popover(layer)).into(),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    for hidden in [true, false] {
        let changes = tree.apply(batch(vec![Op::Patch {
            id: id(65537),
            props: PropsPatch {
                hidden: Patch::Set(hidden),
                ..PropsPatch::default()
            },
        }]))?;
        renderer.apply(&tree, &changes);
        assert_eq!(renderer.combobox_shown().is_some(), !hidden);
    }
    Ok(())
}
