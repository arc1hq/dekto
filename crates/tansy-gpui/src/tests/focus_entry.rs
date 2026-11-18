//! Protocol v52: a focus group's declared `focus_entry` cell is where Tab and Shift+Tab
//! enter it, ahead of a selected or checked member, with no JS responder.
use super::super::Renderer;
use tansy_core::{
    Accessibility, AccessibilityState, Batch, FocusGroup, Kind, Modifiers, NodeId, Op, Patch,
    Props, PropsPatch, Tree, ViewDeclarations, ViewPatch,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The stop before the group.
const BEFORE: u64 = 65_536;
const GROUP: u64 = 65_537;
/// Cells are `CELL`, `CELL + 1`, ... in child order.
const CELL: u64 = 65_600;
/// The stop after the group; identities rise in creation order, so it is the highest.
const AFTER: u64 = 70_000;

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

fn selected() -> Props {
    Props {
        accessibility: Some(Box::new(Accessibility {
            state: AccessibilityState {
                selected: Some(true),
                ..AccessibilityState::default()
            },
            ..Accessibility::default()
        })),
        ..member()
    }
}

/// A group whose `focus_entry`, when given, names one of its direct children.
fn group(entry: Option<u32>) -> Props {
    Props {
        focus_group: Some(FocusGroup::default()),
        view: ViewDeclarations {
            focus_entry: entry,
            ..ViewDeclarations::default()
        }
        .into(),
        ..Props::default()
    }
}

fn entry_patch(node: u64, entry: Patch<u32>) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            view: ViewPatch {
                focus_entry: entry,
                ..ViewPatch::default()
            }
            .into(),
            ..PropsPatch::default()
        },
    }
}

/// `BEFORE`, the group with `cells` in order, then `AFTER`, all under the root.
fn layout(entry: Option<u32>, cells: Vec<Props>) -> Vec<Op> {
    let mut ops = vec![
        view(BEFORE, member()),
        append(0, BEFORE),
        view(GROUP, group(entry)),
        append(0, GROUP),
    ];
    for (offset, cell) in (0..).zip(cells) {
        ops.extend([view(CELL + offset, cell), append(GROUP, CELL + offset)]);
    }
    ops.extend([view(AFTER, member()), append(0, AFTER)]);
    ops
}

fn mounted(ops: Vec<Op>) -> Result<(Tree, Renderer), Box<dyn std::error::Error>> {
    let mut tree = Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = Renderer::new(&tree, id(0));
    let changes = tree.apply(batch(ops))?;
    renderer.apply(&tree, &changes);
    Ok((tree, renderer))
}

fn commit(tree: &mut Tree, renderer: &mut Renderer, ops: Vec<Op>) -> TestResult {
    let changes = tree.apply(batch(ops))?;
    renderer.apply(tree, &changes);
    Ok(())
}

fn tab(tree: &mut Tree, renderer: &mut Renderer, reverse: bool, expected: u64) {
    let modifiers = Modifiers {
        shift: reverse,
        ..Modifiers::default()
    };
    renderer.key(tree, "tab", modifiers, true, false);
    renderer.key(tree, "tab", modifiers, false, false);
    assert_eq!(renderer.focus.target, Some(id(expected)));
}

/// Tab from `BEFORE` and Shift+Tab from `AFTER` both enter on `expected`.
fn enters_on(tree: &mut Tree, renderer: &mut Renderer, expected: u64) {
    renderer.change_focus(tree, Some(id(BEFORE)), true);
    tab(tree, renderer, false, expected);
    tab(tree, renderer, false, AFTER);
    tab(tree, renderer, true, expected);
    tab(tree, renderer, true, BEFORE);
}

