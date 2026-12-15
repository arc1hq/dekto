//! `Debug` never shows an input's text (PWD-1), also through the values that hold it.
use crate::support::batch;
use dekto_core::editing::{ByteOffset, EditCommand, EditState, Utf16Offset};
use dekto_core::*;

const SECRET: &str = "hunter2";

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Checks both `Debug` forms, then returns the one-line form for exact comparisons.
#[track_caller]
fn redacted(value: &impl std::fmt::Debug) -> String {
    let line = format!("{value:?}");
    for shown in [&line, &format!("{value:#?}")] {
        assert!(!shown.contains(SECRET), "{shown}");
    }
    line
}

/// A tree holding one input with the initial `text`, and that input.
fn field(text: &str) -> Result<(Tree, NodeId), Box<dyn std::error::Error>> {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id,
        kind: Kind::TextInput(Box::new(TextInputProps {
            default_value: text.into(),
            ..TextInputProps::default()
        })),
    }]))?;
    Ok((tree, id))
}

fn state(tree: &Tree, id: NodeId) -> Result<&EditState, &'static str> {
    tree.edit_state(id).ok_or("missing edit state")
}

#[test]
fn edit_command_shows_byte_lengths() {
    let range = Some(Utf16Offset(0)..Utf16Offset(1));
    assert_eq!(
        redacted(&EditCommand::Paste { text: SECRET }),
        "Paste { text_bytes: 7 }"
    );
    assert_eq!(
        redacted(&EditCommand::Replace {
            range: range.clone(),
            text: SECRET
        }),
        "Replace { range: Some(Utf16Offset(0)..Utf16Offset(1)), text_bytes: 7 }"
    );
    assert_eq!(
        redacted(&EditCommand::ReplaceAndMark {
            range: None,
            text: SECRET,
            selected: range,
        }),
        "ReplaceAndMark { range: None, text_bytes: 7, selected: Some(Utf16Offset(0)..Utf16Offset(1)) }"
    );
}

#[test]
fn edit_commands_without_text_show_their_fields() {
    for (command, shown) in [
        (EditCommand::Cut, "Cut"),
        (EditCommand::BackspaceWord, "BackspaceWord"),
        (
            EditCommand::MoveWordLeft { extend: true },
            "MoveWordLeft { extend: true }",
        ),
        (
            EditCommand::MoveTo {
                offset: ByteOffset(3),
                extend: false,
            },
            "MoveTo { offset: ByteOffset(3), extend: false }",
        ),
        (
            EditCommand::Select {
                anchor: Utf16Offset(1),
                head: Utf16Offset(2),
            },
            "Select { anchor: Utf16Offset(1), head: Utf16Offset(2) }",
        ),
    ] {
        assert_eq!(format!("{command:?}"), shown);
    }
}

#[test]
fn live_text_shows_its_byte_length() -> TestResult {
    let (mut tree, id) = field("")?;
    tree.edit_input(id, EditCommand::Paste { text: SECRET })?;
    let shown = redacted(state(&tree, id)?);
    assert!(shown.contains("text_bytes: 7, utf16_len: 7"), "{shown}");
    redacted(&tree);
    Ok(())
}

#[test]
fn undo_history_shows_byte_lengths() -> TestResult {
    let (mut tree, id) = field("")?;
    tree.edit_input(id, EditCommand::Paste { text: SECRET })?;
    tree.edit_input(id, EditCommand::SelectAll)?;
    tree.edit_input(id, EditCommand::Cut)?;
    // Only the history holds the text now: the live text is empty.
    assert_eq!(state(&tree, id)?.text(), "");
    let shown = redacted(state(&tree, id)?);
    assert!(
        shown.contains("removed_bytes: 0, inserted_bytes: 7")
            && shown.contains("removed_bytes: 7, inserted_bytes: 0"),
        "{shown}"
    );
    Ok(())
}

#[test]
fn a_composition_baseline_shows_its_byte_length() -> TestResult {
    let (mut tree, id) = field(SECRET)?;
    tree.edit_input(id, EditCommand::SelectAll)?;
    tree.edit_input(
        id,
        EditCommand::ReplaceAndMark {
            range: None,
            text: "x",
            selected: None,
        },
    )?;
    // Only the baseline holds the text now: the mark replaced the live text.
    assert_eq!(state(&tree, id)?.text(), "x");
    let shown = redacted(state(&tree, id)?);
    assert!(
        shown.contains("baseline: Some(Baseline { text_bytes: 7"),
        "{shown}"
    );
    Ok(())
}

#[test]
fn change_text_shows_its_byte_length() -> TestResult {
    let (tree, id) = field(SECRET)?;
    let kind = EventKind::ChangeText(TextChange::from_edit_state(state(&tree, id)?));
    let shown = redacted(&kind);
    assert!(
        shown.starts_with("ChangeText(TextChange { text_bytes: 7, revision: 0,"),
        "{shown}"
    );
    Ok(())
}

#[test]
fn declared_texts_show_byte_lengths() -> TestResult {
    for (input, expected) in [
        (
            TextInputProps {
                value: Some(SECRET.into()),
                ..TextInputProps::default()
            },
            "value_bytes: Some(7)",
        ),
        (
            TextInputProps {
                default_value: SECRET.into(),
                ..TextInputProps::default()
            },
            "default_value_bytes: 7",
        ),
        (
            TextInputProps {
                placeholder: SECRET.into(),
                ..TextInputProps::default()
            },
            "placeholder_bytes: 7",
        ),
    ] {
        let shown = redacted(&batch(vec![Op::Create {
            id: NodeId::new(FIRST_NODE_ID)?,
            kind: Kind::TextInput(Box::new(input)),
        }]));
        assert!(shown.contains(expected), "{shown}");
    }
    Ok(())
}

#[test]
fn patched_texts_show_byte_lengths() -> TestResult {
    for (input, expected) in [
        (
            TextInputPatch {
                value: Patch::Set(SECRET.into()),
                ..TextInputPatch::default()
            },
            "value_bytes: Set(7)",
        ),
        (
            TextInputPatch {
                default_value: Patch::Set(SECRET.into()),
                placeholder: Patch::Reset,
                ..TextInputPatch::default()
            },
            "default_value_bytes: Set(7), placeholder_bytes: Reset",
        ),
        (
            TextInputPatch {
                placeholder: Patch::Set(SECRET.into()),
                ..TextInputPatch::default()
            },
            "placeholder_bytes: Set(7)",
        ),
    ] {
        let shown = redacted(&batch(vec![Op::Patch {
            id: NodeId::new(FIRST_NODE_ID)?,
            props: PropsPatch {
                input: Some(Box::new(input)),
                ..PropsPatch::default()
            },
        }]));
        assert!(shown.contains(expected), "{shown}");
    }
    Ok(())
}

#[test]
fn a_controlled_request_shows_its_byte_length() -> TestResult {
    let id = NodeId::new(FIRST_NODE_ID)?;
    let shown = redacted(&batch(vec![Op::SetInputState(InputStateRequest::new(
        id,
        3,
        Some(SECRET.into()),
        Some(TextSelection {
            anchor: Utf16Offset(1),
            head: Utf16Offset(2),
        }),
    )?)]));
    assert!(
        shown.contains("expected_revision: 3, text_bytes: Some(7), selection: Some("),
        "{shown}"
    );
    Ok(())
}
