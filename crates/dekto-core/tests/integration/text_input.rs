//! Uncontrolled input state, budgeting and transaction guarantees.
use crate::support::batch;
use dekto_core::*;

fn input(id: NodeId, text: &str, placeholder: &str) -> Op {
    Op::Create {
        id,
        kind: Kind::TextInput(Box::new(TextInputProps {
            default_value: text.into(),
            placeholder: placeholder.into(),
            ..TextInputProps::default()
        })),
    }
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn initialization_updates_and_destruction_preserve_live_state_and_budget() -> TestResult {
    let mut tree = Tree::new();
    let id = NodeId::new(FIRST_NODE_ID)?;
    tree.apply(batch(vec![input(id, "a😀", "hint")]))?;
    let state = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!(state.text(), "a😀");
    assert_eq!(state.revision(), 0);
    assert_eq!(tree.text_bytes(), 9);
    let state = state.clone();
    let changes = tree.apply(batch(vec![Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                default_value: Patch::Set("ignored".into()),
                placeholder: Patch::Set("next hint".into()),
                editable: Patch::Set(false),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    assert_eq!(tree.edit_state(id), Some(&state));
    assert!(changes.live.iter().any(|change| change.input));
    assert_eq!(tree.text_bytes(), 14);
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            Op::Patch {
                id,
                props: PropsPatch {
                    input: Some(Box::new(TextInputPatch {
                        placeholder: Patch::Set("rollback".into()),
                        max_length_utf16: Patch::Set(8),
                        ..TextInputPatch::default()
                    })),
                    ..PropsPatch::default()
                }
            },
            Op::Append {
                parent: id,
                child: id
            }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    tree.apply(batch(vec![Op::Destroy { id }]))?;
    assert!(tree.edit_state(id).is_none());
    assert_eq!(tree.text_bytes(), 0);
    Ok(())
}

#[test]
fn per_string_aggregate_and_batch_budgets_include_inputs() -> TestResult {
    let mut tree = Tree::new();
    let first = NodeId::new(FIRST_NODE_ID)?;
    let oversized = "x".repeat(MAX_TEXT_BYTES + 1);
    assert!(matches!(
        tree.apply(batch(vec![input(first, &oversized, "")])),
        Err(ApplyError::Op {
            reason: Reason::Limit {
                resource: Resource::TextBytes,
                ..
            },
            ..
        })
    ));
    assert!(matches!(
        tree.apply(batch(vec![input(first, "", &oversized)])),
        Err(ApplyError::Op {
            reason: Reason::Limit {
                resource: Resource::TextBytes,
                ..
            },
            ..
        })
    ));
    let full = "x".repeat(MAX_TEXT_BYTES);
    let ops = (0..8)
        .map(|offset| Ok(input(NodeId::new(FIRST_NODE_ID + offset)?, &full, &full)))
        .collect::<Result<Vec<_>, ValueError>>()?;
    tree.apply(batch(ops))?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    let before = tree.clone();
    assert!(matches!(
        tree.apply(batch(vec![input(NodeId::new(FIRST_NODE_ID + 8)?, "", "x")])),
        Err(ApplyError::Op {
            reason: Reason::Limit {
                resource: Resource::TotalTextBytes,
                ..
            },
            ..
        })
    ));
    assert_eq!(tree, before);
    let patches = (0..17)
        .map(|_| Op::Patch {
            id: first,
            props: PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    placeholder: Patch::Set(full.clone()),
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        })
        .collect();
    assert!(matches!(
        tree.apply(batch(patches)),
        Err(ApplyError::Batch {
            reason: Reason::Limit {
                resource: Resource::BatchTextBytes,
                ..
            }
        })
    ));
    assert_eq!(tree, before);
    Ok(())
}

#[test]
fn wire_rejects_unpaired_surrogates_without_mutation() {
    for text in [r"\ud800", r"\udfff"] {
        let source = format!(
            r#"{{"version":{version},"ops":[{{"op":"create","id":65536,"kind":{{"text_input":{{"default_value":"{text}"}}}}}}]}}"#,
            version = dekto_core::PROTOCOL_VERSION
        );
        assert!(serde_json::from_str::<Batch>(&source).is_err());
    }
}

#[test]
fn input_defaults_and_reset_keep_focus_and_constraints_consistent() -> TestResult {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![input(id, "😀", "hint")]))?;
    tree.apply(batch(vec![Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                max_length_utf16: Patch::Set(2),
                editable: Patch::Set(false),
                change_text: Patch::Set(true),
                submit: Patch::Set(true),
                ..TextInputPatch::default()
            })),
            focusable: Patch::Set(false.into()),
            ..PropsPatch::default()
        },
    }]))?;
    // A limit below the live text is accepted and keeps the text (see
    // `a_lowered_limit_keeps_live_text_and_refuses_only_insertions`).
    tree.apply(batch(vec![Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                max_length_utf16: Patch::Set(1),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "😀");
    tree.apply(batch(vec![Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                max_length_utf16: Patch::Reset,
                default_value: Patch::Reset,
                placeholder: Patch::Reset,
                editable: Patch::Reset,
                change_text: Patch::Reset,
                submit: Patch::Reset,
                ..TextInputPatch::default()
            })),
            focusable: Patch::Reset,
            ..PropsPatch::default()
        },
    }]))?;
    let NodeKind::Element(Kind::TextInput(input)) = tree.get(id).ok_or("missing input")?.kind()
    else {
        return Err("wrong kind".into());
    };
    assert_eq!(input.props.focusable, Focusable::Yes);
    assert!(input.editable);
    assert!(!input.change_text && !input.submit);
    assert!(input.max_length_utf16.is_none());
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "😀");
    assert_eq!(tree.text_bytes(), 4);
    Ok(())
}

