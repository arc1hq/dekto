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

/// The mirror holds the pre-commit kind, so this checks the net classification.
fn assert_layout_style(change: &NodeChange, old: &NodeKind, new: &NodeKind) {
    let layout_style = match (common(old), common(new)) {
        (Some(old), Some(new)) => {
            !(old.style.same_layout(&new.style)
                && old.hover_style.same_layout(&new.hover_style)
                && old.pressed_style.same_layout(&new.pressed_style)
                && old.focus_style.same_layout(&new.focus_style)
                && old.drop_style.same_layout(&new.drop_style)
                && old.inactive_style.same_layout(&new.inactive_style)
                && old.number_of_lines == new.number_of_lines
                && old.ellipsize_mode == new.ellipsize_mode
                // A chevron's mark is its View's intrinsic size; its ink is paint only.
                && old.chevron.map(|chevron| chevron.direction)
                    == new.chevron.map(|chevron| chevron.direction))
        }
        _ => false,
    };
    assert_eq!(change.layout_style, layout_style, "{change:?}");
    assert!(
        !change.layout_style
            || change.style
            || change.hover_style
            || change.pressed_style
            || change.drop_style()
            || change.focus_style
    );
}

fn common(kind: &NodeKind) -> Option<&Props> {
    match kind {
        NodeKind::Element(Kind::View(props) | Kind::Text(props)) => Some(props),
        NodeKind::Element(Kind::TextInput(input)) => Some(&input.props),
        NodeKind::Element(Kind::Image(image)) => Some(&image.props),
        NodeKind::Element(Kind::Stepper(stepper)) => Some(&stepper.props),
        NodeKind::Element(Kind::Slider(slider)) => Some(&slider.props),
        NodeKind::Element(Kind::ActivityIndicator(indicator)) => Some(&indicator.props),
        NodeKind::Element(Kind::Raw(_)) | NodeKind::Root => None,
    }
}

fn update_declarations(change: &NodeChange, old: &mut Props, new: &Props) {
    // One shared bit reports the group, its entry position (v52) and the default button.
    if change.focus_group() {
        old.focus_group = new.focus_group;
        old.focus_entry = new.focus_entry;
        old.default_action = new.default_action;
    }
    // One shared bit reports the drop-target and inactive-window overlays (v53).
    if change.drop_style() {
        old.drop_style = new.drop_style.clone();
        old.inactive_style = new.inactive_style.clone();
    }
    if change.layer() {
        old.layer.clone_from(&new.layer);
    }
    if change.press {
        old.window_drag = new.window_drag;
        old.focus_ring = new.focus_ring;
        old.drop = new.drop;
        old.layout_change = new.layout_change;
    }
    // The scroll flag also reports the two declarations about a scroller's end (CTL-1).
    if change.scroll {
        old.stick_to_end = new.stick_to_end;
        old.at_end_change = new.at_end_change;
    }
    // One shared bit reports the rare container declarations, the toolbar role (v58)
    // among them.
    if change.split() {
        old.split = new.split;
        old.split_pane = new.split_pane;
        old.toolbar = new.toolbar;
    }
    if change.outline_row() {
        old.outline_row = new.outline_row;
    }
    if change.table() {
        old.table = new.table;
        old.table_cell = new.table_cell;
    }
}

impl Mirror {
    pub(super) fn new(tree: &Tree) -> Self {
        // Root registration is native state, outside the batch reporting API.
        Self(
            tree.roots()
                .map(|node| (node.id(), MirrorNode::read(node)))
                .collect(),
        )
    }

    /// Window roots open and close through `windows`, never `live` as created or
    /// `destroyed` (MW-1). An opened root is read in full here, so the `children` flag
    /// `live` may also report for it refreshes the same value.
    fn follow_windows(&mut self, tree: &Tree, report: &ChangeSet) {
        for change in &report.windows {
            match *change {
                WindowChange::Opened { root, .. } => {
                    let node = tree.get(root).unwrap();
                    assert!(self.0.insert(root, MirrorNode::read(node)).is_none());
                }
                WindowChange::Closed { root } => {
                    assert!(tree.get(root).is_none());
                    assert!(self.0.remove(&root).is_some());
                }
            }
        }
    }

