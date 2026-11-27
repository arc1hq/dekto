//! Controlled `TextInput`: creation, `set_input_state` semantics, replies and atomicity.
use crate::support::batch;
use tansy_core::editing::{ByteOffset, EditCommand, Selection, Utf16Offset};
use tansy_core::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn node(offset: u64) -> NodeId {
    NodeId::new(FIRST_NODE_ID + offset).expect("small offsets fit")
}

fn controlled(id: NodeId, value: &str, configure: impl FnOnce(&mut TextInputProps)) -> Op {
    let mut props = TextInputProps {
        value: Some(value.into()),
        ..TextInputProps::default()
    };
    configure(&mut props);
    Op::Create {
        id,
        kind: Kind::TextInput(Box::new(props)),
    }
}

fn selection(anchor: usize, head: usize) -> TextSelection {
    TextSelection {
        anchor: Utf16Offset(anchor),
        head: Utf16Offset(head),
    }
}

fn set(
    id: NodeId,
    expected: u64,
    text: Option<&str>,
    selected: Option<TextSelection>,
) -> Result<Op, ValueError> {
    InputStateRequest::new(id, expected, text.map(Into::into), selected).map(Op::SetInputState)
}

fn bytes(anchor: usize, head: usize) -> Selection {
    Selection {
        anchor: ByteOffset(anchor),
        head: ByteOffset(head),
    }
}

/// A tree holding one mounted controlled input `node(0)` with `value`.
fn mounted(value: &str) -> Result<Tree, Box<dyn std::error::Error>> {
    let mut tree = Tree::new();
    tree.apply(batch(vec![controlled(node(0), value, |_| {})]))?;
    Ok(tree)
}

fn replies(changes: &ChangeSet) -> Vec<(NodeId, InputReply)> {
    let mut replies: Vec<_> = changes
        .live
        .iter()
        .filter_map(|change| change.input_reply.map(|reply| (change.id, reply)))
        .collect();
    replies.sort_by_key(|(id, _)| *id);
    replies
}

fn op_error(result: Result<ChangeSet, ApplyError>) -> Option<(usize, Reason)> {
    match result {
        Err(ApplyError::Op { op, reason }) => Some((op, reason)),
        _ => None,
    }
}

fn state(tree: &Tree, id: NodeId) -> Result<&editing::EditState, &'static str> {
    tree.edit_state(id).ok_or("missing edit state")
}

#[test]
fn value_creates_a_controlled_input_with_a_caret_at_eof() -> TestResult {
    let mut tree = Tree::new();
    let changes = tree.apply(batch(vec![controlled(node(0), "a😀", |props| {
        props.placeholder = "hint".into();
    })]))?;
    let edit = state(&tree, node(0))?;
    assert_eq!(edit.text(), "a😀");
    assert_eq!(edit.selection(), bytes(5, 5));
    assert_eq!(edit.revision(), 0);
    assert_eq!(edit.marked_range(), None);
    // Live text and placeholder are charged; the retained `value` prop, like
    // `default_value`, is historical and is not charged twice.
    assert_eq!(tree.text_bytes(), 9);
    assert!(replies(&changes).is_empty());
    // An empty default_value is the default, indistinguishable from absence.
    tree.apply(batch(vec![controlled(node(1), "", |props| {
        props.default_value = String::new();
    })]))?;
    assert_eq!(state(&tree, node(1))?.text(), "");
    Ok(())
}

#[test]
fn value_with_a_default_value_is_a_mode_error_that_rolls_back() -> TestResult {
    let mut tree = mounted("kept")?;
    let before = tree.clone();
    let result = tree.apply(batch(vec![
        set(node(0), 0, Some("rolled back"), None)?,
        controlled(node(1), "x", |props| props.default_value = "y".into()),
    ]));
    assert_eq!(
        op_error(result),
        Some((1, Reason::InputMode { id: node(1) }))
    );
    assert_eq!(tree, before);
    Ok(())
}

