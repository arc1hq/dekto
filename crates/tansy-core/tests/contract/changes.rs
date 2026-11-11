use super::*;

#[derive(Debug, PartialEq)]
struct MirrorNode {
    kind: NodeKind,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
}

impl MirrorNode {
    fn read(node: NodeRef<'_>) -> Self {
        Self {
            kind: node.kind().clone(),
            parent: node.parent().map(NodeRef::id),
            children: node.children().map(NodeRef::id).collect(),
        }
    }
}

pub(super) struct Mirror(BTreeMap<NodeId, MirrorNode>);

impl Mirror {
    pub(super) fn new(tree: &Tree) -> Self {
        // Root registration is native state, outside the batch reporting API.
        Self(
            tree.roots()
                .map(|node| (node.id(), MirrorNode::read(node)))
                .collect(),
        )
    }

    pub(super) fn update(&mut self, tree: &Tree, report: &ChangeSet) {
        let mut seen = BTreeSet::new();
        for change in &report.live {
            assert!(seen.insert(change.id), "duplicate live identity");
            let node = tree.get(change.id).unwrap();
            if change.created {
                assert!(self.0.insert(change.id, MirrorNode::read(node)).is_none());
                continue;
            }
            let target = self.0.get_mut(&change.id).unwrap();
            if change.input || change.image || change.indicator {
                target.kind = node.kind().clone();
            }
            if change.style
                || change.focusable
                || change.focus_style
                || change.hover_style
                || change.pressed_style
                || change.press
                || change.hidden
                || change.scroll
                || change.list
                || change.accessibility
            {
                let old = match &mut target.kind {
                    NodeKind::Element(Kind::View(props) | Kind::Text(props)) => props,
                    NodeKind::Element(Kind::TextInput(input)) => &mut input.props,
                    NodeKind::Element(Kind::Image(image)) => &mut image.props,
                    NodeKind::Element(Kind::ActivityIndicator(indicator)) => &mut indicator.props,
                    _ => unreachable!(),
                };
                let new = match node.kind() {
                    NodeKind::Element(Kind::View(props) | Kind::Text(props)) => props,
                    NodeKind::Element(Kind::TextInput(input)) => &input.props,
                    NodeKind::Element(Kind::Image(image)) => &image.props,
                    NodeKind::Element(Kind::ActivityIndicator(indicator)) => &indicator.props,
                    _ => unreachable!(),
                };
                if change.style {
                    old.style.clone_from(&new.style);
                }
                if change.focusable {
                    old.focusable = new.focusable;
                }
                if change.focus_style {
                    old.focus_style.clone_from(&new.focus_style);
                }
                if change.hover_style {
                    old.hover_style.clone_from(&new.hover_style);
                }
                if change.pressed_style {
                    old.pressed_style.clone_from(&new.pressed_style);
                }
                if change.press {
                    old.press = new.press;
                }
                if change.hidden {
                    old.hidden = new.hidden;
                }
                if change.list {
                    old.list.clone_from(&new.list);
                }
                if change.scroll {
                    old.scroll = new.scroll;
                }
                if change.accessibility {
                    old.accessibility.clone_from(&new.accessibility);
                }
            }
            if change.text {
                target.kind = node.kind().clone();
            }
            if change.parent {
                target.parent = node.parent().map(NodeRef::id);
            }
            if change.children {
                target.children = node.children().map(NodeRef::id).collect();
            }
        }
        for destroyed in &report.destroyed {
            assert!(
                seen.insert(*destroyed),
                "duplicate or live destroyed identity"
            );
            assert!(tree.get(*destroyed).is_none());
            assert!(self.0.remove(destroyed).is_some());
        }
    }

    pub(super) fn assert_matches(&self, tree: &Tree) {
        // Only the oracle walks storage; mirror updates above use report-selected IDs.
        let actual: BTreeMap<_, _> = tree
            .nodes()
            .map(|node| (node.id(), MirrorNode::read(node)))
            .collect();
        assert_eq!(self.0, actual);
    }
}

