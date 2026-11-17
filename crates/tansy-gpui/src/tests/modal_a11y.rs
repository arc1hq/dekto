//! Modal publication and delayed actions through the production surface.
use super::{fixtures::*, *};
use crate::retained::a11y::{AccessibilityAction, SharedSnapshot};
use gpui::accesskit::{self, Role, TreeId};
use tansy_core::{
    Accessibility, AccessibilityRole, AccessibilityText, Layer, ModalLayer, Patch, PropsPatch,
};

const PAGE: u64 = 65_536;
const MODAL: u64 = 65_537;
const CHILD: u64 = 65_538;
const LATER_PAGE: u64 = 65_539;

fn control() -> Props {
    Props {
        focusable: true,
        press: true,
        style: sized(80.0, 30.0).into(),
        ..Props::default()
    }
}

fn modal(open: bool) -> Props {
    Props {
        view: Layer::Modal(ModalLayer {
            open,
            ..ModalLayer::default()
        })
        .into(),
        ..Props::default()
    }
}

fn consumer(
    cx: &mut gpui::VisualTestContext,
    entity: &gpui::Entity<Surface>,
) -> accesskit_consumer::Tree {
    let update = cx.update(|window, cx| {
        let surface = entity.read(cx);
        surface.renderer.accessibility_update(
            &surface.tree,
            Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
            window.scale_factor(),
        )
    });
    accesskit_consumer::Tree::new(update, true)
}

fn published(
    consumer: &accesskit_consumer::Tree,
    node: u64,
) -> Option<accesskit_consumer::Node<'_>> {
    consumer
        .state()
        .node_by_tree_local_id(accesskit::NodeId(node), TreeId::ROOT)
}

#[test]
fn modal_consumer_omits_background_publishes_name_bounds_and_focus_then_restores_page() -> TestResult
{
    for declared in [
        None,
        Some(AccessibilityRole::Dialog),
        Some(AccessibilityRole::AlertDialog),
    ] {
        let mut app = TestAppContext::single();
        let (entity, cx) =
            app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
        let mut layer = modal(true);
        layer.accessibility = Some(Box::new(Accessibility {
            role: declared,
            label: AccessibilityText::new("Delete file".into())?,
            ..Accessibility::default()
        }));
        // The modal precedes ordinary content in root order but paints above it.
        commit(
            cx,
            &entity,
            vec![
                view(PAGE, control()),
                append(0, PAGE),
                view(MODAL, layer),
                append(0, MODAL),
                view(CHILD, control()),
                append(MODAL, CHILD),
                view(LATER_PAGE, control()),
                append(0, LATER_PAGE),
            ],
        )?;
        let tree = consumer(cx, &entity);
        assert!(published(&tree, PAGE).is_none());
        assert!(published(&tree, LATER_PAGE).is_none());
        let dialog = published(&tree, MODAL).unwrap_or_else(|| unreachable!("modal is published"));
        assert_eq!(
            dialog.role(),
            if declared == Some(AccessibilityRole::AlertDialog) {
                Role::AlertDialog
            } else {
                Role::Dialog
            }
        );
        assert!(dialog.data().is_modal());
        assert_eq!(dialog.label().as_deref(), Some("Delete file"));
        assert_eq!(
            tree.state().focus().map(|node| node.locate().0.0),
            Some(CHILD)
        );
        let expected_bounds = cx.update(|window, _| {
            let viewport = window.viewport_size();
            let scale = f64::from(window.scale_factor());
            accesskit::Rect::new(
                0.0,
                0.0,
                f64::from(f32::from(viewport.width)) * scale,
                f64::from(f32::from(viewport.height)) * scale,
            )
        });
        assert_eq!(dialog.bounding_box(), Some(expected_bounds));
        commit(
            cx,
            &entity,
            vec![Op::Patch {
                id: id(MODAL),
                props: PropsPatch {
                    view: Patch::Set(Layer::Modal(ModalLayer {
                        open: false,
                        ..ModalLayer::default()
                    }))
                    .into(),
                    ..PropsPatch::default()
                },
            }],
        )?;
        let tree = consumer(cx, &entity);
        assert!(published(&tree, MODAL).is_none());
        assert!(published(&tree, CHILD).is_none());
        assert!(published(&tree, PAGE).is_some());
        assert!(published(&tree, LATER_PAGE).is_some());
    }
    Ok(())
}

#[test]
fn stale_background_actions_are_inert_but_modal_click_still_acts() -> TestResult {
    let mut app = TestAppContext::single();
    let events = Rc::new(RefCell::new(Vec::new()));
    let recorded = events.clone();
    let (entity, cx) = app.add_active_window_view(move |window, cx| {
        surface(
            Rc::new(move |event| recorded.borrow_mut().push(event)),
            window,
            cx,
        )
    });
    commit(cx, &entity, vec![view(PAGE, control()), append(0, PAGE)])?;
    assert!(published(&consumer(cx, &entity), PAGE).is_some());
    commit(
        cx,
        &entity,
        vec![
            view(MODAL, modal(true)),
            append(0, MODAL),
            view(CHILD, control()),
            append(MODAL, CHILD),
        ],
    )?;
    events.borrow_mut().clear();
    for action in [
        AccessibilityAction::Click,
        AccessibilityAction::Focus,
        AccessibilityAction::ScrollIntoView,
        AccessibilityAction::Blur,
    ] {
        cx.update(|window, cx| {
            crate::application::accessibility_action(
                &entity.downgrade(),
                id(PAGE),
                action,
                window,
                cx,
            );
        });
        assert!(events.borrow().is_empty(), "stale {action:?}");
    }
    cx.update(|window, cx| {
        crate::application::accessibility_action(
            &entity.downgrade(),
            id(CHILD),
            AccessibilityAction::Click,
            window,
            cx,
        );
    });
    assert_eq!(
        *events.borrow(),
        [Event {
            node: id(CHILD),
            kind: EventKind::Press
        }]
    );
    Ok(())
}