#[test]
fn controlled_value_obeys_the_default_value_string_rules() {
    let mut tree = Tree::new();
    for value in ["a\nb", "a\rb", "a\u{2028}b", "a\u{2029}b"] {
        assert_eq!(
            op_error(tree.apply(batch(vec![controlled(node(0), value, |_| {})]))),
            Some((0, Reason::InputText { id: node(0) }))
        );
    }
    // A limit does not relax the string rules.
    assert_eq!(
        op_error(tree.apply(batch(vec![controlled(node(0), "a\nb", |props| {
            props.max_length_utf16 = Some(10);
        })]))),
        Some((0, Reason::InputText { id: node(0) }))
    );
    assert!(matches!(
        op_error(tree.apply(batch(vec![controlled(
            node(0),
            &"x".repeat(MAX_TEXT_BYTES + 1),
            |props| props.max_length_utf16 = Some(1)
        )]))),
        Some((
            0,
            Reason::Limit {
                resource: Resource::TextBytes,
                ..
            }
        ))
    ));
    assert_eq!(tree, Tree::new());
}

#[test]
fn a_mounted_input_never_changes_mode() -> TestResult {
    let mut tree = mounted("controlled")?;
    tree.apply(batch(vec![Op::Create {
        id: node(1),
        kind: Kind::TextInput(Box::default()),
    }]))?;
    let before = tree.clone();
    for target in [node(0), node(1)] {
        for value in [Patch::Set("next".to_owned()), Patch::Reset] {
            let patch = Op::Patch {
                id: target,
                props: PropsPatch {
                    input: Some(Box::new(TextInputPatch {
                        value,
                        ..TextInputPatch::default()
                    })),
                    ..PropsPatch::default()
                },
            };
            assert_eq!(
                op_error(tree.apply(batch(vec![patch]))),
                Some((0, Reason::InputMode { id: target }))
            );
            assert_eq!(tree, before);
        }
    }
    // A controlled input never carries a non-empty default_value, on create or patch;
    // empty or reset patches are validated and ignored as on uncontrolled inputs.
    let default_value = |update: Patch<String>| Op::Patch {
        id: node(0),
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                default_value: update,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    };
    assert_eq!(
        op_error(tree.apply(batch(vec![default_value(Patch::Set("mixed".into()))]))),
        Some((0, Reason::InputMode { id: node(0) }))
    );
    assert_eq!(tree, before);
    tree.apply(batch(vec![default_value(Patch::Set(String::new()))]))?;
    tree.apply(batch(vec![default_value(Patch::Reset)]))?;
    assert_eq!(state(&tree, node(0))?.text(), "controlled");
    Ok(())
}

#[test]
fn requests_are_valid_only_on_live_controlled_inputs() -> TestResult {
    let mut tree = mounted("x")?;
    tree.apply(batch(vec![
        Op::Create {
            id: node(1),
            kind: Kind::TextInput(Box::default()),
        },
        Op::Create {
            id: node(2),
            kind: Kind::View(Props::default()),
        },
        Op::Create {
            id: node(3),
            kind: Kind::Raw("raw".into()),
        },
        Op::Create {
            id: node(4),
            kind: Kind::View(Props::default()),
        },
        Op::Destroy { id: node(4) },
    ]))?;
    let before = tree.clone();
    for (target, reason) in [
        (node(1), Reason::InputMode { id: node(1) }),
        (node(2), Reason::Kind { id: node(2) }),
        (node(3), Reason::Kind { id: node(3) }),
        (node(4), Reason::Missing { id: node(4) }),
        (node(9), Reason::Missing { id: node(9) }),
    ] {
        let result = tree.apply(batch(vec![
            set(node(0), 0, Some("rolled back"), None)?,
            set(target, 0, Some("y"), None)?,
        ]));
        assert_eq!(op_error(result), Some((1, reason)));
        assert_eq!(tree, before);
    }
    Ok(())
}

