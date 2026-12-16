//! Pointer selection in reorderable lists: a press selects, a drag moves the selection.
use super::*;
use dekto_core::{SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange};

mod first_click;

fn selectable(
    mode: SelectionMode,
    allow_empty: bool,
    reorder: bool,
) -> Result<Window, Box<dyn Error>> {
    let mut list = config(false, fixed(20.0)?);
    list.reorder = reorder;
    list.selection = Some(SelectionConfig {
        mode,
        allow_empty,
        highlight: SelectionHighlight::Native,
    });
    let mut ops = page(list, 4, false, &Style::default())?;
    ops.push(declaration(4, 4, true)?);
    Window::open(ops)
}

fn down(window: &mut Window, y: f32, modifiers: Modifiers, clicks: usize) -> TestResult {
    let position = window.list(y)?;
    window.cx.simulate_event(gpui::MouseDownEvent {
        position,
        modifiers,
        click_count: clicks,
        button: MouseButton::Left,
        ..gpui::MouseDownEvent::default()
    });
    Ok(())
}

fn click(window: &mut Window, index: u32, modifiers: Modifiers) -> TestResult {
    down(
        window,
        f32::from(u16::try_from(index)?) * 20.0 + 5.0,
        modifiers,
        1,
    )?;
    let at = window.list(f32::from(u16::try_from(index)?) * 20.0 + 5.0)?;
    window.release(at);
    Ok(())
}

fn selected(window: &mut Window) -> Vec<SelectionRange> {
    window.read_with(|surface, cx| {
        surface
            .tree(cx)
            .list_selection(id(LIST))
            .expect("selectable test list")
            .ranges()
            .to_vec()
    })
}

fn endpoints(window: &mut Window) -> (Option<u32>, Option<u32>) {
    window.read_with(|surface, cx| {
        let selection = surface
            .tree(cx)
            .list_selection(id(LIST))
            .expect("selectable test list");
        (selection.anchor(), selection.cursor())
    })
}

#[test]
fn plain_command_shift_and_shrinking_in_both_modes() -> TestResult {
    for mode in [SelectionMode::Single, SelectionMode::Multiple] {
        let mut window = selectable(mode, true, false)?;
        click(&mut window, 1, Modifiers::default())?;
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 1, count: 1 }]
        );
        click(
            &mut window,
            3,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        )?;
        let multiple = mode == SelectionMode::Multiple;
        assert_eq!(
            selected(&mut window),
            if multiple {
                vec![
                    SelectionRange { start: 1, count: 1 },
                    SelectionRange { start: 3, count: 1 },
                ]
            } else {
                vec![SelectionRange { start: 3, count: 1 }]
            }
        );
        click(
            &mut window,
            0,
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        )?;
        assert_eq!(
            selected(&mut window),
            [SelectionRange {
                start: 0,
                count: if multiple { 4 } else { 1 }
            }]
        );
        click(
            &mut window,
            2,
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        )?;
        assert_eq!(
            selected(&mut window),
            if multiple {
                vec![SelectionRange { start: 1, count: 3 }]
            } else {
                vec![SelectionRange { start: 2, count: 1 }]
            }
        );
        assert_eq!(
            endpoints(&mut window),
            (Some(if multiple { 3 } else { 2 }), Some(2))
        );
    }
    Ok(())
}

#[test]
fn no_anchor_shift_is_plain_and_command_toggles() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, false)?;
    click(
        &mut window,
        2,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    )?;
    assert_eq!(endpoints(&mut window), (Some(2), Some(2)));
    click(
        &mut window,
        2,
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
    )?;
    assert!(selected(&mut window).is_empty());
    Ok(())
}

#[test]
fn empty_area_and_last_toggle_respect_policy() -> TestResult {
    for allow_empty in [false, true] {
        let mut window = selectable(SelectionMode::Multiple, allow_empty, false)?;
        click(&mut window, 0, Modifiers::default())?;
        click(
            &mut window,
            0,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        )?;
        assert_eq!(selected(&mut window).is_empty(), allow_empty);
        click(&mut window, 0, Modifiers::default())?;
        down(&mut window, 95.0, Modifiers::default(), 1)?;
        assert_eq!(selected(&mut window).is_empty(), allow_empty);
    }
    Ok(())
}