    pub(super) fn update(&mut self, tree: &Tree, report: &ChangeSet) {
        self.follow_windows(tree, report);
        let mut seen = BTreeSet::new();
        for change in &report.live {
            assert!(seen.insert(change.id), "duplicate live identity");
            let node = tree.get(change.id).unwrap();
            if change.created {
                assert!(!change.layout_style, "creation reports no style edit");
                assert!(self.0.insert(change.id, MirrorNode::read(node)).is_none());
                continue;
            }
            let target = self.0.get_mut(&change.id).unwrap();
            assert_layout_style(change, &target.kind, node.kind());
            if change.input || change.image || change.indicator || change.slider {
                target.kind = node.kind().clone();
            }
            if change.style
                || change.focusable
                || change.drop_style()
                || change.focus_style
                || change.hover_style
                || change.pressed_style
                || change.press
                || change.hidden
                || change.scroll
                || change.list
                || change.accessibility
                || change.focus_group()
                || change.layer()
                || change.split()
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
                update_declarations(change, old, new);
                if change.style {
                    old.style.clone_from(&new.style);
                    old.number_of_lines = new.number_of_lines;
                    old.ellipsize_mode = new.ellipsize_mode;
                    // A chevron change reports as a style change (v50).
                    old.chevron = new.chevron;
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
                // One flag reports press and context-menu interest.
                if change.press {
                    old.press = new.press;
                    old.context_menu = new.context_menu;
                    old.selectable = new.selectable;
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
                    style: Patch::Set(style.into()),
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
                style: Patch::Set(style.clone().into()),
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
        let create: Batch = serde_json::from_value(json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[{"op":"create","id":65536,"kind":{kind:{"focusable":true,"focus_style":{"opacity":0.5}}}}]})).unwrap();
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
                json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[{"op":"patch","id":65536,"props":props}]}),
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
                focusable: Patch::Set(true.into()),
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
        (
            json!({"set":{"axis":"vertical","estimated_item_extent":40}}),
            true,
        ),
        (
            json!({"set":{"axis":"vertical","estimated_item_extent":40}}),
            false,
        ),
        (
            json!({"set":{"axis":"vertical","estimated_item_extent":50}}),
            true,
        ),
        (json!({"set":{"axis":"vertical","item_extent":50}}), true),
        (json!("reset"), true),
        (json!("reset"), false),
    ] {
        let batch = serde_json::from_value(
            json!({"version":dekto_core::PROTOCOL_VERSION,"ops":[{"op":"patch","id":65536,"props":{"list":value}}]}),
        )
        .unwrap();
        let report = tree.apply(batch).unwrap();
        assert_eq!(report.live.iter().any(|change| change.list), changed);
        assert_eq!(report.live.is_empty(), !changed);
    }
}

fn style_flags(change: &NodeChange) -> [bool; 5] {
    [
        change.style,
        change.hover_style,
        change.pressed_style,
        change.focus_style,
        change.layout_style,
    ]
}

fn patch_one(tree: &mut Tree, mirror: &mut Mirror, props: PropsPatch) -> [bool; 5] {
    let report = apply(
        tree,
        mirror,
        vec![Op::Patch {
            id: id(FIRST_NODE_ID),
            props,
        }],
    );
    assert_eq!(report.live.len(), 1);
    style_flags(report.live.first().unwrap())
}