#[test]
fn request_shape_needs_text_or_selection_and_a_safe_revision() -> TestResult {
    assert_eq!(
        InputStateRequest::new(node(0), 0, None, None),
        Err(ValueError::EmptyInputState)
    );
    assert_eq!(
        InputStateRequest::new(
            node(0),
            editing::MAX_EDIT_REVISION + 1,
            Some("x".into()),
            None
        ),
        Err(ValueError::EditRevision {
            value: editing::MAX_EDIT_REVISION + 1,
            maximum: editing::MAX_EDIT_REVISION,
        })
    );
    let request = InputStateRequest::new(
        node(0),
        editing::MAX_EDIT_REVISION,
        None,
        Some(selection(0, 0)),
    )?;
    assert_eq!(request.expected_revision(), editing::MAX_EDIT_REVISION);
    assert_eq!(request.text(), None);
    // No JavaScript number names an offset past 2^53 - 1 exactly, so no decoder may
    // produce one; the constructor holds the same line for Rust callers.
    let largest = usize::try_from(MAX_ID)?;
    for unsafe_selection in [selection(largest + 1, 0), selection(0, largest + 1)] {
        assert_eq!(
            InputStateRequest::new(node(0), 0, None, Some(unsafe_selection)),
            Err(ValueError::SelectionOffset {
                offset: largest + 1
            })
        );
    }
    InputStateRequest::new(node(0), 0, None, Some(selection(largest, largest)))?;
    Ok(())
}

#[test]
fn a_future_revision_is_a_typed_error_that_rolls_back() -> TestResult {
    let mut tree = mounted("abc")?;
    let before = tree.clone();
    let result = tree.apply(batch(vec![
        Op::Create {
            id: node(1),
            kind: Kind::Raw("rolled back".into()),
        },
        set(node(0), 1, Some("future"), None)?,
    ]));
    assert_eq!(
        op_error(result),
        Some((1, Reason::InputRevision { id: node(0) }))
    );
    assert_eq!(tree, before);
    Ok(())
}

#[test]
fn a_stale_request_changes_nothing_and_asks_for_a_resync() -> TestResult {
    let mut tree = mounted("a")?;
    // Native typing advances the edit revision to 1 without a commit.
    tree.edit_input(
        node(0),
        EditCommand::Replace {
            range: None,
            text: "b",
        },
    )?;
    let edit = state(&tree, node(0))?.clone();
    assert_eq!((edit.text(), edit.revision()), ("ab", 1));
    let text_bytes = tree.text_bytes();
    let revision = tree.revision();
    // JS computed "A" against revision 0; it must not erase the native "b". Its
    // selection is not checked against text JS has not seen.
    let changes = tree.apply(batch(vec![set(
        node(0),
        0,
        Some("A"),
        Some(selection(1, 1)),
    )?]))?;
    assert_eq!(tree.edit_state(node(0)), Some(&edit));
    assert_eq!(tree.text_bytes(), text_bytes);
    assert_eq!(tree.revision(), revision + 1);
    assert_eq!(replies(&changes), [(node(0), InputReply::Resync)]);
    let stale_selection = set(node(0), 0, None, Some(selection(9, 9)))?;
    let changes = tree.apply(batch(vec![stale_selection]))?;
    assert_eq!(replies(&changes), [(node(0), InputReply::Resync)]);
    assert_eq!(tree.edit_state(node(0)), Some(&edit));
    Ok(())
}

#[test]
fn an_exact_echo_changes_nothing_and_needs_no_reply() -> TestResult {
    let mut tree = mounted("a😀")?;
    tree.edit_input(
        node(0),
        EditCommand::Select {
            anchor: Utf16Offset(3),
            head: Utf16Offset(1),
        },
    )?;
    let edit = state(&tree, node(0))?.clone();
    assert_eq!(edit.revision(), 1);
    for request in [
        set(node(0), 1, Some("a😀"), None)?,
        set(node(0), 1, Some("a😀"), Some(selection(3, 1)))?,
        set(node(0), 1, None, Some(selection(3, 1)))?,
    ] {
        let changes = tree.apply(batch(vec![request]))?;
        assert!(changes.live.is_empty(), "{changes:?}");
        assert_eq!(tree.edit_state(node(0)), Some(&edit));
    }
    Ok(())
}

