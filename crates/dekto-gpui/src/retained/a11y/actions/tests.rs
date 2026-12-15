use super::super::{SharedSnapshot, Snapshot, tests as fixtures};
use super::*;
use gpui::Bounds;

/// Two published nodes: a pressable focusable Button and a plain focusable Group.
fn published() -> (Tree, Renderer) {
    let mut ops = fixtures::create(
        65_536,
        Kind::View(Props {
            press: true,
            focusable: true.into(),
            ..Props::default()
        }),
        0,
    );
    ops.extend(fixtures::create(
        65_537,
        Kind::View(Props {
            focusable: true.into(),
            ..Props::default()
        }),
        0,
    ));
    let tree = fixtures::tree(ops);
    let renderer = Renderer::new(&tree, fixtures::id(0));
    (tree, renderer)
}

/// What `emit` stores, without the GPUI builder headless tests cannot construct.
fn emitted(shared: &SharedSnapshot, tree: &Tree, renderer: &Renderer) {
    let snapshot = Snapshot::build(tree, renderer, Bounds::default(), 1.0);
    shared.0.borrow_mut().targets = snapshot.publish(|id| accesskit::NodeId(id.get())).targets;
}

#[test]
fn placeholder_listeners_consume_activation_without_advertising_it() {
    let actions = Actions::of(false, None, false, true);
    let mut node = Node::new(accesskit::Role::ListItem);
    actions.advertise(&mut node);
    assert!(!node.supports_action(Action::Click));
    assert!(!node.supports_action(Action::Focus));
    let target = Target {
        node: accesskit::NodeId(123),
        id: ActionTarget::Placeholder {
            list: fixtures::id(65_536),
            row: LogicalRow(10),
        },
        actions,
    };
    let listened: Vec<_> = target.listeners().map(|(_, action, _)| action).collect();
    assert_eq!(
        listened,
        [
            Action::ScrollIntoView,
            Action::Blur,
            Action::Click,
            Action::Focus
        ]
    );
}

#[test]
fn a_selectable_placeholder_advertises_click_and_listens_for_it_once() {
    let actions = Actions::of(false, None, false, true).selects(true);
    let mut node = Node::new(accesskit::Role::ListItem);
    actions.advertise(&mut node);
    assert!(node.supports_action(Action::Click));
    assert!(!node.supports_action(Action::Focus));
    let target = Target {
        node: accesskit::NodeId(123),
        id: ActionTarget::Placeholder {
            list: fixtures::id(65_536),
            row: LogicalRow(10),
        },
        actions,
    };
    let listened: Vec<_> = target.listeners().map(|(_, action, _)| action).collect();
    assert_eq!(
        listened,
        [
            Action::Click,
            Action::ScrollIntoView,
            Action::Blur,
            Action::Focus
        ]
    );
    // A row that already serves Click gains nothing.
    let press = Props {
        press: true,
        ..Props::default()
    };
    assert_eq!(
        Actions::of(false, Some(&press), false, true).selects(true),
        Actions::of(false, Some(&press), false, true)
    );
}

#[test]
fn show_context_menu_is_advertised_and_listened_only_with_interest() {
    for context_menu in [false, true] {
        let props = Props {
            context_menu,
            ..Props::default()
        };
        let actions = Actions::of(false, Some(&props), false, false);
        let mut node = Node::new(accesskit::Role::GenericContainer);
        actions.advertise(&mut node);
        assert_eq!(node.supports_action(Action::ShowContextMenu), context_menu);
        assert_eq!(
            actions
                .listened()
                .any(|action| action == Action::ShowContextMenu),
            context_menu
        );
    }
    assert_eq!(
        AccessibilityAction::request(Action::ShowContextMenu, None),
        Some(AccessibilityAction::ShowContextMenu)
    );
}

#[test]
fn placeholder_identity_keys_are_disjoint_and_stable() {
    use std::hash::{Hash, Hasher};
    let hashed = |target: ActionTarget| {
        let mut hasher = std::hash::DefaultHasher::new();
        target.hash(&mut hasher);
        hasher.finish()
    };
    let key = ActionTarget::Placeholder {
        list: fixtures::id(65_536),
        row: LogicalRow(10),
    };
    assert_eq!(hashed(key), hashed(key));
    assert_ne!(
        hashed(key),
        hashed(ActionTarget::Node(fixtures::id(65_536)))
    );
    assert_ne!(
        hashed(key),
        hashed(ActionTarget::Placeholder {
            list: fixtures::id(65_537),
            row: LogicalRow(10)
        })
    );
    assert_ne!(
        hashed(key),
        hashed(ActionTarget::Placeholder {
            list: fixtures::id(65_536),
            row: LogicalRow(11)
        })
    );
}

#[test]
fn listeners_are_handed_to_paint_only_while_the_adapter_is_active() {
    let (tree, mut renderer) = published();
    let shared = SharedSnapshot::default();
    emitted(&shared, &tree, &renderer);
    // Inactive at paint: nothing to register, and the targets are dropped.
    assert!(shared.take_targets(false).is_empty());
    assert!(shared.take_targets(true).is_empty());
    emitted(&shared, &tree, &renderer);
    let targets = shared.take_targets(true);
    let listeners: Vec<_> = targets
        .iter()
        .flat_map(|target| target.listeners())
        .map(|(platform, action, node)| (platform.0, action, node.get()))
        .collect();
    assert_eq!(
        listeners,
        [
            (65_536, Action::Click, 65_536),
            (65_536, Action::Focus, 65_536),
            (65_536, Action::Blur, 65_536),
            (65_537, Action::Focus, 65_537),
            (65_537, Action::Blur, 65_537),
        ]
    );
    renderer.count_a11y_listeners(&targets);
    assert_eq!(renderer.counters.a11y_listeners, 5);
    // Each frame registers once: a second paint of the same frame gets nothing.
    assert!(shared.take_targets(true).is_empty());
    // A build whose host never emits must not hand paint the previous frame's nodes.
    emitted(&shared, &tree, &renderer);
    shared.build(&tree, &mut renderer, Bounds::default(), 1.0);
    assert!(shared.take_targets(true).is_empty());
}