#[test]
fn a_declared_entry_beats_a_selected_member_before_or_after_it_in_both_directions() -> TestResult {
    // Selected second, entry fourth: the leading selection must not win.
    let cells = || vec![member(), selected(), member(), member()];
    let (mut tree, mut renderer) = mounted(layout(Some(3), cells()))?;
    enters_on(&mut tree, &mut renderer, CELL + 3);
    // Entry first, selected second.
    let (mut tree, mut renderer) = mounted(layout(Some(0), cells()))?;
    enters_on(&mut tree, &mut renderer, CELL);
    // No selection at all: Shift+Tab takes the entry too, not the last stop.
    let (mut tree, mut renderer) = mounted(layout(Some(1), vec![member(); 4]))?;
    enters_on(&mut tree, &mut renderer, CELL + 1);
    // Undeclared, today's rule: the selected member both ways.
    let (mut tree, mut renderer) = mounted(layout(None, cells()))?;
    enters_on(&mut tree, &mut renderer, CELL + 1);
    Ok(())
}

#[test]
fn an_entry_cell_without_a_stop_falls_back_to_the_selection_rule() -> TestResult {
    let hidden = Props {
        hidden: true,
        ..member()
    };
    let unfocusable = Props {
        focusable: false,
        ..member()
    };
    for cell in [hidden, unfocusable, Props::default()] {
        // Selected first: the fallback finds it both ways.
        let (mut tree, mut renderer) = mounted(layout(
            Some(2),
            vec![selected(), member(), cell.clone(), member()],
        ))?;
        enters_on(&mut tree, &mut renderer, CELL);
        // No selection: first stop on Tab, last on Shift+Tab, exactly as undeclared.
        let (mut tree, mut renderer) = mounted(layout(Some(1), vec![member(), cell, member()]))?;
        renderer.change_focus(&tree, Some(id(BEFORE)), true);
        tab(&mut tree, &mut renderer, false, CELL);
        renderer.change_focus(&tree, Some(id(AFTER)), true);
        tab(&mut tree, &mut renderer, true, CELL + 2);
    }
    // A position past the last child, including the largest a bundle may send.
    for position in [3, u32::MAX] {
        let (mut tree, mut renderer) =
            mounted(layout(Some(position), vec![member(), selected(), member()]))?;
        let before = renderer.focus_visits();
        enters_on(&mut tree, &mut renderer, CELL + 1);
        // The hops end at the last child, so the cost stays bounded by the group.
        assert!(renderer.focus_visits() - before < 64);
    }
    Ok(())
}

#[test]
fn an_entry_cell_without_its_own_stop_enters_its_first_stop() -> TestResult {
    // The entry cell is a plain wrapper; its focusable child takes focus.
    let (mut tree, mut renderer) = mounted(vec![
        view(BEFORE, member()),
        append(0, BEFORE),
        view(GROUP, group(Some(1))),
        append(0, GROUP),
        view(CELL, selected()),
        append(GROUP, CELL),
        view(CELL + 1, Props::default()),
        append(GROUP, CELL + 1),
        view(CELL + 2, member()),
        append(CELL + 1, CELL + 2),
        view(AFTER, member()),
        append(0, AFTER),
    ])?;
    enters_on(&mut tree, &mut renderer, CELL + 2);
    Ok(())
}

#[test]
fn positions_count_direct_children_and_a_nested_groups_entry_stays_its_own() -> TestResult {
    // The nested group is the second child, its members `INNER + 1` and `INNER + 2`,
    // and `THIRD` the third child.
    const INNER: u64 = CELL + 1;
    const THIRD: u64 = CELL + 10;
    let ops = |outer: Option<u32>, inner: Option<u32>| {
        vec![
            view(BEFORE, member()),
            append(0, BEFORE),
            view(GROUP, group(outer)),
            append(0, GROUP),
            view(CELL, member()),
            append(GROUP, CELL),
            view(INNER, group(inner)),
            append(GROUP, INNER),
            view(INNER + 1, member()),
            append(INNER, INNER + 1),
            view(INNER + 2, member()),
            append(INNER, INNER + 2),
            view(THIRD, member()),
            append(GROUP, THIRD),
            view(AFTER, member()),
            append(0, AFTER),
        ]
    };
    // The outer entry names its third child, not the nested group's second member.
    let (mut tree, mut renderer) = mounted(ops(Some(2), Some(0)))?;
    enters_on(&mut tree, &mut renderer, THIRD);
    // The inner declaration does not leak into the outer group's entry: undeclared, it
    // enters on its first stop, or its last on Shift+Tab.
    let (mut tree, mut renderer) = mounted(ops(None, Some(1)))?;
    renderer.change_focus(&tree, Some(id(BEFORE)), true);
    tab(&mut tree, &mut renderer, false, CELL);
    renderer.change_focus(&tree, Some(id(AFTER)), true);
    tab(&mut tree, &mut renderer, true, THIRD);
    // An outer entry on the nested group enters through that group's own entry.
    let (mut tree, mut renderer) = mounted(ops(Some(1), Some(1)))?;
    enters_on(&mut tree, &mut renderer, INNER + 2);
    // Arrowing into the nested group is an entry too.
    renderer.change_focus(&tree, Some(id(CELL)), true);
    assert!(renderer.key(&mut tree, "right", Modifiers::default(), true, false));
    assert_eq!(renderer.focus.target, Some(id(INNER + 2)));
    Ok(())
}

