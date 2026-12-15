//! Secure inputs in core (PWD-1): the `secure` declaration, the modes it excludes, and
//! word commands that act on one grapheme.
use crate::support::batch;
use dekto_core::editing::{EditCommand, EditState, InputEditError};
use dekto_core::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Words, a combining cluster, an emoji cluster and punctuation.
const TEXT: &str = "ab cde\u{301} 👨‍👩‍👧 f-g.h";

fn id(offset: u64) -> NodeId {
    NodeId::new(FIRST_NODE_ID + offset).unwrap()
}

fn create(id: NodeId, input: TextInputProps) -> Op {
    Op::Create {
        id,
        kind: Kind::TextInput(Box::new(input)),
    }
}

fn patch(id: NodeId, input: TextInputPatch) -> Op {
    Op::Patch {
        id,
        props: PropsPatch {
            input: Some(Box::new(input)),
            ..PropsPatch::default()
        },
    }
}

fn set_secure(id: NodeId, secure: Patch<bool>) -> Op {
    patch(
        id,
        TextInputPatch {
            secure,
            ..TextInputPatch::default()
        },
    )
}

fn field(text: &str, secure: bool) -> Tree {
    let mut tree = Tree::new();
    tree.apply(batch(vec![create(
        id(0),
        TextInputProps {
            default_value: text.into(),
            secure,
            ..TextInputProps::default()
        },
    )]))
    .unwrap();
    tree
}

fn state(tree: &Tree) -> &EditState {
    tree.edit_state(id(0)).unwrap()
}

fn is_secure(tree: &Tree) -> bool {
    let Some(NodeKind::Element(Kind::TextInput(input))) = tree.get(id(0)).map(NodeRef::kind) else {
        panic!("an input");
    };
    input.secure
}

/// Applies `ops` after an op that changes `id(0)`, and expects `input_mode` at `target`
/// with that first op rolled back.
#[track_caller]
fn refused(tree: &mut Tree, op: Op, target: NodeId) {
    let before = tree.clone();
    let hint = patch(
        id(0),
        TextInputPatch {
            placeholder: Patch::Set("rolled back".into()),
            ..TextInputPatch::default()
        },
    );
    assert_eq!(
        tree.apply(batch(vec![hint, op])),
        Err(ApplyError::Op {
            op: 1,
            reason: Reason::InputMode { id: target }
        })
    );
    assert_eq!(*tree, before);
}

#[test]
fn secure_is_created_patched_and_reset_without_touching_the_live_text() -> TestResult {
    let mut tree = field(TEXT, true);
    assert!(is_secure(&tree));
    tree.edit_input(id(0), EditCommand::Paste { text: "z" })?;
    tree.edit_input(id(0), EditCommand::MoveLeft { extend: true })?;
    let live = state(&tree).clone();
    for (change, secure) in [
        (Patch::Set(false), false),
        (Patch::Set(true), true),
        (Patch::Reset, false),
    ] {
        let changes = tree.apply(batch(vec![set_secure(id(0), change)]))?;
        assert_eq!(is_secure(&tree), secure);
        let [node] = changes.live.as_slice() else {
            panic!("one changed node: {changes:?}");
        };
        assert!(node.id == id(0) && node.input);
        // Text, selection, composition, history and edit revision.
        assert_eq!(*state(&tree), live);
    }
    let changes = tree.apply(batch(vec![set_secure(id(0), Patch::Set(false))]))?;
    assert!(changes.live.is_empty(), "{changes:?}");
    Ok(())
}

#[test]
fn secure_rolls_back_with_its_batch() {
    let mut tree = field(TEXT, false);
    let before = tree.clone();
    tree.apply(batch(vec![
        set_secure(id(0), Patch::Set(true)),
        Op::Destroy { id: id(9) },
    ]))
    .unwrap_err();
    assert_eq!(tree, before);
    assert!(!is_secure(&tree));
}