#[test]
fn text_only_replaces_the_text_with_a_caret_at_eof() -> TestResult {
    let mut tree = mounted("abc")?;
    tree.edit_input(node(0), EditCommand::Home { extend: false })?;
    let changes = tree.apply(batch(vec![set(node(0), 1, Some("x😀"), None)?]))?;
    let edit = state(&tree, node(0))?;
    assert_eq!(edit.text(), "x😀");
    assert_eq!(edit.selection(), bytes(5, 5));
    assert_eq!(edit.revision(), 2);
    assert_eq!(tree.text_bytes(), 5);
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    // The declaration did not change: the reply alone reports the edit state.
    assert!(changes.live.iter().all(|change| !change.input));
    Ok(())
}

#[test]
fn selection_only_keeps_the_text_and_may_be_backward() -> TestResult {
    let mut tree = mounted("a😀b")?;
    let changes = tree.apply(batch(vec![set(node(0), 0, None, Some(selection(4, 1)))?]))?;
    let edit = state(&tree, node(0))?;
    assert_eq!(edit.text(), "a😀b");
    assert_eq!(edit.selection(), bytes(6, 1));
    assert_eq!(edit.revision(), 1);
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    Ok(())
}

#[test]
fn text_and_selection_replace_together_against_the_new_text() -> TestResult {
    let mut tree = mounted("a")?;
    // Offset 4 is past the old text but within the new one.
    let changes = tree.apply(batch(vec![set(
        node(0),
        0,
        Some("x😀yz"),
        Some(selection(1, 4)),
    )?]))?;
    let edit = state(&tree, node(0))?;
    assert_eq!(edit.text(), "x😀yz");
    assert_eq!(edit.selection(), bytes(1, 6));
    assert_eq!(edit.revision(), 1);
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    // The same text with a new selection advances once and keeps the text.
    tree.apply(batch(vec![set(
        node(0),
        1,
        Some("x😀yz"),
        Some(selection(0, 0)),
    )?]))?;
    let edit = state(&tree, node(0))?;
    assert_eq!((edit.selection(), edit.revision()), (bytes(0, 0), 2));
    Ok(())
}

#[test]
fn selections_must_lie_on_scalar_boundaries_of_the_resulting_text() -> TestResult {
    let mut tree = mounted("abcd")?;
    let before = tree.clone();
    for (text, selected) in [
        (None, selection(5, 0)),
        (None, selection(0, 5)),
        (Some("a😀"), selection(2, 2)),
        (Some("a😀"), selection(0, 2)),
        (Some("a😀"), selection(4, 4)),
        // Valid against the old text, past the end of the new one.
        (Some("ab"), selection(4, 4)),
    ] {
        let result = tree.apply(batch(vec![
            Op::Create {
                id: node(1),
                kind: Kind::Raw("rolled back".into()),
            },
            set(node(0), 0, text, Some(selected))?,
        ]));
        assert_eq!(
            op_error(result),
            Some((1, Reason::InputText { id: node(0) })),
            "{text:?} {selected:?}"
        );
        assert_eq!(tree, before);
    }
    Ok(())
}