fn input_field_patches() -> Vec<(&'static str, TextInputPatch)> {
    let keep = TextInputPatch::default;
    vec![
        (
            "default_value",
            TextInputPatch {
                default_value: Patch::Set("x".into()),
                ..keep()
            },
        ),
        (
            "placeholder",
            TextInputPatch {
                placeholder: Patch::Reset,
                ..keep()
            },
        ),
        (
            "editable",
            TextInputPatch {
                editable: Patch::Set(false),
                ..keep()
            },
        ),
        (
            "max_length_utf16",
            TextInputPatch {
                max_length_utf16: Patch::Set(4),
                ..keep()
            },
        ),
        (
            "value",
            TextInputPatch {
                value: Patch::Reset,
                ..keep()
            },
        ),
        (
            "change_text",
            TextInputPatch {
                change_text: Patch::Set(true),
                ..keep()
            },
        ),
        (
            "submit",
            TextInputPatch {
                submit: Patch::Reset,
                ..keep()
            },
        ),
    ]
}

fn patch_op(id: NodeId, props: PropsPatch) -> Op {
    Op::Patch { id, props }
}

#[test]
fn op_stays_compact_because_input_patch_fields_are_boxed() {
    // Each boxed patch group costs one pointer: input, image, accessibility and layer.
    assert_eq!(size_of::<Option<Box<TextInputPatch>>>(), size_of::<usize>());
    assert_eq!(
        size_of::<Option<Box<Patch<Accessibility>>>>(),
        size_of::<usize>()
    );
    assert_eq!(
        size_of::<Option<Box<Patch<dekto_core::Layer>>>>(),
        size_of::<usize>()
    );
    assert!(size_of::<PropsPatch>() <= 120);
    assert!(size_of::<Op>() <= 128);
}