#[test]
fn empty_modal_scope_changes_invalidate_cached_snapshots_without_focus_change() -> TestResult {
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            view(
                PAGE,
                Props {
                    press: true,
                    ..Props::default()
                },
            ),
            append(0, PAGE),
            view(MODAL, modal(false)),
            append(0, MODAL),
        ],
    )?;
    let shared = SharedSnapshot::default();
    let build = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| {
            entity.update(cx, |surface, _| {
                shared.build(&surface.tree, &mut surface.renderer, Bounds::default(), 1.0);
                surface.renderer.counters().a11y_builds
            })
        })
    };
    build(cx);
    let before = build(cx);
    assert_eq!(build(cx), before);
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(MODAL),
            props: PropsPatch {
                view: Patch::Set(Layer::Modal(ModalLayer::default())).into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    assert_eq!(build(cx), before + 1);
    let tree = consumer(cx, &entity);
    assert!(published(&tree, PAGE).is_none());
    assert_eq!(tree.state().focus().map(|node| node.locate().0.0), Some(1));
    assert_eq!(published(&tree, MODAL).and_then(|node| node.label()), None);
    Ok(())
}

#[test]
fn stacked_modals_publish_only_topmost_and_hidden_or_closed_layers_publish_nothing() -> TestResult {
    const UPPER: u64 = 65_540;
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    commit(
        cx,
        &entity,
        vec![
            view(PAGE, control()),
            append(0, PAGE),
            view(MODAL, modal(true)),
            append(0, MODAL),
            view(CHILD, control()),
            append(MODAL, CHILD),
            view(UPPER, modal(false)),
            append(0, UPPER),
        ],
    )?;
    let tree = consumer(cx, &entity);
    assert!(published(&tree, MODAL).is_some());
    assert!(published(&tree, UPPER).is_none());
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(UPPER),
            props: PropsPatch {
                view: Patch::Set(Layer::Modal(ModalLayer::default())).into(),
                ..PropsPatch::default()
            },
        }],
    )?;
    let tree = consumer(cx, &entity);
    assert!(published(&tree, UPPER).is_some());
    assert!(published(&tree, MODAL).is_none());
    assert!(published(&tree, CHILD).is_none());
    assert!(published(&tree, PAGE).is_none());
    assert_eq!(tree.state().focus().map(|node| node.locate().0.0), Some(1));
    commit(
        cx,
        &entity,
        vec![Op::Patch {
            id: id(UPPER),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    let tree = consumer(cx, &entity);
    assert!(published(&tree, UPPER).is_none());
    assert!(published(&tree, MODAL).is_some());
    assert_eq!(
        tree.state().focus().map(|node| node.locate().0.0),
        Some(CHILD)
    );
    Ok(())
}

#[test]
fn stale_placeholder_reveal_cannot_scroll_a_background_list() -> TestResult {
    use crate::retained::a11y::ActionTarget;
    use tansy_core::{ItemExtent, ListAxis, ListConfig, ListExtent, ListRowsRequest, ListSplice};
    let mut app = TestAppContext::single();
    let (entity, cx) =
        app.add_active_window_view(|window, cx| surface(Rc::new(|_| {}), window, cx));
    let list = Props {
        list: Some(Box::new(ListConfig {
            outline: false,
            row_metadata: tansy_core::ListMetadata::default(),
            reorder: false,
            selection: None,
            windowed: true,
            axis: ListAxis::Vertical,
            extent: ListExtent::Fixed(ItemExtent::new(20.0)?),
            overscan: None,
        })),
        style: sized(200.0, 100.0).into(),
        ..Props::default()
    };
    commit(
        cx,
        &entity,
        vec![
            view(PAGE, list),
            append(0, PAGE),
            Op::ListRows(Box::new(ListRowsRequest::new(
                id(PAGE),
                1,
                100,
                Box::default(),
                vec![ListSplice {
                    at: 0,
                    remove: 0,
                    insert: 100,
                }]
                .into(),
            )?)),
        ],
    )?;
    commit(
        cx,
        &entity,
        vec![view(MODAL, modal(true)), append(0, MODAL)],
    )?;
    cx.update(|_, cx| {
        entity.update(cx, |surface, _| {
            let before = surface.renderer.logical_scroll_offset(id(PAGE));
            assert!(!surface.renderer.accessibility_action(
                &mut surface.tree,
                ActionTarget::placeholder(id(PAGE), 90),
                AccessibilityAction::ScrollIntoView
            ));
            assert_eq!(surface.renderer.logical_scroll_offset(id(PAGE)), before);
        });
    });
    Ok(())
}

#[path = "sheet_a11y.rs"]
mod sheet_a11y;