#[test]
fn composition_defers_changing_requests_and_keeps_the_preedit() -> TestResult {
    let mut tree = mounted("a")?;
    tree.edit_input(
        node(0),
        EditCommand::ReplaceAndMark {
            range: None,
            text: "か",
            selected: None,
        },
    )?;
    let edit = state(&tree, node(0))?.clone();
    assert!(edit.marked_range().is_some());
    let revision = edit.revision();
    for request in [
        set(node(0), revision, Some("A"), None)?,
        set(node(0), revision, None, Some(selection(0, 0)))?,
    ] {
        let changes = tree.apply(batch(vec![request]))?;
        assert_eq!(replies(&changes), [(node(0), InputReply::Resync)]);
        assert_eq!(tree.edit_state(node(0)), Some(&edit));
    }
    // An exact echo during composition is still a silent no-op that keeps the mark.
    let changes = tree.apply(batch(vec![set(node(0), revision, Some("aか"), None)?]))?;
    assert!(changes.live.is_empty());
    assert_eq!(tree.edit_state(node(0)), Some(&edit));
    // After the commit JS can reassert against the new revision.
    tree.edit_input(node(0), EditCommand::Unmark)?;
    let changes = tree.apply(batch(vec![set(node(0), revision + 1, Some("A"), None)?]))?;
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    assert_eq!(state(&tree, node(0))?.text(), "A");
    Ok(())
}

#[test]
fn replacement_text_obeys_input_limits_even_when_stale() -> TestResult {
    let mut tree = Tree::new();
    tree.apply(batch(vec![controlled(node(0), "ab", |props| {
        props.max_length_utf16 = Some(2);
    })]))?;
    tree.edit_input(node(0), EditCommand::Backspace)?;
    let before = tree.clone();
    // Expected 0 is stale (the field is at revision 1), but text rules do not depend on
    // how far native editing has advanced, so the outcome is deterministic.
    assert_eq!(
        op_error(tree.apply(batch(vec![set(node(0), 0, Some("a\nb"), None)?]))),
        Some((0, Reason::InputText { id: node(0) }))
    );
    assert_eq!(tree, before);
    assert!(matches!(
        op_error(tree.apply(batch(vec![set(
            node(0),
            0,
            Some(&"x".repeat(MAX_TEXT_BYTES + 1)),
            None
        )?]))),
        Some((
            0,
            Reason::Limit {
                resource: Resource::TextBytes,
                ..
            }
        ))
    ));
    assert_eq!(tree, before);
    // The limit bounds what the user adds, not what JS sets: stale text over it is
    // answered like any stale request.
    let changes = tree.apply(batch(vec![set(node(0), 0, Some("😀a"), None)?]))?;
    assert_eq!(replies(&changes), [(node(0), InputReply::Resync)]);
    assert_eq!(state(&tree, node(0))?.text(), "a");
    tree.apply(batch(vec![set(node(0), 1, Some("😀"), None)?]))?;
    assert_eq!(state(&tree, node(0))?.text(), "😀");
    Ok(())
}

#[test]
fn replacement_text_is_charged_to_byte_budgets() -> TestResult {
    let mut tree = mounted("")?;
    let before = tree.clone();
    assert!(matches!(
        op_error(tree.apply(batch(vec![set(
            node(0),
            0,
            Some(&"x".repeat(MAX_TEXT_BYTES + 1)),
            None
        )?]))),
        Some((
            0,
            Reason::Limit {
                resource: Resource::TextBytes,
                ..
            }
        ))
    ));
    assert_eq!(tree, before);
    // Fill the tree to one byte below its combined budget with fifteen full raw
    // strings and a nearly full one.
    let full = "x".repeat(MAX_TEXT_BYTES);
    let mut ops: Vec<Op> = (1..=15)
        .map(|offset| Op::Create {
            id: node(offset),
            kind: Kind::Raw(full.clone()),
        })
        .collect();
    ops.push(Op::Create {
        id: node(16),
        kind: Kind::Raw("x".repeat(MAX_TEXT_BYTES - 1)),
    });
    tree.apply(batch(ops))?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 1);
    let before = tree.clone();
    assert_eq!(
        op_error(tree.apply(batch(vec![set(node(0), 0, Some("ab"), None)?]))),
        Some((
            0,
            Reason::Limit {
                resource: Resource::TotalTextBytes,
                limit: MAX_TOTAL_TEXT_BYTES,
                value: MAX_TOTAL_TEXT_BYTES + 1,
            }
        ))
    );
    assert_eq!(tree, before);
    tree.apply(batch(vec![set(node(0), 0, Some("a"), None)?]))?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    // Shrinking frees budget immediately.
    tree.apply(batch(vec![set(node(0), 1, Some(""), None)?]))?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 1);
    Ok(())
}

