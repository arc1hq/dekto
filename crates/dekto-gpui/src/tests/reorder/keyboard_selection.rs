//! Keyboard selection in reorderable lists: moving the selection with the keys.
use super::*;
use dekto_core::{SelectionConfig, SelectionHighlight, SelectionMode, SelectionRange};

fn open(
    mode: SelectionMode,
    axis: ListAxis,
    count: u32,
    mounted: u32,
) -> Result<Window, Box<dyn Error>> {
    let mut list = config(count != mounted, fixed(20.0)?);
    list.axis = axis;
    list.selection = Some(SelectionConfig {
        mode,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    });
    let mut ops = page(list, mounted, false, &Style::default())?;
    ops.push(declaration(count, mounted, true)?);
    ops.push(patch(
        LIST,
        PropsPatch {
            focusable: Patch::Set(true.into()),
            ..PropsPatch::default()
        },
    ));
    let mut window = Window::open(ops)?;
    focus(&mut window, LIST);
    Ok(window)
}

fn focus(window: &mut Window, target: u64) {
    window.base.cx.update(|_, cx| {
        window.base.entity.update(cx, |surface, cx| {
            surface.renderer.budget_focus(surface.tree(cx), id(target));
            surface.renderer.focus_events();
        });
    });
}

fn key(window: &mut Window, name: &str, modifiers: Modifiers, repeat: bool) -> bool {
    window.base.cx.update(|_, cx| {
        window.base.entity.update(cx, |surface, cx| {
            let consumed = surface.lease(cx, |renderer, core, _| {
                renderer.key_with_character(
                    &mut core.tree,
                    &gpui::Keystroke {
                        key: name.to_owned(),
                        ..gpui::Keystroke::default()
                    },
                    dekto_core::Modifiers {
                        shift: modifiers.shift,
                        platform: modifiers.platform,
                        alt: modifiers.alt,
                        control: modifiers.control,
                        function: modifiers.function,
                    },
                    true,
                    repeat,
                )
            });
            for event in surface.renderer.focus_events() {
                (surface.core.read(cx).event)(event);
            }
            cx.notify();
            consumed
        })
    })
}

fn state(window: &mut Window) -> (Vec<SelectionRange>, Option<u32>, Option<u32>) {
    window.read_with(|surface, cx| {
        let selection = surface
            .tree(cx)
            .list_selection(id(LIST))
            .expect("test selection");
        (
            selection.ranges().to_vec(),
            selection.anchor(),
            selection.cursor(),
        )
    })
}

#[test]
fn entry_arrows_repeats_shift_shrink_and_horizontal_axis() -> TestResult {
    for axis in [ListAxis::Vertical, ListAxis::Horizontal] {
        let (next, previous, wrong) = if axis == ListAxis::Vertical {
            ("down", "up", "right")
        } else {
            ("right", "left", "down")
        };
        for mode in [SelectionMode::Single, SelectionMode::Multiple] {
            let mut window = open(mode, axis, 4, 4)?;
            assert!(!key(&mut window, wrong, Modifiers::default(), false));
            assert!(key(&mut window, previous, Modifiers::default(), false));
            assert_eq!(
                state(&mut window),
                (
                    vec![SelectionRange { start: 3, count: 1 }],
                    Some(3),
                    Some(3)
                )
            );
            key(
                &mut window,
                previous,
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                true,
            );
            assert_eq!(
                state(&mut window).0,
                vec![SelectionRange {
                    start: 2,
                    count: if mode == SelectionMode::Multiple {
                        2
                    } else {
                        1
                    }
                }]
            );
            key(
                &mut window,
                next,
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                true,
            );
            assert_eq!(
                state(&mut window).0,
                vec![SelectionRange { start: 3, count: 1 }]
            );
            key(&mut window, previous, Modifiers::default(), true);
            assert_eq!(state(&mut window).1, Some(2));
            assert_eq!(state(&mut window).2, Some(2));
            assert_eq!(
                state(&mut window).0,
                vec![SelectionRange { start: 2, count: 1 }]
            );
            let mut fresh = open(mode, axis, 4, 4)?;
            key(
                &mut fresh,
                next,
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                false,
            );
            assert_eq!(
                state(&mut fresh),
                (
                    vec![SelectionRange { start: 0, count: 1 }],
                    Some(0),
                    Some(0)
                )
            );
        }
    }
    Ok(())
}

#[test]
fn production_dispatch_changes_selection_and_delivers_key_up() -> TestResult {
    let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 4, 4)?;
    window.take_events();
    let keystroke = gpui::Keystroke {
        key: "down".to_owned(),
        ..gpui::Keystroke::default()
    };
    window.cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    window.cx.simulate_event(gpui::KeyUpEvent { keystroke });
    assert_eq!(state(&mut window).2, Some(0));
    let events = window.take_events();
    let kinds: Vec<_> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::KeyDown { .. } => Some("down"),
            EventKind::SelectionChange(_) => Some("selection"),
            EventKind::KeyUp { .. } => Some("up"),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["down", "selection", "up"]);
    Ok(())
}

