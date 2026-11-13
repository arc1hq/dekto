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

fn tab(tree: &Tree, renderer: &mut Renderer, reverse: bool, expected: u64) {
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
        let (tree, mut renderer) = mounted(basic(selected(checked)))?;
        tab(&tree, &mut renderer, false, 65536);
        tab(&tree, &mut renderer, false, 65539);
        tab(&tree, &mut renderer, false, 65541);
        tab(&tree, &mut renderer, true, 65539);
        tab(&tree, &mut renderer, true, 65536);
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
    let (tree, mut renderer) = mounted(basic(member()))?;
    tab(&tree, &mut renderer, false, 65536);
    tab(&tree, &mut renderer, false, 65538);
    tab(&tree, &mut renderer, false, 65541);
    tab(&tree, &mut renderer, true, 65540);
    tab(&tree, &mut renderer, true, 65536);
    tab(&tree, &mut renderer, false, 65538);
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
    let (tree, mut renderer) = mounted(ops)?;
    tab(&tree, &mut renderer, false, 65536);
    tab(&tree, &mut renderer, false, 65540);
    tab(&tree, &mut renderer, false, 65541);
    tab(&tree, &mut renderer, true, 65540);
    Ok(())
}

#[test]
fn empty_groups_skip_and_focusable_empty_groups_focus_themselves() -> TestResult {
    let (tree, mut renderer) = mounted(vec![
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
        tab(&tree, &mut renderer, reverse, expected);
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
                focus_group: Patch::Set(FocusGroup::default()),
                ..PropsPatch::default()
            },
        },
        view(65542, member()),
        append(65539, 65542),
        view(65543, selected(true)),
        append(65539, 65543),
    ]);
    let (tree, mut renderer) = mounted(ops)?;
    tab(&tree, &mut renderer, false, 65536);
    tab(&tree, &mut renderer, false, 65543);
    tab(&tree, &mut renderer, false, 65541);
    tab(&tree, &mut renderer, true, 65540);
    tab(&tree, &mut renderer, true, 65536);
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
                focus_group: Patch::Set(FocusGroup::default()),
                ..PropsPatch::default()
            },
        },
        view(65542, selected(true)),
        append(65538, 65542),
    ]);
    let (tree, mut renderer) = mounted(ops)?;
    tab(&tree, &mut renderer, false, 65536);
    tab(&tree, &mut renderer, false, 65539);
    Ok(())
}

#[test]
fn modal_initial_focus_enters_on_checked_radio() -> TestResult {
    let (tree, mut renderer) = mounted(vec![
        view(
            65536,
            Props {
                layer: Some(Box::new(Layer::Modal(ModalLayer {
                    open: true,
                    ..ModalLayer::default()
                }))),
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
    tab(&tree, &mut renderer, false, 65540);
    tab(&tree, &mut renderer, false, 65539);
    Ok(())
}

#[test]
fn no_group_keeps_existing_multi_control_golden_sequence() -> TestResult {
    // Same hidden and inline Text shape as the existing production focus fixture.
    let (tree, mut renderer) = mounted(vec![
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
        tab(&tree, &mut renderer, reverse, expected);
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
    let (tree, mut renderer) = mounted(ops)?;
    tab(&tree, &mut renderer, false, 66536);
    assert_eq!(renderer.focus_visits(), 1001);
    tab(&tree, &mut renderer, false, 66537);
    assert_eq!(renderer.focus_visits(), 1002);
    tab(&tree, &mut renderer, true, 66536);
    assert_eq!(renderer.focus_visits(), 2003);
    Ok(())
}

#[test]
fn group_declaration_patch_changes_next_tab_without_moving_current_focus() -> TestResult {
    let (mut tree, mut renderer) = mounted(basic(member()))?;
    tab(&tree, &mut renderer, false, 65536);
    tab(&tree, &mut renderer, false, 65538);
    let changes = tree.apply(batch(vec![Op::Patch {
        id: id(65537),
        props: PropsPatch {
            focus_group: Patch::Reset,
            ..PropsPatch::default()
        },
    }]))?;
    renderer.apply(&tree, &changes);
    assert_eq!(renderer.focus.target, Some(id(65538)));
    tab(&tree, &mut renderer, false, 65539);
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
                        row_metadata: tansy_core::ListMetadata::default(),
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
    let (tree, mut renderer) = mounted(vec![
        view(65536, group()),
        append(0, 65536),
        view(65537, member()),
        append(65536, 65537),
        view(
            65538,
            Props {
                layer: Some(Box::new(Layer::Modal(ModalLayer {
                    open: true,
                    ..ModalLayer::default()
                }))),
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
    tab(&tree, &mut renderer, false, 65540);
    tab(&tree, &mut renderer, true, 65540);
    // Direct pointer focus can reach another member; Tab still leaves the whole
    // group, wrapping to the current stop rather than another member.
    renderer.pointer_focus(&tree, Some(id(65539)));
    for reverse in [false, true] {
        renderer.key(
            &tree,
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