#[test]
fn the_batch_text_budget_counts_request_text_before_any_op_runs() -> TestResult {
    let mut tree = mounted("")?;
    tree.apply(batch(
        (1..=16)
            .map(|offset| controlled(node(offset), "", |_| {}))
            .collect(),
    ))?;
    let full = "x".repeat(MAX_TEXT_BYTES);
    let ops = (0..=16)
        .map(|offset| set(node(offset), 0, Some(&full), None))
        .collect::<Result<Vec<_>, _>>()?;
    let before = tree.clone();
    assert_eq!(
        tree.apply(batch(ops)),
        Err(ApplyError::Batch {
            reason: Reason::Limit {
                resource: Resource::BatchTextBytes,
                limit: MAX_BATCH_TEXT_BYTES,
                value: MAX_BATCH_TEXT_BYTES + MAX_TEXT_BYTES,
            }
        })
    );
    assert_eq!(tree, before);
    Ok(())
}

#[test]
fn a_later_invalid_op_restores_text_selection_revision_and_bytes() -> TestResult {
    let mut tree = mounted("abc")?;
    tree.apply(batch(vec![controlled(node(1), "q", |_| {})]))?;
    let before = tree.clone();
    let result = tree.apply(batch(vec![
        set(
            node(0),
            0,
            Some("a much longer replacement"),
            Some(selection(0, 1)),
        )?,
        set(node(1), 0, None, Some(selection(0, 0)))?,
        Op::Append {
            parent: node(0),
            child: node(1),
        },
    ]));
    assert_eq!(
        op_error(result),
        Some((
            2,
            Reason::ChildKind {
                parent: node(0),
                child: node(1),
            }
        ))
    );
    // Whole-tree equality covers every edit state (text, selection, mark, revision)
    // and the byte accounting.
    assert_eq!(tree, before);
    assert_eq!(state(&tree, node(0))?.revision(), 0);
    // The rejected batch did not consume either input's one request.
    let changes = tree.apply(batch(vec![
        set(node(0), 0, Some("again"), None)?,
        set(node(1), 0, None, Some(selection(0, 0)))?,
    ]))?;
    assert_eq!(
        replies(&changes),
        [(node(0), InputReply::Ack), (node(1), InputReply::Ack)]
    );
    Ok(())
}

#[test]
fn a_stale_request_does_not_invalidate_its_sibling_ops() -> TestResult {
    let mut tree = mounted("a")?;
    tree.apply(batch(vec![controlled(node(1), "b", |_| {})]))?;
    tree.edit_input(
        node(0),
        EditCommand::Replace {
            range: None,
            text: "!",
        },
    )?;
    let changes = tree.apply(batch(vec![
        set(node(0), 0, Some("stale"), None)?,
        set(node(1), 0, Some("fresh"), None)?,
        Op::Create {
            id: node(2),
            kind: Kind::Raw("sibling".into()),
        },
    ]))?;
    assert_eq!(state(&tree, node(0))?.text(), "a!");
    assert_eq!(state(&tree, node(1))?.text(), "fresh");
    assert!(tree.get(node(2)).is_some());
    assert_eq!(
        replies(&changes),
        [(node(0), InputReply::Resync), (node(1), InputReply::Ack)]
    );
    Ok(())
}

#[test]
fn a_second_request_for_one_input_in_a_batch_is_rejected() -> TestResult {
    let mut tree = mounted("a")?;
    let before = tree.clone();
    for second in [
        set(node(0), 0, Some("stale"), None)?,
        set(node(0), 1, Some("predicted"), None)?,
        set(node(0), 0, Some("a"), None)?,
    ] {
        let result = tree.apply(batch(vec![set(node(0), 0, Some("b"), None)?, second]));
        assert_eq!(
            op_error(result),
            Some((1, Reason::InputRevision { id: node(0) }))
        );
        assert_eq!(tree, before);
    }
    // An exact echo also counts as the input's request.
    let result = tree.apply(batch(vec![
        set(node(0), 0, Some("a"), None)?,
        set(node(0), 0, Some("b"), None)?,
    ]));
    assert_eq!(
        op_error(result),
        Some((1, Reason::InputRevision { id: node(0) }))
    );
    Ok(())
}

