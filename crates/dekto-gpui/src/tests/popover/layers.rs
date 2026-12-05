//! Popovers anchored inside modals and sheets: closing the layer invalidates the anchor.
use super::*;

/// An anchor inside a closed modal cannot keep a popover blocking the window.
#[test]
fn menu_anchor_inside_closed_modal_is_invalid() -> TestResult {
    let mut tree = dekto_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = crate::retained::Renderer::new(&tree, id(0));
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::Menu;
    let ops = vec![
        view(
            65536,
            Props {
                view: Layer::Modal(dekto_core::ModalLayer {
                    open: false,
                    ..dekto_core::ModalLayer::default()
                })
                .into(),
                ..Props::default()
            },
        ),
        append(0, 65536),
        view(65537, Props::default()),
        append(65536, 65537),
        view(70000, menu(config)),
        append(0, 70000),
    ];
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    assert!(!renderer.shown(&tree, id(65537)), "anchor is not shown");
    assert_eq!(
        renderer.layers.topmost_blocking, None,
        "a popover anchored inside a closed modal still blocks"
    );
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    assert!(
        !renderer
            .popover_state(id(70000))
            .ok_or("missing popover")?
            .valid
    );
    Ok(())
}

#[test]
fn closing_anchor_modal_hides_popover_and_requests_close_once_per_loss() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    view: Layer::Modal(dekto_core::ModalLayer::default()).into(),
                    ..Default::default()
                },
            ),
            append(0, 65536),
            view(
                65537,
                Props {
                    style: sized(40.0, 20.0).into(),
                    ..Default::default()
                },
            ),
            append(65536, 65537),
            view(70000, menu(declaration(PopoverAnchor::Node(id(65537))))),
            append(0, 70000),
        ],
    )?;
    assert!(native.painted_bounds(id(70000)).is_some());
    native.take_events();
    for (open, expected) in [(false, 1), (false, 0), (true, 0), (false, 1)] {
        apply(
            &mut native,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    view: Patch::Set(Layer::Modal(dekto_core::ModalLayer {
                        open,
                        ..Default::default()
                    }))
                    .into(),
                    ..Default::default()
                },
            }],
        )?;
        assert_eq!(native.painted_bounds(id(70000)).is_some(), open);
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
                .count(),
            expected
        );
    }
    Ok(())
}

#[test]
fn menu_anchor_inside_closed_sheet_is_invalid() -> TestResult {
    let mut tree = dekto_core::Tree::default();
    tree.add_root(id(0))?;
    let mut renderer = crate::retained::Renderer::new(&tree, id(0));
    let mut config = declaration(PopoverAnchor::Node(id(65537)));
    config.navigation = PopoverNavigation::Menu;
    let ops = vec![
        view(
            65536,
            Props {
                view: Layer::Sheet(dekto_core::SheetLayer { open: false }).into(),
                ..Props::default()
            },
        ),
        append(0, 65536),
        view(65537, Props::default()),
        append(65536, 65537),
        view(70000, menu(config)),
        append(0, 70000),
    ];
    let changes = tree.apply(Batch {
        version: dekto_core::PROTOCOL_VERSION,
        ops,
    })?;
    renderer.apply(&tree, &changes);
    assert!(!renderer.shown(&tree, id(65537)), "anchor is not shown");
    assert_eq!(
        renderer.layers.topmost_blocking, None,
        "a popover anchored inside a closed sheet still blocks"
    );
    assert_eq!(
        renderer
            .focus_events()
            .iter()
            .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
            .count(),
        1
    );
    assert!(
        !renderer
            .popover_state(id(70000))
            .ok_or("missing popover")?
            .valid
    );
    Ok(())
}

#[test]
fn closing_anchor_sheet_hides_popover_and_requests_close_once_per_loss() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    view: Layer::Sheet(dekto_core::SheetLayer::default()).into(),
                    ..Default::default()
                },
            ),
            append(0, 65536),
            view(
                65537,
                Props {
                    style: sized(40.0, 20.0).into(),
                    ..Default::default()
                },
            ),
            append(65536, 65537),
            view(70000, menu(declaration(PopoverAnchor::Node(id(65537))))),
            append(0, 70000),
        ],
    )?;
    assert!(native.painted_bounds(id(70000)).is_some());
    native.take_events();
    for (open, expected) in [(false, 1), (false, 0), (true, 0), (false, 1)] {
        apply(
            &mut native,
            vec![Op::Patch {
                id: id(65536),
                props: PropsPatch {
                    view: Patch::Set(Layer::Sheet(dekto_core::SheetLayer { open })).into(),
                    ..Default::default()
                },
            }],
        )?;
        assert_eq!(native.painted_bounds(id(70000)).is_some(), open);
        assert_eq!(
            native
                .take_events()
                .iter()
                .filter(|event| event.node == id(70000) && event.kind == EventKind::RequestClose)
                .count(),
            expected
        );
    }
    Ok(())
}

#[test]
fn revalidating_a_lower_popover_preserves_the_topmost_open_sheet() -> TestResult {
    let mut native = Headless::new()?;
    apply(
        &mut native,
        vec![
            view(
                65536,
                Props {
                    style: sized(20.0, 20.0).into(),
                    ..Props::default()
                },
            ),
            append(0, 65536),
            view(65537, menu(declaration(PopoverAnchor::Node(id(65536))))),
            append(0, 65537),
            view(
                65538,
                Props {
                    view: Layer::Sheet(dekto_core::SheetLayer::default()).into(),
                    ..Props::default()
                },
            ),
            append(0, 65538),
        ],
    )?;
    apply(
        &mut native,
        vec![Op::Patch {
            id: id(65536),
            props: PropsPatch {
                hidden: Patch::Set(true),
                ..PropsPatch::default()
            },
        }],
    )?;
    native.take_events();
    native.key("escape", dekto_core::Modifiers::default(), true, false);
    assert_eq!(
        native
            .take_events()
            .iter()
            .filter(|event| event.kind == EventKind::RequestClose)
            .map(|event| event.node)
            .collect::<Vec<_>>(),
        vec![id(65538)]
    );
    Ok(())
}
