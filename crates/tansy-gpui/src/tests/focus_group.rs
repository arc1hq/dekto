//! Native group entry needs no JS responder or per-group focus memory.
use super::super::Renderer;
use crate::headless::Headless;
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityState, Batch, Checked, FocusGroup, Kind, Layer,
    ModalLayer, Modifiers, NodeId, Op, Patch, Props, PropsPatch, Tree,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn id(value: u64) -> NodeId {
    NodeId::new(value).unwrap_or_else(|error| unreachable!("fixture ID: {error}"))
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

fn batch(ops: Vec<Op>) -> Batch {
    Batch {
        version: tansy_core::PROTOCOL_VERSION,
        ops,
    }
}

fn member() -> Props {
    Props {
        focusable: true,
        press: true,
        ..Props::default()
    }
}

fn group() -> Props {
    Props {
        focus_group: Some(FocusGroup::default()),
        ..Props::default()
    }
}

fn selected(checked: bool) -> Props {
    Props {
        accessibility: Some(Box::new(Accessibility {
            role: Some(if checked {
                AccessibilityRole::Radio
            } else {
                AccessibilityRole::Tab
            }),
            state: AccessibilityState {
                checked: checked.then_some(Checked::True),
                selected: (!checked).then_some(true),
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        })),
        ..member()
    }
}

fn mounted(ops: Vec<Op>) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let changes = tree.apply(batch(ops))?;
    renderer.apply(&tree, &changes);
    Ok((tree, renderer))
}

fn tab(tree: &mut Tree, renderer: &mut Renderer, reverse: bool, expected: u64) {
    let modifiers = Modifiers {
        shift: reverse,
        ..Modifiers::default()
    };
    renderer.key(tree, "tab", modifiers, true, false);
    renderer.key(tree, "tab", modifiers, false, false);
    assert_eq!(renderer.focus.target, Some(id(expected)));
    assert!(renderer.focus.visible);
    assert_eq!(renderer.focus.reveal, Some(id(expected)));
}

fn basic(chosen: Props) -> Vec<Op> {
    vec![
        view(65536, member()),
        append(0, 65536),
        view(65537, group()),
        append(0, 65537),
        view(65538, member()),
        append(65537, 65538),
        view(65539, chosen),
        append(65537, 65539),
        view(65540, member()),
        append(65537, 65540),
        view(65541, member()),
        append(0, 65541),
    ]
}

#[test]
fn entry_prefers_checked_or_selected_in_both_directions_and_tab_leaves() -> TestResult {
    for checked in [false, true] {
        let (mut tree, mut renderer) = mounted(basic(selected(checked)))?;
        tab(&mut tree, &mut renderer, false, 65536);
        tab(&mut tree, &mut renderer, false, 65539);
        tab(&mut tree, &mut renderer, false, 65541);
        tab(&mut tree, &mut renderer, true, 65539);
        tab(&mut tree, &mut renderer, true, 65536);
        assert!(
            !renderer
                .focus_events()
                .iter()
                .any(|event| event.kind == tansy_core::EventKind::Press)
        );
    }
    Ok(())
}

#[test]
fn entry_without_selection_uses_direction_and_has_no_memory() -> TestResult {
    let (mut tree, mut renderer) = mounted(basic(member()))?;
    tab(&mut tree, &mut renderer, false, 65536);
    tab(&mut tree, &mut renderer, false, 65538);
    tab(&mut tree, &mut renderer, false, 65541);
    tab(&mut tree, &mut renderer, true, 65540);
    tab(&mut tree, &mut renderer, true, 65536);
    tab(&mut tree, &mut renderer, false, 65538);
    Ok(())
}

#[test]
fn skips_disabled_hidden_and_mixed_selection_and_hidden_subtrees() -> TestResult {
    let mut ops = basic(Props {
        hidden: true,
        ..selected(true)
    });
    ops.extend([
        view(65542, selected(true)),
        append(65539, 65542),
        Op::Patch {
            id: id(65538),
            props: PropsPatch {
                focusable: Patch::Set(false),
                ..PropsPatch::default()
            },
        },
        Op::Patch {
            id: id(65540),
            props: PropsPatch {
                accessibility: Some(Box::new(Patch::Set(Accessibility {
                    state: AccessibilityState {
                        checked: Some(Checked::Mixed),
                        ..AccessibilityState::default()
                    },
                    ..Accessibility::default()
                }))),
                ..PropsPatch::default()
            },
        },
    ]);
    let (mut tree, mut renderer) = mounted(ops)?;
    tab(&mut tree, &mut renderer, false, 65536);
    tab(&mut tree, &mut renderer, false, 65540);
    tab(&mut tree, &mut renderer, false, 65541);
    tab(&mut tree, &mut renderer, true, 65540);
    Ok(())
}

#[test]
fn empty_groups_skip_and_focusable_empty_groups_focus_themselves() -> TestResult {
    let (mut tree, mut renderer) = mounted(vec![
        view(65536, member()),
        append(0, 65536),
        view(65537, group()),
        append(0, 65537),
        view(
            65538,
            Props {
                focusable: true,
                ..group()
            },
        ),
        append(0, 65538),
        view(65539, member()),
        append(0, 65539),
    ])?;
    for (reverse, expected) in [
        (false, 65536),
        (false, 65538),
        (false, 65539),
        (true, 65538),
        (true, 65536),
    ] {
        tab(&mut tree, &mut renderer, reverse, expected);
    }
    Ok(())
}

#[test]
fn nested_groups_resolve_their_own_selection_and_leave_the_outermost_group() -> TestResult {
    let mut ops = basic(member());
    ops.extend([
        Op::Patch {
            id: id(65538),
            props: PropsPatch {
                focusable: Patch::Set(false),
                ..PropsPatch::default()
            },
        },
        Op::Patch {
            id: id(65539),
            props: PropsPatch {
                focusable: Patch::Set(false),
                view: tansy_core::ViewPatch {
                    focus_group: Patch::Set(FocusGroup::default()),
                    ..tansy_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        },
        view(65542, member()),
        append(65539, 65542),
        view(65543, selected(true)),
        append(65539, 65543),
    ]);
    let (mut tree, mut renderer) = mounted(ops)?;
    tab(&mut tree, &mut renderer, false, 65536);
    tab(&mut tree, &mut renderer, false, 65543);
    tab(&mut tree, &mut renderer, false, 65541);
    tab(&mut tree, &mut renderer, true, 65540);
    tab(&mut tree, &mut renderer, true, 65536);
    Ok(())
}

#[test]
fn outer_selection_wins_over_nested_selection() -> TestResult {
    let mut ops = basic(selected(false));
    ops.extend([
        Op::Patch {
            id: id(65538),
            props: PropsPatch {
                focusable: Patch::Set(false),
                view: tansy_core::ViewPatch {
                    focus_group: Patch::Set(FocusGroup::default()),
                    ..tansy_core::ViewPatch::default()
                }
                .into(),
                ..PropsPatch::default()
            },
        },
        view(65542, selected(true)),
        append(65538, 65542),
    ]);
    let (mut tree, mut renderer) = mounted(ops)?;
    tab(&mut tree, &mut renderer, false, 65536);
    tab(&mut tree, &mut renderer, false, 65539);
    Ok(())
}

#[test]
fn modal_initial_focus_enters_on_checked_radio() -> TestResult {
    let (mut tree, mut renderer) = mounted(vec![
        view(
            65536,
            Props {
                view: Layer::Modal(ModalLayer {
                    open: true,
                    ..ModalLayer::default()
                })
                .into(),
                ..Props::default()
            },
        ),
        append(0, 65536),
        view(65537, group()),
        append(65536, 65537),
        view(65538, member()),
        append(65537, 65538),
        view(65539, selected(true)),
        append(65537, 65539),
        view(65540, member()),
        append(65536, 65540),
    ])?;
    assert_eq!(renderer.focus.target, Some(id(65539)));
    tab(&mut tree, &mut renderer, false, 65540);
    tab(&mut tree, &mut renderer, false, 65539);
    Ok(())
}

#[test]
fn no_group_keeps_existing_multi_control_golden_sequence() -> TestResult {
    // Same hidden and inline Text shape as the existing production focus fixture.
    let (mut tree, mut renderer) = mounted(vec![
        view(65536, member()),
        append(0, 65536),
        view(65537, Props::default()),
        append(0, 65537),
        view(
            65538,
            Props {
                hidden: true,
                ..member()
            },
        ),
        append(0, 65538),
        view(65539, member()),
        append(65538, 65539),
        Op::Create {
            id: id(65540),
            kind: Kind::Text(member()),
        },
        append(0, 65540),
        Op::Create {
            id: id(65541),
            kind: Kind::Text(member()),
        },
        append(65540, 65541),
    ])?;
    for (reverse, expected) in [
        (false, 65536),
        (false, 65540),
        (false, 65536),
        (true, 65540),
    ] {
        tab(&mut tree, &mut renderer, reverse, expected);
    }
    Ok(())
}

#[test]
fn thousand_member_entry_and_exit_have_linear_visit_counts() -> TestResult {
    let mut ops = vec![view(65536, group()), append(0, 65536)];
    for value in 65537..66537 {
        ops.extend([
            view(
                value,
                if value == 66536 {
                    selected(true)
                } else {
                    member()
                },
            ),
            append(65536, value),
        ]);
    }
    ops.extend([view(66537, member()), append(0, 66537)]);
    let (mut tree, mut renderer) = mounted(ops)?;
    tab(&mut tree, &mut renderer, false, 66536);
    assert_eq!(renderer.focus_visits(), 1001);
    tab(&mut tree, &mut renderer, false, 66537);
    assert_eq!(renderer.focus_visits(), 1002);
    tab(&mut tree, &mut renderer, true, 66536);
    assert_eq!(renderer.focus_visits(), 2003);
    Ok(())
}

#[test]
fn group_declaration_patch_changes_next_tab_without_moving_current_focus() -> TestResult {
    let (mut tree, mut renderer) = mounted(basic(member()))?;
    tab(&mut tree, &mut renderer, false, 65536);
    tab(&mut tree, &mut renderer, false, 65538);
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65537),
        props: PropsPatch {
            view: tansy_core::ViewPatch {
                focus_group: Patch::Reset,
                ..tansy_core::ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.focus.target, Some(id(65538)));
    tab(&mut tree, &mut renderer, false, 65539);
    Ok(())
}

fn row_declaration(
    start: u32,
    count: u32,
    initial: bool,
) -> Result<Op, Box<dyn std::error::Error>> {
    use tansy_core::{ListRowsRequest, ListRun, ListSplice};
    Ok(Op::ListRows(Box::new(ListRowsRequest::new(
        id(65536),
        1,
        100,
        vec![ListRun { start, count }].into(),
        if initial {
            vec![ListSplice {
                at: 0,
                remove: 0,
                insert: 100,
            }]
            .into()
        } else {
            Box::default()
        },
    )?)))
}

#[test]
fn pending_list_row_search_resolves_group_entry_in_both_directions() -> TestResult {
    use tansy_core::{
        EventKind, ItemExtent, Length, ListAxis, ListConfig, ListExtent, NonNegative, Style,
    };
    for reverse in [false, true] {
        let mut native = Headless::new()?;
        let start = if reverse { 50 } else { 0 };
        native.handle().submit(batch(vec![
            view(
                65536,
                Props {
                    list: Some(Box::new(ListConfig {
                        outline: false,
                        row_metadata: tansy_core::ListMetadata::default(),
                        reorder: false,
                        selection: None,
                        windowed: true,
                        axis: ListAxis::Vertical,
                        extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
                        overscan: None,
                    })),
                    style: Style {
                        width: Some(Length::Points(NonNegative::new(200.0)?)),
                        height: Some(Length::Points(NonNegative::new(100.0)?)),
                        ..Style::default()
                    }
                    .into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, member()),
            append(65536, 65537),
            row_declaration(start, 1, true)?,
        ]))?;
        native.apply_next()?;
        native.key("tab", Modifiers::default(), true, false);
        native.take_events();
        native.key(
            "tab",
            Modifiers {
                shift: reverse,
                ..Modifiers::default()
            },
            true,
            false,
        );
        let pending = native.take_events();
        assert!(!pending.iter().any(|event| event.kind == EventKind::Blur));
        let destination = if reverse { start - 1 } else { start + 1 };
        assert!(pending.iter().any(|event| matches!(event.kind, EventKind::ListRange(range) if range.start() <= destination && range.end() > destination)));
        native.handle().submit(batch(vec![
            view(65538, Props::default()),
            if reverse {
                Op::Insert {
                    parent: id(65536),
                    child: id(65538),
                    before: id(65537),
                }
            } else {
                append(65536, 65538)
            },
            view(65539, group()),
            append(65538, 65539),
            view(65540, member()),
            append(65539, 65540),
            view(65541, selected(true)),
            append(65539, 65541),
            row_declaration(start - u32::from(reverse), 2, false)?,
        ]))?;
        native.apply_next()?;
        assert!(
            native
                .take_events()
                .iter()
                .any(|event| event.node == id(65541) && event.kind == EventKind::Focus)
        );
    }
    Ok(())
}

#[test]
fn group_at_scope_root_stays_one_stop_and_bounds_outer_group_search() -> TestResult {
    let (mut tree, mut renderer) = mounted(vec![
        view(65536, group()),
        append(0, 65536),
        view(65537, member()),
        append(65536, 65537),
        view(
            65538,
            Props {
                view: Layer::Modal(ModalLayer {
                    open: true,
                    ..ModalLayer::default()
                })
                .into(),
                ..group()
            },
        ),
        append(0, 65538),
        view(65539, member()),
        append(65538, 65539),
        view(65540, selected(true)),
        append(65538, 65540),
    ])?;
    assert_eq!(renderer.focus.target, Some(id(65540)));
    tab(&mut tree, &mut renderer, false, 65540);
    tab(&mut tree, &mut renderer, true, 65540);
    // Direct pointer focus can reach another member; Tab still leaves the whole
    // group, wrapping to the current stop rather than another member.
    renderer.pointer_focus(&tree, Some(id(65539)));
    for reverse in [false, true] {
        renderer.key(
            &mut tree,
            "tab",
            Modifiers {
                shift: reverse,
                ..Modifiers::default()
            },
            true,
            false,
        );
        assert_eq!(renderer.focus.target, Some(id(65539)));
        assert!(renderer.focus.visible);
    }
    Ok(())
}

fn configured(
    orientation: tansy_core::FocusGroupOrientation,
    wrap: bool,
    automatic: bool,
) -> Props {
    Props {
        focus_group: Some(FocusGroup::new(
            orientation,
            wrap,
            if automatic {
                tansy_core::FocusGroupActivation::Automatic
            } else {
                tansy_core::FocusGroupActivation::Manual
            },
        )),
        ..Props::default()
    }
}

fn arrow_fixture(declaration: Props) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let mut ops = basic(member());
    *ops.get_mut(2).ok_or("missing group fixture")? = view(65537, declaration);
    let (tree, mut renderer) = mounted(ops)?;
    renderer.pointer_focus(&tree, Some(id(65539)));
    renderer.focus_events();
    Ok((tree, renderer))
}

#[test]
fn orientations_home_end_repeats_and_edges() -> TestResult {
    use tansy_core::FocusGroupOrientation::{Both, Horizontal, Vertical};
    for orientation in [Both, Horizontal, Vertical] {
        for wrap in [false, true] {
            for (key, accepts, destination) in [
                ("left", orientation != Vertical, 65538),
                ("right", orientation != Vertical, 65540),
                ("up", orientation != Horizontal, 65538),
                ("down", orientation != Horizontal, 65540),
                ("home", true, 65538),
                ("end", true, 65540),
            ] {
                let (mut tree, mut renderer) = arrow_fixture(configured(orientation, wrap, false))?;
                assert_eq!(
                    renderer.key(&mut tree, key, Modifiers::default(), true, false),
                    accepts
                );
                assert_eq!(
                    renderer.focus.target,
                    Some(id(if accepts { destination } else { 65539 }))
                );
                let reverse = matches!(key, "left" | "up");
                renderer.key(&mut tree, key, Modifiers::default(), true, true);
                let expected = if accepts && wrap && !matches!(key, "home" | "end") {
                    if reverse { 65540 } else { 65538 }
                } else if accepts {
                    destination
                } else {
                    65539
                };
                assert_eq!(renderer.focus.target, Some(id(expected)));
                assert!(
                    !renderer
                        .focus_events()
                        .iter()
                        .any(|event| event.kind == tansy_core::EventKind::Press)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn modifiers_bypass_except_shift_and_key_up_keeps_original_target() -> TestResult {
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
        let (mut tree, mut renderer) = arrow_fixture(group())?;
        assert!(!renderer.key(&mut tree, "right", modifiers, true, false));
        assert_eq!(renderer.focus.target, Some(id(65539)));
    }
    let (mut tree, mut renderer) = arrow_fixture(group())?;
    let modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    assert!(renderer.key(&mut tree, "right", modifiers, true, false));
    renderer.key(&mut tree, "right", modifiers, false, false);
    assert_eq!(renderer.focus.target, Some(id(65540)));
    assert!(
        matches!(renderer.focus_events().last(), Some(event) if event.node == id(65539) && matches!(event.kind, tansy_core::EventKind::KeyUp { .. }))
    );
    Ok(())
}

#[test]
fn automatic_order_edges_tab_and_nonpressable_destinations() -> TestResult {
    use tansy_core::{EventKind, FocusGroupOrientation::Both};
    let (mut tree, mut renderer) = arrow_fixture(configured(Both, false, true))?;
    assert!(renderer.key(&mut tree, "right", Modifiers::default(), true, false));
    let events = renderer.focus_events();
    let [down, blur, focus, press] = events.as_slice() else {
        return Err(format!("unexpected activation events: {events:?}").into());
    };
    assert!(matches!(down.kind, EventKind::KeyDown { .. }));
    assert_eq!(
        (down.node, blur.node, focus.node, press.node),
        (id(65539), id(65539), id(65540), id(65540))
    );
    assert_eq!(blur.kind, EventKind::Blur);
    assert_eq!(focus.kind, EventKind::Focus);
    assert_eq!(press.kind, EventKind::Press);
    assert!(renderer.key(&mut tree, "right", Modifiers::default(), true, true));
    assert!(
        matches!(renderer.focus_events().as_slice(), [event] if matches!(event.kind, EventKind::KeyDown { repeat: true, .. }))
    );
    tab(&mut tree, &mut renderer, false, 65541);
    assert!(
        !renderer
            .focus_events()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    tab(&mut tree, &mut renderer, true, 65540);
    assert!(
        !renderer
            .focus_events()
            .iter()
            .any(|event| event.kind == EventKind::Press)
    );
    assert!(renderer.key(&mut tree, "left", Modifiers::default(), true, true));
    let events = renderer.focus_events();
    assert!(matches!(events.as_slice(), [down, blur, focus, press]
        if matches!(down.kind, EventKind::KeyDown { repeat: true, .. })
            && blur.kind == EventKind::Blur && focus.kind == EventKind::Focus
            && press.kind == EventKind::Press && press.node == id(65539)));
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65538),
        props: PropsPatch {
            press: Patch::Set(false),
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    renderer.pointer_focus(&tree, Some(id(65539)));
    renderer.focus_events();
    assert!(renderer.key(&mut tree, "home", Modifiers::default(), true, false));
    assert_eq!(renderer.focus.target, Some(id(65538)));
    assert_eq!(renderer.focus_events().len(), 3);
    Ok(())
}

#[test]
fn orientation_bubbles_to_outer_group_and_resolves_nested_entry() -> TestResult {
    use tansy_core::FocusGroupOrientation::{Horizontal, Vertical};
    let (mut tree, mut renderer) = mounted(vec![
        view(65536, configured(Vertical, false, true)),
        append(0, 65536),
        view(65537, configured(Horizontal, false, false)),
        append(65536, 65537),
        view(65538, member()),
        append(65537, 65538),
        view(65539, configured(Horizontal, false, false)),
        append(65536, 65539),
        view(65540, member()),
        append(65539, 65540),
        view(65541, selected(true)),
        append(65539, 65541),
    ])?;
    renderer.pointer_focus(&tree, Some(id(65538)));
    assert!(renderer.key(&mut tree, "down", Modifiers::default(), true, false));
    assert_eq!(renderer.focus.target, Some(id(65541)));
    assert!(renderer.key(&mut tree, "up", Modifiers::default(), true, false));
    assert_eq!(renderer.focus.target, Some(id(65538)));
    Ok(())
}

#[test]
fn editing_controls_keep_group_keys() -> TestResult {
    for slider in [false, true] {
        let kind = if slider {
            let mut props = tansy_core::SliderProps::default();
            props.props.focusable = true;
            Kind::Slider(Box::new(props))
        } else {
            let mut props = tansy_core::TextInputProps::default();
            props.props.focusable = true;
            Kind::TextInput(Box::new(props))
        };
        let (mut tree, mut renderer) = mounted(vec![
            view(65536, group()),
            append(0, 65536),
            Op::Create {
                id: id(65537),
                kind,
            },
            append(65536, 65537),
            view(65538, member()),
            append(65536, 65538),
        ])?;
        renderer.pointer_focus(&tree, Some(id(65537)));
        for key in ["left", "right", "up", "down", "home", "end"] {
            assert!(!renderer.key(&mut tree, key, Modifiers::default(), true, false));
            assert_eq!(renderer.focus.target, Some(id(65537)));
        }
    }
    Ok(())
}

#[test]
fn thousand_member_endpoint_and_skip_walk_are_linear() -> TestResult {
    let mut ops = vec![view(65536, group()), append(0, 65536)];
    for value in 65537..66537 {
        ops.extend([
            view(
                value,
                if value == 65537 || value == 66536 {
                    member()
                } else {
                    Props::default()
                },
            ),
            append(65536, value),
        ]);
    }
    let (mut tree, mut renderer) = mounted(ops)?;
    renderer.pointer_focus(&tree, Some(id(65537)));
    for (key, expected) in [
        ("right", 66536),
        ("home", 65537),
        ("end", 66536),
        ("left", 65537),
    ] {
        let before = renderer.focus_visits();
        assert!(renderer.key(&mut tree, key, Modifiers::default(), true, false));
        assert_eq!(renderer.focus.target, Some(id(expected)));
        assert!(renderer.focus_visits() - before <= 1002);
    }
    Ok(())
}

#[test]
fn production_consumed_group_key_does_not_adjust_destination_slider() -> TestResult {
    use tansy_core::{EventKind, SliderProps};
    let mut native = Headless::new()?;
    let mut slider = SliderProps {
        value_change: true,
        ..SliderProps::default()
    };
    slider.props.focusable = true;
    native.handle().submit(batch(vec![
        view(
            65536,
            configured(tansy_core::FocusGroupOrientation::Both, false, true),
        ),
        append(0, 65536),
        view(65537, member()),
        append(65536, 65537),
        Op::Create {
            id: id(65538),
            kind: Kind::Slider(Box::new(slider)),
        },
        append(65536, 65538),
    ]))?;
    native.apply_next()?;
    native.key("tab", Modifiers::default(), true, false);
    native.take_events();
    native.key("right", Modifiers::default(), true, false);
    let events = native.take_events();
    let [down, blur, focus] = events.as_slice() else {
        return Err(format!("unexpected slider landing events: {events:?}").into());
    };
    assert!(matches!(down.kind, EventKind::KeyDown { .. }));
    assert_eq!((blur.node, &blur.kind), (id(65537), &EventKind::Blur));
    assert_eq!((focus.node, &focus.kind), (id(65538), &EventKind::Focus));
    // The next key belongs to the slider itself and must run its native default.
    native.key("right", Modifiers::default(), true, false);
    assert!(
        native
            .take_events()
            .iter()
            .any(|event| matches!(event.kind, EventKind::ValueChange(_)))
    );
    Ok(())
}

#[test]
fn menu_navigation_precedes_group_navigation_without_automatic_press() -> TestResult {
    use tansy_core::{
        EventKind, Finite, NonNegative, PopoverAlign, PopoverAnchor, PopoverInitialFocus,
        PopoverLayer, PopoverNavigation, PopoverSide,
    };
    let mut native = Headless::new()?;
    let mut declaration = configured(tansy_core::FocusGroupOrientation::Both, false, true);
    declaration.layer = Some(Box::new(Layer::Popover(PopoverLayer {
        anchor: PopoverAnchor::Point([Finite::new(0.0)?; 2]),
        side: PopoverSide::Bottom,
        align: PopoverAlign::Start,
        offset: NonNegative::ZERO,
        match_width: false,
        navigation: PopoverNavigation::Menu,
        initial_focus: PopoverInitialFocus::First,
    })));
    // Keyboard opening selects the first item; the menu must wrap even though
    // the group's declaration says no wrap and automatic activation.
    native.key("tab", Modifiers::default(), true, false);
    native.handle().submit(batch(vec![
        view(65536, declaration),
        append(0, 65536),
        view(65537, member()),
        append(65536, 65537),
        view(65538, member()),
        append(65536, 65538),
    ]))?;
    native.apply_next()?;
    native.take_events();
    for (key, destination) in [
        ("up", 65538),
        ("home", 65537),
        ("end", 65538),
        ("down", 65537),
    ] {
        native.key(key, Modifiers::default(), true, false);
        let events = native.take_events();
        assert!(
            events
                .iter()
                .any(|event| event.node == id(destination) && event.kind == EventKind::Focus)
        );
        assert!(!events.iter().any(|event| event.kind == EventKind::Press));
    }
    Ok(())
}

#[test]
fn group_itself_empty_groups_hidden_members_and_scope_boundaries() -> TestResult {
    let (mut tree, mut renderer) = mounted(vec![
        view(65536, group()),
        append(0, 65536),
        view(
            65537,
            Props {
                focusable: true,
                ..group()
            },
        ),
        append(65536, 65537),
        view(
            65538,
            Props {
                hidden: true,
                ..member()
            },
        ),
        append(65537, 65538),
        view(65539, member()),
        append(65538, 65539),
        view(65540, group()),
        append(65537, 65540),
        view(65541, member()),
        append(65537, 65541),
    ])?;
    renderer.pointer_focus(&tree, Some(id(65537)));
    assert!(renderer.key(&mut tree, "right", Modifiers::default(), true, false));
    assert_eq!(renderer.focus.target, Some(id(65541)));
    let (mut tree, mut renderer) = mounted(vec![
        view(65536, group()),
        append(0, 65536),
        view(
            65537,
            Props {
                view: Layer::Modal(ModalLayer {
                    open: true,
                    ..ModalLayer::default()
                })
                .into(),
                ..Props::default()
            },
        ),
        append(0, 65537),
        view(65538, member()),
        append(65537, 65538),
    ])?;
    assert!(!renderer.key(&mut tree, "right", Modifiers::default(), true, false));
    assert_eq!(renderer.focus.target, Some(id(65538)));
    Ok(())
}

/// One grid cell's shape for the v47 `columns` tests.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cell {
    /// A focusable, pressable cell.
    Stop,
    /// A position without a stop, like a calendar date outside min/max.
    Inert,
    /// A focusable cell that is hidden.
    Hidden,
    /// A non-focusable cell whose only child is a stop (ID `NESTED + index`).
    Nested,
}

const GRID: u64 = 65536;

const NESTED: u64 = 70000;

fn cell_id(index: usize) -> u64 {
    GRID + 1 + u64::try_from(index).unwrap_or_else(|error| unreachable!("cell index: {error}"))
}

fn nested_id(index: usize) -> u64 {
    NESTED + u64::try_from(index).unwrap_or_else(|error| unreachable!("cell index: {error}"))
}

fn grid_declaration(columns: u16, wrap: bool, automatic: bool) -> Props {
    let props = configured(tansy_core::FocusGroupOrientation::Both, wrap, automatic);
    Props {
        focus_group: props
            .focus_group
            .map(|group| group.with_columns(columns))
            .transpose()
            .unwrap_or_else(|error| unreachable!("fixture columns: {error}")),
        ..props
    }
}

fn set(cells: &mut [Cell], index: usize, cell: Cell) {
    *cells
        .get_mut(index)
        .unwrap_or_else(|| unreachable!("cell {index} is outside the fixture")) = cell;
}

fn grid_ops(cells: &[Cell], declaration: Props) -> Vec<Op> {
    let mut ops = vec![view(GRID, declaration), append(0, GRID)];
    for (index, cell) in cells.iter().enumerate() {
        let props = match cell {
            Cell::Stop => member(),
            Cell::Inert => Props {
                focusable: false,
                ..member()
            },
            Cell::Hidden => Props {
                hidden: true,
                ..member()
            },
            Cell::Nested => Props::default(),
        };
        ops.extend([view(cell_id(index), props), append(GRID, cell_id(index))]);
    }
    // Created after every cell: IDs must ascend within a batch.
    for (index, _) in cells
        .iter()
        .enumerate()
        .filter(|(_, cell)| **cell == Cell::Nested)
    {
        ops.extend([
            view(nested_id(index), member()),
            append(cell_id(index), nested_id(index)),
        ]);
    }
    ops
}

fn grid(
    cells: &[Cell],
    declaration: Props,
    focused: u64,
) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let (tree, mut renderer) = mounted(grid_ops(cells, declaration))?;
    renderer.pointer_focus(&tree, Some(id(focused)));
    assert_eq!(renderer.focus.target, Some(id(focused)));
    renderer.focus_events();
    Ok((tree, renderer))
}

/// Mar 1..31 at seven per row, eligible only within Mar 10..=Mar 20 (A10).
fn march() -> Vec<Cell> {
    (1..=31)
        .map(|day| {
            if (10..=20).contains(&day) {
                Cell::Stop
            } else {
                Cell::Inert
            }
        })
        .collect()
}

fn day(value: usize) -> u64 {
    cell_id(value - 1)
}

/// Presses `key` and checks that the grid consumed it and where focus landed.
fn arrow(tree: &mut Tree, renderer: &mut Renderer, key: &str, expected: u64) {
    assert!(
        renderer.key(tree, key, Modifiers::default(), true, false),
        "{key}"
    );
    assert_eq!(renderer.focus.target, Some(id(expected)), "{key}");
}

#[test]
fn grid_up_down_move_by_columns_and_left_right_by_one() -> TestResult {
    let cells = [Cell::Stop; 31];
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(7, false, false), day(10))?;
    for (key, expected) in [
        ("down", day(17)),
        ("down", day(24)),
        ("right", day(25)),
        ("up", day(18)),
        ("left", day(17)),
        ("up", day(10)),
        ("up", day(3)),
        // The target is before the first cell: the outer edge consumes in place.
        ("up", day(3)),
    ] {
        arrow(&mut tree, &mut renderer, key, expected);
    }
    // Home and End keep the ordinary group walk.
    arrow(&mut tree, &mut renderer, "end", day(31));
    arrow(&mut tree, &mut renderer, "home", day(1));
    Ok(())
}

#[test]
fn grid_reproduces_appkit_clamp_cases() -> TestResult {
    for (focused, key, expected) in [
        // Mar 26 is ineligible; Mar 20 is the eligible cell nearest it in between.
        (19, "down", 20),
        (11, "up", 10),
        // No eligible cell between Mar 20 and Mar 27: consumed, no move.
        (20, "down", 20),
        // Left/Right have no cells between; an ineligible neighbour means no move.
        (10, "left", 10),
        (20, "right", 20),
    ] {
        let (mut tree, mut renderer) =
            grid(&march(), grid_declaration(7, false, false), day(focused))?;
        arrow(&mut tree, &mut renderer, key, day(expected));
        if focused == expected {
            assert!(
                !renderer
                    .focus_events()
                    .iter()
                    .any(|event| matches!(event.kind, tansy_core::EventKind::Blur))
            );
        }
    }
    Ok(())
}

#[test]
fn grid_target_past_the_edge_consumes_the_key_without_a_move() -> TestResult {
    // Mar 34 does not exist: Down from the last row stays on Mar 27, never a sideways
    // move to Mar 31 (DESIGN §3.3: outer edges consume), and still consumes the key.
    let cells = vec![Cell::Stop; 31];
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(7, false, false), day(27))?;
    arrow(&mut tree, &mut renderer, "down", day(27));
    // Up from the first row: Mar -4 does not exist, so Mar 3 does not slide to Mar 1.
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(7, false, false), day(3))?;
    arrow(&mut tree, &mut renderer, "up", day(3));
    // The same with ineligible cells between: still no move.
    let (mut tree, mut renderer) = grid(&march(), grid_declaration(14, false, false), day(13))?;
    arrow(&mut tree, &mut renderer, "up", day(13));
    // An ineligible target inside the grid still clamps (A10): Mar 20 Up with 14
    // columns targets Mar 6 (out of range); Mar 10 is the nearest in-range cell between.
    let (mut tree, mut renderer) = grid(&march(), grid_declaration(14, false, false), day(20))?;
    arrow(&mut tree, &mut renderer, "up", day(10));
    Ok(())
}

#[test]
fn grid_hidden_cells_count_as_positions() -> TestResult {
    let mut cells = vec![Cell::Stop; 14];
    set(&mut cells, 3, Cell::Hidden);
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(7, false, false), cell_id(1))?;
    // A stop walk would see six cells in the first row and land on index 9.
    arrow(&mut tree, &mut renderer, "down", cell_id(8));
    arrow(&mut tree, &mut renderer, "up", cell_id(1));
    arrow(&mut tree, &mut renderer, "right", cell_id(2));
    // The hidden neighbour is a position without a stop: no move.
    arrow(&mut tree, &mut renderer, "right", cell_id(2));
    // A hidden target falls back to the nearest stop between, here index 8.
    set(&mut cells, 9, Cell::Hidden);
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(7, false, false), cell_id(2))?;
    arrow(&mut tree, &mut renderer, "down", cell_id(8));
    Ok(())
}

#[test]
fn grid_cells_may_hold_a_nested_stop() -> TestResult {
    let cells = [Cell::Nested; 14];
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(7, false, false), nested_id(1))?;
    arrow(&mut tree, &mut renderer, "down", nested_id(8));
    arrow(&mut tree, &mut renderer, "left", nested_id(7));
    arrow(&mut tree, &mut renderer, "up", nested_id(0));
    let mut mixed = [Cell::Nested; 14];
    set(&mut mixed, 8, Cell::Stop);
    let (mut tree, mut renderer) = grid(&mixed, grid_declaration(7, false, false), nested_id(1))?;
    arrow(&mut tree, &mut renderer, "down", cell_id(8));
    arrow(&mut tree, &mut renderer, "right", nested_id(9));
    Ok(())
}