#[test]
fn replies_are_reported_for_created_inputs_but_not_destroyed_ones() -> TestResult {
    let mut tree = mounted("gone")?;
    let changes = tree.apply(batch(vec![
        controlled(node(1), "new", |_| {}),
        set(node(1), 0, Some("acknowledged"), None)?,
        set(node(0), 0, Some("dropped"), None)?,
        Op::Destroy { id: node(0) },
    ]))?;
    let created = changes
        .live
        .iter()
        .find(|change| change.id == node(1))
        .ok_or("created input not reported")?;
    assert!(created.created);
    assert_eq!(created.input_reply, Some(InputReply::Ack));
    assert_eq!(changes.live.len(), 1);
    assert_eq!(changes.destroyed, [node(0)]);
    assert_eq!(state(&tree, node(1))?.revision(), 1);
    // A node created, requested and destroyed in one commit is not reported at all.
    let changes = tree.apply(batch(vec![
        controlled(node(2), "brief", |_| {}),
        set(node(2), 0, Some("x"), None)?,
        Op::Destroy { id: node(2) },
    ]))?;
    assert!(changes.live.is_empty() && changes.destroyed.is_empty());
    Ok(())
}

#[test]
fn read_only_controlled_inputs_still_accept_requests() -> TestResult {
    let mut tree = Tree::new();
    tree.apply(batch(vec![controlled(node(0), "a", |props| {
        props.editable = false;
    })]))?;
    let changes = tree.apply(batch(vec![set(node(0), 0, Some("b"), None)?]))?;
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    assert_eq!(state(&tree, node(0))?.text(), "b");
    Ok(())
}

#[test]
fn coalescing_keeps_a_snapshot_a_sync_reply_only_if_both_were() -> TestResult {
    let snapshot = |revision, sync: bool| {
        TextChange::new("a".into(), revision, selection(1, 1), None)
            .map(|change| change.with_sync(sync))
    };
    assert!(!snapshot(1, false)?.sync());
    for (older, newer, merged) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let survivor = snapshot(1, older)?.coalesce(snapshot(2, newer)?);
        assert_eq!(survivor.revision(), 2);
        assert_eq!(survivor.sync(), merged, "{older} {newer}");
    }
    Ok(())
}

fn limit_patch(id: NodeId, limit: usize) -> Op {
    Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                max_length_utf16: Patch::Set(limit),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }
}

#[test]
fn a_limit_lowered_while_the_user_types_past_it_never_fails_the_batch() -> TestResult {
    let mut tree = Tree::new();
    tree.apply(batch(vec![controlled(node(0), "ab", |props| {
        props.max_length_utf16 = Some(5);
    })]))?;
    // JS saw revision 0 and commits a lower limit; meanwhile native typed to "abcd".
    for text in ["c", "d"] {
        tree.edit_input(node(0), EditCommand::Replace { range: None, text })?;
    }
    let changes = tree.apply(batch(vec![
        set(node(0), 0, Some("ab"), None)?,
        limit_patch(node(0), 3),
    ]))?;
    // The request was stale and the limit applies to later insertions only.
    assert_eq!(replies(&changes), [(node(0), InputReply::Resync)]);
    let edit = state(&tree, node(0))?;
    assert_eq!((edit.text(), edit.revision()), ("abcd", 2));
    assert!(
        tree.edit_input(
            node(0),
            EditCommand::Replace {
                range: None,
                text: "e"
            }
        )
        .is_err()
    );
    tree.edit_input(node(0), EditCommand::Backspace)?;
    assert_eq!(state(&tree, node(0))?.text(), "abc");
    // JS may set text over the lowered limit, as a browser's `value` may exceed its
    // `maxlength`; the limit still refuses what the user adds after it.
    let changes = tree.apply(batch(vec![set(node(0), 3, Some("abcd"), None)?]))?;
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    assert_eq!(state(&tree, node(0))?.text(), "abcd");
    tree.apply(batch(vec![set(node(0), 4, Some("ab"), None)?]))?;
    assert_eq!(state(&tree, node(0))?.text(), "ab");
    Ok(())
}