#[test]
fn selected_multirow_collapses_on_release_but_drag_preserves_it() -> TestResult {
    for drag in [false, true] {
        let mut window = selectable(SelectionMode::Multiple, true, true)?;
        click(&mut window, 0, Modifiers::default())?;
        click(
            &mut window,
            1,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        )?;
        down(&mut window, 5.0, Modifiers::default(), 1)?;
        assert_eq!(
            selected(&mut window),
            [SelectionRange { start: 0, count: 2 }]
        );
        assert_eq!(window.probe(), Some(ReorderProbe::ARMED));
        let at = window.list(if drag { 55.0 } else { 5.0 })?;
        if drag {
            window.drag(at);
        }
        window.release(at);
        assert_eq!(
            selected(&mut window),
            [SelectionRange {
                start: 0,
                count: if drag { 2 } else { 1 }
            }]
        );
        assert_eq!(reorders(&window.take_events()).len(), usize::from(drag));
    }
    Ok(())
}

#[test]
fn double_action_follows_snapshot_and_control_click_changes_nothing() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, false)?;
    down(&mut window, 25.0, Modifiers::default(), 2)?;
    let events = window.take_events();
    let selection = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::SelectionChange(_)))
        .ok_or("no snapshot")?;
    let action = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::RowAction(_)))
        .ok_or("no action")?;
    assert!(selection < action);
    assert!(
        matches!(events.get(action).map(|event| &event.kind), Some(EventKind::RowAction(dekto_core::RowAction { row: wrapper, index: 1 })) if *wrapper == id(row(1)))
    );
    down(
        &mut window,
        65.0,
        Modifiers {
            control: true,
            ..Modifiers::default()
        },
        2,
    )?;
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 1, count: 1 }]
    );
    assert!(!window.take_events().iter().any(|event| matches!(
        event.kind,
        EventKind::RowAction(_) | EventKind::SelectionChange(_)
    )));
    Ok(())
}