fn apply(tree: &mut Tree, mirror: &mut Mirror, ops: Vec<Op>) -> ChangeSet {
    let report = tree.apply(batch(ops)).unwrap();
    mirror.update(tree, &report);
    mirror.assert_matches(tree);
    report
}

#[test]
fn reports_final_fields_and_omits_reverted_and_equal_content() {
    let mut tree = Tree::new();
    let mut mirror = Mirror::new(&tree);
    let view = id(FIRST_NODE_ID);
    let raw = id(FIRST_NODE_ID + 1);
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Create {
                id: view,
                kind: Kind::Text(Props::default()),
            },
            Op::Create {
                id: raw,
                kind: Kind::Raw("old".into()),
            },
            Op::Append {
                parent: view,
                child: raw,
            },
        ],
    );
    assert_eq!(report.live.len(), 2);
    assert!(report.live.iter().all(|change| change.created));
    let style = Style {
        opacity: Some(Opacity::new(0.5).unwrap()),
        ..Style::default()
    };
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Patch {
                id: view,
                props: PropsPatch {
                    style: Patch::Set(style),
                    press: Patch::Set(true),
                    hidden: Patch::Set(true),
                    ..PropsPatch::default()
                },
            },
            Op::Text {
                id: raw,
                text: "middle".into(),
            },
            Op::Text {
                id: raw,
                text: "final".into(),
            },
        ],
    );
    let props = report.live.iter().find(|change| change.id == view).unwrap();
    assert!(props.style && props.press && props.hidden);
    assert!(!props.text && !props.parent && !props.children && !props.created);
    assert!(
        report
            .live
            .iter()
            .find(|change| change.id == raw)
            .unwrap()
            .text
    );
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Patch {
                id: view,
                props: PropsPatch::default(),
            },
            Op::Patch {
                id: view,
                props: PropsPatch {
                    press: Patch::Reset,
                    ..PropsPatch::default()
                },
            },
            Op::Patch {
                id: view,
                props: PropsPatch {
                    press: Patch::Set(true),
                    ..PropsPatch::default()
                },
            },
            Op::Text {
                id: raw,
                text: "temporary".into(),
            },
            Op::Text {
                id: raw,
                text: "final".into(),
            },
        ],
    );
    assert_eq!(report, ChangeSet::default());
    assert_eq!(apply(&mut tree, &mut mirror, vec![]), ChangeSet::default());
}

fn mounted_pair() -> (Tree, Mirror) {
    let mut tree = Tree::new();
    tree.add_root(id(0)).unwrap();
    tree.add_root(id(1)).unwrap();
    let mut mirror = Mirror::new(&tree);
    let parent = id(FIRST_NODE_ID);
    let child = id(FIRST_NODE_ID + 1);
    apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Create {
                id: parent,
                kind: Kind::View(Props::default()),
            },
            Op::Create {
                id: child,
                kind: Kind::Text(Props::default()),
            },
            Op::Append { parent, child },
            Op::Append {
                parent: id(0),
                child: parent,
            },
        ],
    );
    (tree, mirror)
}