#[test]
fn a_create_refuses_secure_beside_multiline_or_a_combobox() {
    for input in [
        TextInputProps {
            multiline: Some(Multiline::new(InputEnter::Newline, 1, None).unwrap()),
            ..TextInputProps::default()
        },
        TextInputProps {
            combobox: Some(Box::default()),
            ..TextInputProps::default()
        },
    ] {
        let mut tree = field(TEXT, false);
        let secure = TextInputProps {
            secure: true,
            ..input.clone()
        };
        refused(&mut tree, create(id(1), secure), id(1));
        tree.apply(batch(vec![create(id(1), input)])).unwrap();
        refused(&mut tree, set_secure(id(1), Patch::Set(true)), id(1));
        tree.apply(batch(vec![set_secure(id(1), Patch::Set(false))]))
            .unwrap();
    }
}

#[test]
fn a_secure_input_refuses_a_combobox_until_it_stops_being_secure() {
    let mut tree = field(TEXT, true);
    let combobox = |secure| {
        patch(
            id(0),
            TextInputPatch {
                combobox: Patch::Set(Box::default()),
                secure,
                ..TextInputPatch::default()
            },
        )
    };
    refused(&mut tree, combobox(Patch::Keep), id(0));
    refused(&mut tree, combobox(Patch::Set(true)), id(0));
    // Only the declaration a patch leaves behind counts.
    tree.apply(batch(vec![combobox(Patch::Reset)])).unwrap();
    assert!(!is_secure(&tree));
}

/// Runs the word command on a secure input and its one-grapheme form on a plain one,
/// from `selection`, until neither changes anything, and compares the whole edit state.
fn acts_as(word: &EditCommand<'_>, grapheme: &EditCommand<'_>, selection: [usize; 2]) {
    use dekto_core::editing::{ByteOffset, EditEffect, Selection};
    let selection = Selection {
        anchor: ByteOffset(selection[0]),
        head: ByteOffset(selection[1]),
    };
    let (mut secure, mut plain) = (field(TEXT, true), field(TEXT, false));
    for tree in [&mut secure, &mut plain] {
        tree.set_selection(id(0), selection).unwrap();
    }
    loop {
        let effect = secure.edit_input(id(0), word.clone()).unwrap();
        assert_eq!(effect, plain.edit_input(id(0), grapheme.clone()).unwrap());
        assert_eq!(state(&secure), state(&plain), "{word:?}");
        if effect == EditEffect::Unchanged {
            break;
        }
    }
    // Undo grouping follows the one-grapheme command as well.
    for tree in [&mut secure, &mut plain] {
        tree.edit_input(id(0), EditCommand::Undo).unwrap();
    }
    assert_eq!(state(&secure), state(&plain), "undo {word:?}");
}

#[test]
fn word_commands_act_on_one_grapheme_in_a_secure_input() {
    let end = TEXT.len();
    for selection in [[0, 0], [end, end], [3, 3], [1, 5], [5, 1]] {
        for extend in [false, true] {
            acts_as(
                &EditCommand::MoveWordLeft { extend },
                &EditCommand::MoveLeft { extend },
                selection,
            );
            acts_as(
                &EditCommand::MoveWordRight { extend },
                &EditCommand::MoveRight { extend },
                selection,
            );
        }
        acts_as(
            &EditCommand::BackspaceWord,
            &EditCommand::Backspace,
            selection,
        );
        acts_as(&EditCommand::DeleteWord, &EditCommand::Delete, selection);
    }
}

#[test]
fn showing_the_text_restores_word_commands() -> TestResult {
    let mut tree = field("ab cd", true);
    tree.edit_input(id(0), EditCommand::BackspaceWord)?;
    assert_eq!(state(&tree).text(), "ab c");
    tree.apply(batch(vec![set_secure(id(0), Patch::Set(false))]))?;
    tree.edit_input(id(0), EditCommand::BackspaceWord)?;
    assert_eq!(state(&tree).text(), "ab ");
    Ok(())
}

#[test]
fn a_read_only_secure_input_refuses_word_deletes() -> TestResult {
    let mut tree = field("ab cd", true);
    tree.apply(batch(vec![patch(
        id(0),
        TextInputPatch {
            editable: Patch::Set(false),
            ..TextInputPatch::default()
        },
    )]))?;
    for command in [EditCommand::BackspaceWord, EditCommand::DeleteWord] {
        assert_eq!(
            tree.edit_input(id(0), command),
            Err(InputEditError::ReadOnly { id: id(0) })
        );
    }
    tree.edit_input(id(0), EditCommand::MoveWordLeft { extend: false })?;
    assert_eq!(state(&tree).selection().head.0, 4);
    Ok(())
}