fn paint_only_styles() -> Vec<Style> {
    let red = Some(Color::from([255, 0, 0, 255]));
    vec![
        Style {
            background: red.map(Into::into),
            ..Style::default()
        },
        Style {
            color: red.map(Into::into),
            ..Style::default()
        },
        Style {
            opacity: Some(Opacity::new(0.5).unwrap()),
            ..Style::default()
        },
        Style {
            border_color: red.map(Into::into),
            ..Style::default()
        },
        Style {
            border_radius: Some(dekto_core::Corners::all(NonNegative::new(4.0).unwrap())),
            ..Style::default()
        },
        // A shadow paints outside the box and changes neither boxes nor clips (v64).
        Style {
            shadow: Some(Shadow {
                color: Color::from([0, 0, 0, 77]),
                offset_x: ShadowOffset::new(0.0).unwrap(),
                offset_y: ShadowOffset::new(-3.0).unwrap(),
                blur: ShadowBlur::new(3.0).unwrap(),
            }),
            ..Style::default()
        },
        Style {
            shadow: Some(Shadow {
                color: Color::from([0, 0, 0, 0]),
                offset_x: ShadowOffset::new(1024.0).unwrap(),
                offset_y: ShadowOffset::new(-1024.0).unwrap(),
                blur: ShadowBlur::new(256.0).unwrap(),
            }),
            ..Style::default()
        },
        // One corner's radius and the stroke style change paint only (v63).
        Style {
            border_radius: Some(dekto_core::Corners::from([
                NonNegative::new(4.0).unwrap(),
                NonNegative::ZERO,
                NonNegative::ZERO,
                NonNegative::ZERO,
            ])),
            ..Style::default()
        },
        Style {
            border_style: Some(dekto_core::BorderStyle::Dashed),
            ..Style::default()
        },
        Style {
            border_style: Some(dekto_core::BorderStyle::Solid),
            ..Style::default()
        },
        Style {
            text_align: Some(TextAlign::Center),
            ..Style::default()
        },
        Style {
            cursor: Some(Cursor::Pointer),
            ..Style::default()
        },
        // A stroke over glyphs already placed changes neither shaping nor line breaks.
        Style {
            text_decoration_line: Some(TextDecorationLine::UnderlineLineThrough),
            ..Style::default()
        },
        Style {
            text_decoration_line: Some(TextDecorationLine::None),
            ..Style::default()
        },
        Style {
            text_decoration_color: red.map(Into::into),
            ..Style::default()
        },
    ]
}

fn layout_styles() -> Vec<Style> {
    let four = NonNegative::new(4.0).unwrap();
    vec![
        Style {
            width: Some(Length::Points(four)),
            ..Style::default()
        },
        Style {
            padding: Some(Edges::from([four; 4])),
            ..Style::default()
        },
        Style {
            font_size: Some(four),
            ..Style::default()
        },
        Style {
            font_weight: Some(FontWeight::Bold),
            ..Style::default()
        },
        Style {
            font_family: Some(FontFamily::MONOSPACE),
            ..Style::default()
        },
        // Another face reshapes, even where it keeps every advance.
        Style {
            font_style: Some(FontStyle::Italic),
            ..Style::default()
        },
        Style {
            font_style: Some(FontStyle::Normal),
            ..Style::default()
        },
        // Tabular digits take other advances; proportional ones are a declared value too.
        Style {
            font_numeric_spacing: Some(FontNumericSpacing::Tabular),
            ..Style::default()
        },
        Style {
            font_numeric_spacing: Some(FontNumericSpacing::Proportional),
            ..Style::default()
        },
        Style {
            line_height: Some(four),
            ..Style::default()
        },
        Style {
            border_width: Some(dekto_core::Edges::all(four)),
            ..Style::default()
        },
        // One side's width insets the content box on that side (v63).
        Style {
            border_width: Some(Edges::from([
                NonNegative::ZERO,
                NonNegative::ZERO,
                four,
                NonNegative::ZERO,
            ])),
            ..Style::default()
        },
        Style {
            overflow: Some(Overflow::Hidden),
            ..Style::default()
        },
        Style {
            justify: Some(Justify::Center),
            ..Style::default()
        },
        Style {
            flex_wrap: Some(FlexWrap::Wrap),
            ..Style::default()
        },
        Style {
            align_self: Some(AlignSelf::Center),
            ..Style::default()
        },
        Style {
            aspect_ratio: Some(AspectRatio::new(1.5).unwrap()),
            ..Style::default()
        },
        Style {
            align_content: Some(AlignContent::Center),
            ..Style::default()
        },
        Style {
            margin: Some(Edges::from([MarginEdge::Auto; 4])),
            ..Style::default()
        },
        Style {
            row_gap: Some(four),
            ..Style::default()
        },
        Style {
            column_gap: Some(four),
            ..Style::default()
        },
    ]
}