#[test]
fn moves_destroys_transients_and_reused_slots_are_final_and_atomic() {
    let (mut tree, mut mirror) = mounted_pair();
    let parent = id(FIRST_NODE_ID);
    let child = id(FIRST_NODE_ID + 1);
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Remove { parent, child },
            Op::Append {
                parent: id(1),
                child,
            },
            Op::Remove {
                parent: id(1),
                child,
            },
            Op::Insert {
                parent: id(0),
                child,
                before: parent,
            },
        ],
    );
    assert_eq!(
        report.live.iter().filter(|change| change.children).count(),
        3
    );
    assert!(
        report
            .live
            .iter()
            .find(|change| change.id == child)
            .unwrap()
            .parent
    );
    apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Remove {
                parent: id(0),
                child,
            },
            Op::Append { parent, child },
        ],
    );
    let transient = id(FIRST_NODE_ID + 2);
    let replacement = id(FIRST_NODE_ID + 3);
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Remove {
                parent: id(0),
                child: parent,
            },
            Op::Destroy { id: parent },
            Op::Create {
                id: transient,
                kind: Kind::Raw("gone".into()),
            },
            Op::Text {
                id: transient,
                text: "also gone".into(),
            },
            Op::Destroy { id: transient },
            Op::Create {
                id: replacement,
                kind: Kind::Raw("retained".into()),
            },
        ],
    );
    assert_eq!(
        report.destroyed.into_iter().collect::<BTreeSet<_>>(),
        BTreeSet::from([parent, child])
    );
    assert!(!report.live.iter().any(|change| change.id == transient));
    let before = tree.clone();
    assert!(
        tree.apply(batch(vec![
            Op::Destroy { id: replacement },
            Op::Create {
                id: id(FIRST_NODE_ID + 4),
                kind: Kind::View(Props::default())
            },
            Op::Destroy { id: id(MAX_ID) }
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    mirror.assert_matches(&tree);
}

#[test]
fn reports_are_owned_and_send() {
    fn send<T: Send>() {}
    send::<ChangeSet>();
    let report = {
        let mut tree = Tree::new();
        tree.apply(batch(vec![Op::Create {
            id: id(FIRST_NODE_ID),
            kind: Kind::Raw("owned".into()),
        }]))
        .unwrap()
    };
    assert_eq!(report.live.len(), 1);
}

#[test]
fn prop_flags_are_independent() {
    let (mut tree, mut mirror) = mounted_pair();
    let target = id(FIRST_NODE_ID);
    let style = Style {
        opacity: Some(Opacity::new(0.5).unwrap()),
        ..Style::default()
    };
    // Flags: style, press, hidden, scroll; overlays are covered separately.
    for (props, expected) in [
        (
            PropsPatch {
                press: Patch::Set(true),
                ..PropsPatch::default()
            },
            [false, true, false, false],
        ),
        (
            PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
            [false, false, true, false],
        ),
        (
            PropsPatch {
                style: Patch::Set(style.clone()),
                ..PropsPatch::default()
            },
            [true, false, false, false],
        ),
        (
            PropsPatch {
                style: Patch::Reset,
                ..PropsPatch::default()
            },
            [true, false, false, false],
        ),
        (
            PropsPatch {
                scroll: Patch::Set(Scroll::Both),
                ..PropsPatch::default()
            },
            [false, false, false, true],
        ),
        (
            PropsPatch {
                scroll: Patch::Reset,
                ..PropsPatch::default()
            },
            [false, false, false, true],
        ),
    ] {
        let report = apply(
            &mut tree,
            &mut mirror,
            vec![Op::Patch { id: target, props }],
        );
        assert_eq!(report.live.len(), 1);
        let change = report.live.first().unwrap();
        assert_eq!(
            [change.style, change.press, change.hidden, change.scroll],
            expected
        );
        assert!(!change.hover_style && !change.pressed_style);
    }
    // Setting the current value back is no change at all.
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![Op::Patch {
            id: target,
            props: PropsPatch {
                scroll: Patch::Set(Scroll::Vertical),
                ..PropsPatch::default()
            },
        }],
    );
    assert!(report.live.first().is_some_and(|change| change.scroll));
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Patch {
                id: target,
                props: PropsPatch {
                    scroll: Patch::Set(Scroll::Horizontal),
                    ..PropsPatch::default()
                },
            },
            Op::Patch {
                id: target,
                props: PropsPatch {
                    scroll: Patch::Set(Scroll::Vertical),
                    ..PropsPatch::default()
                },
            },
        ],
    );
    assert_eq!(report, ChangeSet::default());
}

