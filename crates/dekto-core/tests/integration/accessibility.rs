//! Accessibility declarations: validated text, canonical storage, text budgets,
//! rollback and change reporting.

use crate::support::{batch, id};
use dekto_core::*;

/// Accessibility text that must validate; the accessibility value and tooltip modules
/// share these builders.
pub(crate) fn text(value: &str) -> Option<AccessibilityText> {
    AccessibilityText::new(value.to_owned()).unwrap()
}

fn labelled(label: &str, hint: &str) -> Accessibility {
    Accessibility {
        label: text(label),
        hint: text(hint),
        ..Accessibility::default()
    }
}

/// Creates view `node` with an optional accessibility declaration.
pub(crate) fn view(node: u64, declaration: Option<Accessibility>) -> Op {
    Op::Create {
        id: id(node),
        kind: Kind::View(Props {
            accessibility: declaration.map(Box::new),
            ..Props::default()
        }),
    }
}

/// Patches `node`'s accessibility declaration to `declaration`.
pub(crate) fn set(node: u64, declaration: Accessibility) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Set(declaration))),
            ..PropsPatch::default()
        },
    }
}

/// Resets `node`'s accessibility declaration.
pub(crate) fn reset(node: u64) -> Op {
    Op::Patch {
        id: id(node),
        props: PropsPatch {
            accessibility: Some(Box::new(Patch::Reset)),
            ..PropsPatch::default()
        },
    }
}

fn declaration(tree: &Tree, node: u64) -> Option<Accessibility> {
    let NodeKind::Element(kind) = tree.get(id(node)).unwrap().kind() else {
        panic!("root has no props")
    };
    let props = match kind {
        Kind::View(props) | Kind::Text(props) => props,
        Kind::TextInput(input) => &input.props,
        Kind::Image(image) => &image.props,
        Kind::Stepper(stepper) => &stepper.props,
        Kind::Slider(slider) => &slider.props,
        Kind::ActivityIndicator(indicator) => &indicator.props,
        Kind::Raw(_) => panic!("raw has no props"),
    };
    props.accessibility.as_deref().cloned()
}

#[test]
fn text_bounds_count_utf8_bytes_and_empty_is_absent() {
    let limit = MAX_ACCESSIBILITY_TEXT_BYTES;
    assert_eq!(limit, 4096);
    for (accepted, rejected) in [
        ("a".repeat(limit), "a".repeat(limit + 1)),
        ("é".repeat(limit / 2), format!("{}a", "é".repeat(limit / 2))),
        (
            "😀".repeat(limit / 4),
            format!("{}a", "😀".repeat(limit / 4)),
        ),
    ] {
        assert_eq!(accepted.len(), limit);
        assert_eq!(
            AccessibilityText::new(accepted.clone())
                .unwrap()
                .unwrap()
                .as_str(),
            accepted
        );
        assert_eq!(
            AccessibilityText::new(rejected),
            Err(ValueError::AccessibilityTextLength { bytes: limit + 1 })
        );
    }
    assert_eq!(AccessibilityText::new(String::new()), Ok(None));
    assert!(Accessibility::default().is_empty());
    assert!(!labelled("a", "").is_empty());
}

#[test]
fn rust_built_empty_declarations_are_stored_as_none() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![
        view(65536, Some(Accessibility::default())),
        view(65537, None),
        set(65537, Accessibility::default()),
    ]))
    .unwrap();
    assert_eq!(declaration(&tree, 65536), None);
    assert_eq!(declaration(&tree, 65537), None);
    assert_eq!(tree.text_bytes(), 0);
}