#[test]
fn grid_automatic_activation_presses_only_after_a_move() -> TestResult {
    use tansy_core::EventKind;
    let (mut tree, mut renderer) = grid(&march(), grid_declaration(7, false, true), day(19))?;
    arrow(&mut tree, &mut renderer, "down", day(20));
    let events = renderer.focus_events();
    let [down, blur, focus, press] = events.as_slice() else {
        return Err(format!("unexpected activation events: {events:?}").into());
    };
    assert!(matches!(down.kind, EventKind::KeyDown { .. }));
    assert_eq!(
        (blur.node, &blur.kind, focus.node, &focus.kind),
        (
            id(day(19)),
            &EventKind::Blur,
            id(day(20)),
            &EventKind::Focus
        )
    );
    assert_eq!((press.node, &press.kind), (id(day(20)), &EventKind::Press));
    arrow(&mut tree, &mut renderer, "down", day(20));
    let events = renderer.focus_events();
    assert!(
        matches!(events.as_slice(), [down] if matches!(down.kind, EventKind::KeyDown { .. })),
        "{events:?}"
    );
    Ok(())
}

#[test]
fn grid_wraps_left_right_only_at_the_edge_cells() -> TestResult {
    let mut cells = vec![Cell::Stop; 10];
    set(&mut cells, 9, Cell::Inert);
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(4, true, false), cell_id(0))?;
    // Left from the first cell wraps to the last cell that has a stop.
    arrow(&mut tree, &mut renderer, "left", cell_id(8));
    arrow(&mut tree, &mut renderer, "right", cell_id(8));
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(4, true, false), cell_id(0))?;
    // Up and Down never wrap.
    arrow(&mut tree, &mut renderer, "up", cell_id(0));
    // Down from cell 6 targets the missing cell 10: the outer edge consumes in place.
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(4, true, false), cell_id(6))?;
    arrow(&mut tree, &mut renderer, "down", cell_id(6));
    set(&mut cells, 9, Cell::Stop);
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(4, true, false), cell_id(9))?;
    arrow(&mut tree, &mut renderer, "right", cell_id(0));
    let (mut tree, mut renderer) = grid(&cells, grid_declaration(4, false, false), cell_id(9))?;
    arrow(&mut tree, &mut renderer, "right", cell_id(9));
    Ok(())
}