#[test]
fn overlay_flags_are_independent_and_an_empty_overlay_is_none() {
    let (mut tree, mut mirror) = mounted_pair();
    let target = id(FIRST_NODE_ID);
    let overlay = Overlay::new(Style {
        opacity: Some(Opacity::new(0.5).unwrap()),
        ..Style::default()
    });
    // Flags: style, hover_style, pressed_style.
    for (props, expected) in [
        (
            PropsPatch {
                hover_style: Patch::Set(overlay.clone()),
                ..PropsPatch::default()
            },
            [false, true, false],
        ),
        (
            PropsPatch {
                pressed_style: Patch::Set(overlay.clone()),
                ..PropsPatch::default()
            },
            [false, false, true],
        ),
        (
            PropsPatch {
                hover_style: Patch::Reset,
                pressed_style: Patch::Reset,
                ..PropsPatch::default()
            },
            [false, true, true],
        ),
    ] {
        let report = apply(
            &mut tree,
            &mut mirror,
            vec![Op::Patch { id: target, props }],
        );
        let change = report.live.first().unwrap();
        assert_eq!(report.live.len(), 1);
        assert_eq!(
            [change.style, change.hover_style, change.pressed_style],
            expected
        );
        assert!(!change.press && !change.hidden && !change.scroll);
    }
    // An empty overlay is the reset overlay: setting one over none changes nothing.
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![Op::Patch {
            id: target,
            props: PropsPatch {
                hover_style: Patch::Set(Overlay::new(Style::default())),
                pressed_style: Patch::Set(Overlay::default()),
                ..PropsPatch::default()
            },
        }],
    );
    assert_eq!(report, ChangeSet::default());
}

#[test]
fn transient_parent_destroy_reports_existing_descendants() {
    let mut tree = Tree::new();
    let mut mirror = Mirror::new(&tree);
    let child = id(FIRST_NODE_ID);
    let parent = id(FIRST_NODE_ID + 1);
    apply(
        &mut tree,
        &mut mirror,
        vec![Op::Create {
            id: child,
            kind: Kind::Raw("old".into()),
        }],
    );
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            Op::Create {
                id: parent,
                kind: Kind::Text(Props::default()),
            },
            Op::Append { parent, child },
            Op::Destroy { id: parent },
        ],
    );
    assert!(report.live.is_empty());
    assert_eq!(report.destroyed, vec![child]);
}

#[test]
fn text_only_commits_and_reused_marks_survive_empty_failed_and_root_commits() {
    let mut tree = Tree::new();
    let mut mirror = Mirror::new(&tree);
    let raw = id(FIRST_NODE_ID);
    apply(
        &mut tree,
        &mut mirror,
        vec![Op::Create {
            id: raw,
            kind: Kind::Raw("old".into()),
        }],
    );
    assert_eq!(
        apply(
            &mut tree,
            &mut mirror,
            vec![Op::Text {
                id: raw,
                text: "old".into()
            }]
        ),
        ChangeSet::default()
    );
    for text in ["first", "second", "third"] {
        let report = apply(
            &mut tree,
            &mut mirror,
            vec![Op::Text {
                id: raw,
                text: text.into(),
            }],
        );
        assert_eq!(report.live.len(), 1);
        assert!(report.live[0].text);
        apply(&mut tree, &mut mirror, vec![]);
        let before = tree.clone();
        assert!(
            tree.apply(batch(vec![
                Op::Text {
                    id: raw,
                    text: "rollback".into()
                },
                Op::Destroy { id: id(MAX_ID) }
            ]))
            .is_err()
        );
        assert_eq!(tree, before);
    }
    let (mut tree, mut mirror) = mounted_pair();
    let parent = id(FIRST_NODE_ID);
    let child = id(FIRST_NODE_ID + 1);
    for root in [2, 3, 4] {
        tree.add_root(id(root)).unwrap();
        mirror
            .0
            .insert(id(root), MirrorNode::read(tree.get(id(root)).unwrap()));
        let report = apply(
            &mut tree,
            &mut mirror,
            vec![Op::Remove { parent, child }, Op::Append { parent, child }],
        );
        assert_eq!(report.live.len(), 1);
        assert!(report.live[0].children);
        assert!(!report.live[0].parent);
    }
}