#[test]
fn control_roles_and_editing_controls_keep_their_presses() -> TestResult {
    use dekto_core::{Accessibility, AccessibilityRole};
    for role in [
        AccessibilityRole::Button,
        AccessibilityRole::Link,
        AccessibilityRole::CheckBox,
        AccessibilityRole::Switch,
        AccessibilityRole::Radio,
        AccessibilityRole::Tab,
        AccessibilityRole::ComboBox,
        AccessibilityRole::MenuItem,
        AccessibilityRole::MenuItemCheckBox,
        AccessibilityRole::MenuItemRadio,
    ] {
        let mut window = selectable(SelectionMode::Multiple, true, true)?;
        window.commit(vec![
            view(
                INPUT,
                Props {
                    press: true,
                    accessibility: Some(Box::new(Accessibility {
                        role: Some(role),
                        ..Accessibility::default()
                    })),
                    ..styled(sized(100.0, 20.0))
                },
            ),
            append(row(1), INPUT),
        ])?;
        click(&mut window, 1, Modifiers::default())?;
        assert!(selected(&mut window).is_empty(), "{role:?}");
    }
    for kind in [
        Kind::TextInput(Box::default()),
        Kind::Slider(Box::default()),
        Kind::Text(Props {
            selectable: true,
            ..Props::default()
        }),
    ] {
        let mut window = selectable(SelectionMode::Multiple, true, true)?;
        let kind = match kind {
            Kind::TextInput(mut input) => {
                input.props = Props {
                    focusable: true.into(),
                    ..styled(sized(100.0, 20.0))
                };
                Kind::TextInput(input)
            }
            Kind::Slider(mut slider) => {
                slider.props = Props {
                    focusable: true.into(),
                    ..styled(sized(100.0, 20.0))
                };
                Kind::Slider(slider)
            }
            Kind::Text(mut props) => {
                props.style = sized(100.0, 20.0).into();
                Kind::Text(props)
            }
            _ => unreachable!(),
        };
        let label = format!("{kind:?}");
        let text = matches!(kind, Kind::Text(_));
        let mut ops = vec![
            Op::Create {
                id: id(INPUT),
                kind,
            },
            append(row(1), INPUT),
        ];
        if text {
            ops.extend([raw(ADDED, "selectable text"), append(INPUT, ADDED)]);
        }
        window.commit(ops)?;
        click(&mut window, 1, Modifiers::default())?;
        assert!(selected(&mut window).is_empty(), "{label}");
    }
    Ok(())
}
#[test]
fn metadata_hidden_rows_placeholders_and_modal_never_become_cursor() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, false)?;
    let mut list = config(false, fixed(20.0)?);
    list.selection = Some(SelectionConfig {
        mode: SelectionMode::Multiple,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    });
    list.row_metadata = dekto_core::ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Header, false)?,
        ListRowMetadata::new(3, ListRowKind::Decoration, false)?,
    ])?;
    window.commit(vec![patch(
        LIST,
        PropsPatch {
            list: Some(Box::new(Patch::Set(list))),
            ..PropsPatch::default()
        },
    )])?;
    for index in [0, 3] {
        click(&mut window, index, Modifiers::default())?;
        assert_eq!(endpoints(&mut window), (None, None));
    }
    window.commit(vec![patch(
        row(1),
        PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    )])?;
    click(&mut window, 1, Modifiers::default())?;
    assert_ne!(endpoints(&mut window).1, Some(1));
    window.commit(vec![
        view(
            LAYER,
            Props {
                view: Layer::Modal(ModalLayer::default()).into(),
                ..Props::default()
            },
        ),
        append(0, LAYER),
    ])?;
    let before = endpoints(&mut window);
    down(&mut window, 25.0, Modifiers::default(), 2)?;
    assert_eq!(endpoints(&mut window), before);
    assert!(
        !window
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::RowAction(_)))
    );

    let mut list = config(true, fixed(20.0)?);
    list.selection = Some(SelectionConfig {
        mode: SelectionMode::Multiple,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    });
    let mut ops = page(list, 0, false, &Style::default())?;
    ops.push(Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        1,
        100,
        Box::default(),
        Box::new([ListSplice {
            at: 0,
            remove: 0,
            insert: 100,
        }]),
    )?)));
    let mut window = Window::open(ops)?;
    down(&mut window, 25.0, Modifiers::default(), 2)?;
    assert_eq!(endpoints(&mut window), (None, None));
    assert!(
        !window
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::RowAction(_)))
    );
    Ok(())
}

#[test]
fn batch_replies_and_row_resnap_are_delivered_without_js() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, false)?;
    window.commit(vec![Op::SetListSelection(Box::new(
        dekto_core::ListSelectionRequest::new(
            id(LIST),
            0,
            Box::new([SelectionRange { start: 2, count: 1 }]),
            Some(2),
            Some(2),
        )?,
    ))])?;
    let events = window.take_events();
    assert!(events.iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(change) if change.sync && change.cursor == Some(2))));
    window.commit(vec![Op::ListRows(Box::new(ListRowsRequest::new(
        id(LIST),
        2,
        4,
        vec![ListRun { start: 0, count: 4 }].into_boxed_slice(),
        Box::new([ListSplice {
            at: 0,
            remove: 1,
            insert: 1,
        }]),
    )?))])?;
    assert!(window.take_events().iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(change) if !change.sync && change.rows_revision == 2)));
    Ok(())
}
#[test]
fn allow_empty_counts_visible_items_not_covering_headers_or_hidden_rows() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, false, false)?;
    let mut list = config(false, fixed(20.0)?);
    list.selection = Some(SelectionConfig {
        mode: SelectionMode::Multiple,
        allow_empty: false,
        highlight: SelectionHighlight::Native,
    });
    list.row_metadata =
        dekto_core::ListMetadata::new(&[ListRowMetadata::new(0, ListRowKind::Header, false)?])?;
    window.commit(vec![
        patch(
            LIST,
            PropsPatch {
                list: Some(Box::new(Patch::Set(list))),
                ..PropsPatch::default()
            },
        ),
        patch(
            row(2),
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        ),
        Op::SetListSelection(Box::new(dekto_core::ListSelectionRequest::new(
            id(LIST),
            0,
            Box::new([SelectionRange { start: 0, count: 3 }]),
            Some(1),
            Some(1),
        )?)),
    ])?;
    click(
        &mut window,
        1,
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
    )?;
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 3 }]
    );
    Ok(())
}