#[test]
fn select_all_is_one_range_and_queue_needs_no_responder() -> TestResult {
    let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 100_000, 1)?;
    window.take_events();
    assert!(key(
        &mut window,
        "a",
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
        false
    ));
    assert_eq!(
        state(&mut window).0,
        vec![SelectionRange {
            start: 0,
            count: 100_000
        }]
    );
    let events = window.take_events();
    assert!(matches!(
        events.first().map(|event| &event.kind),
        Some(EventKind::KeyDown { .. })
    ));
    assert!(events.iter().any(|event| matches!(&event.kind, EventKind::SelectionChange(snapshot) if snapshot.ranges.as_ref() == [SelectionRange { start: 0, count: 100_000 }] && !snapshot.sync)));
    let mut single = open(SelectionMode::Single, ListAxis::Vertical, 4, 4)?;
    assert!(!key(
        &mut single,
        "a",
        Modifiers {
            platform: true,
            ..Modifiers::default()
        },
        false
    ));
    assert!(state(&mut single).0.is_empty());
    Ok(())
}

#[test]
fn scroll_keys_leave_selection_unchanged_and_reveal_placeholder_requests_mount() -> TestResult {
    let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 100_000, 1)?;
    key(&mut window, "up", Modifiers::default(), false);
    window.cx.run_until_parked();
    assert_eq!(state(&mut window).2, Some(99_999));
    assert!(
        window.read(|surface| surface
            .renderer
            .logical_scroll_offset(id(LIST))
            .map_or(0.0, |offset| offset.y))
            > 1_999_000.0
    );
    assert!(window.take_events().iter().any(|event| matches!(&event.kind, EventKind::ListRange(range) if range.start() <= 99_999 && range.end() > 99_999)));
    let selected = state(&mut window);
    for name in ["home", "pagedown", "pageup", "end"] {
        let before = window.read(|surface| {
            surface
                .renderer
                .logical_scroll_offset(id(LIST))
                .map_or(0.0, |offset| offset.y)
        });
        assert!(key(&mut window, name, Modifiers::default(), false));
        window.cx.run_until_parked();
        let after = window.read(|surface| {
            surface
                .renderer
                .logical_scroll_offset(id(LIST))
                .map_or(0.0, |offset| offset.y)
        });
        assert!(
            if matches!(name, "home" | "pageup") {
                after < before
            } else {
                after > before
            },
            "{name}: {before} -> {after}"
        );
        assert_eq!(state(&mut window), selected);
    }
    Ok(())
}

#[test]
fn descendants_and_option_reorder_keep_their_keys() -> TestResult {
    let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 4, 4)?;
    window.commit(vec![
        view(
            INPUT,
            Props {
                focusable: true.into(),
                ..Props::default()
            },
        ),
        append(row(1), INPUT),
    ])?;
    focus(&mut window, INPUT);
    assert!(!key(&mut window, "down", Modifiers::default(), false));
    assert!(state(&mut window).0.is_empty());
    assert!(key(
        &mut window,
        "down",
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        false
    ));
    assert_eq!(reorders(&window.take_events()).len(), 1);
    assert!(state(&mut window).0.is_empty());
    focus(&mut window, LIST);
    assert!(!key(
        &mut window,
        "down",
        Modifiers {
            alt: true,
            ..Modifiers::default()
        },
        false
    ));
    assert!(state(&mut window).0.is_empty());
    Ok(())
}

#[test]
fn menus_take_precedence_over_list_selection() -> TestResult {
    let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 4, 4)?;
    let menu = PopoverLayer {
        anchor: PopoverAnchor::Point([dekto_core::Finite::new(0.0)?; 2]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Menu,
        initial_focus: PopoverInitialFocus::First,
    };
    window.commit(vec![
        view(
            POPOVER,
            Props {
                view: Layer::Popover(menu).into(),
                ..Props::default()
            },
        ),
        append(0, POPOVER),
        Op::Remove {
            parent: id(0),
            child: id(LIST),
        },
        append(POPOVER, LIST),
    ])?;
    focus(&mut window, LIST);
    assert!(key(&mut window, "down", Modifiers::default(), false));
    assert_eq!(
        window.read(|surface| surface.renderer.focus_state().target),
        Some(id(row(0)))
    );
    assert!(state(&mut window).0.is_empty());
    Ok(())
}

#[test]
fn skips_hidden_headers_decorations_and_refreshes_visibility() -> TestResult {
    let mut window = open(SelectionMode::Multiple, ListAxis::Vertical, 6, 6)?;
    let mut list = config(false, fixed(20.0)?);
    list.selection = Some(SelectionConfig {
        mode: SelectionMode::Multiple,
        allow_empty: true,
        highlight: SelectionHighlight::Native,
    });
    list.row_metadata = dekto_core::ListMetadata::new(&[
        ListRowMetadata::new(0, ListRowKind::Header, false)?,
        ListRowMetadata::new(2, ListRowKind::Decoration, false)?,
    ])?;
    window.commit(vec![
        patch(
            LIST,
            PropsPatch {
                list: Some(Box::new(Patch::Set(list))),
                ..PropsPatch::default()
            },
        ),
        patch(
            row(1),
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        ),
    ])?;
    key(&mut window, "down", Modifiers::default(), false);
    assert_eq!(state(&mut window).2, Some(3));
    window.commit(vec![patch(
        row(4),
        PropsPatch {
            hidden: Patch::Set(true),
            ..PropsPatch::default()
        },
    )])?;
    key(&mut window, "down", Modifiers::default(), true);
    assert_eq!(state(&mut window).2, Some(5));
    window.commit(vec![patch(
        row(4),
        PropsPatch {
            hidden: Patch::Set(false),
            ..PropsPatch::default()
        },
    )])?;
    key(&mut window, "up", Modifiers::default(), true);
    assert_eq!(state(&mut window).2, Some(4));
    Ok(())
}