#[test]
fn grid_navigation_visits_are_linear_in_columns() -> TestResult {
    const CELLS: usize = 1000;
    // Ancestor walk: the target, the group and the root.
    const DEPTH: u64 = 3;
    for (columns, sparse) in [(7_u16, false), (100, false), (100, true)] {
        let cells: Vec<Cell> = (0..CELLS)
            .map(|index| {
                if !sparse || index % 199 == 0 {
                    Cell::Stop
                } else {
                    Cell::Inert
                }
            })
            .collect();
        let start = cell_id(CELLS / 2 - CELLS / 2 % 199);
        let (mut tree, mut renderer) =
            grid(&cells, grid_declaration(columns, false, false), start)?;
        let keys = ["down", "right", "down", "left", "up", "up", "right", "down"];
        for key in keys.iter().cycle().take(100) {
            let before = renderer.focus_visits();
            assert!(renderer.key(&mut tree, key, Modifiers::default(), true, false));
            let visits = renderer.focus_visits() - before;
            assert!(
                visits <= 4 * (u64::from(columns) + DEPTH),
                "{key} with {columns} columns cost {visits} visits"
            );
        }
    }
    Ok(())
}

#[test]
fn grid_navigation_needs_no_js_responder() -> TestResult {
    use tansy_core::EventKind;
    let mut native = Headless::new()?;
    native
        .handle()
        .submit(batch(grid_ops(&march(), grid_declaration(7, false, true))))?;
    native.apply_next()?;
    native.key("tab", Modifiers::default(), true, false);
    let entry = native.take_events();
    assert!(
        entry
            .iter()
            .any(|event| event.node == id(day(10)) && event.kind == EventKind::Focus)
    );
    for (key, moved_to) in [
        ("down", Some(day(17))),
        ("down", Some(day(20))),
        ("up", Some(day(13))),
        ("down", Some(day(20))),
        ("down", None),
    ] {
        native.key(key, Modifiers::default(), true, false);
        let events = native.take_events();
        match moved_to {
            Some(expected) => {
                for kind in [EventKind::Focus, EventKind::Press] {
                    assert!(
                        events
                            .iter()
                            .any(|event| event.node == id(expected) && event.kind == kind),
                        "{key}: {events:?}"
                    );
                }
            }
            None => assert!(
                !events
                    .iter()
                    .any(|event| matches!(event.kind, EventKind::Focus | EventKind::Press)),
                "{key}: {events:?}"
            ),
        }
    }
    Ok(())
}