#[test]
fn every_input_field_is_rejected_on_view_and_text_patches() -> TestResult {
    let view = NodeId::new(FIRST_NODE_ID)?;
    let text = NodeId::new(FIRST_NODE_ID + 1)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![
        Op::Create {
            id: view,
            kind: Kind::View(Props::default()),
        },
        Op::Create {
            id: text,
            kind: Kind::Text(Props::default()),
        },
    ]))?;
    let before = tree.clone();
    for (field, input) in input_field_patches() {
        for id in [view, text] {
            let result = tree.apply(batch(vec![patch_op(
                id,
                PropsPatch {
                    input: Some(Box::new(input.clone())),
                    ..PropsPatch::default()
                },
            )]));
            assert!(
                matches!(
                    result,
                    Err(ApplyError::Op {
                        op: 0,
                        reason: Reason::Kind { id: rejected },
                    }) if rejected == id
                ),
                "{field} on {id:?}: {result:?}"
            );
            assert_eq!(tree, before, "{field}");
        }
    }
    // An input field next to a Text-invalid scroll is still the same kind error.
    let result = tree.apply(batch(vec![patch_op(
        text,
        PropsPatch {
            input: Some(Box::new(TextInputPatch {
                value: Patch::Reset,
                ..TextInputPatch::default()
            })),
            scroll: Patch::Set(Scroll::Vertical),
            ..PropsPatch::default()
        },
    )]));
    assert!(matches!(
        result,
        Err(ApplyError::Op {
            reason: Reason::Kind { .. },
            ..
        })
    ));
    // A present group whose fields are all Keep is the same as no group at all.
    tree.apply(batch(vec![patch_op(
        view,
        PropsPatch {
            input: Some(Box::default()),
            ..PropsPatch::default()
        },
    )]))?;
    assert_eq!(
        tree.get(view).ok_or("missing view")?.kind(),
        before.get(view).ok_or("missing view")?.kind()
    );
    Ok(())
}

#[test]
fn controlled_value_takes_precedence_over_scroll_on_inputs() -> TestResult {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![input(id, "", "")]))?;
    let before = tree.clone();
    let result = tree.apply(batch(vec![patch_op(
        id,
        PropsPatch {
            input: Some(Box::new(TextInputPatch {
                value: Patch::Set("controlled".into()),
                ..TextInputPatch::default()
            })),
            scroll: Patch::Set(Scroll::Vertical),
            ..PropsPatch::default()
        },
    )]));
    assert!(matches!(
        result,
        Err(ApplyError::Op {
            reason: Reason::InputMode { .. },
            ..
        })
    ));
    for props in [
        PropsPatch {
            scroll: Patch::Set(Scroll::Vertical),
            ..PropsPatch::default()
        },
        PropsPatch {
            list: Some(Box::new(Patch::Reset)),
            ..PropsPatch::default()
        },
    ] {
        let result = tree.apply(batch(vec![patch_op(id, props)]));
        assert!(
            matches!(
                result,
                Err(ApplyError::Op {
                    reason: Reason::Kind { .. },
                    ..
                })
            ),
            "{result:?}"
        );
    }
    assert_eq!(tree, before);
    Ok(())
}