#[test]
fn labels_and_hints_are_retained_text_until_replaced_reset_or_destroyed() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![
        view(65536, Some(labelled("Save", "Saves"))),
        Op::Append {
            parent: id(0),
            child: id(65536),
        },
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), 9);
    tree.apply(batch(vec![set(65536, labelled("Saved", ""))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 5);
    tree.apply(batch(vec![reset(65536)])).unwrap();
    assert_eq!(tree.text_bytes(), 0);
    tree.apply(batch(vec![set(65536, labelled("again", "x"))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), 6);
    tree.apply(batch(vec![
        Op::Remove {
            parent: id(0),
            child: id(65536),
        },
        Op::Destroy { id: id(65536) },
    ]))
    .unwrap();
    assert_eq!(tree.text_bytes(), 0);
}

#[test]
fn a_failed_batch_restores_the_old_declaration_and_budget() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.apply(batch(vec![view(65536, Some(labelled("old", "")))]))
        .unwrap();
    let before = tree.clone();
    let error = tree.apply(batch(vec![
        set(65536, labelled(&"n".repeat(4096), "h")),
        view(65537, Some(labelled("created", ""))),
        // Patching a root fails after both earlier ops changed text accounting.
        reset(0),
    ]));
    assert_eq!(
        error,
        Err(ApplyError::Op {
            op: 2,
            reason: Reason::Kind { id: id(0) }
        })
    );
    assert_eq!(tree, before);
    assert_eq!(tree.text_bytes(), 3);
    assert_eq!(declaration(&tree, 65536), Some(labelled("old", "")));
}

#[test]
fn retained_total_includes_declarations_and_rolls_back() {
    let mut tree = Tree::new();
    // Fill the retained budget to within three bytes using raw strings.
    let mut ops = Vec::new();
    let mut left = MAX_TOTAL_TEXT_BYTES - 3;
    let mut next = 65536;
    while left > 0 {
        let size = left.min(MAX_TEXT_BYTES);
        left -= size;
        ops.push(Op::Create {
            id: id(next),
            kind: Kind::Raw("r".repeat(size)),
        });
        next += 1;
    }
    tree.apply(batch(ops)).unwrap();
    tree.apply(batch(vec![view(next, Some(labelled("abc", "")))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES);
    let before = tree.clone();
    for op in [
        set(next, labelled("abcd", "")),
        view(next + 1, Some(labelled("", "x"))),
    ] {
        assert_eq!(
            tree.apply(batch(vec![op])),
            Err(ApplyError::Op {
                op: 0,
                reason: Reason::Limit {
                    resource: Resource::TotalTextBytes,
                    limit: MAX_TOTAL_TEXT_BYTES,
                    value: MAX_TOTAL_TEXT_BYTES + 1,
                }
            })
        );
        assert_eq!(tree, before);
    }
    // Shrinking within a full budget is accepted.
    tree.apply(batch(vec![set(next, labelled("ab", ""))]))
        .unwrap();
    assert_eq!(tree.text_bytes(), MAX_TOTAL_TEXT_BYTES - 1);
}

#[test]
fn batch_text_budget_counts_every_declaration_in_creates_and_replacements() {
    for excess in [0, 1] {
        let mut tree = Tree::new();
        // Raw strings carry all but eight bytes of the batch budget.
        let mut ops: Vec<Op> = (0..16)
            .map(|index| Op::Create {
                id: id(65536 + index),
                kind: Kind::Raw("r".repeat(if index == 15 {
                    MAX_TEXT_BYTES - 8
                } else {
                    MAX_TEXT_BYTES
                })),
            })
            .collect();
        ops.push(view(65552, Some(labelled("1234", ""))));
        // An unchanged replacement still counts toward the batch budget.
        ops.push(set(65552, labelled("1234", &"h".repeat(excess))));
        let result = tree.apply(batch(ops));
        if excess == 0 {
            assert!(result.is_ok(), "{result:?}");
        } else {
            assert_eq!(
                result,
                Err(ApplyError::Batch {
                    reason: Reason::Limit {
                        resource: Resource::BatchTextBytes,
                        limit: MAX_BATCH_TEXT_BYTES,
                        value: MAX_BATCH_TEXT_BYTES + 1,
                    }
                })
            );
            assert_eq!(tree, Tree::new());
        }
    }
}

#[test]
fn only_a_real_change_sets_the_accessibility_flag_on_every_kind() {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    let image = Kind::Image(Box::new(ImageProps {
        props: Props::default(),
        source: ImageRequest {
            request: ImageRequestId::new(1).unwrap(),
            value: ImageSource::Bundle("a.png".into()),
        }
        .into(),
        resize_mode: ResizeMode::Contain,
        load_start: false,
        load: false,
        error: false,
    }));
    tree.apply(batch(vec![
        view(65536, None),
        Op::Create {
            id: id(65537),
            kind: Kind::Text(Props::default()),
        },
        Op::Create {
            id: id(65538),
            kind: Kind::TextInput(Box::default()),
        },
        Op::Create {
            id: id(65539),
            kind: image,
        },
        Op::Create {
            id: id(65540),
            kind: Kind::Text(Props::default()),
        },
        Op::Append {
            parent: id(65537),
            child: id(65540),
        },
    ]))
    .unwrap();
    for node in 65536..=65540 {
        let declared = Accessibility {
            role: Some(AccessibilityRole::Button),
            state: AccessibilityState {
                checked: Some(Checked::Mixed),
                ..AccessibilityState::default()
            },
            ..labelled("x", "")
        };
        let changes = tree
            .apply(batch(vec![set(node, declared.clone())]))
            .unwrap();
        let [change] = changes.live.as_slice() else {
            panic!("{node}: {changes:?}")
        };
        assert!(change.accessibility, "{node}");
        // Nothing but the declaration is reported, so renderers need no other work.
        assert!(
            !(change.style
                || change.hover_style
                || change.focus_style
                || change.pressed_style
                || change.press
                || change.focusable
                || change.hidden
                || change.scroll
                || change.list
                || change.input
                || change.image
                || change.text
                || change.parent
                || change.children
                || change.created),
            "{node}: {change:?}"
        );
        assert_eq!(declaration(&tree, node), Some(declared.clone()));
        // An identical replacement, a keep and a reset-then-restore report nothing.
        for ops in [
            vec![set(node, declared.clone())],
            vec![Op::Patch {
                id: id(node),
                props: PropsPatch {
                    accessibility: Some(Box::new(Patch::Keep)),
                    ..PropsPatch::default()
                },
            }],
            vec![reset(node), set(node, declared.clone())],
        ] {
            let changes = tree.apply(batch(ops)).unwrap();
            assert!(changes.live.is_empty(), "{node}: {changes:?}");
        }
        let changes = tree.apply(batch(vec![reset(node)])).unwrap();
        assert!(changes.live.first().unwrap().accessibility);
        // Setting an empty declaration over none is no change.
        let changes = tree
            .apply(batch(vec![set(node, Accessibility::default())]))
            .unwrap();
        assert!(changes.live.is_empty(), "{node}: {changes:?}");
    }
}