#[test]
fn layout_style_separates_paint_only_from_layout_style_changes() {
    let (mut tree, mut mirror) = mounted_pair();
    for (styles, layout) in [(paint_only_styles(), false), (layout_styles(), true)] {
        for style in styles {
            for props in [
                PropsPatch {
                    style: Patch::Set(style.clone().into()),
                    ..PropsPatch::default()
                },
                PropsPatch {
                    style: Patch::Reset,
                    ..PropsPatch::default()
                },
            ] {
                assert_eq!(
                    patch_one(&mut tree, &mut mirror, props),
                    [true, false, false, false, layout],
                    "{style:?}"
                );
            }
        }
    }
}

#[test]
fn a_margin_edge_between_points_and_auto_is_a_layout_change() {
    let (mut tree, mut mirror) = mounted_pair();
    let zero = MarginEdge::Points(Finite::new(0.0).unwrap());
    let margin = |left: MarginEdge| PropsPatch {
        style: Patch::Set(
            Style {
                margin: Some(Edges::from([zero, zero, zero, left])),
                ..Style::default()
            }
            .into(),
        ),
        ..PropsPatch::default()
    };
    patch_one(&mut tree, &mut mirror, margin(zero));
    // Zero points and auto lay out differently wherever there is free space.
    for left in [MarginEdge::Auto, zero, MarginEdge::Auto] {
        assert_eq!(
            patch_one(&mut tree, &mut mirror, margin(left)),
            [true, false, false, false, true],
            "{left:?}"
        );
    }
}

#[test]
fn layout_style_classifies_each_overlay_by_its_fields() {
    let (mut tree, mut mirror) = mounted_pair();
    let overlays = |overlay: Patch<Overlay>, flag: usize| {
        let mut props = PropsPatch::default();
        match flag {
            1 => props.hover_style = overlay,
            2 => props.pressed_style = overlay,
            _ => props.focus_style = overlay,
        }
        props
    };
    let red = Some(Color::from([255, 0, 0, 255]));
    let width = Some(Length::Points(NonNegative::new(4.0).unwrap()));
    for flag in 1..=3 {
        let mut expected = [false; 5];
        expected[flag] = true;
        let paint = Overlay::new(Style {
            background: red.map(Into::into),
            ..Style::default()
        });
        let wide = Overlay::new(Style {
            background: red.map(Into::into),
            width,
            ..Style::default()
        });
        let narrow_blue = Overlay::new(Style {
            background: Some(Color::from([0, 0, 255, 255]).into()),
            width,
            ..Style::default()
        });
        // Each step: the overlay it sets, then whether layout changed from the last.
        for (overlay, layout) in [
            (Patch::Set(paint.clone()), false),
            (Patch::Set(wide), true),
            (Patch::Set(narrow_blue), false),
            (Patch::Set(paint), true),
            (Patch::Reset, false),
        ] {
            expected[4] = layout;
            assert_eq!(
                patch_one(&mut tree, &mut mirror, overlays(overlay, flag)),
                expected,
                "overlay {flag}"
            );
        }
    }
}

#[test]
fn layout_style_is_net_over_the_batch() {
    let (mut tree, mut mirror) = mounted_pair();
    let target = id(FIRST_NODE_ID);
    let wide = Style {
        width: Some(Length::Points(NonNegative::new(4.0).unwrap())),
        ..Style::default()
    };
    let painted = Style {
        background: Some(Color::from([255, 0, 0, 255]).into()),
        ..Style::default()
    };
    let patch = |props: PropsPatch| Op::Patch { id: target, props };
    let style = |style: Patch<StyleStorage>| {
        patch(PropsPatch {
            style,
            ..PropsPatch::default()
        })
    };
    let hover = |overlay: Patch<Overlay>| {
        patch(PropsPatch {
            hover_style: overlay,
            ..PropsPatch::default()
        })
    };
    // Set then revert, in the style and in an overlay: no change at all.
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            style(Patch::Set(wide.clone().into())),
            hover(Patch::Set(Overlay::new(wide.clone()))),
            style(Patch::Reset),
            hover(Patch::Reset),
        ],
    );
    assert_eq!(report, ChangeSet::default());
    // A layout edit reverted within the batch leaves a paint-only change.
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![
            style(Patch::Set(wide.clone().into())),
            style(Patch::Set(painted.into())),
        ],
    );
    assert_eq!(
        style_flags(report.live.first().unwrap()),
        [true, false, false, false, false]
    );
    // A paint-only intermediate value does not hide a net layout change.
    let report = apply(
        &mut tree,
        &mut mirror,
        vec![style(Patch::Reset), style(Patch::Set(wide.into()))],
    );
    assert_eq!(
        style_flags(report.live.first().unwrap()),
        [true, false, false, false, true]
    );
}