#[test]
fn serde_wire_keeps_input_fields_flat_and_allocates_only_when_one_changes() -> TestResult {
    let decode = |props: &str| -> Result<PropsPatch, Box<dyn std::error::Error>> {
        let op: Op =
            serde_json::from_str(&format!(r#"{{"op":"patch","id":65536,"props":{props}}}"#))?;
        match op {
            Op::Patch { props, .. } => Ok(props),
            _ => Err("not a patch".into()),
        }
    };
    assert_eq!(decode(r#"{"style":"reset"}"#)?.input, None);
    assert_eq!(
        decode(r#"{"default_value":"keep","submit":"keep"}"#)?.input,
        None
    );
    let patch = decode(r#"{"submit":{"set":true},"hidden":"reset"}"#)?;
    assert_eq!(
        patch.input.as_deref(),
        Some(&TextInputPatch {
            submit: Patch::Set(true),
            ..TextInputPatch::default()
        })
    );
    assert_eq!(patch.hidden, Patch::Reset);
    assert!(decode(r#"{"input":{}}"#).is_err());
    let encoded = serde_json::to_value(&patch)?;
    let object = encoded.as_object().ok_or("patch is not an object")?;
    assert!(!object.contains_key("input"));
    assert_eq!(
        object.get("submit"),
        Some(&serde_json::json!({"set": true}))
    );
    assert_eq!(object.get("placeholder"), Some(&serde_json::json!("keep")));
    assert_eq!(serde_json::from_value::<PropsPatch>(encoded)?, patch);
    Ok(())
}

#[test]
fn inputs_cannot_be_created_as_scroll_or_list_containers() -> TestResult {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let list = ListConfig {
        outline: false,
        row_metadata: dekto_core::ListMetadata::default(),
        reorder: false,
        selection: None,
        windowed: false,
        axis: ListAxis::Vertical,
        extent: ListExtent::Fixed(ItemExtent::new(40.0)?),
        overscan: None,
        stick_to_end: false,
    };
    let mut tree = Tree::new();
    for props in [
        Props {
            scroll: Scroll::Vertical,
            ..Props::default()
        },
        Props {
            list: Some(Box::new(list)),
            ..Props::default()
        },
    ] {
        let result = tree.apply(batch(vec![Op::Create {
            id,
            kind: Kind::TextInput(Box::new(TextInputProps {
                props,
                ..TextInputProps::default()
            })),
        }]));
        assert!(
            matches!(
                result,
                Err(ApplyError::Op {
                    reason: Reason::Kind { .. },
                    ..
                })
            ),
            "{result:?}"
        );
        assert_eq!(tree, Tree::new());
    }
    for field in [
        r#""scroll":"vertical""#,
        r#""list":{"axis":"vertical","item_extent":40}"#,
    ] {
        let source = format!(
            r#"{{"version":{version},"ops":[{{"op":"create","id":65536,"kind":{{"text_input":{{{field}}}}}}}]}}"#,
            version = dekto_core::PROTOCOL_VERSION
        );
        assert!(serde_json::from_str::<Batch>(&source).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn native_selection_validates_endpoints_and_advances_only_on_change() -> TestResult {
    use dekto_core::editing::{ByteOffset, EditEffect, Selection, SelectionError};
    let mut tree = Tree::new();
    let root = NodeId::new(0)?;
    tree.add_root(root)?;
    let id = NodeId::new(FIRST_NODE_ID)?;
    let view = NodeId::new(FIRST_NODE_ID + 1)?;
    tree.apply(batch(vec![
        input(id, "a😀b", "hint"),
        Op::Create {
            id: view,
            kind: Kind::View(Props::default()),
        },
    ]))?;
    let tree_revision = tree.revision();
    let selection = |anchor, head| Selection {
        anchor: ByteOffset(anchor),
        head: ByteOffset(head),
    };
    assert_eq!(
        tree.set_selection(id, selection(5, 1))?,
        EditEffect::Changed {
            text: false,
            selection: true,
            mark: false,
        }
    );
    let state = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!(state.selection(), selection(5, 1));
    assert_eq!(state.revision(), 1);
    assert_eq!(state.text(), "a😀b");
    // Repeating the selection is unchanged and keeps the revision.
    assert_eq!(
        tree.set_selection(id, selection(5, 1))?,
        EditEffect::Unchanged
    );
    let before = tree.clone();
    for (target, requested, error) in [
        (
            id,
            selection(0, 7),
            SelectionError::OutOfBounds {
                offset: 7,
                length: 6,
            },
        ),
        (
            id,
            selection(2, 0),
            SelectionError::NotScalarBoundary { offset: 2 },
        ),
        (view, selection(0, 0), SelectionError::NotInput { id: view }),
        (
            NodeId::new(FIRST_NODE_ID + 9)?,
            selection(0, 0),
            SelectionError::UnknownNode {
                id: NodeId::new(FIRST_NODE_ID + 9)?,
            },
        ),
    ] {
        assert_eq!(tree.set_selection(target, requested), Err(error));
        assert_eq!(tree, before);
    }
    assert_eq!(
        tree.edit_state(id)
            .map(dekto_core::editing::EditState::revision),
        Some(1)
    );
    assert_eq!(tree.revision(), tree_revision);
    Ok(())
}

fn input_with(id: NodeId, text: &str, configure: impl FnOnce(&mut TextInputProps)) -> Op {
    let mut props = TextInputProps {
        default_value: text.into(),
        ..TextInputProps::default()
    };
    configure(&mut props);
    Op::Create {
        id,
        kind: Kind::TextInput(Box::new(props)),
    }
}

fn utf16(start: usize, end: usize) -> std::ops::Range<editing::Utf16Offset> {
    editing::Utf16Offset(start)..editing::Utf16Offset(end)
}

#[test]
fn native_edits_track_budget_keep_tree_revision_and_reject_atomically() -> TestResult {
    use dekto_core::editing::{EditCommand, EditEffect, EditError, InputEditError};
    let mut tree = Tree::new();
    let id = NodeId::new(FIRST_NODE_ID)?;
    let view = NodeId::new(FIRST_NODE_ID + 1)?;
    tree.apply(batch(vec![
        input_with(id, "ab", |props| props.max_length_utf16 = Some(4)),
        Op::Create {
            id: view,
            kind: Kind::View(Props::default()),
        },
    ]))?;
    let tree_revision = tree.revision();
    assert_eq!(
        tree.edit_input(
            id,
            EditCommand::Replace {
                range: None,
                text: "c",
            },
        )?,
        EditEffect::Changed {
            text: true,
            selection: true,
            mark: false,
        }
    );
    assert_eq!(tree.text_bytes(), 3);
    let before = tree.clone();
    // "abc" is 3 units; a surrogate pair would make 5, so nothing is inserted, not
    // even one half of it.
    for (target, command, error) in [
        (
            id,
            EditCommand::Replace {
                range: None,
                text: "😀",
            },
            InputEditError::Edit(EditError::MaxLengthExceeded { limit: 4 }),
        ),
        (
            id,
            EditCommand::ReplaceAndMark {
                range: None,
                text: "xy",
                selected: None,
            },
            InputEditError::Edit(EditError::MaxLengthExceeded { limit: 4 }),
        ),
        (
            view,
            EditCommand::SelectAll,
            InputEditError::NotInput { id: view },
        ),
        (
            NodeId::new(FIRST_NODE_ID + 9)?,
            EditCommand::Backspace,
            InputEditError::UnknownNode {
                id: NodeId::new(FIRST_NODE_ID + 9)?,
            },
        ),
    ] {
        assert_eq!(tree.edit_input(target, command), Err(error));
        assert_eq!(tree, before);
    }
    // Exactly at the limit is accepted.
    tree.edit_input(
        id,
        EditCommand::Replace {
            range: None,
            text: "d",
        },
    )?;
    let state = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!(state.text(), "abcd");
    assert_eq!(state.revision(), 2);
    assert_eq!(tree.revision(), tree_revision);
    // Destruction releases the live length, not the initial one.
    tree.apply(batch(vec![Op::Destroy { id }]))?;
    assert_eq!(tree.text_bytes(), 0);
    Ok(())
}

#[test]
fn read_only_inputs_reject_text_commands_but_allow_selection() -> TestResult {
    use dekto_core::editing::{EditCommand, EditEffect, InputEditError, Utf16Offset};
    let mut tree = Tree::new();
    let id = NodeId::new(FIRST_NODE_ID)?;
    tree.apply(batch(vec![input_with(id, "a😀b", |props| {
        props.editable = false;
    })]))?;
    let before = tree.clone();
    for command in [
        EditCommand::Replace {
            range: None,
            text: "x",
        },
        EditCommand::Replace {
            range: Some(utf16(0, 1)),
            text: "",
        },
        EditCommand::ReplaceAndMark {
            range: None,
            text: "か",
            selected: None,
        },
        EditCommand::Backspace,
        EditCommand::Delete,
    ] {
        assert!(command.edits_text());
        assert_eq!(
            tree.edit_input(id, command),
            Err(InputEditError::ReadOnly { id })
        );
        assert_eq!(tree, before);
    }
    assert_eq!(
        tree.edit_input(id, EditCommand::Unmark)?,
        EditEffect::Unchanged
    );
    tree.edit_input(id, EditCommand::MoveLeft { extend: true })?;
    let state = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!(
        (state.selection().anchor.0, state.selection().head.0),
        (6, 5)
    );
    tree.edit_input(id, EditCommand::SelectAll)?;
    // A platform selection inside the surrogate pair rounds forward past it.
    tree.edit_input(
        id,
        EditCommand::Select {
            anchor: Utf16Offset(2),
            head: Utf16Offset(0),
        },
    )?;
    let state = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!(
        (state.selection().anchor.0, state.selection().head.0),
        (5, 0)
    );
    assert_eq!(state.text(), "a😀b");
    // Making the input editable again lets the same command through.
    tree.apply(batch(vec![Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                editable: Patch::Reset,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    tree.edit_input(id, EditCommand::Backspace)?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "b");
    Ok(())
}

#[test]
fn native_growth_stops_at_the_combined_text_budget() -> TestResult {
    use dekto_core::editing::{EditCommand, EditError, InputEditError};
    let mut tree = Tree::new();
    let block = "x".repeat(MAX_TEXT_BYTES);
    let mut next = FIRST_NODE_ID;
    // Sixteen full raw texts fill the combined budget, in batches under the
    // per-batch cap.
    for _ in 0..2 {
        let mut ops = Vec::new();
        for _ in 0..8 {
            ops.push(Op::Create {
                id: NodeId::new(next)?,
                kind: Kind::Raw(block.clone()),
            });
            next += 1;
        }
        tree.apply(batch(ops))?;
    }
    let id = NodeId::new(next)?;
    tree.apply(batch(vec![input_with(id, "", |_| {})]))?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    let insert = |text| EditCommand::Replace { range: None, text };
    let before = tree.clone();
    assert_eq!(
        tree.edit_input(id, insert("a")),
        Err(InputEditError::Edit(EditError::TreeTextBudget))
    );
    assert_eq!(tree, before);
    // Free three bytes elsewhere; the field may grow into exactly that remainder.
    tree.apply(batch(vec![Op::Text {
        id: NodeId::new(FIRST_NODE_ID)?,
        text: "x".repeat(MAX_TEXT_BYTES - 3),
    }]))?;
    let before = tree.clone();
    assert_eq!(
        tree.edit_input(id, insert("abcd")),
        Err(InputEditError::Edit(EditError::TreeTextBudget))
    );
    assert_eq!(tree, before);
    tree.edit_input(id, insert("abc"))?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    // Deletion always fits, even with the budget exhausted.
    tree.edit_input(id, EditCommand::Backspace)?;
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 1);
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "ab");
    // The per-field limit still binds before the combined one.
    let mut tree = Tree::new();
    tree.apply(batch(vec![input_with(id, &block, |_| {})]))?;
    assert_eq!(
        tree.edit_input(id, insert("z")),
        Err(InputEditError::Edit(EditError::TextTooLong))
    );
    Ok(())
}

fn limit_patch(id: NodeId, limit: Patch<usize>) -> Op {
    patch_op(
        id,
        PropsPatch {
            input: Some(Box::new(TextInputPatch {
                max_length_utf16: limit,
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    )
}

#[test]
fn a_lowered_limit_keeps_live_text_and_refuses_only_insertions() -> TestResult {
    use dekto_core::editing::{EditCommand, EditError, InputEditError};
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![input_with(id, "ab", |props| {
        props.max_length_utf16 = Some(5);
    })]))?;
    // The user types past the limit JS is about to set, before JS sees the edit.
    for text in ["c", "d"] {
        tree.edit_input(id, EditCommand::Replace { range: None, text })?;
    }
    let revision = tree.edit_state(id).ok_or("missing state")?.revision();
    // The lowering batch succeeds: no truncation, no error, no edit revision.
    tree.apply(batch(vec![limit_patch(id, Patch::Set(3))]))?;
    let edit = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!((edit.text(), edit.revision()), ("abcd", revision));
    assert_eq!(tree.text_bytes(), 4);
    let refused = Err(InputEditError::Edit(EditError::MaxLengthExceeded {
        limit: 3,
    }));
    let before = tree.clone();
    assert_eq!(
        tree.edit_input(
            id,
            EditCommand::Replace {
                range: None,
                text: "e"
            }
        ),
        refused
    );
    assert_eq!(tree, before);
    tree.edit_input(id, EditCommand::Backspace)?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "abc");
    // At the limit, typing is refused by the ordinary rule.
    assert_eq!(
        tree.edit_input(
            id,
            EditCommand::Replace {
                range: None,
                text: "e"
            }
        ),
        refused
    );
    tree.edit_input(id, EditCommand::Backspace)?;
    tree.edit_input(
        id,
        EditCommand::Replace {
            range: None,
            text: "e",
        },
    )?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "abe");
    assert_eq!(tree.text_bytes(), 3);
    Ok(())
}

#[test]
fn default_value_over_the_limit_is_kept_and_the_limit_bounds_only_insertions() -> TestResult {
    use dekto_core::editing::{EditCommand, EditError, InputEditError};
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    // Old data longer than the limit is the app's text: shown unchanged.
    tree.apply(batch(vec![input_with(id, "a😀cd", |props| {
        props.max_length_utf16 = Some(2);
    })]))?;
    let edit = tree.edit_state(id).ok_or("missing state")?;
    assert_eq!((edit.text(), edit.revision()), ("a😀cd", 0));
    assert_eq!(tree.text_bytes(), 7);
    let before = tree.clone();
    assert_eq!(
        tree.edit_input(
            id,
            EditCommand::Replace {
                range: None,
                text: "e"
            }
        ),
        Err(InputEditError::Edit(EditError::MaxLengthExceeded {
            limit: 2
        }))
    );
    assert_eq!(tree, before);
    tree.edit_input(id, EditCommand::Backspace)?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "a😀c");
    // A later default_value is historical: one over the limit is validated and ignored.
    tree.apply(batch(vec![patch_op(
        id,
        PropsPatch {
            input: Some(Box::new(TextInputPatch {
                default_value: Patch::Set("vwxyz".into()),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    )]))?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "a😀c");
    // The limit relaxes no other rule: an oversized limit and a line break still fail.
    let other = NodeId::new(FIRST_NODE_ID + 1)?;
    let before = tree.clone();
    for (text, limit) in [("x", MAX_TEXT_BYTES + 1), ("a\nb", 10)] {
        assert!(matches!(
            tree.apply(batch(vec![input_with(other, text, |props| {
                props.max_length_utf16 = Some(limit);
            })])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::InputText { id }
            }) if id == other
        ));
        assert_eq!(tree, before);
    }
    Ok(())
}

#[test]
fn a_rejected_batch_restores_the_limit_it_lowered() -> TestResult {
    use dekto_core::editing::EditCommand;
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![input_with(id, "abc", |props| {
        props.max_length_utf16 = Some(5);
    })]))?;
    let before = tree.clone();
    let missing = NodeId::new(FIRST_NODE_ID + 9)?;
    assert!(matches!(
        tree.apply(batch(vec![
            limit_patch(id, Patch::Set(1)),
            Op::Destroy { id: missing },
        ])),
        Err(ApplyError::Op { op: 1, .. })
    ));
    assert_eq!(tree, before);
    // The restored limit of five admits typing again.
    tree.edit_input(
        id,
        EditCommand::Replace {
            range: None,
            text: "d",
        },
    )?;
    assert_eq!(tree.edit_state(id).ok_or("missing state")?.text(), "abcd");
    // An oversized limit is still an error.
    assert!(matches!(
        tree.apply(batch(vec![limit_patch(id, Patch::Set(MAX_TEXT_BYTES + 1))])),
        Err(ApplyError::Op {
            op: 0,
            reason: Reason::InputText { .. }
        })
    ));
    Ok(())
}

#[test]
fn multiline_config_patch_preserves_live_state_and_reports_only_declaration() -> TestResult {
    let mut tree = Tree::new();
    let id = NodeId::new(FIRST_NODE_ID)?;
    tree.apply(batch(vec![Op::Create {
        id,
        kind: Kind::TextInput(Box::new(TextInputProps {
            default_value: "a\nb".into(),
            multiline: Some(Multiline::new(InputEnter::Newline, 1, None)?),
            ..TextInputProps::default()
        })),
    }]))?;
    let before = tree.edit_state(id).ok_or("missing input")?.clone();
    let changes = tree.apply(batch(vec![Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(TextInputPatch {
                multiline: Patch::Set(Multiline::new(InputEnter::Submit, 2, Some(5))?),
                ..TextInputPatch::default()
            })),
            ..PropsPatch::default()
        },
    }]))?;
    assert_eq!(tree.edit_state(id), Some(&before));
    let change = changes
        .live
        .iter()
        .find(|change| change.id == id)
        .ok_or("missing change")?;
    assert!(change.input);
    assert_eq!(change.input_reply, None);
    Ok(())
}

#[test]
fn read_only_multiline_inputs_take_geometry_and_paragraph_moves() -> TestResult {
    use dekto_core::editing::{ByteOffset, EditCommand, InputEditError};
    let mut tree = Tree::new();
    let id = NodeId::new(FIRST_NODE_ID)?;
    tree.apply(batch(vec![input_with(id, "ab\n\ncd", |props| {
        props.editable = false;
        props.multiline = Multiline::new(InputEnter::Newline, 1, None).ok();
    })]))?;
    let revision = tree.revision();
    let head = |tree: &Tree| tree.edit_state(id).map(|state| state.selection().head.0);
    assert_eq!(head(&tree), Some(6));
    for (command, expected) in [
        (EditCommand::ParagraphStart { extend: false }, 4),
        (EditCommand::ParagraphStart { extend: false }, 3),
        (EditCommand::ParagraphEnd { extend: true }, 6),
        (
            EditCommand::MoveTo {
                offset: ByteOffset(1),
                extend: false,
            },
            1,
        ),
    ] {
        assert!(!command.edits_text());
        tree.edit_input(id, command)?;
        assert_eq!(head(&tree), Some(expected));
    }
    assert_eq!(tree.revision(), revision);
    assert_eq!(
        tree.edit_input(id, EditCommand::Paste { text: "x\ny" }),
        Err(InputEditError::ReadOnly { id })
    );
    // Moves are not damage: a snapshot of the state still reports only its creation.
    let mut snapshot = tree.edit_state(id).ok_or("missing input")?.clone();
    assert_eq!(snapshot.take_damage(), Some(0..6));
    assert_eq!(snapshot.take_damage(), None);
    Ok(())
}

#[test]
fn multiline_bounds_accept_the_named_limit_and_reject_one_past_it() {
    let limit = u64::from(MAX_MULTILINE_LINES);
    let at_limit = Multiline::new(InputEnter::Newline, limit, Some(limit)).unwrap();
    assert_eq!(at_limit.min_lines(), MAX_MULTILINE_LINES);
    assert_eq!(at_limit.max_lines(), Some(MAX_MULTILINE_LINES));
    assert!(Multiline::new(InputEnter::Submit, 1, Some(limit)).is_ok());
    assert!(Multiline::new(InputEnter::Submit, limit, None).is_ok());
    for (min_lines, max_lines) in [(limit + 1, None), (1, Some(limit + 1)), (0, None)] {
        assert_eq!(
            Multiline::new(InputEnter::Newline, min_lines, max_lines),
            Err(MultilineError::Bounds)
        );
    }
    assert_eq!(
        MultilineError::Bounds.to_string(),
        "multiline bounds must satisfy 1 <= min_lines <= max_lines <= 10000"
    );
}

#[test]
fn the_frame_is_declared_patched_and_reset_and_marks_the_input_changed() -> TestResult {
    let mut tree = Tree::new();
    let id = NodeId::new(FIRST_NODE_ID)?;
    tree.apply(batch(vec![input_with(id, "text", |props| {
        assert!(!props.frame, "off unless declared");
        props.frame = true;
    })]))?;
    let framed = |tree: &Tree| match tree.get(id).map(NodeRef::kind) {
        Some(NodeKind::Element(Kind::TextInput(input))) => input.frame,
        _ => panic!("an input"),
    };
    let patch = |frame| {
        batch(vec![Op::Patch {
            id,
            props: PropsPatch {
                input: Some(Box::new(TextInputPatch {
                    frame,
                    ..TextInputPatch::default()
                })),
                ..PropsPatch::default()
            },
        }])
    };
    assert!(framed(&tree));
    for (change, frame) in [
        (Patch::Set(false), false),
        (Patch::Set(true), true),
        (Patch::Reset, false),
    ] {
        let changes = tree.apply(patch(change))?;
        assert_eq!(framed(&tree), frame);
        // The style did not change: the renderer learns of the frame from `input` alone.
        let [node] = changes.live.as_slice() else {
            panic!("one changed node: {changes:?}");
        };
        assert!(node.id == id && node.input && !node.style, "{node:?}");
    }
    assert!(tree.apply(patch(Patch::Set(false)))?.live.is_empty());
    Ok(())
}