#[test]
fn focus_props_decode_change_reset_keep_and_rollback() {
    for kind in ["view", "text"] {
        let mut tree = Tree::new();
        let create: Batch = serde_json::from_value(json!({"version":14,"ops":[{"op":"create","id":65536,"kind":{kind:{"focusable":true,"focus_style":{"opacity":0.5}}}}]})).unwrap();
        tree.apply(create).unwrap();
        for (props, changed) in [
            (json!({"focusable":"keep","focus_style":"keep"}), false),
            (
                json!({"focusable":{"set":true},"focus_style":{"set":{"opacity":0.5}}}),
                false,
            ),
            (json!({"focusable":"reset","focus_style":"reset"}), true),
            (json!({"focus_style":{"set":{}}}), false),
            (
                json!({"focusable":{"set":true},"focus_style":{"set":{"opacity":0.5}}}),
                true,
            ),
        ] {
            let decoded: Batch = serde_json::from_value(
                json!({"version":14,"ops":[{"op":"patch","id":65536,"props":props}]}),
            )
            .unwrap();
            let before = tree.clone();
            let mut rejected = decoded.clone();
            rejected.ops.push(Op::Destroy { id: id(99999) });
            assert!(tree.apply(rejected).is_err());
            assert_eq!(tree, before);
            let changes = tree.apply(decoded).unwrap();
            assert_eq!(!changes.live.is_empty(), changed);
            if changed {
                let change = changes.live.first().unwrap();
                assert!(change.focusable && change.focus_style);
                assert!(
                    !change.style && !change.hover_style && !change.pressed_style && !change.press
                );
            }
        }
    }
}

#[test]
fn focus_change_flags_are_independent() {
    let mut tree = Tree::new();
    tree.apply(batch(vec![Op::Create {
        id: id(65536),
        kind: Kind::View(Props::default()),
    }]))
    .unwrap();
    for (props, expected) in [
        (
            PropsPatch {
                focusable: Patch::Set(true),
                ..PropsPatch::default()
            },
            [true, false],
        ),
        (
            PropsPatch {
                focus_style: Patch::Set(Overlay::new(Style {
                    opacity: Some(Opacity::new(0.5).unwrap()),
                    ..Style::default()
                })),
                ..PropsPatch::default()
            },
            [false, true],
        ),
    ] {
        let changes = tree
            .apply(batch(vec![Op::Patch {
                id: id(65536),
                props,
            }]))
            .unwrap();
        let change = changes.live.first().unwrap();
        assert_eq!([change.focusable, change.focus_style], expected);
    }
}

#[test]
fn list_changes_only_when_retained_configuration_changes() {
    let mut tree = Tree::new();
    let node = id(65536);
    tree.apply(Batch {
        version: PROTOCOL_VERSION,
        ops: vec![Op::Create {
            id: node,
            kind: Kind::View(Props::default()),
        }],
    })
    .unwrap();
    for (value, changed) in [
        (json!({"set":{"axis":"vertical","item_extent":40}}), true),
        (json!("keep"), false),
        (json!({"set":{"axis":"vertical","item_extent":40}}), false),
        (json!("reset"), true),
        (json!("reset"), false),
    ] {
        let batch = serde_json::from_value(
            json!({"version":14,"ops":[{"op":"patch","id":65536,"props":{"list":value}}]}),
        )
        .unwrap();
        let report = tree.apply(batch).unwrap();
        assert_eq!(report.live.iter().any(|change| change.list), changed);
        assert_eq!(report.live.is_empty(), !changed);
    }
}