#[test]
fn a_rolled_back_layout_style_edit_reports_nothing_later() {
    let (mut tree, mut mirror) = mounted_pair();
    let target = id(FIRST_NODE_ID);
    let before = tree.clone();
    let wide = Style {
        width: Some(Length::Points(NonNegative::new(4.0).unwrap())),
        ..Style::default()
    };
    assert!(
        tree.apply(batch(vec![
            Op::Patch {
                id: target,
                props: PropsPatch {
                    style: Patch::Set(wide.clone().into()),
                    focus_style: Patch::Set(Overlay::new(wide)),
                    ..PropsPatch::default()
                },
            },
            Op::Destroy { id: id(MAX_ID) },
        ]))
        .is_err()
    );
    assert_eq!(tree, before);
    assert_eq!(apply(&mut tree, &mut mirror, vec![]), ChangeSet::default());
    assert_eq!(
        patch_one(
            &mut tree,
            &mut mirror,
            PropsPatch {
                style: Patch::Set(
                    (Style {
                        color: Some(Color::from([255, 0, 0, 255]).into()),
                        ..Style::default()
                    })
                    .into()
                ),
                ..PropsPatch::default()
            },
        ),
        [true, false, false, false, false]
    );
}

#[test]
fn appended_text_reports_the_net_change_of_a_batch() {
    enum Write {
        Set(&'static str),
        Add(&'static str),
    }
    use Write::{Add, Set};
    for (writes, after, changed) in [
        (vec![Add("")], "ab", false),
        (vec![Add(""), Add("")], "ab", false),
        (vec![Add("c")], "abc", true),
        (vec![Add(""), Add("c")], "abc", true),
        (vec![Add("c"), Set("ab")], "ab", false),
        (vec![Add("c"), Set("abc")], "abc", true),
        (vec![Set("a"), Add("b")], "ab", false),
        (vec![Set("a"), Add("c")], "ac", true),
        (vec![Add("c"), Set("a"), Add("b")], "ab", false),
        (
            vec![Add("c"), Set(""), Add("a"), Set("x"), Set("ab")],
            "ab",
            false,
        ),
        (vec![Add("c"), Set("xy"), Set("ab"), Add("")], "ab", false),
        // As long as what was there, and other text.
        (vec![Add("c"), Set("xy")], "xy", true),
    ] {
        // Alone in its batch, and beside another op, which takes the general path.
        for other in [false, true] {
            let mut tree = Tree::new();
            let mut mirror = Mirror::new(&tree);
            let raw = id(FIRST_NODE_ID);
            apply(
                &mut tree,
                &mut mirror,
                vec![Op::Create {
                    id: raw,
                    kind: Kind::Raw("ab".into()),
                }],
            );
            let mut ops: Vec<_> = writes
                .iter()
                .map(|write| match write {
                    Set(text) => Op::Text {
                        id: raw,
                        text: (*text).into(),
                    },
                    Add(text) => Op::AppendText {
                        id: raw,
                        text: (*text).into(),
                    },
                })
                .collect();
            if other {
                ops.push(Op::Create {
                    id: id(FIRST_NODE_ID + 1),
                    kind: Kind::Raw(String::new()),
                });
            }
            let report = apply(&mut tree, &mut mirror, ops);
            let change = report.live.iter().find(|change| change.id == raw);
            assert_eq!(change.is_some_and(|change| change.text), changed, "{after}");
            assert_eq!(change.is_some(), changed, "{after}");
            assert_eq!(
                tree.get(raw).unwrap().kind(),
                &NodeKind::Element(Kind::Raw(after.into()))
            );
            assert_eq!(tree.text_bytes(), after.len());
        }
    }
}