#[test]
fn patches_set_and_reset_the_entry_and_a_failed_batch_keeps_the_old_one() -> TestResult {
    let (mut tree, mut renderer) =
        mounted(layout(None, vec![member(), selected(), member(), member()]))?;
    enters_on(&mut tree, &mut renderer, CELL + 1);
    commit(
        &mut tree,
        &mut renderer,
        vec![entry_patch(GROUP, Patch::Set(3))],
    )?;
    enters_on(&mut tree, &mut renderer, CELL + 3);
    // The second op is a kind error on a Text, so the first one rolls back.
    let text = AFTER + 1;
    commit(
        &mut tree,
        &mut renderer,
        vec![
            Op::Create {
                id: id(text),
                kind: Kind::Text(Props::default()),
            },
            append(0, text),
        ],
    )?;
    let failed = tree.apply(batch(vec![
        entry_patch(GROUP, Patch::Set(0)),
        entry_patch(text, Patch::Set(0)),
    ]));
    assert!(failed.is_err());
    enters_on(&mut tree, &mut renderer, CELL + 3);
    commit(
        &mut tree,
        &mut renderer,
        vec![entry_patch(GROUP, Patch::Reset)],
    )?;
    enters_on(&mut tree, &mut renderer, CELL + 1);
    Ok(())
}

#[test]
fn an_undeclared_group_costs_exactly_the_selection_walk_and_a_declared_one_its_position()
-> TestResult {
    const MEMBERS: u32 = 1000;
    let members = |selected_at: u32| -> Vec<Props> {
        (0..MEMBERS)
            .map(|index| {
                if index == selected_at {
                    selected()
                } else {
                    member()
                }
            })
            .collect()
    };
    // Undeclared, selected first: the Tab walk's step onto the group, then one
    // member. The same tree measures this at the v51 base.
    let (mut tree, mut renderer) = mounted(layout(None, members(0)))?;
    renderer.change_focus(&tree, Some(id(BEFORE)), true);
    let before = renderer.focus_visits();
    tab(&mut tree, &mut renderer, false, CELL);
    assert_eq!(renderer.focus_visits() - before, 2);
    // Undeclared, selected last: the step onto the group and every member.
    let (mut tree, mut renderer) = mounted(layout(None, members(MEMBERS - 1)))?;
    renderer.change_focus(&tree, Some(id(BEFORE)), true);
    let before = renderer.focus_visits();
    tab(
        &mut tree,
        &mut renderer,
        false,
        CELL + u64::from(MEMBERS - 1),
    );
    assert_eq!(renderer.focus_visits() - before, 1 + u64::from(MEMBERS));
    // Declared at the last member with the selection first: one visit per hop and one
    // for the cell, and never the selection walk.
    let (mut tree, mut renderer) = mounted(layout(Some(MEMBERS - 1), members(0)))?;
    renderer.change_focus(&tree, Some(id(BEFORE)), true);
    let before = renderer.focus_visits();
    tab(
        &mut tree,
        &mut renderer,
        false,
        CELL + u64::from(MEMBERS - 1),
    );
    assert_eq!(renderer.focus_visits() - before, 1 + u64::from(MEMBERS));
    Ok(())
}