fn insert(tree: &mut Tree, text: &str) -> Result<editing::EditEffect, editing::InputEditError> {
    tree.edit_input(node(0), EditCommand::Replace { range: None, text })
}

#[test]
fn app_text_over_the_limit_applies_and_the_limit_bounds_only_what_the_user_adds() -> TestResult {
    let refused = Err(editing::InputEditError::Edit(
        editing::EditError::MaxLengthExceeded { limit: 2 },
    ));
    let mut tree = Tree::new();
    // A value over the limit at creation is the app's text: shown unchanged.
    tree.apply(batch(vec![controlled(node(0), "abcd", |props| {
        props.max_length_utf16 = Some(2);
    })]))?;
    let edit = state(&tree, node(0))?;
    assert_eq!((edit.text(), edit.revision()), ("abcd", 0));
    assert_eq!(tree.text_bytes(), 4);
    let before = tree.clone();
    assert_eq!(insert(&mut tree, "e"), refused);
    assert_eq!(tree, before);
    // The app formats what was typed past the limit (1234 → 1,234 under four units).
    let changes = tree.apply(batch(vec![set(node(0), 0, Some("1,234"), None)?]))?;
    assert_eq!(replies(&changes), [(node(0), InputReply::Ack)]);
    let edit = state(&tree, node(0))?;
    assert_eq!((edit.text(), edit.revision()), ("1,234", 1));
    assert_eq!(edit.selection(), bytes(5, 5));
    assert_eq!(tree.text_bytes(), 5);
    // Counted in UTF-16 units: a surrogate pair is two.
    tree.apply(batch(vec![set(node(0), 1, Some("😀😀"), None)?]))?;
    assert_eq!(state(&tree, node(0))?.text(), "😀😀");
    // Typing, paste and composition that insert are refused while over the limit;
    // a replacement that removes more than it inserts is still an insertion.
    let before = tree.clone();
    assert_eq!(insert(&mut tree, "x"), refused);
    assert_eq!(
        tree.edit_input(
            node(0),
            EditCommand::ReplaceAndMark {
                range: None,
                text: "か",
                selected: None,
            }
        ),
        refused
    );
    assert_eq!(tree, before);
    tree.edit_input(node(0), EditCommand::SelectAll)?;
    let selected = tree.clone();
    assert_eq!(insert(&mut tree, "abc"), refused);
    assert_eq!(tree, selected);
    // Deletions always apply, and typing resumes once the result fits.
    tree.edit_input(node(0), EditCommand::Backspace)?;
    assert_eq!(state(&tree, node(0))?.text(), "");
    insert(&mut tree, "ab")?;
    assert_eq!(insert(&mut tree, "c"), refused);
    Ok(())
}

#[test]
fn a_batch_that_set_text_over_the_limit_and_then_failed_rolls_back() -> TestResult {
    let mut tree = Tree::new();
    tree.apply(batch(vec![controlled(node(0), "ab", |props| {
        props.max_length_utf16 = Some(2);
    })]))?;
    let before = tree.clone();
    let missing = node(9);
    assert_eq!(
        op_error(tree.apply(batch(vec![
            set(node(0), 0, Some("abcdef"), None)?,
            Op::Destroy { id: missing },
        ]))),
        Some((1, Reason::Missing { id: missing }))
    );
    assert_eq!(tree, before);
    assert_eq!(state(&tree, node(0))?.text(), "ab");
    Ok(())
}