#[test]
fn geometry_only_row_press_focuses_the_selectable_list() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, false)?;
    let mut ops = vec![patch(
        LIST,
        PropsPatch {
            focusable: Patch::Set(true.into()),
            ..PropsPatch::default()
        },
    )];
    for index in 0..4 {
        ops.push(patch(
            row(index),
            PropsPatch {
                focusable: Patch::Set(false.into()),
                ..PropsPatch::default()
            },
        ));
    }
    window.commit(ops)?;
    let mut input = dekto_core::TextInputProps::default();
    *input.props.style = sized(100.0, 20.0);
    window.commit(vec![
        Op::Create {
            id: id(INPUT),
            kind: Kind::TextInput(Box::new(input)),
        },
        append(0, INPUT),
    ])?;
    let outside = painted(&mut window.base.cx, &window.base.entity, id(INPUT))
        .ok_or("input not painted")?
        .center();
    window.press(outside);
    window.release(outside);
    assert_eq!(
        window.read(|surface| surface.renderer.focus_target()),
        Some(id(INPUT))
    );
    window.take_events();
    click(&mut window, 1, Modifiers::default())?;
    let events = window.take_events();
    let focus_events: Vec<_> = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Blur | EventKind::Focus))
        .cloned()
        .collect();
    assert_eq!(
        focus_events,
        vec![
            Event {
                node: id(INPUT),
                kind: EventKind::Blur
            },
            Event {
                node: id(LIST),
                kind: EventKind::Focus
            }
        ]
    );
    let focused = events
        .iter()
        .position(|event| event.kind == EventKind::Focus)
        .ok_or("no list focus")?;
    let selection_event = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::SelectionChange(_)))
        .ok_or("no selection snapshot")?;
    assert!(focused < selection_event);
    assert_eq!(endpoints(&mut window), (Some(1), Some(1)));
    window.key("down", true);
    window.key("down", false);
    assert_eq!(endpoints(&mut window), (Some(2), Some(2)));
    let blank = window.list(95.0)?;
    window.press(blank);
    window.release(blank);
    assert!(selected(&mut window).is_empty());
    assert_eq!(
        window.read(|surface| surface.renderer.focus_target()),
        Some(id(LIST))
    );
    window.commit(vec![patch(
        LIST,
        PropsPatch {
            focusable: Patch::Set(false.into()),
            ..PropsPatch::default()
        },
    )])?;
    window.press(outside);
    window.release(outside);
    window.take_events();
    click(&mut window, 1, Modifiers::default())?;
    assert_eq!(
        window.read(|surface| surface.renderer.focus_target()),
        Some(id(INPUT))
    );
    assert!(
        !window
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::Blur | EventKind::Focus))
    );

    Ok(())
}
#[test]
fn shift_replaces_a_now_hidden_anchor_instead_of_reusing_it() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, false)?;
    click(&mut window, 0, Modifiers::default())?;
    window.commit(vec![patch(
        row(0),
        PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    )])?;
    click(
        &mut window,
        1,
        Modifiers {
            shift: true,
            ..Modifiers::default()
        },
    )?;
    assert_eq!(endpoints(&mut window), (Some(2), Some(2)));
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 2, count: 1 }]
    );
    Ok(())
}
#[test]
fn cancelling_a_started_drag_never_restores_deferred_collapse() -> TestResult {
    let mut window = selectable(SelectionMode::Multiple, true, true)?;
    click(&mut window, 0, Modifiers::default())?;
    click(
        &mut window,
        1,
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
    )?;
    down(&mut window, 5.0, Modifiers::default(), 1)?;
    let dragged = window.list(55.0)?;
    window.drag(dragged);
    assert!(window.probe().is_some_and(|probe| probe.dragging));
    window.key("escape", true);
    window.key("escape", false);
    assert_eq!(window.probe(), None);
    let original = window.list(5.0)?;
    window.release(original);
    assert_eq!(
        selected(&mut window),
        [SelectionRange { start: 0, count: 2 }]
    );
    assert!(reorders(&window.take_events()).is_empty());
    Ok(())
}
